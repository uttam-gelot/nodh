//! `nodh status` — the last run, what is left, and whether the backup has gone stale.
//!
//! Answerable with the drive unplugged. The catalog is on the laptop precisely so this
//! command does not need the destination to be mounted.

use crate::cli::{GlobalArgs, OutputFormat, StatusArgs};
use crate::config::Config;
use crate::logger;
use crate::output::{format_for, human_bytes, humanise, json_string, write_table};
use nodh_core::Result;
use nodh_engine::status::{self, Status};
use std::io::Write;

/// Reports on one flow, or on every flow.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if a named flow is unknown, or
/// [`nodh_core::NodhError::Catalog`] if the catalog cannot be read.
pub fn run(args: &StatusArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;

    // The argument wins, then `NODH_FLOW`, then every flow. `NODH_FLOW` exists so a
    // scheduled job and the shell a person is typing into can share one setting.
    let named = args.flow.clone().or_else(|| config.flow.clone());
    let statuses = match named {
        Some(name) => vec![status::of(&conn, &name)?],
        None => status::all(&conn)?,
    };

    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Human => write_human(&mut out, &statuses),
        OutputFormat::Json => write_json(&mut out, &statuses),
    }

    // Stale flows are reported on stderr as well as in the table, and unprompted. The
    // worst failure of a backup tool is the silent one: a scheduled job that broke in
    // March and said nothing until someone needed a file in November.
    for status in statuses.iter().filter(|s| s.is_stale()) {
        match status.age_secs() {
            Some(age) => logger::warn(&format!(
                "event=stale flow={} days={}",
                status.flow,
                age / 86_400
            )),
            None => logger::warn(&format!("event=never_completed flow={}", status.flow)),
        }
    }

    Ok(())
}

/// Writes the aligned table.
fn write_human(out: &mut impl Write, statuses: &[Status]) {
    if statuses.is_empty() {
        writeln!(
            out,
            "No flows yet. Start with: nodh flow add --from <loc> --to <loc>"
        )
        .ok();
        return;
    }

    let rows: Vec<[String; 6]> = statuses
        .iter()
        .map(|s| {
            [
                s.flow.clone(),
                format!("{} -> {}", s.src, s.dst),
                last_run_column(s),
                s.counts.total().to_string(),
                s.counts.outstanding().to_string(),
                human_bytes(u64::try_from(s.bytes).unwrap_or(0)),
            ]
        })
        .collect();

    write_table(
        out,
        &["FLOW", "PAIR", "LAST RUN", "FILES", "LEFT", "SIZE"],
        &rows,
    );
}

/// How the last run is summarised in one column.
///
/// A run that is still marked `running` had its process killed; saying so is more
/// useful than printing its start time as though it were a result.
fn last_run_column(status: &Status) -> String {
    if status.was_interrupted() {
        return "interrupted".to_owned();
    }
    match (&status.last_complete, status.age_secs()) {
        (Some(_), Some(age)) => format!("{} ago{}", humanise(age), stale_marker(status)),
        _ => "never".to_owned(),
    }
}

/// The suffix that makes a stale flow visible in a table someone is skimming.
fn stale_marker(status: &Status) -> &'static str {
    if status.is_stale() { " (STALE)" } else { "" }
}

/// One object per line, for `jq`.
fn write_json(out: &mut impl Write, statuses: &[Status]) {
    for s in statuses {
        writeln!(
            out,
            r#"{{"flow":{},"src":{},"dst":{},"last_complete":{},"stale":{},"interrupted":{},"files":{},"outstanding":{},"failed":{},"deleted_from_source":{},"bytes":{}}}"#,
            json_string(&s.flow),
            json_string(&s.src),
            json_string(&s.dst),
            s.last_complete
                .as_deref()
                .map_or_else(|| "null".to_owned(), json_string),
            s.is_stale(),
            s.was_interrupted(),
            s.counts.total(),
            s.counts.outstanding(),
            s.counts.failed,
            s.counts.deleted_from_source,
            s.bytes,
        )
        .ok();
    }
}
