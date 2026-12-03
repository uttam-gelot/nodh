//! The copier pool: worker threads that do the byte-moving half of a copy, so their
//! `fsync`s overlap instead of serializing one file behind the last.
//!
//! Everything that touches the index stays on the run thread — see `mod.rs`'s
//! `execute`, the only place that ever holds a `Batch`. A worker only ever reads the
//! source, writes the destination, and reports back over a channel; it does not open
//! the catalog, does not know about `Observer`, and does not decide what a file's
//! `Action` is — that diff still happens on the run thread, before a job reaches here.

use super::copy::{self, Copied, Resume};
use super::event::Tally;
use crossbeam_channel::{Receiver, Sender};
use nodh_core::meta::Entry;
use nodh_core::settings::Durability;
use nodh_core::traits::{Sink, Source};
use nodh_core::{Cancel, Result};
use std::path::{Path, PathBuf};

/// A partial copy to resume, owned rather than borrowed from the index row that
/// produced it. [`copy::Resume`] borrows a `&str`, which is fine for the synchronous
/// path but cannot outlive the per-entry locals a walk iteration owns — a job headed
/// for a worker thread has to carry its own copy.
pub struct OwnedResume {
    pub staged_name: String,
    pub bytes_done: u64,
}

/// A file whose bytes need to move, handed from the walk to a worker.
///
/// Owns everything [`copy::Job`] would otherwise borrow from the walk's per-entry
/// locals, for the same reason [`OwnedResume`] does: those locals don't live past the
/// walk moving on to its next entry, and a dispatched job has to outlive that.
pub struct PendingCopy {
    pub entry: Entry,
    pub resume: Option<OwnedResume>,
    /// The already-published `(path, id)` sharing this entry's inode, captured at
    /// dispatch time — the same value the pre-pool code computed inline right before
    /// copying. Carried through so whichever thread eventually records this file's
    /// outcome can still set `hardlink_of`/`hardlink_path` from it.
    pub first: Option<(PathBuf, i64)>,
    pub checkpoint_bytes: u64,
    pub clone_files: bool,
    /// The run's effective mode, which decides whether [`copy::publish`] waits.
    pub durability: Durability,
}

/// What a worker reports back for one [`PendingCopy`].
pub struct JobResult {
    pub worker_id: usize,
    pub entry: Entry,
    pub first: Option<(PathBuf, i64)>,
    pub outcome: Result<Copied>,
}

/// A durable checkpoint a worker needs recorded, relayed to the run thread rather than
/// written directly — there is exactly one index writer, and a worker thread is not it.
///
/// The worker blocks on `reply` for the same reason the single-threaded code's checkpoint
/// closure ran the index write inline before reading more bytes: a checkpoint failure has
/// to abort the copy exactly as it did before the pool existed, and cancellation noticed
/// at a checkpoint (an operator's second Ctrl-C) has to take effect at *that* checkpoint,
/// not some number of buffers later once the run thread eventually gets around to it.
pub struct CheckpointMsg {
    pub entry: Entry,
    pub slot: String,
    pub bytes: u64,
    /// Where the run thread sends back the result of recording this checkpoint. A fresh
    /// one-shot channel per checkpoint, not a shared one — checkpoints are rare enough
    /// (every 64 MiB in a real run) that the allocation is free next to the `fsync` that
    /// produced this one.
    pub reply: Sender<Result<()>>,
}

/// Runs one worker: pull a job, copy it, report back. Returns once `jobs` disconnects,
/// which happens when the run thread has sent its last job and dropped its sender.
///
/// `results` and `checkpoints` (the channel, not the one-shot reply inside each
/// [`CheckpointMsg`]) are unbounded on purpose. A worker that blocked sending either
/// would be waiting on the run thread, and the run thread's own send to `jobs` is what
/// provides backpressure — a worker that could also block the other direction is a
/// pipeline that can deadlock with itself. A checkpoint's *reply* blocks by design (see
/// [`CheckpointMsg`]), which is exactly why the run thread's own send to `jobs` must
/// never be a plain blocking send either — see `execute`'s dispatch loop in `mod.rs`.
///
/// With `waits`, the worker stages each file and hands it to a [`publisher`], which
/// waits for the drive and renames it, while the worker starts the next file.
#[allow(clippy::too_many_arguments)]
pub fn worker(
    worker_id: usize,
    source: &dyn Source,
    sink: &dyn Sink,
    src_root: &Path,
    cancel: &Cancel,
    tally: &Tally,
    jobs: &Receiver<PendingCopy>,
    results: &Sender<JobResult>,
    checkpoints: &Sender<CheckpointMsg>,
    waits: Option<&Sender<ToPublish>>,
) {
    for pending in jobs {
        let done = copy_one(
            source,
            sink,
            src_root,
            cancel,
            worker_id,
            tally,
            checkpoints,
            &pending,
            waits.is_some(),
        );
        match (done, waits) {
            (Ok(Done::Staged(staged)), Some(tx)) => {
                // Blocks while the queue is full: that caps how many staged files are
                // open at once. Safe, because a publisher never waits on this thread or
                // on the run thread.
                if let Err(e) = tx.send(ToPublish {
                    worker_id,
                    pending,
                    staged,
                }) {
                    // Every publisher is gone, which only a panic causes. Publish here
                    // instead, so the file still gets its one result.
                    let ToPublish {
                        pending, staged, ..
                    } = e.into_inner();
                    publish(
                        source, sink, src_root, cancel, results, worker_id, pending, staged,
                    );
                }
            }
            (Ok(Done::Staged(staged)), None) => {
                publish(
                    source, sink, src_root, cancel, results, worker_id, pending, staged,
                );
            }
            (Ok(Done::Copied(copied)), _) => send_result(results, worker_id, pending, Ok(copied)),
            (Err(e), _) => send_result(results, worker_id, pending, Err(e)),
        }
    }
}

