//! Where `nodh` keeps its state on Linux, where volumes mount, and how it opens the
//! file manager.

use super::mountinfo;
use nodh_core::{NodhError, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where desktops and users mount removable and extra volumes. udisks uses
/// `/run/media/<user>` (Fedora, Arch) or `/media/<user>` (Debian, Ubuntu); `/mnt` is the
/// traditional place for a manual mount.
const VOLUME_ROOTS: [&str; 3] = ["/media", "/run/media", "/mnt"];

/// `$XDG_DATA_HOME/nodh`, else `~/.local/share/nodh`, per the XDG base directory spec.
/// The catalog is state, not cache: losing it costs a `nodh reindex`.
pub fn data_dir(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    // The spec says a relative value is invalid and must be ignored.
    if let Some(xdg) = var("XDG_DATA_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return xdg.join("nodh");
    }
    var("HOME").map_or_else(
        || PathBuf::from("/tmp/nodh"),
        |home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("nodh")
        },
    )
}

/// The mount points under the volume roots, sorted.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `/proc/self/mountinfo` cannot be read.
pub fn mounted_volumes() -> Result<Vec<PathBuf>> {
    let mounts = mountinfo::read().map_err(|e| NodhError::destination_io(mountinfo::path(), e))?;
    Ok(volumes_in(&mounts))
}

fn volumes_in(mounts: &[mountinfo::Mount]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = mounts
        .iter()
        .map(|m| m.target.clone())
        .filter(|p| is_volume_path(p) && !VOLUME_ROOTS.iter().any(|root| p == Path::new(root)))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether `path` is under one of the volume roots.
pub fn is_volume_path(path: &Path) -> bool {
    VOLUME_ROOTS.iter().any(|root| path.starts_with(root))
}

/// The mount point under a volume root: `/run/media/<user>/<name>`,
/// `/media/<user>/<name>`, or `/mnt/<name>`. A path that names fewer levels, such as
/// `/media/USB`, is its own root.
pub fn volume_root(path: &Path) -> Option<PathBuf> {
    let root = VOLUME_ROOTS.iter().find(|root| path.starts_with(root))?;
    let depth = Path::new(root).components().count() + if *root == "/mnt" { 1 } else { 2 };
    crate::common::leading_components(path, depth).or_else(|| Some(path.to_path_buf()))
}

/// `xdg-open` on the folder: the desktop's file manager opens it. `xdg-open` cannot
/// select a file, so a file opens its parent folder.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    let folder = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    crate::unix::status_ok("xdg-open", Command::new("xdg-open").arg(folder).status()?)
}

/// `xdg-open` on the file: the desktop picks the app for its type.
pub fn open_with_default_app(path: &Path) -> std::io::Result<()> {
    crate::unix::status_ok("xdg-open", Command::new("xdg-open").arg(path).status()?)
}

/// Shows a notification through `notify-send`, which most desktops ship.
pub fn notify(title: &str, body: &str) -> std::io::Result<()> {
    crate::unix::status_ok(
        "notify-send",
        Command::new("notify-send")
            .arg("--app-name=nodh")
            .arg("--")
            .arg(title)
            .arg(body)
            .status()?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn data_dir_prefers_xdg_data_home() {
        let dir = data_dir(env(&[("XDG_DATA_HOME", "/data"), ("HOME", "/home/me")]));
        assert_eq!(dir, PathBuf::from("/data/nodh"));
    }

    #[test]
    fn a_relative_xdg_data_home_is_ignored() {
        let dir = data_dir(env(&[("XDG_DATA_HOME", "data"), ("HOME", "/home/me")]));
        assert_eq!(dir, PathBuf::from("/home/me/.local/share/nodh"));
    }

    #[test]
    fn data_dir_falls_back_to_tmp_without_home() {
        assert_eq!(data_dir(|_| None), PathBuf::from("/tmp/nodh"));
    }

    #[test]
    fn only_mounts_under_the_volume_roots_are_volumes() {
        let mounts = mountinfo::parse(
            "22 1 259:2 / / rw - ext4 /dev/nvme0n1p2 rw\n\
             23 22 0:5 / /mnt rw - tmpfs tmpfs rw\n\
             90 22 8:17 / /media/me/USB rw - exfat /dev/sdb1 rw\n\
             91 22 8:33 / /run/media/me/HDD rw - ext4 /dev/sdc1 rw\n\
             92 22 8:49 / /home/me/data rw - xfs /dev/sdd1 rw\n",
        );
        assert_eq!(
            volumes_in(&mounts),
            vec![
                PathBuf::from("/media/me/USB"),
                PathBuf::from("/run/media/me/HDD")
            ]
        );
    }

    #[test]
    fn volume_paths_match_whole_components() {
        assert!(is_volume_path(Path::new("/media/me/USB/backups")));
        assert!(is_volume_path(Path::new("/run/media/me/HDD")));
        assert!(!is_volume_path(Path::new("/mediafiles/x")));
        assert!(!is_volume_path(Path::new("/home/me")));
    }

    #[test]
    fn a_volume_root_is_the_mount_point_under_each_volume_root() {
        let root = |p: &str| volume_root(Path::new(p));
        assert_eq!(
            root("/media/me/USB/a/b"),
            Some(PathBuf::from("/media/me/USB"))
        );
        assert_eq!(
            root("/run/media/me/HDD/x"),
            Some(PathBuf::from("/run/media/me/HDD"))
        );
        assert_eq!(root("/mnt/disk/x"), Some(PathBuf::from("/mnt/disk")));
        assert_eq!(root("/home/me"), None);
    }
}
