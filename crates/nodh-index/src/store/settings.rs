//! Queries against `settings` — layered configuration at global, location, or flow
//! scope.
//!
//! Every function here takes `(location_id, flow_id)` as the scope, with both `None`
//! meaning global. Callers guarantee at most one is `Some` — the schema's own
//! `ck_settings__one_scope` backs that up, so a caller that got it wrong fails loudly
//! rather than writing a row with an undefined priority.

use nodh_core::{NodhError, Result, time};
use rusqlite::{Connection, OptionalExtension, params};

/// Sets a value at exactly one scope, replacing any previous value there.
///
/// Upsert, unlike [`crate::store::locations::insert`]/[`crate::store::flows::insert`]:
/// a setting is not a registration made once, it is a value a user expects to change
/// their mind about.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the write fails.
pub fn set(
    conn: &Connection,
    location_id: Option<i64>,
    flow_id: Option<i64>,
    key: &str,
    value: &str,
) -> Result<()> {
    let now = time::now_rfc3339();
    match (location_id, flow_id) {
        (None, None) => conn.execute(
            "INSERT INTO settings (location_id, flow_id, key, value, created_at)
             VALUES (NULL, NULL, ?1, ?2, ?3)
             ON CONFLICT (key) WHERE location_id IS NULL AND flow_id IS NULL
             DO UPDATE SET value = excluded.value, created_at = excluded.created_at",
            params![key, value, now],
        ),
        (Some(id), None) => conn.execute(
            "INSERT INTO settings (location_id, flow_id, key, value, created_at)
             VALUES (?1, NULL, ?2, ?3, ?4)
             ON CONFLICT (location_id, key) WHERE location_id IS NOT NULL
             DO UPDATE SET value = excluded.value, created_at = excluded.created_at",
            params![id, key, value, now],
        ),
        (None, Some(id)) => conn.execute(
            "INSERT INTO settings (location_id, flow_id, key, value, created_at)
             VALUES (NULL, ?1, ?2, ?3, ?4)
             ON CONFLICT (flow_id, key) WHERE flow_id IS NOT NULL
             DO UPDATE SET value = excluded.value, created_at = excluded.created_at",
            params![id, key, value, now],
        ),
        (Some(_), Some(_)) => {
            unreachable!("caller must not pass both a location and a flow scope")
        }
    }
    .map_err(|e| NodhError::catalog("settings_set", e))?;
    Ok(())
}

