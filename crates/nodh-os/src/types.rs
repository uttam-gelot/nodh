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
    /// The Windows attributes `nodh` keeps (see `nodh_core::Meta::win_attrs`). `None`
    /// on other OSes.
    pub win_attrs: Option<u32>,
}

/// The per-entry metadata every OS can report, read from one `lstat` or its equivalent.
///
/// Unix reads these straight from `std::os::unix::fs::MetadataExt`. An OS without a
/// field fills in the value the rest of `nodh` already treats as "none": a mode built
/// from the file type, uid and gid 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryStat {
    /// Last modification, nanoseconds since the Unix epoch.
    pub mtime_ns: i128,
    /// Last status change, nanoseconds since the Unix epoch. The change-detection key.
    pub ctime_ns: i128,
    /// Last access, nanoseconds since the Unix epoch.
    pub atime_ns: i128,
    /// `st_mode`, file-type bits included.
    pub mode: u32,
    /// Owning user id.
    pub uid: u32,
    /// Owning group id.
    pub gid: u32,
    /// The device, or volume, the entry sits on.
    pub dev: u64,
    /// The inode, or file id, within that device.
    pub ino: u64,
    /// Hard link count.
    pub nlink: u64,
}

/// One entry of a folder, read by a whole-folder call (see
/// [`crate::Platform::read_dir_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirEntryStat {
    /// Size in bytes. `0` for a folder or a link.
    pub size: u64,
    /// The fields an `lstat` gives.
    pub stat: EntryStat,
    /// The fields only an OS call beyond `lstat` gives.
    pub extra: ExtraStat,
    /// The bytes are not on this computer: a cloud file that reading would download.
    pub cloud_placeholder: bool,
}

/// One folder's entries in the order the OS listed them: each name, with its
/// metadata or the error that stopped the read of that entry.
pub type DirListing = Vec<(std::ffi::OsString, std::io::Result<DirEntryStat>)>;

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

/// How the desktop app puts its bundled command-line tool on `PATH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliInstall {
    /// A symlink in `~/.local/bin` that points at the bundled tool.
    Symlink,
    /// The app folder, which holds the tool, added to the user `PATH`. Windows,
    /// where a symlink needs Developer Mode or administrator rights.
    UserPath,
}

#[cfg(all(test, unix))]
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

/// The job the operating system starts once an hour to run `nodh schedule run-due`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleJob {
    /// The full path of the `nodh` program the job starts.
    ///
    /// A full path, not `nodh`: a job started by the operating system does not read the
    /// shell's `PATH`.
    pub exe: std::path::PathBuf,
    /// The catalog folder the job uses, passed on as `NODH_INDEX_DIR`.
    ///
    /// `None` uses the default folder. Set it when the command that installs the job
    /// uses another catalog, so the job backs up the same flows.
    pub index_dir: Option<std::path::PathBuf>,
}
