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

/// The file-type bits of `st_mode`, as `u32` on every OS.
///
/// POSIX fixes these values, but `mode_t` is `u16` on macOS and `u32` on Linux, so code
/// that reads a mode from `std` (always `u32`) would otherwise need a cast per OS.
pub mod mode {
    /// Mask for the file-type bits.
    pub const S_IFMT: u32 = 0o170_000;
    /// Socket.
    pub const S_IFSOCK: u32 = 0o140_000;
    /// Symbolic link.
    pub const S_IFLNK: u32 = 0o120_000;
    /// Regular file.
    pub const S_IFREG: u32 = 0o100_000;
    /// Block device.
    pub const S_IFBLK: u32 = 0o060_000;
    /// Directory.
    pub const S_IFDIR: u32 = 0o040_000;
    /// Character device.
    pub const S_IFCHR: u32 = 0o020_000;
    /// FIFO.
    pub const S_IFIFO: u32 = 0o010_000;
}

#[cfg(test)]
mod tests {
    use super::mode;

    #[test]
    #[allow(clippy::useless_conversion)]
    fn the_mode_bits_match_the_os_headers() {
        let pairs = [
            (mode::S_IFMT, u32::from(libc::S_IFMT)),
            (mode::S_IFSOCK, u32::from(libc::S_IFSOCK)),
            (mode::S_IFLNK, u32::from(libc::S_IFLNK)),
            (mode::S_IFREG, u32::from(libc::S_IFREG)),
            (mode::S_IFBLK, u32::from(libc::S_IFBLK)),
            (mode::S_IFDIR, u32::from(libc::S_IFDIR)),
            (mode::S_IFCHR, u32::from(libc::S_IFCHR)),
            (mode::S_IFIFO, u32::from(libc::S_IFIFO)),
        ];
        for (ours, os) in pairs {
            assert_eq!(ours, os);
        }
    }
}
