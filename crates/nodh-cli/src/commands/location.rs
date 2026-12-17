//! `nodh location` — register, list, re-probe and forget places.

use crate::cli::{
    GlobalArgs, ListArgs, LocationAddArgs, LocationCmd, LocationEditArgs, LocationKeysArgs,
    LocationKindArg, LocationRefArgs, OutputFormat,
};
use crate::config::Config;
use crate::keys_input;
use crate::logger;
use crate::output::{self, format_for};
use nodh_core::{NodhError, Result, S3Config};
use nodh_engine::{backend, locations, s3_keys};
use nodh_fs_s3::{Keys, credentials};
use nodh_index::LocationRow;
use std::io::Write;

/// Dispatches a `nodh location` subcommand.
///
/// # Errors
///
/// Returns whatever the underlying engine call returns.
pub fn run(cmd: &LocationCmd, global: &GlobalArgs, config: &Config) -> Result<()> {
    let dry_run = global.dry_run;
    match cmd {
        LocationCmd::Add(args) => add(args, config, dry_run),
        LocationCmd::Ls(args) => list(args, global, config),
        LocationCmd::Probe(args) => probe(args, config, dry_run),
        LocationCmd::Edit(args) => edit(args, global, config),
        LocationCmd::Keys(args) => replace_keys(args, config, dry_run),
        LocationCmd::Rm(args) => remove(args, config, dry_run),
    }
}

/// Assembles the S3 config from `args`, if `--kind s3` was given. Its `credential_env` is
/// empty when the location gets keys of its own, because the engine picks that name.
///
/// Split out because clap's derive cannot express "these flags are required only when
/// `--kind s3`, and forbidden otherwise" declaratively — the same reason `backup.rs`
/// checks `--flow`/`--auto` by hand instead of via a clap attribute.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if an S3-only flag is given without `--kind s3`,
/// `--kind s3` is missing `--bucket`, `--keys-from` names a location without keys, or a
/// given prefix is malformed.
fn build_s3_config(args: &LocationAddArgs, config: &Config) -> Result<Option<S3Config>> {
    if matches!(args.kind, LocationKindArg::Local) {
        let s3_only_given = args.bucket.is_some()
            || args.endpoint.is_some()
            || args.region.is_some()
            || args.path_style
            || args.keys_from.is_some()
            || args.keys_stdin
            || args.credential_env.is_some();
        return if s3_only_given {
            Err(NodhError::Validation {
                message: "--bucket, --endpoint, --region, --path-style, --keys-from, \
                          --keys-stdin and --credential-env only apply with --kind s3"
                    .to_owned(),
            })
        } else {
            Ok(None)
        };
    }

    let Some(bucket) = &args.bucket else {
        return Err(NodhError::Validation {
            message: "--kind s3 needs --bucket".to_owned(),
        });
    };
    let credential_env = match &args.keys_from {
        Some(name) => Some(s3_keys::prefix_of(&config.open_db()?, name)?),
        None => args.credential_env.clone(),
    };
    let mut s3 = S3Config {
        bucket: bucket.clone(),
        endpoint: args.endpoint.clone(),
        region: args.region.clone(),
        path_style: args.path_style,
        credential_env: credential_env.clone().unwrap_or_default(),
    };
    s3.trim_endpoint();
    if credential_env.is_some() {
        s3.validate()?;
    }
    Ok(Some(s3))
}

/// Registers a place and prints what its filesystem can store.
fn add(args: &LocationAddArgs, config: &Config, dry_run: bool) -> Result<()> {
    let request = locations::AddRequest {
        path: args.path.clone(),
        name: args.name.clone(),
        kind: args.kind.into(),
        s3: build_s3_config(args, config)?,
    };
    let needs_keys = request
        .s3
        .as_ref()
        .is_some_and(|s3| s3.credential_env.is_empty());
    let keys = needs_keys
        .then(|| keys_input::read(args.keys_stdin))
        .transpose()?;

    if dry_run {
        return preview(&request, keys.as_ref());
    }

    let conn = config.open_db()?;
    let row = match &keys {
        Some(keys) => s3_keys::add_location(&conn, &request, keys)?,
        None => locations::add(&conn, &request)?,
    };
    logger::info(&format!(
        "event=location_added name={} kind={} fs={} path=\"{}\"",
        row.location.name,
        row.location.kind,
        row.location.caps.fs_type,
        row.location.path.display()
    ));

    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "Registered {} as \"{}\".",
        row.location.path.display(),
        row.location.name
    )
    .ok();
    if keys.is_some() {
        write_saved(&mut out);
    }
    writeln!(out).ok();
    output::write_caps(&mut out, &row.location.caps);
    warn_if_read_only(&mut out, backend::check_writable(&row.location));
    writeln!(
        out,
        "\nNext: nodh flow add --from {} --to <location>",
        row.location.name
    )
    .ok();
    Ok(())
}

