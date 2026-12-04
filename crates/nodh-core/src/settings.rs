//! Shared key names and validation for the layered settings store.
//!
//! `nodh-index` owns the SQL and the flow > location > global priority
//! (`nodh_index::store::settings`); this gives `nodh-cli` and `nodh-engine` one place to
//! agree on a setting's name and what a valid value looks like, so `nodh settings set`
//! and whatever reads the value back — `nodh prune`, `nodh backup`, so far — cannot drift
//! apart.

use crate::error::{NodhError, Result};

/// How many days a `DeletedFromSource` file's destination copy is kept before `nodh
/// prune` removes it.
pub const KEY_PRUNE_DAYS: &str = "prune_days";

/// Parses and validates a `prune_days` value.
///
/// Rejects `0` rather than reading it as "prune everything right now" — that reading
/// is almost always a typo for a small retention window, and a run that really means
/// to prune everything should say so at the command line (`--older-than-days 0`),
/// not inherit it silently from a stored default.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not a positive whole number.
pub fn parse_prune_days(raw: &str) -> Result<u32> {
    let days: u32 = raw.parse().map_err(|_| NodhError::Validation {
        message: format!("{KEY_PRUNE_DAYS} must be a positive whole number of days, got {raw:?}"),
    })?;
    if days == 0 {
        return Err(NodhError::Validation {
            message: format!("{KEY_PRUNE_DAYS} must be at least 1"),
        });
    }
    Ok(days)
}

/// How many days a source file must have been `Verified` before `--delete-source`
/// will remove it.
pub const KEY_DELETE_SOURCE_DAYS: &str = "delete_source_days";

/// Parses and validates a `delete_source_days` value.
///
/// Rejects `0` for the same reason [`parse_prune_days`] does: "delete immediately"
/// should be said explicitly at the command line, not inherited silently from a
/// stored default.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not a positive whole number.
pub fn parse_delete_source_days(raw: &str) -> Result<u32> {
    let days: u32 = raw.parse().map_err(|_| NodhError::Validation {
        message: format!(
            "{KEY_DELETE_SOURCE_DAYS} must be a positive whole number of days, got {raw:?}"
        ),
    })?;
    if days == 0 {
        return Err(NodhError::Validation {
            message: format!("{KEY_DELETE_SOURCE_DAYS} must be at least 1"),
        });
    }
    Ok(days)
}

/// Whether a stop request finishes the file in flight before stopping.
///
/// Only `"after_current_file"` is accepted today. [`crate::Cancel`] already has a
/// second, more urgent level (`Cancel::is_urgent`), reached today only by a second
/// Ctrl-C in the CLI — nothing yet surfaces that level as a configurable default, so
/// accepting `"immediately"` here would promise a mode this setting cannot select.
pub const KEY_STOP_BEHAVIOR: &str = "stop_behavior";

/// The only value [`KEY_STOP_BEHAVIOR`] accepts today.
pub const STOP_BEHAVIOR_AFTER_CURRENT_FILE: &str = "after_current_file";

/// Parses and validates a `stop_behavior` value.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not `"after_current_file"`. `"immediately"`
/// gets its own message, since it names a real [`crate::Cancel`] level rather than a typo.
pub fn parse_stop_behavior(raw: &str) -> Result<&'static str> {
    if raw == STOP_BEHAVIOR_AFTER_CURRENT_FILE {
        return Ok(STOP_BEHAVIOR_AFTER_CURRENT_FILE);
    }
    if raw == "immediately" {
        return Err(NodhError::Validation {
            message: format!(
                "{KEY_STOP_BEHAVIOR} does not support \"immediately\" yet: only \
                 {STOP_BEHAVIOR_AFTER_CURRENT_FILE:?} is implemented"
            ),
        });
    }
    Err(NodhError::Validation {
        message: format!(
            "{KEY_STOP_BEHAVIOR} must be {STOP_BEHAVIOR_AFTER_CURRENT_FILE:?}, got {raw:?}"
        ),
    })
}

/// How many parallel writer threads a backup run uses.
pub const KEY_WRITERS: &str = "writers";

/// Parses and validates a `writers` value.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not a whole number from 1 to 64.
pub fn parse_writers(raw: &str) -> Result<u16> {
    let writers: u16 = raw.parse().map_err(|_| NodhError::Validation {
        message: format!("{KEY_WRITERS} must be a whole number from 1 to 64, got {raw:?}"),
    })?;
    if !(1..=64).contains(&writers) {
        return Err(NodhError::Validation {
            message: format!("{KEY_WRITERS} must be from 1 to 64, got {writers}"),
        });
    }
    Ok(writers)
}

