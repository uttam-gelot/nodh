//! Key/value repository metadata: format version, repo UUID, the run lock.

use nodh_core::{NodhError, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// Reads a value, or `None` if the key was never set.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the query fails.
pub fn get(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM app_meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| NodhError::catalog("app_meta_get", e))
}

/// Writes a value, replacing any previous one.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the write fails.
pub fn set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| NodhError::catalog("app_meta_set", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{connection::open_in_memory, migrate};

    fn seeded() -> Connection {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn
    }

    #[test]
    fn get_returns_none_for_an_unset_key() {
        assert_eq!(get(&seeded(), "nope").unwrap(), None);
    }

    #[test]
    fn set_then_get_round_trips_and_overwrites() {
        let conn = seeded();
        set(&conn, "repo_uuid", "abc").unwrap();
        assert_eq!(get(&conn, "repo_uuid").unwrap().as_deref(), Some("abc"));
        set(&conn, "repo_uuid", "def").unwrap();
        assert_eq!(get(&conn, "repo_uuid").unwrap().as_deref(), Some("def"));
    }
}
