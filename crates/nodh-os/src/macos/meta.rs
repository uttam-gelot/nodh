//! Metadata `std` does not expose on macOS: BSD flags and the birthtime.

use crate::types::{ExtraStat, TimesApplied};
use crate::unix::{c_path, to_timespec};
use nodh_core::{NodhError, Result};
use std::path::Path;

/// Reads the metadata `std` leaves out, without following symlinks.
///
/// `lstat` rather than `stat`: a symlink is backed up as a link, so its own flags and
/// birthtime are what belong in the index, not its target's.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if `lstat` fails.
pub fn extra_stat(path: &Path) -> Result<ExtraStat> {
    let c = c_path(path)?;
    // SAFETY: as above — `stat` is a scalar C struct, read only after success.
    let mut buf: libc::stat = unsafe { std::mem::zeroed() };

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call, and `buf`
    // is a live `stat` we own exclusively.
    let rc = unsafe { libc::lstat(c.as_ptr(), &raw mut buf) };
    if rc != 0 {
        return Err(NodhError::source_io(path, std::io::Error::last_os_error()));
    }

    let btime_ns = birthtime_ns(&buf);
    Ok(ExtraStat {
        bsd_flags: buf.st_flags,
        btime_ns,
        win_attrs: None,
    })
}

/// Mask of the BSD flags an ordinary user is allowed to set.
///
/// `UF_SETTABLE` from `sys/stat.h`. The `SF_*` half above it needs root, so copying a
/// source file's full `st_flags` onto a destination fails with `EPERM` for anything
/// carrying one — see [`lchflags`], which retries with this mask rather than giving up
/// on the user-settable flags because a super-user one was also present.
const UF_SETTABLE: u32 = 0x0000_ffff;

// `lchflags` is in libSystem but not in the `libc` crate. It is the no-follow variant
// of `chflags`, which matters because a symlink can carry `UF_HIDDEN` of its own.
unsafe extern "C" {
    fn lchflags(path: *const libc::c_char, flags: libc::c_uint) -> libc::c_int;
}

/// Sets the BSD flags without following symlinks.
///
/// A source file carrying an `SF_*` flag cannot have it reproduced by a non-root
/// process, so a rejected write is retried with only the user-settable bits. Losing
/// `SF_ARCHIVED` while keeping `UF_HIDDEN` is a better outcome than losing both.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] if even the user-settable bits are refused.
pub fn set_flags(path: &Path, flags: u32) -> Result<()> {
    let c = c_path(path)?;

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call.
    if unsafe { lchflags(c.as_ptr(), flags) } == 0 {
        return Ok(());
    }

    let user_only = flags & UF_SETTABLE;
    if user_only != flags {
        // SAFETY: as above.
        if unsafe { lchflags(c.as_ptr(), user_only) } == 0 {
            return Ok(());
        }
    }

    Err(NodhError::destination_io(
        path,
        std::io::Error::last_os_error(),
    ))
}

/// Applies an entry's timestamps without following symlinks.
///
/// Two calls rather than one, because no single syscall does both: `utimensat` sets
/// mtime and atime with nanosecond precision but has no concept of a birthtime, and
/// `setattrlist` with `ATTR_CMN_CRTIME` is the only way to set one. The birthtime goes
/// first — it is the one an already-set mtime does not disturb.
///
/// Neither failure is an error. exFAT stores no birthtime at all and rounds mtime to
/// 10 ms; that is a property of the volume, reported back for the caller to record as
/// an offload, not a reason to fail the file.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL.
pub fn set_times(
    path: &Path,
    mtime_ns: i128,
    atime_ns: i128,
    btime_ns: Option<i128>,
) -> Result<TimesApplied> {
    let c = c_path(path)?;

    let created = match btime_ns {
        None => true,
        Some(ns) => {
            let mut list: libc::attrlist = libc::attrlist {
                bitmapcount: libc::ATTR_BIT_MAP_COUNT,
                reserved: 0,
                commonattr: libc::ATTR_CMN_CRTIME,
                volattr: 0,
                dirattr: 0,
                fileattr: 0,
                forkattr: 0,
            };
            let mut ts = to_timespec(ns);

            // SAFETY: `c` outlives the call; `list` describes exactly one attribute and
            // `ts` is a live `timespec` of exactly the size passed, which is the buffer
            // contract `setattrlist` documents for `ATTR_CMN_CRTIME`.
            let rc = unsafe {
                libc::setattrlist(
                    c.as_ptr(),
                    std::ptr::from_mut(&mut list).cast(),
                    std::ptr::from_mut(&mut ts).cast(),
                    std::mem::size_of::<libc::timespec>(),
                    libc::FSOPT_NOFOLLOW,
                )
            };
            rc == 0
        }
    };

    // Order is [atime, mtime], as `utimensat` specifies.
    let times = [to_timespec(atime_ns), to_timespec(mtime_ns)];
    // SAFETY: `c` outlives the call and `times` is a live two-element array, which is
    // what `utimensat` reads.
    let rc = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            times.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };

    Ok(TimesApplied {
        modified: rc == 0,
        created,
    })
}