/// Prints what [`add`] would register.
///
/// Still probes, because the capability report *is* the answer the user came for and it is
/// read-only from their point of view — the probe cleans up after itself. Nothing reaches
/// the catalog or the key file.
fn preview(request: &locations::AddRequest, keys: Option<&Keys>) -> Result<()> {
    let (row, writable) = if let Some(keys) = keys {
        let row = s3_keys::preview_location(request, keys)?;
        let writable = s3_keys::check_writable(&row.location, keys);
        (row, writable)
    } else {
        let row = locations::preview(request)?;
        let writable = backend::check_writable(&row.location);
        (row, writable)
    };
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "Would register {} as \"{}\".",
        row.location.path.display(),
        row.location.name
    )
    .ok();
    writeln!(out).ok();
    output::write_caps(&mut out, &row.location.caps);
    warn_if_read_only(&mut out, writable);
    writeln!(
        out,
        "\nNothing was written. Re-run without --dry-run to apply."
    )
    .ok();
    Ok(())
}

/// Replaces the saved S3 keys of a location, and of every location that shares them.
fn replace_keys(args: &LocationKeysArgs, config: &Config, dry_run: bool) -> Result<()> {
    let conn = config.open_db()?;
    let sharing = s3_keys::sharing(&conn, &args.name)?;
    if sharing.len() > 1 {
        let names: Vec<&str> = sharing.iter().map(|l| l.name.as_str()).collect();
        // On stderr with the prompts, so that the person sees it before they type.
        writeln!(
            std::io::stderr(),
            "These locations share one set of keys, and all of them get the new one: {}.",
            names.join(", ")
        )
        .ok();
    }
    let keys = keys_input::read(args.keys_stdin)?;

    if dry_run {
        s3_keys::check(&conn, &args.name, &keys)?;
        writeln!(
            std::io::stdout().lock(),
            "The keys work. Nothing was written. Re-run without --dry-run to save them."
        )
        .ok();
        return Ok(());
    }

    let locations = s3_keys::replace(&conn, &args.name, &keys)?;
    logger::info(&format!("event=location_keys_saved name={}", args.name));

    let mut out = std::io::stdout().lock();
    write_saved(&mut out);
    for location in &locations {
        if let Err(e) = s3_keys::check_writable(location, &keys) {
            writeln!(
                out,
                "\nThe new keys can read \"{}\" but not write to it, so a backup to it will \
                 fail: {}",
                location.name,
                e.user_message()
            )
            .ok();
        }
    }
    let prefix = s3_keys::prefix_of(&conn, &args.name)?;
    if credentials::set_in_env(&prefix) {
        logger::warn(&format!(
            "event=saved_keys_not_used location=\"{}\" detail=\"the variables {prefix}_* are \
             set in this environment, and nodh uses them in place of the saved keys. Unset \
             them to use the saved keys.\"",
            args.name
        ));
    }
    Ok(())
}

fn write_saved(out: &mut impl Write) {
    if let Some(file) = credentials::file() {
        writeln!(out, "Connected. The keys are saved in {}.", file.display()).ok();
    }
}

/// Prints every registered location.
fn list(args: &ListArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let rows = locations::list(&conn)?;
    let mut out = std::io::stdout().lock();

    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            for row in &rows {
                writeln!(out, "{}", to_json(row)).ok();
            }
        }
        OutputFormat::Human => {
            if rows.is_empty() {
                writeln!(out, "No locations registered yet.").ok();
                writeln!(out, "Add one with: nodh location add <path>").ok();
                return Ok(());
            }
            let table: Vec<[String; 4]> = rows
                .iter()
                .map(|row| {
                    [
                        row.location.name.clone(),
                        row.location.kind.to_string(),
                        row.location.caps.fs_type.clone(),
                        row.location.path.display().to_string(),
                    ]
                })
                .collect();
            output::write_table(&mut out, &["NAME", "KIND", "FS", "PATH"], &table);
        }
    }
    Ok(())
}

