//! `Source` over the local filesystem.

use nodh_core::meta::{Entry, EntryKind, Meta};
use nodh_core::traits::{ReadSeek, ScanCfg, Source};
use nodh_core::{NodhError, Result};
use nodh_os::types::mode as file_type;
use nodh_os::{Current, Platform as _};
use nodh_os::{DirEntryStat, DirListing, EntryStat, ExtraStat};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// Reads files from the machine `nodh` is running on.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalSource;

impl LocalSource {
    /// Creates a source over the local filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Source for LocalSource {
    fn walk<'a>(
        &'a self,
        root: &Path,
        cfg: &ScanCfg,
    ) -> Box<dyn Iterator<Item = Result<Entry>> + 'a> {
        Box::new(Walk::new(root, cfg))
    }

    fn open(&self, path: &Path) -> Result<Box<dyn ReadSeek>> {
        let file = File::open(path).map_err(|e| NodhError::source_io(path, e))?;
        Ok(Box::new(file))
    }

    fn read_meta(&self, path: &Path) -> Result<Meta> {
        read_meta(path)
    }
}

/// Reads full metadata for one path without following symlinks.
///
/// Combines what `std` exposes with the BSD flags and birthtime that only `lstat`
/// gives — see [`nodh_os::Platform::extra_stat`] — plus the extended attributes and the ACL,
/// which `Meta` carries so the diff can see a metadata-only change in one pass.
///
/// That last part costs two syscalls per walked entry on top of the `lstat`. Both are
/// cheap in the common case: `listxattr` on a file with no attributes returns zero and
/// no `getxattr` follows, and `acl_get_link_np` returns NULL immediately.
///
/// # Errors
///
/// Returns [`NodhError::Source`] if the path cannot be stat'ed. An unreadable attribute
/// is not an error — see [`read_xattrs`].
pub fn read_meta(path: &Path) -> Result<Meta> {
    let md = fs::symlink_metadata(path).map_err(|e| NodhError::source_io(path, e))?;
    if Current::is_cloud_placeholder(&md) {
        return Err(cloud_placeholder_error(path));
    }
    let st = Current::entry_stat(path, &md)?;
    let extra = Current::extra_stat(path)?;
    Ok(build_meta(path, md.len(), &st, &extra))
}

/// The error for a cloud file whose bytes are not on this computer. Reading the bytes,
/// or even the extended metadata, would make the cloud client download the file in the
/// middle of a backup.
fn cloud_placeholder_error(path: &Path) -> NodhError {
    NodhError::source_io(
        path,
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "cloud file not on this PC. Make it available offline to back it up",
        ),
    )
}

/// One entry's [`Meta`] from its stat fields, plus the extended attributes and the ACL
/// read by path.
fn build_meta(path: &Path, size: u64, st: &EntryStat, extra: &ExtraStat) -> Meta {
    Meta {
        size,
        mtime_ns: st.mtime_ns,
        ctime_ns: st.ctime_ns,
        btime_ns: extra.btime_ns,
        atime_ns: st.atime_ns,
        mode: st.mode,
        uid: st.uid,
        gid: st.gid,
        flags: extra.bsd_flags,
        dev: st.dev,
        ino: st.ino,
        nlink: st.nlink,
        xattrs: read_xattrs(path),
        acl: Current::read_acl(path).unwrap_or(None),
        win_attrs: extra.win_attrs,
    }
}

/// [`Meta`] from an entry of a whole-folder read. Same result as [`read_meta`] on that
/// path, without a per-entry `lstat`.
fn meta_from_listing(path: &Path, entry: std::io::Result<DirEntryStat>) -> Result<Meta> {
    let entry = entry.map_err(|e| NodhError::source_io(path, e))?;
    if entry.cloud_placeholder {
        return Err(cloud_placeholder_error(path));
    }
    Ok(build_meta(path, entry.size, &entry.stat, &entry.extra))
}

/// Reads every extended attribute of `path`, sorted by name, without following it.
/// See [`nodh_os::Platform::read_xattrs`].
#[must_use]
pub fn read_xattrs(path: &Path) -> Vec<(String, Vec<u8>)> {
    Current::read_xattrs(path)
}

