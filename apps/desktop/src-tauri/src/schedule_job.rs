//! Turns scheduled backups on and off: the hourly operating-system job that runs
//! `nodh schedule run-due`.
//!
//! The job starts the command-line tool bundled with the app, not the app itself. A
//! scheduled backup then runs with no window, and the app does not need to stay open.
//! The job gets the app's catalog folder, so it backs up the Flows the app shows.

use crate::catalog;
use crate::cli_install::CliPaths;
use crate::errors::AppError;
use nodh_os::{Current, Platform as _, ScheduleJob};
use serde::Serialize;

/// Whether the hourly job is in place, as Settings shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleJobState {
    /// This build has no bundled tool for the job to start, or this OS has no job yet.
    Unavailable,
    /// The job is not in place. Flow schedules are kept but nothing runs them.
    Off,
    /// The job is in place.
    On,
}

/// The state of the hourly job, for Settings.
#[derive(Debug, Clone, Serialize)]
pub struct ScheduleJobStatus {
    pub state: ScheduleJobState,
}

fn os_var(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key)
}

/// The job for this app: the bundled tool and the app's catalog folder.
fn job_for(paths: &CliPaths) -> Option<ScheduleJob> {
    if !paths.has_tool() || !Current::SCHEDULE_JOB {
        return None;
    }
    Some(ScheduleJob {
        exe: paths.sidecar.clone(),
        index_dir: catalog::catalog_path()
            .parent()
            .map(std::path::Path::to_path_buf),
    })
}

fn status(paths: &CliPaths) -> ScheduleJobStatus {
    let state = if Current::schedule_job_installed(os_var) {
        ScheduleJobState::On
    } else if job_for(paths).is_none() {
        ScheduleJobState::Unavailable
    } else {
        ScheduleJobState::Off
    };
    ScheduleJobStatus { state }
}

/// Reads whether scheduled backups are on.
#[tauri::command]
pub fn get_schedule_job_status() -> Result<ScheduleJobStatus, AppError> {
    Ok(status(&CliPaths::current()?))
}

/// Adds the hourly job, replacing one that an earlier install or `nodh schedule
/// install` added.
#[tauri::command]
pub fn install_schedule_job() -> Result<ScheduleJobStatus, AppError> {
    let paths = CliPaths::current()?;
    let job = job_for(&paths).ok_or_else(|| AppError::Catalog {
        message: "This build of nodh cannot run scheduled backups. Install the released \
                  app on macOS or Linux."
            .to_owned(),
        details: None,
    })?;
    Current::install_schedule_job(&job, os_var)
        .map_err(|e| AppError::failed("nodh could not turn on scheduled backups.", &e))?;
    Ok(status(&paths))
}

/// Removes the hourly job. Flow schedules stay, so turning it on again restores them.
#[tauri::command]
pub fn remove_schedule_job() -> Result<ScheduleJobStatus, AppError> {
    let paths = CliPaths::current()?;
    Current::remove_schedule_job(os_var)
        .map_err(|e| AppError::failed("nodh could not turn off scheduled backups.", &e))?;
    Ok(status(&paths))
}
