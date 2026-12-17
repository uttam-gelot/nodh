//! `nodh backup` — walk, diff, copy, index.
//!
//! Single-threaded and deliberately so. M1 is where correctness is set; the parallel
//! pipeline, the `clonefile`/`copyfile` fast paths and the batched multi-writer design
//! are M3, and every one of them is easier to land against a version that is already
//! known to produce the right bytes.
//!
//! # What a run does, in order
//!
//! 1. Resolve the flow and open both ends.
//! 2. Take the flow's run lock, so no second run of it can interleave.
//! 3. Close out any run left marked `running` by a process that died.
//! 4. Rebuild `.nodh/` on the destination if it is not there, and clear staged files
//!    an earlier run abandoned.
//! 5. Walk the source, decide, act, record — one entry at a time.
//! 6. Reapply directory metadata deepest-first.
//! 7. Mark index rows this run never saw as gone from the source.
//! 8. Close the run row.
//!
//! Step 6 is not an optimisation. Writing a file into a directory updates that
//! directory's `mtime`, so any timestamp applied when the directory was created has
//! been overwritten by the time its children are done. Applying them deepest-first at
//! the end is the only order that leaves every directory with the time its source had.
//!
//! # Failure
//!
//! A file that cannot be read or written is recorded as failed and the run continues.
//! One unreadable file in a home directory must not cost the other four hundred
//! thousand. Those failures come back in [`Summary::failed`], and
//! [`Summary::partial_failure`] is the error a caller should report for them — exit
//! code 6 — so a script can still tell that something went wrong.
//!
//! Errors that *are* returned from [`run`] are the ones that stopped it: an unplugged
//! drive, an unreadable source root, a malformed exclude pattern, a catalog that
//! cannot be written.

pub mod copy;
pub mod event;
pub mod plan;
mod pool;
mod resolve;
pub mod sidecar;

use crate::presence::{self, Presence};
use crate::{backend, flows, host, reconcile, runlock, snapshot};
use nodh_core::meta::{Entry, EntryKind, FileState, Meta};
pub use nodh_core::settings::Durability;
use nodh_core::traits::{ScanCfg, Sink, Source};
use nodh_core::{Cancel, Location, LocationKind, NodhError, Result, time};
use nodh_index::store::files::FileWrite;
use nodh_index::store::{Batch, files, runs};
use nodh_index::{Connection, journal};
use nodh_os::{Current, Platform as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use event::{Event, Observer, Progress, Tally};
pub use plan::{Action, CacheKey, DiffOpts};
pub use resolve::{Overrides, resolve_ignore_inode, resolve_options};

/// How a run should behave.
///
/// [`Default`] is written out rather than derived, because `clone_files` defaults to
/// **true** and a derive would silently turn the fast path off for every caller that
/// builds this with `..Options::default()`.
#[derive(Debug, Clone)]
pub struct Options {
    /// Plan everything, write nothing. Backs both `--dry-run` and `nodh diff`.
    pub dry_run: bool,
    /// Exclude patterns from the command line, merged with the flow's own.
    pub excludes: Vec<String>,
    /// What counts as a change.
    pub diff: DiffOpts,
    /// Whether to publish a file by sharing its blocks when the volume allows it.
    ///
    /// On by default, and off through `--no-clone`. The escape hatch exists because the
    /// clone path reads the source in a second pass to hash it rather than hashing the
    /// stream it copied, and an operator who wants the one-pass path to be the only path
    /// should be able to say so without rebuilding. It is also what lets the benchmark
    /// measure both sides.
    pub clone_files: bool,

    /// How much of a large file to copy between checkpoints, when not the default.
    ///
    /// Deliberately not a CLI flag. It exists so a test can exercise resume with kilobytes
    /// instead of writing gigabytes; there is no operator question it answers, and
    /// [`copy::CHECKPOINT_BYTES`] is the answer for every real run.
    pub checkpoint_bytes: Option<u64>,

    /// How many copier threads to run the byte-moving path with.
    ///
    /// `None` auto-tunes from whether the destination is on spinning media
    /// ([`nodh_os::Platform::is_rotational`]) — few threads on a disk where more of them
    /// means seek thrashing, more on a disk where they overlap each other's `fsync`.
    /// `--writers N` is the escape hatch for a guess that lands wrong.
    pub writers: Option<usize>,

    /// Whether each file waits for the drive before it takes its final name. See
    /// [`Durability`]. A run asked for `Fast` on a destination that cannot flush a
    /// whole volume runs `Safe` and warns.
    pub durability: Durability,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            dry_run: false,
            excludes: Vec::new(),
            diff: DiffOpts::default(),
            clone_files: true,
            checkpoint_bytes: None,
            writers: None,
            durability: Durability::Safe,
        }
    }
}

/// Copier threads used when the destination is on spinning media, or its type is unknown.
///
/// More than this means seek thrashing rather than more throughput — PLAN.md's
/// benchmark target is "2-4"; this is the middle of that range.
const WRITERS_ROTATIONAL: usize = 3;

/// Copier threads used when the destination is solid-state.
///
/// PLAN.md's target range is "8-16"; this is the middle of it.
const WRITERS_SOLID_STATE: usize = 12;

/// Copier threads used when the destination is a bucket.
///
/// Each holds one upload part in memory and takes a share of the same network link. Enough
/// to hide the round trips of small files, few enough that a home connection still delivers
/// every part before its deadline.
const WRITERS_REMOTE: usize = 6;

impl Options {
    /// The checkpoint interval this run should use.
    fn checkpoint_bytes(&self) -> u64 {
        self.checkpoint_bytes.unwrap_or(copy::CHECKPOINT_BYTES)
    }

    /// The copier pool size this run should use, resolving the auto-tuned default
    /// against what the destination is.
    fn writers(&self, dst: &Location) -> usize {
        self.writers.unwrap_or_else(|| match dst.kind {
            LocationKind::S3 => WRITERS_REMOTE,
            LocationKind::Local if Current::is_rotational(&dst.path) => WRITERS_ROTATIONAL,
            LocationKind::Local => WRITERS_SOLID_STATE,
        })
    }
}

/// What a run did.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent facts of one run, not one state.
pub struct Summary {
    /// The flow that ran.
    pub flow: String,
    /// The destination root it wrote to.
    ///
    /// Carried so the summary can name the drive that vanished without the caller having
    /// to look the flow up again to find out which one it was.
    pub destination: PathBuf,
    /// Whether anything was actually written.
    pub dry_run: bool,
    /// The `runs` row, absent on a dry run.
    pub run_id: Option<i64>,
    /// Regular files whose bytes were copied.
    pub files_copied: u64,
    /// How many of those continued a partial copy instead of starting over.
    ///
    /// A subset of `files_copied`, not a category beside it: a resumed file is still a
    /// file this run copied, and counting it separately would make the totals not add up.
    pub resumed: u64,
    /// How many of those were published by sharing blocks rather than copying bytes.
    ///
    /// A subset of `files_copied`, like `resumed`: a cloned file is still a file this run
    /// published, and counting it separately would make the totals stop adding up. It is
    /// reported because it is the difference between a run that wrote four gigabytes and
    /// one that wrote none, which nothing else in the summary would show.
    pub cloned: u64,
    /// Bytes published at the destination.
    pub bytes_copied: u64,
    /// Directories created or refreshed.
    pub dirs: u64,
    /// Symlinks written.
    pub symlinks: u64,
    /// Entries published as a hard link instead of a second copy.
    pub hardlinks: u64,
    /// Entries whose metadata was reapplied without re-reading their bytes.
    pub meta_only: u64,
    /// Entries already up to date.
    pub skipped: u64,
    /// FIFOs, sockets and device nodes, which are not mirrored.
    pub special: u64,
    /// Entries that could not be copied.
    pub failed: u64,
    /// Index rows this run did not see, now marked gone from the source.
    pub deleted: u64,
    /// The walk did not finish — the operator stopped it, or the destination went away.
    pub interrupted: bool,
    /// The walk stopped because the destination stopped being there.
    ///
    /// A refinement of `interrupted` rather than a state beside it: both mean the run
    /// established nothing about the entries it never reached, which is what the
    /// end-of-run sweep keys on. Only the message and the exit code differ.
    pub destination_gone: bool,
    /// The destination is a bucket rather than a drive, so a message about it must not tell
    /// the reader to plug something in.
    pub destination_remote: bool,
    /// The source stopped listing its files before the end, so a file the run did not see is
    /// not known to be deleted.
    pub listing_cut_short: bool,
    /// The mode the run used, which is `Safe` when `Fast` was asked for but the
    /// destination cannot do it.
    pub durability: Durability,
}

