//! Grouping index writes into transactions.
//!
//! A backup writes one row per walked entry. Committing each one separately means an
//! `fsync` of the write-ahead log per file, which on a large tree costs more than the
//! copying does. Grouping them into transactions of a thousand, or of two seconds,
//! turns that into one `fsync` per batch.
//!
//! This is also the seam M3's single-writer thread takes over: it will hold one of
//! these and every other thread will send it rows.

use nodh_core::{NodhError, Result};
use rusqlite::Connection;
use std::time::{Duration, Instant};

/// Rows to accumulate before committing.
const MAX_ROWS: usize = 1_000;

/// Longest a batch may stay open regardless of how few rows it holds.
///
/// Bounds how much work a crash can lose when the entries are large: a run copying
/// gigabyte files would otherwise hold a transaction open for hours.
const MAX_AGE: Duration = Duration::from_secs(2);

/// Runs before each commit. A commit goes ahead only if this returns `Ok`.
pub type BeforeCommit<'c> = &'c dyn Fn() -> Result<()>;

/// An open index transaction that commits itself once it is big enough or old enough.
pub struct Batch<'c> {
    conn: &'c Connection,
    open: bool,
    rows: usize,
    opened_at: Instant,
    before_commit: Option<BeforeCommit<'c>>,
}

impl std::fmt::Debug for Batch<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Batch")
            .field("open", &self.open)
            .field("rows", &self.rows)
            .field("has_before_commit", &self.before_commit.is_some())
            .finish_non_exhaustive()
    }
}

