//! `--delete-source` — remove a flow's source files once they're verified.
//!
//! Split into [`plan`] and [`execute`] rather than one call the way [`crate::verify::run`]
//! is. The operator has to see the full candidate list *before* anything is decided, and
//! answering a confirmation prompt can take any amount of time — holding the per-flow run
//! lock across that wait would block a concurrent `nodh verify`/`nodh backup` of the same flow
//! for no reason. So `plan` takes the lock only for the length of its scan and hands back
//! plain data; `execute` takes its own fresh lock afterward and re-checks every candidate
//! again before deleting it, which is what actually enforces "still verified, still
//! unchanged" — not the earlier scan, which may be stale by the time an answer comes back.

use crate::verify::{DestCheck, check_destination};
use crate::{backend, flows, host, runlock};
use nodh_core::meta::{EntryKind, FileState};
use nodh_core::{Cancel, Location, LocationKind, NodhError, Result, time};
use nodh_index::Connection;
use nodh_index::store::files::FileWrite;
use nodh_index::store::{Batch, files};
use nodh_os::{Current, Platform as _};
use std::path::{Path, PathBuf};

/// How a removed source file should be disposed of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Moved to the source volume's own Trash — recoverable.
    Trash,
    /// Unlinked outright.
    Permanent,
}

/// One file `plan` found eligible to delete, as of the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Path relative to the flow's source root.
    pub rel_path: PathBuf,
    /// Absolute path on the source filesystem.
    pub source_path: PathBuf,
    /// Size at the time of the scan, for the byte total shown before confirmation.
    pub size: u64,
}

/// A row `plan` considered but did not turn into a [`Candidate`], and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skipped {
    /// The source's size, mtime, ctime or inode no longer match what was recorded at
    /// copy time — something touched it since, so it is not safe to remove.
    Changed {
        /// Path relative to the flow's source root.
        rel_path: PathBuf,
    },
    /// Nothing exists at the source path any more.
    Gone {
        /// Path relative to the flow's source root.
        rel_path: PathBuf,
    },
    /// The destination copy is not there any more. Deleting the source would leave
    /// no copy at all.
    DestinationMissing {
        /// Path relative to the flow's source root.
        rel_path: PathBuf,
    },
    /// The destination copy no longer has the size that was verified, so it is not
    /// the copy that was verified.
    DestinationChanged {
        /// Path relative to the flow's source root.
        rel_path: PathBuf,
    },
}

/// Recorded on the row when `execute` finds the destination copy gone. The row turns
/// `Failed`, which the next backup retries.
const REASON_DEST_MISSING: &str = "delete-source: missing at destination";
/// Recorded on the row when `execute` finds the destination bytes changed.
const REASON_DEST_MISMATCH: &str = "delete-source: destination content hash mismatch";

/// What a scan for deletable files found.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// The flow that was scanned.
    pub flow: String,
    /// Files eligible to delete, as of the scan.
    pub candidates: Vec<Candidate>,
    /// Files considered but not eligible, and why.
    pub skipped: Vec<Skipped>,
}

impl Plan {
    /// Total bytes [`Plan::candidates`] would free, as of the scan.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.candidates.iter().map(|c| c.size).sum()
    }
}

/// Refuses a source whose files this module cannot remove.
///
/// Removal goes to the Trash or unlinks a path on this computer. A bucket has neither, and its
/// path is a bucket name that could match an unrelated local folder. Public so that a caller
/// can refuse before a long backup rather than after it.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `src` is a bucket.
pub fn require_supported(src: &Location) -> Result<()> {
    match src.kind {
        LocationKind::Local => Ok(()),
        LocationKind::S3 => Err(NodhError::Validation {
            message: format!(
                "\"{}\" is an S3 bucket. nodh cannot delete source files from a bucket. Nothing \
                 was deleted",
                src.name
            ),
        }),
    }
}