impl Summary {
    /// The error a caller should report when some entries failed and the rest did not.
    ///
    /// Returned rather than raised by [`run`] because a partial run is a *result*, not
    /// a failure to produce one: the caller needs the counts either way, and how a
    /// partial run maps onto an exit code is a decision that belongs to whatever owns
    /// the process. `nodh-cli` turns this into exit 6; a GUI would show it as a warning
    /// with a list.
    #[must_use]
    pub fn partial_failure(&self) -> Option<NodhError> {
        if self.failed == 0 {
            return None;
        }
        Some(NodhError::PartialRun {
            failed: usize::try_from(self.failed).unwrap_or(usize::MAX),
            total: usize::try_from(self.considered()).unwrap_or(usize::MAX),
        })
    }

    /// The error a caller should report when the run stopped before the walk finished.
    ///
    /// Returned rather than raised for the same reason [`Summary::partial_failure`] is:
    /// the counts are the useful part, and turning them into an exit code is the
    /// caller's decision. It takes precedence over `partial_failure` — a file that
    /// failed before the operator pressed Ctrl-C is in the summary either way, and
    /// "you stopped it" is the more useful answer than "some files failed".
    ///
    /// An unplugged drive comes back as [`NodhError::DestinationGone`], which is the same
    /// shape of answer with a different cause and a different exit code. A script that
    /// retries on a disconnection must not retry on a Ctrl-C.
    #[must_use]
    pub fn interruption(&self) -> Option<NodhError> {
        if !self.interrupted {
            return None;
        }
        if self.destination_gone && self.destination_remote {
            return Some(NodhError::DestinationUnreachable {
                path: self.destination.clone(),
                files_copied: self.files_copied,
                bytes_copied: self.bytes_copied,
            });
        }
        if self.destination_gone {
            return Some(NodhError::DestinationGone {
                path: self.destination.clone(),
                files_copied: self.files_copied,
                bytes_copied: self.bytes_copied,
            });
        }
        Some(NodhError::Interrupted {
            files_copied: self.files_copied,
            bytes_copied: self.bytes_copied,
        })
    }

    /// Every entry the walk produced a decision about.
    #[must_use]
    pub fn considered(&self) -> u64 {
        self.files_copied
            + self.dirs
            + self.symlinks
            + self.hardlinks
            + self.meta_only
            + self.skipped
            + self.special
            + self.failed
    }
}

/// An observer that discards everything. For tests and for callers that only want the
/// summary.
#[derive(Debug, Default)]
pub struct Silent;

impl Observer for Silent {
    fn on(&mut self, _event: &Event<'_>) {}
}

/// The global exclude patterns this Flow applies: the global list without the patterns
/// that the Flow or its source Location skips.
fn global_excludes_for(conn: &Connection, detail: &flows::FlowDetail) -> Result<Vec<String>> {
    use nodh_core::settings::{KEY_EXCLUDES, KEY_SKIP_GLOBAL_EXCLUDES, split_excludes};
    use nodh_index::store::settings::get;

    let read = |location_id, flow_id, key| -> Result<Vec<String>> {
        Ok(get(conn, location_id, flow_id, key)?
            .map(|raw| split_excludes(&raw))
            .unwrap_or_default())
    };
    let global = read(None, None, KEY_EXCLUDES)?;
    if global.is_empty() {
        return Ok(global);
    }
    let mut skipped = read(None, Some(detail.id), KEY_SKIP_GLOBAL_EXCLUDES)?;
    skipped.extend(read(
        Some(detail.flow.src_id),
        None,
        KEY_SKIP_GLOBAL_EXCLUDES,
    )?);
    Ok(nodh_core::settings::without_skipped(global, &skipped))
}

/// Runs one flow.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::Validation`] if an
/// exclude pattern is malformed or the flow's folder overlaps another flow's,
/// [`NodhError::Source`] if the source is not readable,
/// [`NodhError::Destination`] if the destination is not writable, [`NodhError::FlowBusy`] if
/// another process is already running this flow, [`NodhError::Catalog`] if the index
/// cannot be written, or [`NodhError::PartialRun`] if some entries failed and the rest
/// succeeded.
///
/// A run stopped through `cancel` is **not** an error here: it returns `Ok` with
/// [`Summary::interrupted`] set, and [`Summary::interruption`] is the error a caller
/// should report for it.
pub fn run(
    conn: &Connection,
    flow_name: &str,
    opts: &Options,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;

    // Flows added before `flow add` checked for overlap can share a folder. A run would
    // then prune the other flow's files, so it refuses before it reads or writes.
    flows::check_overlap(
        conn,
        Some(detail.id),
        detail.flow.dst_id,
        &detail.dst,
        &detail.flow.dest_prefix,
    )
    .map_err(|err| {
        flows::with_hint(
            err,
            "Remove one of the two flows, then add it again with a different prefix",
        )
    })?;

    // Global excludes apply to every Flow, then the Flow's own, then this run's.
    let mut patterns = global_excludes_for(conn, &detail)?;
    patterns.extend(detail.flow.excludes.iter().cloned());
    patterns.extend(opts.excludes.iter().cloned());
    let cfg = ScanCfg::new(&patterns)?;

    presence::require_readable(&detail.src)?;
    let source = backend::open_source(&detail.src)?;
    let (dst_presence, sink) = if opts.dry_run {
        (None, None)
    } else {
        (
            Some(presence::require_writable(&detail.dst)?),
            Some(backend::open_sink_at(
                &detail.dst,
                &detail.flow.dest_prefix,
                &detail.flow.uuid,
            )?),
        )
    };

    let mut summary = Summary {
        flow: detail.flow.name.clone(),
        destination: detail.dst.path.clone(),
        destination_remote: detail.dst.kind == LocationKind::S3,
        dry_run: opts.dry_run,
        ..Summary::default()
    };

    // Resolved here, before `perform` takes the run lock: `sys::is_rotational` spawns
    // `diskutil`, and a spawn while this process holds the lock's `flock` is the
    // fork/flock hazard `sys::hostname`'s doc comment describes. Skipped on a dry run —
    // nothing gets copied, so there is no pool to size and no reason to pay for the spawn.
    let writers = if opts.dry_run {
        1
    } else {
        opts.writers(&detail.dst)
    };

    // One slot per copier thread, plus one reserved for `copy_file_inline` — a hardlink
    // cluster's files are copied on the run thread rather than the pool (see its doc),
    // and need a slot of their own rather than colliding with worker 0's.
    let tally = Tally::new(writers + 1);
    let setup = Setup {
        conn,
        detail: &detail,
        cfg: &cfg,
        source: source.as_ref(),
        sink: sink.as_deref(),
        opts,
        cancel,
        dst_presence,
        tally: &tally,
        writers,
    };

    observer.on(&Event::RunStart {
        flow: &detail.flow.name,
        destination: &detail.dst.path,
        dry_run: opts.dry_run,
    });

    let result = if opts.dry_run {
        plan_only(&setup, observer, &mut summary)
    } else {
        perform(&setup, observer, &mut summary)
    };

    // Both said on the way out whatever happened, including the failure path: a run that
    // died on its four hundred thousandth file still copied 399,999, and a consumer told
    // only about the error is told nothing about them. The last progress line is the one
    // that carries `total_known`, which is the only point at which the numbers a display
    // has been showing become a total rather than a floor.
    observer.on(&Event::Progress(&setup.tally.snapshot(true)));
    observer.on(&Event::RunEnd { summary: &summary });

    result?;
    Ok(summary)
}

/// Everything a run needs that is settled before it starts.
///
/// Split out of [`run`] so the lifecycle events can bracket the work: `RunEnd` has to be
/// emitted on the failure path too, which means the body has to return rather than
/// propagate. Grouped into a struct for the reason [`Ctx`] and [`copy::Job`] were — nine
/// parameters is past the point where a caller can transpose two of the same type and
/// find out at runtime.
struct Setup<'a> {
    conn: &'a Connection,
    detail: &'a flows::FlowDetail,
    cfg: &'a ScanCfg,
    source: &'a dyn Source,
    sink: Option<&'a dyn Sink>,
    opts: &'a Options,
    cancel: &'a Cancel,
    dst_presence: Option<Presence>,
    tally: &'a Tally,
    /// The copier pool size, resolved in [`run`] before any lock is taken.
    writers: usize,
}