/// Which file metadata a backup run trusts to skip re-hashing an unchanged file.
pub const KEY_FILES_CACHE: &str = "files_cache";

/// Parses and validates a `files_cache` value.
///
/// Returns the canonical string rather than an owned `nodh-engine` enum, keeping
/// `nodh-core` free of `nodh-engine` types — callers map the result to their own cache-key
/// type.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not one of the four known cache keys.
pub fn parse_files_cache(raw: &str) -> Result<&'static str> {
    match raw {
        "ctime,inode,size" => Ok("ctime,inode,size"),
        "mtime,size" => Ok("mtime,size"),
        "size" => Ok("size"),
        "disabled" => Ok("disabled"),
        _ => Err(NodhError::Validation {
            message: format!(
                "{KEY_FILES_CACHE} must be one of \"ctime,inode,size\", \"mtime,size\", \
                 \"size\", \"disabled\", got {raw:?}"
            ),
        }),
    }
}

/// Whether a backup run ignores inode changes when comparing cached file metadata.
///
/// Resolved against different location scopes by different callers: the destination
/// in the backup/diff path, the source in delete-source — the setting itself doesn't
/// care which, it just validates a bool.
pub const KEY_IGNORE_INODE: &str = "ignore_inode";

/// Whether a backup run prefers a filesystem clone over a full copy when the
/// destination supports it.
pub const KEY_CLONE_FILES: &str = "clone_files";

fn parse_bool_setting(key: &str, raw: &str) -> Result<bool> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(NodhError::Validation {
            message: format!("{key} must be \"true\" or \"false\", got {raw:?}"),
        }),
    }
}

/// Parses and validates an `ignore_inode` value.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not `"true"` or `"false"`.
pub fn parse_ignore_inode(raw: &str) -> Result<bool> {
    parse_bool_setting(KEY_IGNORE_INODE, raw)
}

/// Parses and validates a `clone_files` value.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not `"true"` or `"false"`.
pub fn parse_clone_files(raw: &str) -> Result<bool> {
    parse_bool_setting(KEY_CLONE_FILES, raw)
}

/// When a copied file's bytes must be on the drive: see [`Durability`].
pub const KEY_DURABILITY: &str = "durability";

/// When a copied file's bytes must be on the drive.
///
/// Either way, the index records a file as copied only after its bytes are on the
/// drive: before each index commit, the run flushes the destination. The two modes
/// differ in what a power cut or an unplugged drive can leave at the destination
/// itself, in the middle of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Durability {
    /// Waits until each file's bytes are on the drive before it takes the file's final
    /// name. A file with its final name is complete, even after a power cut.
    #[default]
    Safe,
    /// Gives each file its final name without that wait. A power cut or an unplugged
    /// drive during a run can leave files at the destination that have their final
    /// name but are empty or incomplete. The index does not record those files, so the
    /// next run copies them again from the source, and `nodh verify` reports them.
    Fast,
}

impl Durability {
    /// The stored and printed form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Fast => "fast",
        }
    }
}

/// Parses and validates a `durability` value.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `raw` is not `"safe"` or `"fast"`.
pub fn parse_durability(raw: &str) -> Result<Durability> {
    match raw {
        "safe" => Ok(Durability::Safe),
        "fast" => Ok(Durability::Fast),
        _ => Err(NodhError::Validation {
            message: format!("{KEY_DURABILITY} must be \"safe\" or \"fast\", got {raw:?}"),
        }),
    }
}

/// How many days may pass between full verifies (`nodh verify --all`) of a flow.
///
/// A backup trusts the index for what is at the destination: a copy deleted or damaged
/// there after it was verified stays `Verified`, so the next backup calls it unchanged.
/// A full verify re-reads every copy and marks such a row `Failed`, which the next
/// backup copies again. When this many days have passed, `nodh backup` runs one after a
/// clean run.
pub const KEY_VERIFY_ALL_DAYS: &str = "verify_all_days";

/// [`KEY_VERIFY_ALL_DAYS`] when no scope sets it.
pub const DEFAULT_VERIFY_ALL_DAYS: u32 = 30;

/// The [`KEY_VERIFY_ALL_DAYS`] value that turns the scheduled full verify off.
pub const VERIFY_ALL_OFF: &str = OFF;

/// Parses a `verify_all_days` value: a positive number of days, or `off`.
///
/// Returns `None` for `off`.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] for anything else, `0` included: "verify on every
/// run" is `nodh backup` followed by `nodh verify --all`, said explicitly.
pub fn parse_verify_all_days(raw: &str) -> Result<Option<u32>> {
    parse_count_or_off(KEY_VERIFY_ALL_DAYS, "days", raw, u32::MAX)
}