/// Extracts `st_birthtime` as nanoseconds, or `None` where the filesystem has none.
///
/// exFAT reports zero here rather than an error, which is indistinguishable from "the
/// epoch" — so zero is treated as absent. A file genuinely created at midnight on
/// 1 January 1970 is not a case worth preserving over the exFAT one.
fn birthtime_ns(st: &libc::stat) -> Option<i128> {
    let secs = i128::from(st.st_birthtime);
    let nsecs = i128::from(st.st_birthtime_nsec);
    if secs <= 0 && nsecs == 0 {
        None
    } else {
        Some(secs * 1_000_000_000 + nsecs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn extra_stat_reads_flags_and_birthtime() {
        let path = std::env::temp_dir().join(format!("nodh-sys-{}.txt", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let extra = extra_stat(&path).unwrap();
        assert_eq!(
            extra.bsd_flags, 0,
            "a freshly written file has no BSD flags set"
        );
        assert!(extra.btime_ns.is_some(), "APFS records a birthtime");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn extra_stat_does_not_follow_symlinks() {
        let dir = std::env::temp_dir().join(format!("nodh-sys-link-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("dangling");
        fs::remove_file(&link).ok();
        std::os::unix::fs::symlink("/nonexistent/target", &link).unwrap();

        // `stat` would fail here because the target is missing; `lstat` succeeds.
        assert!(extra_stat(&link).is_ok(), "extra_stat must lstat, not stat");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn setting_times_preserves_nanoseconds_and_the_birthtime() {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("nodh-sys-times-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        let mtime = 1_786_106_096_123_456_789_i128;
        let btime = 1_600_000_000_987_654_321_i128;
        let applied = set_times(&path, mtime, mtime, Some(btime)).unwrap();
        assert!(applied.modified, "utimensat refused the modification time");

        let md = fs::symlink_metadata(&path).unwrap();
        assert_eq!(md.mtime(), 1_786_106_096);
        assert_eq!(
            md.mtime_nsec(),
            123_456_789,
            "nanoseconds were lost; APFS stores them"
        );
        if applied.created {
            assert_eq!(extra_stat(&path).unwrap().btime_ns, Some(btime));
        }

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_super_user_flag_does_not_cost_the_user_settable_ones() {
        // A source file carrying SF_ARCHIVED cannot have it reproduced without root.
        // Giving up entirely would also drop UF_HIDDEN, which is reproducible.
        const UF_HIDDEN: u32 = 0x0000_8000;
        const SF_ARCHIVED: u32 = 0x0001_0000;

        let dir = std::env::temp_dir().join(format!("nodh-sys-flags-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        set_flags(&path, UF_HIDDEN | SF_ARCHIVED).unwrap();

        let stored = extra_stat(&path).unwrap().bsd_flags;
        assert_eq!(stored & UF_HIDDEN, UF_HIDDEN, "got {stored:#x}");

        // Clear it again so the temp dir can be removed.
        set_flags(&path, 0).ok();
        fs::remove_dir_all(&dir).ok();
    }
}
