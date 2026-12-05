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

/// `/Volumes/<name>`: every volume mounts one level under `/Volumes`.
pub fn volume_root(path: &Path) -> Option<PathBuf> {
    if !is_volume_path(path) {
        return None;
    }
    crate::common::leading_components(path, 3)
}

/// `open -R`: opens a Finder window with `path` selected.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    crate::unix::status_ok("open", Command::new("open").arg("-R").arg(path).status()?)
}

/// `open`: Launch Services picks the app for the file's type.
pub fn open_with_default_app(path: &Path) -> std::io::Result<()> {
    crate::unix::status_ok("open", Command::new("open").arg(path).status()?)
}

/// The `AppleScript` for [`notify`]. The title and body arrive as `argv`, never inside
/// the script text, so no quote or backslash in them can change what the script does.
const NOTIFY_SCRIPT: [&str; 3] = [
    "on run argv",
    "display notification (item 2 of argv) with title (item 1 of argv)",
    "end run",
];

/// The `osascript` arguments that show one notification.
fn notify_args<'a>(title: &'a str, body: &'a str) -> Vec<&'a str> {
    let mut args = Vec::with_capacity(8);
    for line in NOTIFY_SCRIPT {
        args.extend(["-e", line]);
    }
    args.extend([title, body]);
    args
}

/// Shows a notification through `osascript`, which needs no app bundle.
pub fn notify(title: &str, body: &str) -> std::io::Result<()> {
    crate::unix::status_ok(
        "osascript",
        Command::new("osascript")
            .args(notify_args(title, body))
            .status()?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_text_is_passed_as_arguments_not_as_script() {
        let args = notify_args("nodh", "\"A\" & B");
        assert_eq!(&args[args.len() - 2..], ["nodh", "\"A\" & B"]);
        assert!(args[..args.len() - 2].iter().all(|a| !a.contains("& B")));
    }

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

    #[test]
    fn two_folders_on_one_volume_share_its_root() {
        assert_eq!(
            volume_root(Path::new("/Volumes/HDD/photos")),
            Some(PathBuf::from("/Volumes/HDD"))
        );
        assert_eq!(
            volume_root(Path::new("/Volumes/HDD/work/a")),
            volume_root(Path::new("/Volumes/HDD"))
        );
        assert_eq!(volume_root(Path::new("/Users/test")), None);
    }
}
