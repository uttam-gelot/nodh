//! Forward-only schema migrations.
//!
//! Migrations are append-only and numbered. A migration that has shipped is never
//! edited and never renumbered — a mistake is fixed by adding another one. Version
//! tracking uses `PRAGMA user_version`, so no bookkeeping table is needed and the
//! version travels with the file.
//!
//! Migrations are embedded with `include_str!`, so the single binary carries its own
//! schema history and there is nothing to install alongside it.

use nodh_core::{NodhError, Result};
use rusqlite::Connection;

/// Every migration, in order. Append only; never reorder or edit a shipped entry.
const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_init", include_str!("../migrations/0001_init.sql")),
    (
        "0002_location_generation",
        include_str!("../migrations/0002_location_generation.sql"),
    ),
    (
        "0003_location_snapshot_id",
        include_str!("../migrations/0003_location_snapshot_id.sql"),
    ),
    (
        "0004_s3_location",
        include_str!("../migrations/0004_s3_location.sql"),
    ),
    (
        "0005_settings",
        include_str!("../migrations/0005_settings.sql"),
    ),
    (
        "0006_files_state_changed_at",
        include_str!("../migrations/0006_files_state_changed_at.sql"),
    ),
    (
        "0007_file_tags_notes",
        include_str!("../migrations/0007_file_tags_notes.sql"),
    ),
    (
        "0008_operation_history",
        include_str!("../migrations/0008_operation_history.sql"),
    ),
    (
        "0009_delete_source_operation_kind",
        include_str!("../migrations/0009_delete_source_operation_kind.sql"),
    ),
    (
        "0010_files_win_attrs",
        include_str!("../migrations/0010_files_win_attrs.sql"),
    ),
    (
        "0011_location_disk_space",
        include_str!("../migrations/0011_location_disk_space.sql"),
    ),
];

/// The schema version this binary expects after a full migration.
#[must_use]
pub fn latest_version() -> i64 {
    // The count is the version: migration N takes user_version from N-1 to N.
    i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX)
}

/// Applies every migration the database has not seen yet.
///
/// Each migration runs inside its own transaction together with the `user_version`
/// bump, so an interrupted upgrade leaves the database at the last *fully* applied
/// version rather than half-way through one.
///
/// Running this against an already-current database is a no-op, which is what makes
/// it safe to call on every open.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if a migration fails to apply. The database is left
/// at the last version that applied cleanly.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let current = user_version(conn)?;
    let latest = latest_version();

    if current > latest {
        return Err(NodhError::Catalog {
            op: "migrate",
            source: format!(
                "index is at schema version {current} but this build of nodh only \
                 understands up to {latest}; upgrade nodh rather than downgrading the index"
            )
            .into(),
        });
    }

    for (offset, (name, sql)) in MIGRATIONS.iter().enumerate() {
        let version = i64::try_from(offset).unwrap_or(i64::MAX) + 1;
        if version <= current {
            continue;
        }

        let tx = conn
            .transaction()
            .map_err(|e| NodhError::catalog("migrate_begin", e))?;
        tx.execute_batch(sql).map_err(|e| NodhError::Catalog {
            op: "migrate_apply",
            source: format!("{name}: {e}").into(),
        })?;
        // `pragma_update` cannot be parameterised, and `user_version` takes a literal.
        // `version` is derived from a compile-time array index, never from input.
        tx.pragma_update(None, "user_version", version)
            .map_err(|e| NodhError::catalog("migrate_set_version", e))?;
        tx.commit()
            .map_err(|e| NodhError::catalog("migrate_commit", e))?;
    }

    Ok(())
}

