//! The `Source` / `Sink` seam.
//!
//! Only one implementation of each exists in v1 (`nodh-fs-local`), and defining the
//! traits anyway is deliberate: an `S3Sink`, an `SftpSink`, or an `EncryptedSink`
//! decorator that wraps another sink all slot in behind these signatures with no
//! change to the copy engine. Retrofitting the seam after the engine is written is
//! the expensive version of the same work.
//!
//! # Why every signature here is boxed
//!
//! A run pairs two *registered locations* chosen at runtime, one as source and one as
//! destination. That is dynamic dispatch by definition, so both traits must be
//! dyn-compatible — `Box<dyn Source>` and `Box<dyn Sink>` have to be constructible.
//! An earlier version returned `impl Iterator` and `impl Read + Seek` and carried an
//! associated `Staged` type; each of those independently made the traits
//! dyn-incompatible.
//!
//! The cost is one allocation per [`Source::walk`] and per [`Sink::begin`], plus
//! virtual dispatch on [`Iterator::next`]. Both are nanoseconds set against the
//! `getdents` and `write` syscalls they bracket, so this is not a hot-path concern —
//! noted here so it is not rediscovered later and "optimised" back into a design that
//! cannot express the tool's own model.

use crate::caps::LocationCaps;
use crate::error::Result;
use crate::meta::{Entry, Meta};
use crate::meta_loss::MetaLoss;
use crate::sidecar::SidecarEntry;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::collections::HashSet;
use std::io::{Read, Seek, Write};
use std::path::Path;

/// Dyn-compatible stand-in for `Read + Seek`.
///
/// `Box<dyn Read + Seek>` is not valid Rust — a trait object carries at most one
/// non-auto trait. This alias trait, plus its blanket impl, gives one name that
/// [`Source::open`] can return.
pub trait ReadSeek: Read + Seek {}

impl<T: Read + Seek> ReadSeek for T {}

/// Knobs for a source walk.
///
/// Deliberately a plain struct rather than the CLI's arg type: `nodh-core` must be
/// unit-testable without constructing a `clap` parser.
///
/// Built through [`ScanCfg::new`] rather than by struct literal because the exclude
/// patterns are compiled once, up front. A malformed glob is then a
/// [`crate::NodhError::Validation`] before the run starts, rather than something a walk
/// has to report from inside an iterator that has no way to return an error.
#[derive(Debug, Clone)]
pub struct ScanCfg {
    /// The raw patterns, kept for display and for `nodh flow show`.
    excludes: Vec<String>,
    /// Matches a whole relative path — every pattern that contains a `/`.
    path_matcher: GlobSet,
    /// Matches a basename at any depth — every pattern that does not.
    name_matcher: GlobSet,
    /// Copy what a symlink points at rather than the link itself.
    ///
    /// Off by default, and inert in M1: honouring it needs loop detection, without
    /// which a link pointing at its own ancestor is an unbounded walk. The field
    /// exists because the CLI flag that will drive it is already documented.
    pub follow_symlinks: bool,
    /// Stop at filesystem boundaries — do not descend into other mounted volumes.
    pub one_filesystem: bool,
}

impl Default for ScanCfg {
    fn default() -> Self {
        Self {
            excludes: Vec::new(),
            path_matcher: GlobSet::empty(),
            name_matcher: GlobSet::empty(),
            follow_symlinks: false,
            one_filesystem: false,
        }
    }
}

