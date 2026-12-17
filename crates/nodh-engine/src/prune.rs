//! `nodh prune` — remove destination copies whose source has been gone long enough.
//!
//! Where [`crate::delete_source`] removes the *source* once its destination copy is
//! verified, this removes the *destination* copy once the row has been
//! [`FileState::DeletedFromSource`] for at least a retention window — freeing the
//! space a `--delete-source` run (or the end-of-run sweep that notices a file
//! vanished on its own) left behind.
//!
//! Split into [`plan`] and [`execute`] for the same reason `delete_source` is: the
//! operator has to see the full candidate list before deciding, and answering that
//! can take any amount of time — holding the per-flow run lock across the wait would
//! block a concurrent `nodh backup`/`nodh verify` of the same flow for nothing. `plan`
//! takes the lock only for its scan; `execute` takes its own fresh lock afterward and
//! re-checks every candidate again before removing it.
//!
//! Scoped to [`EntryKind::File`] rows, the same restriction `delete_source` places on
//! its own candidates and for the same kind of reason: a directory row reaching
//! `DeletedFromSource` exists (the end-of-run sweep marks every kind, not only
//! files), but pruning one safely means reasoning about everything still nested under
//! it, which is a distinct piece of work this does not take on.

use crate::{backend, flows, host, runlock};
use nodh_core::meta::{EntryKind, FileState};
use nodh_core::{Cancel, NodhError, Result, time};
use nodh_index::Connection;
use nodh_index::store::{Batch, files};
use std::path::{Path, PathBuf};

/// One file `plan` found eligible to prune, as of the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Path relative to the flow's source root — the same root the destination
    /// mirror is keyed on.
    pub rel_path: PathBuf,
    /// Size as last recorded, for the byte total shown before confirmation.
    pub size: u64,
}

/// What a scan for prunable files found.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// The flow that was scanned.
    pub flow: String,
    /// Files eligible to prune, as of the scan.
    pub candidates: Vec<Candidate>,
}

impl Plan {
    /// Total bytes [`Plan::candidates`] would free, as of the scan.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.candidates.iter().map(|c| c.size).sum()
    }
}

/// Reads the `prune_days` setting that applies to `flow_name`.
///
/// Looks at flow scope, then the destination location, then the global default. The
/// destination is the scope that counts because pruning frees space there. Returns
/// `None` when no scope has a value. There is no built-in default, because a default
/// retention window would delete data the operator never chose to delete.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::Catalog`] if
/// the settings store cannot be read, or [`NodhError::Validation`] if the stored
/// value is not a valid number of days.
pub fn configured_cutoff_days(conn: &Connection, flow_name: &str) -> Result<Option<u32>> {
    let detail = flows::get(conn, flow_name)?;
    nodh_index::store::settings::resolve(
        conn,
        nodh_core::settings::KEY_PRUNE_DAYS,
        Some(detail.id),
        Some(detail.flow.dst_id),
    )?
    .map(|raw| nodh_core::settings::parse_prune_days(&raw))
    .transpose()
}

/// Scans `flow_name` for [`FileState::DeletedFromSource`] rows whose
/// `state_changed_at` is at least `cutoff_days` old.
///
/// A row with no recorded `state_changed_at` — one written before that column
/// existed — is never a candidate: there is nothing to compare the cutoff against,
/// and treating an unknown age as "old enough" would prune rows this build cannot
/// actually vouch for.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, [`NodhError::FlowBusy`] if a
/// backup or verify of it is already running, or [`NodhError::Catalog`] if the index
/// cannot be read.
pub fn plan(conn: &Connection, flow_name: &str, cutoff_days: u32) -> Result<Plan> {
    let detail = flows::get(conn, flow_name)?;

    // No `observer` in scope here to warn on `LockGuard::Unsupported` — `plan` is a
    // read-only scan (see the module doc for why the lock is only held for that), so
    // proceeding unlocked without surfacing it is an acceptable, minimal-scope choice.
    let _lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;

    let now = time::now_secs();
    let cutoff_secs = u64::from(cutoff_days) * 86_400;

    let mut candidates = Vec::new();
    files::for_each(conn, detail.id, &mut |row| {
        if row.kind != EntryKind::File || row.state != FileState::DeletedFromSource {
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
        candidates.push(Candidate {
            rel_path: row.rel_path,
            size: row.meta.size,
        });
    })?;

    Ok(Plan {
        flow: detail.flow.name,
        candidates,
    })
}

/// What a prune pass did.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// The flow that was acted on.
    pub flow: String,
    /// Files actually removed from the destination.
    pub pruned: u64,
    /// Bytes freed by [`Summary::pruned`].
    pub bytes_freed: u64,
    /// Candidates no longer eligible when re-checked — no longer `DeletedFromSource`,
    /// or no longer past the cutoff, since `plan` ran.
    pub skipped_stale: u64,
    /// Candidates that were still eligible but could not actually be removed, e.g.
    /// permission denied.
    pub failed: u64,
    /// Whether the pass was stopped before it reached every candidate.
    pub interrupted: bool,
}

