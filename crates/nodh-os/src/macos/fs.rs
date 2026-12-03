//! Filesystem identity, space, copy-on-write clones and durability on macOS.

use crate::types::DiskSpace;
use crate::unix::c_path;
use nodh_core::{NodhError, Result};
use std::path::Path;

/// Reads the filesystem type name for `path` — `"apfs"`, `"exfat"`, `"hfs"`, `"smbfs"`.
///
/// This is the first thing `nodh init` learns about a destination, and it is what makes
/// the capability report say "exFAT" rather than "some filesystem".
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `statfs` fails, typically because the path does
/// not exist or the volume was unmounted between the check and the call.
pub fn fs_type_name(path: &Path) -> Result<String> {
    let c = c_path(path)?;
    // SAFETY: `statfs` is a plain C struct of scalars and fixed-size arrays, so an
    // all-zero bit pattern is a valid (if meaningless) value; we only read it after
    // the call reports success.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `buf`
    // is a live, correctly-aligned `statfs` we own exclusively. `statfs` writes only
    // within it.
    let rc = unsafe { libc::statfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }

    // `f_fstypename` is a fixed-size, NUL-padded `[c_char; MFSTYPENAMELEN]`.
    let bytes: Vec<u8> = buf
        .f_fstypename
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| u8::try_from(c).unwrap_or(b'?'))
        .collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads capacity and free space for the filesystem containing `path`.
///
/// `None` if `statfs` fails — typically the path does not exist or the volume was
/// unmounted between the check and the call. Best-effort, the way [`volume_uuid`] is:
/// a device listing that can't answer this for one volume should still show the rest.
#[must_use]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let c = c_path(path).ok()?;
    // SAFETY: as in `fs_type_name` — a scalar C struct, read only after success.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };

    // SAFETY: `c` outlives the call, and `buf` is a live `statfs` we own exclusively.
    let rc = unsafe { libc::statfs(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return None;
    }

    let bsize = u64::from(buf.f_bsize);
    Some(DiskSpace {
        capacity: buf.f_blocks.saturating_mul(bsize),
        free: buf.f_bavail.saturating_mul(bsize),
    })
}

/// `CLONE_NOFOLLOW` from `sys/clonefile.h`, which the `libc` crate does not re-export.
///
/// A symlink is backed up as a link, so cloning one must clone the link and not reach
/// through to whatever it points at — the same reason everything else here uses `lstat`
/// and the `_link_np` ACL calls.
const CLONE_NOFOLLOW: u32 = 0x0001;

/// `CLONE_NOOWNERCOPY`, likewise.
///
/// Without it a clone tries to reproduce the source's uid and gid, and a non-root process
/// cloning a file it can read but does not own gets `EPERM`. The engine applies ownership
/// itself, through [`set_owner`], only when the destination's capabilities say it sticks —
/// so having `clonefile` attempt it as well can only turn a working copy into a failure.
const CLONE_NOOWNERCOPY: u32 = 0x0002;