impl ScanCfg {
    /// Compiles the exclude patterns.
    ///
    /// A pattern without `/` is matched against the basename at any depth, so `build`
    /// skips every `build` directory in the tree. A pattern with `/` is matched against
    /// the whole path from the source root, so `src/build` skips exactly one directory.
    /// To reach a nested path, start the pattern with `*/` or `**/`: `*/node_modules/*`
    /// skips the contents of every `node_modules` at any depth. A single leading `*`
    /// is read as "any folders" because that is what people mean when they type it,
    /// and matching only one level down would leave deeper copies in the backup. A
    /// leading `/` is accepted and changes nothing. A trailing `/` is dropped, so
    /// `node_modules/` reads the same as `node_modules`.
    ///
    /// `*` does not cross a `/`. Without that, `*.log` would also match
    /// `logs/nested/thing.log` through the separator and silently exclude far more
    /// than the pattern reads as.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Validation`] naming the offending pattern if one does
    /// not compile.
    pub fn new(excludes: &[String]) -> Result<Self> {
        let mut paths = GlobSetBuilder::new();
        let mut names = GlobSetBuilder::new();

        for pattern in excludes {
            let (glob_text, by_path) = normalize_exclude(pattern);
            let glob = GlobBuilder::new(&glob_text)
                .literal_separator(true)
                .build()
                .map_err(|e| crate::NodhError::Validation {
                    message: format!("{pattern:?} is not a valid exclude pattern: {e}"),
                })?;

            if by_path {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }

        Ok(Self {
            excludes: excludes.to_vec(),
            path_matcher: build(&paths)?,
            name_matcher: build(&names)?,
            follow_symlinks: false,
            one_filesystem: false,
        })
    }

    /// The raw patterns this config was built from.
    #[must_use]
    pub fn excludes(&self) -> &[String] {
        &self.excludes
    }

    /// Whether a path relative to the source root should be skipped.
    ///
    /// A directory that matches is not descended into, so excluding `node_modules`
    /// costs one comparison rather than a walk of everything inside it.
    #[must_use]
    pub fn is_excluded(&self, rel_path: &Path) -> bool {
        if self.path_matcher.is_match(rel_path) {
            return true;
        }
        rel_path
            .file_name()
            .is_some_and(|name| self.name_matcher.is_match(name))
    }
}

/// Turns a user pattern into the glob to compile, and says whether it matches the
/// relative path (`true`) or only the basename (`false`). See [`ScanCfg::new`] for
/// the rules.
fn normalize_exclude(pattern: &str) -> (String, bool) {
    let trimmed = pattern.strip_suffix('/').unwrap_or(pattern);
    let trimmed = trimmed.strip_prefix('/').unwrap_or(trimmed);
    if !trimmed.contains('/') {
        return (trimmed.to_owned(), false);
    }
    match trimmed.strip_prefix("*/") {
        Some(rest) => (format!("**/{rest}"), true),
        None => (trimmed.to_owned(), true),
    }
}

/// Finishes a [`GlobSetBuilder`], turning a compile failure into a `nodh` error.
fn build(builder: &GlobSetBuilder) -> Result<GlobSet> {
    builder.build().map_err(|e| crate::NodhError::Validation {
        message: format!("exclude patterns could not be compiled: {e}"),
    })
}

/// A place files are read from.
///
/// `walk` yields `Result<Entry>` rather than `Entry` so a single unreadable directory
/// is one failed entry, not a terminated backup. The caller collects those failures
/// and keeps going.
///
/// `Send + Sync`: the copier pool shares one `&dyn Source` across every worker thread
/// rather than opening one per thread, so the trait object itself has to be safe to
/// share. Both requirements are free for an implementation shaped like a local
/// filesystem — a source is a way to open files, not a stateful connection.
pub trait Source: Send + Sync {
    /// Enumerates everything under `root`, depth-first.
    ///
    /// Paths in the yielded entries are relative to `root`, which is what gets
    /// mirrored under the destination's `data/` directory.
    ///
    /// The returned iterator borrows the source, so it cannot outlive it — a walk is
    /// a view over an open source, not a detached snapshot.
    fn walk<'a>(
        &'a self,
        root: &Path,
        cfg: &ScanCfg,
    ) -> Box<dyn Iterator<Item = Result<Entry>> + 'a>;

    /// Opens a file for reading.
    ///
    /// `Seek` is required, not incidental: resuming a partially copied large file
    /// means reading from `bytes_done`, not from zero.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Source`] if the file cannot be opened.
    fn open(&self, path: &Path) -> Result<Box<dyn ReadSeek>>;

    /// Reads metadata for a single path without following symlinks.
    ///
    /// Symlinks are backed up as links. Following them here would record the target's
    /// metadata against the link's path, and the restore would produce a copy where a
    /// link belongs.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Source`] if the path cannot be stat'ed.
    fn read_meta(&self, path: &Path) -> Result<Meta>;
}

