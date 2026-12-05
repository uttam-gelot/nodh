//! `Sink` over the local filesystem — the mirror-tree destination.
//!
//! Writes never land at their final path directly. Bytes go to `.nodh/tmp/<uuid>`,
//! metadata is applied there, and only then is the file `rename(2)`d into place.
//! `rename` is atomic on the same filesystem, so a crash mid-copy leaves an orphaned
//! temp file — never a truncated file at the destination path that the next run would
//! mistake for a complete one.

use nodh_core::meta::{EntryKind, Meta};
use nodh_core::sidecar::{self, SIDECAR_FILE, SidecarEntry};
use nodh_core::traits::{CommitOutcome, ReadSeek, Sink, StagedHandle, StagedWrite, UnsyncedStage};
use nodh_core::{LocationCaps, MetaLoss, NodhError, Result};
use nodh_os::{Current, Platform as _};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The staging directory inside `.nodh/`, and the prefix of every staged name.
///
/// A staged name is stored in `files.staged_name` and travels through [`StagedHandle`],
/// so it has to be the same string on both sides of that round trip.
const STAGE_DIR: &str = "tmp";

/// How many subfolders of [`STAGE_DIR`] staged files are spread over.
///
/// Every copy creates a file in staging and renames it out again, and a filesystem
/// serializes creates and renames within one folder. With one folder, a dozen copier
/// threads queued on its lock: on Linux, 64 subfolders made a first copy of 50,000
/// small files about 25% faster. rsync gets the same effect by staging each file in
/// its own destination folder.
const STAGE_SHARDS: u64 = 64;

/// A starting value for a fresh [`LocalSink`]'s staged-name counter.
///
/// Nanoseconds since the epoch, truncated to 64 bits. Only entropy matters — this exists
/// so two [`LocalSink`]s built moments apart start counting from different places, not so
/// the value means anything on its own.
#[allow(clippy::cast_possible_truncation)]
fn stage_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Runs `op`, which creates an entry inside `dir`. When `dir` does not exist, creates
/// it and runs `op` again.
///
/// Trying first is what keeps a copy of many small files cheap: the folder almost
/// always exists already, and a `create_dir_all` before every file costs a failed
/// `mkdir` and a `stat`. rsync makes the same trade.
fn with_parent<T>(dir: &Path, mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    match op() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir)?;
            op()
        }
        result => result,
    }
}

/// Whether `name`, an entry of [`STAGE_DIR`], is one of its [`STAGE_SHARDS`] subfolders.
fn is_shard(name: &str) -> bool {
    name.len() == 2 && u64::from_str_radix(name, 16).is_ok_and(|n| n < STAGE_SHARDS)
}

/// Writes files into a mirror tree on a local volume.
#[derive(Debug, Clone)]
pub struct LocalSink {
    /// The destination root — the directory holding `.nodh/` and `data/`.
    root: PathBuf,
    /// What this destination was probed to support.
    caps: LocationCaps,
    /// Subdirectory of `data/` this sink writes into — the flow's `dest_prefix`.
    dest_prefix: PathBuf,
    /// Prefix marking staged files as belonging to this flow — the flow's UUID.
    ///
    /// Staging is shared by every flow writing into one destination, so pruning
    /// abandoned staged files needs a way to tell one flow's debris from another's
    /// in-flight write. A UUID and not a sanitised `dest_prefix`: sanitising `a/b` and
    /// `a_b` to the same string would let one flow delete the other's staging.
    stage_tag: String,
    /// Monotonic counter making staged names unique within a process, seeded per
    /// [`LocalSink`] instance rather than always starting at zero.
    ///
    /// A run interrupted early leaves low counter values (0, 1, 2, ...) recorded as
    /// `files.staged_name` for whatever it had checkpointed. The next run, on the same
    /// pid, constructs a fresh sink — and a zero-seeded counter would hand its first new
    /// file the very name the previous run is still resuming from, truncating that
    /// partial's bytes out from under it. Seeding from the wall clock at construction
    /// makes two sinks' counters overlap only if they were built at the same instant,
    /// which two runs of one process never are.
    next_stage: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// The staged files that skipped their wait ([`UnsyncedStage::skip_wait`]) since
    /// the last [`Sink::flush_durable`], which has to put them on the drive.
    unwaited: Arc<Mutex<Unwaited>>,
    /// Skips the `data/<dest_prefix>` nesting in [`LocalSink::data_path`], writing
    /// straight into `root` instead.
    ///
    /// Only [`LocalSink::for_restore`] sets this. `root` there is `--to <dir>` — a
    /// directory the operator named, not a registered destination location — and the
    /// whole point of `--to` is a clean, Finder-ready tree at exactly that path, not a
    /// copy of the mirror layout's internal `data/` structure.
    flat: bool,
}

impl LocalSink {
    /// Creates a sink writing directly into `<root>/data/`.
    ///
    /// `caps` come from `.nodh/location.json`, not from a fresh probe: probing on
    /// every run would write to the drive before the user asked for anything.
    /// Staging prefix used by a sink that was not given a flow to belong to.
    ///
    /// Only [`LocalSink::new`] uses it, which is the no-flow case: one unnamed tree
    /// under `data/`. Two flows sharing a destination always come through
    /// [`LocalSink::with_prefix`] and carry their own tags.
    const DEFAULT_STAGE_TAG: &'static str = "default";

    /// Creates a sink writing directly into `<root>/data/`.
    ///
    /// `caps` come from `.nodh/location.json`, not from a fresh probe: probing on
    /// every run would write to the drive before the user asked for anything.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, caps: LocationCaps) -> Self {
        Self::with_prefix(root, caps, PathBuf::new(), Self::DEFAULT_STAGE_TAG)
    }

    /// Creates a sink writing into `<root>/data/<dest_prefix>/`, staging under
    /// `stage_tag`.
    ///
    /// The prefix belongs to the sink rather than being joined on at each call site
    /// because there are a dozen such sites across the copy loop, and forgetting it at
    /// one of them would write a file outside its flow's tree — into another flow's, if
    /// two flows share a drive. Holding it here makes that unrepresentable.
    ///
    /// `stage_tag` is the flow's UUID. It is a separate argument rather than derived
    /// from `dest_prefix` because it has to survive being used as a filename: two
    /// prefixes that sanitise to the same string would make [`Sink::prune_staging`]
    /// delete the other flow's in-flight writes.
    #[must_use]
    pub fn with_prefix(
        root: impl Into<PathBuf>,
        caps: LocationCaps,
        dest_prefix: impl Into<PathBuf>,
        stage_tag: impl Into<String>,
    ) -> Self {
        Self {
            root: root.into(),
            caps,
            dest_prefix: dest_prefix.into(),
            stage_tag: stage_tag.into(),
            next_stage: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(stage_seed())),
            unwaited: Arc::new(Mutex::new(Unwaited::default())),
            flat: false,
        }
    }

    /// Creates a sink writing directly into `root`, with no `data/<dest_prefix>` nesting.
    ///
    /// For `nodh restore --to <dir>`: the target is an arbitrary directory the operator
    /// named, not a registered destination location. Staging still lives under
    /// `<root>/.nodh/tmp/`, for the same atomic-rename guarantee every other write path
    /// in this codebase has — the restore engine removes `.nodh/` once the restore
    /// succeeds, so `--to` ends up a clean tree with nothing left over.
    #[must_use]
    pub fn for_restore(root: impl Into<PathBuf>, caps: LocationCaps) -> Self {
        Self {
            flat: true,
            ..Self::with_prefix(root, caps, PathBuf::new(), Self::DEFAULT_STAGE_TAG)
        }
    }

    /// The destination root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Absolute path of `rel_path` inside this flow's mirrored tree, with its names
    /// mapped when the filesystem needs it ([`LocationCaps::needs_name_mapping`]).
    /// Every read and write of the tree goes through here.
    #[must_use]
    pub fn data_path(&self, rel_path: &Path) -> PathBuf {
        let rel_path = self.caps.to_disk(rel_path);
        if self.flat {
            self.root.join(rel_path)
        } else {
            self.root
                .join("data")
                .join(&self.dest_prefix)
                .join(rel_path)
        }
    }

    /// The staging directory.
    #[must_use]
    pub fn tmp_dir(&self) -> PathBuf {
        self.root.join(".nodh").join(STAGE_DIR)
    }

    /// Generates a staged name unique to this process and run.
    ///
    /// Tagged with the flow so [`Sink::prune_staging`] can tell this flow's abandoned
    /// writes from another flow's live ones, and with the pid so two processes that
    /// somehow reach the same staging area cannot collide on a name.
    fn next_staged_name(&self) -> String {
        let n = self
            .next_stage
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!(
            "{STAGE_DIR}/{:02x}/{}-{}-{n}",
            n % STAGE_SHARDS,
            self.stage_tag,
            std::process::id()
        )
    }

    /// Absolute path of a staged name.
    fn staged_path(&self, staged_name: &str) -> PathBuf {
        self.root.join(".nodh").join(staged_name)
    }

    /// [`Sink::prune_staging`] for the entries of one staging folder, whose staged
    /// names start with `prefix`. Returns how many it removed.
    fn prune_entries(&self, entries: fs::ReadDir, prefix: &str, keep: &HashSet<String>) -> u64 {
        let mut removed = 0;
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                removed += self.prune_entry(&entry, name, prefix, keep);
            }
            // A name that is not UTF-8 was not written by nodh: staged names are ASCII
            // by construction. Leaving it alone is the conservative half of being wrong
            // about who owns a file in a shared directory.
        }
        removed
    }

    /// Removes one staging entry if it is this flow's and no index row names it.
    /// Returns 1 if it removed the entry.
    fn prune_entry(
        &self,
        entry: &fs::DirEntry,
        name: &str,
        prefix: &str,
        keep: &HashSet<String>,
    ) -> u64 {
        if !name.starts_with(&format!("{}-", self.stage_tag)) {
            return 0;
        }
        // Named by a row in the index, so it is a checkpointed partial this run is
        // about to resume rather than debris. `keep` holds staged names as the index
        // stores them, which are prefixed with the staging directory.
        if keep.contains(&format!("{prefix}/{name}")) {
            return 0;
        }
        // One orphan that refuses to be deleted — locked, immutable, owned by another
        // user — must not stop the backup that was about to start. The space stays
        // used; the run proceeds.
        u64::from(remove_any(&entry.path()).is_ok())
    }
}

