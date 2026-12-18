//! Names of saved screenshots. They sort by time and never reveal what was captured.

use std::path::{Path, PathBuf};

/// A local date and time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// For example `Screenshot 2026-12-18 143205.png`.
pub fn file_name(at: Moment) -> String {
    let Moment { year, month, day, hour, minute, second } = at;
    format!("Screenshot {year:04}-{month:02}-{day:02} {hour:02}{minute:02}{second:02}.png")
}

/// The first path in `folder` that is not taken, adding ` (2)`, ` (3)` and so on.
pub fn free_path(folder: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = folder.join(name);
    if !taken(&first) {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2u32..).map(|n| folder.join(format!("{stem} ({n}){extension}"))).find(|p| !taken(p)).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_by_time() {
        let at = Moment { year: 2026, month: 3, day: 9, hour: 7, minute: 5, second: 1 };
        assert_eq!(file_name(at), "Screenshot 2026-03-09 070501.png");
    }

    #[test]
    fn an_existing_file_is_never_reused() {
        let folder = Path::new("shots");
        let taken = ["a.png", "a (2).png"].map(|n| folder.join(n));
        assert_eq!(free_path(folder, "a.png", |p| taken.contains(&p.to_path_buf())), folder.join("a (3).png"));
        assert_eq!(free_path(folder, "b.png", |p| taken.contains(&p.to_path_buf())), folder.join("b.png"));
    }
}
