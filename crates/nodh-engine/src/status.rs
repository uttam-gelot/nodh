//! What `nodh status` reports.
//!
//! Answerable with the drive unplugged, which is the reason the catalog lives on the
//! laptop rather than on the destination. Nothing here touches the destination.

use crate::flows;
use nodh_core::{Result, time};
use nodh_index::store::files::StateCounts;
use nodh_index::store::{files, runs};
use nodh_index::{Connection, Run};

/// How long a backup may go without a complete run before it is called stale.
///
/// The worst failure mode of a backup tool is silent success-that-quietly-stopped: a
/// scheduled job that broke in March and reported nothing until someone needed a file
/// in November. Staleness is a state worth naming, not a footnote.
pub const STALE_AFTER_SECS: u64 = 7 * 24 * 60 * 60;

/// One flow's state.
#[derive(Debug, Clone)]
pub struct Status {
    /// The flow's name.
    pub flow: String,
    /// The source location's name.
    pub src: String,
    /// The destination location's name.
    pub dst: String,
    /// The most recent run, if the flow has ever run.
    pub last_run: Option<Run>,
    /// When the most recent *complete* run finished, RFC 3339.
    pub last_complete: Option<String>,
    /// How many entries are in each state.
    pub counts: StateCounts,
    /// Total size of the tracked files that still exist at the source.
    pub bytes: i64,
}

impl Status {
    /// Seconds since the last complete run, or `None` if there has never been one.
    ///
    /// `None` for an unparseable timestamp too. A stored value that cannot be read is
    /// not evidence that the backup is current.
    #[must_use]
    pub fn age_secs(&self) -> Option<u64> {
        let finished = time::parse_rfc3339(self.last_complete.as_deref()?)?;
        Some(time::now_secs().saturating_sub(finished))
    }

    /// Whether this flow has gone too long without finishing a run.
    ///
    /// A flow that has never completed one is stale by definition — there is nothing
    /// to restore from.
    #[must_use]
    pub fn is_stale(&self) -> bool {
        match self.age_secs() {
            Some(age) => age > STALE_AFTER_SECS,
            None => true,
        }
    }

    /// Whether the last run was still marked as running — that is, its process died.
    #[must_use]
    pub fn was_interrupted(&self) -> bool {
        self.last_run
            .as_ref()
            .is_some_and(|run| run.status == runs::STATUS_RUNNING)
    }
}

/// Reports on one flow.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow is unknown, or
/// [`nodh_core::NodhError::Catalog`] if a query fails.
pub fn of(conn: &Connection, flow_name: &str) -> Result<Status> {
    let detail = flows::get(conn, flow_name)?;
    build(conn, &detail)
}

/// Reports on every flow, in creation order.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if a query fails.
pub fn all(conn: &Connection) -> Result<Vec<Status>> {
    flows::list(conn)?
        .iter()
        .map(|detail| build(conn, detail))
        .collect()
}

/// Assembles one flow's status from the catalog.
fn build(conn: &Connection, detail: &flows::FlowDetail) -> Result<Status> {
    let last_run = runs::latest(conn, detail.id)?;

    // Not the same as "the last run, if it was complete": an interrupted run today
    // does not make yesterday's successful one stop counting.
    let last_complete = runs::last_complete_at(conn, detail.id)?;

    Ok(Status {
        flow: detail.flow.name.clone(),
        src: detail.src.name.clone(),
        dst: detail.dst.name.clone(),
        last_run,
        last_complete,
        counts: files::counts_by_state(conn, detail.id)?,
        bytes: files::total_bytes(conn, detail.id)?,
    })
}
