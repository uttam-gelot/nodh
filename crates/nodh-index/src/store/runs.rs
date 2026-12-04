//! Queries against `runs`.
//!
//! A run row is opened at the start of a backup and closed at the end. A row still
//! marked `running` when the next run starts is how a crash is detected — nothing
//! else records that the process died.
//!
//! Every query is scoped to one flow. One database holds every flow's history, and a
//! `nodh status nightly` that reported the weekly flow's last run would be worse than
//! useless. The one exception is [`across_flows`], for an overview of every flow, whose
//! rows each carry their `flow_id`.

use crate::models::{RUN_COLUMNS, Run};
use nodh_core::{NodhError, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// A run that is in flight.
pub const STATUS_RUNNING: &str = "running";
/// A run that finished with every file copied.
pub const STATUS_COMPLETE: &str = "complete";
/// A run stopped by Ctrl-C or an unplugged drive.
pub const STATUS_INTERRUPTED: &str = "interrupted";
/// A run that aborted on an error it could not continue past.
pub const STATUS_FAILED: &str = "failed";
/// A backup copy operation.
pub const KIND_BACKUP: &str = "backup";
/// A read-only integrity verification operation.
pub const KIND_VERIFY: &str = "verify";
/// A restore operation into a chosen target folder.
pub const KIND_RESTORE: &str = "restore";
/// A cleanup operation that prunes old deleted-file records.
pub const KIND_PRUNE: &str = "prune";
/// A catalog repair operation that rebuilds file state from destination data.
pub const KIND_REINDEX: &str = "reindex";
/// An operation that removes verified source files once their destination copy is
/// confirmed byte-for-byte.
pub const KIND_DELETE_SOURCE: &str = "delete_source";

/// Opens a run row for `flow_id` and returns its id.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the insert fails.
pub fn start(conn: &Connection, flow_id: i64, host: &str, started_at: &str) -> Result<i64> {
    start_kind(conn, flow_id, KIND_BACKUP, host, started_at)
}

/// Opens an operation-history row for `flow_id` and returns its id.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the insert fails.
pub fn start_kind(
    conn: &Connection,
    flow_id: i64,
    kind: &str,
    host: &str,
    started_at: &str,
) -> Result<i64> {
    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO runs (flow_id, kind, started_at, status, host, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?3)
             RETURNING id",
        )
        .map_err(|e| NodhError::catalog("runs_start_prepare", e))?;

    stmt.query_row(
        params![flow_id, kind, started_at, STATUS_RUNNING, host],
        |row| row.get(0),
    )
    .map_err(|e| NodhError::catalog("runs_start", e))
}

/// Closes a run row with a final status and its totals.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails, or [`NodhError::NotFound`] if
/// `run_id` does not exist.
pub fn finish(
    conn: &Connection,
    run_id: i64,
    status: &str,
    finished_at: &str,
    files_copied: i64,
    bytes_copied: i64,
) -> Result<()> {
    finish_with_summary(
        conn,
        run_id,
        status,
        finished_at,
        files_copied,
        bytes_copied,
        None,
    )
}

/// Closes an operation row and stores operation-specific JSON totals.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails, or [`NodhError::NotFound`] if
/// `run_id` does not exist.
pub fn finish_with_summary(
    conn: &Connection,
    run_id: i64,
    status: &str,
    finished_at: &str,
    files_copied: i64,
    bytes_copied: i64,
    summary_json: Option<&str>,
) -> Result<()> {
    let changed = conn
        .execute(
            "UPDATE runs
                SET status = ?2,
                    finished_at = ?3,
                    files_copied = ?4,
                    bytes_copied = ?5,
                    summary_json = ?6
              WHERE id = ?1",
            params![
                run_id,
                status,
                finished_at,
                files_copied,
                bytes_copied,
                summary_json
            ],
        )
        .map_err(|e| NodhError::catalog("runs_finish", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "run",
            id: run_id.to_string(),
        });
    }
    Ok(())
}

/// Updates a running row's counters mid-run.
///
/// Called on each batch commit. Without it the counters are only written by [`finish`],
/// so a run that dies leaves zeroes and `nodh status` reports that nothing was copied
/// when in fact most of the drive was.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the update fails.
pub fn progress(
    conn: &Connection,
    run_id: i64,
    files_copied: i64,
    bytes_copied: i64,
) -> Result<()> {
    conn.prepare_cached("UPDATE runs SET files_copied = ?2, bytes_copied = ?3 WHERE id = ?1")
        .and_then(|mut stmt| stmt.execute(params![run_id, files_copied, bytes_copied]))
        .map_err(|e| NodhError::catalog("runs_progress", e))?;
    Ok(())
}