impl<'c> Batch<'c> {
    /// Starts with no transaction open. The first [`Batch::begin`] opens one.
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self {
            conn,
            open: false,
            rows: 0,
            opened_at: Instant::now(),
            before_commit: None,
        }
    }

    /// Like [`Batch::new`], but runs `before_commit` before every commit.
    ///
    /// A backup passes the destination's durability flush here. The rows in a batch
    /// say "copied", so they must not become durable before the bytes they describe.
    /// If `before_commit` fails, the commit does not happen and the error returns to
    /// the caller.
    #[must_use]
    pub fn with_before_commit(conn: &'c Connection, before_commit: BeforeCommit<'c>) -> Self {
        Self {
            before_commit: Some(before_commit),
            ..Self::new(conn)
        }
    }

    /// Opens a transaction if one is not already open, and hands back the connection.
    ///
    /// Call this immediately before a write and use the returned connection for it, so
    /// the write lands inside the transaction rather than beside it.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Catalog`] if the transaction cannot be opened.
    pub fn begin(&mut self) -> Result<&Connection> {
        if !self.open {
            self.conn
                .execute_batch("BEGIN")
                .map_err(|e| NodhError::catalog("batch_begin", e))?;
            self.open = true;
            self.rows = 0;
            self.opened_at = Instant::now();
        }
        Ok(self.conn)
    }

    /// Counts a completed write, committing if the batch is full or has aged out.
    ///
    /// Returns whether this call committed. The destination journal is appended per
    /// committed batch and never before, so that a line on the drive can only ever
    /// describe a row the local index already holds — the caller needs to know which
    /// `done` was the one that made the rows durable.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Catalog`] if the commit fails.
    pub fn done(&mut self) -> Result<bool> {
        self.rows += 1;
        if self.rows >= MAX_ROWS || self.opened_at.elapsed() >= MAX_AGE {
            self.flush()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Commits whatever is open. Safe to call when nothing is.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Catalog`] if the commit fails.
    pub fn flush(&mut self) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        if let Some(hook) = self.before_commit {
            hook()?;
        }
        self.conn
            .execute_batch("COMMIT")
            .map_err(|e| NodhError::catalog("batch_commit", e))?;
        self.open = false;
        self.rows = 0;
        Ok(())
    }

    /// Rolls back whatever is open, without running the `before_commit` hook.
    ///
    /// For a caller that knows the rows must not survive: a backup whose destination
    /// went away before the bytes the rows describe were made durable.
    ///
    /// # Errors
    ///
    /// Returns [`NodhError::Catalog`] if the rollback fails.
    pub fn discard(&mut self) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        self.conn
            .execute_batch("ROLLBACK")
            .map_err(|e| NodhError::catalog("batch_rollback", e))?;
        self.open = false;
        self.rows = 0;
        Ok(())
    }
}

impl Drop for Batch<'_> {
    /// Commits rather than rolls back.
    ///
    /// A rollback here would discard rows describing files that are already on the
    /// destination, so the next run would copy them all over again. Everything in the
    /// batch describes work that actually happened; keeping the record of it is
    /// strictly better than throwing it away.
    ///
    /// The exception: when the `before_commit` hook fails, the bytes are not known to be
    /// durable, so the rows roll back and the next run copies those files again.
    fn drop(&mut self) {
        if self.open {
            let durable = self.before_commit.is_none_or(|hook| hook().is_ok());
            let end = if durable { "COMMIT" } else { "ROLLBACK" };
            self.conn.execute_batch(end).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::files::{FileWrite, upsert};
    use crate::store::flows;
    use nodh_core::meta::{EntryKind, FileState, Meta};
    use std::path::Path;

    fn meta() -> Meta {
        Meta {
            size: 1,
            mtime_ns: 1,
            ctime_ns: 1,
            btime_ns: None,
            atime_ns: 1,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 1,
            ino: 1,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    fn seeded() -> (Connection, i64) {
        let (conn, src, dst) = flows::tests::seeded();
        let flow_id = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        (conn, flow_id)
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM files", [], |r| r.get(0))
            .unwrap()
    }

    fn put(batch: &mut Batch<'_>, flow_id: i64, rel: &str) {
        let meta = meta();
        let conn = batch.begin().unwrap();
        upsert(
            conn,
            &FileWrite {
                flow_id,
                rel_path: Path::new(rel),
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
        batch.done().unwrap();
    }

    #[test]
    fn rows_become_visible_once_the_batch_is_flushed() {
        let (conn, flow_id) = seeded();
        let mut batch = Batch::new(&conn);

        put(&mut batch, flow_id, "a.txt");
        put(&mut batch, flow_id, "b.txt");
        batch.flush().unwrap();

        assert_eq!(count(&conn), 2);
    }

    #[test]
    fn dropping_an_open_batch_commits_rather_than_discarding() {
        // The rows describe files that are already on the destination. Rolling back
        // would make the next run copy every one of them again.
        let (conn, flow_id) = seeded();
        {
            let mut batch = Batch::new(&conn);
            put(&mut batch, flow_id, "a.txt");
        }
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn flushing_twice_is_not_an_error() {
        let (conn, _) = seeded();
        let mut batch = Batch::new(&conn);
        batch.flush().unwrap();
        batch.flush().unwrap();
    }

    #[test]
    fn a_full_batch_commits_itself() {
        let (conn, flow_id) = seeded();
        let mut batch = Batch::new(&conn);
        for i in 0..MAX_ROWS {
            put(&mut batch, flow_id, &format!("f{i}.txt"));
        }
        // No explicit flush: the row count alone must have closed the transaction.
        assert_eq!(count(&conn), i64::try_from(MAX_ROWS).unwrap());
    }

    #[test]
    fn done_reports_which_call_committed() {
        // What the journal keys on: it may only append lines describing rows that are
        // already durable locally.
        let (conn, flow_id) = seeded();
        let mut batch = Batch::new(&conn);

        for i in 0..MAX_ROWS - 1 {
            let meta = meta();
            let c = batch.begin().unwrap();
            upsert(
                c,
                &FileWrite {
                    flow_id,
                    rel_path: Path::new(&format!("f{i}.txt")),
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
            assert!(!batch.done().unwrap(), "row {i} must not have committed");
        }

        let meta = meta();
        let c = batch.begin().unwrap();
        upsert(
            c,
            &FileWrite {
                flow_id,
                rel_path: Path::new("last.txt"),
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
        assert!(batch.done().unwrap(), "the thousandth row closes the batch");
    }

    #[test]
    fn the_before_commit_hook_runs_once_per_commit() {
        let (conn, flow_id) = seeded();
        let calls = std::cell::Cell::new(0);
        let hook = || {
            calls.set(calls.get() + 1);
            Ok(())
        };
        let mut batch = Batch::with_before_commit(&conn, &hook);

        put(&mut batch, flow_id, "a.txt");
        put(&mut batch, flow_id, "b.txt");
        batch.flush().unwrap();
        batch.flush().unwrap();

        assert_eq!(
            calls.get(),
            1,
            "one commit, one hook call; an idle flush runs none"
        );
        assert_eq!(count(&conn), 2);
    }

    #[test]
    fn a_failing_before_commit_hook_blocks_the_commit() {
        let (conn, flow_id) = seeded();
        let hook = || {
            Err(NodhError::Validation {
                message: "flush failed".to_owned(),
            })
        };
        {
            let mut batch = Batch::with_before_commit(&conn, &hook);
            put(&mut batch, flow_id, "a.txt");
            assert!(batch.flush().is_err());
        }
        assert_eq!(
            count(&conn),
            0,
            "rows must not outlive bytes that were not flushed"
        );
    }
}
