//! Source-side file metadata, captured at copy time.
//!
//! Everything here mirrors what `lstat(2)` reports plus the macOS extras (`btime`,
//! BSD flags). It is recorded in the index because the destination filesystem may be
//! unable to hold it — an exFAT drive stores no modes, no ownership, no xattrs.

use std::path::PathBuf;

/// What kind of thing an entry is.
///
/// The discriminants are persisted in `files.kind`, so they are fixed. Adding a kind
/// means appending a variant, never renumbering an existing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EntryKind {
    /// A regular file.
    File = 0,
    /// A directory.
    Dir = 1,
    /// A symbolic link. The target is stored separately, never followed.
    Symlink = 2,
    /// A named pipe.
    Fifo = 3,
    /// A unix domain socket.
    Socket = 4,
    /// A block or character device node.
    Device = 5,
}

impl EntryKind {
    /// The stable public name of this kind.
    ///
    /// The CLI's `--json` stream and the MCP server both carry it, and scripts match on
    /// it, so a rename is a breaking change.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Dir => "dir",
            Self::Symlink => "link",
            Self::Fifo => "fifo",
            Self::Socket => "socket",
            Self::Device => "device",
        }
    }

    /// The integer written to `files.kind`.
    #[must_use]
    pub fn as_i64(self) -> i64 {
        self as i64
    }

    /// Reads back a value previously written by [`EntryKind::as_i64`].
    ///
    /// Returns `None` for an unknown discriminant, which means the index was written
    /// by a newer `nodh` than the one reading it.
    #[must_use]
    pub fn from_i64(value: i64) -> Option<Self> {
        match value {
            0 => Some(Self::File),
            1 => Some(Self::Dir),
            2 => Some(Self::Symlink),
            3 => Some(Self::Fifo),
            4 => Some(Self::Socket),
            5 => Some(Self::Device),
            _ => None,
        }
    }
}

/// Where a file is in the copy lifecycle.
///
/// This plus `bytes_done` and `staged_name` is the entire resume machinery — a run
/// that is interrupted resumes by re-reading these, not by replaying a log of intent.
/// Together they are written by the copy loop's checkpoint, once per 64 MiB of a file
/// large enough to reach one, and cleared by the write that records the finished copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FileState {
    /// Known to need copying, not started.
    Pending = 0,
    /// A copy is in flight, or was when the process last wrote this row.
    ///
    /// `staged_name` names the slot holding the bytes and `bytes_done` says how many of
    /// them are durable there. Nothing else about the row can be trusted while it says
    /// this: the hash is whatever an earlier copy left, because the current one has not
    /// reached its last byte.
    Copying = 1,
    /// Bytes are written and renamed into place, but not re-read.
    Copied = 2,
    /// Re-read from the destination and confirmed by hash. The only state that
    /// permits deleting the source.
    Verified = 3,
    /// The last attempt failed; `files.error` holds why.
    Failed = 4,
    /// Copied, verified, and then removed from the source by `--delete-source`.
    DeletedFromSource = 5,
}

impl FileState {
    /// The stable public name of this state.
    ///
    /// As [`EntryKind::label`]: a public name, so a rename is a breaking change.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Copying => "copying",
            Self::Copied => "copied",
            Self::Verified => "verified",
            Self::Failed => "failed",
            Self::DeletedFromSource => "gone",
        }
    }

    /// The integer written to `files.state`.
    #[must_use]
    pub fn as_i64(self) -> i64 {
        self as i64
    }

    /// Reads back a value previously written by [`FileState::as_i64`].
    #[must_use]
    pub fn from_i64(value: i64) -> Option<Self> {
        match value {
            0 => Some(Self::Pending),
            1 => Some(Self::Copying),
            2 => Some(Self::Copied),
            3 => Some(Self::Verified),
            4 => Some(Self::Failed),
            5 => Some(Self::DeletedFromSource),
            _ => None,
        }
    }
}

