//! Queries against `file_tags` — short keyword tags a user attaches to a tracked
//! file or directory entry.
//!
//! Keyed on `files.id`, not on `(flow_id, rel_path)` directly: the id is what
//! [`crate::store::files::upsert`] keeps stable across rescans of the same path, so a
//! tag put on a file survives future backup runs rather than needing to be re-applied.

use crate::models::like_pattern;
use nodh_core::{NodhError, Result, time};
use rusqlite::{Connection, params, params_from_iter};
use std::collections::{HashMap, HashSet};

/// Attaches a tag to a file. Adding a tag it already has is a no-op, not an error —
/// unlike [`crate::store::settings::set`], a tag is not a value with one meaning per
/// key, so there is nothing for a repeat `add` to overwrite.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the write fails.
pub fn add(conn: &Connection, file_id: i64, tag: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO file_tags (file_id, tag, created_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (file_id, tag) DO NOTHING",
        params![file_id, tag, time::now_rfc3339()],
    )
    .map_err(|e| NodhError::catalog("tags_add", e))?;
    Ok(())
}

/// Removes a tag from a file.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the file did not have that tag, or
/// [`NodhError::Catalog`] if the delete fails.
pub fn remove(conn: &Connection, file_id: i64, tag: &str) -> Result<()> {
    let changed = conn
        .execute(
            "DELETE FROM file_tags WHERE file_id = ?1 AND tag = ?2",
            params![file_id, tag],
        )
        .map_err(|e| NodhError::catalog("tags_remove", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "tag",
            id: tag.to_owned(),
        });
    }
    Ok(())
}

/// Every tag on one file, alphabetical.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list_for_file(conn: &Connection, file_id: i64) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare_cached("SELECT tag FROM file_tags WHERE file_id = ?1 ORDER BY tag")
        .map_err(|e| NodhError::catalog("tags_list_for_file_prepare", e))?;
    let rows = stmt
        .query_map(params![file_id], |row| row.get(0))
        .map_err(|e| NodhError::catalog("tags_list_for_file", e))?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(|e| NodhError::catalog("tags_list_for_file_map", e))?;
    Ok(rows)
}

/// Every tag on each of several files, batched into one query.
///
/// For rendering a `nodh ls`/`nodh find` table: fetching one row at a time per displayed
/// entry would be an query per row, which a listing of any size makes slow for no
/// reason the caller can see.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list_for_files(conn: &Connection, file_ids: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
    let mut result = HashMap::new();
    if file_ids.is_empty() {
        return Ok(result);
    }

    let placeholders = vec!["?"; file_ids.len()].join(",");
    let sql = format!(
        "SELECT file_id, tag FROM file_tags WHERE file_id IN ({placeholders}) ORDER BY file_id, tag"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("tags_list_for_files_prepare", e))?;
    let rows = stmt
        .query_map(params_from_iter(file_ids.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| NodhError::catalog("tags_list_for_files", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("tags_list_for_files_map", e))?;

    for (file_id, tag) in rows {
        result.entry(file_id).or_insert_with(Vec::new).push(tag);
    }
    Ok(result)
}

/// Ids of every file carrying **all** of `tags`. Backs `nodh find --tag`.
///
/// An empty `tags` matches nothing rather than everything — the caller only calls
/// this when at least one `--tag` was given, and "no filter" is a different case
/// (skip the call entirely) than "filter matched by zero tags".
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_file_ids(conn: &Connection, tags: &[String]) -> Result<HashSet<i64>> {
    if tags.is_empty() {
        return Ok(HashSet::new());
    }

    let placeholders = vec!["?"; tags.len()].join(",");
    let sql = format!(
        "SELECT file_id FROM file_tags WHERE tag IN ({placeholders})
         GROUP BY file_id HAVING COUNT(DISTINCT tag) = {}",
        tags.len()
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("tags_find_file_ids_prepare", e))?;
    let ids = stmt
        .query_map(params_from_iter(tags.iter()), |row| row.get(0))
        .map_err(|e| NodhError::catalog("tags_find_file_ids", e))?
        .collect::<rusqlite::Result<HashSet<i64>>>()
        .map_err(|e| NodhError::catalog("tags_find_file_ids_map", e))?;
    Ok(ids)
}

/// Ids of every file carrying a tag containing `substr`, case-insensitive. Backs
/// `nodh find`'s free-text query, so a bare `nodh find blurry` also matches a file tagged
/// "blurry" or noted "blurry" — not path alone.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_file_ids_containing(conn: &Connection, substr: &str) -> Result<HashSet<i64>> {
    let pattern = like_pattern(substr);
    let mut stmt = conn
        .prepare_cached("SELECT file_id FROM file_tags WHERE lower(tag) LIKE lower(?1) ESCAPE '\\'")
        .map_err(|e| NodhError::catalog("tags_find_file_ids_containing_prepare", e))?;
    let ids = stmt
        .query_map(params![pattern], |row| row.get(0))
        .map_err(|e| NodhError::catalog("tags_find_file_ids_containing", e))?
        .collect::<rusqlite::Result<HashSet<i64>>>()
        .map_err(|e| NodhError::catalog("tags_find_file_ids_containing_map", e))?;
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
    fn a_tag_round_trips() {
        let (conn, id) = seeded_file("round");
        add(&conn, id, "favorite").unwrap();
        assert_eq!(list_for_file(&conn, id).unwrap(), vec!["favorite"]);
    }

    #[test]
    fn adding_the_same_tag_twice_is_not_an_error() {
        let (conn, id) = seeded_file("dup");
        add(&conn, id, "favorite").unwrap();
        add(&conn, id, "favorite").unwrap();
        assert_eq!(list_for_file(&conn, id).unwrap(), vec!["favorite"]);
    }

    #[test]
    fn removing_an_unknown_tag_is_not_found() {
        let (conn, id) = seeded_file("unknown");
        assert_eq!(remove(&conn, id, "nope").unwrap_err().exit_code(), 5);
    }

    #[test]
    fn find_file_ids_requires_every_tag() {
        let (conn, id) = seeded_file("find");
        add(&conn, id, "favorite").unwrap();
        add(&conn, id, "raw").unwrap();

        assert_eq!(
            find_file_ids(&conn, &["favorite".to_owned()]).unwrap(),
            HashSet::from([id])
        );
        assert_eq!(
            find_file_ids(&conn, &["favorite".to_owned(), "raw".to_owned()]).unwrap(),
            HashSet::from([id])
        );
        assert!(
            find_file_ids(&conn, &["favorite".to_owned(), "missing".to_owned()])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn find_file_ids_containing_matches_a_tag_substring_case_insensitively() {
        let (conn, id) = seeded_file("substring");
        add(&conn, id, "Favorite").unwrap();

        assert_eq!(
            find_file_ids_containing(&conn, "favor").unwrap(),
            HashSet::from([id])
        );
        assert!(find_file_ids_containing(&conn, "nope").unwrap().is_empty());
    }

    #[test]
    fn removing_the_file_cascades_its_tags() {
        let (conn, id) = seeded_file("cascade");
        add(&conn, id, "favorite").unwrap();
        files::delete_row(&conn, id).unwrap();
        assert!(list_for_file(&conn, id).unwrap().is_empty());
    }
}