/// A staged file a copy worker hands to a [`publisher`]: still open, not yet durable.
pub struct ToPublish {
    worker_id: usize,
    pending: PendingCopy,
    staged: copy::StagedCopy,
}

/// Runs one publisher. For each staged file, in the order received: wait until its
/// bytes are durable, rename it into place, report the result. Returns once every copy
/// worker has exited and the queue is empty.
///
/// It never blocks on the run thread or on a copy worker: `results` is unbounded. So a
/// copy worker blocked on a full `queue` always gets room again.
pub fn publisher(
    source: &dyn Source,
    sink: &dyn Sink,
    src_root: &Path,
    cancel: &Cancel,
    queue: &Receiver<ToPublish>,
    results: &Sender<JobResult>,
) {
    for ToPublish {
        worker_id,
        pending,
        staged,
    } in queue
    {
        publish(
            source, sink, src_root, cancel, results, worker_id, pending, staged,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn publish(
    source: &dyn Source,
    sink: &dyn Sink,
    src_root: &Path,
    cancel: &Cancel,
    results: &Sender<JobResult>,
    worker_id: usize,
    pending: PendingCopy,
    staged: copy::StagedCopy,
) {
    let outcome = copy::publish(&job_for(source, sink, src_root, cancel, &pending), staged);
    send_result(results, worker_id, pending, outcome);
}

fn send_result(
    results: &Sender<JobResult>,
    worker_id: usize,
    pending: PendingCopy,
    outcome: Result<Copied>,
) {
    // `.ok()`: a disconnected `results` channel means the run thread is gone —
    // panicked, or the enclosing `thread::scope` is already unwinding — and there is
    // nothing left that would read a result anyway.
    results
        .send(JobResult {
            worker_id,
            entry: pending.entry,
            first: pending.first,
            outcome,
        })
        .ok();
}

/// What [`copy_one`] produced: a published copy, or a staged one to publish later.
enum Done {
    Copied(Copied),
    Staged(copy::StagedCopy),
}

fn job_for<'a>(
    source: &'a dyn Source,
    sink: &'a dyn Sink,
    src_root: &'a Path,
    cancel: &'a Cancel,
    pending: &'a PendingCopy,
) -> copy::Job<'a> {
    copy::Job {
        source,
        sink,
        src_root,
        entry: &pending.entry,
        cancel,
        resume: pending.resume.as_ref().map(|r| Resume {
            staged_name: &r.staged_name,
            bytes_done: r.bytes_done,
        }),
        checkpoint_bytes: pending.checkpoint_bytes,
        durability: pending.durability,
    }
}

/// The actual copy, for one job.
#[allow(clippy::too_many_arguments)]
fn copy_one(
    source: &dyn Source,
    sink: &dyn Sink,
    src_root: &Path,
    cancel: &Cancel,
    worker_id: usize,
    tally: &Tally,
    checkpoints: &Sender<CheckpointMsg>,
    pending: &PendingCopy,
    stage_only: bool,
) -> Result<Done> {
    let job = job_for(source, sink, src_root, cancel, pending);

    // The fast path first, and `None` is the ordinary answer: it only fires when the
    // destination sits on the same volume as the source, which a backup onto an
    // external drive never does.
    let cloned = if pending.clone_files {
        copy::clone_file(&job)?
    } else {
        None
    };
    if let Some(copied) = cloned {
        return Ok(Done::Copied(copied));
    }

    let mut checkpoint = |slot: &str, bytes: u64| {
        tally.staged(worker_id, bytes);
        let (reply, reply_rx) = crossbeam_channel::bounded(1);
        if checkpoints
            .send(CheckpointMsg {
                entry: pending.entry.clone(),
                slot: slot.to_owned(),
                bytes,
                reply,
            })
            .is_err()
        {
            // The run thread is gone — nothing left to record for or abort on
            // behalf of. Best-effort: let the copy continue rather than fail it for
            // a reason that has nothing to do with the copy itself.
            return Ok(());
        }
        // A disconnected reply (the run thread dropped `msg` without answering,
        // which only happens on its own fatal error) is the same best-effort case.
        reply_rx.recv().unwrap_or(Ok(()))
    };
    if stage_only {
        copy::stage_file(&job, &mut checkpoint).map(Done::Staged)
    } else {
        copy::copy_file(&job, &mut checkpoint).map(Done::Copied)
    }
}