/// Metadata for one source entry, as reported by `lstat(2)`.
///
/// Timestamps are `i128` nanoseconds: `i64` nanoseconds overflows in 2262, and APFS
/// stores nanosecond precision that a `SystemTime` round-trip through seconds loses.
///
/// `ctime_ns` is the primary change-detection field, not `mtime_ns`. `ctime` is
/// kernel-controlled and cannot be set from userspace; `mtime` can be set by
/// `touch -t`, unzip, installers and rsync. A tool keyed on `mtime` silently skips
/// files those tools touched, forever.
///
/// This is `Clone` rather than `Copy` because it carries the extended attributes and
/// the ACL. Holding them here rather than fetching them separately at copy time means
/// the diff can see a metadata-only change without a second pass over the file, at
/// the cost of `listxattr` and `acl_get_link_np` on every walked entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    /// Size in bytes. Meaningless for directories.
    pub size: u64,
    /// Last content modification, nanoseconds since the unix epoch.
    pub mtime_ns: i128,
    /// Last inode change, nanoseconds since the unix epoch. Not settable from
    /// userspace, which is why change detection keys on it.
    pub ctime_ns: i128,
    /// Creation time, where the filesystem records one.
    pub btime_ns: Option<i128>,
    /// Last access, nanoseconds since the unix epoch.
    pub atime_ns: i128,
    /// `st_mode`, including the file-type bits and the permission bits.
    pub mode: u32,
    /// Owning user id.
    pub uid: u32,
    /// Owning group id.
    pub gid: u32,
    /// `st_flags` — the BSD flags, e.g. `UF_HIDDEN`, `UF_IMMUTABLE`.
    pub flags: u32,
    /// Device the entry lives on. Half of the hardlink identity.
    pub dev: u64,
    /// Inode number. The other half of the hardlink identity.
    pub ino: u64,
    /// Hardlink count. Greater than one means this inode is shared.
    pub nlink: u64,
    /// Extended attributes, name to raw value. Empty when the file has none.
    ///
    /// Sorted by name. `listxattr` does not promise an order, and an unsorted vector
    /// would make [`Meta::meta_differs_from`] report a change every time the kernel
    /// felt like enumerating differently.
    pub xattrs: Vec<(String, Vec<u8>)>,
    /// The entry's own ACL in textual form, `None` when it has none.
    ///
    /// macOS ACLs are NFSv4-style, not POSIX, and are stored as the text `acl_to_text`
    /// produces so the index does not have to model an ACL grammar it never inspects.
    pub acl: Option<String>,
    /// The Windows attributes `READONLY`, `HIDDEN`, `SYSTEM` and `ARCHIVE`, as their
    /// `FILE_ATTRIBUTE_*` bits. `None` from any other OS.
    ///
    /// A field of its own rather than a reuse of `flags`: `0x2` is `UF_NODUMP` on macOS
    /// and `HIDDEN` on Windows, so sharing one field would set the wrong flag on a
    /// restore to the other OS.
    pub win_attrs: Option<u32>,
}

impl Meta {
    /// Whether this entry shares its inode with another path.
    ///
    /// Only these entries go into the hardlink map, which is what keeps that map
    /// small enough to hold in memory across a million-file run.
    #[must_use]
    pub fn is_hardlinked(&self) -> bool {
        self.nlink > 1
    }

    /// Whether the source has changed since `previous` was recorded.
    ///
    /// Compares `(ctime, inode, size)` — Borg's default cache key. `mtime` is checked
    /// too, as belt and braces: it costs nothing and catches a filesystem that does
    /// not maintain `ctime` faithfully.
    ///
    /// `ignore_inode` exists because network mounts and some FUSE filesystems hand out
    /// a fresh inode number on every mount, which would otherwise report every file as
    /// changed on every run.
    #[must_use]
    pub fn differs_from(&self, previous: &Self, ignore_inode: bool) -> bool {
        self.size != previous.size
            || self.ctime_ns != previous.ctime_ns
            || self.mtime_ns != previous.mtime_ns
            || (!ignore_inode && self.ino != previous.ino)
    }