/// Classifies an entry from its `st_mode`.
///
/// Special files are recorded as what they are rather than skipped: a FIFO in a home
/// directory that comes back as a regular empty file after a restore is a broken
/// restore, just a quiet one.
///
/// The `S_IF*` constants come from [`nodh_os::types::mode`], already `u32` like the
/// `st_mode` that `std` hands back.
#[must_use]
pub fn kind_from_mode(mode: u32) -> EntryKind {
    let fmt = mode & file_type::S_IFMT;
    if fmt == file_type::S_IFDIR {
        EntryKind::Dir
    } else if fmt == file_type::S_IFLNK {
        EntryKind::Symlink
    } else if fmt == file_type::S_IFIFO {
        EntryKind::Fifo
    } else if fmt == file_type::S_IFSOCK {
        EntryKind::Socket
    } else if fmt == file_type::S_IFBLK || fmt == file_type::S_IFCHR {
        EntryKind::Device
    } else {
        EntryKind::File
    }
}

/// A directory with fewer entries than this reads its metadata on the walking thread.
/// Starting threads costs more than it saves on a small directory.
const PARALLEL_META_MIN: usize = 64;

/// Most threads one directory's metadata reads are split across.
const PARALLEL_META_MAX_THREADS: usize = 8;

/// Depth-first walk over a source tree.
///
/// The order is the same as a plain single-threaded walk: depth first, and one
/// directory's entries yielded together in `read_dir` order. Only the metadata reads
/// of a large directory run in parallel (see [`read_metas`]). They are most of a
/// no-change run's time: an `lstat`, `listxattr`, `getxattr` per attribute and an
/// ACL read for each entry.
struct Walk {
    root: PathBuf,
    /// Directories still to descend into, deepest last.
    pending: Vec<PathBuf>,
    /// Entries already read from the current directory, with their metadata, yielded
    /// one at a time. Excluded entries are never queued.
    queue: Vec<(PathBuf, Result<Meta>)>,
    /// Per-entry read failures, surfaced once the current directory is drained.
    deferred: Vec<NodhError>,
    /// Device of the root, for `one_filesystem`.
    root_dev: Option<u64>,
    cfg: ScanCfg,
}

impl Walk {
    fn new(root: &Path, cfg: &ScanCfg) -> Self {
        let root_dev = if cfg.one_filesystem {
            fs::symlink_metadata(root)
                .ok()
                .and_then(|md| Current::entry_stat(root, &md).ok())
                .map(|st| st.dev)
        } else {
            None
        };
        Self {
            root: root.to_path_buf(),
            pending: vec![root.to_path_buf()],
            queue: Vec::new(),
            deferred: Vec::new(),
            root_dev,
            cfg: cfg.clone(),
        }
    }

    /// Reads one directory into the queue, or reports why it could not be read.
    ///
    /// Entries are queued in reverse so that popping yields them in `read_dir` order.
    /// One directory's entries are queued and drained together, which is what lets the
    /// engine flush a `.nodhmeta` sidecar when the parent directory changes instead of
    /// holding every offloaded entry in memory until the end of the run.
    fn fill_from(&mut self, dir: &Path) -> Option<NodhError> {
        match Current::read_dir_stats(dir) {
            Ok(Some(listing)) => {
                self.fill_from_listing(dir, listing);
                return None;
            }
            // This OS or file system reads each entry by path, below.
            Ok(None) => {}
            Err(e) => return Some(NodhError::source_io(dir, e)),
        }

        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            // One unreadable directory is one failed entry, not a failed backup.
            Err(e) => return Some(NodhError::source_io(dir, e)),
        };