/// Re-measures a location's capabilities.
fn probe(args: &LocationRefArgs, config: &Config, dry_run: bool) -> Result<()> {
    let conn = config.open_db()?;

    if dry_run {
        let row = locations::get(&conn, &args.name)?;
        let mut out = std::io::stdout().lock();
        writeln!(out, "Would re-probe \"{}\". Currently:", row.location.name).ok();
        writeln!(out).ok();
        output::write_caps(&mut out, &row.location.caps);
        return Ok(());
    }

    let row = locations::reprobe(&conn, &args.name)?;
    logger::info(&format!(
        "event=location_probed name={} fs={} ownership={} mtime_ns={}",
        row.location.name,
        row.location.caps.fs_type,
        row.location.caps.ownership,
        row.location.caps.mtime_granularity_ns
    ));

    let mut out = std::io::stdout().lock();
    writeln!(out, "Re-probed \"{}\".", row.location.name).ok();
    writeln!(out).ok();
    output::write_caps(&mut out, &row.location.caps);
    warn_if_read_only(&mut out, backend::check_writable(&row.location));
    Ok(())
}

/// Says so when a bucket can be listed but not written to. A warning and not a refusal, because
/// a read-only bucket is still a good source.
fn warn_if_read_only(out: &mut impl Write, writable: Result<()>) {
    if let Err(e) = writable {
        writeln!(
            out,
            "\nThis location can be read but not written to, so it can only be a source: {}",
            e.user_message()
        )
        .ok();
    }
}

/// Changes a location's name.
///
/// Only the catalog changes, so `--dry-run` has nothing risky to preview beyond the
/// checks themselves; it reports what would change and writes nothing.
fn edit(args: &LocationEditArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let Some(new_name) = args.new_name.clone() else {
        return Err(NodhError::Validation {
            message: "nothing to change. Pass --name <NEW_NAME>".to_owned(),
        });
    };
    let conn = config.open_db()?;
    let old = locations::get(&conn, &args.name)?;

    if global.dry_run {
        nodh_core::name::validate(&new_name)?;
        writeln!(
            std::io::stdout().lock(),
            "Would rename \"{}\" to \"{new_name}\". Nothing was written.",
            old.location.name
        )
        .ok();
        return Ok(());
    }

    let row = locations::edit(
        &conn,
        &args.name,
        &locations::EditRequest {
            name: Some(new_name),
        },
    )?;
    logger::info(&format!(
        "event=location_renamed from={} to={}",
        old.location.name, row.location.name
    ));

    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            writeln!(out, "{}", to_json(&row)).ok();
        }
        OutputFormat::Human => {
            writeln!(
                out,
                "Renamed \"{}\" to \"{}\". The files at {} were not touched.",
                old.location.name,
                row.location.name,
                row.location.path.display()
            )
            .ok();
            writeln!(
                out,
                "Scripts that name this location must use \"{}\" now.",
                row.location.name
            )
            .ok();
        }
    }
    Ok(())
}

/// Forgets a location, refusing while a flow still uses it.
fn remove(args: &LocationRefArgs, config: &Config, dry_run: bool) -> Result<()> {
    let conn = config.open_db()?;

    if dry_run {
        let row = locations::get(&conn, &args.name)?;
        writeln!(
            std::io::stdout().lock(),
            "Would forget \"{}\" ({}). The files there are not touched.",
            row.location.name,
            row.location.path.display()
        )
        .ok();
        return Ok(());
    }

    let location = locations::remove(&conn, &args.name)?;
    logger::info(&format!("event=location_removed name={}", location.name));

    writeln!(
        std::io::stdout().lock(),
        "Forgot \"{}\". The files at {} were not touched.",
        location.name,
        location.path.display()
    )
    .ok();
    Ok(())
}

/// Renders one location as a single JSON object.
///
/// Hand-built rather than derived: the wire shape is a public interface that scripts
/// will depend on, and deriving it from the storage struct would let a refactor
/// rename a field for everyone downstream.
fn to_json(row: &LocationRow) -> String {
    let loc = &row.location;
    let caps = &loc.caps;
    format!(
        "{{\"name\":{},\"kind\":{},\"path\":{},\"uuid\":{},\"fs_type\":{},\
         \"lossless\":{},\"probed_at\":{},\"created_at\":{}}}",
        output::json_string(&loc.name),
        output::json_string(loc.kind.as_str()),
        output::json_path(&loc.path),
        output::json_string(&loc.uuid),
        output::json_string(&caps.fs_type),
        caps.is_lossless(),
        loc.probed_at
            .as_deref()
            .map_or_else(|| "null".to_owned(), output::json_string),
        output::json_string(&loc.created_at),
    )
}