/// Publishes `dst` as a copy-on-write clone of `src`, or reports that it cannot.
///
/// On a single APFS volume this shares extents instead of copying bytes: the call is
/// effectively free and the destination costs no additional space until one side is
/// written to. It is the reason a backup into a folder on the same disk should not take
/// as long as one onto an external drive.
///
/// **Any** failure is `Ok(false)`, not an error. A clone is an optimisation, and the
/// caller's answer to "it did not work" is always the same: copy the bytes instead. Making
/// it an error would be worse than useless, because this call cannot tell which side is at
/// fault — `EACCES` here means the *source* could not be read, and reporting that as a
/// destination failure sends the operator to check the wrong drive. The copy path tries
/// the same two files and produces an error that names the right one.
///
/// The reasons this returns `false` in practice: a different volume (`EXDEV`), a
/// filesystem without copy-on-write (`ENOTSUP`), something that is not a regular file
/// (`EINVAL`), an unreadable source (`EACCES`), a full disk (`ENOSPC`).
///
/// `dst` must not already exist: `clonefile` refuses to replace anything, which is exactly
/// the property a staging slot already has.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] only if a path contains an interior NUL, which is a
/// path no syscall can be given safely.
pub fn clone_file(src: &Path, dst: &Path) -> Result<bool> {
    let from = c_path(src)?;
    let to = c_path(dst)?;

    // SAFETY: both are valid NUL-terminated strings that outlive the call, and
    // `clonefile` writes nothing through either pointer.
    let rc = unsafe {
        libc::clonefile(
            from.as_ptr(),
            to.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    Ok(rc == 0)
}

/// Makes `file`'s data and metadata reach the drive, in order, without waiting for the
/// drive to flush its cache: `fcntl(F_BARRIERFSYNC)` on macOS.
///
/// On macOS `File::sync_all` is `F_FULLFSYNC`, which empties the whole drive cache and
/// costs about 7 ms on an internal SSD (more on a USB disk). Paid per file, that was
/// most of a small-file backup. A barrier keeps the write order instead, and
/// [`full_sync`] runs once per index batch, before the batch commits, so the index never
/// records a copy that a full flush has not covered.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn barrier_sync(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: `fcntl` with `F_BARRIERFSYNC` takes no pointer argument and only reads
    // the descriptor, which `file` keeps open for the duration of the call.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

// `sync_volume_np` and its flags, from `<unistd.h>`. The `libc` crate has neither.
unsafe extern "C" {
    fn sync_volume_np(path: *const libc::c_char, flags: libc::c_int) -> libc::c_int;
}
/// Ask the drive to empty its cache too, as `F_FULLFSYNC` does.
const SYNC_VOLUME_FULLSYNC: libc::c_int = 0x01;
/// Return only once the writes are done.
const SYNC_VOLUME_WAIT: libc::c_int = 0x02;

/// Writes every file's cached data on the volume that holds `path` to the drive, then
/// empties the drive cache, and waits for both: `sync_volume_np`.
///
/// [`full_sync`] covers only writes a [`barrier_sync`] already sent to the drive. This
/// also covers files that never got one, which is what lets a run skip the per-file
/// wait and still commit its index only for bytes on the drive. Measured on an M4 Pro
/// SSD: 0.12 s for 5,000 small files, against 0.6 s for one barrier per file.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the call fails. There is no fallback: a caller
/// that skipped the per-file waits has nothing else that covers those files.
pub fn flush_volume(path: &Path) -> Result<()> {
    let c = c_path(path)?;
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, which only
    // reads it.
    let rc = unsafe { sync_volume_np(c.as_ptr(), SYNC_VOLUME_FULLSYNC | SYNC_VOLUME_WAIT) };
    if rc != 0 {
        // The call returns the error number itself rather than setting `errno`.
        return Err(NodhError::destination_io(
            path,
            std::io::Error::from_raw_os_error(rc),
        ));
    }
    Ok(())
}

/// Empties the drive cache of the volume that holds `path`: `fcntl(F_FULLFSYNC)` on an
/// open descriptor for `path`.
///
/// The flush is per device, not per file, so one call covers every earlier
/// [`barrier_sync`] on the same volume.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `path` cannot be opened or the flush fails.
pub fn full_sync(path: &Path) -> Result<()> {
    use std::os::fd::AsRawFd;
    let dir = std::fs::File::open(path).map_err(|e| NodhError::destination_io(path, e))?;
    // SAFETY: as in `barrier_sync`.
    if unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_FULLFSYNC) } == -1 {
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

    #[test]
    fn flush_volume_works_on_the_temp_dir_and_fails_on_a_missing_path() {
        flush_volume(&std::env::temp_dir()).unwrap();
        assert!(flush_volume(Path::new("/definitely/not/here")).is_err());
    }

    #[test]
    fn the_temp_dir_reports_a_filesystem_type() {
        let fs_type = fs_type_name(&std::env::temp_dir()).unwrap();
        assert!(!fs_type.is_empty(), "statfs returned an empty type name");
        // On a modern Mac /tmp is APFS; on CI it may differ, so only assert shape.
        assert!(
            fs_type.chars().all(|c| c.is_ascii_alphanumeric()),
            "got {fs_type:?}"
        );
    }

    #[test]
    fn statfs_on_a_missing_path_is_a_destination_error() {
        let err = fs_type_name(Path::new("/definitely/not/here")).unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[test]
    fn an_interior_nul_is_rejected_not_truncated() {
        use std::ffi::OsStr;
        let path = Path::new(OsStr::from_bytes(b"/tmp/a\0b"));
        let err = fs_type_name(path).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
    }

    #[test]
    fn a_clone_holds_the_same_bytes_without_writing_them() {
        let dir = std::env::temp_dir().join(format!("nodh-sys-clone-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        let body: Vec<u8> = (0..100_000)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        fs::write(&src, &body).unwrap();

        assert!(clone_file(&src, &dst).unwrap(), "APFS should clone");
        assert_eq!(fs::read(&dst).unwrap(), body);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_over_something_that_exists_never_replaces_it() {
        // The property a staging slot relies on. `clonefile` will not replace a file, so
        // a name collision can never silently destroy a previous run's partial.
        let dir = std::env::temp_dir().join(format!("nodh-sys-clonedup-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        let dst = dir.join("dst.bin");
        fs::write(&src, b"one").unwrap();
        fs::write(&dst, b"two").unwrap();

        assert!(!clone_file(&src, &dst).unwrap());
        assert_eq!(
            fs::read(&dst).unwrap(),
            b"two",
            "the target was overwritten"
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_source_is_not_cloned_and_is_not_a_destination_error() {
        // The classification that matters. `clonefile` returns `EACCES` when the *source*
        // cannot be read, and calling that a destination failure would send the operator
        // to check the wrong drive. Handing back to the copy path is what produces an
        // error naming the file that actually could not be read.
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("nodh-sys-clonenoread-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("locked.bin");
        fs::write(&src, b"secret").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o000)).unwrap();

        let out = clone_file(&src, &dir.join("clone.bin"));

        fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).ok();
        assert!(matches!(out, Ok(false)), "{out:?}");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_a_directory_is_not_supported_rather_than_an_error() {
        // `clonefile` can clone a directory tree, but a staging slot is a file and the
        // engine only ever asks about regular files. What matters is that whatever this
        // answers, it is not a hard error that would fail the entry.
        let dir = std::env::temp_dir().join(format!("nodh-sys-clonedir-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        let out = clone_file(&dir.join("sub"), &dir.join("copy"));
        assert!(out.is_ok(), "{out:?}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cloning_across_volumes_reports_not_supported() {
        // `/dev` is a devfs mount, so a clone from it can only ever be cross-device. The
        // answer has to be `Ok(false)` and not an error, because that is the answer the
        // engine turns into "copy the bytes instead".
        let dst = std::env::temp_dir().join(format!("nodh-sys-clonexdev-{}", std::process::id()));
        fs::remove_file(&dst).ok();
        assert!(!clone_file(Path::new("/dev/null"), &dst).unwrap());
        fs::remove_file(&dst).ok();
    }

    #[test]
    fn full_sync_accepts_a_directory_and_barrier_sync_a_file() {
        // `LocalSink::flush_durable` passes the destination root, a directory.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        full_sync(dir).unwrap();
        let file = std::fs::File::open(dir.join("Cargo.toml")).unwrap();
        barrier_sync(&file).unwrap();
    }

    #[test]
    fn full_sync_reports_a_missing_destination() {
        let err = full_sync(Path::new("/nonexistent-nodh-test-dir")).unwrap_err();
        assert!(matches!(err, NodhError::Destination { .. }));
    }
}