/// A file being written into the staging area.
///
/// Deliberately not `Drop`-cleaning: an abandoned temp file is *evidence* that a run
/// died mid-copy, and the resume path reconciles `.nodh/tmp/` against
/// `files.staged_name` to decide what to keep. Silently deleting it here would throw
/// away a partial multi-gigabyte transfer that could have been resumed.
#[derive(Debug)]
pub struct LocalStagedWrite {
    file: File,
    staged_name: String,
    bytes_written: u64,
    /// The sink's [`LocalSink::unwaited`].
    unwaited: Arc<Mutex<Unwaited>>,
}

impl Write for LocalStagedWrite {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        self.bytes_written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// A staged file that is written and flushed but maybe not yet on the drive. Holds the
/// file open until the wait, so a write error the drive reports late still reaches it.
struct LocalUnsynced {
    file: File,
    handle: StagedHandle,
    unwaited: Arc<Mutex<Unwaited>>,
}

/// How many files that skipped their wait the sink holds open until the next
/// [`Sink::flush_durable`]. Below this, waiting on each one at commit time costs less
/// than a flush of the whole volume: about 0.1 ms a file against 45 ms or more for the
/// volume on an Apple SSD. A batch commits every 1,000 rows, unchanged files included,
/// so a run that changes 1% of its files has about 10 to wait on per commit. A first
/// copy goes past the limit, and there the one volume flush covers 1,000 files.
const HELD_FILES: usize = 64;

/// The files that skipped their wait since the last flush.
#[derive(Debug, Default)]
struct Unwaited {
    /// Still open, so the flush can wait on each one. Never more than [`HELD_FILES`].
    held: Vec<File>,
    /// More files skipped their wait than [`HELD_FILES`], or a flush failed after it
    /// took the held files. Only a flush of the whole volume covers them now.
    whole_volume: bool,
}

impl Unwaited {
    fn add(&mut self, file: File) {
        if self.whole_volume {
            return;
        }
        if self.held.len() < HELD_FILES {
            self.held.push(file);
        } else {
            self.held.clear();
            self.whole_volume = true;
        }
    }
}

impl UnsyncedStage for LocalUnsynced {
    fn handle(&self) -> &StagedHandle {
        &self.handle
    }

    fn make_durable(self: Box<Self>) -> Result<StagedHandle> {
        // The same barrier as `finish`, on the descriptor the bytes went through.
        Current::barrier_sync(&self.file)
            .map_err(|e| NodhError::destination_io(Path::new(&self.handle.staged_name), e))?;
        // `self.file` closes here, before the caller renames the path.
        Ok(self.handle)
    }

    fn skip_wait(self: Box<Self>) -> StagedHandle {
        // Recorded before the caller can commit, so the next `flush_durable` covers
        // this file. A panic elsewhere cannot leave the list half-changed, so a
        // poisoned lock is still safe to use.
        self.unwaited
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .add(self.file);
        self.handle
    }
}

impl StagedWrite for LocalStagedWrite {
    fn staged_name(&self) -> &str {
        &self.staged_name
    }

    fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    fn sync(&mut self) -> Result<()> {
        self.file
            .flush()
            .map_err(|e| NodhError::destination_io(Path::new(&self.staged_name), e))?;

        // `sync_data`, not `sync_all`. What a checkpoint has to make durable is the bytes
        // and the length they extended the file to, which is exactly what `fdatasync`
        // promises; the rest of the inode can wait for the `sync_all` in `finish`. On a
        // spinning disk that difference is a seek to the inode table, once per 64 MiB.
        self.file
            .sync_data()
            .map_err(|e| NodhError::destination_io(Path::new(&self.staged_name), e))
    }

    fn finish(mut self: Box<Self>) -> Result<StagedHandle> {
        self.file
            .flush()
            .map_err(|e| NodhError::destination_io(Path::new(&self.staged_name), e))?;

        // Then `fsync`, before the rename. An atomic rename is only atomic with respect
        // to *other processes* — it says nothing about power loss. Without this, a
        // machine that dies after the rename can come back with the directory entry
        // present and the file's contents still in page cache that never reached the
        // platter, which is a destination file that looks complete and is not.
        //
        // A barrier, not a full flush: it keeps this file's bytes ordered before the
        // rename and before every later write. The drive cache is emptied once per
        // index batch by `Sink::flush_durable`, which the engine calls before the batch
        // commits — so no row says "copied" for bytes a full flush has not covered.
        // One `F_FULLFSYNC` per file cost about 7 ms each and was most of a
        // small-file run.
        Current::barrier_sync(&self.file)
            .map_err(|e| NodhError::destination_io(Path::new(&self.staged_name), e))?;

        Ok(StagedHandle {
            staged_name: self.staged_name.clone(),
            bytes_written: self.bytes_written,
        })
    }

    fn finish_deferred(mut self: Box<Self>) -> Result<Box<dyn UnsyncedStage>> {
        let name = Path::new(&self.staged_name);
        self.file
            .flush()
            .map_err(|e| NodhError::destination_io(name, e))?;
        // Start the write now, so a later wait finds most of it done. Only a hint: a
        // filesystem that refuses it still gets the full wait.
        Current::start_writeback(&self.file).ok();
        let handle = StagedHandle {
            staged_name: self.staged_name.clone(),
            bytes_written: self.bytes_written,
        };
        Ok(Box::new(LocalUnsynced {
            file: self.file,
            handle,
            unwaited: self.unwaited,
        }))
    }
}

impl Sink for LocalSink {
    fn caps(&self) -> &LocationCaps {
        &self.caps
    }

    fn begin(&self, _rel_path: &Path) -> Result<Box<dyn StagedWrite>> {
        let staged_name = self.next_staged_name();
        let path = self.staged_path(&staged_name);
        let shard = path.parent().unwrap_or(&self.root);
        let file = with_parent(shard, || File::create(&path))
            .map_err(|e| NodhError::destination_io(&path, e))?;

        Ok(Box::new(LocalStagedWrite {
            file,
            staged_name,
            bytes_written: 0,
            unwaited: Arc::clone(&self.unwaited),
        }))
    }

    fn resume(&self, staged_name: &str, offset: u64) -> Result<Option<Box<dyn StagedWrite>>> {
        let path = self.staged_path(staged_name);
        let Ok(md) = path.symlink_metadata() else {
            // The partial is gone — pruned by a run of another flow, or lost with the
            // volume. Copying from the beginning is the answer, not an error.
            return Ok(None);
        };
        if !md.is_file() || md.len() < offset {
            // Shorter than the index claims. Either the drive lost bytes it acknowledged
            // or something else wrote here; appending to it would produce a file whose
            // middle is missing and whose hash says otherwise.
            return Ok(None);
        }

        let mut file = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|e| NodhError::destination_io(&path, e))?;

        // Everything past the checkpoint goes. Those bytes were written but never hashed
        // by the run that wrote them — it died before it could record them — so the only
        // prefix whose hash is reproducible is the one the index knows about.
        file.set_len(offset)
            .map_err(|e| NodhError::destination_io(&path, e))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| NodhError::destination_io(&path, e))?;