impl Summary {
    /// How many candidates were actually attempted (staleness is not an attempt).
    fn considered(&self) -> u64 {
        self.pruned + self.failed
    }

    /// The error a caller should report when some removals failed.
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
            files_copied: self.pruned,
            bytes_copied: self.bytes_freed,
        })
    }
}

/// One thing worth telling a caller about, as a prune pass happens.
pub enum Event<'a> {
    /// The pass is about to start on this many candidates.
    Started {
        /// The flow's name.
        flow: &'a str,
        /// How many candidates `execute` was given.
        candidates: usize,
    },
    /// A candidate was removed from the destination.
    Pruned {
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

/// Told what a prune pass is doing, as it happens.
pub trait Observer {
    /// Handles one event. Must not block for long.
    fn on(&mut self, event: &Event<'_>);
}

/// Re-validates and removes each of `candidates`, from a prior [`plan`] call.
///
/// Re-validation is what actually enforces the state and age gates: `candidates` may
/// have been sitting in front of an operator for any length of time, so each row is
/// re-read here, immediately before it is removed — not trusted from the scan that
/// produced the list. `cutoff_days` is passed again rather than carried on the
/// candidate for the same reason: a setting changed between `plan` and `execute`
/// must be honoured by the removal, not by a snapshot of an earlier answer.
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
    cutoff_days: u32,
    cancel: &Cancel,
    observer: &mut dyn Observer,
) -> Result<Summary> {
    let detail = flows::get(conn, flow_name)?;
    let source = backend::open_source(&detail.src)?;
    let sink = backend::open_sink_at(&detail.dst, &detail.flow.dest_prefix, &detail.flow.uuid)?;

    // Same per-flow lock a backup, verify, or delete-source run takes, so none of them
    // can race over the same rows or the same destination tree.
    let lock = runlock::acquire(conn, &detail.dst, &detail.flow, &host::name())?;
    if matches!(lock, runlock::LockGuard::Unsupported) {
        observer.on(&Event::Warn(
            "S3 provider does not support conditional writes needed for locking; proceeding without a per-flow lock",
        ));
    }

    // Under the lock, so any row still `running` belongs to a process that died.
    crate::stale_runs::reclaim(conn, detail.id)?;

    let now = time::now_secs();
    let cutoff_secs = u64::from(cutoff_days) * 86_400;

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
            .filter(|row| row.kind == EntryKind::File && row.state == FileState::DeletedFromSource)
            .filter(|row| {
                row.state_changed_at
                    .as_deref()
                    .and_then(time::parse_rfc3339)
                    .is_some_and(|changed_at| now.saturating_sub(changed_at) >= cutoff_secs)
            });

        // The row says the source is gone. Ask the source now: a file moved back
        // (from the Trash, say) before the next backup still has its row in
        // `DeletedFromSource`, and pruning then would remove the backup of a file the
        // operator just brought back. Any answer other than "not found" keeps the copy.
        let source_back = || {
            !matches!(
                source.read_meta(&detail.src.path.join(&candidate.rel_path)),
                Err(NodhError::Source { source: ref e, .. })
                    if e.kind() == std::io::ErrorKind::NotFound
            )
        };
        let Some(row) = still_eligible.filter(|_| !source_back()) else {
            summary.skipped_stale += 1;
            observer.on(&Event::SkippedStale {
                rel_path: &candidate.rel_path,
            });
            continue;
        };

        match sink.remove(&candidate.rel_path) {
            Ok(()) => {
                files::delete_row(batch.begin()?, row.id)?;
                batch.done()?;
                summary.pruned += 1;
                summary.bytes_freed += candidate.size;
                observer.on(&Event::Pruned {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::{self as flows_mod, AddRequest, FlowDetail};
    use crate::locations::tests::{TempDir, db, request};
    use nodh_core::meta::Meta;
    use nodh_index::store::files::FileWrite;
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

            let detail = flows_mod::add(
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

        fn dest_path(&self, rel: &str) -> PathBuf {
            self.detail.dest_root().join(rel)
        }

        /// Writes a destination copy and records a `DeletedFromSource` row, `age_days`
        /// old — as it would read after `--delete-source` (or the end-of-run sweep)
        /// followed by that many days passing.
        fn seed_deleted_from_source(&self, rel: &str, body: &[u8], age_days: i64) -> i64 {
            let dst_path = self.dest_path(rel);
            if let Some(parent) = dst_path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&dst_path, body).unwrap();

            let meta = Meta {
                size: u64::try_from(body.len()).unwrap(),
                mtime_ns: 0,
                ctime_ns: 0,
                btime_ns: None,
                atime_ns: 0,
                mode: 0o100_644,
                uid: 0,
                gid: 0,
                flags: 0,
                dev: 0,
                ino: 0,
                nlink: 1,
                xattrs: Vec::new(),
                acl: None,
                win_attrs: None,
            };

            let id = files::upsert(
                &self.conn,
                &FileWrite {
                    flow_id: self.detail.id,
                    rel_path: Path::new(rel),
                    kind: EntryKind::File,
                    meta: &meta,
                    state: FileState::DeletedFromSource,
                    run_id: None,
                    link_target: None,
                    hardlink_of: None,
                    meta_offloaded: false,
                    content_hash: None,
                    error: None,
                    bytes_done: 0,
                    staged_name: None,
                },
            )
            .unwrap();

            let changed_at = time::format_rfc3339(
                time::now_secs().saturating_sub(u64::try_from(age_days).unwrap() * 86_400),
            );
            self.conn
                .execute(
                    "UPDATE files SET state_changed_at = ?2 WHERE id = ?1",
                    rusqlite::params![id, changed_at],
                )
                .unwrap();

            id
        }

        fn row(&self, rel: &str) -> Option<nodh_index::FileRow> {
            files::get_by_rel_path(&self.conn, self.detail.id, Path::new(rel)).unwrap()
        }

        fn plan(&self, cutoff_days: u32) -> Plan {
            plan(&self.conn, &self.detail.flow.name, cutoff_days).unwrap()
        }

        fn execute(&self, candidates: &[Candidate], cutoff_days: u32) -> Summary {
            let cancel = Cancel::new();
            execute(
                &self.conn,
                &self.detail.flow.name,
                candidates,
                cutoff_days,
                &cancel,
                &mut NullObserver,
            )
            .unwrap()
        }
    }

    #[test]
    fn a_row_past_the_cutoff_is_pruned() {
        let fx = Fixture::new("basic");
        fx.seed_deleted_from_source("a.txt", b"hello", 10);

        let plan = fx.plan(7);
        assert_eq!(plan.candidates.len(), 1);
        assert_eq!(plan.total_bytes(), 5);

        let summary = fx.execute(&plan.candidates, 7);
        assert_eq!(summary.pruned, 1);
        assert_eq!(summary.bytes_freed, 5);
        assert!(!fx.dest_path("a.txt").exists());
        assert!(fx.row("a.txt").is_none(), "the row must be dropped too");
    }

    #[test]
    fn a_row_not_yet_past_the_cutoff_is_left_alone() {
        let fx = Fixture::new("young");
        fx.seed_deleted_from_source("a.txt", b"hello", 2);

        let plan = fx.plan(7);
        assert!(plan.candidates.is_empty());
        assert!(fx.dest_path("a.txt").exists());
    }

    #[test]
    fn a_row_with_no_recorded_transition_time_is_never_a_candidate() {
        // Simulates a row written before state_changed_at existed: NULL, not "old
        // enough by default".
        let fx = Fixture::new("unknown-age");
        fx.seed_deleted_from_source("a.txt", b"hello", 999);
        fx.conn
            .execute(
                "UPDATE files SET state_changed_at = NULL WHERE flow_id = ?1",
                rusqlite::params![fx.detail.id],
            )
            .unwrap();

        let plan = fx.plan(1);
        assert!(plan.candidates.is_empty());
    }

    #[test]
    fn a_still_verified_row_is_never_a_candidate() {
        let fx = Fixture::new("verified");
        let meta = Meta {
            size: 5,
            mtime_ns: 0,
            ctime_ns: 0,
            btime_ns: None,
            atime_ns: 0,
            mode: 0o100_644,
            uid: 0,
            gid: 0,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        };
        files::upsert(
            &fx.conn,
            &FileWrite {
                flow_id: fx.detail.id,
                rel_path: Path::new("a.txt"),
                kind: EntryKind::File,
                meta: &meta,
                state: FileState::Verified,
                run_id: None,
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap();

        let plan = fx.plan(0);
        assert!(plan.candidates.is_empty());
    }

    #[test]
    fn execute_rechecks_a_candidate_that_went_stale_after_planning() {
        let fx = Fixture::new("stale");
        fx.seed_deleted_from_source("a.txt", b"hello", 10);
        let plan = fx.plan(7);
        assert_eq!(plan.candidates.len(), 1);

        // Simulates the file coming back at the source and a later backup re-copying
        // it between plan() and execute().
        let meta = Meta {
            size: 5,
            mtime_ns: 0,
            ctime_ns: 0,
            btime_ns: None,
            atime_ns: 0,
            mode: 0o100_644,
            uid: 0,
            gid: 0,
            flags: 0,
            dev: 0,
            ino: 0,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        };
        files::upsert(
            &fx.conn,
            &FileWrite {
                flow_id: fx.detail.id,
                rel_path: Path::new("a.txt"),
                kind: EntryKind::File,
                meta: &meta,
                state: FileState::Copied,
                run_id: None,
                link_target: None,
                hardlink_of: None,
                meta_offloaded: false,
                content_hash: None,
                error: None,
                bytes_done: 0,
                staged_name: None,
            },
        )
        .unwrap();

        let summary = fx.execute(&plan.candidates, 7);
        assert_eq!(summary.pruned, 0);
        assert_eq!(summary.skipped_stale, 1);
        assert!(fx.dest_path("a.txt").exists());
    }

    #[test]
    fn cancelling_mid_pass_stops_before_the_next_candidate() {
        let fx = Fixture::new("cancel");
        fx.seed_deleted_from_source("a.txt", b"hello", 10);
        fx.seed_deleted_from_source("b.txt", b"world", 10);
        let plan = fx.plan(7);
        assert_eq!(plan.candidates.len(), 2);

        let cancel = Cancel::new();
        cancel.request();
        cancel.request(); // running -> requested -> urgent

        let summary = execute(
            &fx.conn,
            &fx.detail.flow.name,
            &plan.candidates,
            7,
            &cancel,
            &mut NullObserver,
        )
        .unwrap();
        assert!(summary.interrupted);
        assert_eq!(summary.pruned, 0);
    }

    #[test]
    fn execute_keeps_the_destination_copy_when_the_source_came_back() {
        let fx = Fixture::new("source-back");
        fx.seed_deleted_from_source("a.txt", b"hello", 10);
        let plan = fx.plan(7);
        assert_eq!(plan.candidates.len(), 1);

        let src = fx.detail.src.path.join("a.txt");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(&src, b"hello").unwrap();

        let summary = fx.execute(&plan.candidates, 7);
        assert_eq!(summary.pruned, 0);
        assert_eq!(summary.skipped_stale, 1);
        assert!(fx.dest_path("a.txt").exists());
    }
}