/// What a finished staged write leaves behind for [`Sink::commit`] to publish.
///
/// This is plain data, not a writer, and that is the whole point. Handing a
/// `Box<dyn StagedWrite>` back to `commit` would force every sink to downcast the
/// trait object to its own concrete type and turn a type error into a runtime one.
/// Splitting the writer from the token removes the downcast: a `LocalSink` rebuilds
/// `tmp/<name>` from [`Self::staged_name`] against its own root, and a future `S3Sink`
/// puts its multipart upload id in the same field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedHandle {
    /// Identifier recorded in `files.staged_name`, e.g. `tmp/<uuid>`.
    ///
    /// A resuming run scans the staging directory and reconciles what it finds
    /// against this column; anything unreferenced is an orphan and gets deleted.
    pub staged_name: String,
    /// Bytes written before the handle was produced, for the `files.bytes_done`
    /// checkpoint.
    pub bytes_written: u64,
}

/// A write in progress: bytes land in a staging area, not at the final path.
///
/// This is what makes a crash mid-copy leave an orphaned temp file rather than a
/// truncated file at the destination path that a later run would mistake for
/// complete.
pub trait StagedWrite: Write {
    /// Identifier recorded in `files.staged_name`, e.g. `tmp/<uuid>`.
    fn staged_name(&self) -> &str;

    /// Bytes written so far, for the `files.bytes_done` checkpoint.
    fn bytes_written(&self) -> u64;

    /// Makes everything written so far durable, without closing the write.
    ///
    /// This is the first half of a checkpoint, and the order is the whole guarantee: the
    /// bytes reach the platter here, and only then does the index record that they did.
    /// Reversed, a power cut between the two would leave `files.bytes_done` naming bytes
    /// that were still in page cache, and the next run would resume from an offset the
    /// staged file never reached.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the bytes cannot be flushed to the
    /// device.
    fn sync(&mut self) -> Result<()>;

    /// Flushes and closes the write, yielding the token `commit` and `abort` take.
    ///
    /// Takes `Box<Self>` so it stays callable on a trait object while still consuming
    /// the writer — the file handle must be closed before the sink renames the path
    /// out from under it.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the buffered bytes cannot be
    /// flushed. The staged file is left in place for the resume path to reconcile.
    fn finish(self: Box<Self>) -> Result<StagedHandle>;

    /// The first half of [`StagedWrite::finish`]: flushes the write but does not wait
    /// for the drive. The caller calls [`UnsyncedStage::make_durable`] before it commits
    /// the file, possibly on another thread, so a copy thread can start the next file
    /// while this one reaches the drive. The default is `finish`, with nothing left to
    /// wait for.
    ///
    /// # Errors
    ///
    /// As [`StagedWrite::finish`].
    fn finish_deferred(self: Box<Self>) -> Result<Box<dyn UnsyncedStage>> {
        Ok(Box::new(AlreadyDurable(self.finish()?)))
    }
}

/// A staged file whose bytes are written but maybe not yet on the drive, from
/// [`StagedWrite::finish_deferred`].
///
/// It keeps the file open until [`Self::make_durable`]. On Linux a write error the
/// drive reports later reaches only a descriptor that was open when it happened, so
/// waiting through a descriptor opened again by path could miss it.
pub trait UnsyncedStage: Send {
    /// The handle [`Self::make_durable`] returns, for an `abort` if that fails.
    fn handle(&self) -> &StagedHandle;

    /// Waits until the bytes are as durable as [`StagedWrite::finish`] makes them, then
    /// closes the file. Only then may the caller commit the handle.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the drive reports an error. The
    /// caller must abort the file then, not commit it.
    fn make_durable(self: Box<Self>) -> Result<StagedHandle>;

    /// Closes the file without the wait, for a run in [`crate::settings::Durability::Fast`]
    /// mode. The caller may commit the handle at once. Call it only where
    /// [`Sink::can_skip_file_waits`] is `true`: the sink's next
    /// [`Sink::flush_durable`] then writes these bytes before the index commits them.
    fn skip_wait(self: Box<Self>) -> StagedHandle;
}

/// The [`UnsyncedStage`] of a sink whose `finish_deferred` is `finish`.
struct AlreadyDurable(StagedHandle);