        let mut batch = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => {
                    let path = entry.path();
                    // An excluded directory is skipped here, before its metadata is
                    // read, so it is never queued for descent: excluding
                    // `node_modules` costs one comparison, not a walk of everything
                    // inside it.
                    let rel = path.strip_prefix(&self.root).unwrap_or(&path);
                    if !self.cfg.is_excluded(rel) {
                        batch.push(path);
                    }
                }
                // A `read_dir` iteration failure is one unreadable entry. Dropping it
                // silently would leave a file out of the backup with nothing recorded
                // anywhere to say a file was left out.
                Err(e) => self.deferred.push(NodhError::source_io(dir, e)),
            }
        }
        let metas = read_metas(&batch);
        let mut read: Vec<_> = batch.into_iter().zip(metas).collect();
        read.reverse();
        self.queue.extend(read);
        None
    }

    /// Queues the entries of a whole-folder read (see
    /// [`nodh_os::Platform::read_dir_stats`]), with the same exclusions and order as
    /// the per-entry path.
    fn fill_from_listing(&mut self, dir: &Path, listing: DirListing) {
        let mut read = Vec::with_capacity(listing.len());
        for (name, entry) in listing {
            let path = dir.join(name);
            let rel = path.strip_prefix(&self.root).unwrap_or(&path);
            if !self.cfg.is_excluded(rel) {
                let meta = meta_from_listing(&path, entry);
                read.push((path, meta));
            }
        }
        read.reverse();
        self.queue.extend(read);
    }

    /// Builds an [`Entry`] for `path`, and queues it for descent if it is a directory.
    fn make_entry(&mut self, path: &Path, meta: Result<Meta>) -> Result<Entry> {
        let meta = meta?;
        let kind = kind_from_mode(meta.mode);

        let rel_path = path.strip_prefix(&self.root).unwrap_or(path).to_path_buf();

        if kind == EntryKind::Dir {
            let crosses_mount = self.root_dev.is_some_and(|dev| dev != meta.dev);
            if !crosses_mount {
                self.pending.push(path.to_path_buf());
            }
        }

        // Read the link target rather than resolving it: a symlink is backed up as a
        // link, and following one turns a link loop into an infinite walk.
        let link_target = if kind == EntryKind::Symlink {
            Some(fs::read_link(path).map_err(|e| NodhError::source_io(path, e))?)
        } else {
            None
        };

        Ok(Entry {
            rel_path,
            kind,
            meta,
            link_target,
        })
    }
}

/// Reads [`read_meta`] for every path, in the same order, splitting a large set across
/// scoped threads.
///
/// Each path's result is independent, so the split changes only the wall time. The
/// calls are almost all syscalls, which run in parallel in the kernel.
fn read_metas(paths: &[PathBuf]) -> Vec<Result<Meta>> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(PARALLEL_META_MAX_THREADS);
    if paths.len() < PARALLEL_META_MIN || threads < 2 {
        return paths.iter().map(|p| read_meta(p)).collect();
    }
    let chunk = paths.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> = paths
            .chunks(chunk)
            .map(|part| scope.spawn(move || part.iter().map(|p| read_meta(p)).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| match handle.join() {
                Ok(metas) => metas,
                // `read_meta` does not panic. If it ever does, re-raise it on the
                // walking thread rather than lose that part of the directory.
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    })
}

impl Iterator for Walk {
    type Item = Result<Entry>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(err) = self.deferred.pop() {
                return Some(Err(err));
            }

            if let Some((path, meta)) = self.queue.pop() {
                return Some(self.make_entry(&path, meta));
            }

            let dir = self.pending.pop()?;
            if let Some(err) = self.fill_from(&dir) {
                return Some(Err(err));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[cfg(all(test, unix))]
    use std::os::unix::ffi::OsStrExt;

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-source-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, rel: &str, body: &[u8]) -> PathBuf {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, body).unwrap();
            path
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn walk_paths(tree: &TempTree, cfg: &ScanCfg) -> BTreeSet<PathBuf> {
        LocalSource::new()
            .walk(&tree.0, cfg)
            .filter_map(std::result::Result::ok)
            .map(|e| e.rel_path)
            .collect()
    }

    #[test]
    fn walk_finds_every_entry_relative_to_the_root() {
        let tree = TempTree::new("walk");
        tree.file("a.txt", b"a");
        tree.file("sub/b.txt", b"b");

        let found = walk_paths(&tree, &ScanCfg::default());
        assert!(found.contains(Path::new("a.txt")), "{found:?}");
        assert!(found.contains(Path::new("sub")), "{found:?}");
        assert!(found.contains(Path::new("sub/b.txt")), "{found:?}");
    }