/// Reads `PRAGMA user_version`.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the pragma cannot be read.
pub fn user_version(conn: &Connection) -> Result<i64> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| NodhError::catalog("read_user_version", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::open_in_memory;

    #[test]
    fn a_fresh_index_migrates_to_latest() {
        let mut conn = open_in_memory().unwrap();
        assert_eq!(user_version(&conn).unwrap(), 0);
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn).unwrap(), latest_version());
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        // Would fail with "table roots already exists" if the runner re-applied.
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn).unwrap(), latest_version());
    }

    #[test]
    fn an_index_from_the_future_is_refused() {
        let mut conn = open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        let err = migrate(&mut conn).unwrap_err();
        assert!(err.to_string().contains("migrate"), "{err}");
    }

    #[test]
    fn every_expected_table_exists_after_migrating() {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        for table in [
            "app_meta",
            "locations",
            "flows",
            "files",
            "runs",
            "settings",
            "file_tags",
            "file_notes",
        ] {
            let found: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "missing table {table}");
        }
    }

    #[test]
    fn an_index_stopped_at_0001_picks_up_the_later_columns() {
        // The upgrade path, not the fresh-install one: apply only the first migration,
        // insert a row the way the old schema allowed, then migrate the rest of the way
        // and check the row came through at generation zero with no snapshot id, rather
        // than being rewritten or refused.
        let mut conn = open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0].1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO locations (uuid, name, kind, path, caps_json, created_at)
             VALUES ('u', 'n', 'local', x'2f746d70', '{}', 't')",
            [],
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        assert_eq!(user_version(&conn).unwrap(), latest_version());
        let (generation, snapshot_id): (i64, Option<String>) = conn
            .query_row(
                "SELECT generation, snapshot_id FROM locations WHERE uuid = 'u'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(generation, 0);
        // Null, not empty string: this machine has never snapshotted that location, and
        // the reconcile protocol has to be able to tell that from "it wrote snapshot ''".
        assert_eq!(snapshot_id, None);
    }

    #[test]
    fn every_path_column_is_declared_blob() {
        // TEXT here would corrupt non-UTF8 filenames on the way in. Assert the
        // declared type so a future migration cannot quietly change it. All four
        // columns cross the same byte boundary, so all four are pinned.
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        for (table, column) in [
            ("files", "rel_path"),
            ("files", "link_target"),
            ("locations", "path"),
            ("flows", "dest_prefix"),
        ] {
            let decl: String = conn
                .query_row(
                    "SELECT type FROM pragma_table_info(?1) WHERE name = ?2",
                    [table, column],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(decl, "BLOB", "{table}.{column} must be BLOB");
        }
    }

    #[test]
    fn run_history_columns_default_existing_rows_to_backup() {
        let mut conn = open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0].1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO locations (id, uuid, name, kind, path, caps_json, created_at)
             VALUES
                (1, 'src', 'source', 'local', x'2f737263', '{}', 't'),
                (2, 'dst', 'destination', 'local', x'2f647374', '{}', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO flows (id, uuid, name, src_id, dst_id, dest_prefix, created_at)
             VALUES (1, 'flow', 'nightly', 1, 2, x'666c6f77', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO runs (flow_id, started_at, status, host, created_at)
             VALUES (1, '2026-08-23T00:00:00Z', 'complete', 'laptop', 't')",
            [],
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        let (kind, summary_json): (String, Option<String>) = conn
            .query_row("SELECT kind, summary_json FROM runs", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(kind, "backup");
        assert_eq!(summary_json, None);
    }

    #[test]
    fn delete_source_becomes_an_insertable_run_kind_and_existing_rows_survive_the_rebuild() {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();

        conn.execute(
            "INSERT INTO locations (id, uuid, name, kind, path, caps_json, created_at)
             VALUES
                (1, 'src', 'source', 'local', x'2f737263', '{}', 't'),
                (2, 'dst', 'destination', 'local', x'2f647374', '{}', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO flows (id, uuid, name, src_id, dst_id, dest_prefix, created_at)
             VALUES (1, 'flow', 'nightly', 1, 2, x'666c6f77', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO runs (flow_id, started_at, status, host, created_at, kind)
             VALUES (1, '2026-08-23T00:00:00Z', 'complete', 'laptop', 't', 'prune')",
            [],
        )
        .unwrap();

        // The row inserted before the rebuild is still there afterward, with its kind
        // untouched.
        let kind: String = conn
            .query_row("SELECT kind FROM runs WHERE flow_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kind, "prune");

        // The new kind the rebuild exists for is now insertable...
        conn.execute(
            "INSERT INTO runs (flow_id, started_at, status, host, created_at, kind)
             VALUES (1, '2026-08-24T00:00:00Z', 'complete', 'laptop', 't', 'delete_source')",
            [],
        )
        .unwrap();

        // ...and an unrecognized kind is still rejected, so the widened CHECK did not
        // turn into no constraint at all.
        let err = conn
            .execute(
                "INSERT INTO runs (flow_id, started_at, status, host, created_at, kind)
                 VALUES (1, '2026-08-25T00:00:00Z', 'complete', 'laptop', 't', 'bogus')",
                [],
            )
            .unwrap_err();
        assert!(err.to_string().contains("CHECK"), "{err}");
    }
}
