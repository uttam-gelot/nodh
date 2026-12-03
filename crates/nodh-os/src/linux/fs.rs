//! Filesystem identity, space, copy-on-write clones and durability on Linux.

use super::mountinfo;
use crate::types::DiskSpace;
use crate::unix::c_path;
use nodh_core::{NodhError, Result};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Reads the filesystem type name for `path`, such as `"ext4"`, `"btrfs"` or `"exfat"`,
/// from the mount that holds it.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the path does not resolve or the mount list
/// cannot be read.
pub fn fs_type_name(path: &Path) -> Result<String> {
    c_path(path)?;
    let real = path
        .canonicalize()
        .map_err(|e| NodhError::destination_io(path, e))?;
    let mounts = mountinfo::read().map_err(|e| NodhError::destination_io(mountinfo::path(), e))?;
    mountinfo::containing(&mounts, &real)
        .map(|m| m.fs_type.clone())
        .ok_or_else(|| {
            NodhError::destination_io(
                path,
                std::io::Error::other("no mount in /proc/self/mountinfo holds this path"),
            )
        })
}

/// Reads capacity and free space for the filesystem containing `path`. `None` if
/// `statvfs` fails.
#[must_use]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let c = c_path(path).ok()?;
    // SAFETY: `statvfs` is a plain C struct of scalars, so an all-zero value is valid,
    // and it is read only after the call reports success.
    let mut buf: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `buf` is
    // a live `statvfs` we own exclusively.
    let rc = unsafe { libc::statvfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return None;
    }
    let frsize = buf.f_frsize;
    Some(DiskSpace {
        capacity: buf.f_blocks.saturating_mul(frsize),
        free: buf.f_bavail.saturating_mul(frsize),
    })
}

/// `FICLONE` from `linux/fs.h`: `_IOW(0x94, 9, int)`. The `libc` crate does not export
/// it. The value is the same on x86, `x86_64`, ARM and `AArch64`, the targets `nodh` builds.
const FICLONE: libc::Ioctl = 0x4004_9409;

/// Publishes `dst` as a copy-on-write clone of `src`, or reports that it cannot.
///
/// The `FICLONE` ioctl shares extents on Btrfs, XFS (with reflink) and bcachefs, so a
/// backup to a folder on the same volume costs no time and no space until one side
/// changes. As on macOS, **any** failure is `Ok(false)` and the caller copies the
/// bytes: the most common answers are `EXDEV` (another volume) and `EOPNOTSUPP` (ext4).
///
/// `dst` is created with `O_EXCL`, so an existing file is never replaced. If the clone
/// fails after that, the empty `dst` is removed again.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] only if a path contains an interior NUL.
pub fn clone_file(src: &Path, dst: &Path) -> Result<bool> {
    c_path(src)?;
    c_path(dst)?;

    // `O_NOFOLLOW`: a symlink is backed up as a link and must never be cloned through.
    let Ok(from) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(src)
    else {
        return Ok(false);
    };
    let Ok(meta) = from.metadata() else {
        return Ok(false);
    };
    if !meta.is_file() {
        return Ok(false);
    }
    let Ok(to) = OpenOptions::new().write(true).create_new(true).open(dst) else {
        return Ok(false);
    };

    // SAFETY: both descriptors are open for the duration of the call, and `FICLONE`
    // takes the source descriptor as its integer argument; it writes through no
    // pointer.
    let rc = unsafe { libc::ioctl(to.as_raw_fd(), FICLONE, from.as_raw_fd()) };
    if rc != 0 {
        drop(to);
        std::fs::remove_file(dst).ok();
        return Ok(false);
    }

    // `clonefile` on macOS copies the mode. Match it, so a staged clone is the same as a
    // staged copy until the engine applies the metadata.
    std::fs::set_permissions(dst, meta.permissions()).ok();
    Ok(true)
}