/// The most recently started run of one flow, if any. Backs `nodh status`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn latest(conn: &Connection, flow_id: i64) -> Result<Option<Run>> {
    let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE flow_id = ?1 ORDER BY id DESC LIMIT 1");
    conn.query_row(&sql, params![flow_id], Run::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("runs_latest", e))
}

/// Most recent operation-history rows for one flow.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn history(conn: &Connection, flow_id: i64, limit: i64) -> Result<Vec<Run>> {
    let sql = format!(
        "SELECT {RUN_COLUMNS} FROM runs
          WHERE flow_id = ?1
          ORDER BY started_at DESC, id DESC
          LIMIT ?2"
    );
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|e| NodhError::catalog("runs_history_prepare", e))?;
    stmt.query_map(params![flow_id, limit], Run::from_row)
        .map_err(|e| NodhError::catalog("runs_history", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("runs_history_map", e))
}

/// When this flow last *finished* a run cleanly, if it ever has.
///
/// Deliberately not "the last run, if its status is complete": an interrupted run this
/// morning does not make yesterday's successful one stop counting, and reporting a
/// backup as never-completed because the most recent attempt was cut short would send
/// someone looking for a problem that is one day old.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn last_complete_at(conn: &Connection, flow_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT finished_at FROM runs
          WHERE flow_id = ?1 AND status = ?2 AND finished_at IS NOT NULL
          ORDER BY id DESC LIMIT 1",
        params![flow_id, STATUS_COMPLETE],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("runs_last_complete_at", e))
}

/// When this flow last finished a full verify (`nodh verify --all`) cleanly, if ever.
///
/// A verify run records `"all": true` in its `summary_json` when it re-read every
/// row. Runs from builds that did not record it never count as full.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn last_full_verify_at(conn: &Connection, flow_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT finished_at FROM runs
          WHERE flow_id = ?1 AND kind = ?2 AND status = ?3 AND finished_at IS NOT NULL
            AND json_extract(summary_json, '$.all') = 1
          ORDER BY id DESC LIMIT 1",
        params![flow_id, KIND_VERIFY, STATUS_COMPLETE],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("runs_last_full_verify_at", e))
}

/// When this flow first finished a backup cleanly, if ever.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn first_backup_at(conn: &Connection, flow_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT finished_at FROM runs
          WHERE flow_id = ?1 AND kind = ?2 AND status = ?3 AND finished_at IS NOT NULL
          ORDER BY id ASC LIMIT 1",
        params![flow_id, KIND_BACKUP, STATUS_COMPLETE],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("runs_first_backup_at", e))
}

/// When this flow's last backup that ran to its end started, if one ever did.
///
/// The scheduled backup counts its interval from here. A run that ended `failed` counts:
/// a flow with one unreadable file ends `failed` every time, and a schedule that ignored
/// it would start that flow again every hour. A run that was stopped, or whose process
/// died, does not count, so the schedule tries again at its next check.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn last_backup_attempt_at(conn: &Connection, flow_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT started_at FROM runs
          WHERE flow_id = ?1 AND kind = ?2 AND status IN (?3, ?4)
          ORDER BY id DESC LIMIT 1",
        params![flow_id, KIND_BACKUP, STATUS_COMPLETE, STATUS_FAILED],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("runs_last_backup_attempt_at", e))
}

/// Runs of one flow still marked `running` — that is, runs whose process died.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn unfinished(conn: &Connection, flow_id: i64) -> Result<Vec<Run>> {
    let sql =
        format!("SELECT {RUN_COLUMNS} FROM runs WHERE flow_id = ?1 AND status = ?2 ORDER BY id");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("runs_unfinished_prepare", e))?;
    let rows = stmt
        .query_map(params![flow_id, STATUS_RUNNING], Run::from_row)
        .map_err(|e| NodhError::catalog("runs_unfinished", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("runs_unfinished_map", e))?;
    Ok(rows)
}

