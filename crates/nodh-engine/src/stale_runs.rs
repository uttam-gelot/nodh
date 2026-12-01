//! Closing out run rows left marked `running` by a process that died.
//!
//! A run row is opened when an operation starts and closed when it ends. A process
//! that is killed mid-run — a crash, a force quit, an app rebuilt under `tauri dev` —
//! never closes its row, and nothing else records that it died. Until something closes
//! that row, every screen that reads the last run reports an operation in flight that
//! is not.
//!
//! A `running` row is only provably stale while its flow's run lock is free: every
//! operation that opens a row holds that lock for as long as the row is open, and the
//! kernel drops the lock when the process dies (see [`crate::runlock`]). So [`reclaim`]
//! is for callers that already hold the lock, and [`sweep`] takes it before reclaiming.

use crate::flows::{self, FlowDetail};
use crate::host;
use crate::runlock::{self, LockGuard};
use nodh_core::{NodhError, Result, time};
use nodh_index::Connection;
use nodh_index::models::Run;
use nodh_index::store::runs;

/// Marks every row of `flow_id` still `running` as interrupted, and returns them as
/// they were before the change.
///
/// The caller must hold the flow's run lock. Without it, a row that belongs to a live
/// run in another process would be closed under it.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if a query or update fails.
pub fn reclaim(conn: &Connection, flow_id: i64) -> Result<Vec<Run>> {
    let stale = runs::unfinished(conn, flow_id)?;
    for run in &stale {
        runs::finish(
            conn,
            run.id,
            runs::STATUS_INTERRUPTED,
            &time::now_rfc3339(),
            run.files_copied,
            run.bytes_copied,
        )?;
    }
    Ok(stale)
}

/// What [`sweep`] did for one flow that had rows still marked `running`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The lock was free, so the rows were stale. This many were closed.
    Reclaimed(usize),
    /// Another process holds the lock. The rows belong to a live run and stay open.
    Busy,
    /// The lock could not be checked, for example because the drive is unplugged or
    /// the S3 provider has no conditional writes. The rows stay open, because nothing
    /// proves that their process is gone.
    Unknown(String),
}

/// One flow's result from [`sweep`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowOutcome {
    /// The flow's name.
    pub flow: String,
    /// What was done.
    pub outcome: Outcome,
}

/// Closes stale `running` rows for every flow whose run lock is free.
///
/// Flows with no open rows are skipped without touching their destination, so a
/// sweep on a clean catalog costs one query per flow.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if a query or update fails. A lock that cannot be
/// taken is not an error; it is reported as [`Outcome::Busy`] or [`Outcome::Unknown`].
pub fn sweep(conn: &Connection) -> Result<Vec<FlowOutcome>> {
    let mut outcomes = Vec::new();
    for detail in flows::list(conn)? {
        if runs::unfinished(conn, detail.id)?.is_empty() {
            continue;
        }
        outcomes.push(FlowOutcome {
            flow: detail.flow.name.clone(),
            outcome: sweep_one(conn, &detail)?,
        });
    }
    Ok(outcomes)
}