/// Scans `flow_name` for [`FileState::Verified`] rows whose `state_changed_at` is at
/// least `cutoff_days` old, and classifies each as still deletable or not, by
/// re-`stat`ing the source. Takes the run lock only for the scan itself — see the
/// module doc for why it is not held past this call.
///
/// A row with no recorded `state_changed_at` — one written before that column
/// existed — is never a candidate, the same NULL-safe gate [`crate::prune::plan`]
/// applies: there is nothing to compare the cutoff against, and treating an unknown
/// age as "old enough" would delete source files this build cannot actually vouch for.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// backup or verify of it is already running, or [`NodhError::Catalog`] if the index
/// cannot be read.
pub fn plan(
    conn: &Connection,
    flow_name: &str,
    cutoff_days: u32,
    ignore_inode: bool,
) -> Result<Plan> {
    let detail = flows::get(conn, flow_name)?;
    let source = require_supported(&detail.src).and_then(|()| backend::open_source(&detail.src))?;
    let sink = backend::open_sink_at(&detail.dst, &detail.flow.dest_prefix, &detail.flow.uuid)?;

    // No `observer` in scope here to warn on `LockGuard::Unsupported` — `plan` is a
    // read-only scan (see the module doc for why the lock is only held for that), so
    // proceeding unlocked without surfacing it is an acceptable, minimal-scope choice.
    let _lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;

    let now = time::now_secs();
    let cutoff_secs = u64::from(cutoff_days) * 86_400;

    let mut rows = Vec::new();
    files::for_each(conn, detail.id, &mut |row| {
        // Only `File` rows ever reach `Verified` — `verify::run` excludes directories
        // and symlinks from eligibility the same way, so there is nothing else to filter.
        if row.kind != EntryKind::File || row.state != FileState::Verified {
            return;
        }
        let Some(changed_at) = row
            .state_changed_at
            .as_deref()
            .and_then(time::parse_rfc3339)
        else {
            return;
        };
        if now.saturating_sub(changed_at) < cutoff_secs {
            return;
        }
        rows.push(row);
    })?;

    let mut candidates = Vec::new();
    let mut skipped = Vec::new();
    for row in rows {
        let source_path = detail.src.path.join(&row.rel_path);
        match source.read_meta(&source_path) {
            Ok(current) if current.differs_from(&row.meta, ignore_inode) => {
                skipped.push(Skipped::Changed {
                    rel_path: row.rel_path,
                });
            }
            // The cheap half of the destination gate: the copy exists and has the
            // verified size. `execute` re-hashes it before each removal.
            Ok(current) => match sink.stat(&row.rel_path)? {
                None => skipped.push(Skipped::DestinationMissing {
                    rel_path: row.rel_path,
                }),
                Some(dest) if dest.size != row.meta.size => {
                    skipped.push(Skipped::DestinationChanged {
                        rel_path: row.rel_path,
                    });
                }
                Some(_) => candidates.push(Candidate {
                    rel_path: row.rel_path,
                    size: current.size,
                    source_path,
                }),
            },
            Err(NodhError::Source { source: io_err, .. })
                if io_err.kind() == std::io::ErrorKind::NotFound =>
            {
                skipped.push(Skipped::Gone {
                    rel_path: row.rel_path,
                });
            }
            Err(e) => return Err(e),
        }
    }

    Ok(Plan {
        flow: detail.flow.name,
        candidates,
        skipped,
    })
}

/// How a delete pass should behave.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Whether to trash or permanently unlink each candidate.
    pub mode: Mode,
}

/// What a delete pass did.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// The flow that was acted on.
    pub flow: String,
    /// Files actually removed from the source.
    pub deleted: u64,
    /// Bytes freed by [`Summary::deleted`].
    pub bytes_freed: u64,
    /// Candidates no longer eligible when re-checked — changed, gone, or no longer
    /// `Verified` since `plan` ran.
    pub skipped_stale: u64,
    /// Candidates kept because their destination copy was missing or no longer matched
    /// its recorded hash when re-read just before removal. Each such row is now
    /// `Failed`, so the next backup copies it again.
    pub skipped_unsafe: u64,
    /// Candidates that were still eligible but could not actually be removed, e.g.
    /// permission denied.
    pub failed: u64,
    /// Whether the pass was stopped before it reached every candidate.
    pub interrupted: bool,
}

impl Summary {
    /// How many candidates were actually attempted (staleness is not an attempt).
    fn considered(&self) -> u64 {
        self.deleted + self.failed
    }

