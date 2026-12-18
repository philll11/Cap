//! Writes screenshots to disk. One capture has one file, however often it is saved.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use cap_core::filename;

use crate::folders;

/// The file of one capture, once there is one. Clones share it.
#[derive(Clone, Debug, Default)]
pub struct SavedFile(Arc<Mutex<Option<PathBuf>>>);

impl SavedFile {
    /// Where the capture was saved, unless it is being written right now.
    pub fn path(&self) -> Option<PathBuf> {
        self.0.try_lock().ok()?.clone()
    }

    /// Writes a PNG image to the capture's file, or to a new one in `folder`.
    pub fn save(&self, folder: &Path, png: &[u8]) -> io::Result<PathBuf> {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let path = match &*file {
            Some(path) => {
                replace(path, png)?;
                path.clone()
            }
            None => create(folder, &filename::file_name(folders::now()), png)?,
        };
        *file = Some(path.clone());
        Ok(path)
    }

    /// Writes a PNG image to a file that the person chose. Later saves go there too.
    pub fn save_as(&self, path: PathBuf, png: &[u8]) -> io::Result<PathBuf> {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        replace(&path, png)?;
        *file = Some(path.clone());
        Ok(path)
    }
}

fn create(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    loop {
        let path = filename::free_path(folder, name, |p| p.exists());
        // Another program can take the name after the check.
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            opened => opened?,
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            // Half an image is worth nothing.
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        return Ok(path);
    }
}

/// Leaves the old file whole when writing fails, for example because the disk is full.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let temporary = path.with_file_name(name);
    let written = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("cap-saving-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        fn files(&self) -> usize {
            fs::read_dir(&self.0).map_or(0, Iterator::count)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_twice_keeps_one_file() {
        let folder = Folder::new("twice");
        let file = SavedFile::default();
        let first = file.save(&folder.0, b"one").unwrap();
        assert_eq!(file.clone().save(&folder.0, b"two").unwrap(), first);
        assert_eq!(fs::read(&first).unwrap(), b"two");
        assert_eq!(folder.files(), 1);
    }

    #[test]
    fn captures_in_the_same_second_get_their_own_files() {
        let folder = Folder::new("same-second");
        for n in 1..=3 {
            create(&folder.0, "a.png", &[n]).unwrap();
        }
        for (name, n) in [("a.png", 1), ("a (2).png", 2), ("a (3).png", 3)] {
            assert_eq!(fs::read(folder.0.join(name)).unwrap(), [n]);
        }
    }

    #[test]
    fn a_chosen_file_is_used_from_then_on() {
        let folder = Folder::new("chosen");
        let file = SavedFile::default();
        let chosen = folder.0.join("sub").join("mine.png");
        file.save_as(chosen.clone(), b"one").unwrap();
        assert_eq!(file.save(&folder.0, b"two").unwrap(), chosen);
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let folder = Folder::new("failure");
        fs::create_dir_all(folder.0.join("taken")).unwrap();
        let file = SavedFile::default();
        assert!(file.save_as(folder.0.join("taken"), b"one").is_err());
        assert_eq!(folder.files(), 1);
    }
}
