//! Code macOS and Linux share: the POSIX calls that behave the same on both.
//!
//! Each adapter forwards to these from its own `impl Platform`, so a Unix call that
//! later needs a per-OS variant moves into that adapter without touching the others.
//!
//! Each `unsafe` block below states the invariant that makes it sound.

use crate::types::EntryStat;
use nodh_core::{NodhError, Result};
use std::ffi::{CString, OsString};
use std::fs::Metadata;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Converts a path to a NUL-terminated C string for a syscall.
///
/// Fails rather than truncating if the path contains an interior NUL — a path that
/// cannot be represented is a path the syscall would silently apply to the *wrong*
/// file.
pub(crate) fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| NodhError::Validation {
        message: format!("path contains an interior NUL byte: {}", path.display()),
    })
}

/// The `lstat` fields `std` exposes only through `MetadataExt`.
#[must_use]
pub fn entry_stat(md: &Metadata) -> EntryStat {
    EntryStat {
        mtime_ns: i128::from(md.mtime()) * 1_000_000_000 + i128::from(md.mtime_nsec()),
        ctime_ns: i128::from(md.ctime()) * 1_000_000_000 + i128::from(md.ctime_nsec()),
        atime_ns: i128::from(md.atime()) * 1_000_000_000 + i128::from(md.atime_nsec()),
        mode: md.mode(),
        uid: md.uid(),
        gid: md.gid(),
        dev: md.dev(),
        ino: md.ino(),
        nlink: md.nlink(),
    }
}

/// A path back from the raw bytes it was stored as. Every byte string is a valid Unix
/// path, so this cannot fail.
#[must_use]
pub fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes))
}

/// Sets the permission bits, following symlinks as `chmod(2)` does.
///
/// # Errors
///
/// Returns the OS error if the change is refused.
pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// Whether the group or everyone has any permission on the file.
///
/// # Errors
///
/// Returns the OS error if the file cannot be examined.
pub fn open_to_others(path: &Path) -> std::io::Result<bool> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o077 != 0)
}

/// Creates a file that only its owner can read or write.
///
/// # Errors
///
/// Returns the OS error, `AlreadyExists` included.
pub fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Creates a symbolic link at `link` that points to `target`.
///
/// # Errors
///
/// Returns the OS error, `AlreadyExists` included.
pub fn create_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Every extended attribute of `path`, sorted by name. See
/// [`crate::Platform::read_xattrs`].
#[must_use]
pub fn read_xattrs(path: &Path) -> Vec<(String, Vec<u8>)> {
    // `list`/`get`, not `list_deref`/`get_deref`: the bare variants act on the symlink
    // itself, the same no-follow rule as the `lstat` beside it.
    let Ok(names) = xattr::list(path) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Vec<u8>)> = names
        .filter_map(|name| {
            let value = xattr::get(path, &name).ok().flatten()?;
            Some((name.to_string_lossy().into_owned(), value))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Reads one extended attribute without following a symlink.
///
/// # Errors
///
/// Returns the OS error.
pub fn get_xattr(path: &Path, name: &str) -> std::io::Result<Option<Vec<u8>>> {
    xattr::get(path, name)
}

/// Sets one extended attribute without following a symlink.
///
/// # Errors
///
/// Returns the OS error.
pub fn set_xattr(path: &Path, name: &str, value: &[u8]) -> std::io::Result<()> {
    xattr::set(path, name, value)
}

/// Removes one extended attribute without following a symlink.
///
/// # Errors
///
/// Returns the OS error.
pub fn remove_xattr(path: &Path, name: &str) -> std::io::Result<()> {
    xattr::remove(path, name)
}

/// Binds a Unix socket at `path` and closes it, which leaves the socket file behind.
///
/// # Errors
///
/// Returns the OS error. `sun_path` holds 104 bytes, so a long path fails.
pub fn make_socket(path: &Path) -> std::io::Result<()> {
    std::os::unix::net::UnixListener::bind(path).map(drop)
}

/// The groups this process belongs to, from `getgroups(2)`.
///
/// Used by the capability probe: proving a filesystem *stores* ownership requires
/// changing it to something different and reading it back, and a non-root process can
/// only legally change a file's group, and only to a group it is a member of.
///
/// Returns an empty vector rather than failing — a probe with nothing to test with
/// reports "not supported", which is the safe direction to be wrong in.
#[must_use]
pub fn groups() -> Vec<u32> {
    // SAFETY: passing a null buffer with size 0 is the documented way to ask how many
    // groups there are; it writes nothing.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };

    let Ok(capacity) = libc::c_int::try_from(count) else {
        return Vec::new();
    };

    let mut buf: Vec<libc::gid_t> = vec![0; count];
    // SAFETY: `buf` has exactly `capacity` elements and `capacity` is what the call
    // above reported, so `getgroups` writes within bounds. A racing setgroups could
    // shrink the list, which returns a smaller count and leaves the tail at its
    // initialised zero — never uninitialised memory.
    let written = unsafe { libc::getgroups(capacity, buf.as_mut_ptr()) };
    match usize::try_from(written) {
        Ok(n) => {
            buf.truncate(n);
            buf
        }
        Err(_) => Vec::new(),
    }
}

/// This machine's hostname, from `gethostname(3)`.
///
/// A syscall rather than shelling out to `hostname(1)`, which is what this replaced.
/// Spawning a child process is `fork`, and a `fork` duplicates every open descriptor —
/// including any `flock` this process is holding, which then stays held until the child
/// reaches `exec`. That window is short, but it is long enough to make a run lock
/// released by one part of the program look held to another. Not spawning is the fix.
///
/// Returns `None` rather than failing: not knowing which machine wrote a backup is not
/// a reason to refuse to write one.
#[must_use]
pub fn hostname() -> Option<String> {
    // `_POSIX_HOST_NAME_MAX` is 255; the extra byte is for the terminator.
    let mut buf = vec![0_u8; 256];

    // SAFETY: `buf` is a live allocation of exactly `buf.len()` bytes that we own
    // exclusively, and `gethostname` writes at most that many into it.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
    if rc != 0 {
        return None;
    }

    // Truncation is not reported by a short name, so treat the buffer as NUL-padded and
    // stop at the first terminator, exactly as `f_fstypename` is handled above.
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]).trim().to_owned();
    if name.is_empty() { None } else { Some(name) }
}

