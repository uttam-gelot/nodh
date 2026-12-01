//! Closes run rows that a killed app left marked `running`.
//!
//! When the app quits or crashes mid-backup, the run row stays `running`, and every
//! screen then reports a backup in flight that is not. The engine closes such rows
//! when the next operation on that flow starts. This command closes them when the app
//! starts, so the dashboard is correct before anything runs.

use crate::{catalog, errors::AppError, state::AppState};
use nodh_engine::stale_runs::{self, Outcome};

/// What one sweep did.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct StaleRunSweep {
    /// Rows changed from `running` to `interrupted`.
    pub reclaimed: usize,
    /// Flows whose open rows were left alone because their lock could not be checked,
    /// usually because the drive is unplugged. The next operation on the flow closes
    /// them.
    pub unchecked: Vec<String>,
}

/// Closes stale `running` rows for every flow whose run lock is free.
///
/// Async because a flow with open rows has its destination's lock checked, which
/// touches the drive or the network. Does nothing while this app runs an operation,
/// because that operation's own row is open.
///
/// # Errors
///
/// Returns [`AppError::Catalog`] if the catalog cannot be opened or updated.
#[tauri::command(async)]
#[allow(clippy::needless_pass_by_value)]
pub fn reclaim_stale_runs(state: tauri::State<'_, AppState>) -> Result<StaleRunSweep, AppError> {
    if state.has_active_operations() {
        return Ok(StaleRunSweep::default());
    }
    let path = catalog::catalog_path();
    if !path.exists() {
        return Ok(StaleRunSweep::default());
    }
    let connection = nodh_index::open(&path)
        .map_err(|error| AppError::failed("nodh could not open the backup catalog.", &error))?;
    let outcomes = stale_runs::sweep(&connection)
        .map_err(|error| AppError::failed("nodh could not update the run history.", &error))?;

    let mut sweep = StaleRunSweep::default();
    for outcome in outcomes {
        match outcome.outcome {
            Outcome::Reclaimed(n) => sweep.reclaimed += n,
            Outcome::Busy => {}
            Outcome::Unknown(_) => sweep.unchecked.push(outcome.flow),
        }
    }
    Ok(sweep)
}
