//! Writes screenshots to disk. One capture has one file, however often it is saved.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use cap_core::filename;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

use crate::folders;

/// A virus scanner or a sync client can hold a new file for a moment.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(50);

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
        self.write(folder, png, |path| replace(path, png))
    }

    /// Writes a PNG image to a new file in `folder`, unless the capture has a file already.
    ///
    /// For the automatic save, which can come after the person has saved their marks.
    pub fn save_first(&self, folder: &Path, png: &[u8]) -> io::Result<PathBuf> {
        self.write(folder, png, |_| Ok(()))
    }

    /// `again` handles a file that is there already.
    fn write(&self, folder: &Path, png: &[u8], again: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let path = match &*file {
            Some(path) => {
                again(path)?;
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
    let complete = Complete::write(&folder.join(name), bytes)?;
    loop {
        let path = filename::free_path(folder, name, |p| p.exists());
        // Another program can take the name after the check, and renaming would replace its file.
        match File::create_new(&path).map(drop) {
            Ok(()) => {
                return complete.name(&path).inspect_err(|_| _ = fs::remove_file(&path)).map(|()| path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Complete::write(path, bytes)?.name(path)
}

/// A complete file that still has a temporary name. An interrupted save therefore leaves no half image behind, and
/// an old file stays whole when the disk is full.
struct Complete(PathBuf);

impl Complete {
    /// Writes a file next to `path`.
    fn write(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".new");
        let file = Self(path.with_file_name(name));
        let mut open = File::create(&file.0)?;
        open.write_all(bytes)?;
        // Or the name could reach the disk before the contents, and a power cut would leave an empty image.
        open.sync_all()?;
        Ok(file)
    }

    /// Gives the file its name, also when another file has it.
    fn name(self, path: &Path) -> io::Result<()> {
        let is_held = |error: &io::Error| {
            let held = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION];
            held.iter().any(|code| error.raw_os_error() == Some(code.0 as i32))
        };
        for _ in 1..TRIES {
            match fs::rename(&self.0, path) {
                Err(error) if is_held(&error) => std::thread::sleep(PAUSE),
                renamed => return renamed,
            }
        }
        fs::rename(&self.0, path)
    }
}

impl Drop for Complete {
    fn drop(&mut self) {
        // Fails when the file has its own name by now.
        let _ = fs::remove_file(&self.0);
    }
}

/// What went wrong, in words for the person. The number of the error only helps a programmer, so it goes to the log.
pub fn reason(error: &io::Error) -> String {
    tracing::warn!(%error, "cannot save");
    let text = error.to_string();
    text.split(" (os error ").next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_has_no_error_number() {
        let text = reason(&io::Error::from_raw_os_error(3));
        assert!(!text.is_empty() && !text.contains("os error"), "{text}");
    }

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
    fn the_automatic_save_never_replaces_the_marks() {
        let folder = Folder::new("automatic");
        let file = SavedFile::default();
        let edited = file.save(&folder.0, b"edited").unwrap();
        assert_eq!(file.save_first(&folder.0, b"original").unwrap(), edited);
        assert_eq!(fs::read(&edited).unwrap(), b"edited");
        let other = SavedFile::default().save_first(&folder.0, b"original").unwrap();
        assert_eq!(fs::read(other).unwrap(), b"original");
        assert_eq!(folder.files(), 2);
    }

    #[test]
    fn a_save_waits_for_a_program_that_holds_the_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = Folder::new("held");
        let file = SavedFile::default();
        let path = file.save(&folder.0, b"one").unwrap();
        let held = File::options().read(true).share_mode(0).open(&path).unwrap();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(PAUSE * 2);
            drop(held);
        });
        file.save(&folder.0, b"two").unwrap();
        reader.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(folder.files(), 1);
    }

    #[test]
    fn a_folder_can_be_deeper_than_old_programs_allow() {
        let top = Folder::new("deep");
        let mut folder = top.0.clone();
        while folder.as_os_str().len() < 240 {
            folder.push("a folder with a long name");
        }
        let file = SavedFile::default();
        let path = file.save(&folder, b"one").unwrap();
        file.save(&folder, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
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