/// Takes an exclusive advisory lock on an open file, without waiting.
///
/// `Ok(false)` means another process holds it — a normal outcome, not an error, and the
/// caller turns it into [`NodhError::FlowBusy`].
///
/// There is deliberately no unlock wrapper. `flock(2)` is released when the last
/// descriptor for the open file is closed, which the kernel does whether the process
/// exits cleanly, is `SIGKILL`ed, or has the volume yanked out from under it. Tying the
/// lock's lifetime to a [`File`] therefore makes a stale lock impossible, and removes
/// any need for pid-liveness checks or a `--force-unlock` escape hatch.
///
/// Advisory, not mandatory: it constrains other `nodh` processes, not `rm`.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if `flock` fails for a reason other than the lock
/// being held — a filesystem that does not implement locking, most likely. `path` is
/// carried only so that error can name the file.
pub fn try_lock_exclusive(file: &std::fs::File, path: &Path) -> Result<bool> {
    use std::os::fd::AsRawFd;

    // SAFETY: `file` is a live open file we hold a borrow of, so its descriptor is
    // valid for the duration of the call. `flock` touches no memory.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Ok(true);
    }

    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(NodhError::destination_io(path, err))
}

/// Sets ownership without following symlinks.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if the filesystem refuses the change — which is the
/// ordinary outcome on exFAT, and is handled by offloading rather than by failing the
/// file.
pub fn set_owner(path: &Path, uid: u32, gid: u32) -> Result<()> {
    // Read before write, as rsync's `set_file_attrs` does. A file nodh just created
    // already belongs to the user running it, which is the usual source owner too, and
    // `lstat` is a read where `lchown` is a journaled write.
    if let Ok(md) = std::fs::symlink_metadata(path)
        && md.uid() == uid
        && md.gid() == gid
    {
        return Ok(());
    }
    let c = c_path(path)?;
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `lchown`
    // writes nothing through it.
    let rc = unsafe { libc::lchown(c.as_ptr(), uid, gid) };
    if rc != 0 {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }
    Ok(())
}

/// Splits nanoseconds since the epoch into a `timespec`.
///
/// Saturates rather than failing: one file with an absurd timestamp should not abort a
/// backup of a million others. `div_euclid`/`rem_euclid` rather than `/` and `%` so a
/// pre-epoch timestamp yields a non-negative nanosecond part, which is what `timespec`
/// requires.
pub(crate) fn to_timespec(ns: i128) -> libc::timespec {
    let secs = i64::try_from(ns.div_euclid(1_000_000_000)).unwrap_or(if ns.is_negative() {
        i64::MIN
    } else {
        i64::MAX
    });
    let nanos = i64::try_from(ns.rem_euclid(1_000_000_000)).unwrap_or(0);
    libc::timespec {
        tv_sec: secs,
        tv_nsec: nanos,
    }
}

