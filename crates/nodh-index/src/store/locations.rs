//! Queries against `locations`.

use crate::models::{LOCATION_COLUMNS, LocationRow, i64_from_u64, path_to_bytes};
use nodh_core::{Location, NodhError, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// Inserts a new location and returns its primary key.
///
/// Deliberately an `INSERT`, not an upsert. Registering a place is a decision the user
/// makes once; silently updating an existing row would let `nodh location add` rename a
/// location by accident, and the two `UNIQUE` constraints exist to say so out loud.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] if the name is in use, [`NodhError::LocationExists`]
/// if the path is already registered, or [`NodhError::Catalog`] for any other failure.
pub fn insert(conn: &Connection, location: &Location) -> Result<i64> {
    ensure_name_free(conn, &location.name, None)?;
    let caps_json = serde_json::to_string(&location.caps)
        .map_err(|e| NodhError::catalog("locations_serialize_caps", e))?;
    let s3_config_json = location
        .s3
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| NodhError::catalog("locations_serialize_s3_config", e))?;

    let mut stmt = conn
        .prepare_cached(
            "INSERT INTO locations
                 (uuid, name, kind, path, volume_id, caps_json, probed_at, created_at, \
                  s3_config_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             RETURNING id",
        )
        .map_err(|e| NodhError::catalog("locations_insert_prepare", e))?;

    stmt.query_row(
        params![
            location.uuid,
            location.name,
            location.kind.as_str(),
            path_to_bytes(&location.path),
            location.volume_id,
            caps_json,
            location.probed_at,
            location.created_at,
            s3_config_json,
        ],
        |row| row.get(0),
    )
    .map_err(|e| classify_conflict(e, location))
}

/// Turns a `UNIQUE` violation into the error that names the actual problem.
///
/// `rusqlite` reports both collisions as the same constraint error, and "constraint
/// failed" tells the user nothing about which of the two names or paths clashed.
fn classify_conflict(err: rusqlite::Error, location: &Location) -> NodhError {
    let text = err.to_string();
    if text.contains("locations.name") {
        NodhError::NameTaken {
            entity: "location",
            name: location.name.clone(),
        }
    } else if text.contains("locations.path") || text.contains("locations.kind") {
        NodhError::LocationExists {
            path: location.path.clone(),
            name: location.name.clone(),
        }
    } else {
        NodhError::catalog("locations_insert", err)
    }
}

/// Fails with [`NodhError::NameTaken`] when another location already uses `name`,
/// ignoring ASCII case.
///
/// `UNIQUE` on the column is case-sensitive, but a name becomes a directory, and the
/// default APFS volume treats `Drive` and `drive` as one directory. `except` is the
/// row being renamed, so a case-only rename of a row to itself is allowed.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] on a clash, or [`NodhError::Catalog`] if the query fails.
pub fn ensure_name_free(conn: &Connection, name: &str, except: Option<i64>) -> Result<()> {
    let taken: Option<String> = conn
        .query_row(
            "SELECT name FROM locations
             WHERE name = ?1 COLLATE NOCASE AND id IS NOT ?2
             LIMIT 1",
            params![name, except],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| NodhError::catalog("locations_name_free", e))?;
    match taken {
        Some(existing) => Err(NodhError::NameTaken {
            entity: "location",
            name: existing,
        }),
        None => Ok(()),
    }
}

/// Changes a location's name.
///
/// Only the catalog row changes. The drive marker, the journals and the settings all
/// key on the uuid or the row id, so nothing on a destination has to be rewritten.
///
/// # Errors
///
/// Returns [`NodhError::NameTaken`] if another location uses the name (ignoring case),
/// [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if the write
/// fails.
pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    ensure_name_free(conn, name, Some(id))?;
    let changed = conn
        .execute(
            "UPDATE locations SET name = ?2 WHERE id = ?1",
            params![id, name],
        )
        .map_err(|e| {
            if e.to_string().contains("locations.name") {
                NodhError::NameTaken {
                    entity: "location",
                    name: name.to_owned(),
                }
            } else {
                NodhError::catalog("locations_rename", e)
            }
        })?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Looks a location up by the name the user typed.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_by_name(conn: &Connection, name: &str) -> Result<Option<LocationRow>> {
    let sql = format!("SELECT {LOCATION_COLUMNS} FROM locations WHERE name = ?1");
    conn.query_row(&sql, params![name], LocationRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("locations_find_by_name", e))
}

/// Looks a location up by its canonicalised path.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_by_path(conn: &Connection, path: &Path) -> Result<Option<LocationRow>> {
    let sql = format!("SELECT {LOCATION_COLUMNS} FROM locations WHERE path = ?1");
    conn.query_row(&sql, params![path_to_bytes(path)], LocationRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("locations_find_by_path", e))
}