/// The write path, from the run lock to the destination snapshot.
fn perform(setup: &Setup<'_>, observer: &mut dyn Observer, summary: &mut Summary) -> Result<()> {
    let Setup {
        conn,
        detail,
        cfg,
        source,
        sink,
        opts,
        cancel,
        dst_presence,
        tally,
        writers,
    } = *setup;
    let sink = sink.ok_or_else(|| NodhError::Validation {
        message: "write run missing destination sink".to_owned(),
    })?;
    let dst_presence = dst_presence.ok_or_else(|| NodhError::Validation {
        message: "write run missing destination check".to_owned(),
    })?;

    // Before `reclaim_stale_runs`, deliberately. That function closes out run rows still
    // marked `running` on the assumption their process died — which is true only if no
    // other process is running this flow right now. Taking the lock first is what makes
    // the assumption hold.
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }

    reclaim_stale_runs(conn, detail.id, observer)?;
    flows::prepare_destination(&detail.dst, &detail.flow.dest_prefix)?;

    // Before the walk, because the diff is only correct once the index is; under the
    // lock, because it writes the catalog on behalf of a drive a second process must not
    // be writing at the same moment. Raised rather than warned, unlike everything else
    // that touches the drive here: the one error it returns means the two pictures forked
    // and there is no rule that picks a winner without discarding one of them.
    observer.on(&Event::Reconciled(&reconcile::run(conn, detail)?));

    // Under the lock and before anything of this run's is staged, so everything found is
    // debris from a run that died rather than a write still in flight. Everything except
    // the slots the index still names: those are checkpointed partials this run is about
    // to resume, and they are indistinguishable from debris by looking at the directory.
    let resumable = files::staged_names(conn, detail.id)?
        .into_iter()
        .collect::<HashSet<_>>();
    match sink.prune_staging(&resumable) {
        Ok(0) => {}
        Ok(n) => observer.on(&Event::Warn(&format!(
            "cleared {n} unfinished file(s) left by an earlier run"
        ))),
        // Not fatal. A staging area that cannot be read is a reason to copy without
        // tidying up, not a reason to refuse to back anything up.
        Err(e) => observer.on(&Event::Warn(&format!(
            "could not tidy the staging area: {e}"
        ))),
    }

    let run_id = runs::start(conn, detail.id, &host::name(), &time::now_rfc3339())?;
    summary.run_id = Some(run_id);

    let durability = match opts.durability {
        Durability::Fast if !sink.can_skip_file_waits() => {
            observer.on(&Event::Warn(
                "fast mode is not available for this destination, because this system \
                 cannot flush the whole drive at once. Each file waits for the drive.",
            ));
            Durability::Safe
        }
        mode => mode,
    };
    summary.durability = durability;

    let ctx = Ctx {
        conn,
        detail,
        source,
        sink,
        opts,
        cancel,
        run_id,
        dst_presence,
        tally,
        writers,
        durability,
    };
    let result = execute(&ctx, cfg, observer, summary);

    let status = match &result {
        // Interrupted outranks failed. A run the operator stopped is not a run that went
        // wrong, and `nodh status` reporting it as failed would send someone looking for a
        // problem they caused on purpose.
        Ok(()) if summary.interrupted => runs::STATUS_INTERRUPTED,
        Ok(()) if summary.failed > 0 => runs::STATUS_FAILED,
        Ok(()) => runs::STATUS_COMPLETE,
        Err(_) => runs::STATUS_FAILED,
    };

    // Closed before any error is returned, so a run that aborts still leaves an honest
    // row rather than one that says `running` forever and makes the next run report a
    // crash that did not happen.
    runs::finish_with_summary(
        conn,
        run_id,
        status,
        &time::now_rfc3339(),
        i64::try_from(summary.files_copied).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_copied).unwrap_or(i64::MAX),
        failure_summary(&result, summary).as_deref(),
    )?;

    // After the run row is closed, so the snapshot carries this run's outcome and not a
    // row still saying `running`. Still under `_lock`: this is a destination write like
    // any other and must not race a second process.
    //
    // An interrupted or partly failed run snapshots too. Every batch that committed is
    // committed, so its index is exactly as consistent as a complete run's, and the
    // point of the counter is that the drive is never more than one un-snapshotted run
    // behind.
    if snapshot::is_worthwhile(summary, detail) {
        match snapshot::write(conn, detail) {
            Ok(rows) => {
                observer.on(&Event::Snapshot { rows });
                // The snapshot carries everything the journal did, so the journal has
                // nothing left to say. Cleared after the manifest rather than before: a
                // crash in between leaves records the snapshot already holds, and replay
                // is idempotent. Only this flow's — a concurrent flow on this drive is
                // still appending to its own.
                if let Err(e) = journal::clear(&detail.dst.path, &detail.flow.uuid) {
                    observer.on(&Event::Warn(&format!(
                        "could not clear the destination journal: {e}"
                    )));
                }
            }
            // Warned, never raised. The files are copied and the local index is right; a
            // drive that filled up on the last write has not undone any of that, and
            // reporting the run as failed would send someone looking for lost files.
            Err(e) => {
                observer.on(&Event::Warn(&format!(
                    "could not leave a copy of the index there: {}",
                    with_causes(&e)
                )));
            }
        }
    }

    result
}

/// Why a failed run failed, as the `summary_json` of its row, so run history can say why
/// without the caller's terminal. `None` for a run that did not fail.
fn failure_summary(result: &Result<()>, summary: &Summary) -> Option<String> {
    match result {
        Err(e) => Some(
            serde_json::json!({ "failed": summary.failed, "error": e.to_string() }).to_string(),
        ),
        Ok(()) if !summary.interrupted && summary.failed > 0 => {
            Some(serde_json::json!({ "failed": summary.failed }).to_string())
        }
        Ok(()) => None,
    }
}

/// Everything one entry's handling needs that does not change between entries.
///
/// Threaded through as one reference rather than as nine arguments repeated down two
/// levels of call. The alternative was a `process` that took eleven parameters and a
/// `process_file` that took twelve, where a caller can transpose two of the same type and
/// find out at runtime.
struct Ctx<'a> {
    conn: &'a Connection,
    detail: &'a flows::FlowDetail,
    source: &'a dyn Source,
    sink: &'a dyn Sink,
    opts: &'a Options,
    cancel: &'a Cancel,
    run_id: i64,
    /// What the destination looked like when the run started.
    ///
    /// Kept so a destination error can be told apart from the destination going away, on
    /// a platform where an ejected volume leaves its mountpoint behind.
    dst_presence: Presence,
    /// The live progress counters.
    ///
    /// Borrowed rather than owned, and behind atomics rather than a `&mut`, which is what
    /// lets the two places that know something changed — the diff, and a checkpoint deep
    /// inside a copy — update it without either of them taking a mutable borrow the other
    /// one needs.
    tally: &'a Tally,
    /// The copier pool size resolved before the run lock was taken.
    writers: usize,
    /// The mode the copies use: [`Options::durability`], unless the sink cannot do it.
    durability: Durability,
}

impl Ctx<'_> {
    /// Records that `bytes` of `entry` are staged in `slot` and durable there.
    ///
    /// A whole row, not an offset. The number alone says nothing about whether appending
    /// to that prefix is still sound — the source could be a different file by the time
    /// anything comes back to it — so the metadata the prefix was read from travels with
    /// it, which is exactly what [`plan::resumable`] compares against.
    ///
    /// Written in autocommit, outside the batch: a checkpoint sitting in a transaction
    /// that has not committed is not a checkpoint. `execute` flushes the batch before a
    /// file large enough to reach one.
    fn checkpoint(&self, entry: &Entry, slot: &str, bytes: u64) -> Result<()> {
        files::upsert(
            self.conn,
            &FileWrite {
                flow_id: self.detail.id,
                rel_path: &entry.rel_path,
                kind: entry.kind,
                meta: &entry.meta,
                state: FileState::Copying,
                run_id: Some(self.run_id),
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                // Nothing to say about either yet. The hash is not known until the last
                // byte, and `upsert` keeps whatever an earlier copy left — which is why
                // anything reading a hash has to check the state first.
                content_hash: None,
                error: None,
                bytes_done: bytes,
                staged_name: Some(slot),
            },
        )?;
        Ok(())
    }
}

/// Staged files the publisher queue holds at most. Each is an open file, so this, plus
/// one per copy worker and per publisher, bounds the descriptors a run keeps open.
const PUBLISH_QUEUE: usize = 64;