/// How many hours may pass between scheduled backups of a flow, or `off`.
///
/// `nodh schedule run-due` starts a backup of each flow whose last clean backup is this
/// old or older. The operating system runs that command once an hour (see `nodh
/// schedule install`), so an interval under one hour cannot be met and is not accepted.
/// No value at any scope means off: a flow is backed up only when someone asks until a
/// person turns its schedule on.
pub const KEY_BACKUP_EVERY_HOURS: &str = "backup_every_hours";

/// The longest [`KEY_BACKUP_EVERY_HOURS`] interval: one year.
pub const MAX_BACKUP_EVERY_HOURS: u32 = 24 * 366;

/// The [`KEY_BACKUP_EVERY_HOURS`] value that turns scheduled backups off.
///
/// A flow or a location sets `off` to stop the schedule that a wider scope turns on.
pub const BACKUP_EVERY_OFF: &str = OFF;

/// Parses a `backup_every_hours` value: a whole number of hours from 1 to
/// [`MAX_BACKUP_EVERY_HOURS`], or `off`.
///
/// Returns `None` for `off`.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] for anything else, `0` included.
pub fn parse_backup_every_hours(raw: &str) -> Result<Option<u32>> {
    parse_count_or_off(KEY_BACKUP_EVERY_HOURS, "hours", raw, MAX_BACKUP_EVERY_HOURS)
}

/// The value that turns off a setting that repeats on an interval.
const OFF: &str = "off";

/// Parses [`OFF`] as `None`, or a whole number from 1 to `max` as `Some`.
fn parse_count_or_off(key: &str, unit: &str, raw: &str, max: u32) -> Result<Option<u32>> {
    if raw == OFF {
        return Ok(None);
    }
    match raw.parse::<u32>() {
        Ok(count) if (1..=max).contains(&count) => Ok(Some(count)),
        _ => Err(NodhError::Validation {
            message: format!(
                "{key} must be a whole number of {unit} from 1 to {max} or \"{OFF}\", got {raw:?}"
            ),
        }),
    }
}

/// Glob patterns every backup run skips, on top of each Flow's own exclude list.
///
/// Global scope only: a Flow already has its own list, so a per-Location layer would
/// add a third place to look for one rule without a use that needs it.
pub const KEY_EXCLUDES: &str = "excludes";

/// Global exclude patterns that one Flow or one source Location does not apply.
///
/// Stored one pattern per line, like [`KEY_EXCLUDES`]. The lists add up: a run drops a
/// global pattern if its Flow or its source Location names it. This lets one source
/// keep, for example, `node_modules/` that every other Flow skips.
pub const KEY_SKIP_GLOBAL_EXCLUDES: &str = "skip_global_excludes";

/// Removes the patterns in `skipped` from `global`, keeping the order of `global`.
#[must_use]
pub fn without_skipped(global: Vec<String>, skipped: &[String]) -> Vec<String> {
    global
        .into_iter()
        .filter(|pattern| !skipped.contains(pattern))
        .collect()
}