/// Reads the value set at exactly one scope, or `None` if nothing is set there.
///
/// Does not walk up to a narrower scope's parent — see [`resolve`] for that.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn get(
    conn: &Connection,
    location_id: Option<i64>,
    flow_id: Option<i64>,
    key: &str,
) -> Result<Option<String>> {
    match (location_id, flow_id) {
        (None, None) => conn
            .query_row(
                "SELECT value FROM settings
                  WHERE location_id IS NULL AND flow_id IS NULL AND key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| NodhError::catalog("settings_get_global", e)),
        (Some(id), None) => conn
            .query_row(
                "SELECT value FROM settings WHERE location_id = ?1 AND key = ?2",
                params![id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| NodhError::catalog("settings_get_location", e)),
        (None, Some(id)) => conn
            .query_row(
                "SELECT value FROM settings WHERE flow_id = ?1 AND key = ?2",
                params![id, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| NodhError::catalog("settings_get_flow", e)),
        (Some(_), Some(_)) => {
            unreachable!("caller must not pass both a location and a flow scope")
        }
    }
}

/// Resolves the effective value of `key` for a flow, in priority order: the flow's own
/// setting, then its destination location's, then global. `None` if none of the three
/// has a value.
///
/// `location_id` is the caller's choice of *which* location is relevant — a flow has
/// two, and this module has no opinion about which one a given key should walk through.
/// `nodh prune` passes the flow's destination, since that is the location a retention
/// window is really about.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if a lookup fails.
pub fn resolve(
    conn: &Connection,
    key: &str,
    flow_id: Option<i64>,
    location_id: Option<i64>,
) -> Result<Option<String>> {
    if let Some(id) = flow_id {
        if let Some(value) = get(conn, None, Some(id), key)? {
            return Ok(Some(value));
        }
    }
    if let Some(id) = location_id {
        if let Some(value) = get(conn, Some(id), None, key)? {
            return Ok(Some(value));
        }
    }
    get(conn, None, None, key)
}

/// Removes the value set at exactly one scope.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if nothing is set there, or [`NodhError::Catalog`] if
/// the delete fails.
pub fn unset(
    conn: &Connection,
    location_id: Option<i64>,
    flow_id: Option<i64>,
    key: &str,
) -> Result<()> {
    let changed = match (location_id, flow_id) {
        (None, None) => conn.execute(
            "DELETE FROM settings WHERE location_id IS NULL AND flow_id IS NULL AND key = ?1",
            params![key],
        ),
        (Some(id), None) => conn.execute(
            "DELETE FROM settings WHERE location_id = ?1 AND key = ?2",
            params![id, key],
        ),
        (None, Some(id)) => conn.execute(
            "DELETE FROM settings WHERE flow_id = ?1 AND key = ?2",
            params![id, key],
        ),
        (Some(_), Some(_)) => {
            unreachable!("caller must not pass both a location and a flow scope")
        }
    }
    .map_err(|e| NodhError::catalog("settings_unset", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "setting",
            id: key.to_owned(),
        });
    }
    Ok(())
}

/// Every key/value pair set at exactly one scope, ordered by key.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(
    conn: &Connection,
    location_id: Option<i64>,
    flow_id: Option<i64>,
) -> Result<Vec<(String, String)>> {
    let (sql, id) = match (location_id, flow_id) {
        (None, None) => (
            "SELECT key, value FROM settings
              WHERE location_id IS NULL AND flow_id IS NULL ORDER BY key",
            None,
        ),
        (Some(id), None) => (
            "SELECT key, value FROM settings WHERE location_id = ?1 ORDER BY key",
            Some(id),
        ),
        (None, Some(id)) => (
            "SELECT key, value FROM settings WHERE flow_id = ?1 ORDER BY key",
            Some(id),
        ),
        (Some(_), Some(_)) => {
            unreachable!("caller must not pass both a location and a flow scope")
        }
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| NodhError::catalog("settings_list_prepare", e))?;
    let map_row =
        |row: &rusqlite::Row<'_>| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
    let query = match id {
        Some(id) => stmt.query_map(params![id], map_row),
        None => stmt.query_map([], map_row),
    };
    let rows = query
        .map_err(|e| NodhError::catalog("settings_list", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("settings_list_map", e))?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{flows, locations};
    use crate::{connection::open_in_memory, migrate};

    fn seeded() -> (Connection, i64, i64) {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let loc =
            locations::insert(&conn, &locations::tests::location("hdd", "/Volumes/HDD")).unwrap();
        let (src, dst) = (
            locations::insert(&conn, &locations::tests::location("docs", "/Users/u/Docs")).unwrap(),
            loc,
        );
        let flow_id = flows::insert(&conn, &flows::tests::flow("nightly", src, dst)).unwrap();
        (conn, loc, flow_id)
    }

    #[test]
    fn each_scope_round_trips_independently() {
        let (conn, loc, flow) = seeded();
        set(&conn, None, None, "prune_days", "7").unwrap();
        set(&conn, Some(loc), None, "prune_days", "14").unwrap();
        set(&conn, None, Some(flow), "prune_days", "30").unwrap();

        assert_eq!(
            get(&conn, None, None, "prune_days").unwrap().as_deref(),
            Some("7")
        );
        assert_eq!(
            get(&conn, Some(loc), None, "prune_days")
                .unwrap()
                .as_deref(),
            Some("14")
        );
        assert_eq!(
            get(&conn, None, Some(flow), "prune_days")
                .unwrap()
                .as_deref(),
            Some("30")
        );
    }

    #[test]
    fn setting_the_same_key_twice_at_one_scope_replaces_it() {
        let (conn, _loc, _flow) = seeded();
        set(&conn, None, None, "prune_days", "7").unwrap();
        set(&conn, None, None, "prune_days", "9").unwrap();
        assert_eq!(
            get(&conn, None, None, "prune_days").unwrap().as_deref(),
            Some("9")
        );
    }

    #[test]
    fn an_unset_key_reads_as_none() {
        let (conn, loc, flow) = seeded();
        assert_eq!(get(&conn, None, None, "prune_days").unwrap(), None);
        assert_eq!(get(&conn, Some(loc), None, "prune_days").unwrap(), None);
        assert_eq!(get(&conn, None, Some(flow), "prune_days").unwrap(), None);
    }

    #[test]
    fn resolve_prefers_flow_then_location_then_global() {
        let (conn, loc, flow) = seeded();
        set(&conn, None, None, "prune_days", "7").unwrap();
        assert_eq!(
            resolve(&conn, "prune_days", Some(flow), Some(loc))
                .unwrap()
                .as_deref(),
            Some("7"),
            "global is the only value set, so it wins"
        );

        set(&conn, Some(loc), None, "prune_days", "14").unwrap();
        assert_eq!(
            resolve(&conn, "prune_days", Some(flow), Some(loc))
                .unwrap()
                .as_deref(),
            Some("14"),
            "location overrides global"
        );

        set(&conn, None, Some(flow), "prune_days", "30").unwrap();
        assert_eq!(
            resolve(&conn, "prune_days", Some(flow), Some(loc))
                .unwrap()
                .as_deref(),
            Some("30"),
            "flow overrides location"
        );
    }

    #[test]
    fn resolve_with_nothing_set_anywhere_is_none() {
        let (conn, loc, flow) = seeded();
        assert_eq!(
            resolve(&conn, "prune_days", Some(flow), Some(loc)).unwrap(),
            None
        );
    }

    #[test]
    fn unsetting_an_unknown_key_is_not_found() {
        let (conn, _loc, _flow) = seeded();
        assert_eq!(
            unset(&conn, None, None, "prune_days")
                .unwrap_err()
                .exit_code(),
            5
        );
    }

    #[test]
    fn unset_removes_only_that_scope() {
        let (conn, loc, _flow) = seeded();
        set(&conn, None, None, "prune_days", "7").unwrap();
        set(&conn, Some(loc), None, "prune_days", "14").unwrap();

        unset(&conn, Some(loc), None, "prune_days").unwrap();
        assert_eq!(get(&conn, Some(loc), None, "prune_days").unwrap(), None);
        assert_eq!(
            get(&conn, None, None, "prune_days").unwrap().as_deref(),
            Some("7"),
            "the global value must survive"
        );
    }

    #[test]
    fn list_returns_only_that_scopes_rows_in_key_order() {
        let (conn, loc, flow) = seeded();
        set(&conn, None, None, "z_key", "1").unwrap();
        set(&conn, None, None, "a_key", "2").unwrap();
        set(&conn, Some(loc), None, "prune_days", "14").unwrap();
        set(&conn, None, Some(flow), "prune_days", "30").unwrap();

        assert_eq!(
            list(&conn, None, None).unwrap(),
            vec![
                ("a_key".to_owned(), "2".to_owned()),
                ("z_key".to_owned(), "1".to_owned()),
            ]
        );
        assert_eq!(
            list(&conn, Some(loc), None).unwrap(),
            vec![("prune_days".to_owned(), "14".to_owned())]
        );
        assert_eq!(
            list(&conn, None, Some(flow)).unwrap(),
            vec![("prune_days".to_owned(), "30".to_owned())]
        );
    }

    #[test]
    fn removing_a_location_cascades_its_settings() {
        // Not `loc` from `seeded()` — that one is a flow's destination, and `ON DELETE
        // RESTRICT` on `flows` would refuse to remove it before the cascade is ever
        // exercised. A location no flow references is the case this test is for.
        let (conn, _loc, _flow) = seeded();
        let unused = locations::insert(
            &conn,
            &locations::tests::location("spare", "/Volumes/Spare"),
        )
        .unwrap();
        set(&conn, Some(unused), None, "prune_days", "14").unwrap();
        locations::remove(&conn, unused).unwrap();
        assert_eq!(list(&conn, Some(unused), None).unwrap(), Vec::new());
    }

    #[test]
    fn removing_a_flow_cascades_its_settings() {
        let (conn, _loc, flow) = seeded();
        set(&conn, None, Some(flow), "prune_days", "30").unwrap();
        flows::remove(&conn, flow).unwrap();
        assert_eq!(list(&conn, None, Some(flow)).unwrap(), Vec::new());
    }
}