/// Operations of every flow, newest first: all that started at or after `since`, and at
/// least the latest `min_count` even when they are older. Returns at most `max_count`.
///
/// This is the one query across flows. An overview shows what ran recently on the whole
/// catalog, and each row keeps its `flow_id`, so no row can be mistaken for another flow.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn across_flows(
    conn: &Connection,
    since: &str,
    min_count: i64,
    max_count: i64,
) -> Result<Vec<Run>> {
    let sql = format!(
        "SELECT {RUN_COLUMNS} FROM runs
          WHERE started_at >= ?1
             OR id IN (SELECT id FROM runs ORDER BY started_at DESC, id DESC LIMIT ?2)
          ORDER BY started_at DESC, id DESC
          LIMIT ?3"
    );
    let mut stmt = conn
        .prepare_cached(&sql)
        .map_err(|e| NodhError::catalog("runs_across_flows_prepare", e))?;
    stmt.query_map(params![since, min_count, max_count], Run::from_row)
        .map_err(|e| NodhError::catalog("runs_across_flows", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("runs_across_flows_map", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::flows;

    /// A connection with two flows, so scoping is actually exercised.
    fn seeded() -> (Connection, i64, i64) {
        let (conn, src, dst) = flows::tests::seeded();
        let nightly = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        let weekly = flows::insert(&conn, &flows::tests::flow("weekly", src, dst)).unwrap();
        (conn, nightly, weekly)
    }

    #[test]
    fn a_started_run_is_unfinished_until_closed() {
        let (conn, nightly, _) = seeded();
        let id = start(&conn, nightly, "laptop", "2026-08-07T10:00:00Z").unwrap();
        assert_eq!(unfinished(&conn, nightly).unwrap().len(), 1);

        finish(&conn, id, STATUS_COMPLETE, "2026-08-07T10:05:00Z", 12, 4096).unwrap();
        assert!(unfinished(&conn, nightly).unwrap().is_empty());

        let run = latest(&conn, nightly).unwrap().unwrap();
        assert_eq!(run.status, STATUS_COMPLETE);
        assert_eq!(run.kind, KIND_BACKUP);
        assert_eq!(run.files_copied, 12);
        assert_eq!(run.flow_id, nightly);
        assert_eq!(run.finished_at.as_deref(), Some("2026-08-07T10:05:00Z"));
    }

    #[test]
    fn one_flows_history_is_invisible_to_another() {
        // The regression guard for the single-database decision. `nodh status nightly`
        // reporting the weekly flow's last run is worse than reporting nothing.
        let (conn, nightly, weekly) = seeded();
        start(&conn, nightly, "laptop", "t").unwrap();

        assert!(latest(&conn, weekly).unwrap().is_none());
        assert!(unfinished(&conn, weekly).unwrap().is_empty());
        assert!(latest(&conn, nightly).unwrap().is_some());
    }

    #[test]
    fn finishing_an_unknown_run_is_not_found() {
        let (conn, _, _) = seeded();
        let err = finish(&conn, 404, STATUS_COMPLETE, "t", 0, 0).unwrap_err();
        assert_eq!(err.exit_code(), 5);
    }

    #[test]
    fn an_invalid_status_is_rejected_by_the_check_constraint() {
        // Second line of defence behind the typed constants above.
        let (conn, nightly, _) = seeded();
        let id = start(&conn, nightly, "laptop", "t").unwrap();
        assert!(finish(&conn, id, "definitely-not-a-status", "t", 0, 0).is_err());
    }

    #[test]
    fn operation_kind_and_summary_are_recorded() {
        let (conn, nightly, _) = seeded();
        let id = start_kind(
            &conn,
            nightly,
            KIND_VERIFY,
            "laptop",
            "2026-08-07T10:00:00Z",
        )
        .unwrap();

        finish_with_summary(
            &conn,
            id,
            STATUS_FAILED,
            "2026-08-07T10:01:00Z",
            2,
            2048,
            Some(r#"{"mismatched":1}"#),
        )
        .unwrap();

        let run = latest(&conn, nightly).unwrap().unwrap();
        assert_eq!(run.kind, KIND_VERIFY);
        assert_eq!(run.summary_json.as_deref(), Some(r#"{"mismatched":1}"#));
        assert_eq!(run.files_copied, 2);
        assert_eq!(run.bytes_copied, 2048);
    }

    #[test]
    fn history_returns_newest_operations_first() {
        let (conn, nightly, _) = seeded();
        let older = start_kind(
            &conn,
            nightly,
            KIND_VERIFY,
            "laptop",
            "2026-08-07T10:00:00Z",
        )
        .unwrap();
        finish(&conn, older, STATUS_COMPLETE, "2026-08-07T10:01:00Z", 1, 1).unwrap();
        let newer = start_kind(
            &conn,
            nightly,
            KIND_RESTORE,
            "laptop",
            "2026-08-07T11:00:00Z",
        )
        .unwrap();
        finish(&conn, newer, STATUS_COMPLETE, "2026-08-07T11:01:00Z", 1, 1).unwrap();

        let rows = history(&conn, nightly, 10).unwrap();
        assert_eq!(
            rows.iter().map(|run| run.id).collect::<Vec<_>>(),
            [newer, older]
        );
    }

    #[test]
    fn across_flows_keeps_recent_runs_of_every_flow_and_a_minimum_of_older_ones() {
        let (conn, nightly, weekly) = seeded();
        let old = start(&conn, nightly, "laptop", "2026-07-01T10:00:00Z").unwrap();
        let older = start(&conn, weekly, "laptop", "2026-06-01T10:00:00Z").unwrap();
        let recent_a = start(&conn, nightly, "laptop", "2026-08-06T10:00:00Z").unwrap();
        let recent_b = start(&conn, weekly, "laptop", "2026-08-07T10:00:00Z").unwrap();

        let ids = |rows: Vec<Run>| rows.iter().map(|run| run.id).collect::<Vec<_>>();
        let since = "2026-08-01T00:00:00Z";

        assert_eq!(
            ids(across_flows(&conn, since, 0, 100).unwrap()),
            [recent_b, recent_a]
        );
        assert_eq!(
            ids(across_flows(&conn, since, 3, 100).unwrap()),
            [recent_b, recent_a, old]
        );
        assert_eq!(
            ids(across_flows(&conn, since, 4, 100).unwrap()),
            [recent_b, recent_a, old, older]
        );
        assert_eq!(ids(across_flows(&conn, since, 4, 1).unwrap()), [recent_b]);
    }

    #[test]
    fn latest_is_none_on_a_flow_that_has_never_run() {
        let (conn, nightly, _) = seeded();
        assert!(latest(&conn, nightly).unwrap().is_none());
    }

    #[test]
    fn deleting_a_flow_cascades_to_its_runs() {
        let (conn, nightly, _) = seeded();
        start(&conn, nightly, "laptop", "t").unwrap();
        flows::remove(&conn, nightly).unwrap();

        let remaining: i64 = conn
            .query_row("SELECT count(*) FROM runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn only_a_clean_verify_marked_all_counts_as_a_full_verify() {
        let (conn, nightly, weekly) = seeded();
        let run = |kind: &str, status: &str, at: &str, summary: Option<&str>| {
            let id = start_kind(&conn, nightly, kind, "laptop", at).unwrap();
            finish_with_summary(&conn, id, status, at, 0, 0, summary).unwrap();
        };
        run(
            KIND_VERIFY,
            STATUS_COMPLETE,
            "2026-01-01T00:00:00Z",
            Some(r#"{"all":false}"#),
        );
        run(
            KIND_VERIFY,
            STATUS_INTERRUPTED,
            "2026-01-02T00:00:00Z",
            Some(r#"{"all":true}"#),
        );
        run(KIND_VERIFY, STATUS_COMPLETE, "2026-01-03T00:00:00Z", None);
        assert_eq!(last_full_verify_at(&conn, nightly).unwrap(), None);

        run(
            KIND_VERIFY,
            STATUS_COMPLETE,
            "2026-01-04T00:00:00Z",
            Some(r#"{"all":true}"#),
        );
        assert_eq!(
            last_full_verify_at(&conn, nightly).unwrap().as_deref(),
            Some("2026-01-04T00:00:00Z")
        );
        assert_eq!(last_full_verify_at(&conn, weekly).unwrap(), None);
    }

    #[test]
    fn first_backup_is_the_earliest_clean_backup() {
        let (conn, nightly, _) = seeded();
        let failed = start(&conn, nightly, "laptop", "2026-01-01T00:00:00Z").unwrap();
        finish(&conn, failed, STATUS_FAILED, "2026-01-01T00:00:00Z", 0, 0).unwrap();
        for at in ["2026-01-02T00:00:00Z", "2026-01-05T00:00:00Z"] {
            let id = start(&conn, nightly, "laptop", at).unwrap();
            finish(&conn, id, STATUS_COMPLETE, at, 0, 0).unwrap();
        }
        assert_eq!(
            first_backup_at(&conn, nightly).unwrap().as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
    }

    #[test]
    fn last_backup_attempt_counts_failed_runs_but_not_stopped_ones() {
        let (conn, nightly, weekly) = seeded();
        let run = |kind: &str, status: &str, at: &str| {
            let id = start_kind(&conn, nightly, kind, "laptop", at).unwrap();
            if status != STATUS_RUNNING {
                finish(&conn, id, status, at, 0, 0).unwrap();
            }
        };
        assert_eq!(last_backup_attempt_at(&conn, nightly).unwrap(), None);

        run(KIND_BACKUP, STATUS_COMPLETE, "2026-01-01T00:00:00Z");
        run(KIND_BACKUP, STATUS_FAILED, "2026-01-02T00:00:00Z");
        run(KIND_BACKUP, STATUS_INTERRUPTED, "2026-01-03T00:00:00Z");
        run(KIND_BACKUP, STATUS_RUNNING, "2026-01-04T00:00:00Z");
        run(KIND_VERIFY, STATUS_COMPLETE, "2026-01-05T00:00:00Z");

        assert_eq!(
            last_backup_attempt_at(&conn, nightly).unwrap().as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
        assert_eq!(last_backup_attempt_at(&conn, weekly).unwrap(), None);
    }
}
