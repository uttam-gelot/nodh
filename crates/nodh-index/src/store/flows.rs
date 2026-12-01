//! Queries against `flows`.

use crate::models::{FLOW_COLUMNS, FlowRow, path_to_bytes};
use nodh_core::{Flow, NodhError, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// Inserts a new flow and returns its primary key.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] if the name is in use, [`NodhError::Validation`] if
/// the pair is already flowing into the same destination prefix, or
/// [`NodhError::Catalog`] for any other failure.
pub fn insert(conn: &Connection, flow: &Flow) -> Result<i64> {
    ensure_name_free(conn, &flow.name, None)?;
    let excludes_json = serde_json::to_string(&flow.excludes)
        .map_err(|e| NodhError::catalog("flows_serialize_excludes", e))?;

    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO flows
                 (uuid, name, src_id, dst_id, dest_prefix, excludes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             RETURNING id",
        )
        .map_err(|e| NodhError::catalog("flows_insert_prepare", e))?;

    stmt.query_row(
        params![
            flow.uuid,
            flow.name,
            flow.src_id,
            flow.dst_id,
            path_to_bytes(&flow.dest_prefix),
            excludes_json,
            flow.created_at,
        ],
        |row| row.get(0),
    )
    .map_err(|e| classify_conflict(e, flow))
}

/// Turns a constraint violation into the error that names the actual problem.
fn classify_conflict(err: rusqlite::Error, flow: &Flow) -> NodhError {
    let text = err.to_string();
    if text.contains("flows.name") {
        NodhError::NameTaken {
            entity: "flow",
            name: flow.name.clone(),
        }
    } else if text.contains("flows.src_id") || text.contains("flows.dest_prefix") {
        NodhError::Validation {
            message: format!(
                "those two locations already have a flow writing into \"{}\": give this \
                 one a different --prefix",
                flow.dest_prefix.display()
            ),
        }
    } else {
        NodhError::catalog("flows_insert", err)
    }
}

/// Fails with [`NodhError::NameTaken`] when another flow already uses `name`, ignoring
/// ASCII case.
///
/// Same reason as [`crate::store::locations::ensure_name_free`]: a flow name is typed
/// as a handle and was the default destination folder, and APFS is case-insensitive.
/// `except` is the row being renamed.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] on a clash, or [`NodhError::Catalog`] if the query fails.
pub fn ensure_name_free(conn: &Connection, name: &str, except: Option<i64>) -> Result<()> {
    let taken: Option<String> = conn
        .query_row(
            "SELECT name FROM flows
             WHERE name = ?1 COLLATE NOCASE AND id IS NOT ?2
             LIMIT 1",
            params![name, except],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| NodhError::catalog("flows_name_free", e))?;
    match taken {
        Some(existing) => Err(NodhError::NameTaken {
            entity: "flow",
            name: existing,
        }),
        None => Ok(()),
    }
}

/// Changes a flow's name.
///
/// `dest_prefix` is left alone on purpose. It was the name when the flow was added,
/// and existing backups live under it; moving them is a separate, much riskier job.
/// The run lock, the journals and the settings key on the uuid or the row id.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] if another flow uses the name (ignoring case),
/// [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if the write
/// fails.
pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    ensure_name_free(conn, name, Some(id))?;
    let changed = conn
        .execute(
            "UPDATE flows SET name = ?2 WHERE id = ?1",
            params![id, name],
        )
        .map_err(|e| {
            if e.to_string().contains("flows.name") {
                NodhError::NameTaken {
                    entity: "flow",
                    name: name.to_owned(),
                }
            } else {
                NodhError::catalog("flows_rename", e)
            }
        })?;
    not_found_if_unchanged(changed, id)
}

/// Replaces a flow's exclude patterns.
///
/// The next run reads the new list. A run already in progress keeps the list it
/// started with, because it loaded the flow before it began walking the source.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the write fails.
pub fn set_excludes(conn: &Connection, id: i64, excludes: &[String]) -> Result<()> {
    let excludes_json = serde_json::to_string(excludes)
        .map_err(|e| NodhError::catalog("flows_serialize_excludes", e))?;
    let changed = conn
        .execute(
            "UPDATE flows SET excludes = ?2 WHERE id = ?1",
            params![id, excludes_json],
        )
        .map_err(|e| NodhError::catalog("flows_set_excludes", e))?;
    not_found_if_unchanged(changed, id)
}

