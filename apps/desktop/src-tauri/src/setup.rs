use crate::{cli_install, commands, events, platform, schedule_job, stale_runs, state::AppState};
use tauri::{Emitter, Manager};

/// Builds the native application and registers shared state and commands.
#[allow(clippy::too_many_lines)] // One line for each command.
pub fn build() -> tauri::Builder<tauri::Wry> {
    if let Some(folder) = crate::catalog::catalog_path().parent() {
        nodh_fs_s3::credentials::use_folder(folder);
    }
    tauri::Builder::default()
        .manage(AppState::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .on_window_event(hold_close_while_busy)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_bootstrap,
            commands::get_catalog_state,
            commands::initialize_catalog,
            commands::preview_local_location,
            commands::add_local_location,
            commands::preview_s3_location,
            commands::add_s3_location,
            commands::list_s3_keys,
            commands::replace_s3_keys,
            commands::list_locations,
            commands::list_flows,
            commands::list_flow_runs,
            commands::list_recent_runs,
            commands::get_catalog_stats,
            commands::get_drive_space,
            commands::probe_location,
            commands::forget_location,
            commands::forget_flow,
            commands::update_location,
            commands::update_flow,
            commands::check_location_name,
            commands::check_flow_name,
            commands::browse_files,
            commands::add_file_tag,
            commands::remove_file_tag,
            commands::save_file_note,
            commands::reveal_file_in_destination,
            commands::open_file_in_destination,
            commands::add_flow,
            commands::run_backup,
            commands::run_verify,
            commands::run_restore,
            commands::preview_prune,
            commands::run_prune,
            commands::preview_delete_source,
            commands::run_delete_source,
            commands::preview_reindex,
            commands::run_reindex,
            commands::get_delete_source_days_settings,
            commands::get_location_delete_source_days,
            commands::set_delete_source_days,
            commands::unset_delete_source_days,
            commands::get_prune_days_settings,
            commands::get_location_prune_days,
            commands::get_global_prune_days,
            commands::get_global_excludes,
            commands::set_global_excludes,
            commands::get_skipped_global_excludes,
            commands::set_skipped_global_excludes,
            commands::set_prune_days,
            commands::unset_prune_days,
            commands::get_verify_all_settings,
            commands::set_verify_all_days,
            commands::unset_verify_all_days,
            commands::get_backup_schedule_settings,
            commands::set_backup_schedule,
            commands::unset_backup_schedule,
            commands::get_global_backup_schedule,
            commands::get_stop_behavior_settings,
            commands::get_location_stop_behavior,
            commands::get_global_stop_behavior,
            commands::set_stop_behavior,
            commands::unset_stop_behavior,
            commands::get_advanced_backup_settings,
            commands::get_location_advanced_backup_overrides,
            commands::get_global_advanced_backup_overrides,
            commands::set_advanced_backup_setting,
            commands::unset_advanced_backup_setting,
            commands::preview_auto_backup,
            commands::run_auto_backup,
            commands::check_changes,
            commands::request_stop_operation,
            commands::get_lifecycle_state,
            commands::begin_operation,
            commands::finish_operation,
            commands::confirm_close,
            stale_runs::reclaim_stale_runs,
            cli_install::get_cli_install_status,
            cli_install::install_cli,
            cli_install::uninstall_cli,
            schedule_job::get_schedule_job_status,
            schedule_job::install_schedule_job,
            schedule_job::remove_schedule_job,
            platform::get_platform
        ])
}

/// Keeps the window open while an operation runs, and asks the UI to confirm the close.
fn hold_close_while_busy(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        let state = window.state::<AppState>();
        if state.consume_close_allowance() || !state.has_active_operations() {
            return;
        }

        api.prevent_close();
        let _ = window.emit(
            events::names::CLOSE_REQUESTED,
            events::CloseRequested {
                active_operations: state.active_operation_count(),
            },
        );
    }
}