        Ok(Some(Box::new(LocalStagedWrite {
            file,
            staged_name: staged_name.to_owned(),
            // Counted from the offset, so the handle this finishes with describes the
            // whole file rather than the tail this process happened to write.
            bytes_written: offset,
            unwaited: Arc::clone(&self.unwaited),
        })))
    }

    fn clone_into_staging(&self, src: &Path) -> Result<Option<StagedHandle>> {
        let staged_name = self.next_staged_name();
        let path = self.staged_path(&staged_name);
        let shard = path.parent().unwrap_or(&self.root);
        fs::create_dir_all(shard).map_err(|e| NodhError::destination_io(shard, e))?;
        let tmp = self.tmp_dir();

        // A cheap pre-check, not the guarantee — `clonefile` returns `EXDEV` on its own.
        // It is here because the cross-volume case is the *common* one for this tool (an
        // external drive is another volume) and two `stat`s are less than a failed
        // syscall plus the cleanup it needs.
        if !same_volume(src, &tmp) {
            return Ok(None);
        }

        // The size the clone will have. Read before the call rather than `stat`ing the
        // clone after it: the clone's own length is what the source had at the moment
        // `clonefile` ran, and the caller has to hash the source against exactly that.
        let Ok(md) = src.symlink_metadata() else {
            return Ok(None);
        };
        if !md.is_file() {
            return Ok(None);
        }

        if !Current::clone_file(src, &path)? {
            // Defensive. `clonefile` is documented not to leave a partial behind, and a
            // staged file nothing recorded would survive until the next run's prune —
            // which is the one thing the staging area must not accumulate.
            fs::remove_file(&path).ok();
            return Ok(None);
        }

        // `clonefile` reproduces the whole file object, flags included, and a staged file
        // carrying `UF_IMMUTABLE` cannot be renamed — a rename unlinks it from the staging
        // directory. The engine reapplies flags after publishing (`apply_after_publish`),
        // so clearing them here loses nothing and is the difference between this path
        // working and every `chflags uchg` file failing to back up.
        Current::set_flags(&path, 0).ok();

        // The same barrier `LocalStagedWrite::finish` takes, for the same reason and at
        // the same point: before the rename. A clone is cheap because it writes no data
        // blocks, not because it is exempt from durability — the extents it points at can
        // still be dirty in the source's page cache, and skipping this would buy speed by
        // quietly weakening the guarantee M1 set rather than by doing less work.
        File::open(&path)
            .and_then(|f| Current::barrier_sync(&f))
            .map_err(|e| NodhError::destination_io(&path, e))?;

        Ok(Some(StagedHandle {
            staged_name,
            bytes_written: md.len(),
        }))
    }

    fn commit(&self, staged: StagedHandle, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome> {
        // The writer is already closed; all that survives is the token, and the sink
        // rebuilds the staged path from it against its own root.
        let staged_path = self.staged_path(&staged.staged_name);
        let bytes_written = staged.bytes_written;

        let mut lost = apply_before_publish(&staged_path, meta, &self.caps);

        let final_path = self.data_path(rel_path);

        if let Ok(existing) = final_path.symlink_metadata() {
            if existing.is_dir() {
                // `rename` replaces a file with a file, but refuses to replace a
                // *directory* with one. A source path that was a directory yesterday
                // and is a file today would otherwise fail here forever.
                remove_any(&final_path)?;
            } else {
                // Publishing replaces what is there, which means unlinking it — and an
                // entry `nodh` itself made immutable or ACL-protected on a previous run,
                // mirroring a source that was, cannot be unlinked until that is
                // cleared. Without this a file only ever gets backed up once.
                unlock(&final_path, &self.caps);
            }
        }

        let parent = final_path.parent().unwrap_or(&self.root);
        with_parent(parent, || {
            Current::rename_replace(&staged_path, &final_path)
        })
        .map_err(|e| NodhError::destination_io(&final_path, e))?;

        // Only now, on the published path — see `apply_after_publish` for why an ACL
        // or an immutable flag applied any earlier makes the rename above impossible.
        lost |= apply_after_publish(&final_path, meta, &self.caps);

        Ok(CommitOutcome {
            bytes_written,
            meta_lost: lost,
        })
    }

    fn create_dir(&self, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome> {
        let path = self.data_path(rel_path);

        // The mirror image of the case in `commit`: a source path that was a file
        // yesterday and is a directory today. `create_dir_all` fails on the file that
        // is already sitting there, so it has to go first.
        if path.symlink_metadata().is_ok_and(|md| !md.is_dir()) {
            remove_any(&path)?;
        }

        fs::create_dir_all(&path).map_err(|e| NodhError::destination_io(&path, e))?;

        // Only the fields that do not lock the directory against its own children. An
        // ACL of `everyone deny delete`, or `UF_IMMUTABLE`, applied here would stop the
        // run writing the very files this directory was created to hold. The engine
        // calls `apply_meta` over every directory again once the tree is written, which
        // is where the rest of it lands.
        Ok(CommitOutcome {
            bytes_written: 0,
            meta_lost: apply_before_publish(&path, meta, &self.caps),
        })
    }

    fn create_symlink(&self, rel_path: &Path, target: &Path, meta: &Meta) -> Result<CommitOutcome> {
        let path = self.data_path(rel_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| NodhError::destination_io(parent, e))?;
        }

        // There is no atomic "replace with a symlink": `symlink(2)` fails with EEXIST
        // rather than overwriting. Removing first is the only option, and it is why a
        // symlink whose target changed is briefly absent where a regular file never is.
        remove_any(&path)?;

        Current::create_symlink(target, &path).map_err(|e| NodhError::destination_io(&path, e))?;

        Ok(CommitOutcome {
            bytes_written: 0,
            meta_lost: apply_published(&path, meta, &self.caps),
        })
    }

    fn create_hardlink(&self, rel_path: &Path, existing: &Path) -> Result<()> {
        let path = self.data_path(rel_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| NodhError::destination_io(parent, e))?;
        }
        remove_any(&path)?;

        let target = self.data_path(existing);
        fs::hard_link(&target, &path).map_err(|e| NodhError::destination_io(&path, e))
    }

    fn apply_meta(&self, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome> {
        let path = self.data_path(rel_path);
        if path.symlink_metadata().is_err() {
            return Err(NodhError::destination_io(
                &path,
                std::io::Error::from(std::io::ErrorKind::NotFound),
            ));
        }

        Ok(CommitOutcome {
            bytes_written: 0,
            meta_lost: apply_published(&path, meta, &self.caps),
        })
    }

    fn write_sidecar(&self, dir_rel: &Path, entries: &[SidecarEntry]) -> Result<()> {
        let dir = self.data_path(dir_rel);
        let path = dir.join(SIDECAR_FILE);

        if entries.is_empty() {
            return remove_any(&path);
        }

        fs::create_dir_all(&dir).map_err(|e| NodhError::destination_io(&dir, e))?;

        // Temp-then-rename in the same directory, for the same reason file bodies are
        // staged: a sidecar half-written by an interrupted run is metadata a restore
        // would read and act on. Same directory guarantees the same filesystem, so the
        // rename is atomic.
        let tmp = dir.join(format!("{SIDECAR_FILE}.tmp"));
        fs::write(&tmp, sidecar::encode(entries))
            .map_err(|e| NodhError::destination_io(&tmp, e))?;
        Current::rename_replace(&tmp, &path).map_err(|e| NodhError::destination_io(&path, e))
    }

    fn abort(&self, staged: StagedHandle) -> Result<()> {
        // `remove_any` rather than a bare `remove_file`: a staged write that failed
        // partway through metadata application can be carrying flags or an ACL of its
        // own, and one that cannot be deleted is an orphan in the staging area forever.
        remove_any(&self.staged_path(&staged.staged_name))
    }

    fn remove(&self, rel_path: &Path) -> Result<()> {
        remove_any(&self.data_path(rel_path))
    }

    fn prune_staging(&self, keep: &HashSet<String>) -> Result<u64> {
        let tmp = self.tmp_dir();
        let Ok(entries) = fs::read_dir(&tmp) else {
            // No staging directory is the same answer as an empty one. A destination
            // that has never been written to has no `.nodh/tmp`, and a run must not
            // fail before it starts over the absence of debris.
            return Ok(0);
        };

        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue; // not nodh's: see `prune_entries`
            };
            // A subfolder from `next_staged_name`. A version before the subfolders
            // staged files directly in `tmp/`, so a plain entry is still pruned.
            if is_shard(name) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                if let Ok(inner) = fs::read_dir(entry.path()) {
                    let prefix = format!("{STAGE_DIR}/{name}");
                    removed += self.prune_entries(inner, &prefix, keep);
                }
            } else {
                removed += self.prune_entry(&entry, name, STAGE_DIR, keep);
            }
        }
        Ok(removed)
    }

    fn stat(&self, rel_path: &Path) -> Result<Option<Meta>> {
        let path = self.data_path(rel_path);
        if path.symlink_metadata().is_err() {
            return Ok(None);
        }
        crate::source::read_meta(&path).map(Some)
    }

    fn flush_durable(&self) -> Result<()> {
        // Taken out before the flush, so a file that skips its wait while the flush
        // runs goes into the next one.
        let Unwaited { held, whole_volume } =
            std::mem::take(&mut *self.unwaited.lock().unwrap_or_else(PoisonError::into_inner));
        let flushed = if whole_volume {
            Current::flush_volume(&self.root)
        } else {
            // The same wait as safe mode, then the same flush, only later.
            held.iter()
                .try_for_each(Current::barrier_sync)
                .map_err(|e| NodhError::destination_io(&self.root, e))
                .and_then(|()| Current::full_sync(&self.root))
        };
        flushed.inspect_err(|_| {
            // The files are not known to be on the drive, and the held ones are gone
            // from the list, so the next call must flush the whole volume.
            self.unwaited
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .whole_volume = true;
        })
    }

    fn can_skip_file_waits(&self) -> bool {
        Current::FLUSHES_VOLUME
    }

    fn background_waits(&self) -> usize {
        Current::BACKGROUND_WAITS
    }

    fn open_for_read(&self, rel_path: &Path) -> Result<Box<dyn ReadSeek>> {
        let path = self.data_path(rel_path);
        File::open(&path)
            .map(|f| Box::new(f) as Box<dyn ReadSeek>)
            .map_err(|e| NodhError::destination_io(&path, e))
    }
}

