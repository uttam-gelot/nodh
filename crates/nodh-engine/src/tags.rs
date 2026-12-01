//! What `nodh tag` reads and writes.
//!
//! Thin, and here rather than in `nodh-cli` for the same reason as [`crate::ls`]: every
//! SQL string lives in `nodh-index`, every caller of it lives here.

use crate::annotations::resolve_file_id;
use nodh_core::Result;
use nodh_index::Connection;
use nodh_index::store::tags;
use std::path::Path;

/// Attaches a tag to a tracked file or directory.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown or has never tracked
/// `path`, or [`nodh_core::NodhError::Catalog`] if the write fails.
pub fn add(conn: &Connection, flow_name: &str, path: &Path, tag: &str) -> Result<()> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    tags::add(conn, file_id, tag)
}

/// Removes a tag from a tracked file or directory.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow, path, or tag is unknown, or
/// [`nodh_core::NodhError::Catalog`] if the delete fails.
pub fn remove(conn: &Connection, flow_name: &str, path: &Path, tag: &str) -> Result<()> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    tags::remove(conn, file_id, tag)
}

/// Every tag on a tracked file or directory.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown or has never tracked
/// `path`, or [`nodh_core::NodhError::Catalog`] if the query fails.
pub fn list(conn: &Connection, flow_name: &str, path: &Path) -> Result<Vec<String>> {
    let file_id = resolve_file_id(conn, flow_name, path)?;
    tags::list_for_file(conn, file_id)
}
