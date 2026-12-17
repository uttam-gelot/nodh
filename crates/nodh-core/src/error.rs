//! The one error type for the whole workspace.
//!
//! Every fallible function in every `nodh-*` crate returns [`Result<T>`]. There is no
//! `anyhow` in a public signature and no `Box<dyn Error>` leaking out of a module.

use std::path::{Path, PathBuf};

/// Boxed cause for foreign errors raised by crates `nodh-core` cannot depend on.
///
/// `nodh-core` is the workspace leaf, so it cannot name `rusqlite::Error` or
/// `validator::ValidationErrors` directly without inverting the dependency graph.
/// Boxing keeps the single-error-enum rule while preserving the full
/// [`std::error::Error::source`] chain that `main` prints at `debug`.
pub type BoxedCause = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Convenience alias used by every fallible function in the workspace.
pub type Result<T> = std::result::Result<T, NodhError>;

/// Everything that can go wrong in `nodh`.
///
/// Variants carry the offending path, table or operation. `"IO error"` is never an
/// acceptable message for a tool walking millions of files — the operator has to be
/// able to tell *which* file failed without re-running under a debugger.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NodhError {
    /// A source file or directory could not be read.
    #[error("cannot read source {path}")]
    Source {
        /// The path that could not be read.
        path: PathBuf,
        /// The underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// A verified source file could not be removed by `--delete-source`.
    ///
    /// Distinct from [`NodhError::Source`], whose message is specifically "could not be
    /// *read*" — reusing it for a deletion failure would print a confusing message
    /// for what is otherwise a normal permissions problem.
    #[error("cannot remove source {path}")]
    DeleteSource {
        /// The path that could not be removed.
        path: PathBuf,
        /// The underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// A destination path could not be written.
    #[error("cannot write destination {path}")]
    Destination {
        /// The path that could not be written.
        path: PathBuf,
        /// The underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// The `SQLite` index rejected an operation.
    #[error("index operation failed: {op}")]
    Catalog {
        /// Name of the query or migration that failed, e.g. `"insert_root"`.
        op: &'static str,
        /// The underlying `rusqlite` error, boxed — see [`BoxedCause`].
        #[source]
        source: BoxedCause,
    },

    /// A row that was expected to exist does not.
    #[error("{entity} not found: {id}")]
    NotFound {
        /// Table or aggregate name, e.g. `"root"`.
        entity: &'static str,
        /// The identifier that was looked up.
        id: String,
    },

    /// User input failed a `validator` rule.
    ///
    /// The message already names the offending fields; it is produced by the
    /// `nodh-cli` boundary that owns the `validator` dependency.
    #[error("invalid input: {message}")]
    Validation {
        /// Field-oriented description of what failed.
        message: String,
    },

    /// A required environment variable is missing or malformed.
    ///
    /// Carries the variable *name* only. Never the value — that is how secrets end
    /// up in log captures.
    #[error("configuration error for {var}: {reason}")]
    Config {
        /// The environment variable name, e.g. `"NODH_LOG_LEVEL"`.
        var: &'static str,
        /// Why it was rejected.
        reason: String,
    },

    /// `nodh location add` was pointed at a path that is already registered.
    #[error("{path} is already registered as location \"{name}\"")]
    LocationExists {
        /// The path that is already in the catalog.
        path: PathBuf,
        /// The name it is registered under.
        name: String,
    },

    /// A user-chosen name is already taken by another row of the same kind.
    ///
    /// One variant rather than one per table: names are the handles the whole CLI is
    /// driven by, and every collision has the same shape and the same fix.
    #[error("a {entity} named \"{name}\" already exists")]
    NameTaken {
        /// What kind of thing owns the name, e.g. `"location"` or `"flow"`.
        entity: &'static str,
        /// The name that collided.
        name: String,
    },

    /// A location cannot be removed while a flow still refers to it.
    #[error("location \"{name}\" is used by flow \"{flow}\"")]
    LocationInUse {
        /// The location that was asked to be removed.
        name: String,
        /// One flow that still refers to it. There may be more.
        flow: String,
    },

    /// A multi-file run finished with some files failed.
    ///
    /// Per-file failures are collected and logged as they happen; this is the
    /// end-of-run summary that makes the process exit non-zero.
    #[error("{failed} of {total} files failed")]
    PartialRun {
        /// How many files failed.
        failed: usize,
        /// How many were attempted.
        total: usize,
    },

    /// `nodh backup --auto` or `nodh schedule run-due` finished with some flows failed.
    ///
    /// Distinct from [`NodhError::PartialRun`], which counts files within one flow — this
    /// counts flows within one batch. A batch where every failure was a busy
    /// flow being skipped is not this: only flows that actually errored count toward
    /// `failed`.
    #[error("{failed} of {total} flows failed")]
    AutoRunPartial {
        /// How many flows failed.
        failed: usize,
        /// How many were attempted (skipped-busy flows are not attempts).
        total: usize,
    },

    /// Another process is already backing up this flow.
    ///
    /// Two runs of one flow would walk the same source, publish into the same
    /// destination tree and stage into the same directory. The second one is refused
    /// rather than allowed to interleave.
    #[error("flow \"{flow}\" is already being backed up by another process")]
    FlowBusy {
        /// The flow whose lock is held.
        flow: String,
    },

    /// The drive and the catalog disagree about a history they both claim to be at.
    ///
    /// Every snapshot carries a generation and an identifier. Equal generations with
    /// different identifiers means two machines wrote to this drive independently and
    /// both reached the same count over content that has nothing to do with each other.
    /// There is no rule that picks a winner without throwing one side away, so the run
    /// stops instead.
    #[error(
        "{location} is at snapshot generation {generation}, and so is this machine's \
         catalog, but they are not the same snapshot: another machine has backed up \
         here. Run `nodh reindex <flow>` for each flow that writes to this location to \
         rebuild the catalog from the drive"
    )]
    IndexDiverged {
        /// The location whose drive and catalog disagree.
        location: String,
        /// The generation both sides claim.
        generation: u64,
    },

    /// The destination stopped being there while the run was writing to it.
    ///
    /// Separate from [`NodhError::Destination`], which is one path that could not be
    /// written, and from [`NodhError::Interrupted`], which is the operator asking to stop.
    /// This is the drive itself going away mid-run, and it ends the walk: every remaining
    /// entry would fail for the same reason, and reporting four hundred thousand
    /// identical failures is not more informative than reporting one.
    #[error(
        "{path} is no longer there: the destination was disconnected after \
         {files_copied} files ({bytes_copied} bytes)"
    )]
    DestinationGone {
        /// The destination root that vanished.
        path: PathBuf,
        /// Files published before it went.
        files_copied: u64,
        /// Bytes published before it went.
        bytes_copied: u64,
    },

    /// A remote destination stopped answering while the run was writing to it.
    ///
    /// [`NodhError::DestinationGone`] for a bucket. Separate because the next step differs: a
    /// drive is plugged back in, a connection is checked.
    #[error(
        "{path} stopped answering after {files_copied} files ({bytes_copied} bytes): the \
         destination cannot be reached"
    )]
    DestinationUnreachable {
        /// The destination that stopped answering.
        path: PathBuf,
        /// Files published before it did.
        files_copied: u64,
        /// Bytes published before it did.
        bytes_copied: u64,
    },

    /// The operator stopped the run before it finished.
    ///
    /// Not a failure: everything counted here was copied and published. It is an error
    /// only so that a script can tell an interrupted backup from a complete one.
    #[error("interrupted after {files_copied} files ({bytes_copied} bytes)")]
    Interrupted {
        /// Files published before the stop.
        files_copied: u64,
        /// Bytes published before the stop.
        bytes_copied: u64,
    },

    /// The MCP connection to an AI client failed.
    ///
    /// Raised by `nodh mcp` when the client closes the stream before the protocol
    /// starts, or when the server task stops with an error.
    #[error("MCP connection failed: {op}")]
    Protocol {
        /// The step that failed, e.g. `"start"`.
        op: &'static str,
        /// The underlying transport or runtime error, boxed — see [`BoxedCause`].
        #[source]
        source: BoxedCause,
    },

    /// The hourly job that runs scheduled backups could not be added to or removed from
    /// the operating system.
    #[error("cannot {op} the scheduled backup job")]
    ScheduleJob {
        /// What was asked: `"install"` or `"remove"`.
        op: &'static str,
        /// The error from writing the job's files or from the system tool.
        #[source]
        source: std::io::Error,
    },

    /// A command exists in the CLI surface but its implementation is a later milestone.
    #[error("`nodh {command}` is not implemented yet (planned for {milestone})")]
    NotImplemented {
        /// The subcommand name as typed.
        command: &'static str,
        /// The milestone from `PLAN.md` Part 6 that will deliver it, e.g. `"M1"`.
        milestone: &'static str,
    },
}

