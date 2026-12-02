//! Volume facts on Linux, read from `/proc` and `/sys` without a subprocess.

use super::mountinfo::{self, Mount};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The mount holding `path`, after resolving symlinks.
fn mount_of(path: &Path) -> Option<Mount> {
    let real = path.canonicalize().ok()?;
    let mounts = mountinfo::read().ok()?;
    mountinfo::containing(&mounts, &real).cloned()
}

/// The block device behind `mount`, as `major:minor`.
///
/// A device path in the source (`/dev/sdb1`, `/dev/mapper/x`) is stat-ed for its real
/// device number. Btrfs and others report an anonymous `0:N` in `mountinfo`, which
/// names no block device in `/sys`.
fn block_device(mount: &Mount) -> Option<(u32, u32)> {
    if mount.source.starts_with("/dev/")
        && let Ok(meta) = std::fs::metadata(&mount.source)
    {
        let rdev = meta.rdev();
        return Some((libc::major(rdev), libc::minor(rdev)));
    }
    (mount.major != 0).then_some((mount.major, mount.minor))
}

/// The `/sys/block/<disk>` folder for a device: the disk itself, not its partition.
fn sysfs_disk(major: u32, minor: u32) -> Option<PathBuf> {
    let dev = Path::new("/sys/dev/block")
        .join(format!("{major}:{minor}"))
        .canonicalize()
        .ok()?;
    // A partition is a subfolder of its disk and has a `partition` file.
    if dev.join("partition").exists() {
        dev.parent().map(Path::to_path_buf)
    } else {
        Some(dev)
    }
}

fn read_flag(path: &Path) -> Option<bool> {
    match std::fs::read_to_string(path).ok()?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// Whether the disk holding `path` spins, from `queue/rotational` in `/sys`. `true`
/// when it cannot tell, the lower-concurrency guess.
pub fn is_rotational(path: &Path) -> bool {
    mount_of(path)
        .as_ref()
        .and_then(block_device)
        .and_then(|(major, minor)| sysfs_disk(major, minor))
        .and_then(|disk| read_flag(&disk.join("queue/rotational")))
        .unwrap_or(true)
}

/// The filesystem UUID of the volume holding `path`: the name of the entry in
/// `/dev/disk/by-uuid` that links to its device.
pub fn volume_uuid(path: &Path) -> Option<String> {
    let mount = mount_of(path)?;
    let (major, minor) = block_device(&mount)?;
    let entries = std::fs::read_dir("/dev/disk/by-uuid").ok()?;
    entries
        .filter_map(std::result::Result::ok)
        .find_map(|entry| {
            let rdev = std::fs::metadata(entry.path()).ok()?.rdev();
            ((libc::major(rdev), libc::minor(rdev)) == (major, minor))
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
}

/// Whether the disk holding `path` is internal. `Some(false)` for a disk the kernel
/// marks removable or that sits on a USB bus; `None` when `/sys` cannot say.
pub fn is_internal(path: &Path) -> Option<bool> {
    let mount = mount_of(path)?;
    let (major, minor) = block_device(&mount)?;
    let disk = sysfs_disk(major, minor)?;
    if read_flag(&disk.join("removable")) == Some(true) || on_usb(&disk) {
        return Some(false);
    }
    Some(true)
}

/// Whether a resolved `/sys/devices/...` path runs through a USB controller.
fn on_usb(disk: &Path) -> bool {
    disk.components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with("usb"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_usb_disk_path_is_recognised() {
        assert!(on_usb(Path::new(
            "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host6/target6:0:0/6:0:0:0/block/sdb"
        )));
        assert!(!on_usb(Path::new(
            "/sys/devices/pci0000:00/0000:00:1d.0/0000:3d:00.0/nvme/nvme0/nvme0n1"
        )));
    }

    #[test]
    fn bogus_paths_get_the_safe_defaults() {
        let bogus = Path::new("/definitely/not/here");
        assert!(is_rotational(bogus));
        assert_eq!(volume_uuid(bogus), None);
        assert_eq!(is_internal(bogus), None);
    }

    #[test]
    fn the_root_mount_is_found() {
        assert!(mount_of(Path::new("/")).is_some());
    }
}
