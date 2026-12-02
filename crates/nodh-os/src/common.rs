//! Helpers that are the same on every OS. No OS code.

use nodh_core::{NodhError, Result};
use std::path::{Path, PathBuf};

/// The subdirectories of `root`, sorted.
///
/// How macOS lists `/Volumes`, and how a test or a sandboxed box points volume discovery
/// at a fixture folder through `NODH_VOLUMES_DIR`. Entries that vanish during the scan
/// are skipped. Sorted, so two runs, and test assertions, see the same order.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `root` cannot be listed at all.
pub fn subdirs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map_err(|e| NodhError::destination_io(root, e))?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    Ok(dirs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn subdirs_lists_only_directories_in_sorted_order() {
        let root = std::env::temp_dir().join(format!("nodh-os-subdirs-{}", std::process::id()));
        fs::create_dir_all(root.join("b")).unwrap();
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("file.txt"), b"x").unwrap();

        let found = subdirs(&root).unwrap();
        assert_eq!(found, vec![root.join("a"), root.join("b")]);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn subdirs_of_a_missing_root_is_a_destination_error() {
        let err = subdirs(Path::new("/definitely/not/here")).unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }), "{err}");
    }
}