/// The write path: walk, act, record.
///
/// The walk and the index stay on this one thread, exactly as before the copier pool
/// existed — `Batch`, the journal, the hardlink map and the deepest-first directory pass
/// are all untouched. Only a regular file's bytes move elsewhere: [`process`] hands back
/// [`Handled::Dispatch`] instead of copying inline, this thread sends it to the pool, and
/// [`drain_one`] does what used to happen synchronously right here, once a worker's
/// result comes back.
#[allow(clippy::too_many_lines)]
fn execute(
    ctx: &Ctx<'_>,
    cfg: &ScanCfg,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<()> {
    let Ctx {
        conn,
        detail,
        source,
        sink,
        cancel,
        tally,
        writers,
        durability,
        ..
    } = *ctx;
    // Before each index commit, make the copies it records durable. The sink may have
    // only ordered each file (`F_BARRIERFSYNC`); this is the one full flush per batch
    // that turns "ordered" into "on stable storage" before a row says "copied".
    let make_durable = || sink.flush_durable();
    let mut batch = Batch::with_before_commit(conn, &make_durable);
    let mut sidecars = sidecar::Sidecars::new();
    let mut directories: Vec<(PathBuf, Meta)> = Vec::new();
    let mut inodes: HashMap<(u64, u64), (PathBuf, i64)> = HashMap::new();
    let mut journal = Pending::open(detail, observer);

    let pool_size = writers.max(1);
    // Bounded, so a full queue is the pool's own backpressure. `results` and
    // `checkpoints` are unbounded — see `pool::worker`'s doc for why a worker must never
    // be the side that blocks; the backlog either can carry is bounded anyway, by
    // however many jobs the bounded queue let through.
    let (job_tx, job_rx) = crossbeam_channel::bounded::<pool::PendingCopy>(pool_size * 2);
    let (result_tx, result_rx) = crossbeam_channel::unbounded::<pool::JobResult>();
    let (ckpt_tx, ckpt_rx) = crossbeam_channel::unbounded::<pool::CheckpointMsg>();

    // Publisher threads wait on and rename what the copy workers staged, where the sink
    // says that helps. Fast mode has no wait to move off the copy threads.
    let publishers = match durability {
        Durability::Safe => sink.background_waits(),
        Durability::Fast => 0,
    };
    let (pub_tx, pub_rx) = crossbeam_channel::bounded::<pool::ToPublish>(PUBLISH_QUEUE);

    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..publishers {
            let pub_rx = pub_rx.clone();
            let result_tx = result_tx.clone();
            scope.spawn(move || {
                pool::publisher(source, sink, &detail.src.path, cancel, &pub_rx, &result_tx);
            });
        }
        drop(pub_rx);
        for worker_id in 0..pool_size {
            let job_rx = job_rx.clone();
            let result_tx = result_tx.clone();
            let ckpt_tx = ckpt_tx.clone();
            let pub_tx = (publishers > 0).then(|| pub_tx.clone());
            scope.spawn(move || {
                pool::worker(
                    worker_id,
                    source,
                    sink,
                    &detail.src.path,
                    cancel,
                    tally,
                    &job_rx,
                    &result_tx,
                    &ckpt_tx,
                    pub_tx.as_ref(),
                );
            });
        }
        // The publishers exit once every worker has dropped its clone of this.
        drop(pub_tx);
        // Only the clones each worker holds should keep these open — dropping the run
        // thread's own is what lets the channels actually close once every worker has
        // exited, which the final drain below blocks on.
        drop(job_rx);
        drop(result_tx);
        drop(ckpt_tx);

        let mut outstanding = 0usize;

        for walked in source.walk(&detail.src.path, cfg) {
            // Between entries: whatever a worker has in flight right now finishes, so a
            // run that is stopped leaves whole files behind rather than half-written
            // ones to re-copy. Pressing again escalates, and `copy_file` gives up
            // mid-file on whichever worker is doing it.
            if cancel.is_requested() {
                summary.interrupted = true;
                observer.on(&Event::Stopping);
                break;
            }

            let entry = match walked {
                Ok(entry) => entry,
                Err(e) => {
                    // A directory that could not be read. There is no path to attribute
                    // it to beyond the one in the error itself, so it is counted and
                    // reported but has no index row.
                    summary.failed += 1;
                    observer.on(&Event::Failed {
                        rel_path: Path::new(""),
                        error: &e,
                    });
                    // A bucket listing stops at its first error, so nothing is known about
                    // the files after it. A local walk goes on to the next directory.
                    summary.listing_cut_short = detail.src.kind == LocationKind::S3;
                    continue;
                }
            };

            let handled = process(
                ctx,
                &entry,
                &mut inodes,
                &mut directories,
                observer,
                summary,
            );

            let outcome = match handled {
                Ok(Handled::Dispatch(pending)) => {
                    if dispatch(
                        &job_tx,
                        pending,
                        &result_rx,
                        &ckpt_rx,
                        ctx,
                        observer,
                        summary,
                        &mut batch,
                        &mut sidecars,
                        &mut journal,
                        &mut inodes,
                        &mut outstanding,
                    )? {
                        break;
                    }
                    continue;
                }
                Ok(Handled::Written(written)) => Ok(written),
                Err(e) => Err(e),
            };

            // Once per entry, whatever happened to it — including a failure, which is
            // still one fewer thing left to do.
            ctx.tally.finished();
            observer.on(&Event::Progress(&ctx.tally.snapshot(false)));

            let write = match step(outcome, detail, ctx.dst_presence, &entry, observer, summary) {
                Step::Record(write) => write,
                Step::Nothing => continue,
                Step::Stop => break,
            };

            record_written(
                detail,
                ctx.run_id,
                sink,
                &entry,
                &write,
                observer,
                &mut batch,
                &mut sidecars,
                &mut journal,
                &mut inodes,
            )?;
        }

        // No more jobs. Each worker exits once `job_rx` disconnects, which drops its
        // `result_tx`/`ckpt_tx` clones in turn — that is what lets the blocking `recv`
        // below end instead of waiting forever.
        drop(job_tx);

        // `select!` rather than draining `ckpt_rx` then blocking on `result_rx.recv()`:
        // the walk may have nothing left to overlap the very last file with, and a
        // checkpoint arriving on that trailing file — its progress, and on macOS the
        // moment an operator's second Ctrl-C can be noticed at all — must not wait
        // behind a `recv` that only unblocks once the whole file is done. Safe from
        // `ckpt_rx` reporting disconnected while this spins: at least one worker is
        // always still alive, and still holding its own clone of the sender, for as
        // long as `outstanding` says a job of its is still unaccounted for.
        while outstanding > 0 {
            crossbeam_channel::select! {
                default(wait_timeout(&batch)) => {
                    if batch.commit_if_stale()? {
                        journal.flush(observer);
                    }
                }
                recv(ckpt_rx) -> msg => {
                    if let Ok(msg) = msg {
                        drain_checkpoint(&msg, ctx, observer, &mut batch)?;
                    }
                }
                recv(result_rx) -> result => {
                    match result {
                        Ok(result) => {
                            outstanding -= 1;
                            drain_one(
                                result,
                                ctx,
                                observer,
                                summary,
                                &mut batch,
                                &mut sidecars,
                                &mut journal,
                                &mut inodes,
                            )?;
                        }
                        // Every worker has exited and there is nothing left to wait
                        // for. Should not happen while `outstanding` is still
                        // positive, but a channel that will never receive again must
                        // not hang the run.
                        Err(_) => break,
                    }
                }
            }
        }

        Ok(())
    })?;

    let result = finalise(
        conn,
        detail,
        sink,
        ctx.run_id,
        &mut sidecars,
        &mut batch,
        &mut directories,
        observer,
        summary,
    );

    // Whatever the last partial batch held, on both paths. A `Batch` commits on drop
    // rather than rolling back (see its `Drop`), so even a `finalise` that returned early
    // leaves those rows in the index — and a journal missing them would be the one
    // direction that costs more than a re-copy.
    journal.flush(observer);

    result
}

/// Sends `pending` to the pool. While the queue is full it waits on all three channels
/// at once rather than on the send alone, so this thread can still answer a worker's
/// checkpoint reply (see [`pool::CheckpointMsg`]) — a plain blocking `send` here could
/// deadlock against a worker doing exactly that: it waiting on this thread, this thread
/// waiting on a queue only that worker (by finishing its file) could free.
///
/// The wait blocks. An earlier version polled with `yield_now`, which kept one core
/// busy for the whole run while the workers waited on the drive. Returns whether a
/// drained result while waiting means the walk should stop.
#[allow(clippy::too_many_arguments)]
fn dispatch(
    job_tx: &crossbeam_channel::Sender<pool::PendingCopy>,
    mut pending: pool::PendingCopy,
    result_rx: &crossbeam_channel::Receiver<pool::JobResult>,
    ckpt_rx: &crossbeam_channel::Receiver<pool::CheckpointMsg>,
    ctx: &Ctx<'_>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
    batch: &mut Batch<'_>,
    sidecars: &mut sidecar::Sidecars,
    journal: &mut Pending,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
    outstanding: &mut usize,
) -> Result<bool> {
    loop {
        // Drained on every pass, not just before the first attempt — so the queue
        // empties continuously rather than only once it is full, and the index and
        // journal stay close to current instead of bursting at the end of the run.
        if drain_ready(
            result_rx,
            ckpt_rx,
            ctx,
            observer,
            summary,
            batch,
            sidecars,
            journal,
            inodes,
            outstanding,
        )? {
            return Ok(true);
        }
        match job_tx.try_send(pending) {
            Ok(()) => {
                *outstanding += 1;
                return Ok(false);
            }
            Err(crossbeam_channel::TrySendError::Full(returned)) => {
                pending = returned;
                wait_for_room_or_message(job_tx, result_rx, ckpt_rx, wait_timeout(batch));
                if batch.commit_if_stale()? {
                    journal.flush(observer);
                }
            }
            // Every worker panicked; the scope unwinds once joined below.
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => return Ok(true),
        }
    }
}

