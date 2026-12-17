//! `nodh location` — register, list, re-probe and forget places.

use crate::cli::{
    GlobalArgs, ListArgs, LocationAddArgs, LocationCmd, LocationEditArgs, LocationKindArg,
    LocationRefArgs, OutputFormat,
};
use crate::config::Config;
use crate::logger;
use crate::output::{self, format_for};
use nodh_core::{Location, NodhError, Result, S3Config};
use nodh_engine::{backend, locations};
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
        LocationCmd::Rm(args) => remove(args, config, dry_run),
    }
}

/// Assembles the S3 config from `args`, if `--kind s3` was given.
///
/// Split out because clap's derive cannot express "these flags are required only when
/// `--kind s3`, and forbidden otherwise" declaratively — the same reason `backup.rs`
/// checks `--flow`/`--auto` by hand instead of via a clap attribute.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if an S3-only flag is given without `--kind s3`,
/// `--kind s3` is missing `--bucket` or `--credential-env`, or the assembled config
/// fails its own validation.
fn build_s3_config(args: &LocationAddArgs) -> Result<Option<S3Config>> {
    let s3_only_given = args.bucket.is_some()
        || args.endpoint.is_some()
        || args.region.is_some()
        || args.path_style
        || args.credential_env.is_some();

    match args.kind {
        LocationKindArg::Local => {
            if s3_only_given {
                return Err(NodhError::Validation {
                    message: "--bucket, --endpoint, --region, --path-style and \
                              --credential-env only apply with --kind s3"
                        .to_owned(),
                });
            }
            Ok(None)
        }
        LocationKindArg::S3 => {
            let (Some(bucket), Some(credential_env)) = (&args.bucket, &args.credential_env) else {
                return Err(NodhError::Validation {
                    message: "--kind s3 needs --bucket and --credential-env".to_owned(),
                });
            };
            let config = S3Config {
                bucket: bucket.clone(),
                endpoint: args.endpoint.clone(),
                region: args.region.clone(),
                path_style: args.path_style,
                credential_env: credential_env.clone(),
            };
            config.validate()?;
            Ok(Some(config))
        }
    }
}

/// Registers a place and prints what its filesystem can store.
fn add(args: &LocationAddArgs, config: &Config, dry_run: bool) -> Result<()> {
    let request = locations::AddRequest {
        path: args.path.clone(),
        name: args.name.clone(),
        kind: args.kind.into(),
        s3: build_s3_config(args)?,
    };

    if dry_run {
        // Still probes, because the capability report *is* the answer the user came
        // for and it is read-only from their point of view — the probe cleans up
        // after itself. Nothing reaches the catalog.
        let preview = locations::preview(&request)?;
        let mut out = std::io::stdout().lock();
        writeln!(
            out,
            "Would register {} as \"{}\".",
            preview.location.path.display(),
            preview.location.name
        )
        .ok();
        writeln!(out).ok();
        output::write_caps(&mut out, &preview.location.caps);
        warn_if_read_only(&mut out, &preview.location);
        writeln!(
            out,
            "\nNothing was written. Re-run without --dry-run to apply."
        )
        .ok();
        return Ok(());
    }

    let conn = config.open_db()?;
    let row = locations::add(&conn, &request)?;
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
    writeln!(out).ok();
    output::write_caps(&mut out, &row.location.caps);
    warn_if_read_only(&mut out, &row.location);
    writeln!(
        out,
        "\nNext: nodh flow add --from {} --to <location>",
        row.location.name
    )
    .ok();
    Ok(())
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
    warn_if_read_only(&mut out, &row.location);
    Ok(())
}

/// Says so when a bucket can be listed but not written to. A warning and not a refusal, because
/// a read-only bucket is still a good source.
fn warn_if_read_only(out: &mut impl Write, location: &Location) {
    if let Err(e) = backend::check_writable(location) {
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
