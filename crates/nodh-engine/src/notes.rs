//! What `nodh note` reads and writes.
//!
//! Thin, and here rather than in `nodh-cli` for the same reason as [`crate::ls`]: every
//! SQL string lives in `nodh-index`, every caller of it lives here.

use crate::annotations::resolve_file_id;
use nodh_core::Result;
use nodh_index::Connection;
use nodh_index::store::notes;
use std::path::Path;

/// Sets the note on a tracked file or directory, replacing whatever was there.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown or has never tracked
/// `path`, or [`nodh_core::NodhError::Catalog`] if the write fails.
pub fn set(conn: &Connection, flow_name: &str, path: &Path, body: &str) -> Result<()> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    notes::set(conn, file_id, body)
}

/// Reads the note on a tracked file or directory, if it has one.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown or has never tracked
/// `path`, or [`nodh_core::NodhError::Catalog`] if the query fails.
pub fn show(conn: &Connection, flow_name: &str, path: &Path) -> Result<Option<String>> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    notes::get(conn, file_id)
}

/// Removes the note on a tracked file or directory.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow or path is unknown, or if the
/// entry has no note, or [`nodh_core::NodhError::Catalog`] if the delete fails.
pub fn unset(conn: &Connection, flow_name: &str, path: &Path) -> Result<()> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    notes::unset(conn, file_id)
}