/// What to tell the user when the hourly scheduled-backup job cannot be changed.
fn schedule_job_message(op: &str, source: &std::io::Error) -> String {
    if source.kind() == std::io::ErrorKind::Unsupported {
        "Scheduled backups are not available on this operating system yet. Run \
         `nodh schedule run-due` from a task you set up yourself."
            .to_owned()
    } else {
        format!("nodh could not {op} the hourly job that runs scheduled backups: {source}.")
    }
}

/// The user-facing sentence for a [`NodhError::Source`].
fn source_read_message(path: &std::path::Path, source: &std::io::Error) -> String {
    match source.kind() {
        std::io::ErrorKind::NotFound => format!(
            "{} no longer exists: it may have been moved or deleted.",
            path.display()
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "No permission to read {}. Grant Full Disk Access to your terminal in System \
             Settings › Privacy & Security.",
            path.display()
        ),
        _ => format!("Couldn't read {}: {source}.", path.display()),
    }
}

/// [`NodhError::Destination`] in a person's words, by what the filesystem answered.
fn destination_message(path: &Path, source: &std::io::Error) -> String {
    match source.kind() {
        std::io::ErrorKind::NotFound => format!(
            "Couldn't write to {}: the drive may have been unplugged.",
            path.display()
        ),
        std::io::ErrorKind::PermissionDenied => {
            format!("No permission to write to {}.", path.display())
        }
        std::io::ErrorKind::StorageFull => {
            format!(
                "The destination drive is full: couldn't write {}.",
                path.display()
            )
        }
        _ => format!("Couldn't write to {}: {source}.", path.display()),
    }
}

