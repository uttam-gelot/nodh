//! The one logging module. Stdlib only — no `log`, no `tracing`, no `env_logger`.
//!
//! Two rules the rest of the crate depends on:
//!
//! 1. **Diagnostics go to stderr, results go to stdout.** `nodh ls | head` has to work,
//!    which it cannot if progress lines are interleaved into the same stream.
//! 2. **Log where the failure is handled, not where it is created.** A function that
//!    returns `Err` must not also log it, or one failure produces two lines.
//!
//! Lines are `key=value` pairs, one event per line, so `grep event=file_failed` works.

use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Verbosity threshold. Ordered least to most verbose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum Level {
    /// The operation failed. Always paired with a non-zero exit or a collected count.
    Error = 0,
    /// Degraded but continuing: a skipped file, a reclaimed stale lock.
    Warn = 1,
    /// Lifecycle the user expects: run start and end, repository created.
    #[default]
    Info = 2,
    /// Per-file decisions, query names, timings. Off unless asked for.
    Debug = 3,
}

impl Level {
    /// The token written into the `level=` field.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }

    /// Parses a level name, case-insensitively.
    ///
    /// Returns `None` for anything unrecognised so the caller can report *which*
    /// variable held the bad value rather than silently defaulting.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Self::Error),
            "warn" | "warning" => Some(Self::Warn),
            "info" => Some(Self::Info),
            "debug" => Some(Self::Debug),
            _ => None,
        }
    }
}

/// Process-wide threshold. Set once by [`init`]; reads are lock-free.
static THRESHOLD: AtomicU8 = AtomicU8::new(Level::Info as u8);
/// Guards against a second `init` silently changing verbosity mid-run.
static INITIALISED: OnceLock<()> = OnceLock::new();

/// Sets the threshold from the base level plus the CLI's verbosity flags.
///
/// Resolution order, most specific first: `--quiet` beats `-v`, and `-v` beats the
/// `NODH_LOG_LEVEL` environment variable. This is the only place that mapping happens.
///
/// Calling it twice is a no-op — the first call wins, so a command module cannot
/// change the user's chosen verbosity.
pub fn init(base: Level, verbose: u8, quiet: bool) {
    let level = if quiet {
        Level::Error
    } else {
        match verbose {
            0 => base,
            1 => Level::Info.max(base),
            _ => Level::Debug,
        }
    };
    if INITIALISED.set(()).is_ok() {
        THRESHOLD.store(level as u8, Ordering::Relaxed);
    }
}

/// The active threshold.
#[must_use]
pub fn threshold() -> Level {
    match THRESHOLD.load(Ordering::Relaxed) {
        0 => Level::Error,
        1 => Level::Warn,
        3 => Level::Debug,
        _ => Level::Info,
    }
}

/// Whether a message at `level` would be emitted.
///
/// Worth checking before building an expensive message string in a hot loop.
#[must_use]
pub fn enabled(level: Level) -> bool {
    level <= threshold()
}

/// Logs a failure.
pub fn error(msg: &str) {
    emit(Level::Error, msg);
}

/// Logs a degraded-but-continuing condition.
pub fn warn(msg: &str) {
    emit(Level::Warn, msg);
}

/// Logs a lifecycle event.
pub fn info(msg: &str) {
    emit(Level::Info, msg);
}

/// Logs a detail useful only when diagnosing.
pub fn debug(msg: &str) {
    emit(Level::Debug, msg);
}

/// Writes one line to stderr if `level` passes the threshold.
///
/// Failures to write are dropped deliberately: a broken stderr pipe (`nodh ... 2>&1 |
/// head`) must not abort a backup that is otherwise succeeding.
fn emit(level: Level, msg: &str) {
    if !enabled(level) {
        return;
    }
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "{} level={} {}", timestamp(), level.as_str(), msg).ok();
}

/// Current UTC time, RFC 3339, second precision.
///
/// Re-exported from `nodh-core` so the log prefix and every `created_at` column agree on
/// one format. The formatting itself lives there because `nodh-engine` writes those
/// columns without going through the logger.
#[must_use]
pub fn timestamp() -> String {
    nodh_core::time::now_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_names_parse_case_insensitively() {
        assert_eq!(Level::parse("ERROR"), Some(Level::Error));
        assert_eq!(Level::parse(" warn "), Some(Level::Warn));
        assert_eq!(Level::parse("warning"), Some(Level::Warn));
        assert_eq!(Level::parse("Info"), Some(Level::Info));
        assert_eq!(Level::parse("debug"), Some(Level::Debug));
    }

    #[test]
    fn an_unknown_level_is_rejected_not_defaulted() {
        // Defaulting here would hide a typo in NODH_LOG_LEVEL forever.
        assert_eq!(Level::parse("verbose"), None);
        assert_eq!(Level::parse(""), None);
    }

    #[test]
    fn levels_order_from_least_to_most_verbose() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
    }

    #[test]
    fn the_default_level_is_info() {
        assert_eq!(Level::default(), Level::Info);
    }

    #[test]
    fn the_log_prefix_uses_the_same_clock_as_the_database_columns() {
        // The formatting is tested in nodh-core::time; what matters here is that the
        // logger has not grown a second, subtly different one.
        let ts = timestamp();
        assert_eq!(ts.len(), 20, "{ts}");
        assert!(ts.ends_with('Z'), "{ts}");
    }
}