/// Splits a stored `excludes` value into its patterns, one per line.
///
/// Blank lines and surrounding spaces are dropped, so a value typed into a text box
/// round-trips without empty patterns.
#[must_use]
pub fn split_excludes(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Validates `excludes` patterns and joins them into the stored form.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if a pattern is not a valid glob.
pub fn join_excludes(patterns: &[String]) -> Result<String> {
    let patterns = split_excludes(&patterns.join("\n"));
    crate::ScanCfg::new(&patterns)?;
    Ok(patterns.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durability_round_trips_and_rejects_other_spellings() {
        for mode in [Durability::Safe, Durability::Fast] {
            assert_eq!(parse_durability(mode.as_str()).unwrap(), mode);
        }
        for bad in ["", "Safe", "FAST", "none", "true"] {
            assert_eq!(parse_durability(bad).unwrap_err().exit_code(), 2, "{bad:?}");
        }
        assert_eq!(Durability::default(), Durability::Safe);
    }

    #[test]
    fn excludes_round_trip_without_blank_lines() {
        let stored = join_excludes(&[
            "  node_modules/** ".to_owned(),
            String::new(),
            "*.tmp".to_owned(),
        ])
        .unwrap();
        assert_eq!(stored, "node_modules/**\n*.tmp");
        assert_eq!(split_excludes(&stored), vec!["node_modules/**", "*.tmp"]);
    }

    #[test]
    fn skipped_global_patterns_are_removed_in_order() {
        let global = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(without_skipped(global, &["b".to_owned()]), vec!["a", "c"]);
    }

    #[test]
    fn an_invalid_exclude_pattern_is_rejected() {
        let err = join_excludes(&["[".to_owned()]).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn a_positive_integer_parses() {
        assert_eq!(parse_prune_days("5").unwrap(), 5);
        assert_eq!(parse_prune_days("365").unwrap(), 365);
    }

    #[test]
    fn zero_is_rejected() {
        let err = parse_prune_days("0").unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("at least 1"), "{err}");
    }

    #[test]
    fn non_numeric_input_is_rejected() {
        for bad in ["", "five", "3.5", "-1", " 5"] {
            let err = parse_prune_days(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn delete_source_days_accepts_a_positive_integer() {
        assert_eq!(parse_delete_source_days("5").unwrap(), 5);
        assert_eq!(parse_delete_source_days("365").unwrap(), 365);
    }

    #[test]
    fn delete_source_days_rejects_zero() {
        let err = parse_delete_source_days("0").unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("at least 1"), "{err}");
    }

    #[test]
    fn delete_source_days_rejects_non_numeric_input() {
        for bad in ["", "five", "3.5", "-1", " 5"] {
            let err = parse_delete_source_days(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn stop_behavior_accepts_the_only_supported_value() {
        assert_eq!(
            parse_stop_behavior("after_current_file").unwrap(),
            STOP_BEHAVIOR_AFTER_CURRENT_FILE
        );
    }

    #[test]
    fn stop_behavior_rejects_immediately_with_a_not_implemented_message() {
        let err = parse_stop_behavior("immediately").unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("does not support"), "{err}");
    }

    #[test]
    fn stop_behavior_rejects_garbage() {
        for bad in ["", "now", "AFTER_CURRENT_FILE", " after_current_file"] {
            let err = parse_stop_behavior(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn writers_accepts_the_full_range() {
        assert_eq!(parse_writers("1").unwrap(), 1);
        assert_eq!(parse_writers("64").unwrap(), 64);
    }

    #[test]
    fn writers_rejects_out_of_range_and_non_numeric() {
        for bad in ["0", "65", "", "four", "3.5", "-1"] {
            let err = parse_writers(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn files_cache_accepts_the_four_known_keys() {
        for good in ["ctime,inode,size", "mtime,size", "size", "disabled"] {
            assert_eq!(parse_files_cache(good).unwrap(), good);
        }
    }

    #[test]
    fn files_cache_rejects_a_prefix_or_case_variant() {
        for bad in ["ctime,inode", "Size", "DISABLED", "", "none"] {
            let err = parse_files_cache(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn ignore_inode_accepts_true_and_false() {
        assert!(parse_ignore_inode("true").unwrap());
        assert!(!parse_ignore_inode("false").unwrap());
    }

    #[test]
    fn ignore_inode_rejects_other_spellings() {
        for bad in ["1", "yes", "True", "FALSE", ""] {
            let err = parse_ignore_inode(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn clone_files_accepts_true_and_false() {
        assert!(parse_clone_files("true").unwrap());
        assert!(!parse_clone_files("false").unwrap());
    }

    #[test]
    fn clone_files_rejects_other_spellings() {
        for bad in ["1", "yes", "True", "FALSE", ""] {
            let err = parse_clone_files(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn verify_all_days_accepts_days_or_off() {
        assert_eq!(parse_verify_all_days("30").unwrap(), Some(30));
        assert_eq!(parse_verify_all_days("off").unwrap(), None);
        for bad in ["0", "", "-1", "never", "3.5"] {
            let err = parse_verify_all_days(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }

    #[test]
    fn backup_every_hours_accepts_hours_or_off() {
        assert_eq!(parse_backup_every_hours("1").unwrap(), Some(1));
        assert_eq!(parse_backup_every_hours("24").unwrap(), Some(24));
        assert_eq!(
            parse_backup_every_hours(&MAX_BACKUP_EVERY_HOURS.to_string()).unwrap(),
            Some(MAX_BACKUP_EVERY_HOURS)
        );
        assert_eq!(parse_backup_every_hours(BACKUP_EVERY_OFF).unwrap(), None);
    }

    #[test]
    fn backup_every_hours_rejects_zero_too_long_and_other_spellings() {
        let too_long = (MAX_BACKUP_EVERY_HOURS + 1).to_string();
        for bad in ["0", "", "-1", "1.5", "Off", "daily", too_long.as_str()] {
            let err = parse_backup_every_hours(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad:?}");
        }
    }
}