    /// Whether the *metadata* differs while the content key matches.
    ///
    /// This is the branch that reapplies permissions without re-reading the bytes. A
    /// `chmod` does bump `ctime`, so [`Meta::differs_from`] usually catches it too and
    /// this is the cheaper answer rather than the only one — but a destination whose
    /// metadata was applied partially on an earlier run has an unchanged source
    /// `ctime` and still needs fixing.
    #[must_use]
    pub fn meta_differs_from(&self, previous: &Self) -> bool {
        self.mode != previous.mode
            || self.uid != previous.uid
            || self.gid != previous.gid
            || self.flags != previous.flags
            || self.xattrs != previous.xattrs
            || self.acl != previous.acl
            || self.win_attrs != previous.win_attrs
    }
}

/// One walked entry: where it is, what it is, and what the source says about it.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Path relative to the backed-up root. Mirrored verbatim under the
    /// destination's `data/` directory.
    pub rel_path: PathBuf,
    /// What kind of entry this is.
    pub kind: EntryKind,
    /// Source metadata as of the walk.
    pub meta: Meta,
    /// For [`EntryKind::Symlink`], the raw link target. Never resolved.
    pub link_target: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> Meta {
        Meta {
            size: 100,
            mtime_ns: 1_000,
            ctime_ns: 2_000,
            btime_ns: Some(500),
            atime_ns: 3_000,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 42,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    #[test]
    fn discriminants_round_trip() {
        for kind in [
            EntryKind::File,
            EntryKind::Dir,
            EntryKind::Symlink,
            EntryKind::Fifo,
            EntryKind::Socket,
            EntryKind::Device,
        ] {
            assert_eq!(EntryKind::from_i64(kind.as_i64()), Some(kind));
        }
        for state in [
            FileState::Pending,
            FileState::Copying,
            FileState::Copied,
            FileState::Verified,
            FileState::Failed,
            FileState::DeletedFromSource,
        ] {
            assert_eq!(FileState::from_i64(state.as_i64()), Some(state));
        }
        assert_eq!(EntryKind::from_i64(99), None);
        assert_eq!(FileState::from_i64(-1), None);
    }

    #[test]
    fn an_mtime_lie_is_still_detected() {
        // The scenario the cache key exists for: contents change, then `touch -t`
        // restores the old mtime. Only ctime gives it away.
        let previous = meta();
        let mut current = previous.clone();
        current.ctime_ns = 9_999;
        assert!(current.differs_from(&previous, false));
        assert!(
            current.differs_from(&previous, true),
            "ignore_inode must not disable the ctime check"
        );
    }

    #[test]
    fn ignore_inode_suppresses_only_the_inode_check() {
        let previous = meta();
        let mut current = previous.clone();
        current.ino = 4_242;
        assert!(current.differs_from(&previous, false));
        assert!(!current.differs_from(&previous, true));
    }

    #[test]
    fn identical_metadata_is_not_a_change() {
        assert!(!meta().differs_from(&meta(), false));
        assert!(!meta().meta_differs_from(&meta()));
    }

    #[test]
    fn a_permission_change_is_metadata_only_not_content() {
        // The META-ONLY branch of the diff: reapply the mode, do not re-read the bytes.
        let previous = meta();
        let mut current = previous.clone();
        current.mode = 0o100_600;
        assert!(current.meta_differs_from(&previous));
        assert!(!current.differs_from(&previous, false));
    }

    #[test]
    fn an_xattr_change_is_metadata_only() {
        let previous = meta();
        let mut current = previous.clone();
        current
            .xattrs
            .push(("com.apple.quarantine".to_owned(), b"0081".to_vec()));
        assert!(current.meta_differs_from(&previous));
        assert!(!current.differs_from(&previous, false));
    }

    #[test]
    fn an_acl_change_is_metadata_only() {
        let previous = meta();
        let mut current = previous.clone();
        current.acl = Some("!#acl 1\ngroup:everyone:deny:write".to_owned());
        assert!(current.meta_differs_from(&previous));
    }
}
