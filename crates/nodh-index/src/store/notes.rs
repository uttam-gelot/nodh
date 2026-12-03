//! Queries against `file_notes` — one freeform note a user attaches to a tracked
//! file or directory entry.
//!
//! Keyed on `files.id` for the same reason as [`crate::store::tags`]: it is what
//! [`crate::store::files::upsert`] keeps stable across rescans of the same path.

use crate::models::like_pattern;
use nodh_core::{NodhError, Result, time};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use std::collections::{HashMap, HashSet};

/// Sets a file's note, replacing whatever was there.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the write fails.
pub fn set(conn: &Connection, file_id: i64, body: &str) -> Result<()> {
    let now = time::now_rfc3339();
    conn.execute(
        "INSERT INTO file_notes (file_id, body, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT (file_id) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
        params![file_id, body, now],
    )
    .map_err(|e| NodhError::catalog("notes_set", e))?;
    Ok(())
}

/// Reads a file's note, or `None` if it has none.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn get(conn: &Connection, file_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT body FROM file_notes WHERE file_id = ?1",
        params![file_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("notes_get", e))
}

/// Every note body for the given file ids.
///
/// Used by browse/listing surfaces so a large result set does not issue one note
/// query per displayed file.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list_for_files(conn: &Connection, file_ids: &[i64]) -> Result<HashMap<i64, String>> {
    let mut result = HashMap::new();
    if file_ids.is_empty() {
        return Ok(result);
    }

    let placeholders = vec!["?"; file_ids.len()].join(",");
    let sql = format!("SELECT file_id, body FROM file_notes WHERE file_id IN ({placeholders})");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("notes_list_for_files_prepare", e))?;
    let rows = stmt
        .query_map(params_from_iter(file_ids.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| NodhError::catalog("notes_list_for_files", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("notes_list_for_files_map", e))?;

    for (file_id, body) in rows {
        result.insert(file_id, body);
    }
    Ok(result)
}

/// Removes a file's note.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the file had no note, or [`NodhError::Catalog`] if
/// the delete fails.
pub fn unset(conn: &Connection, file_id: i64) -> Result<()> {
    let changed = conn
        .execute(
            "DELETE FROM file_notes WHERE file_id = ?1",
            params![file_id],
        )
        .map_err(|e| NodhError::catalog("notes_unset", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "note",
            id: file_id.to_string(),
        });
    }
    Ok(())
}

/// Ids of every file whose note contains `substr`, case-insensitive. Backs
/// `nodh find`'s free-text query and `--note-contains`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_file_ids_containing(conn: &Connection, substr: &str) -> Result<HashSet<i64>> {
    let pattern = like_pattern(substr);

    let mut stmt = conn
        .prepare_cached(
            "SELECT file_id FROM file_notes WHERE lower(body) LIKE lower(?1) ESCAPE '\\'",
        )
        .map_err(|e| NodhError::catalog("notes_find_file_ids_prepare", e))?;
    let ids = stmt
        .query_map(params![pattern], |row| row.get(0))
        .map_err(|e| NodhError::catalog("notes_find_file_ids", e))?
        .collect::<rusqlite::Result<HashSet<i64>>>()
        .map_err(|e| NodhError::catalog("notes_find_file_ids_map", e))?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{files, flows};
    use nodh_core::meta::{EntryKind, FileState, Meta};
    use std::path::Path;

    fn meta() -> Meta {
        Meta {
            size: 4096,
            mtime_ns: 1_700_000_000_000_000_000,
            ctime_ns: 1_700_000_000_000_000_001,
            btime_ns: Some(1_600_000_000_000_000_000),
            atime_ns: 1_700_000_000_000_000_002,
            mode: 0o100_644,
            uid: 501,
            gid: 20,
            flags: 0,
            dev: 16_777_233,
            ino: 12_345_678,
            nlink: 1,
            xattrs: Vec::new(),
            acl: None,
            win_attrs: None,
        }
    }

    fn seeded_file(tag: &str) -> (Connection, i64) {
        let (conn, src, dst) = flows::tests::seeded();
        let flow_id = flows::insert(&conn, &flows::tests::flow(tag, src, dst)).unwrap();
        let meta = meta();
        let id = files::upsert(
            &conn,
            &files::FileWrite {
                flow_id,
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
        (conn, id)
    }

    #[test]
    fn a_note_round_trips() {
        let (conn, id) = seeded_file("round");
        set(&conn, id, "blurry, reshoot").unwrap();
        assert_eq!(get(&conn, id).unwrap().as_deref(), Some("blurry, reshoot"));
    }

    #[test]
    fn setting_a_note_twice_replaces_it() {
        let (conn, id) = seeded_file("replace");
        set(&conn, id, "first").unwrap();
        set(&conn, id, "second").unwrap();
        assert_eq!(get(&conn, id).unwrap().as_deref(), Some("second"));
    }

    #[test]
    fn list_for_files_returns_only_saved_notes() {
        let (conn, first_id) = seeded_file("list-first");
        let second_id = {
            let meta = meta();
            files::upsert(
                &conn,
                &files::FileWrite {
                    flow_id: 1,
                    rel_path: Path::new("b.txt"),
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
            .unwrap()
        };
        set(&conn, first_id, "first note").unwrap();

        let notes = list_for_files(&conn, &[first_id, second_id]).unwrap();

        assert_eq!(notes.get(&first_id).map(String::as_str), Some("first note"));
        assert!(!notes.contains_key(&second_id));
    }

    #[test]
    fn an_unset_note_reads_as_none() {
        let (conn, id) = seeded_file("none");
        assert_eq!(get(&conn, id).unwrap(), None);
    }

    #[test]
    fn unsetting_a_missing_note_is_not_found() {
        let (conn, id) = seeded_file("missing");
        assert_eq!(unset(&conn, id).unwrap_err().exit_code(), 5);
    }

    #[test]
    fn find_file_ids_containing_is_case_insensitive() {
        let (conn, id) = seeded_file("search");
        set(&conn, id, "Blurry, reshoot").unwrap();
        assert_eq!(
            find_file_ids_containing(&conn, "blurry").unwrap(),
            HashSet::from([id])
        );
        assert!(find_file_ids_containing(&conn, "sharp").unwrap().is_empty());
    }

    #[test]
    fn a_percent_in_the_query_is_matched_literally() {
        let (conn, id) = seeded_file("wildcard");
        set(&conn, id, "100% done").unwrap();
        assert_eq!(
            find_file_ids_containing(&conn, "100%").unwrap(),
            HashSet::from([id])
        );
        // Without escaping, "100%" as a LIKE pattern would also match "100x done" —
        // confirm it does not.
        assert!(find_file_ids_containing(&conn, "100x").unwrap().is_empty());
    }

    #[test]
    fn removing_the_file_cascades_its_note() {
        let (conn, id) = seeded_file("cascade");
        set(&conn, id, "gone soon").unwrap();
        files::delete_row(&conn, id).unwrap();
        assert_eq!(get(&conn, id).unwrap(), None);
    }
}
