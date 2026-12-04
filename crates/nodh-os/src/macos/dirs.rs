//! Where `nodh` keeps its state on macOS, and how it opens Finder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where removable and network volumes are mounted.
const VOLUMES_DIR: &str = "/Volumes";

/// `~/Library/Application Support/nodh`.
///
/// The macOS convention for state a user should not have to think about but that is not
/// a cache: losing it costs a `nodh reindex`, so it must not sit anywhere the system may
/// purge.
pub fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    var("HOME").map_or_else(
        || PathBuf::from("/tmp/nodh"),
        |home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("nodh")
        },
    )
}

/// The volumes under `/Volumes`.
pub fn mounted_volumes() -> nodh_core::Result<Vec<PathBuf>> {
    crate::subdirs(Path::new(VOLUMES_DIR))
}

/// Whether `path` is under `/Volumes`.
pub fn is_volume_path(path: &Path) -> bool {
    path.starts_with(VOLUMES_DIR)
}

/// `open -R`: opens a Finder window with `path` selected.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    crate::unix::status_ok("open", Command::new("open").arg("-R").arg(path).status()?)
}

/// `open`: Launch Services picks the app for the file's type.
pub fn open_with_default_app(path: &Path) -> std::io::Result<()> {
    crate::unix::status_ok("open", Command::new("open").arg(path).status()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_is_under_application_support() {
        let dir = data_dir(|key| (key == "HOME").then(|| OsString::from("/Users/test")));
        assert_eq!(
            dir,
            PathBuf::from("/Users/test/Library/Application Support/nodh")
        );
    }

    #[test]
    fn data_dir_falls_back_to_tmp_without_home() {
        assert_eq!(data_dir(|_| None), PathBuf::from("/tmp/nodh"));
    }

    #[test]
    fn only_paths_under_volumes_are_volume_paths() {
        assert!(is_volume_path(Path::new("/Volumes/HDD/backups")));
        assert!(!is_volume_path(Path::new("/Users/test/Documents")));
        assert!(!is_volume_path(Path::new("/VolumesX/HDD")));
    }
}
