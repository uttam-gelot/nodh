//! Totals across every flow, for an overview of the whole catalog.
//!
//! The other modules scope each query to one flow. These do not, on purpose: the
//! Dashboard answers "how much is protected" for the whole catalog. Each row still
//! carries its `flow_id`, so a caller can split the totals by flow.

use crate::store::runs::{STATUS_COMPLETE, STATUS_RUNNING};
use nodh_core::meta::{EntryKind, FileState};
use nodh_core::{NodhError, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// One regular file, as much as an overview needs.
#[derive(Debug, Clone, Copy)]
pub struct FileSizeRow<'a> {
    /// The flow that tracks the file.
    pub flow_id: i64,
    /// The file's state.
    pub state: FileState,
    /// The path inside the flow, raw bytes. Read only for the file name extension.
    pub rel_path: &'a [u8],
    /// Size at the source, in bytes.
    pub size: i64,
}

/// Visits every regular file of every flow, one row at a time. Directories, links and
/// other entry kinds have no size worth counting, so they are skipped.
///
/// The rows are streamed, not collected: a catalog of a million files does not need a
/// million rows in memory to add them up.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails, or [`NodhError::Validation`] if a
/// row holds a state this build does not understand.
pub fn for_each_file_size(conn: &Connection, visit: &mut dyn FnMut(FileSizeRow<'_>)) -> Result<()> {
    let mut stmt = conn
        .prepare("SELECT flow_id, state, rel_path, size FROM files WHERE kind = ?1")
        .map_err(|e| NodhError::catalog("stats_files_prepare", e))?;
    let mut rows = stmt
        .query(params![EntryKind::File.as_i64()])
        .map_err(|e| NodhError::catalog("stats_files", e))?;

    while let Some(row) = rows
        .next()
        .map_err(|e| NodhError::catalog("stats_files_next", e))?
    {
        let read = || -> rusqlite::Result<(i64, i64, &[u8], i64)> {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get_ref(2)?.as_blob()?,
                row.get(3)?,
            ))
        };
        let (flow_id, raw_state, rel_path, size) =
            read().map_err(|e| NodhError::catalog("stats_files_map", e))?;
        let state = FileState::from_i64(raw_state).ok_or_else(|| NodhError::Validation {
            message: format!(
                "the index holds a files.state of {raw_state}, which this build does not \
                 understand: it was written by a newer nodh"
            ),
        })?;
        visit(FileSizeRow {
            flow_id,
            state,
            rel_path,
            size,
        });
    }
    Ok(())
}

/// A value that changes whenever the totals can have changed: a run started or
/// finished, or a flow was added or removed. A cache of the totals is still good while
/// this value is the same.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn change_marker(conn: &Connection) -> Result<String> {
    conn.query_row(
        "SELECT coalesce(max(id), 0),
                coalesce(max(finished_at), ''),
                (SELECT count(*) FROM runs WHERE status = ?1),
                (SELECT coalesce(group_concat(id), '') FROM flows)
           FROM runs",
        params![STATUS_RUNNING],
        |row| {
            Ok(format!(
                "{}|{}|{}|{}",
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    )
    .map_err(|e| NodhError::catalog("stats_change_marker", e))
}

/// When the latest complete operation of `kind` finished, across every flow.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn latest_complete(conn: &Connection, kind: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT max(finished_at) FROM runs WHERE kind = ?1 AND status = ?2",
        params![kind, STATUS_COMPLETE],
        |row| row.get::<_, Option<String>>(0),
    )
    .optional()
    .map(Option::flatten)
    .map_err(|e| NodhError::catalog("stats_latest_complete", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::files::{self, FileWrite};
    use crate::store::{flows, runs};
    use nodh_core::meta::Meta;
    use std::path::Path;

    fn meta(size: u64) -> Meta {
        Meta {
            size,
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
            xattrs: vec![],
            acl: None,
            win_attrs: None,
        }
    }

    fn put(
        conn: &Connection,
        flow_id: i64,
        rel: &str,
        kind: EntryKind,
        state: FileState,
        size: u64,
    ) {
        let meta = meta(size);
        files::upsert(
            conn,
            &FileWrite {
                flow_id,
                rel_path: Path::new(rel),
                kind,
                meta: &meta,
                state,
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
    }

    #[test]
    fn visits_regular_files_of_every_flow_and_skips_other_kinds() {
        let (conn, src, dst) = flows::tests::seeded();
        let a = flows::insert(&conn, &flows::tests::flow("a", src, dst)).unwrap();
        let b = flows::insert(&conn, &flows::tests::flow("b", src, dst)).unwrap();
        put(&conn, a, "x.jpg", EntryKind::File, FileState::Verified, 10);
        put(&conn, b, "y.pdf", EntryKind::File, FileState::Copied, 20);
        put(&conn, b, "dir", EntryKind::Dir, FileState::Copied, 4096);

        let mut seen = Vec::new();
        for_each_file_size(&conn, &mut |row| {
            seen.push((row.flow_id, row.state, row.rel_path.to_vec(), row.size));
        })
        .unwrap();
        seen.sort_by_key(|row| row.0);

        assert_eq!(
            seen,
            [
                (a, FileState::Verified, b"x.jpg".to_vec(), 10),
                (b, FileState::Copied, b"y.pdf".to_vec(), 20),
            ]
        );
    }

    #[test]
    fn the_change_marker_moves_when_a_run_starts_or_finishes() {
        let (conn, src, dst) = flows::tests::seeded();
        let a = flows::insert(&conn, &flows::tests::flow("a", src, dst)).unwrap();
        let empty = change_marker(&conn).unwrap();

        let run = runs::start(&conn, a, "laptop", "2026-08-07T10:00:00Z").unwrap();
        let started = change_marker(&conn).unwrap();
        assert_ne!(empty, started);

        runs::finish(&conn, run, STATUS_COMPLETE, "2026-08-07T10:05:00Z", 0, 0).unwrap();
        assert_ne!(started, change_marker(&conn).unwrap());
    }

    #[test]
    fn latest_complete_ignores_failed_runs_and_other_kinds() {
        let (conn, src, dst) = flows::tests::seeded();
        let a = flows::insert(&conn, &flows::tests::flow("a", src, dst)).unwrap();
        assert_eq!(latest_complete(&conn, runs::KIND_VERIFY).unwrap(), None);

        let ok =
            runs::start_kind(&conn, a, runs::KIND_VERIFY, "h", "2026-08-01T00:00:00Z").unwrap();
        runs::finish(&conn, ok, STATUS_COMPLETE, "2026-08-01T01:00:00Z", 0, 0).unwrap();
        let bad =
            runs::start_kind(&conn, a, runs::KIND_VERIFY, "h", "2026-08-02T00:00:00Z").unwrap();
        runs::finish(
            &conn,
            bad,
            runs::STATUS_FAILED,
            "2026-08-02T01:00:00Z",
            0,
            0,
        )
        .unwrap();
        let backup = runs::start(&conn, a, "h", "2026-08-03T00:00:00Z").unwrap();
        runs::finish(&conn, backup, STATUS_COMPLETE, "2026-08-03T01:00:00Z", 0, 0).unwrap();

        assert_eq!(
            latest_complete(&conn, runs::KIND_VERIFY)
                .unwrap()
                .as_deref(),
            Some("2026-08-01T01:00:00Z")
        );
    }
}