    /// The error a caller should report when some removals failed.
    ///
    /// Reuses [`NodhError::PartialRun`] — the shape (some failed, some attempted) is the
    /// same one a copy run and `nodh verify` already report for the same reason.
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

    /// The error a caller should report when the pass stopped before it finished.
    #[must_use]
    pub fn interruption(&self) -> Option<NodhError> {
        if !self.interrupted {
            return None;
        }
        Some(NodhError::Interrupted {
            files_copied: self.deleted,
            bytes_copied: self.bytes_freed,
        })
    }
}

/// One thing worth telling a caller about, as a delete pass happens.
pub enum Event<'a> {
    /// The pass is about to start on this many candidates.
    Started {
        /// The flow's name.
        flow: &'a str,
        /// How many candidates `execute` was given.
        candidates: usize,
    },
    /// A candidate was removed from the source.
    Deleted {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Bytes freed.
        bytes: u64,
    },
    /// A candidate was no longer eligible when re-checked.
    SkippedStale {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
    },
    /// A candidate was kept because its destination copy was missing or changed when
    /// re-read. The source is untouched.
    DestinationNotSafe {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Why, in plain language.
        reason: &'a str,
    },
    /// Something worth telling the user that isn't about one candidate — e.g. the
    /// destination's per-flow lock could not be taken (S3 provider doesn't support
    /// the conditional writes it depends on), so the pass proceeded unlocked.
    Warn(&'a str),
    /// A candidate was still eligible but could not be removed.
    Failed {
        /// The path, relative to the flow's source root.
        rel_path: &'a Path,
        /// Why, in plain language.
        reason: &'a str,
    },
    /// The pass is over, however it ended.
    Ended {
        /// What the pass did.
        summary: &'a Summary,
    },
}

/// Told what a delete pass is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long.
    fn on(&mut self, event: &Event<'_>);
}

/// Says that nothing keeps a second run away, when the provider cannot lock.
fn warn_if_unlocked(lock: &runlock::LockGuard, observer: &mut dyn Observer) {
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }
}

/// Re-validates and removes each of `candidates`, from a prior [`plan`] call.
///
/// Re-validation is what actually enforces the state and staleness gates: `candidates`
/// may have been sitting in front of an operator for any length of time, so each row is
/// re-read and each source path re-`stat`ed here, immediately before it is removed —
/// not trusted from the scan that produced the list.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// backup or verify of it is already running, or [`NodhError::Catalog`] if the index
/// cannot be written.
pub fn execute(
    conn: &Connection,
    flow_name: &str,
    candidates: &[Candidate],
    opts: Options,
    ignore_inode: bool,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;
    require_supported(&detail.src)?;
    let source = backend::open_source(&detail.src)?;
    let sink = backend::open_sink_at(&detail.dst, &detail.flow.dest_prefix, &detail.flow.uuid)?;

    // Same per-flow lock a backup or verify run takes, so none of the three can race
    // over the same rows or the same source tree.
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    warn_if_unlocked(&lock, observer);

    // Under the lock, so any row still `running` belongs to a process that died.
    crate::stale_runs::reclaim(conn, detail.id)?;

    let mut summary = Summary {
        flow: detail.flow.name.clone(),
        ..Summary::default()
    };
    observer.on(&Event::Started {
        flow: &detail.flow.name,
        candidates: candidates.len(),
    });

    let mut batch = Batch::new(conn);
    for candidate in candidates {
        if cancel.is_urgent() {
            summary.interrupted = true;
            break;
        }

        let still_eligible = files::get_by_rel_path(conn, detail.id, &candidate.rel_path)?
            .filter(|row| row.kind == EntryKind::File && row.state == FileState::Verified)
            .and_then(|row| {
                let unchanged = source
                    .read_meta(&candidate.source_path)
                    .is_ok_and(|current| !current.differs_from(&row.meta, ignore_inode));
                unchanged.then_some(row)
            });

        let Some(row) = still_eligible else {
            summary.skipped_stale += 1;
            observer.on(&Event::SkippedStale {
                rel_path: &candidate.rel_path,
            });
            continue;
        };

        match gate_destination(
            sink.as_ref(),
            &row,
            candidate,
            cancel,
            &mut batch,
            detail.id,
            &mut summary,
            observer,
        )? {
            Gate::Safe => {}
            Gate::Skip => continue,
            Gate::Stop => break,
        }

        let removed = match opts.mode {
            Mode::Trash => Current::move_to_trash(&candidate.source_path),
            Mode::Permanent => Current::remove_file(&candidate.source_path)
                .map_err(|e| NodhError::delete_source_io(&candidate.source_path, e)),
        };

        match removed {
            Ok(()) => {
                prune_empty_ancestors(&candidate.source_path, &detail.src.path);
                files::upsert(
                    batch.begin()?,
                    &FileWrite {
                        flow_id: detail.id,
                        rel_path: &candidate.rel_path,
                        kind: row.kind,
                        meta: &row.meta,
                        state: FileState::DeletedFromSource,
                        run_id: row.last_run_id,
                        link_target: row.link_target.as_deref(),
                        hardlink_of: row.hardlink_of,
                        meta_offloaded: row.meta_offloaded,
                        content_hash: None,
                        error: None,
                        bytes_done: 0,
                        staged_name: None,
                    },
                )?;
                batch.done()?;
                summary.deleted += 1;
                summary.bytes_freed += candidate.size;
                observer.on(&Event::Deleted {
                    rel_path: &candidate.rel_path,
                    bytes: candidate.size,
                });
            }
            Err(e) => {
                summary.failed += 1;
                let reason = e.user_message();
                observer.on(&Event::Failed {
                    rel_path: &candidate.rel_path,
                    reason: &reason,
                });
            }
        }
    }
    batch.flush()?;

    observer.on(&Event::Ended { summary: &summary });
    Ok(summary)
}

