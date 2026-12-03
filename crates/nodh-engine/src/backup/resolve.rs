//! Builds a run's [`Options`] from per-run overrides and the settings store.
//!
//! The CLI, the desktop app and the MCP server all start backups. Each one used to
//! resolve `writers`, `files_cache`, `ignore_inode`, `clone_files` and `durability` itself, so the
//! three could disagree about what a stored setting means. This is the one place that
//! answers that question.

use super::{CacheKey, DiffOpts, Options};
use nodh_core::Result;
use nodh_core::settings::{
    Durability, KEY_CLONE_FILES, KEY_DURABILITY, KEY_FILES_CACHE, KEY_IGNORE_INODE, KEY_WRITERS,
    parse_clone_files, parse_durability, parse_files_cache, parse_ignore_inode, parse_writers,
};
use nodh_index::Connection;
use nodh_index::store::settings;

/// Per-run choices that take precedence over the settings store.
///
/// Every field defaults to "no override", so a caller with no per-run flags (the
/// desktop app, an MCP client) passes `Overrides::default()` plus `dry_run`.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// Report what would change without writing anything.
    pub dry_run: bool,
    /// Extra exclude globs for this run only. The flow's own patterns still apply.
    pub excludes: Vec<String>,
    /// Number of parallel copy threads.
    pub writers: Option<u16>,
    /// Fields that decide whether a file changed.
    pub cache_key: Option<CacheKey>,
    /// Forces inode numbers to be ignored. `false` defers to the settings store: there
    /// is no per-run way to turn a stored `ignore_inode = true` back off.
    pub ignore_inode: bool,
    /// Forces a byte copy instead of a copy-on-write clone. `false` defers to the
    /// settings store.
    pub no_clone: bool,
    /// Whether each file waits for the drive. `None` defers to the settings store.
    pub durability: Option<Durability>,
}

/// Resolves the options for one run of the flow `flow_id`.
///
/// Settings are read at flow scope, then at the destination location (`dst_id`), then
/// globally. The destination is the scope that counts because that is where each of
/// these choices has its effect.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::Catalog`] if the settings store cannot be read, or
/// [`nodh_core::NodhError::Validation`] if a stored value is no longer valid for its
/// key.
pub fn resolve_options(
    conn: &Connection,
    flow_id: i64,
    dst_id: i64,
    overrides: &Overrides,
) -> Result<Options> {
    let read = |key: &str| settings::resolve(conn, key, Some(flow_id), Some(dst_id));

    let writers = match overrides.writers {
        Some(writers) => Some(writers),
        None => read(KEY_WRITERS)?
            .map(|raw| parse_writers(&raw))
            .transpose()?,
    };

    let cache_key = match overrides.cache_key {
        Some(key) => key,
        None => match read(KEY_FILES_CACHE)? {
            Some(raw) => cache_key_from_setting(parse_files_cache(&raw)?),
            None => CacheKey::default(),
        },
    };

    let ignore_inode = resolve_ignore_inode(conn, flow_id, dst_id, overrides.ignore_inode)?;

    let clone_files = if overrides.no_clone {
        false
    } else {
        read(KEY_CLONE_FILES)?
            .map(|raw| parse_clone_files(&raw))
            .transpose()?
            .unwrap_or(true)
    };

    let durability = match overrides.durability {
        Some(mode) => mode,
        None => read(KEY_DURABILITY)?
            .map(|raw| parse_durability(&raw))
            .transpose()?
            .unwrap_or_default(),
    };

    Ok(Options {
        dry_run: overrides.dry_run,
        excludes: overrides.excludes.clone(),
        diff: DiffOpts {
            cache_key,
            ignore_inode,
        },
        clone_files,
        // No caller sets this. The interval follows from what makes resume worth its
        // cost, and only tests override it.
        checkpoint_bytes: None,
        writers: writers.map(usize::from),
        durability,
    })
}

/// Resolves `ignore_inode` against one location: `forced`, else the stored setting,
/// else `false`.
///
/// A backup resolves it against the destination. Delete-source resolves it against
/// the source, because that is where it compares metadata.
///
/// # Errors
///
/// As [`resolve_options`].
pub fn resolve_ignore_inode(
    conn: &Connection,
    flow_id: i64,
    location_id: i64,
    forced: bool,
) -> Result<bool> {
    if forced {
        return Ok(true);
    }
    settings::resolve(conn, KEY_IGNORE_INODE, Some(flow_id), Some(location_id))?
        .map(|raw| parse_ignore_inode(&raw))
        .transpose()
        .map(|value| value.unwrap_or(false))
}

/// Maps a value already checked by [`parse_files_cache`] to its key.
fn cache_key_from_setting(value: &str) -> CacheKey {
    match value {
        "mtime,size" => CacheKey::MtimeSize,
        "size" => CacheKey::Size,
        "disabled" => CacheKey::Disabled,
        // "ctime,inode,size", the only other value the parser returns.
        _ => CacheKey::CtimeInodeSize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parsed_files_cache_value_maps_to_its_key() {
        for (raw, key) in [
            ("ctime,inode,size", CacheKey::CtimeInodeSize),
            ("mtime,size", CacheKey::MtimeSize),
            ("size", CacheKey::Size),
            ("disabled", CacheKey::Disabled),
        ] {
            let parsed = parse_files_cache(raw).expect("valid value");
            assert_eq!(cache_key_from_setting(parsed), key);
        }
    }
}
