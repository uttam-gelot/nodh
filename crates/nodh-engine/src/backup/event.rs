//! What a run says about itself, and who it says it to.
//!
//! One enum and one method. `nodh-engine` does not log, does not print and does not know
//! what a terminal is; everything a run has to say goes through [`Observer::on`], and
//! the CLI's `key=value` lines, `nodh diff`'s table, the `--json` event stream and a future
//! GUI are all consumers of the same sequence rather than four code paths that drift.
//!
//! # Why one enum rather than eight named methods
//!
//! The earlier shape was a trait with a defaulted method per thing that could happen. It
//! worked while there was one consumer, and it made a *stream* impossible: there was no
//! value to write down, forward, or replay — only a call. `--json` needs a value, and so
//! does the parallel pipeline, whose worker threads have to hand what they saw to the one
//! thread that is allowed to write it.
//!
//! # The version promise
//!
//! [`Event`] is `#[non_exhaustive]`, which makes the additive-only promise the wire format
//! makes (`"v":1`) hold in the type system too: a consumer must already have a `_` arm, so
//! adding a variant is not a breaking change. Renaming or removing one is, and that is
//! what a `v` of 2 would be for.

use super::plan::Action;
use super::{Summary, reconcile};
use nodh_core::NodhError;
use nodh_core::meta::Entry;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// One thing that happened during a run.
///
/// Borrowing rather than owning: a run emits one of these per entry across four hundred
/// thousand entries, and a consumer that only wants to count them should not pay for a
/// path allocation each time.
#[derive(Debug)]
#[non_exhaustive]
pub enum Event<'a> {
    /// The flow resolved and the run is about to start.
    RunStart {
        /// The flow's name.
        flow: &'a str,
        /// The destination root it will write to.
        destination: &'a Path,
        /// Whether anything will actually be written.
        dry_run: bool,
    },
    /// A decision was made about one entry.
    Entry {
        /// What the diff decided.
        action: Action,
        /// The entry it decided about.
        entry: &'a Entry,
    },
    /// Where the run has got to.
    ///
    /// Emitted after every entry and at every checkpoint, which is more often than any
    /// terminal should redraw. Throttling is the consumer's decision, deliberately: a
    /// progress bar wants ten a second and a log wants none, and the engine cannot know
    /// which it is talking to.
    Progress(&'a Progress),
    /// A large file's copy reached `bytes_done`, and that is now durable and recorded.
    ///
    /// The only signal that arrives *during* a single entry rather than between entries,
    /// which is what a bar over a 40 GB file needs.
    Checkpoint {
        /// The file being copied, relative to the source root.
        rel_path: &'a Path,
        /// How many of its bytes are durable at the destination.
        bytes_done: u64,
    },
    /// An entry could not be copied. The run continues.
    Failed {
        /// The entry that failed. Empty when the failure was a directory read with no
        /// path to attribute it to.
        rel_path: &'a Path,
        /// Why.
        error: &'a NodhError,
    },
    /// A tracked path is no longer at the source.
    Deleted {
        /// The path, relative to the source root.
        rel_path: &'a Path,
    },
    /// The stop request was noticed and the run is winding down.
    ///
    /// Reported the moment it is seen rather than at the end, because the wind-down can
    /// take as long as the file in flight — and a terminal that shows nothing after a
    /// Ctrl-C looks like a tool that ignored it.
    Stopping,
    /// A copy of the index was left on the destination, holding `rows` rows.
    Snapshot {
        /// How many rows it holds.
        rows: u64,
    },
    /// What the catalog and the drive turned out to disagree about, before the walk.
    Reconciled(&'a reconcile::Decision),
    /// Something worth saying that is not about a specific entry.
    Warn(&'a str),
    /// The run is over, however it ended.
    ///
    /// Emitted on the failure path too, which is the reason it carries the summary: a run
    /// that died on its four hundred thousandth file still copied 399,999, and a consumer
    /// that only learns about the error learns nothing about them.
    RunEnd {
        /// What the run did.
        summary: &'a Summary,
    },
}

/// Told what a run is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long: this is called on the copy path.
    fn on(&mut self, event: &Event<'_>);
}

/// The five numbers a progress display needs, kept separate on purpose.
///
/// Every backup progress bar lies, because the tool invents a percentage before it knows
/// the denominator. These are the components; whether they add up to something honest to
/// show is the consumer's decision, and `total_known` is how it can tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Entries the run has finished with, whatever it decided about them.
    pub files_done: u64,
    /// Entries the run has discovered. Equal to `files_done` while the walk discovers
    /// and acts in the same step; the parallel pipeline is what makes them diverge.
    pub files_known: u64,
    /// Bytes durable at the destination, including the checkpointed prefix of the file
    /// in flight.
    pub bytes_done: u64,
    /// Bytes the run has discovered it needs to copy. Counts only entries the diff said
    /// need their bytes read, so a run that skips everything reports zero rather than the
    /// size of the source.
    pub bytes_known: u64,
    /// Whether discovery has finished. **While this is false, `bytes_known` is a floor
    /// and not a total**, and a percentage computed from it will move backwards.
    pub total_known: bool,
}

/// The live counters behind [`Progress`].
///
/// Atomics rather than `Cell`, and shared by reference rather than owned: M3's pipeline
/// has several copy threads feeding one of these, and the alternative is discovering at
/// that point that every counter is behind a `&mut` held by the walk. `Relaxed` throughout
/// — these are advisory numbers for a display, and no other memory is published through
/// them.
#[derive(Debug)]
pub struct Tally {
    files_done: AtomicU64,
    files_known: AtomicU64,
    /// Bytes of files that finished copying.
    committed: AtomicU64,
    /// The durable prefix of each worker's file in flight, from its last checkpoint, one
    /// slot per copier thread. Added to `committed` only for display. A single shared
    /// counter was correct only with one file in flight at a time; W copier threads
    /// checkpointing independently would otherwise overwrite each other's progress rather
    /// than summing it — indexed by worker id instead, so each worker owns its own slot
    /// and never touches another's.
    in_flight: Vec<AtomicU64>,
    bytes_known: AtomicU64,
}

impl Tally {
    /// Starts a tally sized for `writers` concurrent copier threads.
    ///
    /// `writers` is at least 1 even on a dry run, which never calls [`Tally::staged`] or
    /// [`Tally::copied`] at all — sizing for zero would just be a trap for a future
    /// caller that does.
    #[must_use]
    pub fn new(writers: usize) -> Self {
        Self {
            files_done: AtomicU64::new(0),
            files_known: AtomicU64::new(0),
            committed: AtomicU64::new(0),
            in_flight: (0..writers.max(1)).map(|_| AtomicU64::new(0)).collect(),
            bytes_known: AtomicU64::new(0),
        }
    }

    /// Records what the diff decided about one entry.
    pub fn saw(&self, action: Action, entry: &Entry) {
        self.files_known.fetch_add(1, Ordering::Relaxed);
        if action.needs_bytes() && entry.kind == nodh_core::meta::EntryKind::File {
            self.bytes_known
                .fetch_add(entry.meta.size, Ordering::Relaxed);
        }
    }

    /// Records a checkpoint: `bytes` of the file worker `worker_id` has in flight are
    /// durable.
    pub fn staged(&self, worker_id: usize, bytes: u64) {
        self.in_flight[worker_id].store(bytes, Ordering::Relaxed);
    }

    /// Records that worker `worker_id`'s file finished copying, having published `bytes`.
    pub fn copied(&self, worker_id: usize, bytes: u64) {
        self.committed.fetch_add(bytes, Ordering::Relaxed);
        self.in_flight[worker_id].store(0, Ordering::Relaxed);
    }

    /// Clears worker `worker_id`'s in-flight display without crediting any committed
    /// bytes — the failure/cancel path, when a copy that had already checkpointed some
    /// bytes does not go on to finish. Without this, a copy that dies after its first
    /// checkpoint would leave that worker's slot showing bytes that were never published.
    pub fn abandoned(&self, worker_id: usize) {
        self.in_flight[worker_id].store(0, Ordering::Relaxed);
    }

    /// Records that the run is done with one entry, whatever it decided.
    ///
    /// Does not touch any worker's in-flight slot: [`Tally::copied`] and
    /// [`Tally::abandoned`] already clear it, for the only kind of entry that ever sets
    /// one, before this is called.
    pub fn finished(&self) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
    }

    /// Reads the counters out as one consistent-enough picture.
    ///
    /// Not a snapshot in the transactional sense: several relaxed loads can land either
    /// side of a concurrent update, so `files_done` may briefly exceed `files_known` by
    /// one. That is the right trade for a progress display, and the reason nothing but a
    /// display should read these.
    #[must_use]
    pub fn snapshot(&self, total_known: bool) -> Progress {
        let in_flight: u64 = self
            .in_flight
            .iter()
            .map(|slot| slot.load(Ordering::Relaxed))
            .sum();
        Progress {
            files_done: self.files_done.load(Ordering::Relaxed),
            files_known: self.files_known.load(Ordering::Relaxed),
            bytes_done: self.committed.load(Ordering::Relaxed) + in_flight,
            bytes_known: self.bytes_known.load(Ordering::Relaxed),
            total_known,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodh_core::meta::{EntryKind, Meta};
    use std::path::PathBuf;

    fn entry(kind: EntryKind, size: u64) -> Entry {
        Entry {
            rel_path: PathBuf::from("a/b"),
            kind,
            meta: Meta {
                size,
                mtime_ns: 0,
                ctime_ns: 0,
                btime_ns: None,
                atime_ns: 0,
                mode: 0o100_644,
                uid: 0,
                gid: 0,
                flags: 0,
                dev: 1,
                ino: 1,
                nlink: 1,
                xattrs: Vec::new(),
                acl: None,
                win_attrs: None,
            },
            link_target: None,
        }
    }

    #[test]
    fn a_skipped_file_adds_nothing_to_the_bytes_to_copy() {
        // The whole point of `bytes_known`: a nightly run over a million unchanged files
        // has nothing to copy, and a bar that shows the size of the source would say
        // otherwise.
        let tally = Tally::new(1);
        tally.saw(Action::Skip, &entry(EntryKind::File, 5_000));
        tally.saw(Action::New, &entry(EntryKind::File, 300));

        let progress = tally.snapshot(false);
        assert_eq!(progress.files_known, 2);
        assert_eq!(progress.bytes_known, 300);
    }

    #[test]
    fn a_directorys_size_is_not_bytes_to_copy() {
        // `st_size` on a directory is the size of its own record, which is not something
        // this run is going to write.
        let tally = Tally::new(1);
        tally.saw(Action::New, &entry(EntryKind::Dir, 4_096));
        assert_eq!(tally.snapshot(false).bytes_known, 0);
    }

    #[test]
    fn a_checkpoint_shows_up_before_the_file_finishes() {
        let tally = Tally::new(1);
        tally.saw(Action::New, &entry(EntryKind::File, 1_000));
        tally.staged(0, 400);
        assert_eq!(tally.snapshot(false).bytes_done, 400);

        tally.copied(0, 1_000);
        tally.finished();
        let progress = tally.snapshot(true);
        assert_eq!(
            progress.bytes_done, 1_000,
            "the prefix must not count twice"
        );
        assert_eq!(progress.files_done, 1);
        assert!(progress.total_known);
    }

    #[test]
    fn a_file_that_failed_past_a_checkpoint_does_not_inflate_the_next_one() {
        let tally = Tally::new(1);
        tally.staged(0, 700);
        // No `copied`: the copy failed. `abandoned` is the failure path's job now that
        // `finished` no longer resets every worker's slot on every entry.
        tally.abandoned(0);
        tally.finished();
        assert_eq!(tally.snapshot(false).bytes_done, 0);
    }

    #[test]
    fn each_workers_in_flight_bytes_are_independent() {
        // The bug a single shared counter had: two workers checkpointing at once would
        // have one overwrite the other's progress instead of the display summing both.
        let tally = Tally::new(2);
        tally.staged(0, 1_000);
        tally.staged(1, 2_000);
        assert_eq!(tally.snapshot(false).bytes_done, 3_000);

        // Worker 0 finishes: its checkpointed bytes move from in-flight into committed,
        // so the total is unchanged — and worker 1's in-flight slot must be untouched,
        // which a single shared counter could not have guaranteed.
        tally.copied(0, 1_000);
        assert_eq!(tally.snapshot(false).bytes_done, 3_000);

        // Worker 1's copy fails without ever calling `copied`: its in-flight bytes must
        // disappear without crediting anything to committed.
        tally.abandoned(1);
        assert_eq!(tally.snapshot(false).bytes_done, 1_000);
    }
}
