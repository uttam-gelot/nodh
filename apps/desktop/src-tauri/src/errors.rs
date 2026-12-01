use serde::Serialize;
use thiserror::Error;

/// Errors that cross the native command boundary.
#[derive(Debug, Error, Serialize)]
#[serde(tag = "code", content = "message")]
pub enum AppError {
    /// Indicates an unexpected native-side failure.
    #[error("internal application error: {0}")]
    #[serde(rename = "internal")]
    Internal(String),
    /// Indicates that the local catalog could not be initialized.
    #[error("catalog error: {message}")]
    #[serde(rename = "catalog")]
    Catalog {
        /// The sentence the UI shows. It names what failed and why, so the reader
        /// never needs `details` to understand or fix the problem.
        message: String,
        /// The raw error chain. The UI writes it to the log and never shows it.
        details: Option<String>,
    },
}

impl AppError {
    /// Builds an error whose message says what nodh tried (`context`) and why it failed.
    ///
    /// `context` is a full sentence such as "nodh could not save the cleanup setting.".
    /// The reason follows it, so the reader sees the cause without a details panel.
    pub fn failed(context: &str, error: &(impl Reason + std::fmt::Display)) -> Self {
        Self::Catalog {
            message: format!("{context} {}", error.reason()),
            details: Some(error.to_string()),
        }
    }
}

/// The plain-language cause of an error, written for the desktop app.
pub trait Reason {
    /// One or more full sentences that explain the cause and, where one exists, the fix.
    fn reason(&self) -> String;
}

impl Reason for nodh_core::NodhError {
    fn reason(&self) -> String {
        desktop_message(self)
    }
}

impl Reason for std::io::Error {
    fn reason(&self) -> String {
        match self.kind() {
            std::io::ErrorKind::NotFound => "The file or folder does not exist.".to_owned(),
            std::io::ErrorKind::PermissionDenied => {
                "The system denied permission. Give nodh access in System Settings › Privacy & \
                 Security, then try again."
                    .to_owned()
            }
            std::io::ErrorKind::StorageFull => "The disk is full.".to_owned(),
            _ => format!("The system reported: {self}."),
        }
    }
}

impl Reason for serde_json::Error {
    fn reason(&self) -> String {
        format!("The saved data is not valid: {self}.")
    }
}

/// The sentence the desktop app shows for an engine error.
///
/// [`nodh_core::NodhError::user_message`] is written for the terminal and some variants
/// end by suggesting a `nodh` command. Inside the app that advice cannot be followed, so
/// those variants get a sentence that names the action in the app's own words.
pub fn desktop_message(error: &nodh_core::NodhError) -> String {
    use nodh_core::NodhError;

    match error {
        NodhError::NameTaken { entity, name } => format!(
            "Another {} is already called \"{name}\". Choose a different name.",
            app_noun(entity)
        ),
        NodhError::LocationInUse { name, flow } => format!(
            "\"{name}\" can't be forgotten while the Flow \"{flow}\" uses it. Forget that \
             Flow first."
        ),
        NodhError::LocationExists { path, name } => format!(
            "{} is already saved as the Location \"{name}\".",
            path.display()
        ),
        NodhError::Catalog { source, .. } => format!(
            "The catalog database reported: {source}. If this keeps happening, open the \
             Flow's Settings tab and choose Rebuild Index."
        ),
        NodhError::FlowBusy { flow } => format!(
            "\"{flow}\" is already being backed up in another window. Wait for that run to \
             finish, then try again."
        ),
        NodhError::IndexDiverged {
            location,
            generation,
        } => format!(
            "\"{location}\" and this Mac's catalog both reached snapshot {generation}, but \
             they are not the same snapshot. Another computer has been backing up to this \
             drive. Nothing was changed. Open the Flow's Settings tab and choose Rebuild \
             Index to read the catalog back from the drive."
        ),
        NodhError::PartialRun { failed, total } => format!(
            "{failed} of {total} files couldn't be backed up. The rest were copied. Open \
             the Flow's History tab to see which files failed."
        ),
        _ => error.user_message(),
    }
}

/// The capitalised noun the app uses for an engine entity name.
fn app_noun(entity: &str) -> &str {
    match entity {
        "location" => "Location",
        "flow" => "Flow",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_is_explained_without_cli_advice() {
        let message = desktop_message(&nodh_core::NodhError::NameTaken {
            entity: "location",
            name: "Work HDD".to_owned(),
        });
        assert_eq!(
            message,
            "Another Location is already called \"Work HDD\". Choose a different name."
        );
    }

    #[test]
    fn a_location_in_use_names_the_flow_to_forget_first() {
        let message = desktop_message(&nodh_core::NodhError::LocationInUse {
            name: "hdd".to_owned(),
            flow: "nightly".to_owned(),
        });
        assert!(message.contains("Forget that Flow first"), "{message}");
        assert!(!message.contains("nodh flow rm"), "{message}");
    }

    #[test]
    fn other_errors_keep_the_engine_sentence() {
        let error = nodh_core::NodhError::Validation {
            message: "start the name with a letter or a digit".to_owned(),
        };
        assert_eq!(desktop_message(&error), error.user_message());
    }

    #[test]
    fn a_catalog_failure_names_the_cause_and_the_app_fix() {
        let error = nodh_core::NodhError::catalog(
            "insert_root",
            std::io::Error::other("database is locked"),
        );
        let message = desktop_message(&error);
        assert!(message.contains("database is locked"), "{message}");
        assert!(message.contains("Rebuild Index"), "{message}");
        assert!(!message.contains("`nodh"), "{message}");
    }

    #[test]
    fn a_failed_error_puts_the_cause_in_the_message() {
        let error = AppError::failed(
            "nodh could not save the cleanup setting.",
            &std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        let AppError::Catalog { message, details } = error else {
            panic!("expected a catalog error");
        };
        assert!(message.starts_with("nodh could not save the cleanup setting. "));
        assert!(message.contains("denied permission"), "{message}");
        assert!(details.is_some());
    }
}
