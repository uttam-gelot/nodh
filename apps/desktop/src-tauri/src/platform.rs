//! Which OS the app runs on, for the wording and layout the UI picks per OS.

/// `"macos"`, `"windows"` or `"linux"`. The UI asks once at start-up rather than
/// reading the user agent, which a web view can report however it likes.
#[tauri::command]
#[must_use]
pub fn get_platform() -> &'static str {
    std::env::consts::OS
}