    // Unix only: Windows cannot store a newline in a filename.
    #[test]
    #[cfg(all(test, unix))]
    fn awkward_but_legal_filenames_walk_intact() {
        // APFS and HFS+ *enforce* UTF-8 and reject invalid byte sequences outright
        // with EILSEQ, so a raw `\xff\xfe` fixture cannot be created here — see
        // `walking_is_byte_exact_not_string_exact` below for what is still at stake.
        // These are the names that do occur on APFS and still break naive handling.
        let tree = TempTree::new("awkward");
        let names = [
            "\u{1f4b8} money.txt", // non-BMP emoji
            " leading-space.txt",
            "trailing-space .txt",
            "new\nline.txt",
            "semi;colon&amp.txt",
        ];
        for name in names {
            fs::write(tree.0.join(name), b"x").unwrap();
        }

        let found = walk_paths(&tree, &ScanCfg::default());
        for name in names {
            assert!(
                found.contains(Path::new(name)),
                "lost {name:?} from {found:?}"
            );
        }
        assert_eq!(found.len(), names.len());
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn apfs_treats_nfc_and_nfd_as_one_file() {
        // Not a bug in the walk — a property of the destination that the engine has to
        // know about. APFS is normalization-*insensitive*: "café" written as NFC
        // (U+00E9) and as NFD ('e' + U+0301) address the same file, and whichever was
        // created first keeps its byte form on disk. A source volume that *is*
        // normalization-sensitive (exFAT, ext4, SMB) can hold both at once, and
        // mirroring such a pair onto APFS collides them.
        let tree = TempTree::new("nfcnfd");
        fs::write(tree.0.join("cafe\u{301}.txt"), b"nfd").unwrap();
        fs::write(tree.0.join("caf\u{e9}.txt"), b"nfc").unwrap();

        let found = walk_paths(&tree, &ScanCfg::default());
        assert_eq!(
            found.len(),
            1,
            "APFS collapsed the pair, so only one entry exists"
        );

        let only = found.iter().next().unwrap();
        assert_eq!(
            only.as_os_str().as_bytes(),
            "cafe\u{301}.txt".as_bytes(),
            "the first-created byte form is the one that persists"
        );
        // Both names still resolve to it, and the second write won.
        assert_eq!(fs::read(tree.0.join("caf\u{e9}.txt")).unwrap(), b"nfc");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn walking_is_byte_exact_not_string_exact() {
        // The walk hands paths through as `OsString` bytes end to end. APFS will not
        // let us prove that with an invalid-UTF-8 filename, so this asserts the
        // property that *is* testable here: the bytes that come out of the walk are
        // exactly the bytes that went onto the disk, with no lossy `to_string_lossy`
        // step in between. The index side of the same guarantee is covered by
        // `nodh-index`'s `a_non_utf8_rel_path_round_trips_through_the_index`, which has
        // no filesystem in the way.
        let tree = TempTree::new("byteexact");
        let name = "cafe\u{301}.txt";
        fs::write(tree.0.join(name), b"x").unwrap();

        let entry = LocalSource::new()
            .walk(&tree.0, &ScanCfg::default())
            .filter_map(std::result::Result::ok)
            .find(|e| e.kind == EntryKind::File)
            .expect("file not walked");

        assert_eq!(entry.rel_path.as_os_str().as_bytes(), name.as_bytes());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn symlinks_are_recorded_not_followed() {
        let tree = TempTree::new("symlink");
        tree.file("target.txt", b"t");
        std::os::unix::fs::symlink("target.txt", tree.0.join("link")).unwrap();

        let entry = LocalSource::new()
            .walk(&tree.0, &ScanCfg::default())
            .filter_map(std::result::Result::ok)
            .find(|e| e.rel_path == Path::new("link"))
            .expect("link not walked");

        assert_eq!(entry.kind, EntryKind::Symlink);
        assert_eq!(entry.link_target.as_deref(), Some(Path::new("target.txt")));
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_broken_symlink_does_not_fail_the_walk() {
        let tree = TempTree::new("broken");
        tree.file("keep.txt", b"k");
        std::os::unix::fs::symlink("/nonexistent", tree.0.join("dangling")).unwrap();

        let found = walk_paths(&tree, &ScanCfg::default());
        assert!(found.contains(Path::new("dangling")), "{found:?}");
        assert!(found.contains(Path::new("keep.txt")), "{found:?}");
    }

    fn scan_cfg(patterns: &[&str]) -> ScanCfg {
        let owned: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
        ScanCfg::new(&owned).unwrap()
    }

    #[test]
    fn excludes_skip_matching_paths() {
        let tree = TempTree::new("exclude");
        tree.file("keep.txt", b"k");
        tree.file("skip/inner.txt", b"s");

        let found = walk_paths(&tree, &scan_cfg(&["skip"]));
        assert!(found.contains(Path::new("keep.txt")), "{found:?}");
        assert!(!found.iter().any(|p| p.starts_with("skip")), "{found:?}");
    }

    #[test]
    fn an_excluded_directory_is_never_descended_into() {
        // Not just filtered on the way out: the cost of excluding `node_modules` has to
        // be one comparison, not a walk of the 200k files inside it.
        let tree = TempTree::new("prune");
        tree.file("keep.txt", b"k");
        tree.file("node_modules/pkg/deep/a.js", b"a");
        tree.file("src/node_modules/other/b.js", b"b");

        let found = walk_paths(&tree, &scan_cfg(&["node_modules"]));
        assert!(found.contains(Path::new("keep.txt")), "{found:?}");
        assert!(found.contains(Path::new("src")), "{found:?}");
        assert!(
            !found
                .iter()
                .any(|p| p.to_string_lossy().contains("node_modules")),
            "{found:?}"
        );
    }

    #[test]
    fn a_glob_matches_by_shape_not_by_prefix() {
        // M0 did literal `starts_with`, which meant `*.log` matched nothing and `a`
        // matched `about.txt`. Both are fixed by the compiled matcher.
        let tree = TempTree::new("glob");
        tree.file("about.txt", b"a");
        tree.file("debug.log", b"d");
        tree.file("logs/nested/deep.log", b"n");

        let found = walk_paths(&tree, &scan_cfg(&["*.log"]));
        assert!(found.contains(Path::new("about.txt")), "{found:?}");
        assert!(!found.contains(Path::new("debug.log")), "{found:?}");
        assert!(
            !found.contains(Path::new("logs/nested/deep.log")),
            "{found:?}"
        );
    }

    #[test]
    fn one_directorys_entries_are_walked_contiguously() {
        // The property the sidecar writer depends on: it accumulates offloaded entries
        // for the current parent and flushes when the parent changes, which only bounds
        // its memory if a directory's entries arrive together.
        let tree = TempTree::new("grouping");
        tree.file("a/1.txt", b"1");
        tree.file("a/2.txt", b"2");
        tree.file("b/3.txt", b"3");
        tree.file("b/4.txt", b"4");

        let parents: Vec<PathBuf> = LocalSource::new()
            .walk(&tree.0, &ScanCfg::default())
            .filter_map(std::result::Result::ok)
            .filter(|e| e.kind == EntryKind::File)
            .map(|e| e.rel_path.parent().unwrap_or(Path::new("")).to_path_buf())
            .collect();

        let mut seen = Vec::new();
        for parent in &parents {
            if seen.last() != Some(&parent) {
                assert!(
                    !seen.contains(&parent),
                    "{parent:?} was revisited after another directory: {parents:?}"
                );
                seen.push(parent);
            }
        }
        assert_eq!(seen.len(), 2, "{parents:?}");
    }

    #[test]
    fn read_meta_reports_source_metadata() {
        let tree = TempTree::new("meta");
        let path = tree.file("a.txt", b"hello");
        let meta = read_meta(&path).unwrap();

        assert_eq!(meta.size, 5);
        assert_eq!(meta.mode & file_type::S_IFMT, file_type::S_IFREG);
        assert_eq!(meta.nlink, 1);
        assert!(!meta.is_hardlinked());
        assert!(meta.ctime_ns > 0);
    }

    fn xattr_names(meta: &Meta) -> Vec<&str> {
        meta.xattrs.iter().map(|(n, _)| n.as_str()).collect()
    }

    #[cfg(all(test, unix))]
    #[test]
    fn read_meta_captures_extended_attributes_in_sorted_order() {
        // Sorted because `listxattr` promises no order, and an unsorted vector would
        // make `meta_differs_from` report a change on a run where nothing changed.
        let tree = TempTree::new("xattr");
        let path = tree.file("a.txt", b"hello");
        xattr::set(&path, "user.zeta", b"z").unwrap();
        xattr::set(&path, "user.alpha", &[0u8, 255, 7]).unwrap();

        let meta = read_meta(&path).unwrap();
        let names = xattr_names(&meta);
        assert!(names.contains(&"user.alpha"), "{names:?}");
        assert!(names.contains(&"user.zeta"), "{names:?}");
        assert!(names.is_sorted(), "{names:?}");

        let alpha = meta
            .xattrs
            .iter()
            .find(|(n, _)| n == "user.alpha")
            .expect("user.alpha missing");
        assert_eq!(alpha.1, vec![0u8, 255, 7], "raw bytes must survive");
    }

    #[test]
    fn os_written_attributes_are_captured_like_any_other() {
        // macOS stamps `com.apple.provenance` onto files it creates, so "a file with no
        // extended attributes" barely exists on a modern Mac. It is copied rather than
        // filtered: it is settable by an unprivileged process, so keeping it costs
        // nothing, and a deny-list of OS-owned attribute names is a thing that rots.
        let tree = TempTree::new("provenance");
        let meta = read_meta(&tree.file("a.txt", b"x")).unwrap();
        assert_eq!(meta.acl, None, "a fresh file has no ACL");
        assert!(xattr_names(&meta).is_sorted());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_symlinks_own_xattrs_are_read_not_its_targets() {
        // Same no-follow rule as the rest of read_meta. Reading through the link would
        // record the target's attributes against the link's path, and the restore would
        // put them on the wrong file.
        let tree = TempTree::new("linkxattr");
        let target = tree.file("target.txt", b"t");
        xattr::set(&target, "user.on_target", b"1").unwrap();
        let link = tree.0.join("link");
        std::os::unix::fs::symlink("target.txt", &link).unwrap();

        let on_link = read_meta(&link).unwrap();
        assert!(
            !xattr_names(&on_link).contains(&"user.on_target"),
            "read through the symlink: {:?}",
            xattr_names(&on_link)
        );
        assert!(
            xattr_names(&read_meta(&target).unwrap()).contains(&"user.on_target"),
            "the target's own attribute went missing"
        );
    }

    #[test]
    fn the_walk_reads_the_same_metadata_as_read_meta() {
        // On Windows the walk reads a whole folder per call and `read_meta` opens the
        // entry. A field that differs between the two would make a verify or a
        // delete-source check see a change the backup never saw.
        let tree = TempTree::new("walkmeta");
        let a = tree.file("a.txt", b"hello");
        fs::hard_link(&a, tree.0.join("a-link.txt")).unwrap();
        tree.file("sub/b.bin", &[7u8; 4096]);
        tree.file("empty.txt", b"");

        let walked: Vec<Entry> = LocalSource::new()
            .walk(&tree.0, &ScanCfg::default())
            .map(std::result::Result::unwrap)
            .collect();
        assert_eq!(walked.len(), 5, "{walked:?}");
        for entry in walked {
            let direct = read_meta(&tree.0.join(&entry.rel_path)).unwrap();
            let got = &entry.meta;
            let at = &entry.rel_path;
            assert_eq!(got.mode, direct.mode, "mode of {at:?}");
            assert_eq!(got.btime_ns, direct.btime_ns, "btime of {at:?}");
            assert_eq!(got.dev, direct.dev, "dev of {at:?}");
            assert_eq!(got.ino, direct.ino, "ino of {at:?}");
            assert_eq!(got.win_attrs, direct.win_attrs, "attributes of {at:?}");
            // Times for files only: NTFS updates a folder's entry in its parent's
            // listing later than the folder itself, so a folder's walked mtime can lag.
            if entry.kind == EntryKind::File {
                assert_eq!(got.mtime_ns, direct.mtime_ns, "mtime of {at:?}");
                assert_eq!(got.ctime_ns, direct.ctime_ns, "ctime of {at:?}");
                assert_eq!(got.size, direct.size, "size of {at:?}");
                assert_eq!(got.nlink, direct.nlink, "link count of {at:?}");
            }
        }
    }

    #[test]
    fn hardlinked_files_are_flagged() {
        let tree = TempTree::new("hardlink");
        let a = tree.file("a.txt", b"x");
        fs::hard_link(&a, tree.0.join("b.txt")).unwrap();
        assert!(read_meta(&a).unwrap().is_hardlinked());
    }

    #[test]
    fn kinds_are_classified_from_the_mode() {
        assert_eq!(kind_from_mode(file_type::S_IFREG | 0o644), EntryKind::File);
        assert_eq!(kind_from_mode(file_type::S_IFDIR | 0o755), EntryKind::Dir);
        assert_eq!(
            kind_from_mode(file_type::S_IFLNK | 0o777),
            EntryKind::Symlink
        );
        assert_eq!(kind_from_mode(file_type::S_IFIFO | 0o644), EntryKind::Fifo);
        assert_eq!(
            kind_from_mode(file_type::S_IFSOCK | 0o644),
            EntryKind::Socket
        );
        assert_eq!(
            kind_from_mode(file_type::S_IFCHR | 0o644),
            EntryKind::Device
        );
    }

    #[test]
    fn open_reads_back_what_was_written() {
        use std::io::Read;
        let tree = TempTree::new("open");
        let path = tree.file("a.txt", b"hello");
        let mut buf = String::new();
        LocalSource::new()
            .open(&path)
            .unwrap()
            .read_to_string(&mut buf)
            .unwrap();
        assert_eq!(buf, "hello");
    }

    #[test]
    fn opening_a_missing_file_is_a_source_error() {
        // `.err()` rather than `unwrap_err()`: the Ok type is an opaque `impl Read`
        // with no `Debug`, which `unwrap_err` would need to print.
        let err = LocalSource::new()
            .open(Path::new("/definitely/not/here"))
            .err()
            .unwrap();
        assert_eq!(err.exit_code(), 3, "{err}");
    }

    /// A directory big enough to take the parallel metadata path must walk the same as
    /// a sequential one: every entry, its own metadata, one directory at a time.
    #[test]
    fn a_large_directory_walks_completely_with_each_entrys_own_metadata() {
        let tree = TempTree::new("walk-large");
        let count = PARALLEL_META_MIN * 3 + 7;
        for i in 0..count {
            tree.file(&format!("big/f{i:04}"), &vec![b'x'; i]);
        }
        tree.file("big/sub/inner", b"inner");
        tree.file("other/after", b"after");

        let entries: Vec<Entry> = LocalSource::new()
            .walk(&tree.0, &ScanCfg::default())
            .map(std::result::Result::unwrap)
            .collect();

        let files: Vec<&Entry> = entries
            .iter()
            .filter(|e| {
                e.rel_path.starts_with("big") && e.rel_path.parent() == Some(Path::new("big"))
            })
            .filter(|e| e.kind == EntryKind::File)
            .collect();
        assert_eq!(files.len(), count);
        for entry in files {
            let name = entry.rel_path.file_name().unwrap().to_str().unwrap();
            let expected: u64 = name[1..].parse().unwrap();
            assert_eq!(
                entry.meta.size, expected,
                "{name} got another entry's metadata"
            );
        }

        // Still one directory at a time: everything inside `big/` is contiguous. (`big`
        // itself belongs to the root's batch.)
        let positions: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.rel_path.starts_with("big") && e.rel_path != Path::new("big"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            positions.last().unwrap() - positions.first().unwrap() + 1,
            positions.len()
        );
        assert!(
            entries
                .iter()
                .any(|e| e.rel_path == Path::new("big/sub/inner"))
        );
        assert!(
            entries
                .iter()
                .any(|e| e.rel_path == Path::new("other/after"))
        );
    }
}