/// Longest the run thread waits on the pool when no index transaction is open. The wait
/// only ends early to commit an open batch, so with none open this just loops.
const IDLE_WAIT: Duration = Duration::from_secs(60);

/// How long the run thread may block on the pool before it must commit the open batch.
///
/// A blocked run thread cannot reach [`Batch::done`], so without this an open
/// transaction would hold the index's write lock for as long as the slowest copy takes.
/// Every other writer then fails with "database is locked".
fn wait_timeout(batch: &Batch<'_>) -> Duration {
    batch.time_left().unwrap_or(IDLE_WAIT)
}

/// Blocks until the job queue has room, a result is waiting, a worker asked for a
/// checkpoint reply, or `timeout` passes. It only waits: the caller's loop does the
/// drain, the stale-batch commit and the send.
///
/// A disconnected channel counts as ready, so this cannot hang once the workers are
/// gone. The next `try_send` then reports the disconnect.
fn wait_for_room_or_message(
    job_tx: &crossbeam_channel::Sender<pool::PendingCopy>,
    result_rx: &crossbeam_channel::Receiver<pool::JobResult>,
    ckpt_rx: &crossbeam_channel::Receiver<pool::CheckpointMsg>,
    timeout: Duration,
) {
    let mut sel = crossbeam_channel::Select::new();
    sel.send(job_tx);
    sel.recv(result_rx);
    sel.recv(ckpt_rx);
    // A timeout is not an error here: the caller commits a stale batch and tries again.
    sel.ready_timeout(timeout).ok();
}

/// Drains whatever is already waiting in the pool's channels, without blocking.
///
/// Called before every dispatch so the queue empties continuously rather than only once
/// it is full, and the index and journal stay close to current instead of bursting at
/// the end of the run. Returns whether a drained result means the walk should stop — an
/// interruption or a destination that went away, discovered on a pooled file rather than
/// one handled inline.
#[allow(clippy::too_many_arguments)]
fn drain_ready(
    result_rx: &crossbeam_channel::Receiver<pool::JobResult>,
    ckpt_rx: &crossbeam_channel::Receiver<pool::CheckpointMsg>,
    ctx: &Ctx<'_>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
    batch: &mut Batch<'_>,
    sidecars: &mut sidecar::Sidecars,
    journal: &mut Pending,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
    outstanding: &mut usize,
) -> Result<bool> {
    while let Ok(msg) = ckpt_rx.try_recv() {
        drain_checkpoint(&msg, ctx, observer, batch)?;
    }
    let mut stop = false;
    while let Ok(result) = result_rx.try_recv() {
        *outstanding -= 1;
        if drain_one(
            result, ctx, observer, summary, batch, sidecars, journal, inodes,
        )? {
            stop = true;
        }
    }
    Ok(stop)
}

/// Records what a worker's checkpoint relay reported, and replies so the worker can
/// continue — see [`pool::CheckpointMsg`] for why it is waiting.
///
/// Flushes whatever the run thread's own batch was holding open first: a checkpoint has
/// to commit on its own, autocommit, and an open batch transaction on the same
/// connection would fold it in rather than let it commit independently — the same reason
/// the pre-pool code flushed before starting a large file, moved here because a large
/// file's checkpoints now arrive on their own channel rather than right after the flush
/// that used to precede them.
///
/// The `Result` this returns is only about the run thread's own bookkeeping (the batch
/// flush); a failure recording the checkpoint itself is relayed to the worker as the
/// reply, which is what aborts *that file's* copy — exactly what happened when this ran
/// inline, before the pool existed, and `?` on the same call aborted the same way.
fn drain_checkpoint(
    msg: &pool::CheckpointMsg,
    ctx: &Ctx<'_>,
    observer: &mut dyn Observer,
    batch: &mut Batch<'_>,
) -> Result<()> {
    batch.flush()?;
    let result = ctx.checkpoint(&msg.entry, &msg.slot, msg.bytes);
    if result.is_ok() {
        observer.on(&Event::Checkpoint {
            rel_path: &msg.entry.rel_path,
            bytes_done: msg.bytes,
        });
        // The only progress a 40 GB file produces before it is finished. Emitted after
        // the checkpoint rather than before it, so nothing is reported as done that is
        // not also durable and recorded.
        observer.on(&Event::Progress(&ctx.tally.snapshot(false)));
    }
    // `.ok()`: if the worker gave up waiting (it hasn't, there is no timeout) or the
    // channel is otherwise gone, there is nothing left that would read this.
    msg.reply.send(result).ok();
    Ok(())
}

/// Turns a worker's [`pool::JobResult`] into the index write and journal note its file
/// needs, applying the same counters the pre-pool code updated inline right after a copy
/// finished. Returns whether the walk should stop.
#[allow(clippy::too_many_arguments)]
fn drain_one(
    result: pool::JobResult,
    ctx: &Ctx<'_>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
    batch: &mut Batch<'_>,
    sidecars: &mut sidecar::Sidecars,
    journal: &mut Pending,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
) -> Result<bool> {
    let pool::JobResult {
        worker_id,
        entry,
        first,
        outcome,
    } = result;

    let outcome = match outcome {
        Ok(copied) => {
            summary.files_copied += 1;
            summary.bytes_copied += copied.bytes;
            ctx.tally.copied(worker_id, copied.bytes);
            if copied.resumed {
                summary.resumed += 1;
            }
            if copied.cloned {
                summary.cloned += 1;
            }
            Ok(Some(Written {
                state: FileState::Copied,
                meta_offloaded: copied.meta_offloaded,
                hash: Some(copied.hash),
                hardlink_of: first.as_ref().map(|(_, id)| *id),
                hardlink_path: first.map(|(path, _)| path),
                ..Written::default()
            }))
        }
        // No `copied` was ever produced, so nothing durable for this worker is in
        // flight anymore — the failure/cancel path `Tally::abandoned` exists for.
        Err(e) => {
            ctx.tally.abandoned(worker_id);
            Err(e)
        }
    };

    ctx.tally.finished();
    observer.on(&Event::Progress(&ctx.tally.snapshot(false)));

    match step(
        outcome,
        ctx.detail,
        ctx.dst_presence,
        &entry,
        observer,
        summary,
    ) {
        Step::Record(write) => {
            record_written(
                ctx.detail, ctx.run_id, ctx.sink, &entry, &write, observer, batch, sidecars,
                journal, inodes,
            )?;
            Ok(false)
        }
        Step::Nothing => Ok(false),
        Step::Stop => Ok(true),
    }
}

/// Writes one completed entry's outcome to the index and the journal.
///
/// Shared by the inline path (dirs, symlinks, skips, meta-only, hardlinks — decided and
/// recorded on the run thread in one step, unchanged from before the pool existed) and
/// [`drain_one`] (a pooled copy's result, decided on a worker and recorded here once it
/// comes back).
#[allow(clippy::too_many_arguments)]
fn record_written(
    detail: &flows::FlowDetail,
    run_id: i64,
    sink: &dyn Sink,
    entry: &Entry,
    write: &Written,
    observer: &mut dyn Observer,
    batch: &mut Batch<'_>,
    sidecars: &mut sidecar::Sidecars,
    journal: &mut Pending,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
) -> Result<()> {
    sidecars.note(sink, &entry.rel_path, &entry.meta, write.meta_offloaded)?;

    let conn = batch.begin()?;
    if write.state == FileState::Copied
        && write.touch_only
        && let Some(id) = write.existing_id
    {
        files::touch(conn, id, run_id)?;
        // Not journaled. Stamping a run id on a row that is otherwise unchanged
        // moves nothing about the drive's picture, and the drive already has the
        // row from whichever run wrote it.
        if batch.done()? {
            journal.flush(observer);
        }
        return Ok(());
    }

    let id = record(conn, detail.id, run_id, entry, write)?;

    journal.note(entry, write);
    // Appended only once the transaction holding the row has committed, so a line on
    // the drive can never describe a row this index does not have. The reverse — rows
    // the journal is missing because the process died with records still buffered —
    // costs the next machine one re-copy of those files, never a wrong answer.
    if batch.done()? {
        journal.flush(observer);
    }

    // Registered only after the row exists, so a later link in the cluster has a
    // real `files.id` to point at.
    if entry.kind == EntryKind::File && entry.meta.nlink > 1 {
        inodes
            .entry((entry.meta.dev, entry.meta.ino))
            .or_insert_with(|| (entry.rel_path.clone(), id));
    }
    Ok(())
}