/// What [`gate_destination`] decided for one candidate.
enum Gate {
    /// The destination copy matches its hash. Removing the source is safe.
    Safe,
    /// Keep the source and move to the next candidate. Already counted and reported.
    Skip,
    /// An urgent cancel arrived. Stop the pass.
    Stop,
}

/// Re-reads the destination copy of `row` and decides whether its source may go.
///
/// The other copy is asked again now, not trusted from the `Verified` state, which only
/// says that a past verify matched. This is the last gate before the only remaining
/// local copy is removed. A missing or changed copy turns the row `Failed`, so the next
/// backup copies it again.
#[allow(clippy::too_many_arguments)]
fn gate_destination(
    sink: &dyn nodh_core::Sink,
    row: &nodh_index::FileRow,
    candidate: &Candidate,
    cancel: &Cancel,
    batch: &mut Batch<'_>,
    flow_id: i64,
    summary: &mut Summary,
    observer: &mut dyn Observer,
) -> Result<Gate> {
    match check_destination(sink, row, cancel) {
        Ok(DestCheck::Matches(_)) => Ok(Gate::Safe),
        Ok(bad) => {
            let reason = if bad == DestCheck::Missing {
                REASON_DEST_MISSING
            } else {
                REASON_DEST_MISMATCH
            };
            mark_failed(batch, flow_id, row, reason)?;
            summary.skipped_unsafe += 1;
            observer.on(&Event::DestinationNotSafe {
                rel_path: &candidate.rel_path,
                reason,
            });
            Ok(Gate::Skip)
        }
        Err(NodhError::Interrupted { .. }) => {
            summary.interrupted = true;
            Ok(Gate::Stop)
        }
        Err(e) => {
            summary.failed += 1;
            let reason = e.user_message();
            observer.on(&Event::Failed {
                rel_path: &candidate.rel_path,
                reason: &reason,
            });
            Ok(Gate::Skip)
        }
    }
}

/// Marks `row` `Failed` with `reason`, keeping its hash and run, so the next backup
/// retries it — the same state `nodh verify` gives a missing or mismatched copy.
fn mark_failed(
    batch: &mut Batch<'_>,
    flow_id: i64,
    row: &nodh_index::FileRow,
    reason: &str,
) -> Result<()> {
    files::upsert(
        batch.begin()?,
        &FileWrite {
            flow_id,
            rel_path: &row.rel_path,
            kind: row.kind,
            meta: &row.meta,
            state: FileState::Failed,
            run_id: row.last_run_id,
            link_target: row.link_target.as_deref(),
            hardlink_of: row.hardlink_of,
            meta_offloaded: row.meta_offloaded,
            content_hash: None,
            error: Some(reason),
            bytes_done: 0,
            staged_name: None,
        },
    )?;
    batch.done()?;
    Ok(())
}