fn not_found_if_unchanged(changed: usize, id: i64) -> Result<()> {
    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "flow",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Looks a flow up by the name the user typed.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_by_name(conn: &Connection, name: &str) -> Result<Option<FlowRow>> {
    let sql = format!("SELECT {FLOW_COLUMNS} FROM flows WHERE name = ?1");
    conn.query_row(&sql, params![name], FlowRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("flows_find_by_name", e))
}

/// Requires a flow to exist, by name.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no flow has that name, or [`NodhError::Catalog`] if
/// the query fails.
pub fn require_by_name(conn: &Connection, name: &str) -> Result<FlowRow> {
    find_by_name(conn, name)?.ok_or_else(|| NodhError::NotFound {
        entity: "flow",
        id: name.to_owned(),
    })
}

/// Lists every flow, in creation order.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(conn: &Connection) -> Result<Vec<FlowRow>> {
    let sql = format!("SELECT {FLOW_COLUMNS} FROM flows ORDER BY id");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("flows_list_prepare", e))?;
    let rows = stmt
        .query_map([], FlowRow::from_row)
        .map_err(|e| NodhError::catalog("flows_list", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("flows_list_map", e))?;
    Ok(rows)
}

/// The name of one flow using `location_id` at either end, if any.
///
/// Used to turn a blocked `nodh location rm` into a message naming the flow that is in
/// the way, rather than a bare foreign-key error.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn first_using(conn: &Connection, location_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT name FROM flows WHERE src_id = ?1 OR dst_id = ?1 ORDER BY id LIMIT 1",
        params![location_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("flows_first_using", e))
}

/// Every flow whose destination is `location_id`, in creation order.
///
/// Dst-side only, unlike [`first_using`] — this resolves "what should run when this
/// location shows up," where a location used only as a source is not a target.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list_by_dst(conn: &Connection, location_id: i64) -> Result<Vec<FlowRow>> {
    let sql = format!("SELECT {FLOW_COLUMNS} FROM flows WHERE dst_id = ?1 ORDER BY id");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("flows_list_by_dst_prepare", e))?;
    let rows = stmt
        .query_map(params![location_id], FlowRow::from_row)
        .map_err(|e| NodhError::catalog("flows_list_by_dst", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("flows_list_by_dst_map", e))?;
    Ok(rows)
}

