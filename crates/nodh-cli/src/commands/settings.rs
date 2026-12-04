//! `nodh settings` — get, set, unset and list layered configuration.
//!
//! Three scopes: global, one location, or one flow. Each of `get`/`set`/`unset`/`ls`
//! reads or writes exactly the scope it was given — nothing here resolves an
//! effective value across scopes. The flow > location > global priority a value is
//! actually read back with belongs to whatever consumes it (`nodh prune`, so far), via
//! [`nodh_index::store::settings::resolve`].

use crate::cli::{
    GlobalArgs, OutputFormat, SettingsCmd, SettingsGetArgs, SettingsLsArgs, SettingsScopeArgs,
    SettingsSetArgs, SettingsUnsetArgs,
};
use crate::config::Config;
use crate::logger;
use crate::output::{self, format_for};
use nodh_core::Result;
use nodh_engine::{flows, locations};
use nodh_index::Connection;
use nodh_index::store::settings;
use std::io::Write;

/// Dispatches a `nodh settings` subcommand.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if `--location`/`--flow` names something
/// unregistered, or whatever the underlying store call returns.
pub fn run(cmd: &SettingsCmd, global: &GlobalArgs, config: &Config) -> Result<()> {
    match cmd {
        SettingsCmd::Set(args) => set(args, config),
        SettingsCmd::Get(args) => get(args, config),
        SettingsCmd::Unset(args) => unset(args, config),
        SettingsCmd::Ls(args) => list(args, global, config),
    }
}

/// Resolves a `--global`/`--location`/`--flow` group to the `(location_id, flow_id)`
/// pair the store layer keys on.
fn resolve_scope(
    conn: &Connection,
    scope: &SettingsScopeArgs,
) -> Result<(Option<i64>, Option<i64>)> {
    if let Some(name) = &scope.location {
        return Ok((Some(locations::get(conn, name)?.id), None));
    }
    if let Some(name) = &scope.flow {
        return Ok((None, Some(flows::get(conn, name)?.id)));
    }
    debug_assert!(
        scope.global,
        "clap's required group guarantees one of the three"
    );
    Ok((None, None))
}

/// A short label for the scope actually resolved, for confirmation messages.
fn scope_label(scope: &SettingsScopeArgs) -> String {
    if let Some(name) = &scope.location {
        format!("location \"{name}\"")
    } else if let Some(name) = &scope.flow {
        format!("flow \"{name}\"")
    } else {
        "global".to_owned()
    }
}

/// Sets a value at one scope, validating it first if `key` is one this build knows
/// the shape of.
fn set(args: &SettingsSetArgs, config: &Config) -> Result<()> {
    if args.key == nodh_core::settings::KEY_PRUNE_DAYS {
        nodh_core::settings::parse_prune_days(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_DELETE_SOURCE_DAYS {
        nodh_core::settings::parse_delete_source_days(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_STOP_BEHAVIOR {
        nodh_core::settings::parse_stop_behavior(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_WRITERS {
        nodh_core::settings::parse_writers(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_FILES_CACHE {
        nodh_core::settings::parse_files_cache(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_IGNORE_INODE {
        nodh_core::settings::parse_ignore_inode(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_CLONE_FILES {
        nodh_core::settings::parse_clone_files(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_DURABILITY {
        nodh_core::settings::parse_durability(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_VERIFY_ALL_DAYS {
        nodh_core::settings::parse_verify_all_days(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_BACKUP_SCHEDULE {
        nodh_core::settings::parse_backup_schedule(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_SCHEDULE_SKIP_ON_BATTERY {
        nodh_core::settings::parse_schedule_skip_on_battery(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_SCHEDULE_CATCH_UP {
        nodh_core::settings::parse_schedule_catch_up(&args.value)?;
    } else if args.key == nodh_core::settings::KEY_EXCLUDES
        || args.key == nodh_core::settings::KEY_SKIP_GLOBAL_EXCLUDES
    {
        nodh_core::settings::join_excludes(std::slice::from_ref(&args.value))?;
    }

    let conn = config.open_db()?;
    let (location_id, flow_id) = resolve_scope(&conn, &args.scope)?;
    settings::set(&conn, location_id, flow_id, &args.key, &args.value)?;
    // The value is deliberately not logged — a future setting could hold something
    // sensitive, the same reason NodhError::Config never carries an env var's value.
    logger::info(&format!(
        "event=setting_set scope=\"{}\" key={}",
        scope_label(&args.scope),
        args.key
    ));

    writeln!(
        std::io::stdout().lock(),
        "Set {} = {} for {}.",
        args.key,
        args.value,
        scope_label(&args.scope)
    )
    .ok();
    Ok(())
}

/// Prints the value set at one exact scope, or that nothing is set there.
fn get(args: &SettingsGetArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let (location_id, flow_id) = resolve_scope(&conn, &args.scope)?;
    let value = settings::get(&conn, location_id, flow_id, &args.key)?;

    let mut out = std::io::stdout().lock();
    match value {
        Some(value) => writeln!(out, "{value}").ok(),
        None => writeln!(out, "(not set for {})", scope_label(&args.scope)).ok(),
    };
    Ok(())
}

/// Removes the value set at one scope.
fn unset(args: &SettingsUnsetArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let (location_id, flow_id) = resolve_scope(&conn, &args.scope)?;
    settings::unset(&conn, location_id, flow_id, &args.key)?;
    logger::info(&format!(
        "event=setting_unset scope=\"{}\" key={}",
        scope_label(&args.scope),
        args.key
    ));

    writeln!(
        std::io::stdout().lock(),
        "Unset {} for {}.",
        args.key,
        scope_label(&args.scope)
    )
    .ok();
    Ok(())
}

/// Prints every key/value pair set at one scope.
fn list(args: &SettingsLsArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let (location_id, flow_id) = resolve_scope(&conn, &args.scope)?;
    let rows = settings::list(&conn, location_id, flow_id)?;
    let mut out = std::io::stdout().lock();

    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            for (key, value) in &rows {
                writeln!(
                    out,
                    "{{\"key\":{},\"value\":{}}}",
                    output::json_string(key),
                    output::json_string(value)
                )
                .ok();
            }
        }
        OutputFormat::Human => {
            if rows.is_empty() {
                writeln!(out, "No settings set for {}.", scope_label(&args.scope)).ok();
                return Ok(());
            }
            let table: Vec<[String; 2]> = rows.into_iter().map(|(k, v)| [k, v]).collect();
            output::write_table(&mut out, &["KEY", "VALUE"], &table);
        }
    }
    Ok(())
}