/// What the walk does next, having handled one entry.
enum Step {
    /// Record this against the entry's row.
    Record(Written),
    /// Nothing to record; go round again.
    Nothing,
    /// End the walk here.
    Stop,
}

/// Turns what [`process`] returned into what the walk should do about it.
///
/// Split out because three of the four arms are about *how a run ends*, and reading them
/// together — beside each other rather than buried in the loop — is the only way to see
/// that they agree on the thing that matters: each one leaves `interrupted` set, which is
/// what stops the end-of-run sweep from marking every entry the walk never reached as gone
/// from the source.
fn step(
    outcome: Result<Option<Written>>,
    detail: &flows::FlowDetail,
    dst_presence: Presence,
    entry: &Entry,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Step {
    match outcome {
        Ok(None) => Step::Nothing,
        Ok(Some(write)) => Step::Record(write),

        // An urgent stop, from the middle of a file. Whatever the copy left staged is
        // either discarded or checkpointed, and the entry gets no row of its own here: it
        // is not a failure to record, it is work that was never finished.
        Err(NodhError::Interrupted { .. }) => {
            summary.interrupted = true;
            observer.on(&Event::Stopping);
            Step::Stop
        }

        // The drive went away. Every remaining entry would fail for the same reason, so
        // the walk ends here rather than reporting four hundred thousand identical
        // failures — and ends as an interruption, because a run that stopped at file ten
        // established nothing at all about the rest of the tree.
        Err(e) if presence::is_gone(&detail.dst, dst_presence, &e) => {
            summary.interrupted = true;
            summary.destination_gone = true;
            observer.on(&Event::Warn(&format!(
                "{} is no longer there; stopping. Everything copied so far is kept",
                detail.dst.path.display()
            )));
            Step::Stop
        }

        // One entry that could not be copied, on a destination that is still there. The
        // failure is recorded against its row and the run carries on.
        Err(e) => {
            summary.failed += 1;
            observer.on(&Event::Failed {
                rel_path: &entry.rel_path,
                error: &e,
            });
            Step::Record(Written {
                state: FileState::Failed,
                error: Some(e.user_message()),
                ..Written::default()
            })
        }
    }
}

/// Writes the outcome of one entry to the index, and returns its row id.
///
/// The end of the line for every entry that is not a bare touch. It is also where a copy
/// forgets the partial it may have been resumed from: whatever checkpoint this entry
/// passed through, the bytes are published and the staging slot that held them has been
/// renamed into place, so `bytes_done` and `staged_name` go back to nothing.
fn record(
    conn: &Connection,
    flow_id: i64,
    run_id: i64,
    entry: &Entry,
    write: &Written,
) -> Result<i64> {
    files::upsert(
        conn,
        &FileWrite {
            flow_id,
            rel_path: &entry.rel_path,
            kind: entry.kind,
            meta: &entry.meta,
            state: write.state,
            run_id: Some(run_id),
            link_target: entry.link_target.as_deref(),
            hardlink_of: write.hardlink_of,
            meta_offloaded: write.meta_offloaded,
            content_hash: write.hash.as_ref().map(|h| &h[..]),
            error: write.error.as_deref(),
            bytes_done: 0,
            staged_name: None,
        },
    )
}

/// The destination journal, and the records not yet appended to it.
///
/// The buffer exists because a record may only go onto the drive once the transaction
/// holding its row has committed. Batching them that way is also what makes the journal
/// affordable at all: one write and one `fsync` per thousand rows, on the one access
/// pattern a spinning disk is good at.
#[derive(Debug)]
struct Pending {
    /// `None` once the drive has refused a write, or if it refused to open at all.
    journal: Option<journal::Journal>,
    records: Vec<journal::Record>,
}

impl Pending {
    /// Opens this flow's journal, or reports why it could not be.
    ///
    /// A journal that cannot be opened is a warning and nothing more. The bytes are what
    /// the operator asked for; the record of them being current on the drive is
    /// bookkeeping for a machine that may never pick this drive up.
    ///
    /// A destination that keeps no index files has no journal, and nothing to warn about.
    fn open(detail: &flows::FlowDetail, observer: &mut dyn Observer) -> Self {
        if !backend::keeps_index_files(&detail.dst) {
            return Self {
                journal: None,
                records: Vec::new(),
            };
        }
        let journal = match journal::Journal::open(&detail.dst.path, &detail.flow.uuid) {
            Ok(journal) => Some(journal),
            Err(e) => {
                observer.on(&Event::Warn(&format!(
                    "could not open the destination journal: {e}"
                )));
                None
            }
        };
        Self {
            journal,
            records: Vec::new(),
        }
    }

    /// Buffers, for the drive, the same row that just went into the index.
    fn note(&mut self, entry: &Entry, write: &Written) {
        if self.journal.is_none() || write.unchanged {
            return;
        }
        self.records.push(journal::Record::new(&journal::Change {
            rel_path: &entry.rel_path,
            kind: entry.kind,
            meta: &entry.meta,
            state: write.state,
            link_target: entry.link_target.as_deref(),
            // The parent's path, not the `files.id` beside it. An id addresses a row in
            // *this* catalog and means nothing to whoever reads the drive.
            hardlink_of: write.hardlink_path.as_deref(),
            meta_offloaded: write.meta_offloaded,
            hash: write.hash.as_ref().map(|h| &h[..]),
            error: write.error.as_deref(),
        }));
    }

    /// Writes what is buffered, and gives up on the journal if that fails.
    ///
    /// Gives up once. A drive that refused one append will refuse every following one,
    /// and a warning per batch for the rest of a million-file run would bury the copies
    /// the operator is actually watching.
    fn flush(&mut self, observer: &mut dyn Observer) {
        if self.records.is_empty() {
            return;
        }
        if let Some(open) = self.journal.as_mut()
            && let Err(e) = open.append(&self.records)
        {
            observer.on(&Event::Warn(&format!(
                "could not write the destination journal: {e}"
            )));
            self.journal = None;
        }
        self.records.clear();
    }
}

/// Everything a run does after the walk, whether it ran out of entries or was stopped.
///
/// Split from [`execute`] to keep either readable, and because the interrupted path has
/// to take all of it except the deleted sweep — getting that distinction wrong in a
/// second copy of this sequence is exactly the kind of drift the split prevents.
#[allow(clippy::too_many_arguments)]
fn finalise(
    conn: &Connection,
    detail: &flows::FlowDetail,
    sink: &dyn Sink,
    run_id: i64,
    sidecars: &mut sidecar::Sidecars,
    batch: &mut Batch<'_>,
    directories: &mut [(PathBuf, Meta)],
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<()> {
    // Everything below this line writes to the destination, and the destination is not
    // there. Each write would fail the same way and turn a stop the run has already
    // explained into a pile of errors about it. The index still gets closed out: the rows
    // for what was copied before the drive went are correct and worth keeping.
    if summary.destination_gone {
        match batch.flush() {
            Ok(()) => {}
            // The durability flush cannot reach a drive that is gone. Those rows then
            // describe bytes that may never have left the drive cache, so they roll
            // back and the next run copies those files again.
            Err(NodhError::Destination { .. }) => batch.discard()?,
            Err(e) => return Err(e),
        }
        return record_progress(conn, run_id, summary);
    }

    // Flushed on the interrupted path too. Everything counted so far is already on the
    // destination; leaving the sidecars unwritten and the directory times wrong to save
    // a few syscalls would turn a clean stop into a half-finished one.
    sidecars.flush(sink)?;
    batch.flush()?;

    apply_directory_metadata(sink, directories, observer, summary);

    // The sweep marks every row this run did not walk as gone from the source. That is
    // right after a full walk and catastrophic after a partial one: a run stopped after
    // ten of a million files established nothing at all about the other 999,990, and
    // marking them deleted would make the next diff re-copy the drive.
    if !summary.interrupted && !summary.listing_cut_short {
        let deleted = files::mark_missing(conn, detail.id, run_id)?;
        summary.deleted = deleted as u64;
    }

    record_progress(conn, run_id, summary)
}

/// Stamps what the run copied onto its `runs` row.
fn record_progress(conn: &Connection, run_id: i64, summary: &Summary) -> Result<()> {
    runs::progress(
        conn,
        run_id,
        i64::try_from(summary.files_copied).unwrap_or(i64::MAX),
        i64::try_from(summary.bytes_copied).unwrap_or(i64::MAX),
    )
}

/// What the index should record about one entry.
#[derive(Debug)]
struct Written {
    state: FileState,
    meta_offloaded: bool,
    hash: Option<[u8; 32]>,
    hardlink_of: Option<i64>,
    /// The same relationship as `hardlink_of`, addressed by path rather than by row id.
    ///
    /// The index stores the id, because that is what a join needs. The journal stores the
    /// path, because an id means nothing on the machine that reads the drive. Both come
    /// from the one `inodes` entry, so they cannot drift.
    hardlink_path: Option<PathBuf>,
    error: Option<String>,
    /// The diff said this entry needed nothing done to it.
    ///
    /// A directory is re-created and re-upserted on every run whatever the diff said —
    /// `create_dir` is one idempotent syscall and it is what repairs a destination
    /// someone deleted a directory from. That rewrite moves nothing about the drive's
    /// picture, so it must not become a journal line: a nightly no-op over a tree with
    /// fifty thousand directories would otherwise append fifty thousand of them.
    unchanged: bool,
    /// The row already exists and nothing about it changed; stamp the run and move on.
    touch_only: bool,
    /// Primary key of the existing row, for the touch-only path.
    existing_id: Option<i64>,
}

impl Default for Written {
    fn default() -> Self {
        Self {
            state: FileState::Copied,
            meta_offloaded: false,
            hash: None,
            hardlink_of: None,
            hardlink_path: None,
            error: None,
            unchanged: false,
            touch_only: false,
            existing_id: None,
        }
    }
}

/// What handling one entry produced.
#[allow(
    clippy::large_enum_variant,
    reason = "one value per entry that lives for one call; PathBuf is larger on Windows, \
              which tips the lint there, and boxing would add an allocation per file"
)]
enum Handled {
    /// The outcome is already decided — record it, or don't, exactly as before the
    /// copier pool existed.
    Written(Option<Written>),
    /// A regular file's bytes need to move. Handed to the copier pool instead of copied
    /// inline by the walk thread; its outcome is decided later, once a worker reports
    /// back, rather than by the time this function returns.
    Dispatch(pool::PendingCopy),
}