/// Removes a flow and, by cascade, every file and run row belonging to it.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the delete fails.
pub fn remove(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn
        .execute("DELETE FROM flows WHERE id = ?1", params![id])
        .map_err(|e| NodhError::catalog("flows_remove", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "flow",
            id: id.to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::locations;
    use crate::{connection::open_in_memory, migrate};
    use std::path::PathBuf;

    /// A connection with two locations registered, returning their ids.
    pub(crate) fn seeded() -> (Connection, i64, i64) {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let src =
            locations::insert(&conn, &locations::tests::location("docs", "/Users/u/Docs")).unwrap();
        let dst =
            locations::insert(&conn, &locations::tests::location("hdd", "/Volumes/HDD")).unwrap();
        (conn, src, dst)
    }

    pub(crate) fn flow(name: &str, src_id: i64, dst_id: i64) -> Flow {
        Flow {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            src_id,
            dst_id,
            dest_prefix: PathBuf::from(name),
            excludes: Vec::new(),
            created_at: "2026-08-07T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn a_flow_round_trips_including_its_excludes() {
        let (conn, src, dst) = seeded();
        let mut f = flow("nightly", src, dst);
        f.excludes = vec!["*.tmp".to_owned(), "node_modules/**".to_owned()];
        insert(&conn, &f).unwrap();

        let found = find_by_name(&conn, "nightly").unwrap().unwrap();
        assert_eq!(found.flow, f);
    }

    #[test]
    fn a_rename_keeps_the_uuid_and_the_destination_folder() {
        let (conn, src, dst) = seeded();
        let id = insert(&conn, &flow("nightly", src, dst)).unwrap();

        rename(&conn, id, "Nightly docs").unwrap();

        let found = find_by_name(&conn, "Nightly docs").unwrap().unwrap();
        assert_eq!(found.id, id);
        assert_eq!(found.flow.uuid, "uuid-nightly");
        assert_eq!(found.flow.dest_prefix, PathBuf::from("nightly"));
    }

    #[test]
    fn a_flow_rename_onto_another_name_is_refused_even_in_another_case() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("Nightly", src, dst)).unwrap();
        let id = insert(&conn, &flow("weekly", dst, src)).unwrap();

        let err = rename(&conn, id, "nightly").unwrap_err();
        assert!(
            matches!(&err, NodhError::NameTaken { name, .. } if name == "Nightly"),
            "{err:?}"
        );
    }

    #[test]
    fn excludes_can_be_replaced() {
        let (conn, src, dst) = seeded();
        let id = insert(&conn, &flow("nightly", src, dst)).unwrap();

        set_excludes(&conn, id, &["*.tmp".to_owned()]).unwrap();
        assert_eq!(
            find_by_name(&conn, "nightly")
                .unwrap()
                .unwrap()
                .flow
                .excludes,
            ["*.tmp"]
        );

        set_excludes(&conn, id, &[]).unwrap();
        assert!(
            find_by_name(&conn, "nightly")
                .unwrap()
                .unwrap()
                .flow
                .excludes
                .is_empty()
        );
    }

    #[test]
    fn editing_a_missing_flow_is_not_found() {
        let (conn, _, _) = seeded();
        assert!(matches!(
            rename(&conn, 99, "x"),
            Err(NodhError::NotFound { .. })
        ));
        assert!(matches!(
            set_excludes(&conn, 99, &[]),
            Err(NodhError::NotFound { .. })
        ));
    }

    #[test]
    fn both_directions_between_two_locations_are_allowed() {
        // Directed by design: docs -> hdd and hdd -> docs are different flows with
        // separate file state, and there is nothing wrong with wanting both.
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("out", src, dst)).unwrap();
        insert(&conn, &flow("back", dst, src)).unwrap();
        assert_eq!(list(&conn).unwrap().len(), 2);
    }

    #[test]
    fn a_flow_from_a_location_to_itself_is_refused_by_the_schema() {
        // nodh-core's validate_pair is the first line of defence; this is the second,
        // so a caller that forgets to call it still cannot write the row.
        let (conn, src, _) = seeded();
        assert!(insert(&conn, &flow("selfie", src, src)).is_err());
    }

    #[test]
    fn a_duplicate_name_says_the_name_is_taken() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("nightly", src, dst)).unwrap();

        let mut clash = flow("nightly", dst, src);
        clash.uuid = "uuid-other".to_owned();
        let err = insert(&conn, &clash).unwrap_err();
        assert!(err.to_string().contains("flow named"), "{err}");
    }

    #[test]
    fn the_same_pair_may_not_write_into_the_same_prefix_twice() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("first", src, dst)).unwrap();

        let mut second = flow("second", src, dst);
        second.dest_prefix = PathBuf::from("first");
        let err = insert(&conn, &second).unwrap_err();
        assert!(err.to_string().contains("--prefix"), "{err}");
    }

    #[test]
    fn the_same_pair_may_write_into_different_prefixes() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("photos", src, dst)).unwrap();
        insert(&conn, &flow("videos", src, dst)).unwrap();
        assert_eq!(list(&conn).unwrap().len(), 2);
    }

    #[test]
    fn a_location_in_use_can_be_named_and_cannot_be_deleted() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("nightly", src, dst)).unwrap();

        assert_eq!(first_using(&conn, src).unwrap().as_deref(), Some("nightly"));
        assert_eq!(first_using(&conn, dst).unwrap().as_deref(), Some("nightly"));
        assert!(
            locations::remove(&conn, src).is_err(),
            "ON DELETE RESTRICT must block this"
        );
    }

    #[test]
    fn a_location_with_no_flows_is_removable() {
        let (conn, src, _) = seeded();
        assert_eq!(first_using(&conn, src).unwrap(), None);
        locations::remove(&conn, src).unwrap();
    }

    #[test]
    fn requiring_an_unknown_flow_is_not_found() {
        let (conn, _, _) = seeded();
        assert_eq!(require_by_name(&conn, "nope").unwrap_err().exit_code(), 5);
    }

    #[test]
    fn list_by_dst_finds_only_flows_targeting_that_location() {
        let (conn, src, dst) = seeded();
        insert(&conn, &flow("nightly", src, dst)).unwrap();
        insert(&conn, &flow("back", dst, src)).unwrap();

        let at_dst = list_by_dst(&conn, dst).unwrap();
        assert_eq!(at_dst.len(), 1);
        assert_eq!(at_dst[0].flow.name, "nightly");

        // src is a destination for "back", not for "nightly" — src-side use doesn't count.
        let at_src = list_by_dst(&conn, src).unwrap();
        assert_eq!(at_src.len(), 1);
        assert_eq!(at_src[0].flow.name, "back");
    }

    #[test]
    fn list_by_dst_on_an_unused_location_is_empty() {
        let (conn, src, _) = seeded();
        assert_eq!(list_by_dst(&conn, src).unwrap(), Vec::new());
    }
}