/// Removes whatever is at `path` — file, symlink, or directory — idempotently.
///
/// `remove_file` alone was not enough: it fails with `EPERM` on a directory, so a
/// source entry that changed from a file into a directory could never be replaced.
/// A dangling symlink is removed as a link, never followed.
/// Whether two paths sit on the same device, as `st_dev` reports it.
///
/// Anything that cannot be `stat`ed is "no": the answer is only ever used to decide
/// whether to *try* a clone, and being wrong in that direction costs a copy rather than
/// a wrong file.
fn same_volume(a: &Path, b: &Path) -> bool {
    match (device_of(a), device_of(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The device `path` sits on, without following a symlink. `None` if it cannot be read.
fn device_of(path: &Path) -> Option<u64> {
    let md = path.symlink_metadata().ok()?;
    Current::entry_stat(path, &md).ok().map(|st| st.dev)
}

fn remove_any(path: &Path) -> Result<()> {
    let Ok(md) = path.symlink_metadata() else {
        // Already gone is the desired end state, not a failure.
        return Ok(());
    };

    let result = if md.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };

    let Err(e) = result else {
        return Ok(());
    };
    if e.kind() == std::io::ErrorKind::NotFound {
        return Ok(());
    }

    // An entry carrying `UF_IMMUTABLE`, or an ACL denying delete, cannot be unlinked
    // until those are cleared — and nodh is what put them there, mirroring a source that
    // had them. Refusing to clear its own handiwork would make such an entry
    // permanently unreplaceable.
    Current::set_flags(path, 0).ok();
    Current::clear_acl(path).ok();

    let retry = if md.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };

    match retry {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(NodhError::destination_io(path, e)),
    }
}

/// Metadata that has to be in place *before* the entry is published.
///
/// Extended attributes, ownership and mode. None of these prevents the `rename` that
/// publishes a staged file, so applying them here means the file appears at its final
/// path already carrying them — there is no moment at which it exists with the wrong
/// owner or the wrong permissions.
///
/// `chown` comes before `chmod` because `chown` clears the setuid and setgid bits: a
/// `chmod 4755` applied first and a `chown` applied second silently produces `0755`, a
/// permission change nothing reports and nobody notices until a restored binary stops
/// working.
///
/// Returns what had to be left off. Any loss is what the caller records in
/// `files.meta_offloaded` and what decides whether the entry needs a `.nodhmeta` sidecar.
///
/// Nothing here fails the entry. A destination that cannot hold a field is the case the
/// index and the sidecars exist for; returning an error would mean a single exFAT drive
/// could not be backed up to at all.
fn apply_before_publish(path: &Path, meta: &Meta, caps: &LocationCaps) -> MetaLoss {
    let mut lost = MetaLoss::NONE;

    if caps.xattrs {
        for (name, value) in &meta.xattrs {
            // Per-attribute, not all-or-nothing: `com.apple.FinderInfo` is refused by
            // some filesystems that accept everything else, and losing one attribute
            // should not discard the rest.
            if Current::set_xattr(path, name, value).is_err() {
                lost |= MetaLoss::XATTRS;
            }
        }
    } else if !meta.xattrs.is_empty() {
        lost |= MetaLoss::XATTRS;
    }

    if caps.ownership {
        if Current::set_owner(path, meta.uid, meta.gid).is_err() {
            lost |= MetaLoss::OWNER;
        }
    } else {
        lost |= MetaLoss::OWNER;
    }

    // Skipped for symlinks, and this is not a nicety: `fs::set_permissions` follows the
    // link, so applying a symlink's mode here would chmod its *target* — a file the
    // backup was told to leave alone. macOS ignores a symlink's own permission bits
    // anyway, so there is nothing lost by not setting them.
    if !is_symlink(meta) {
        if caps.posix_mode {
            let mode = meta.mode & 0o7777;
            if Current::set_mode(path, mode).is_err() {
                lost |= MetaLoss::PERMISSIONS;
            }
        } else {
            lost |= MetaLoss::PERMISSIONS;
        }
    }

    lost
}

/// Metadata that can only be applied *after* the entry is at its final path.
///
/// The ACL, the BSD flags, the Windows attributes and the timestamps, in that order.
///
/// These come last because each of them can make the entry impossible to move or to
/// write again. An ACL of `everyone deny delete` applied to a staged file makes the
/// `rename` that publishes it fail with `EPERM` — the rename unlinks it from the
/// staging directory, which is exactly what the ACL forbids. `UF_IMMUTABLE` does the
/// same, and blocks every write after it besides. Applying them to the published path
/// is the only order in which a file carrying either one can be backed up at all.
///
/// Timestamps go last of the three because setting an ACL or a flag dirties `ctime`,
/// and because every step of [`apply_before_publish`] dirtied `mtime`.
///
/// The cost is a brief moment where the published entry has its bytes and its
/// permissions but not yet its ACL. That is unavoidable: there is no way to rename a
/// file you have already made immutable.
fn apply_after_publish(path: &Path, meta: &Meta, caps: &LocationCaps) -> MetaLoss {
    let mut lost = MetaLoss::NONE;

    // Symlinks are skipped: macOS cannot store an ACL on one at all — `acl_set_link_np`
    // answers `ENOTSUP` even for the empty ACL that clears it. Attempting it anyway
    // reported every symlink as offloaded, which put a `.nodhmeta` sidecar into an
    // otherwise lossless APFS mirror listing links that had lost nothing.
    if !is_symlink(meta) {
        if caps.xattrs {
            match &meta.acl {
                Some(text) => {
                    if Current::write_acl(path, text).is_err() {
                        lost |= MetaLoss::ACL;
                    }
                }
                // Take an ACL away as well as put one on: a destination entry carrying
                // an ACL its source no longer has is not a mirror.
                None => {
                    if Current::clear_acl(path).is_err() {
                        lost |= MetaLoss::ACL;
                    }
                }
            }
        } else if meta.acl.is_some() {
            lost |= MetaLoss::ACL;
        }
    }

    // Only attempted when there is something to set. `lchflags(path, 0)` on a
    // filesystem with no flags would report a failure about a field the entry does not
    // have, and offload every entry on it for no reason.
    if meta.flags != 0 && Current::set_flags(path, meta.flags).is_err() {
        lost |= MetaLoss::FLAGS;
    }

    // Before the times, which setting attributes would not disturb on Windows but
    // which go last everywhere else too. Symlinks are skipped, as for the ACL.
    if let Some(attrs) = meta.win_attrs
        && !is_symlink(meta)
        && !matches!(Current::set_win_attrs(path, attrs), Ok(true))
    {
        lost |= MetaLoss::WIN_ATTRS;
    }

    match Current::set_times(path, meta.mtime_ns, meta.atime_ns, meta.btime_ns) {
        Ok(applied) => {
            if !applied.modified {
                lost |= MetaLoss::MODIFIED_TIME;
            }
            if !applied.created {
                lost |= MetaLoss::CREATED_TIME;
            }
        }
        Err(_) => lost |= MetaLoss::MODIFIED_TIME | MetaLoss::CREATED_TIME,
    }

    lost
}

/// Applies every field to an entry that is already at its final path.
///
/// Unlocks first: an entry left `UF_IMMUTABLE` or ACL-protected by an earlier run
/// cannot be written to at all, so a reapply would fail on every field it tried. The
/// unlock is best-effort — a destination with no flags and no ACLs has nothing to
/// clear and says so, which is not an error.
fn apply_published(path: &Path, meta: &Meta, caps: &LocationCaps) -> MetaLoss {
    unlock(path, caps);
    apply_before_publish(path, meta, caps) | apply_after_publish(path, meta, caps)
}

/// Clears whatever would stop `path` being modified. Failures are expected and ignored.
fn unlock(path: &Path, caps: &LocationCaps) {
    Current::set_flags(path, 0).ok();
    if caps.xattrs {
        Current::clear_acl(path).ok();
    }
}

/// Whether this entry is a symlink, from the type bits its mode always carries.
fn is_symlink(meta: &Meta) -> bool {
    crate::source::kind_from_mode(meta.mode) == EntryKind::Symlink
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps;
    #[cfg(all(test, unix))]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn past_the_held_limit_only_a_whole_volume_flush_is_left() {
        // Each held file is an open descriptor, so the list must stop growing. Past the
        // limit the open files are closed and the flush covers the whole volume.
        let dest = TempDest::new("held");
        // A file, not the folder: Windows opens a folder only with backup semantics.
        let held = dest.0.join("held.bin");
        fs::write(&held, b"").unwrap();
        let open = || File::open(&held).unwrap();
        let mut unwaited = Unwaited::default();
        for _ in 0..HELD_FILES {
            unwaited.add(open());
        }
        assert_eq!(unwaited.held.len(), HELD_FILES);
        assert!(!unwaited.whole_volume);

        unwaited.add(open());
        assert!(unwaited.held.is_empty());
        assert!(unwaited.whole_volume);
        unwaited.add(open());
        assert!(unwaited.held.is_empty());
    }

    struct TempDest(PathBuf);

    impl TempDest {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodh-sink-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::remove_dir_all(&path).ok();
            fs::create_dir_all(path.join(".nodh").join("tmp")).unwrap();
            fs::create_dir_all(path.join("data")).unwrap();
            Self(path)
        }

        fn sink(&self) -> LocalSink {
            LocalSink::new(&self.0, caps::probe(&self.0).unwrap())
        }
    }

    impl Drop for TempDest {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    /// An empty keep-set, for the runs with no checkpointed partial to protect.
    fn nothing() -> HashSet<String> {
        HashSet::new()
    }

    fn meta() -> Meta {
        Meta {
            size: 5,
            mtime_ns: 1_600_000_000_123_456_789,
            ctime_ns: 1_600_000_000_123_456_789,
            btime_ns: None,
            atime_ns: 1_600_000_000_000_000_000,
            mode: 0o100_640,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 2,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    #[test]
    fn a_restore_sink_writes_flat_with_no_data_prefix() {
        // `nodh restore --to <dir>` wants files directly at `<dir>/<rel_path>`, not nested
        // under a `data/` folder mimicking a registered destination location's layout.
        let root = std::env::temp_dir().join(format!(
            "nodh-sink-restore-flat-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::remove_dir_all(&root).ok();
        fs::create_dir_all(&root).unwrap();

        let sink = LocalSink::for_restore(&root, caps::probe(&root).unwrap());
        assert_eq!(sink.data_path(Path::new("a/b.txt")), root.join("a/b.txt"));

        let staged = sink.begin(Path::new("a/b.txt")).unwrap();
        let handle = staged.finish().unwrap();
        sink.commit(handle, Path::new("a/b.txt"), &meta()).unwrap();

        assert!(root.join("a/b.txt").exists());
        assert!(
            !root.join("data").exists(),
            "a restore target must not grow a data/ folder"
        );

        fs::remove_dir_all(&root).ok();
    }

    // Unix only: the relative path holds `q:`, which Windows reads as a drive.
    #[test]
    #[cfg(all(test, unix))]
    fn names_are_mapped_only_when_the_destination_needs_it() {
        let dest = TempDest::new("mapped");
        let rel = Path::new("q: why?/a.txt");
        let mapped = dest
            .0
            .join("data")
            .join("q\u{F022} why\u{F025}")
            .join("a.txt");

        let mut caps = caps::probe(&dest.0).unwrap();
        assert!(!caps.needs_name_mapping);
        let plain = LocalSink::new(&dest.0, caps.clone());
        assert_eq!(plain.data_path(rel), dest.0.join("data").join(rel));

        caps.needs_name_mapping = true;
        let sink = LocalSink::new(&dest.0, caps);
        assert_eq!(sink.data_path(rel), mapped);
        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();
        assert_eq!(fs::read(&mapped).unwrap(), b"hello");
        assert!(sink.stat(rel).unwrap().is_some());
    }

    #[test]
    fn nothing_appears_at_the_final_path_until_commit() {
        // The whole point of staging: an interrupted copy must not leave a truncated
        // file where a complete one belongs.
        let dest = TempDest::new("staging");
        let sink = dest.sink();
        let rel = Path::new("sub/a.txt");

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        assert!(
            !sink.data_path(rel).exists(),
            "file published before commit"
        );

        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();
        assert_eq!(fs::read(sink.data_path(rel)).unwrap(), b"hello");
    }

    #[test]
    fn commit_reports_the_bytes_it_wrote() {
        let dest = TempDest::new("bytes");
        let sink = dest.sink();
        let mut staged = sink.begin(Path::new("a.txt")).unwrap();
        staged.write_all(b"hello").unwrap();
        let handle = staged.finish().unwrap();
        assert_eq!(handle.bytes_written, 5, "the handle carries the checkpoint");

        let outcome = sink.commit(handle, Path::new("a.txt"), &meta()).unwrap();
        assert_eq!(outcome.bytes_written, 5);
    }

    #[cfg(all(test, unix))]
    #[test]
    fn commit_applies_mode_and_mtime_on_a_capable_destination() {
        let dest = TempDest::new("meta");
        let sink = dest.sink();
        let rel = Path::new("a.txt");

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();

        let md = fs::metadata(sink.data_path(rel)).unwrap();
        assert_eq!(md.permissions().mode() & 0o777, 0o640);

        let written = filetime::FileTime::from_last_modification_time(&md);
        assert_eq!(written.seconds(), 1_600_000_000);
        assert_eq!(written.nanoseconds(), 123_456_789, "APFS keeps nanoseconds");
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn apfs_commits_report_no_offload() {
        let dest = TempDest::new("offload");
        let sink = dest.sink();
        let mut staged = sink.begin(Path::new("a.txt")).unwrap();
        staged.write_all(b"x").unwrap();
        let outcome = sink
            .commit(staged.finish().unwrap(), Path::new("a.txt"), &meta())
            .unwrap();
        assert!(
            !outcome.meta_offloaded(),
            "APFS stores every field natively"
        );
    }

    #[test]
    fn commit_creates_missing_parent_directories() {
        let dest = TempDest::new("parents");
        let sink = dest.sink();
        let rel = Path::new("a/b/c/deep.txt");
        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"x").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();
        assert!(sink.data_path(rel).is_file());
    }

    #[test]
    fn begin_recreates_a_staging_folder_removed_mid_run() {
        let dest = TempDest::new("staging-gone");
        let sink = dest.sink();
        let first = sink.begin(Path::new("a.txt")).unwrap();
        sink.commit(first.finish().unwrap(), Path::new("a.txt"), &meta())
            .unwrap();
        fs::remove_dir_all(sink.tmp_dir()).unwrap();

        let mut staged = sink.begin(Path::new("b.txt")).unwrap();
        staged.write_all(b"x").unwrap();
        sink.commit(staged.finish().unwrap(), Path::new("b.txt"), &meta())
            .unwrap();
        assert_eq!(fs::read(sink.data_path(Path::new("b.txt"))).unwrap(), b"x");
    }

    #[test]
    fn abort_discards_the_staged_file() {
        let dest = TempDest::new("abort");
        let sink = dest.sink();
        let rel = Path::new("a.txt");
        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"partial").unwrap();
        let staged_path = sink.staged_path(staged.staged_name());

        sink.abort(staged.finish().unwrap()).unwrap();
        assert!(!staged_path.exists());
        assert!(!sink.data_path(rel).exists());
    }

    #[test]
    fn concurrent_writes_get_distinct_staged_names() {
        let dest = TempDest::new("unique");
        let sink = dest.sink();
        let a = sink.begin(Path::new("a.txt")).unwrap();
        let b = sink.begin(Path::new("b.txt")).unwrap();
        assert_ne!(a.staged_name(), b.staged_name());
    }

    #[test]
    fn a_fresh_sink_does_not_restart_the_staged_name_counter() {
        // The bug this guards against: an interrupted run leaves a low counter value
        // (0, 1, 2, ...) recorded as `files.staged_name` for a partial it will resume.
        // A second `LocalSink` built afterward, same process, must not hand its first
        // new file that exact name — doing so truncates the partial's bytes out from
        // under the run that is about to resume it.
        let dest = TempDest::new("noreset");
        let first = dest.sink();
        let names: Vec<String> = (0..5)
            .map(|i| {
                first
                    .begin(Path::new(&format!("f{i}.txt")))
                    .unwrap()
                    .staged_name()
                    .to_owned()
            })
            .collect();

        let second = dest.sink();
        let next = second.begin(Path::new("new.txt")).unwrap();
        assert!(
            !names.contains(&next.staged_name().to_owned()),
            "a new sink reused a name the previous one already handed out: {:?} vs {names:?}",
            next.staged_name()
        );
    }

    #[test]
    fn stat_is_none_before_a_commit_and_some_after() {
        let dest = TempDest::new("stat");
        let sink = dest.sink();
        let rel = Path::new("a.txt");
        assert!(sink.stat(rel).unwrap().is_none());

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();

        assert_eq!(sink.stat(rel).unwrap().unwrap().size, 5);
    }

    #[test]
    fn open_for_read_hands_back_the_published_bytes() {
        use std::io::Read;

        let dest = TempDest::new("openread");
        let sink = dest.sink();
        let rel = Path::new("a.txt");

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();

        let mut got = Vec::new();
        sink.open_for_read(rel)
            .unwrap()
            .read_to_end(&mut got)
            .unwrap();
        assert_eq!(got, b"hello");
    }

    #[test]
    fn open_for_read_on_a_missing_path_is_a_destination_error() {
        let dest = TempDest::new("openread-missing");
        let Err(err) = dest.sink().open_for_read(Path::new("never.txt")) else {
            panic!("expected a destination error");
        };
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[test]
    fn removing_an_absent_path_succeeds() {
        // Idempotent by design: a re-run of a prune must not fail on work already done.
        let dest = TempDest::new("remove");
        assert!(dest.sink().remove(Path::new("never-existed")).is_ok());
    }

    #[test]
    fn awkward_but_legal_rel_paths_reach_the_destination_intact() {
        let dest = TempDest::new("awkward");
        let sink = dest.sink();

        for name in [
            "cafe\u{301}.txt",
            "caf\u{e9}.txt",
            "\u{1f4b8}.txt",
            "a b/ c .txt",
        ] {
            let rel = PathBuf::from(name);
            let mut staged = sink.begin(&rel).unwrap();
            staged.write_all(b"x").unwrap();
            sink.commit(staged.finish().unwrap(), &rel, &meta())
                .unwrap();
            assert!(sink.data_path(&rel).is_file(), "lost {name:?}");
        }
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn a_filename_the_destination_rejects_is_an_error_not_a_panic() {
        // APFS and HFS+ enforce UTF-8 and reject invalid byte sequences with EILSEQ.
        // A source volume that does *not* enforce it — exFAT, SMB, a foreign-formatted
        // disk — can hand `nodh` such a name, and the copy must fail as one reportable
        // per-file error rather than taking the run down.
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dest = TempDest::new("eilseq");
        let sink = dest.sink();
        let rel = PathBuf::from(OsStr::from_bytes(b"\xff\xfe.jpg"));

        let mut staged = sink.begin(&rel).unwrap();
        staged.write_all(b"x").unwrap();

        let err = sink
            .commit(staged.finish().unwrap(), &rel, &meta())
            .unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
        // And the operator is told which file, not just "IO error".
        assert!(
            err.user_message().contains(".jpg"),
            "{}",
            err.user_message()
        );
    }

    #[test]
    fn a_copy_runs_end_to_end_through_trait_objects() {
        // The reason the traits are shaped the way they are. A run pairs two locations
        // chosen at runtime, so the engine only ever holds `Box<dyn Source>` and
        // `Box<dyn Sink>` — this drives a whole staged write through that indirection.
        use nodh_core::traits::{ScanCfg, Source};
        use std::io::Read;

        let src_dir = TempDest::new("dyn-src");
        fs::write(src_dir.0.join("a.txt"), b"hello").unwrap();

        let dest = TempDest::new("dyn-dst");
        let source: Box<dyn Source> = Box::new(crate::LocalSource::new());
        let sink: Box<dyn Sink> = Box::new(dest.sink());

        let entry = source
            .walk(&src_dir.0, &ScanCfg::default())
            .filter_map(std::result::Result::ok)
            .find(|e| e.rel_path == Path::new("a.txt"))
            .expect("file not walked");

        let mut bytes = Vec::new();
        source
            .open(&src_dir.0.join("a.txt"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();

        let mut staged = sink.begin(&entry.rel_path).unwrap();
        staged.write_all(&bytes).unwrap();
        let outcome = sink
            .commit(staged.finish().unwrap(), &entry.rel_path, &entry.meta)
            .unwrap();

        assert_eq!(outcome.bytes_written, 5);
        assert_eq!(
            fs::read(dest.0.join("data").join("a.txt")).unwrap(),
            b"hello"
        );
        assert_eq!(sink.stat(&entry.rel_path).unwrap().unwrap().size, 5);
    }

    fn dir_meta(mode: u32) -> Meta {
        let mut m = meta();
        m.mode = nodh_os::types::mode::S_IFDIR | mode;
        m
    }

    fn link_meta() -> Meta {
        let mut m = meta();
        m.mode = nodh_os::types::mode::S_IFLNK | 0o777;
        m
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_directory_is_created_with_its_own_mode() {
        // Before this, directories only came into existence as a side effect of
        // create_dir_all on a file's parent, which gave them the process umask instead
        // of the source's permissions. A 0700 private directory silently became 0755.
        let dest = TempDest::new("mkdir");
        let sink = dest.sink();
        let rel = Path::new("private/inner");

        sink.create_dir(rel, &dir_meta(0o700)).unwrap();

        let md = fs::symlink_metadata(sink.data_path(rel)).unwrap();
        assert!(md.is_dir());
        assert_eq!(md.mode() & 0o777, 0o700, "got {:o}", md.mode() & 0o777);
    }

    #[test]
    fn creating_a_directory_twice_is_not_an_error() {
        // A re-run walks the same tree, so this happens on every incremental backup.
        let dest = TempDest::new("mkdir-twice");
        let sink = dest.sink();
        let rel = Path::new("a");
        sink.create_dir(rel, &dir_meta(0o755)).unwrap();
        sink.create_dir(rel, &dir_meta(0o755)).unwrap();
    }

    #[test]
    fn a_symlink_is_stored_as_a_link_with_its_target_text_intact() {
        // The raw text, not a resolved path. Resolving a relative link on the way in
        // stops it being relative, and the restored tree then points at the machine it
        // was backed up from.
        let dest = TempDest::new("symlink");
        let sink = dest.sink();
        let rel = Path::new("sub/link");
        let target = Path::new("../elsewhere/target.txt");

        sink.create_symlink(rel, target, &link_meta()).unwrap();

        let path = sink.data_path(rel);
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
        assert_eq!(fs::read_link(&path).unwrap(), target);
    }

    #[cfg(all(test, unix))]
    #[test]
    fn applying_a_symlinks_metadata_does_not_chmod_its_target() {
        // `fs::set_permissions` follows the link. Applying a symlink's mode through it
        // would change a file the backup was told to leave alone — and on a restore,
        // silently loosen permissions on whatever the link happens to point at.
        let dest = TempDest::new("symlink-chmod");
        let sink = dest.sink();

        let victim = Path::new("victim.txt");
        let mut staged = sink.begin(victim).unwrap();
        staged.write_all(b"secret").unwrap();
        let mut secret = meta();
        secret.mode = 0o100_600;
        sink.commit(staged.finish().unwrap(), victim, &secret)
            .unwrap();

        sink.create_symlink(Path::new("link"), Path::new("victim.txt"), &link_meta())
            .unwrap();

        let mode = fs::symlink_metadata(sink.data_path(victim)).unwrap().mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "the symlink's 0777 reached its target: {:o}",
            mode & 0o777
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_hardlink_shares_an_inode_rather_than_copying_bytes() {
        let dest = TempDest::new("hardlink");
        let sink = dest.sink();
        let first = Path::new("a.txt");

        let mut staged = sink.begin(first).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), first, &meta())
            .unwrap();

        let second = Path::new("sub/b.txt");
        sink.create_hardlink(second, first).unwrap();

        let a = fs::symlink_metadata(sink.data_path(first)).unwrap();
        let b = fs::symlink_metadata(sink.data_path(second)).unwrap();
        assert_eq!(a.ino(), b.ino(), "the second path is a copy, not a link");
        assert_eq!(fs::read(sink.data_path(second)).unwrap(), b"hello");
    }

    #[test]
    fn a_sidecar_is_written_and_then_removed_when_it_empties() {
        // A directory that stops having offloaded entries must stop having a sidecar,
        // or a stale one outlives the metadata it describes and a restore reads it.
        let dest = TempDest::new("sidecar");
        let sink = dest.sink();
        let dir = Path::new("docs");
        sink.create_dir(dir, &dir_meta(0o755)).unwrap();

        let entry = SidecarEntry::new(std::ffi::OsStr::new("a.pdf"), &meta());
        sink.write_sidecar(dir, std::slice::from_ref(&entry))
            .unwrap();

        let path = sink.data_path(dir).join(SIDECAR_FILE);
        let decoded = sidecar::decode(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(decoded.entries.len(), 1);
        assert_eq!(decoded.entries[0].mode, meta().mode);

        sink.write_sidecar(dir, &[]).unwrap();
        assert!(!path.exists(), "the stale sidecar was left behind");

        // Removing one that was never there is not an error either.
        sink.write_sidecar(dir, &[]).unwrap();
    }

    #[test]
    fn a_flow_prefix_keeps_two_flows_out_of_each_others_trees() {
        let dest = TempDest::new("prefix");
        let caps = caps::probe(&dest.0).unwrap();
        let nightly = LocalSink::with_prefix(&dest.0, caps.clone(), "nightly", "uuid-nightly");
        let weekly = LocalSink::with_prefix(&dest.0, caps, "weekly", "uuid-weekly");
        let rel = Path::new("same-name.txt");

        for (sink, body) in [(&nightly, &b"n"[..]), (&weekly, &b"w"[..])] {
            let mut staged = sink.begin(rel).unwrap();
            staged.write_all(body).unwrap();
            sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();
        }

        assert_eq!(fs::read(nightly.data_path(rel)).unwrap(), b"n");
        assert_eq!(fs::read(weekly.data_path(rel)).unwrap(), b"w");
        assert_eq!(
            nightly.data_path(rel),
            dest.0.join("data/nightly/same-name.txt")
        );
    }

    #[test]
    fn pruning_clears_this_flows_orphans_and_leaves_another_flows_alone() {
        // Staging is shared by every flow writing into one drive. Pruning by "everything
        // in tmp/" would delete the in-flight writes of a run that is still going.
        let dest = TempDest::new("prune");
        let caps = caps::probe(&dest.0).unwrap();
        let nightly = LocalSink::with_prefix(&dest.0, caps.clone(), "nightly", "uuid-nightly");
        let weekly = LocalSink::with_prefix(&dest.0, caps, "weekly", "uuid-weekly");

        let tmp = nightly.tmp_dir();
        fs::write(tmp.join("uuid-nightly-999-0"), b"orphan").unwrap();
        fs::write(tmp.join("uuid-nightly-999-1"), b"orphan").unwrap();
        fs::write(tmp.join("uuid-weekly-1000-0"), b"in flight").unwrap();

        assert_eq!(nightly.prune_staging(&nothing()).unwrap(), 2);
        assert!(!tmp.join("uuid-nightly-999-0").exists());
        assert!(!tmp.join("uuid-nightly-999-1").exists());
        assert!(
            tmp.join("uuid-weekly-1000-0").exists(),
            "another flow's staged write was deleted out from under it"
        );

        // Nothing left of its own to find the second time.
        assert_eq!(nightly.prune_staging(&nothing()).unwrap(), 0);

        // And the other flow still owns its own debris, once it comes to collect it.
        assert_eq!(weekly.prune_staging(&nothing()).unwrap(), 1);
    }

    #[test]
    fn pruning_keeps_the_partial_the_index_still_names() {
        // The difference between debris and a checkpoint is not visible in the staging
        // directory — both are files a dead process left. Only the index knows, and if
        // this set is ever ignored, every resume is deleted by the run meant to use it.
        let dest = TempDest::new("prunekeep");
        let caps = caps::probe(&dest.0).unwrap();
        let sink = LocalSink::with_prefix(&dest.0, caps, "nightly", "uuid-nightly");

        let tmp = sink.tmp_dir();
        fs::write(tmp.join("uuid-nightly-999-0"), b"debris").unwrap();
        fs::write(tmp.join("uuid-nightly-999-1"), b"checkpointed").unwrap();

        let keep: HashSet<String> = ["tmp/uuid-nightly-999-1".to_owned()].into_iter().collect();
        assert_eq!(sink.prune_staging(&keep).unwrap(), 1);
        assert!(!tmp.join("uuid-nightly-999-0").exists());
        assert!(
            tmp.join("uuid-nightly-999-1").exists(),
            "a checkpointed partial was deleted before it could be resumed"
        );
    }

    #[test]
    fn staged_files_are_spread_over_subfolders_and_pruned_there() {
        let dest = TempDest::new("shards");
        let caps = caps::probe(&dest.0).unwrap();
        let sink = LocalSink::with_prefix(&dest.0, caps, "nightly", "uuid-nightly");

        let names: Vec<String> = (0..3)
            .map(|_| {
                let staged = sink.begin(Path::new("a.txt")).unwrap();
                staged.staged_name().to_owned()
            })
            .collect();
        let shards: HashSet<_> = names
            .iter()
            .map(|n| n.rsplit_once('/').unwrap().0)
            .collect();
        assert_eq!(
            shards.len(),
            3,
            "three files went into one folder: {names:?}"
        );
        for name in &names {
            assert!(sink.staged_path(name).is_file(), "{name} is not staged");
        }

        let keep: HashSet<String> = [names[1].clone()].into_iter().collect();
        assert_eq!(sink.prune_staging(&keep).unwrap(), 2);
        assert!(!sink.staged_path(&names[0]).exists());
        assert!(
            sink.staged_path(&names[1]).exists(),
            "the kept partial was deleted"
        );
        assert!(!sink.staged_path(&names[2]).exists());
    }

    #[test]
    fn a_folder_in_staging_that_is_not_a_shard_is_left_alone() {
        let dest = TempDest::new("notshard");
        let sink = dest.sink();
        let other = sink.tmp_dir().join("zz");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("file"), b"x").unwrap();
        assert_eq!(sink.prune_staging(&nothing()).unwrap(), 0);
        assert!(other.join("file").exists());
    }

    #[test]
    fn resuming_appends_to_what_was_already_staged() {
        let dest = TempDest::new("resume");
        let sink = dest.sink();

        let mut staged = sink.begin(Path::new("big.bin")).unwrap();
        staged.write_all(b"first half ").unwrap();
        staged.sync().unwrap();
        let name = staged.staged_name().to_owned();
        let offset = staged.bytes_written();
        drop(staged);

        let mut resumed = sink.resume(&name, offset).unwrap().expect("not resumable");
        assert_eq!(
            resumed.bytes_written(),
            offset,
            "a resumed handle has to describe the whole file, not the tail"
        );
        resumed.write_all(b"second half").unwrap();
        let handle = resumed.finish().unwrap();

        sink.commit(handle, Path::new("big.bin"), &meta()).unwrap();
        assert_eq!(
            fs::read(sink.data_path(Path::new("big.bin"))).unwrap(),
            b"first half second half"
        );
    }

    #[test]
    fn resuming_discards_whatever_was_written_past_the_checkpoint() {
        // The crash case. The kernel can flush bytes after the last checkpoint, and the
        // run that wrote them died before hashing them — so the only prefix whose hash
        // can be reproduced is the one the index knows about.
        let dest = TempDest::new("resumetrunc");
        let sink = dest.sink();

        let mut staged = sink.begin(Path::new("big.bin")).unwrap();
        staged.write_all(b"kept").unwrap();
        staged.sync().unwrap();
        staged.write_all(b" and unhashed").unwrap();
        let name = staged.staged_name().to_owned();
        drop(staged);

        let mut resumed = sink.resume(&name, 4).unwrap().expect("not resumable");
        resumed.write_all(b" tail").unwrap();
        let handle = resumed.finish().unwrap();
        assert_eq!(handle.bytes_written, 9);

        sink.commit(handle, Path::new("big.bin"), &meta()).unwrap();
        assert_eq!(
            fs::read(sink.data_path(Path::new("big.bin"))).unwrap(),
            b"kept tail"
        );
    }

    #[test]
    fn a_partial_that_cannot_be_trusted_reports_itself_rather_than_failing() {
        // Both answers are "copy it from the beginning", which is a normal outcome and
        // not something the caller should have to dig out of an error.
        let dest = TempDest::new("resumenone");
        let sink = dest.sink();

        assert!(
            sink.resume("tmp/never-existed", 10).unwrap().is_none(),
            "a staged file that is gone is not resumable"
        );

        let mut staged = sink.begin(Path::new("big.bin")).unwrap();
        staged.write_all(b"short").unwrap();
        let name = staged.staged_name().to_owned();
        drop(staged);

        assert!(
            sink.resume(&name, 500).unwrap().is_none(),
            "a drive that came back shorter than it acknowledged is not a prefix to append to"
        );
    }

    #[test]
    fn a_staged_name_starts_with_its_flows_tag() {
        // The property `prune_staging` matches on. If the naming and the pruning ever
        // disagree, pruning silently stops finding anything.
        let dest = TempDest::new("stagename");
        let caps = caps::probe(&dest.0).unwrap();
        let sink = LocalSink::with_prefix(&dest.0, caps, "nightly", "uuid-nightly");

        let staged = sink.begin(Path::new("a.txt")).unwrap();
        let (shard, file) = staged.staged_name().rsplit_once('/').unwrap();
        assert!(shard.starts_with("tmp/"), "got {}", staged.staged_name());
        assert!(
            is_shard(&shard["tmp/".len()..]),
            "got {}",
            staged.staged_name()
        );
        assert!(
            file.starts_with("uuid-nightly-"),
            "got {}",
            staged.staged_name()
        );
    }

    #[test]
    fn pruning_a_destination_that_has_never_been_written_to_is_not_an_error() {
        let dest = TempDest::new("prunebare");
        let sink = dest.sink();
        fs::remove_dir_all(sink.tmp_dir()).unwrap();
        assert_eq!(sink.prune_staging(&nothing()).unwrap(), 0);
    }

    #[test]
    fn an_abandoned_write_survives_until_it_is_pruned() {
        // `LocalStagedWrite` deliberately does not clean up on drop — the orphan is the
        // evidence a run died. This pins both halves of that contract.
        let dest = TempDest::new("evidence");
        let caps = caps::probe(&dest.0).unwrap();
        let sink = LocalSink::with_prefix(&dest.0, caps, "", "uuid-x");

        let mut staged = sink.begin(Path::new("a.txt")).unwrap();
        staged.write_all(b"partial").unwrap();
        let path = sink.staged_path(staged.staged_name());
        drop(staged);

        assert!(path.exists(), "the evidence was cleaned up on drop");
        assert_eq!(sink.prune_staging(&nothing()).unwrap(), 1);
        assert!(!path.exists());
    }

    #[test]
    fn remove_handles_a_directory_not_only_a_file() {
        // `remove_file` fails with EPERM on a directory, so a source entry that changed
        // from a file into a directory could never be replaced.
        let dest = TempDest::new("rmdir");
        let sink = dest.sink();
        let rel = Path::new("thing");

        sink.create_dir(rel, &dir_meta(0o755)).unwrap();
        sink.create_dir(&rel.join("child"), &dir_meta(0o755))
            .unwrap();
        sink.remove(rel).unwrap();
        assert!(!sink.data_path(rel).exists());

        // And removing what is already gone stays a success.
        sink.remove(rel).unwrap();
    }

    #[test]
    fn a_dangling_symlink_is_removed_as_a_link_not_followed() {
        let dest = TempDest::new("rmlink");
        let sink = dest.sink();
        let rel = Path::new("dangling");
        sink.create_symlink(rel, Path::new("/nonexistent"), &link_meta())
            .unwrap();

        sink.remove(rel).unwrap();
        assert!(fs::symlink_metadata(sink.data_path(rel)).is_err());
    }

    #[cfg(all(test, unix))]
    #[test]
    fn reapplying_metadata_leaves_the_bytes_alone() {
        // The META-ONLY branch of the diff: permissions changed, contents did not.
        let dest = TempDest::new("reapply");
        let sink = dest.sink();
        let rel = Path::new("a.txt");

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();

        let mut changed = meta();
        changed.mode = 0o100_600;
        sink.apply_meta(rel, &changed).unwrap();

        assert_eq!(fs::read(sink.data_path(rel)).unwrap(), b"hello");
        let mode = fs::symlink_metadata(sink.data_path(rel)).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600, "got {:o}", mode & 0o777);
    }

    #[test]
    fn reapplying_metadata_to_a_missing_path_is_a_destination_error() {
        let dest = TempDest::new("reapply-missing");
        let err = dest
            .sink()
            .apply_meta(Path::new("nope"), &meta())
            .unwrap_err();
        assert_eq!(err.exit_code(), 4, "{err}");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn chmod_runs_after_chown_so_the_setuid_bit_survives() {
        // The reason the order in `apply_meta` is fixed. `chown` clears setuid and
        // setgid, so applying the mode first and the owner second silently turns
        // 04755 into 0755 — a permission change nothing reports and nobody notices
        // until a restored binary stops working.
        let dest = TempDest::new("setuid");
        let sink = dest.sink();
        let rel = Path::new("setuid-bin");

        let mut meta = meta();
        meta.mode = 0o104_755;
        meta.gid = *Current::groups().last().unwrap_or(&meta.gid);

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta).unwrap();

        let mode = fs::symlink_metadata(sink.data_path(rel)).unwrap().mode();
        assert_eq!(mode & 0o7777, 0o4755, "got {:o}", mode & 0o7777);
    }

    // Unix only: NTFS has no extended attributes in this sense.
    #[test]
    #[cfg(all(test, unix))]
    fn extended_attributes_reach_the_published_file() {
        let dest = TempDest::new("commitxattr");
        let sink = dest.sink();
        let rel = Path::new("a.txt");

        let mut meta = meta();
        meta.xattrs = vec![("user.note".to_owned(), vec![0u8, 255, 7])];

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta).unwrap();

        let got = crate::source::read_xattrs(&sink.data_path(rel));
        assert!(
            got.iter()
                .any(|(n, v)| n == "user.note" && v == &[0, 255, 7]),
            "{got:?}"
        );
    }

    #[test]
    fn timestamps_are_applied_last_so_the_other_writes_do_not_win() {
        // Every step before this one dirties mtime. If timestamps were not last, the
        // published file would carry the time of the chmod rather than the source's.
        let dest = TempDest::new("times");
        let sink = dest.sink();
        let rel = Path::new("a.txt");

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        sink.commit(staged.finish().unwrap(), rel, &meta()).unwrap();

        let stored = sink.stat(rel).unwrap().unwrap();
        assert_eq!(
            stored.mtime_ns / 1_000_000_000,
            meta().mtime_ns / 1_000_000_000,
            "the source mtime did not survive the metadata pass"
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn nothing_is_offloaded_on_a_lossless_destination() {
        // The claim `nodh location add` makes about APFS. If this fails, every file on
        // an APFS drive would grow a .nodhmeta entry it does not need.
        let dest = TempDest::new("lossless");
        let sink = dest.sink();
        if !sink.caps().is_lossless() {
            return; // not an APFS temp dir; nothing to assert
        }

        let rel = Path::new("a.txt");
        let mut meta = meta();
        meta.uid = fs::symlink_metadata(&dest.0).unwrap().uid();
        meta.gid = fs::symlink_metadata(&dest.0).unwrap().gid();
        meta.btime_ns = None;

        let mut staged = sink.begin(rel).unwrap();
        staged.write_all(b"hello").unwrap();
        let outcome = sink.commit(staged.finish().unwrap(), rel, &meta).unwrap();

        assert!(
            !outcome.meta_offloaded(),
            "APFS held every field, so nothing should have been offloaded"
        );
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn a_clone_fills_a_staging_slot_and_publishes_through_the_normal_path() {
        // The property the whole fast path rests on: what `clone_into_staging` returns is
        // indistinguishable from what `begin` plus a full write would have produced, so
        // `commit` needs no special case.
        let dest = TempDest::new("clone");
        let sink = dest.sink();
        let src = dest.0.join("source.bin");
        let body = vec![7u8; 40_000];
        fs::write(&src, &body).unwrap();

        let handle = sink
            .clone_into_staging(&src)
            .unwrap()
            .expect("the temp dir and the source are on one volume");
        assert_eq!(handle.bytes_written, 40_000);

        let rel = Path::new("cloned.bin");
        assert!(!sink.data_path(rel).exists(), "published before commit");

        let outcome = sink.commit(handle, rel, &meta()).unwrap();
        assert_eq!(outcome.bytes_written, 40_000);
        assert_eq!(fs::read(sink.data_path(rel)).unwrap(), body);
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn a_clone_of_an_immutable_file_can_still_be_published() {
        // `clonefile` reproduces the whole file object, flags included, and a staged file
        // carrying `UF_IMMUTABLE` cannot be renamed — the rename unlinks it from staging.
        // Without the flag clear in `clone_into_staging`, every `chflags uchg` file at the
        // source would fail to back up.
        const UF_IMMUTABLE: u32 = 0x0000_0002;

        let dest = TempDest::new("cloneuchg");
        let sink = dest.sink();
        let src = dest.0.join("locked.bin");
        fs::write(&src, b"locked").unwrap();
        Current::set_flags(&src, UF_IMMUTABLE).unwrap();

        let cloned = sink.clone_into_staging(&src).unwrap();
        // Clear the source flag first, so a failure below does not leave a temp dir that
        // `Drop` cannot remove.
        Current::set_flags(&src, 0).ok();
        let handle = cloned.expect("same volume");

        let rel = Path::new("locked.bin");
        sink.commit(handle, rel, &meta()).unwrap();
        assert_eq!(fs::read(sink.data_path(rel)).unwrap(), b"locked");
    }

    #[test]
    fn a_source_on_another_volume_is_not_cloned() {
        // The common case for this tool: an external drive is a different volume, and the
        // answer has to be "no" rather than an error, because the engine turns it into
        // "copy the bytes instead".
        let dest = TempDest::new("clonexdev");
        let sink = dest.sink();
        assert!(
            sink.clone_into_staging(Path::new("/dev/null"))
                .unwrap()
                .is_none()
        );
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_source_that_is_not_a_regular_file_is_not_cloned() {
        let dest = TempDest::new("clonedir");
        let sink = dest.sink();
        let dir = dest.0.join("a-directory");
        fs::create_dir_all(&dir).unwrap();
        assert!(sink.clone_into_staging(&dir).unwrap().is_none());

        let link = dest.0.join("a-link");
        std::os::unix::fs::symlink("a-directory", &link).unwrap();
        assert!(
            sink.clone_into_staging(&link).unwrap().is_none(),
            "a symlink is backed up as a link, never cloned as its target"
        );
    }

    #[test]
    #[cfg(all(test, target_os = "macos"))]
    fn a_clone_leaves_nothing_at_the_final_path_when_it_is_aborted() {
        let dest = TempDest::new("cloneabort");
        let sink = dest.sink();
        let src = dest.0.join("source.bin");
        fs::write(&src, b"bytes").unwrap();

        let handle = sink.clone_into_staging(&src).unwrap().expect("same volume");
        sink.abort(handle).unwrap();

        assert!(!sink.data_path(Path::new("source.bin")).exists());
        let left: Vec<_> = fs::read_dir(sink.tmp_dir())
            .unwrap()
            .flatten()
            .flat_map(|shard| fs::read_dir(shard.path()).unwrap().flatten())
            .collect();
        assert!(left.is_empty(), "left {left:?} in staging");
    }
}
