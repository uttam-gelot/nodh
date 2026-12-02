//! Plain data the adapters return. No OS code, so every OS shares these.

/// Capacity and free space for the filesystem containing `path`, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Total size of the filesystem.
    pub capacity: u64,
    /// Space available to this (non-superuser) process — `f_bavail`, not `f_bfree`,
    /// since `f_bfree` includes space reserved for root and would overstate what a
    /// backup running as the logged-in user can actually write.
    pub free: u64,
}

/// `lstat(2)` results that `std::fs::Metadata` does not expose.
///
/// `std` gives size, mode, uid, gid, timestamps and inode, but not the BSD flags and
/// not a reliable birthtime. Both matter: `UF_HIDDEN` and `UF_IMMUTABLE` are real
/// user-visible state, and `chflags uchg` on a restored file has to come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraStat {
    /// `st_flags` — the BSD flags.
    pub bsd_flags: u32,
    /// `st_birthtime` in nanoseconds, when the filesystem records one.
    pub btime_ns: Option<i128>,
}

/// Which timestamps a [`set_times`] call managed to store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimesApplied {
    /// The modification and access times were stored.
    pub modified: bool,
    /// The birthtime was stored, or there was none to store.
    pub created: bool,
}

impl TimesApplied {
    /// Whether every requested timestamp went in.
    #[must_use]
    pub fn is_complete(self) -> bool {
        self.modified && self.created
    }
}
