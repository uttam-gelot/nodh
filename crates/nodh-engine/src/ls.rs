//! What `nodh ls` reads.
//!
//! Thin, and here rather than in `nodh-cli` for one reason: every SQL string lives in
//! `nodh-index` and every caller of it lives in `nodh-engine`, so a future GUI listing a
//! flow's contents links this rather than reimplementing the query.

use crate::flows;
use nodh_core::Result;
use nodh_index::store::files;
use nodh_index::{Connection, FileRow};
use std::path::Path;

/// Lists what a flow has backed up, optionally under one path prefix.
///
/// The prefix is a path prefix: `docs` matches `docs` and `docs/a.pdf`, and does not
/// match `docsomething.txt`.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown, or
/// [`nodh_core::NodhError::Catalog`] if the query fails.
pub fn list(
    conn: &Connection,
    flow_name: &str,
    prefix: Option<&Path>,
    limit: Option<i64>,
) -> Result<Vec<FileRow>> {
    let detail = flows::get(conn, flow_name)?;
    files::list(conn, detail.id, prefix, limit)
}
