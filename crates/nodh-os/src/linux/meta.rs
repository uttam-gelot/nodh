//! Metadata on Linux: no BSD flags, and a birthtime that cannot be set.

use crate::types::{ExtraStat, TimesApplied};
use crate::unix::{c_path, to_timespec};
use nodh_core::{NodhError, Result};
use std::path::Path;

/// Reads the metadata `std` leaves out, without following symlinks.
///
/// Linux has no BSD flags, so `bsd_flags` is 0. `btime_ns` is always `None`, even where
/// `statx` could read a birthtime. No Linux filesystem lets a process set one, so a
/// recorded birthtime could never be restored to a Linux disk, and every file backed up
/// from Linux to Linux would carry it as an offloaded field in the sidecar. Not
/// recording it costs nothing a Linux restore could use.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the entry cannot be inspected, and
/// [`NodhError::Validation`] if the path contains an interior NUL.
pub fn extra_stat(path: &Path) -> Result<ExtraStat> {
    c_path(path)?;
    std::fs::symlink_metadata(path).map_err(|e| NodhError::source_io(path, e))?;
    Ok(ExtraStat {
        bsd_flags: 0,
        btime_ns: None,
        win_attrs: None,
    })
}

/// Accepts `0`, the only flag value Linux can store. Any other value is refused, so the
/// caller records the flags as offloaded.
///
/// # Errors
///
/// Returns [`NodhError::Destination`] for a non-zero `flags`.
pub fn set_flags(path: &Path, flags: u32) -> Result<()> {
    if flags == 0 {
        return Ok(());
    }
    Err(NodhError::destination_io(
        path,
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Linux does not store BSD file flags",
        ),
    ))
}

/// Applies mtime and atime with `utimensat`, without following symlinks.
///
/// A birthtime is reported as not applied: no Linux filesystem lets a process set one.
/// A failure is reported back, not raised, the same as on macOS.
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
        created: btime_ns.is_none(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn extra_stat_has_no_flags_and_no_birthtime() {
        let path = std::env::temp_dir().join(format!("nodh-os-meta-{}", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let extra = extra_stat(&path).unwrap();
        assert_eq!(extra.bsd_flags, 0);
        assert_eq!(extra.btime_ns, None);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn extra_stat_on_a_missing_path_is_a_source_error() {
        let err = extra_stat(Path::new("/definitely/not/here")).unwrap_err();
        assert!(matches!(err, NodhError::Source { .. }), "{err}");
    }

    #[test]
    fn zero_flags_are_accepted_and_others_refused() {
        let path = Path::new("/tmp");
        assert!(set_flags(path, 0).is_ok());
        assert!(set_flags(path, 0x8000).is_err());
    }

    #[test]
    fn setting_times_keeps_nanoseconds_and_reports_the_birthtime_as_lost() {
        let path = std::env::temp_dir().join(format!("nodh-os-times-{}", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let mtime = 1_600_000_000_123_456_789_i128;
        let applied = set_times(&path, mtime, mtime, Some(1_500_000_000_000_000_000)).unwrap();
        assert!(applied.modified);
        assert!(!applied.created);
        let meta = fs::metadata(&path).unwrap();
        assert_eq!(
            i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
            mtime
        );
        assert!(set_times(&path, mtime, mtime, None).unwrap().is_complete());
        fs::remove_file(&path).ok();
    }
}
