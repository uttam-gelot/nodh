//! The single place a database connection is built.
//!
//! Every PRAGMA below is set here and nowhere else. `foreign_keys` in particular is
//! per-connection and defaults to `OFF` in `rusqlite` — forgetting it silently
//! disables every foreign key in the schema, and nothing fails until the day the data
//! is already inconsistent.

use nodh_core::{NodhError, Result};
use rusqlite::Connection;
use std::path::Path;
use std::time::Duration;

/// How long a writer waits for a competing lock before giving up.
///
/// Several writers share the index: the desktop app opens a connection per command, a
/// scheduled run is a separate `nodh` process, and a backup holds a write transaction
/// for up to its batch age plus the destination flush before each commit. On a slow USB
/// drive that flush alone can take several seconds, so a short timeout turns ordinary
/// contention into a "database is locked" failure.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Opens the index at `path`, creating it if absent, and applies every PRAGMA.
///
/// The caller still has to run [`crate::migrate`] — opening does not migrate,
/// because a schema change is not something a `nodh status` should be able to trigger
/// as a side effect.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the file cannot be opened or a PRAGMA is rejected.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).map_err(|e| NodhError::catalog("open_index", e))?;
    configure(&conn)?;
    Ok(conn)
}

/// Opens a private in-memory index. Test-support only.
///
/// Integration tests should prefer a temp *file* so that WAL and multi-connection
/// behaviour are actually exercised; this exists for unit tests that only need a
/// schema to query against.
///
/// # Errors
///
/// Returns [`NodhError::Catalog`] if the connection cannot be configured.
pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory().map_err(|e| NodhError::catalog("open_index", e))?;
    configure(&conn)?;
    Ok(conn)
}

/// Applies the PRAGMAs, in this order, to a freshly opened connection.
fn configure(conn: &Connection) -> Result<()> {
    // Persistent in the file, but re-asserted on open so a newly created index is
    // correct from its first write. WAL means the index is three files on disk
    // (`*.sqlite`, `-wal`, `-shm`), so copying the first alone produces a torn index.
    // The end-of-run snapshot is therefore never a file copy — see `crate::snapshot`,
    // which attaches a fresh database and inserts one destination's rows into it. That
    // also rules out `VACUUM INTO`, which would copy every *other* flow's file list onto
    // a drive that has never seen those trees.
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| NodhError::catalog("pragma_journal_mode", e))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| NodhError::catalog("pragma_foreign_keys", e))?;
    // NORMAL rather than FULL: with WAL this is durable across process crashes, which
    // is the failure this tool actually has to survive. Surviving a power cut
    // mid-fsync costs a synchronous write per transaction and buys nothing the
    // journal on the destination does not already cover.
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(|e| NodhError::catalog("pragma_synchronous", e))?;
    conn.busy_timeout(BUSY_TIMEOUT)
        .map_err(|e| NodhError::catalog("busy_timeout", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_keys_are_on() {
        // This is the one that fails silently if it regresses.
        let conn = open_in_memory().unwrap();
        let on: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(on, 1);
    }

    #[test]
    fn a_file_backed_index_uses_wal() {
        // An in-memory database reports "memory" for journal_mode no matter what is
        // requested, so WAL has to be asserted against a real file.
        let dir = std::env::temp_dir().join(format!("nodh-conn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("index.sqlite");
        let conn = open(&path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        drop(conn);
        std::fs::remove_dir_all(&dir).ok();
    }
}