/// Decides and acts on one entry. `Ok(Handled::Written(None))` means nothing to record.
fn process(
    ctx: &Ctx<'_>,
    entry: &Entry,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
    directories: &mut Vec<(PathBuf, Meta)>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<Handled> {
    if sidecar::Sidecars::collides(&entry.rel_path) {
        return Err(sidecar::Sidecars::collision_error(&entry.rel_path));
    }

    match entry.kind {
        EntryKind::Fifo | EntryKind::Socket | EntryKind::Device => {
            summary.special += 1;
            observer.on(&Event::Entry {
                action: Action::Skip,
                entry,
            });
            ctx.tally.saw(Action::Skip, entry);
            return Ok(Handled::Written(None));
        }
        _ => {}
    }

    let previous = files::get_by_rel_path(ctx.conn, ctx.detail.id, &entry.rel_path)?;
    let action = plan::decide(entry, previous.as_ref(), &ctx.opts.diff);
    observer.on(&Event::Entry { action, entry });
    // Where `bytes_known` grows: the diff has just said this file's bytes have to be
    // read, and that is the first moment anything knows it.
    ctx.tally.saw(action, entry);

    match entry.kind {
        EntryKind::Dir => {
            // Always created, whatever the diff said: `create_dir` is one idempotent
            // syscall, and it is what repairs a destination whose directory was
            // deleted behind nodh's back. The metadata applied here is provisional —
            // see `apply_directory_metadata`.
            let offloaded = copy::copy_dir(ctx.sink, &entry.rel_path, &entry.meta)?;
            directories.push((entry.rel_path.clone(), entry.meta.clone()));

            // Counted by what the diff said, not by the fact that `create_dir` ran.
            // A directory is refreshed on every run whether or not anything about it
            // changed, and reporting all of them as work makes an incremental run
            // read as though it did some.
            if action == Action::Skip {
                summary.skipped += 1;
            } else {
                summary.dirs += 1;
            }
            Ok(Handled::Written(Some(Written {
                state: FileState::Copied,
                meta_offloaded: offloaded,
                unchanged: action == Action::Skip,
                ..Written::default()
            })))
        }

        EntryKind::Symlink => {
            if action == Action::Skip {
                summary.skipped += 1;
                return Ok(Handled::Written(Some(skip(previous.as_ref()))));
            }
            if let Some(offloaded) = copy::copy_symlink(ctx.sink, entry)? {
                summary.symlinks += 1;
                Ok(Handled::Written(Some(Written {
                    state: FileState::Copied,
                    meta_offloaded: offloaded,
                    ..Written::default()
                })))
            } else {
                // The destination has no symlinks. The target is still indexed, so
                // `nodh restore` can recreate it somewhere that does — the difference
                // between a lossy backup and a lost one.
                summary.special += 1;
                observer.on(&Event::Warn(&format!(
                    "{} is a symlink and this destination cannot store one; \
                     its target is kept in the index",
                    entry.rel_path.display()
                )));
                Ok(Handled::Written(Some(Written {
                    state: FileState::Copied,
                    meta_offloaded: true,
                    ..Written::default()
                })))
            }
        }

        EntryKind::File => process_file(
            ctx,
            entry,
            action,
            previous.as_ref(),
            inodes,
            observer,
            summary,
        ),

        EntryKind::Fifo | EntryKind::Socket | EntryKind::Device => unreachable!("handled above"),
    }
}

/// The regular-file branch of [`process`], split out to keep either readable.
fn process_file(
    ctx: &Ctx<'_>,
    entry: &Entry,
    action: Action,
    previous: Option<&nodh_index::FileRow>,
    inodes: &mut HashMap<(u64, u64), (PathBuf, i64)>,
    observer: &mut dyn Observer,
    summary: &mut Summary,
) -> Result<Handled> {
    if action == Action::Skip {
        summary.skipped += 1;
        return Ok(Handled::Written(Some(skip(previous))));
    }

    if action == Action::MetaOnly {
        let outcome = ctx.sink.apply_meta(&entry.rel_path, &entry.meta)?;
        summary.meta_only += 1;
        return Ok(Handled::Written(Some(Written {
            state: FileState::Copied,
            meta_offloaded: outcome.meta_offloaded(),
            ..Written::default()
        })));
    }

    let resume = plan::resumable(entry, previous);
    if resume.is_none() {
        discard_stale_partial(ctx.sink, previous);
    }

    // Every path onto an inode with more than one — whether this is the first this run
    // has seen or a later one — is handled inline rather than dispatched to the copier
    // pool, and that is the one exception to "a regular file's bytes move on a worker".
    //
    // A second path needs the *first* path's row id, and `inodes` only ever holds ids
    // for rows already recorded. A pooled copy's row is not recorded until its result is
    // drained, arbitrarily later than the very next walk entry — which, in a hardlink
    // cluster, the second path often is. Copying the first path inline guarantees its
    // row exists before the walk can reach the second, exactly as the single-threaded
    // walk always did; dispatching it and hoping the pool finishes in time is the kind
    // of race a torture-tree fixture with adjacent hardlinked paths always loses.
    // Hardlinked files are a small fraction of most trees, so losing pooled parallelism
    // for only them is a narrow, deliberate trade.
    if entry.meta.nlink > 1 {
        if ctx.sink.caps().hardlinks
            && let Some((first, _)) = inodes.get(&(entry.meta.dev, entry.meta.ino))
        {
            let first = first.clone();
            ctx.sink.create_hardlink(&entry.rel_path, &first)?;
            ctx.sink.apply_meta(&entry.rel_path, &entry.meta)?;
            summary.hardlinks += 1;
            return Ok(Handled::Written(Some(Written {
                state: FileState::Copied,
                ..Written::default()
            })));
        }

        // No hard links at the destination, or the first path this run has seen of
        // this inode: the bytes are copied (again, if the destination cannot link)
        // and the relationship recorded instead. `nodh restore` can rebuild the link on
        // a filesystem that supports one.
        let first = inodes
            .get(&(entry.meta.dev, entry.meta.ino))
            .map(|(path, id)| (path.clone(), *id));

        let copied = copy_file_inline(ctx, entry, resume, observer)?;
        summary.files_copied += 1;
        summary.bytes_copied += copied.bytes;
        // The reserved slot past the pool's own workers — see `copy_file_inline`.
        ctx.tally.copied(ctx.writers, copied.bytes);
        if copied.resumed {
            summary.resumed += 1;
        }
        if copied.cloned {
            summary.cloned += 1;
        }
        return Ok(Handled::Written(Some(Written {
            state: FileState::Copied,
            meta_offloaded: copied.meta_offloaded,
            hash: Some(copied.hash),
            hardlink_of: first.as_ref().map(|(_, id)| *id),
            hardlink_path: first.map(|(path, _)| path),
            ..Written::default()
        })));
    }

    Ok(Handled::Dispatch(pool::PendingCopy {
        entry: entry.clone(),
        resume: resume.map(|r| pool::OwnedResume {
            staged_name: r.staged_name.to_owned(),
            bytes_done: r.bytes_done,
        }),
        first: None,
        checkpoint_bytes: ctx.opts.checkpoint_bytes(),
        clone_files: ctx.opts.clone_files,
        durability: ctx.durability,
    }))
}

/// Copies one file's bytes synchronously, on the run thread rather than the copier pool.
///
/// Only ever called for `entry.meta.nlink > 1` — see the doc on its call site in
/// [`process_file`] for why hardlink-cluster members are the one thing this walk still
/// copies inline.
fn copy_file_inline(
    ctx: &Ctx<'_>,
    entry: &Entry,
    resume: Option<copy::Resume<'_>>,
    observer: &mut dyn Observer,
) -> Result<copy::Copied> {
    let job = copy::Job {
        source: ctx.source,
        sink: ctx.sink,
        src_root: &ctx.detail.src.path,
        entry,
        cancel: ctx.cancel,
        resume,
        checkpoint_bytes: ctx.opts.checkpoint_bytes(),
        durability: ctx.durability,
    };
    // The fast path first, and `None` is the ordinary answer: it only fires when the
    // destination sits on the same volume as the source, which a backup onto an
    // external drive never does.
    let cloned = if ctx.opts.clone_files {
        copy::clone_file(&job)?
    } else {
        None
    };
    match cloned {
        Some(copied) => Ok(copied),
        None => copy::copy_file(&job, &mut |slot: &str, bytes: u64| {
            ctx.checkpoint(entry, slot, bytes)?;
            ctx.tally.staged(ctx.writers, bytes);
            observer.on(&Event::Checkpoint {
                rel_path: &entry.rel_path,
                bytes_done: bytes,
            });
            // The only progress a 40 GB file produces before it is finished. Emitted
            // after the checkpoint rather than before it, so nothing is reported as
            // done that is not also durable and recorded.
            observer.on(&Event::Progress(&ctx.tally.snapshot(false)));
            Ok(())
        }),
    }
}

/// `e` followed by each error that caused it, joined with ": ". A warning has no `-vv`
/// detail level to put the cause in, and without it "index operation failed:
/// `snapshot_create`" does not say what went wrong.
fn with_causes(e: &NodhError) -> String {
    let mut text = e.to_string();
    let mut cause = std::error::Error::source(e);
    while let Some(c) = cause {
        text.push_str(": ");
        text.push_str(&c.to_string());
        cause = c.source();
    }
    text
}

/// Deletes a staging slot the index names but nothing will ever resume.
///
/// The source moved on while a partial copy of it sat in staging. The copy about to start
/// will take a fresh slot, so this one would survive until the next run's prune — and on a
/// drive where every run is interrupted, that is one abandoned copy of a large file
/// accumulating per run. Best-effort: a slot that will not delete is wasted space, not a
/// reason to refuse to back the file up.
fn discard_stale_partial(sink: &dyn Sink, previous: Option<&nodh_index::FileRow>) {
    let Some(staged_name) = previous.and_then(|row| row.staged_name.clone()) else {
        return;
    };
    sink.abort(nodh_core::traits::StagedHandle {
        staged_name,
        bytes_written: 0,
    })
    .ok();
}

/// The record for an entry that needed nothing done to it.
fn skip(previous: Option<&nodh_index::FileRow>) -> Written {
    Written {
        state: FileState::Copied,
        touch_only: previous.is_some(),
        existing_id: previous.map(|row| row.id),
        meta_offloaded: previous.is_some_and(|row| row.meta_offloaded),
        ..Written::default()
    }
}

/// Reapplies every directory's metadata, deepest first.
///
/// Writing a file into a directory updates that directory's `mtime`, so whatever was
/// applied when the directory was created has been overwritten by the time its children
/// are done. Deepest-first is the only order that works: fixing a parent before its
/// children would immediately be undone by them.
///
/// Failures here are counted and reported, not returned. Every byte is already on the
/// destination at this point, and losing a directory timestamp is not a reason to call
/// the whole run a failure.
fn apply_directory_metadata(
    sink: &dyn Sink,
    directories: &mut [(PathBuf, Meta)],
    observer: &mut dyn Observer,
    summary: &mut Summary,
) {
    // Nothing to reapply where none of it can be stored, and a bucket has no directory to
    // apply it to. The index and the sidecars hold it there.
    if !sink.caps().stores_metadata() {
        return;
    }
    directories.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));

    for (rel_path, meta) in directories.iter() {
        if let Err(e) = sink.apply_meta(rel_path, meta) {
            summary.failed += 1;
            observer.on(&Event::Failed {
                rel_path,
                error: &e,
            });
        }
    }
}