/// Writes `file`'s dirty pages to the drive and waits for them, without a cache flush:
/// `sync_file_range(WAIT_BEFORE | WRITE | WAIT_AFTER)`.
///
/// `fsync` on Linux also flushes the drive cache, which is what made a per-file sync
/// cost most of a small-file run on macOS. This keeps the bytes ordered before the
/// rename that publishes the file, and [`full_sync`] runs once per index batch, before
/// the batch commits, so the index never records a copy a full flush has not covered.
///
/// A filesystem that does not support the call (some network and FUSE filesystems)
/// falls back to `fdatasync`.
///
/// # Errors
///
/// Returns the OS error if both calls fail.
pub fn barrier_sync(file: &File) -> std::io::Result<()> {
    let flags = libc::SYNC_FILE_RANGE_WAIT_BEFORE
        | libc::SYNC_FILE_RANGE_WRITE
        | libc::SYNC_FILE_RANGE_WAIT_AFTER;
    // SAFETY: `sync_file_range` takes no pointer and only reads the descriptor, which
    // `file` keeps open for the duration of the call. Offset 0, length 0 means the
    // whole file.
    if unsafe { libc::sync_file_range(file.as_raw_fd(), 0, 0, flags) } == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS | libc::ESPIPE | libc::EOPNOTSUPP) => file.sync_data(),
        _ => Err(err),
    }
}

/// Starts writeback of `file`'s dirty pages without waiting:
/// `sync_file_range(SYNC_FILE_RANGE_WRITE)`.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn start_writeback(file: &File) -> std::io::Result<()> {
    // SAFETY: as in `barrier_sync`.
    if unsafe { libc::sync_file_range(file.as_raw_fd(), 0, 0, libc::SYNC_FILE_RANGE_WRITE) } == 0 {
        return Ok(());
    }
    Err(std::io::Error::last_os_error())
}

/// Makes every earlier write to the filesystem that holds `path` durable, drive cache
/// included: `syncfs` on an open descriptor for `path`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `path` cannot be opened or the flush fails.
pub fn full_sync(path: &Path) -> Result<()> {
    let dir = File::open(path).map_err(|e| NodhError::destination_io(path, e))?;
    // SAFETY: as in `barrier_sync`.
    if unsafe { libc::syncfs(dir.as_raw_fd()) } == -1 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nodh-os-{tag}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_temp_dir_reports_a_filesystem_type() {
        let fs_type = fs_type_name(&std::env::temp_dir()).unwrap();
        assert!(!fs_type.is_empty());
    }

    #[test]
    fn a_missing_path_is_a_destination_error() {
        let err = fs_type_name(Path::new("/definitely/not/here")).unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[test]
    fn an_interior_nul_is_rejected_not_truncated() {
        use std::ffi::OsStr;
        let err = fs_type_name(Path::new(OsStr::from_bytes(b"/tmp/a\0b"))).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }

    #[test]
    fn disk_space_reports_a_capacity() {
        let space = disk_space(&std::env::temp_dir()).unwrap();
        assert!(space.capacity > 0);
        assert!(space.free <= space.capacity);
    }

    #[test]
    fn a_clone_either_holds_the_same_bytes_or_leaves_nothing_behind() {
        // Whether the temp dir supports reflinks depends on the machine. Both answers are
        // fine; a half-made destination is not.
        let dir = scratch("clone");
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        fs::write(&src, b"some bytes").unwrap();

        if clone_file(&src, &dst).unwrap() {
            assert_eq!(fs::read(&dst).unwrap(), b"some bytes");
        } else {
            assert!(!dst.exists(), "a failed clone left {dst:?} behind");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_over_something_that_exists_never_replaces_it() {
        let dir = scratch("clonedup");
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        fs::write(&src, b"one").unwrap();
        fs::write(&dst, b"two").unwrap();

        assert!(!clone_file(&src, &dst).unwrap());
        assert_eq!(fs::read(&dst).unwrap(), b"two");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_symlink_is_not_cloned_through() {
        let dir = scratch("clonelink");
        fs::write(dir.join("target"), b"x").unwrap();
        std::os::unix::fs::symlink(dir.join("target"), dir.join("link")).unwrap();
        assert!(!clone_file(&dir.join("link"), &dir.join("copy")).unwrap());
        assert!(!dir.join("copy").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn full_sync_accepts_a_directory_and_barrier_sync_a_file() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        full_sync(dir).unwrap();
        let file = File::open(dir.join("Cargo.toml")).unwrap();
        barrier_sync(&file).unwrap();
    }

    #[test]
    fn full_sync_reports_a_missing_destination() {
        let err = full_sync(Path::new("/nonexistent-nodh-test-dir")).unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }));
    }
}