/// Removes `removed_path`'s parent directory, and each ancestor above it in turn, as
/// long as each one is now empty — stopping at `root` (a flow's source root, never
/// removed itself) or at the first ancestor that still has something in it.
///
/// Best-effort: a `read_dir`/`remove_dir` failure (permissions, a race with something
/// else writing into the directory) just stops the walk early rather than failing the
/// delete pass — the file itself is already gone, which is the part that matters.
fn prune_empty_ancestors(removed_path: &Path, root: &Path) {
    let mut dir = removed_path.parent();
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) {
            break;
        }
        match std::fs::read_dir(d) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    break;
                }
            }
            Err(_) => break,
        }
        if std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{self, AddRequest, FlowDetail};
    use crate::locations::tests::{TempDir, db, request};
    use nodh_core::meta::Meta;
    use std::fs;

    struct NullObserver;
    impl Observer for NullObserver {
        fn on(&mut self, _event: &Event<'_>) {}
    }

    struct Fixture {
        _dir: TempDir,
        conn: Connection,
        detail: FlowDetail,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let dir = TempDir::new(tag);
            let conn = db();
            let src = dir.sub("src");
            let dst = dir.sub("dst");
            crate::locations::add(&conn, &request(&src, Some(&format!("{tag}-src")))).unwrap();
            crate::locations::add(&conn, &request(&dst, Some(&format!("{tag}-dst")))).unwrap();

            let detail = flows::add(
                &conn,
                &AddRequest {
                    from: format!("{tag}-src"),
                    to: format!("{tag}-dst"),
                    name: Some(format!("{tag}-flow")),
                    prefix: None,
                    excludes: Vec::new(),
                },
            )
            .unwrap();

            Self {
                _dir: dir,
                conn,
                detail,
            }
        }

        fn source_path(&self, rel: &str) -> PathBuf {
            self.detail.src.path.join(rel)
        }

        /// Writes `body` at both ends and records a `Verified` row, exactly as it would
        /// read after a real `nodh backup` followed by a real `nodh verify`. The row's meta
        /// is read back from the real file rather than fabricated, since `plan`/`execute`
        /// compare against it.
        fn seed_verified(&self, rel: &str, body: &[u8]) -> Meta {
            let src_path = self.source_path(rel);
            if let Some(parent) = src_path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&src_path, body).unwrap();
            let meta = nodh_fs_local::read_meta(&src_path).unwrap();

            let dst_path = self.detail.dest_root().join(rel);
            if let Some(parent) = dst_path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&dst_path, body).unwrap();

            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta,
                    state: FileState::Verified,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: Some(blake3::hash(body).as_bytes()),
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();

            meta
        }

        fn seed_copied(&self, rel: &str, body: &[u8]) {
            let meta = self.seed_verified(rel, body);
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta,
                    state: FileState::Copied,
                    run_id: Some(1),
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: Some(blake3::hash(body).as_bytes()),
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();
        }

        fn set_state(&self, rel: &str, state: FileState) {
            let row = self.row(rel).unwrap_or_else(|| panic!("no row for {rel}"));
            files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: row.kind,
                    meta: &row.meta,
                    state,
                    run_id: row.last_run_id,
                    link_target: row.link_target.as_deref(),
                    hardlink_of: row.hardlink_of,
                    meta_offloaded: row.meta_offloaded,
                    content_hash: None,
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();
        }

        fn row(&self, rel: &str) -> Option<nodh_index::FileRow> {
            files::get_by_rel_path(&self.conn, self.detail.id, Path::new(rel)).unwrap()
        }

        /// Backdates `rel`'s `state_changed_at` by `age_days`, so cutoff tests can
        /// simulate a row that became `Verified` a while ago without waiting.
        fn age_row(&self, rel: &str, age_days: u32) {
            let id = self
                .row(rel)
                .unwrap_or_else(|| panic!("no row for {rel}"))
                .id;
            let changed_at =
                time::format_rfc3339(time::now_secs().saturating_sub(u64::from(age_days) * 86_400));
            self.conn
                .execute(
                    "UPDATE files SET state_changed_at = ?2 WHERE id = ?1",
                    rusqlite::params![id, changed_at],
                )
                .unwrap();
        }

        fn plan(&self) -> Plan {
            self.plan_after_days(0)
        }

        fn plan_after_days(&self, cutoff_days: u32) -> Plan {
            plan(&self.conn, &self.detail.flow.name, cutoff_days, false).unwrap()
        }

        fn dest_path(&self, rel: &str) -> PathBuf {
            self.detail.dest_root().join(rel)
        }

        fn execute(&self, candidates: &[Candidate], mode: Mode) -> Summary {
            let cancel = Cancel::new();
            execute(
                &self.conn,
                &self.detail.flow.name,
                candidates,
                Options { mode },
                false,
                &cancel,
                &mut NullObserver,
            )
            .unwrap()
        }
    }

    #[test]
    fn an_untouched_verified_file_is_deleted() {
        let fx = Fixture::new("basic");
        fx.seed_verified("a.txt", b"hello");

        let plan = fx.plan();
        assert_eq!(plan.candidates.len(), 1);
        assert!(plan.skipped.is_empty());

        let summary = fx.execute(&plan.candidates, Mode::Permanent);
        assert_eq!(summary.deleted, 1);
        assert_eq!(summary.bytes_freed, 5);
        assert!(!fx.source_path("a.txt").exists());
        assert_eq!(fx.row("a.txt").unwrap().state, FileState::DeletedFromSource);
    }

    #[test]
    fn a_copied_but_unverified_row_is_never_a_candidate() {
        let fx = Fixture::new("unverified");
        fx.seed_copied("a.txt", b"hello");

        let plan = fx.plan();
        assert!(plan.candidates.is_empty());
        assert!(plan.skipped.is_empty());
        assert!(fx.source_path("a.txt").exists());
    }

    #[test]
    fn a_source_changed_since_verify_is_skipped_not_deleted() {
        let fx = Fixture::new("changed");
        fx.seed_verified("a.txt", b"hello");
        fs::write(fx.source_path("a.txt"), b"tampered!!").unwrap();

        let plan = fx.plan();
        assert!(plan.candidates.is_empty());
        assert_eq!(
            plan.skipped,
            vec![Skipped::Changed {
                rel_path: PathBuf::from("a.txt")
            }]
        );
        assert_eq!(fx.row("a.txt").unwrap().state, FileState::Verified);
    }

    #[test]
    fn a_source_already_gone_is_skipped_not_an_error() {
        let fx = Fixture::new("gone");
        fx.seed_verified("a.txt", b"hello");
        fs::remove_file(fx.source_path("a.txt")).unwrap();

        let plan = fx.plan();
        assert!(plan.candidates.is_empty());
        assert_eq!(
            plan.skipped,
            vec![Skipped::Gone {
                rel_path: PathBuf::from("a.txt")
            }]
        );
    }

    #[test]
    fn a_verified_file_past_the_cutoff_is_a_candidate() {
        let fx = Fixture::new("aged");
        fx.seed_verified("a.txt", b"hello");
        fx.age_row("a.txt", 10);

        let plan = fx.plan_after_days(7);
        assert_eq!(plan.candidates.len(), 1);
    }

    #[test]
    fn a_verified_file_not_yet_past_the_cutoff_is_left_alone() {
        let fx = Fixture::new("fresh");
        fx.seed_verified("a.txt", b"hello");
        fx.age_row("a.txt", 2);

        let plan = fx.plan_after_days(7);
        assert!(plan.candidates.is_empty());
        assert!(fx.source_path("a.txt").exists());
    }

    #[test]
    fn a_verified_row_with_no_recorded_transition_time_is_never_a_candidate() {
        // Simulates a row written before state_changed_at existed: NULL, not "old
        // enough by default".
        let fx = Fixture::new("unknown-age");
        fx.seed_verified("a.txt", b"hello");
        fx.conn
            .execute(
                "UPDATE files SET state_changed_at = NULL WHERE flow_id = ?1",
                rusqlite::params![fx.detail.id],
            )
            .unwrap();

        let plan = fx.plan_after_days(1);
        assert!(plan.candidates.is_empty());
    }

    #[test]
    fn execute_rechecks_a_candidate_that_went_stale_after_planning() {
        let fx = Fixture::new("stale");
        fx.seed_verified("a.txt", b"hello");
        let plan = fx.plan();
        assert_eq!(plan.candidates.len(), 1);

        // Simulate a `nodh verify --all` catching tampering between plan() and execute().
        fx.set_state("a.txt", FileState::Failed);

        let summary = fx.execute(&plan.candidates, Mode::Permanent);
        assert_eq!(summary.deleted, 0);
        assert_eq!(summary.skipped_stale, 1);
        assert!(fx.source_path("a.txt").exists());
        assert_eq!(fx.row("a.txt").unwrap().state, FileState::Failed);
    }

    #[test]
    fn permanent_mode_unlinks() {
        let fx = Fixture::new("permanent");
        fx.seed_verified("a.txt", b"hello");
        let plan = fx.plan();

        fx.execute(&plan.candidates, Mode::Permanent);
        assert!(!fx.source_path("a.txt").exists());
    }

    #[test]
    fn trash_mode_removes_it_from_the_source_tree() {
        let fx = Fixture::new("trash");
        fx.seed_verified("a.txt", b"hello");
        let plan = fx.plan();

        let summary = fx.execute(&plan.candidates, Mode::Trash);
        assert_eq!(summary.deleted, 1);
        assert!(!fx.source_path("a.txt").exists());
    }

    #[test]
    fn deleting_the_only_file_in_a_subdir_removes_the_now_empty_subdir() {
        let fx = Fixture::new("empty-subdir");
        fx.seed_verified("sub/a.txt", b"hello");
        let plan = fx.plan();

        fx.execute(&plan.candidates, Mode::Permanent);
        assert!(!fx.source_path("sub/a.txt").exists());
        assert!(!fx.source_path("sub").exists());
        assert!(fx.detail.src.path.exists(), "source root must survive");
    }

    #[test]
    fn deleting_a_deeply_nested_file_removes_every_empty_ancestor() {
        let fx = Fixture::new("nested-empty");
        fx.seed_verified("a/b/c/leaf.txt", b"hello");
        let plan = fx.plan();

        fx.execute(&plan.candidates, Mode::Permanent);
        assert!(!fx.source_path("a").exists());
        assert!(fx.detail.src.path.exists(), "source root must survive");
    }

    #[test]
    fn a_subdir_with_a_remaining_file_is_not_removed() {
        let fx = Fixture::new("nonempty-subdir");
        fx.seed_verified("sub/a.txt", b"hello");
        fs::write(fx.source_path("sub/untracked.txt"), b"stay").unwrap();
        let plan = fx.plan();

        fx.execute(&plan.candidates, Mode::Permanent);
        assert!(!fx.source_path("sub/a.txt").exists());
        assert!(
            fx.source_path("sub").exists(),
            "dir with a remaining file must not be removed"
        );
    }

    #[test]
    fn trash_mode_also_removes_the_now_empty_subdir() {
        let fx = Fixture::new("trash-empty-subdir");
        fx.seed_verified("sub/a.txt", b"hello");
        let plan = fx.plan();

        fx.execute(&plan.candidates, Mode::Trash);
        assert!(!fx.source_path("sub").exists());
    }

    #[test]
    fn cancelling_mid_pass_stops_before_the_next_candidate() {
        let fx = Fixture::new("cancel");
        fx.seed_verified("a.txt", b"hello");
        fx.seed_verified("b.txt", b"world");
        let plan = fx.plan();
        assert_eq!(plan.candidates.len(), 2);

        let cancel = Cancel::new();
        cancel.request();
        cancel.request(); // running -> requested -> urgent

        let summary = execute(
            &fx.conn,
            &fx.detail.flow.name,
            &plan.candidates,
            Options {
                mode: Mode::Permanent,
            },
            false,
            &cancel,
            &mut NullObserver,
        )
        .unwrap();
        assert!(summary.interrupted);
        assert_eq!(summary.deleted, 0);
    }

    #[test]
    fn plan_skips_a_row_whose_destination_copy_is_missing() {
        let fx = Fixture::new("ds-plan-dest-missing");
        fx.seed_verified("a.txt", b"alpha");
        fx.seed_verified("b.txt", b"bravo");
        fs::remove_file(fx.dest_path("a.txt")).unwrap();

        let plan = fx.plan();

        let names: Vec<_> = plan.candidates.iter().map(|c| c.rel_path.clone()).collect();
        assert_eq!(names, vec![PathBuf::from("b.txt")]);
        assert!(plan.skipped.contains(&Skipped::DestinationMissing {
            rel_path: PathBuf::from("a.txt")
        }));
    }

    #[test]
    fn plan_skips_a_row_whose_destination_copy_changed_size() {
        let fx = Fixture::new("ds-plan-dest-size");
        fx.seed_verified("a.txt", b"alpha");
        fs::write(fx.dest_path("a.txt"), b"alpha plus more").unwrap();

        let plan = fx.plan();

        assert!(plan.candidates.is_empty());
        assert!(plan.skipped.contains(&Skipped::DestinationChanged {
            rel_path: PathBuf::from("a.txt")
        }));
    }

    /// The reproduced data-loss case: the backup copy goes away between `plan` and
    /// `execute`. The source must survive and the row must turn `Failed`.
    #[test]
    fn execute_keeps_the_source_when_the_destination_copy_is_gone() {
        let fx = Fixture::new("ds-exec-dest-missing");
        fx.seed_verified("photo.jpg", b"jpeg bytes");
        let plan = fx.plan();
        assert_eq!(plan.candidates.len(), 1);
        fs::remove_file(fx.dest_path("photo.jpg")).unwrap();

        let summary = fx.execute(&plan.candidates, Mode::Permanent);

        assert_eq!(summary.deleted, 0);
        assert_eq!(summary.skipped_unsafe, 1);
        assert!(fx.source_path("photo.jpg").exists(), "source was removed");
        let row = fx.row("photo.jpg").unwrap();
        assert_eq!(row.state, FileState::Failed);
        assert_eq!(row.error.as_deref(), Some(REASON_DEST_MISSING));
    }

    /// Same size, different bytes: only the hash re-check in `execute` catches it.
    #[test]
    fn execute_keeps_the_source_when_the_destination_bytes_changed() {
        let fx = Fixture::new("ds-exec-dest-bytes");
        fx.seed_verified("a.txt", b"alpha");
        fs::write(fx.dest_path("a.txt"), b"ALPHA").unwrap();
        let plan = fx.plan();
        assert_eq!(
            plan.candidates.len(),
            1,
            "same size passes the cheap plan check"
        );

        let summary = fx.execute(&plan.candidates, Mode::Permanent);

        assert_eq!(summary.deleted, 0);
        assert_eq!(summary.skipped_unsafe, 1);
        assert!(fx.source_path("a.txt").exists(), "source was removed");
        let row = fx.row("a.txt").unwrap();
        assert_eq!(row.state, FileState::Failed);
        assert_eq!(row.error.as_deref(), Some(REASON_DEST_MISMATCH));
        assert_eq!(
            row.content_hash.as_deref(),
            Some(blake3::hash(b"alpha").as_bytes().as_slice()),
            "the recorded hash must survive, so the next verify still compares against it"
        );
    }

    #[test]
    fn execute_still_removes_a_source_whose_destination_copy_matches() {
        let fx = Fixture::new("ds-exec-dest-ok");
        fx.seed_verified("a.txt", b"alpha");
        let plan = fx.plan();

        let summary = fx.execute(&plan.candidates, Mode::Permanent);

        assert_eq!(summary.deleted, 1);
        assert_eq!(summary.skipped_unsafe, 0);
        assert!(!fx.source_path("a.txt").exists());
        assert!(fx.dest_path("a.txt").exists());
    }
}