impl UnsyncedStage for AlreadyDurable {
    fn handle(&self) -> &StagedHandle {
        &self.0
    }

    fn make_durable(self: Box<Self>) -> Result<StagedHandle> {
        Ok(self.0)
    }

    fn skip_wait(self: Box<Self>) -> StagedHandle {
        self.0
    }
}

/// A place files are written to.
///
/// `Send + Sync` for the same reason as [`Source`]: the copier pool shares one
/// `&dyn Sink` across every worker thread.
pub trait Sink: Send + Sync {
    /// What this destination can actually store.
    ///
    /// Probed once when the location is registered and cached in
    /// `.nodh/location.json`; whatever this reports as unsupported gets offloaded
    /// into the index instead.
    fn caps(&self) -> &LocationCaps;

    /// Opens a staging slot for `rel_path`. Nothing appears at the final path yet.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the staging area cannot be written.
    fn begin(&self, rel_path: &Path) -> Result<Box<dyn StagedWrite>>;

    /// [`Sink::begin`] for a file expected to be `expected` bytes long.
    ///
    /// The size is a hint and not a limit: a file can grow while it is read. An object store
    /// uses it to pick an upload part size, because the number of parts has a maximum.
    ///
    /// # Errors
    ///
    /// As [`Sink::begin`].
    fn begin_sized(&self, rel_path: &Path, expected: u64) -> Result<Box<dyn StagedWrite>> {
        let _ = expected;
        self.begin(rel_path)
    }

    /// Whether a later run can continue a staged write with [`Sink::resume`].
    ///
    /// `false` tells the engine not to record checkpoints: a slot that nothing can reopen
    /// would only hold space until it is pruned.
    fn can_resume(&self) -> bool {
        true
    }

    /// Reopens the staged write named by `staged_name`, positioned at `offset`.
    ///
    /// This is what makes a forty-gigabyte file survive an unplugged drive: the bytes
    /// already staged are kept and the copy continues from where it stopped, rather than
    /// starting again. The returned writer reports `offset` as its `bytes_written`, so the
    /// handle it eventually finishes with describes the whole file and not just the tail.
    ///
    /// Anything past `offset` is discarded. A crash can leave bytes the kernel flushed
    /// after the last checkpoint, and those were never hashed by the run that wrote them.
    ///
    /// `Ok(None)` means the partial is not usable — it is gone, or it is shorter than the
    /// offset the index claims — and the caller should copy from the beginning. That is a
    /// normal outcome with an obvious answer, not a failure the caller has to classify out
    /// of an error.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the staging area cannot be read or the
    /// staged file cannot be opened for writing.
    fn resume(&self, staged_name: &str, offset: u64) -> Result<Option<Box<dyn StagedWrite>>>;

    /// Fills a staging slot with `src` without copying its bytes, if it can.
    ///
    /// Copy-on-write: on a single APFS volume `clonefile(2)` publishes a second reference
    /// to the same extents, so the call is effectively free and the destination costs no
    /// additional space. The result is a staging slot exactly like the one [`Sink::begin`]
    /// would have produced and filled, so [`Sink::commit`] and [`Sink::abort`] take it
    /// unchanged and the metadata order, the atomic rename and the resume reconciliation
    /// are all the ones that already exist.
    ///
    /// `Ok(None)` means this sink cannot clone from `src` — a different volume, a
    /// filesystem without copy-on-write, an unreadable source, or a sink that is not a
    /// local filesystem at all. That is the common answer and not a failure: the caller
    /// copies the bytes instead, and *that* path produces an error naming whichever side
    /// was actually at fault. An implementation should not try to classify the reason
    /// itself, because from here a source problem and a destination problem look alike.
    ///
    /// `src` is an **absolute source path**, not a `rel_path`. Every other method here
    /// names a path inside the destination, and this one deliberately does not: it is the
    /// only place where the sink is told about the source at all, and it can only ever act
    /// on it when both happen to sit on the same volume.
    ///
    /// This is the one defaulted method on the trait. It is a pure optimisation, and a new
    /// sink should not have to have an opinion about it to compile.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the staging area itself cannot be
    /// prepared. A clone that simply did not happen is `Ok(None)`, never an error.
    fn clone_into_staging(&self, src: &Path) -> Result<Option<StagedHandle>> {
        let _ = src;
        Ok(None)
    }