/// Looks a location up by the stable identity carried in its `.nodh/location.json` —
/// not the catalog's own path or name.
///
/// This is the match `nodh devices` and `nodh backup --auto` exist to make: a mounted
/// volume names itself by this UUID, and comparing it against the catalog is how a
/// path under `/Volumes` becomes "this is `hdd`, at generation 7" rather than just a
/// directory. `Ok(None)` on no match is a routine "not registered" answer, not a
/// broken invariant — a lot of what gets mounted was never a `nodh` destination at all.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn find_by_uuid(conn: &Connection, uuid: &str) -> Result<Option<LocationRow>> {
    let sql = format!("SELECT {LOCATION_COLUMNS} FROM locations WHERE uuid = ?1");
    conn.query_row(&sql, params![uuid], LocationRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("locations_find_by_uuid", e))
}

/// Requires a location to exist, by primary key.
///
/// This is how a flow resolves its two ends. Doing it as a query rather than by loading
/// every location and searching in memory matters once a machine has more than a
/// handful registered, and it is the lookup `flows` reaches for on every resolution.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no location has that id — which, given the foreign
/// keys on `flows`, means the catalog is inconsistent — or [`NodhError::Catalog`] if the
/// query fails.
pub fn require_by_id(conn: &Connection, id: i64) -> Result<LocationRow> {
    let sql = format!("SELECT {LOCATION_COLUMNS} FROM locations WHERE id = ?1");
    conn.query_row(&sql, params![id], LocationRow::from_row)
        .optional()
        .map_err(|e| NodhError::catalog("locations_require_by_id", e))?
        .ok_or_else(|| NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        })
}

/// Requires a location to exist, by name.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no location has that name, or
/// [`NodhError::Catalog`] if the query fails.
pub fn require_by_name(conn: &Connection, name: &str) -> Result<LocationRow> {
    find_by_name(conn, name)?.ok_or_else(|| NodhError::NotFound {
        entity: "location",
        id: name.to_owned(),
    })
}

/// Lists every registered location, in registration order.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn list(conn: &Connection) -> Result<Vec<LocationRow>> {
    let sql = format!("SELECT {LOCATION_COLUMNS} FROM locations ORDER BY id");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| NodhError::catalog("locations_list_prepare", e))?;
    let rows = stmt
        .query_map([], LocationRow::from_row)
        .map_err(|e| NodhError::catalog("locations_list", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| NodhError::catalog("locations_list_map", e))?;
    Ok(rows)
}

