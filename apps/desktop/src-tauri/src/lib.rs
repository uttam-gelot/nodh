//! Native shell and typed command boundary for the `nodh` desktop application.

mod catalog;
mod cli_install;
mod commands;
mod dto;
mod errors;
/// Native event names and payloads shared by operation screens.
pub mod events;
/// Lifecycle policy and native notification routing for desktop operations.
pub mod lifecycle;
/// The one place the desktop app writes log lines.
pub mod logger;
mod platform;
mod schedule_job;
mod setup;
mod stale_runs;
mod state;

pub use errors::AppError;

/// Starts the Tauri application and registers native commands.
///
/// # Errors
///
/// Returns the native runtime error if the application cannot initialize or run.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), tauri::Error> {
    setup::build().run(tauri::generate_context!())
}
