//! Shared plumbing for [`crate::tags`] and [`crate::notes`] — both attach something to
//! one tracked entry named by `(flow, path)`, so both need the same lookup.

use crate::flows;
use nodh_core::{NodhError, Result};
use nodh_index::Connection;
use std::path::Path;

/// Resolves a flow name and a path relative to its source root to the `files.id`
/// tracking that entry.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if the flow is unknown, or if the flow is known but
/// has never tracked that path.
pub(crate) fn resolve_file_id(conn: &Connection, flow_name: &str, path: &Path) -> Result<i64> {
    let detail = flows::get(conn, flow_name)?;
    nodh_index::store::files::get_by_rel_path(conn, detail.id, path)?
        .map(|row| row.id)
        .ok_or_else(|| NodhError::NotFound {
            entity: "tracked entry",
            id: path.display().to_string(),
        })
}