/// Replaces the probed capabilities of an existing location.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the write fails.
pub fn update_caps(
    conn: &Connection,
    id: i64,
    caps: &nodh_core::LocationCaps,
    probed_at: &str,
) -> Result<()> {
    let caps_json = serde_json::to_string(caps)
        .map_err(|e| NodhError::catalog("locations_serialize_caps", e))?;
    let changed = conn
        .execute(
            "UPDATE locations SET caps_json = ?2, probed_at = ?3 WHERE id = ?1",
            params![id, caps_json, probed_at],
        )
        .map_err(|e| NodhError::catalog("locations_update_caps", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Records the platform volume UUID probed for a location.
///
/// Separate from [`update_caps`] rather than folded into it: a volume UUID is not a
/// filesystem capability, and a caller re-probing capabilities alone should not have
/// to supply an unrelated value it may not have measured.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the write fails.
pub fn update_volume_id(conn: &Connection, id: i64, volume_id: Option<&str>) -> Result<()> {
    let changed = conn
        .execute(
            "UPDATE locations SET volume_id = ?2 WHERE id = ?1",
            params![id, volume_id],
        )
        .map_err(|e| NodhError::catalog("locations_update_volume_id", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Reads how many index snapshots this machine believes it has written to a location.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the query fails.
pub fn generation(conn: &Connection, id: i64) -> Result<u64> {
    conn.query_row(
        "SELECT generation FROM locations WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("locations_generation", e))?
    .ok_or_else(|| NodhError::NotFound {
        entity: "location",
        id: id.to_string(),
    })
}

/// Records which snapshot was last written to a location, and at which generation.
///
/// Both halves together, never one at a time: a generation without the identifier that
/// goes with it is a number the reconcile protocol cannot trust, because two machines
/// reach the same number over unrelated content and only the identifier tells them apart.
///
/// `None` for a snapshot that carries no identifier — one written by a build from before
/// there was one. That is a real state and it reads as "cannot compare", which is the
/// honest answer; a placeholder string would be a value two machines could both mint and
/// then mistake for agreement.
///
/// Written *after* the destination's own `location.json` has been updated, never
/// before: the two can disagree only in the direction where the drive is ahead, and a
/// drive that is ahead of this machine is the case the reconcile protocol resolves by
/// adopting the drive — which, when the contents are identical, costs nothing.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the write fails.
pub fn set_snapshot(
    conn: &Connection,
    id: i64,
    generation: u64,
    snapshot_id: Option<&str>,
) -> Result<()> {
    let changed = conn
        .execute(
            "UPDATE locations SET generation = ?2, snapshot_id = ?3 WHERE id = ?1",
            params![id, generation, snapshot_id],
        )
        .map_err(|e| NodhError::catalog("locations_set_snapshot", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// Removes a location.
///
/// The `ON DELETE RESTRICT` on `flows` means this fails while any flow still refers to
/// it. Callers report that as [`NodhError::LocationInUse`]; see
/// [`crate::store::flows::first_using`] for the flow name to put in the message.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the id does not exist, or [`NodhError::Catalog`] if
/// the delete fails — including when a flow still references the row.
pub fn remove(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn
        .execute("DELETE FROM locations WHERE id = ?1", params![id])
        .map_err(|e| NodhError::catalog("locations_remove", e))?;

    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// A drive's size and free space, as last measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSpace {
    /// Size of the drive, in bytes.
    pub total: u64,
    /// Space this user could write, in bytes.
    pub free: u64,
    /// When it was measured, RFC 3339.
    pub seen_at: String,
}

/// Saves a measurement of a Location's drive, replacing the one before. A drive cannot
/// be measured while it is unplugged, so the saved one is what the app shows then.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if no Location has this id, or
/// [`NodhError::Catalog`] if the update fails.
pub fn record_space(
    conn: &Connection,
    id: i64,
    total: u64,
    free: u64,
    seen_at: &str,
) -> Result<()> {
    let changed = conn
        .execute(
            "UPDATE locations SET space_total = ?2, space_free = ?3, space_seen_at = ?4
              WHERE id = ?1",
            params![id, i64_from_u64(total), i64_from_u64(free), seen_at],
        )
        .map_err(|e| NodhError::catalog("locations_record_space", e))?;
    if changed == 0 {
        return Err(NodhError::NotFound {
            entity: "location",
            id: id.to_string(),
        });
    }
    Ok(())
}

/// The last saved measurement of a Location's drive, or `None` if it was never measured.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn saved_space(conn: &Connection, id: i64) -> Result<Option<SavedSpace>> {
    conn.query_row(
        "SELECT space_total, space_free, space_seen_at FROM locations WHERE id = ?1",
        params![id],
        |row| {
            Ok(
                match (
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ) {
                    (Some(total), Some(free), Some(seen_at)) => Some(SavedSpace {
                        total: u64::try_from(total).unwrap_or(0),
                        free: u64::try_from(free).unwrap_or(0),
                        seen_at,
                    }),
                    _ => None,
                },
            )
        },
    )
    .optional()
    .map(Option::flatten)
    .map_err(|e| NodhError::catalog("locations_saved_space", e))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{connection::open_in_memory, migrate};
    use nodh_core::{LocationCaps, LocationKind};
    #[cfg(all(test, unix))]
    use std::ffi::OsStr;
    #[cfg(all(test, unix))]
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    fn seeded() -> Connection {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn
    }

    pub(crate) fn location(name: &str, path: &str) -> Location {
        Location {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            kind: LocationKind::Local,
            path: PathBuf::from(path),
            volume_id: None,
            caps: LocationCaps::default(),
            s3: None,
            probed_at: None,
            created_at: "2026-08-07T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn a_space_reading_is_saved_and_replaced_by_the_next_one() {
        let conn = seeded();
        let id = insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        assert_eq!(saved_space(&conn, id).unwrap(), None);

        record_space(&conn, id, 1_000, 400, "2026-12-01T00:00:00Z").unwrap();
        record_space(&conn, id, 1_000, 300, "2026-12-02T00:00:00Z").unwrap();

        assert_eq!(
            saved_space(&conn, id).unwrap(),
            Some(SavedSpace {
                total: 1_000,
                free: 300,
                seen_at: "2026-12-02T00:00:00Z".to_owned(),
            })
        );
        assert_eq!(
            record_space(&conn, 404, 1, 1, "t").unwrap_err().exit_code(),
            5
        );
    }

    #[test]
    fn a_rename_changes_only_the_name() {
        let conn = seeded();
        let id = insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();

        rename(&conn, id, "Work HDD").unwrap();

        let row = require_by_id(&conn, id).unwrap();
        assert_eq!(row.location.name, "Work HDD");
        assert_eq!(row.location.uuid, "uuid-hdd");
        assert!(find_by_name(&conn, "hdd").unwrap().is_none());
    }

    #[test]
    fn a_rename_onto_another_name_is_refused_even_in_another_case() {
        let conn = seeded();
        insert(&conn, &location("Drive", "/Volumes/A")).unwrap();
        let id = insert(&conn, &location("other", "/Volumes/B")).unwrap();

        for clash in ["Drive", "drive"] {
            let err = rename(&conn, id, clash).unwrap_err();
            assert!(
                matches!(&err, NodhError::NameTaken { name, .. } if name == "Drive"),
                "{clash}: {err:?}"
            );
        }
    }

    #[test]
    fn a_case_only_rename_of_the_same_row_is_allowed() {
        let conn = seeded();
        let id = insert(&conn, &location("drive", "/Volumes/A")).unwrap();
        rename(&conn, id, "Drive").unwrap();
        assert_eq!(require_by_id(&conn, id).unwrap().location.name, "Drive");
    }

    #[test]
    fn renaming_a_missing_row_is_not_found() {
        let conn = seeded();
        assert!(matches!(
            rename(&conn, 99, "x").unwrap_err(),
            NodhError::NotFound { .. }
        ));
    }

    #[test]
    fn insert_refuses_a_name_that_differs_only_in_case() {
        let conn = seeded();
        insert(&conn, &location("Drive", "/Volumes/A")).unwrap();
        let err = insert(&conn, &location("drive", "/Volumes/B")).unwrap_err();
        assert!(matches!(err, NodhError::NameTaken { .. }), "{err:?}");
    }

    #[test]
    fn a_location_round_trips_including_its_caps() {
        let conn = seeded();
        let mut loc = location("hdd", "/Volumes/HDD");
        loc.caps = LocationCaps {
            xattrs: true,
            posix_mode: true,
            fs_type: "apfs".to_owned(),
            ..LocationCaps::default()
        };
        insert(&conn, &loc).unwrap();

        let found = find_by_name(&conn, "hdd").unwrap().unwrap();
        assert_eq!(found.location, loc, "caps must survive the JSON column");
    }

    #[cfg(all(test, unix))]
    #[test]
    fn a_non_utf8_path_survives_the_blob_column() {
        let conn = seeded();
        let weird = PathBuf::from(OsStr::from_bytes(b"/Volumes/\xff\xfe"));
        let mut loc = location("odd", "/placeholder");
        loc.path.clone_from(&weird);
        insert(&conn, &loc).unwrap();

        assert_eq!(
            find_by_path(&conn, &weird).unwrap().unwrap().location.path,
            weird
        );
    }

    #[test]
    fn a_duplicate_name_says_the_name_is_taken() {
        let conn = seeded();
        insert(&conn, &location("hdd", "/Volumes/A")).unwrap();

        let mut clash = location("hdd", "/Volumes/B");
        clash.uuid = "uuid-other".to_owned();
        let err = insert(&conn, &clash).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("location named"), "{err}");
    }

    #[test]
    fn a_duplicate_path_says_the_place_is_registered() {
        // The two collisions have different fixes — pick another name, versus you
        // already have this one — so they must not report as the same error.
        let conn = seeded();
        insert(&conn, &location("first", "/Volumes/A")).unwrap();

        let mut clash = location("second", "/Volumes/A");
        clash.uuid = "uuid-other".to_owned();
        let err = insert(&conn, &clash).unwrap_err();
        assert!(err.to_string().contains("already registered"), "{err}");
    }

    #[test]
    fn caps_can_be_re_probed_in_place() {
        let conn = seeded();
        let id = insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        let caps = LocationCaps {
            xattrs: true,
            fs_type: "exfat".to_owned(),
            ..LocationCaps::default()
        };
        update_caps(&conn, id, &caps, "2026-08-08T00:00:00Z").unwrap();

        let found = find_by_name(&conn, "hdd").unwrap().unwrap();
        assert_eq!(found.location.caps, caps);
        assert_eq!(
            found.location.probed_at.as_deref(),
            Some("2026-08-08T00:00:00Z")
        );
    }

    #[test]
    fn a_new_location_starts_at_generation_zero_with_no_snapshot_id() {
        let conn = seeded();
        let id = insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        assert_eq!(generation(&conn, id).unwrap(), 0);

        let fresh = find_by_name(&conn, "hdd").unwrap().unwrap();
        assert_eq!(fresh.generation, 0);
        // Not `Some("")`. "Never snapshotted" has to be distinguishable from "snapshotted
        // under an empty identifier", or reconcile compares nothing against nothing and
        // calls the two sides equal.
        assert_eq!(fresh.snapshot_id, None);

        set_snapshot(&conn, id, 7, Some("snap-7")).unwrap();
        assert_eq!(generation(&conn, id).unwrap(), 7);
        let advanced = find_by_name(&conn, "hdd").unwrap().unwrap();
        assert_eq!(advanced.generation, 7);
        assert_eq!(advanced.snapshot_id.as_deref(), Some("snap-7"));
    }

    #[test]
    fn the_generation_of_an_unregistered_id_is_not_found() {
        let conn = seeded();
        assert_eq!(generation(&conn, 404).unwrap_err().exit_code(), 5);
        assert_eq!(
            set_snapshot(&conn, 404, 1, Some("x"))
                .unwrap_err()
                .exit_code(),
            5
        );
    }

    #[test]
    fn requiring_an_unknown_name_is_not_found() {
        let err = require_by_name(&seeded(), "nope").unwrap_err();
        assert_eq!(err.exit_code(), 5);
        assert!(err.to_string().contains("nope"), "{err}");
    }

    #[test]
    fn removing_an_unregistered_id_is_not_found() {
        assert_eq!(remove(&seeded(), 404).unwrap_err().exit_code(), 5);
    }

    #[test]
    fn list_returns_registrations_in_order() {
        let conn = seeded();
        insert(&conn, &location("a", "/Volumes/A")).unwrap();
        insert(&conn, &location("b", "/Volumes/B")).unwrap();
        let names: Vec<_> = list(&conn)
            .unwrap()
            .into_iter()
            .map(|r| r.location.name)
            .collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn a_location_can_be_found_by_its_uuid() {
        let conn = seeded();
        let loc = location("hdd", "/Volumes/HDD");
        insert(&conn, &loc).unwrap();

        let found = find_by_uuid(&conn, &loc.uuid).unwrap().unwrap();
        assert_eq!(found.location.name, "hdd");
    }

    #[test]
    fn an_unregistered_uuid_is_not_an_error() {
        let conn = seeded();
        assert_eq!(find_by_uuid(&conn, "no-such-uuid").unwrap(), None);
    }

    #[test]
    fn a_volume_id_can_be_recorded_and_cleared() {
        let conn = seeded();
        let id = insert(&conn, &location("hdd", "/Volumes/HDD")).unwrap();
        assert_eq!(
            find_by_name(&conn, "hdd")
                .unwrap()
                .unwrap()
                .location
                .volume_id,
            None
        );

        update_volume_id(&conn, id, Some("volume-uuid-1")).unwrap();
        assert_eq!(
            find_by_name(&conn, "hdd")
                .unwrap()
                .unwrap()
                .location
                .volume_id,
            Some("volume-uuid-1".to_owned())
        );

        update_volume_id(&conn, id, None).unwrap();
        assert_eq!(
            find_by_name(&conn, "hdd")
                .unwrap()
                .unwrap()
                .location
                .volume_id,
            None
        );
    }

    #[test]
    fn updating_the_volume_id_of_an_unregistered_id_is_not_found() {
        assert_eq!(
            update_volume_id(&seeded(), 404, Some("x"))
                .unwrap_err()
                .exit_code(),
            5
        );
    }

    #[test]
    fn an_unknown_kind_in_the_column_is_an_error_not_a_local_directory() {
        // Simulates a row written by a newer nodh. Reading it as `local` would point a
        // backup at a path that means something else entirely.
        let conn = seeded();
        insert(&conn, &location("future", "/Volumes/F")).unwrap();
        conn.execute(
            "UPDATE locations SET kind = 'gcs' WHERE name = 'future'",
            [],
        )
        .unwrap();

        assert!(find_by_name(&conn, "future").is_err());
    }

    #[test]
    fn an_s3_location_round_trips_including_its_config() {
        let conn = seeded();
        let mut loc = location("cloud", "s3://my-bucket/prefix");
        loc.kind = LocationKind::S3;
        loc.s3 = Some(nodh_core::S3Config {
            bucket: "my-bucket".to_owned(),
            endpoint: Some("https://s3.us-west-000.backblazeb2.com".to_owned()),
            region: Some("us-west-000".to_owned()),
            path_style: true,
            credential_env: "NODH_S3_BACKBLAZE_KEY".to_owned(),
        });
        insert(&conn, &loc).unwrap();

        let found = find_by_name(&conn, "cloud").unwrap().unwrap();
        assert_eq!(
            found.location, loc,
            "s3 config must survive the JSON column"
        );
    }
}
