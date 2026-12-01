use crate::dto::OperationOutcome;
use tauri::{Manager, Runtime};
use tauri_plugin_notification::NotificationExt;

/// Decides whether a native notification should be shown.
#[must_use]
pub fn should_notify(outcome: OperationOutcome, window_focused: bool) -> bool {
    !window_focused
        && matches!(
            outcome,
            OperationOutcome::PartialFailure | OperationOutcome::Failure
        )
}

/// Returns concise notification copy that does not include paths or diagnostics.
#[must_use]
pub fn notification_copy(outcome: OperationOutcome) -> Option<(&'static str, &'static str)> {
    match outcome {
        OperationOutcome::PartialFailure => Some((
            "Backup partially completed",
            "Some files could not be protected. Open nodh to review the result.",
        )),
        OperationOutcome::Failure => Some((
            "Backup failed",
            "The backup did not complete. Open nodh to review what needs attention.",
        )),
        OperationOutcome::Success | OperationOutcome::NoChanges => None,
    }
}

/// Sends a native notification only for unfocused failed operations.
///
/// # Errors
///
/// Returns the notification plugin error if the operating system rejects the notification.
pub fn notify_if_needed<R: Runtime>(
    app: &tauri::AppHandle<R>,
    outcome: OperationOutcome,
) -> Result<(), tauri_plugin_notification::Error> {
    let focused = app
        .get_webview_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);

    if !should_notify(outcome, focused) {
        return Ok(());
    }

    if let Some((title, body)) = notification_copy(outcome) {
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{notification_copy, should_notify};
    use crate::dto::OperationOutcome;

    #[test]
    fn only_unfocused_failures_notify() {
        assert!(should_notify(OperationOutcome::Failure, false));
        assert!(should_notify(OperationOutcome::PartialFailure, false));
        assert!(!should_notify(OperationOutcome::Failure, true));
        assert!(!should_notify(OperationOutcome::PartialFailure, true));
    }

    #[test]
    fn successful_outcomes_stay_quiet() {
        assert!(!should_notify(OperationOutcome::Success, false));
        assert!(!should_notify(OperationOutcome::NoChanges, false));
        assert_eq!(notification_copy(OperationOutcome::Success), None);
        assert_eq!(notification_copy(OperationOutcome::NoChanges), None);
    }

    #[test]
    fn failure_copy_is_safe_for_native_notification() {
        let (title, body) = notification_copy(OperationOutcome::Failure).expect("failure copy");
        assert!(!title.is_empty());
        assert!(!body.is_empty());
        assert!(!body.contains('/'));
    }
}