    /// Applies metadata to the staged file, then moves it into place atomically.
    ///
    /// Metadata order is fixed and load-bearing: xattrs, then ACL, then ownership,
    /// then mode, then BSD flags, then timestamps. `chmod` must follow `chown`
    /// because `chown` clears setuid; flags go near the end because `UF_IMMUTABLE`
    /// blocks every write after it; timestamps go last because every preceding
    /// operation dirties mtime.
    ///
    /// Returns the fields this sink could not store, so the caller can record them in
    /// the index and set `meta_offloaded`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the file cannot be published. On
    /// error the staged file is left in place for the resume path to reconcile.
    fn commit(&self, staged: StagedHandle, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome>;

    /// Discards a staged write without publishing it.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the staged file cannot be removed.
    /// An already-absent staged file is success, not an error.
    fn abort(&self, staged: StagedHandle) -> Result<()>;

    /// Creates a directory and applies its metadata. Idempotent.
    ///
    /// The timestamps applied here are provisional. Writing a child dirties its
    /// parent's `mtime`, so the engine calls [`Sink::apply_meta`] over every directory
    /// again, deepest-first, once the tree is written. Applying them here as well means
    /// a directory with no children still ends the run with the right times.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the directory cannot be created.
    fn create_dir(&self, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome>;

    /// Creates a symlink pointing at `target`, replacing anything already there.
    ///
    /// `target` is the raw link text, never a resolved path. A relative link that is
    /// resolved on the way in stops being relative, and the restored tree then points
    /// at the machine it was backed up from.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the link cannot be created.
    fn create_symlink(&self, rel_path: &Path, target: &Path, meta: &Meta) -> Result<CommitOutcome>;

    /// Links `rel_path` to `existing`, which this sink has already published.
    ///
    /// Both paths are relative to the sink. A destination whose
    /// [`LocationCaps::hardlinks`] is false never sees this call — the engine copies
    /// the bytes a second time and records the relationship in the index instead.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the link cannot be created.
    fn create_hardlink(&self, rel_path: &Path, existing: &Path) -> Result<()>;

    /// Reapplies metadata to an already-published path without touching its bytes.
    ///
    /// Two callers: the META-ONLY branch of the diff, where the content key matched but
    /// the permissions did not, and the deepest-first directory pass at the end of a run.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the path is not there to apply
    /// metadata to.
    fn apply_meta(&self, rel_path: &Path, meta: &Meta) -> Result<CommitOutcome>;

    /// Writes a directory's `.nodhmeta` sidecar, or removes it when `entries` is empty.
    ///
    /// On this trait rather than done by the engine writing to a path, so that *every*
    /// destination write stays behind the seam — a future `S3Sink` gets to decide what
    /// a sidecar means there rather than having a local filesystem layout assumed on
    /// its behalf.
    ///
    /// Removing on empty is not a special case, it is the point: a directory that
    /// stops having offloaded entries must stop having a sidecar, or a stale one
    /// outlives the metadata it describes and a restore reads it.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the sidecar cannot be written.
    fn write_sidecar(&self, dir_rel: &Path, entries: &[SidecarEntry]) -> Result<()>;

    /// Deletes a path from the destination.
    ///
    /// Idempotent: removing something that is already gone succeeds, so a re-run of an
    /// interrupted prune does not fail on the work it already did.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the path exists but cannot be removed.
    fn remove(&self, rel_path: &Path) -> Result<()>;

    /// Deletes staged writes this sink's own flow abandoned.
    ///
    /// A staged file that outlives its process is *evidence* a run died mid-copy —
    /// [`StagedWrite`] deliberately does not clean up on drop for exactly that reason.
    /// This is what eventually acts on the evidence, and without it the staging area
    /// grows by one partial file per crash, forever.
    ///
    /// Scoped to the staging this flow owns. A different flow writing into the same
    /// destination at the same time is legal, and must not have its in-flight writes
    /// deleted out from under it. Called once at the start of a run, under the run
    /// lock, before anything of this run's has been staged — so everything it finds is
    /// by definition abandoned.
    ///
    /// `keep` holds the staged names the index still refers to: partials a previous run
    /// checkpointed, which this run is about to resume. Abandoned and resumable look
    /// identical in the staging directory — both are files left behind by a process that
    /// died — and the index is the only thing that tells them apart. Without the set,
    /// every checkpoint would be deleted by the run that was meant to use it.
    ///
    /// Returns how many were removed, which the caller reports: a user who unplugged a
    /// drive mid-run should be told the debris was cleared, not left to find it.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the staging area cannot be read. An
    /// individual file that cannot be removed is skipped, not fatal — one locked
    /// orphan must not stop a backup.
    fn prune_staging(&self, keep: &HashSet<String>) -> Result<u64>;

    /// Reads back what the destination holds for `rel_path`, if anything.
    ///
    /// Used by `nodh reindex` and verification. It is *not* used for change detection:
    /// destination timestamps are unreliable (exFAT rounds mtime to two seconds, SMB
    /// rounds too), and comparing against them re-copies the whole drive every run.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the path exists but cannot be read.
    /// An absent path is `Ok(None)`, not an error.
    fn stat(&self, rel_path: &Path) -> Result<Option<Meta>>;

    /// Opens `rel_path` at the destination for reading its bytes.
    ///
    /// Used by `nodh verify` to re-hash what was published, and later by `nodh reindex`.
    /// Not used by the copy path itself — [`Source::open`] reads the source; this reads
    /// what a previous run already wrote.
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the path does not exist or cannot be
    /// opened for reading.
    fn open_for_read(&self, rel_path: &Path) -> Result<Box<dyn ReadSeek>>;

    /// Makes every write this sink finished so far survive a power cut.
    ///
    /// A sink may make each [`StagedWrite::finish`] only ordered, not flushed to stable
    /// storage, and pay the flush here once for many files. The engine calls this before
    /// each index batch commits, so a row that says "copied" always describes bytes a
    /// flush covered. The default does nothing, for a sink whose writes are durable on
    /// return (an S3 PUT).
    ///
    /// # Errors
    ///
    /// Returns [`crate::NodhError::Destination`] if the flush fails.
    fn flush_durable(&self) -> Result<()> {
        Ok(())
    }

    /// Whether [`Sink::flush_durable`] also writes files whose wait was skipped with
    /// [`UnsyncedStage::skip_wait`]. Where it does not, a run asked for
    /// [`crate::settings::Durability::Fast`] waits on each file anyway. The default is
    /// `false`.
    fn can_skip_file_waits(&self) -> bool {
        false
    }

    /// How many threads should run [`UnsyncedStage::make_durable`] while the copy
    /// threads go on to the next file. 0, the default, means each copy thread waits for
    /// its own file.
    fn background_waits(&self) -> usize {
        0
    }
}

// Compile-time proof that both traits stay dyn-compatible. The tool's model is "pair
// any two registered locations at runtime", which cannot be expressed without trait
// objects; a well-meaning future change back to `impl Iterator` or an associated type
// would break that, and these turn it into a compile error at the definition site
// rather than a puzzling one at the call site.
const _: fn(&dyn Source) = |_| {};
const _: fn(&dyn Sink) = |_| {};

/// What actually happened when a staged write was committed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommitOutcome {
    /// Bytes published at the destination.
    pub bytes_written: u64,
    /// The metadata that could not be stored natively and must live in the index.
    pub meta_lost: MetaLoss,
}

impl CommitOutcome {
    /// Whether any metadata could not be stored natively. Maps directly to
    /// `files.meta_offloaded`, and decides whether the entry needs a sidecar.
    #[must_use]
    pub fn meta_offloaded(&self) -> bool {
        !self.meta_lost.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(patterns: &[&str]) -> ScanCfg {
        let owned: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
        ScanCfg::new(&owned).unwrap()
    }

    fn excluded(cfg: &ScanCfg, path: &str) -> bool {
        cfg.is_excluded(Path::new(path))
    }

    #[test]
    fn scan_defaults_are_conservative() {
        let cfg = ScanCfg::default();
        assert!(
            !cfg.follow_symlinks,
            "following symlinks by default turns a link loop into a hang"
        );
        assert!(!cfg.one_filesystem);
        assert!(cfg.excludes().is_empty());
        assert!(!excluded(&cfg, "anything/at/all.txt"));
    }

    #[test]
    fn a_bare_pattern_matches_a_basename_at_any_depth() {
        // What a user typing `--exclude node_modules` means. Matching only the top
        // level would leave every nested copy in the backup.
        let cfg = cfg(&["node_modules"]);
        assert!(excluded(&cfg, "node_modules"));
        assert!(excluded(&cfg, "src/node_modules"));
        assert!(excluded(&cfg, "a/b/c/node_modules"));
        assert!(!excluded(&cfg, "src/node_modules_backup"));
        assert!(!excluded(&cfg, "notnode_modules"));
    }

    #[test]
    fn a_pattern_with_a_slash_anchors_to_the_whole_path() {
        let plain = cfg(&["src/build"]);
        assert!(excluded(&plain, "src/build"));
        assert!(!excluded(&plain, "build"));
        assert!(!excluded(&plain, "other/src/build"));

        let rooted = cfg(&["/src/build"]);
        assert!(excluded(&rooted, "src/build"));
        assert!(!excluded(&rooted, "other/src/build"));
    }

    #[test]
    fn a_leading_star_reaches_nested_paths() {
        // A monorepo keeps node_modules several levels down. `*/node_modules/*` is how
        // people write "every node_modules", so a leading `*` must reach any depth.
        let deep = "tools/video/node_modules/@remotion";
        for pattern in [
            "node_modules",
            "node_modules/",
            "*/node_modules/*",
            "**/node_modules/*",
        ] {
            let cfg = cfg(&[pattern]);
            assert!(
                Path::new(deep).ancestors().any(|a| cfg.is_excluded(a)),
                "{pattern} must exclude {deep}"
            );
        }

        let rooted = cfg(&["node_modules/*"]);
        assert!(excluded(&rooted, "node_modules/react"));
        assert!(
            !Path::new(deep).ancestors().any(|a| rooted.is_excluded(a)),
            "without a leading * the pattern stays at the source root"
        );
    }

    #[test]
    fn a_star_does_not_cross_a_separator() {
        // Without literal_separator, `*.log` would also swallow `logs/nested/a.log`
        // and quietly exclude far more than the pattern reads as.
        let bare = cfg(&["*.log"]);
        assert!(excluded(&bare, "a.log"));
        assert!(
            excluded(&bare, "logs/nested/a.log"),
            "a bare pattern still matches the basename at any depth"
        );

        let anchored = cfg(&["logs/*.log"]);
        assert!(excluded(&anchored, "logs/a.log"));
        assert!(
            !excluded(&anchored, "logs/nested/a.log"),
            "* must not reach through the separator"
        );
    }

    #[test]
    fn a_double_star_does_cross_separators() {
        let cfg = cfg(&["target/**/*.rlib"]);
        assert!(excluded(&cfg, "target/debug/deps/libx.rlib"));
        assert!(!excluded(&cfg, "src/debug/deps/libx.rlib"));
    }

    #[test]
    fn a_malformed_pattern_fails_at_construction_not_mid_walk() {
        // The reason ScanCfg has a constructor. `walk` returns a bare iterator with no
        // way to report this, so it has to be caught before the run starts.
        let err = ScanCfg::new(&["[unclosed".to_owned()]).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
        assert!(format!("{err}").contains("[unclosed"), "{err}");
    }

    #[test]
    fn a_clean_commit_reports_no_offload() {
        assert_eq!(
            CommitOutcome::default(),
            CommitOutcome {
                bytes_written: 0,
                meta_lost: MetaLoss::NONE
            }
        );
    }

    #[test]
    fn a_staged_handle_carries_the_resume_checkpoint() {
        // These two fields are what `files.staged_name` and `files.bytes_done` are
        // populated from, so a run that dies mid-copy can pick the file back up.
        let handle = StagedHandle {
            staged_name: "tmp/17-0".to_owned(),
            bytes_written: 4096,
        };
        assert_eq!(handle.staged_name, "tmp/17-0");
        assert_eq!(handle.bytes_written, 4096);
    }
}