/// The user-facing sentence for a [`NodhError::DeleteSource`].
fn source_delete_message(path: &std::path::Path, source: &std::io::Error) -> String {
    match source.kind() {
        std::io::ErrorKind::NotFound => {
            format!("{} was already gone: nothing to remove.", path.display())
        }
        std::io::ErrorKind::PermissionDenied => format!(
            "No permission to remove {}. Grant Full Disk Access to your terminal in System \
             Settings › Privacy & Security.",
            path.display()
        ),
        _ => format!("Couldn't remove {}: {source}.", path.display()),
    }
}

/// Turns a validator's message fragment into a sentence a person can read alone.
///
/// Validators write lowercase fragments so [`std::fmt::Display`] can prefix them
/// ("invalid input: ..."). Shown to a person, the fragment must stand on its own: a
/// generic prefix such as "That doesn't look right" adds words and no information.
fn as_sentence(message: &str) -> String {
    let mut chars = message.chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => return "The input is not valid.".to_owned(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

impl NodhError {
    /// Builds a [`NodhError::Catalog`] from any foreign persistence error.
    ///
    /// Used at the `nodh-index` boundary so `rusqlite` types never escape that crate.
    pub fn catalog(op: &'static str, source: impl Into<BoxedCause>) -> Self {
        Self::Catalog {
            op,
            source: source.into(),
        }
    }

    /// Builds a [`NodhError::Protocol`] from an MCP transport or runtime error.
    ///
    /// Used at the `nodh-mcp` boundary so `rmcp` and `tokio` types never escape it.
    pub fn protocol(op: &'static str, source: impl Into<BoxedCause>) -> Self {
        Self::Protocol {
            op,
            source: source.into(),
        }
    }

    /// Builds a [`NodhError::Source`], attaching the path a bare
    /// [`std::io::Error`] would have lost.
    pub fn source_io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Source {
            path: path.into(),
            source,
        }
    }

    /// Builds a [`NodhError::DeleteSource`], attaching the path a bare
    /// [`std::io::Error`] would have lost.
    pub fn delete_source_io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::DeleteSource {
            path: path.into(),
            source,
        }
    }

    /// Builds a [`NodhError::Destination`], attaching the path a bare
    /// [`std::io::Error`] would have lost.
    pub fn destination_io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Destination {
            path: path.into(),
            source,
        }
    }

    /// A sentence written for the person running the tool, not for the developer.
    ///
    /// [`std::fmt::Display`] is the developer string and stays terse and greppable.
    /// This is the one rendered at the top of a failure. Landing both now is a
    /// `PLAN.md` Part 8 prerequisite: retrofitting a second rendering across an error
    /// enum later touches every call site.
    #[must_use]
    pub fn user_message(&self) -> String {
        match self {
            Self::Source { path, source } => source_read_message(path, source),
            Self::DeleteSource { path, source } => source_delete_message(path, source),
            Self::Destination { path, source } => destination_message(path, source),
            Self::Catalog { .. } => {
                "The backup index couldn't be read or updated. If this keeps happening, \
                 run `nodh reindex` to rebuild it from the destination drive."
                    .to_owned()
            }
            Self::NotFound { entity, id } => {
                format!("No {entity} matching \"{id}\" is recorded in this backup.")
            }
            Self::Validation { message } => as_sentence(message),
            Self::Config { var, reason } => {
                format!("The environment variable {var} is set incorrectly: {reason}")
            }
            Self::LocationExists { path, name } => format!(
                "{} is already registered as \"{name}\". Run `nodh location ls` to see it.",
                path.display()
            ),
            Self::NameTaken { entity, name } => format!(
                "There is already a {entity} called \"{name}\". Pick another name, or run \
                 `nodh {entity} ls` to see what is taken."
            ),
            Self::LocationInUse { name, flow } => format!(
                "\"{name}\" can't be removed while the flow \"{flow}\" uses it. Remove the \
                 flow first with `nodh flow rm {flow}`."
            ),
            Self::PartialRun { failed, total } => format!(
                "{failed} of {total} files couldn't be backed up. The rest were copied \
                 successfully: see the log above for which ones failed."
            ),
            Self::FlowBusy { flow } => format!(
                "\"{flow}\" is already being backed up in another window. Wait for that run \
                 to finish, or stop it with Ctrl-C."
            ),
            Self::AutoRunPartial { failed, total } => format!(
                "{failed} of {total} flows failed. The rest finished \
                 successfully: see the log above for which ones failed."
            ),
            Self::IndexDiverged {
                location,
                generation,
            } => format!(
                "\"{location}\" and this machine's catalog have both reached snapshot \
                 {generation}, but they are not the same snapshot: another machine has \
                 been backing up to this drive. Nothing has been changed. Run \
                 `nodh reindex <flow>` for each flow that writes to this location to \
                 rebuild the catalog from what is on the drive."
            ),
            Self::DestinationGone {
                path,
                files_copied,
                bytes_copied,
            } => format!(
                "{} disappeared after {files_copied} files ({bytes_copied} bytes): it \
                 looks like the drive was disconnected. Everything copied so far is kept, \
                 including the file that was in progress. Plug it back in and run the same \
                 command again.",
                path.display()
            ),
            Self::DestinationUnreachable {
                path,
                files_copied,
                bytes_copied,
            } => format!(
                "{} stopped answering after {files_copied} files ({bytes_copied} bytes). \
                 Every file that finished is kept. Check the network connection, then run \
                 the same command again.",
                path.display()
            ),
            Self::Interrupted {
                files_copied,
                bytes_copied,
            } => format!(
                "Stopped after copying {files_copied} files ({bytes_copied} bytes). Nothing \
                 was lost: run the same command again to carry on from here."
            ),
            Self::Protocol { op, .. } => format!(
                "The connection to the AI tool stopped ({op}). Restart the tool to start \
                 `nodh mcp` again."
            ),
            Self::NotImplemented { command, milestone } => {
                format!("`nodh {command}` isn't built yet. It's planned for milestone {milestone}.")
            }
            Self::ScheduleJob { op, source } => schedule_job_message(op, source),
        }
    }

    /// Stable process exit code for this error class.
    ///
    /// Scripts depend on these. Do not renumber without updating the README.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Validation { .. }
            | Self::Config { .. }
            | Self::LocationExists { .. }
            | Self::NameTaken { .. }
            | Self::LocationInUse { .. }
            | Self::FlowBusy { .. }
            | Self::IndexDiverged { .. } => 2,
            Self::Source { .. } | Self::DeleteSource { .. } => 3,
            // An unplugged drive is a destination problem, not an interruption: exit 8
            // means the operator asked to stop, and a script that retries on a destination
            // failure should retry on this one too.
            Self::Destination { .. }
            | Self::DestinationGone { .. }
            | Self::DestinationUnreachable { .. } => 4,
            Self::Catalog { .. } | Self::NotFound { .. } => 5,
            Self::PartialRun { .. } | Self::AutoRunPartial { .. } => 6,
            Self::NotImplemented { .. } => 7,
            Self::Interrupted { .. } => 8,
            Self::Protocol { .. } => 9,
            Self::ScheduleJob { .. } => 10,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error as IoError, ErrorKind};

    #[test]
    fn a_validation_message_reads_as_a_sentence_without_a_generic_prefix() {
        let err = NodhError::Validation {
            message: "start the name with a letter or a digit".into(),
        };
        assert_eq!(
            err.user_message(),
            "Start the name with a letter or a digit."
        );

        let ends_with_period = NodhError::Validation {
            message: "use only digits. Try 30".into(),
        };
        assert_eq!(ends_with_period.user_message(), "Use only digits. Try 30.");
    }

    #[test]
    fn exit_codes_are_stable_for_the_exit_2_class() {
        // Every variant whose exit code is 2: bad input, in one shape or another.
        let cases: [(NodhError, u8); 6] = [
            (
                NodhError::IndexDiverged {
                    location: "hdd".into(),
                    generation: 5,
                },
                2,
            ),
            (
                NodhError::Validation {
                    message: "x".into(),
                },
                2,
            ),
            (
                NodhError::Config {
                    var: "NODH_LOG_LEVEL",
                    reason: "bad".into(),
                },
                2,
            ),
            (
                NodhError::LocationExists {
                    path: "/tmp/x".into(),
                    name: "hdd".into(),
                },
                2,
            ),
            (
                NodhError::NameTaken {
                    entity: "flow",
                    name: "nightly".into(),
                },
                2,
            ),
            (
                NodhError::LocationInUse {
                    name: "docs".into(),
                    flow: "nightly".into(),
                },
                2,
            ),
        ];
        for (err, want) in cases {
            assert_eq!(err.exit_code(), want, "wrong exit code for {err:?}");
        }
    }

    #[test]
    fn exit_codes_are_stable_for_run_and_terminal_errors() {
        // Everything past input validation: read/write failures, catalog problems, and
        // the three ways a run ends other than cleanly (partial, interrupted, unbuilt).
        let cases: [(NodhError, u8); 10] = [
            (
                NodhError::source_io("/a", IoError::from(ErrorKind::NotFound)),
                3,
            ),
            (
                NodhError::delete_source_io("/a", IoError::from(ErrorKind::PermissionDenied)),
                3,
            ),
            (
                NodhError::destination_io("/b", IoError::from(ErrorKind::StorageFull)),
                4,
            ),
            (
                NodhError::NotFound {
                    entity: "root",
                    id: "1".into(),
                },
                5,
            ),
            (
                NodhError::PartialRun {
                    failed: 2,
                    total: 9,
                },
                6,
            ),
            (
                NodhError::FlowBusy {
                    flow: "nightly".into(),
                },
                2,
            ),
            (
                NodhError::AutoRunPartial {
                    failed: 1,
                    total: 3,
                },
                6,
            ),
            (
                NodhError::NotImplemented {
                    command: "backup",
                    milestone: "M1",
                },
                7,
            ),
            (
                NodhError::DestinationGone {
                    path: "/Volumes/hdd".into(),
                    files_copied: 9,
                    bytes_copied: 4096,
                },
                4,
            ),
            (
                NodhError::Interrupted {
                    files_copied: 9,
                    bytes_copied: 4096,
                },
                8,
            ),
        ];
        for (err, want) in cases {
            assert_eq!(err.exit_code(), want, "wrong exit code for {err:?}");
        }
    }

    #[test]
    fn a_schedule_job_failure_has_its_own_exit_code_and_says_what_failed() {
        let err = NodhError::ScheduleJob {
            op: "install",
            source: IoError::other("launchctl bootstrap exited with exit status: 5"),
        };
        assert_eq!(err.exit_code(), 10);
        assert!(err.user_message().contains("could not install"), "{err}");

        let err = NodhError::ScheduleJob {
            op: "install",
            source: IoError::from(ErrorKind::Unsupported),
        };
        assert!(err.user_message().contains("not available"), "{err}");
    }

    #[test]
    fn unplugged_drive_reads_as_plain_english() {
        let err = NodhError::destination_io(
            "/Volumes/MyHDD/data/a.pdf",
            IoError::from(ErrorKind::NotFound),
        );
        let msg = err.user_message();
        assert!(msg.contains("unplugged"), "got: {msg}");
        // The developer string stays terse and greppable; the two must not converge.
        assert_ne!(msg, err.to_string());
    }

    #[test]
    fn catalog_preserves_the_source_chain() {
        let inner = IoError::other("disk gone");
        let err = NodhError::catalog("insert_root", inner);
        let cause = std::error::Error::source(&err).map(ToString::to_string);
        assert_eq!(cause.as_deref(), Some("disk gone"));
    }

    #[test]
    fn a_blocked_removal_names_the_command_that_unblocks_it() {
        // "location is in use" without saying by what, and without the command that
        // fixes it, sends the user hunting through `nodh flow ls` by hand.
        let err = NodhError::LocationInUse {
            name: "docs".into(),
            flow: "nightly".into(),
        };
        let msg = err.user_message();
        assert!(msg.contains("nightly"), "got: {msg}");
        assert!(msg.contains("nodh flow rm nightly"), "got: {msg}");
    }

    #[test]
    fn an_interruption_does_not_read_as_data_loss() {
        // The operator pressed Ctrl-C on purpose. Everything counted here is on the
        // destination, and a message that sounds like a crash would send someone
        // checking a backup that is fine.
        let err = NodhError::Interrupted {
            files_copied: 120,
            bytes_copied: 4096,
        };
        let msg = err.user_message();
        assert!(msg.contains("Nothing was lost"), "got: {msg}");
        assert!(msg.contains("120"), "got: {msg}");
    }

    #[test]
    fn config_errors_never_carry_a_value() {
        // Regression guard for the "never log secrets" rule: the variant has no field
        // that could hold one, so a caller cannot accidentally include it.
        let err = NodhError::Config {
            var: "NODH_INDEX_DIR",
            reason: "not a directory".into(),
        };
        assert!(err.to_string().contains("NODH_INDEX_DIR"));
    }
}