/// The read-only path behind `--dry-run` and `nodh diff`.
///
/// Runs the same planner the real path does, which is the only way the two can be
/// trusted to agree. Nothing is opened for writing, no run row is created, and
/// `.nodh/` is not touched — a dry run against an unplugged drive still works.
/// Counts one planned entry and says where the plan has got to.
///
/// A dry run is finished with an entry the moment it has decided about it, so `saw` and
/// `finished` are the same instant here. `bytes_done` stays at zero throughout while
/// `bytes_known` grows, which is the honest shape of "this is what a real run would have
/// to write".
fn note_planned(observer: &mut dyn Observer, tally: &Tally, action: Action, entry: &Entry) {
    tally.saw(action, entry);
    tally.finished();
    observer.on(&Event::Progress(&tally.snapshot(false)));
}

fn plan_only(setup: &Setup<'_>, observer: &mut dyn Observer, summary: &mut Summary) -> Result<()> {
    let Setup {
        conn,
        detail,
        cfg,
        source,
        opts,
        tally,
        ..
    } = *setup;

    // Asking a bucket about each row would be one request per file. Its listing has already
    // named every file that is there, so the walk itself is the answer.
    let mut listed = (detail.src.kind == LocationKind::S3).then(HashSet::new);
    for walked in source.walk(&detail.src.path, cfg) {
        let entry = match walked {
            Ok(entry) => entry,
            Err(e) => {
                summary.failed += 1;
                summary.listing_cut_short = detail.src.kind == LocationKind::S3;
                observer.on(&Event::Failed {
                    rel_path: Path::new(""),
                    error: &e,
                });
                continue;
            }
        };
        if let Some(listed) = &mut listed {
            listed.insert(entry.rel_path.clone());
        }

        if matches!(
            entry.kind,
            EntryKind::Fifo | EntryKind::Socket | EntryKind::Device
        ) {
            summary.special += 1;
            observer.on(&Event::Entry {
                action: Action::Skip,
                entry: &entry,
            });
            note_planned(observer, tally, Action::Skip, &entry);
            continue;
        }

        let previous = files::get_by_rel_path(conn, detail.id, &entry.rel_path)?;
        let action = plan::decide(&entry, previous.as_ref(), &opts.diff);
        observer.on(&Event::Entry {
            action,
            entry: &entry,
        });
        note_planned(observer, tally, action, &entry);

        match action {
            Action::Skip => summary.skipped += 1,
            Action::MetaOnly => summary.meta_only += 1,
            _ if entry.kind == EntryKind::Dir => summary.dirs += 1,
            _ if entry.kind == EntryKind::Symlink => summary.symlinks += 1,
            _ => {
                summary.files_copied += 1;
                summary.bytes_copied += entry.meta.size;
            }
        }
    }

    // Which rows the real run would sweep. Determined the same way the sweep does —
    // "would this run have walked it?" — rather than by asking whether the file is on
    // disk, so an excluded path reports the same either way.
    if summary.listing_cut_short {
        return Ok(());
    }
    let mut gone = Vec::new();
    files::for_each(conn, detail.id, &mut |row| {
        if row.state == FileState::DeletedFromSource {
            return;
        }
        let excluded = row.rel_path.ancestors().any(|a| cfg.is_excluded(a));
        let missing = match &listed {
            Some(listed) => !listed.contains(&row.rel_path),
            None => detail
                .src
                .path
                .join(&row.rel_path)
                .symlink_metadata()
                .is_err(),
        };
        if excluded || missing {
            gone.push(row.rel_path);
        }
    })?;

    for rel_path in gone {
        summary.deleted += 1;
        observer.on(&Event::Deleted {
            rel_path: &rel_path,
        });
    }

    Ok(())
}

/// Closes out runs left marked `running` by a process that died.
///
/// A row still open when the next run starts is the only record that a process was
/// killed — nothing else writes one. Recovering the partial work it left behind is M2;
/// M1 says so and moves on rather than pretending the run is still in flight.
fn reclaim_stale_runs(conn: &Connection, flow_id: i64, observer: &mut dyn Observer) -> Result<()> {
    for stale in crate::stale_runs::reclaim(conn, flow_id)? {
        observer.on(&Event::Warn(&format!(
            "a previous run started at {} never finished; marking it interrupted",
            stale.started_at
        )));
    }
    Ok(())
}