/// Turns the exit status of an opener command (`open`, `xdg-open`) into a result, so a
/// file with no app for its type reports an error instead of failing silently.
pub fn status_ok(program: &str, status: std::process::ExitStatus) -> std::io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{program} exited with {status}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_hostname_comes_back_without_a_subprocess() {
        let name = hostname().expect("gethostname should answer");
        assert!(!name.is_empty());
        assert!(!name.contains('\0'), "the NUL padding leaked into {name:?}");
        assert_eq!(
            name.trim(),
            name,
            "trailing whitespace leaked into {name:?}"
        );
    }

    /// Retries a lock briefly, the way `nodh_engine::runlock` does.
    ///
    /// `fork` duplicates every open descriptor, and a `flock` lives on the description
    /// rather than the descriptor — so a child spawned by *another* test in this process
    /// keeps this test's lock held until it `exec`s, no matter that the parent closed its
    /// copy. The window is under a millisecond; five attempts over 100ms clears it while
    /// still failing loudly if the lock is genuinely stuck.
    fn relocks_within(file: &fs::File, path: &std::path::Path) -> bool {
        for attempt in 0..5 {
            if try_lock_exclusive(file, path).unwrap() {
                return true;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        false
    }

    #[test]
    fn a_second_lock_on_one_file_is_refused_and_released_on_close() {
        // Two descriptors, one file — the same thing two `nodh` processes see. The second
        // must be told no, and closing the first must let it through, because that is
        // the whole reason there is no stale-lock handling anywhere in the codebase.
        let path = std::env::temp_dir().join(format!("nodh-sys-lock-{}", std::process::id()));
        fs::write(&path, b"").unwrap();

        let first = fs::File::open(&path).unwrap();
        assert!(try_lock_exclusive(&first, &path).unwrap());

        let second = fs::File::open(&path).unwrap();
        assert!(
            !try_lock_exclusive(&second, &path).unwrap(),
            "a held lock must be reported as held, not taken twice"
        );

        drop(first);
        assert!(
            relocks_within(&second, &path),
            "closing the holder must release the lock"
        );

        drop(second);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn a_path_survives_the_byte_round_trip_even_when_not_utf8() {
        let raw = b"photos/\xff\xfe.jpg".to_vec();
        let path = path_from_bytes(raw.clone());
        assert_eq!(crate::path_bytes(&path).as_ref(), raw.as_slice());
    }

    #[test]
    fn entry_stat_reads_what_metadata_ext_reports() {
        let path = std::env::temp_dir().join(format!("nodh-os-stat-{}", std::process::id()));
        fs::write(&path, b"x").unwrap();
        set_mode(&path, 0o640).unwrap();
        let md = fs::symlink_metadata(&path).unwrap();
        let st = entry_stat(&md);
        assert_eq!(st.mode & 0o777, 0o640);
        assert_eq!(st.ino, md.ino());
        assert_eq!(st.nlink, 1);
        assert_eq!(
            st.mtime_ns,
            i128::from(md.mtime()) * 1_000_000_000 + i128::from(md.mtime_nsec())
        );
        fs::remove_file(&path).ok();
    }

    #[test]
    fn a_symlink_points_at_its_target() {
        let dir = std::env::temp_dir().join(format!("nodh-os-link-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("link");
        fs::remove_file(&link).ok();
        create_symlink(Path::new("target.txt"), &link).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("target.txt"));
        assert!(create_symlink(Path::new("other"), &link).is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn timestamps_convert_without_panicking_at_the_extremes() {
        assert_eq!(to_timespec(0).tv_sec, 0);
        assert_eq!(to_timespec(1_500_000_000).tv_nsec, 500_000_000);
        // Euclidean, so a pre-epoch value still yields a non-negative nanosecond part,
        // which is what `timespec` requires.
        assert_eq!(to_timespec(-1).tv_sec, -1);
        assert_eq!(to_timespec(-1).tv_nsec, 999_999_999);
        // Absurd values saturate rather than aborting a million-file run.
        let _ = to_timespec(i128::MAX);
        let _ = to_timespec(i128::MIN);
    }
}