fn sweep_one(conn: &Connection, detail: &FlowDetail) -> Result<Outcome> {
    match runlock::acquire(&detail.dst, &detail.flow, &host::name()) {
        // Held until the end of this arm, so no run can start between the check and
        // the update.
        Ok(LockGuard::Local(_lock)) => Ok(Outcome::Reclaimed(reclaim(conn, detail.id)?.len())),
        Ok(LockGuard::S3(_lock)) => Ok(Outcome::Reclaimed(reclaim(conn, detail.id)?.len())),
        Ok(LockGuard::Unsupported) => Ok(Outcome::Unknown(
            "the S3 provider does not support the conditional writes that locking needs".to_owned(),
        )),
        Err(NodhError::FlowBusy { .. }) => Ok(Outcome::Busy),
        Err(e) => Ok(Outcome::Unknown(e.to_string())),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::locations;
    use std::path::PathBuf;

    /// A catalog with one local flow, `nightly`, from `src` to `dst`.
    struct Fixture {
        root: PathBuf,
        conn: Connection,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "nodh-stale-runs-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::remove_dir_all(&root).ok();
            std::fs::create_dir_all(root.join("src")).unwrap();
            std::fs::create_dir_all(root.join("dst")).unwrap();
            let mut conn = nodh_index::open(&root.join("nodh.sqlite")).unwrap();
            nodh_index::migrate(&mut conn).unwrap();
            for name in ["src", "dst"] {
                locations::add(
                    &conn,
                    &locations::AddRequest {
                        path: root.join(name),
                        name: Some(name.to_owned()),
                        kind: nodh_core::LocationKind::Local,
                        s3: None,
                    },
                )
                .unwrap();
            }
            flows::add(
                &conn,
                &flows::AddRequest {
                    from: "src".to_owned(),
                    to: "dst".to_owned(),
                    name: Some("nightly".to_owned()),
                    prefix: None,
                    excludes: Vec::new(),
                },
            )
            .unwrap();
            Self { root, conn }
        }

        fn flow(&self) -> FlowDetail {
            flows::get(&self.conn, "nightly").unwrap()
        }

        fn open_run(&self) -> i64 {
            runs::start(&self.conn, self.flow().id, "laptop", "2026-01-01T00:00:00Z").unwrap()
        }

        fn status(&self, run_id: i64) -> String {
            runs::history(&self.conn, self.flow().id, 50)
                .unwrap()
                .into_iter()
                .find(|run| run.id == run_id)
                .expect("run row exists")
                .status
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    #[test]
    fn reclaim_closes_open_rows_and_keeps_their_counters() {
        let fx = Fixture::new("reclaim");
        let id = fx.open_run();
        runs::progress(&fx.conn, id, 7, 700).unwrap();

        let closed = reclaim(&fx.conn, fx.flow().id).unwrap();

        assert_eq!(closed.len(), 1);
        assert_eq!(fx.status(id), runs::STATUS_INTERRUPTED);
        let row = runs::latest(&fx.conn, fx.flow().id).unwrap().unwrap();
        assert_eq!((row.files_copied, row.bytes_copied), (7, 700));
        assert!(row.finished_at.is_some());
    }

    #[test]
    fn sweep_closes_rows_when_no_process_holds_the_lock() {
        let fx = Fixture::new("free");
        let id = fx.open_run();

        let outcomes = sweep(&fx.conn).unwrap();

        assert_eq!(
            outcomes,
            vec![FlowOutcome {
                flow: "nightly".to_owned(),
                outcome: Outcome::Reclaimed(1),
            }]
        );
        assert_eq!(fx.status(id), runs::STATUS_INTERRUPTED);
    }

    #[test]
    fn sweep_leaves_rows_open_while_a_live_run_holds_the_lock() {
        let fx = Fixture::new("busy");
        let id = fx.open_run();
        let detail = fx.flow();
        let _held = runlock::acquire(&detail.dst, &detail.flow, "other").unwrap();

        let outcomes = sweep(&fx.conn).unwrap();

        assert_eq!(outcomes[0].outcome, Outcome::Busy);
        assert_eq!(fx.status(id), runs::STATUS_RUNNING);
    }

    #[test]
    fn sweep_leaves_rows_open_when_the_destination_is_missing() {
        let fx = Fixture::new("unplugged");
        let id = fx.open_run();
        std::fs::remove_dir_all(fx.root.join("dst")).unwrap();
        // A file where the drive was, so the lock directory cannot be created.
        std::fs::write(fx.root.join("dst"), b"").unwrap();

        let outcomes = sweep(&fx.conn).unwrap();

        assert!(matches!(outcomes[0].outcome, Outcome::Unknown(_)));
        assert_eq!(fx.status(id), runs::STATUS_RUNNING);
    }

    #[test]
    fn sweep_skips_flows_with_no_open_rows() {
        let fx = Fixture::new("clean");

        assert!(sweep(&fx.conn).unwrap().is_empty());
    }
}
