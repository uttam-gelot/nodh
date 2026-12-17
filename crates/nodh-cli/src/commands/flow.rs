//! `nodh flow` — pair two locations, list, inspect and forget pairings.

use crate::cli::{
    FlowAddArgs, FlowCmd, FlowEditArgs, FlowRefArgs, GlobalArgs, ListArgs, OutputFormat,
};
use crate::config::Config;
use crate::logger;
use crate::output::{self, format_for};
use nodh_core::{LocationKind, NodhError, Result};
use nodh_engine::flows::{self, FlowDetail};
use std::io::Write;

/// Dispatches a `nodh flow` subcommand.
///
/// # Errors
///
/// Returns whatever the underlying engine call returns.
pub fn run(cmd: &FlowCmd, global: &GlobalArgs, config: &Config) -> Result<()> {
    let dry_run = global.dry_run;
    match cmd {
        FlowCmd::Add(args) => add(args, config, dry_run),
        FlowCmd::Ls(args) => list(args, global, config),
        FlowCmd::Show(args) => show(args, config),
        FlowCmd::Edit(args) => edit(args, global, config),
        FlowCmd::Rm(args) => remove(args, config, dry_run),
    }
}

/// Pairs two registered locations.
fn add(args: &FlowAddArgs, config: &Config, dry_run: bool) -> Result<()> {
    let conn = config.open_db()?;
    let request = flows::AddRequest {
        from: args.from.clone(),
        to: args.to.clone(),
        name: args.name.clone(),
        prefix: args.prefix.clone(),
        excludes: args.excludes.clone(),
    };

    if dry_run {
        let preview = flows::preview(&conn, &request)?;
        let mut out = std::io::stdout().lock();
        writeln!(out, "Would create the flow \"{}\":", preview.flow.name).ok();
        write_summary(&mut out, &preview);
        write_lossy_warning(&mut out, &preview);
        writeln!(
            out,
            "\nNothing was written. Re-run without --dry-run to apply."
        )
        .ok();
        return Ok(());
    }

    let detail = flows::add(&conn, &request)?;
    logger::info(&format!(
        "event=flow_added flow={} src={} dst={} prefix=\"{}\"",
        detail.flow.name,
        detail.src.name,
        detail.dst.name,
        detail.flow.dest_prefix.display()
    ));

    let mut out = std::io::stdout().lock();
    writeln!(out, "Created the flow \"{}\":", detail.flow.name).ok();
    write_summary(&mut out, &detail);
    write_lossy_warning(&mut out, &detail);
    writeln!(out, "\nNext: nodh backup {}", detail.flow.name).ok();
    Ok(())
}

/// Prints every flow.
fn list(args: &ListArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let flows = flows::list(&conn)?;
    let mut out = std::io::stdout().lock();

    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            for detail in &flows {
                writeln!(out, "{}", to_json(detail)).ok();
            }
        }
        OutputFormat::Human => {
            if flows.is_empty() {
                writeln!(out, "No flows yet.").ok();
                writeln!(
                    out,
                    "Create one with: nodh flow add --from <location> --to <location>"
                )
                .ok();
                return Ok(());
            }
            let table: Vec<[String; 4]> = flows
                .iter()
                .map(|d| {
                    [
                        d.flow.name.clone(),
                        d.src.name.clone(),
                        d.dst.name.clone(),
                        d.dest_label(),
                    ]
                })
                .collect();
            output::write_table(&mut out, &["FLOW", "FROM", "TO", "WRITES INTO"], &table);
        }
    }
    Ok(())
}

/// Prints one flow in full.
fn show(args: &FlowRefArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let detail = flows::get(&conn, &args.flow)?;

    let mut out = std::io::stdout().lock();
    writeln!(out, "Flow \"{}\"", detail.flow.name).ok();
    write_summary(&mut out, &detail);
    writeln!(out, "  created     {}", detail.flow.created_at).ok();
    if detail.flow.excludes.is_empty() {
        writeln!(out, "  excludes    none").ok();
    } else {
        writeln!(out, "  excludes    {}", detail.flow.excludes.join(", ")).ok();
    }
    writeln!(out).ok();
    output::write_caps(&mut out, &detail.dst.caps);
    Ok(())
}

/// Changes a flow's name or exclude patterns.
fn edit(args: &FlowEditArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let touches_excludes =
        args.exclude_clear || !args.exclude_add.is_empty() || !args.exclude_rm.is_empty();
    if args.new_name.is_none() && !touches_excludes {
        return Err(NodhError::Validation {
            message: "nothing to change. Pass --name, --exclude-add, --exclude-rm or \
                      --exclude-clear"
                .to_owned(),
        });
    }

    let conn = config.open_db()?;
    let before = flows::get(&conn, &args.flow)?;
    let excludes = if touches_excludes {
        Some(edited_excludes(&before, args)?)
    } else {
        None
    };
    let request = flows::EditRequest {
        name: args.new_name.clone(),
        excludes,
    };

    if global.dry_run {
        if let Some(name) = &request.name {
            nodh_core::name::validate(name)?;
        }
        if let Some(excludes) = &request.excludes {
            nodh_core::ScanCfg::new(excludes)?;
        }
        let mut out = std::io::stdout().lock();
        writeln!(out, "Would change the flow \"{}\":", before.flow.name).ok();
        write_edit_summary(&mut out, &before, &request);
        writeln!(out, "Nothing was written.").ok();
        return Ok(());
    }

    let after = flows::edit(&conn, &args.flow, &request)?;
    logger::info(&format!(
        "event=flow_edited flow={} renamed_from={} excludes={}",
        after.flow.name,
        before.flow.name,
        after.flow.excludes.len()
    ));

    let mut out = std::io::stdout().lock();
    match format_for(global.json, args.format) {
        OutputFormat::Json => {
            writeln!(out, "{}", to_json(&after)).ok();
        }
        OutputFormat::Human => {
            writeln!(out, "Changed the flow \"{}\":", before.flow.name).ok();
            write_edit_summary(&mut out, &before, &request);
            if request.name.is_some() {
                writeln!(
                    out,
                    "\nBackups stay in {}. Scripts and schedules must run \
                     \"nodh backup {}\" now.",
                    after.dest_label(),
                    after.flow.name
                )
                .ok();
            }
        }
    }
    Ok(())
}

/// Applies the exclude flags to the stored list: clear, then remove, then add.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `--exclude-rm` names a pattern the flow does
/// not have. Ignoring it would hide a typo and leave the pattern the user meant to
/// remove still in force.
fn edited_excludes(detail: &FlowDetail, args: &FlowEditArgs) -> Result<Vec<String>> {
    let mut excludes = if args.exclude_clear {
        Vec::new()
    } else {
        detail.flow.excludes.clone()
    };
    for pattern in &args.exclude_rm {
        let Some(index) = excludes.iter().position(|p| p == pattern) else {
            return Err(NodhError::Validation {
                message: format!(
                    "the flow \"{}\" has no exclude pattern \"{pattern}\". Run \
                     \"nodh flow show {}\" to see its patterns",
                    detail.flow.name, detail.flow.name
                ),
            });
        };
        excludes.remove(index);
    }
    for pattern in &args.exclude_add {
        if !excludes.contains(pattern) {
            excludes.push(pattern.clone());
        }
    }
    Ok(excludes)
}

/// Writes one line per field an edit changes.
fn write_edit_summary(out: &mut impl Write, before: &FlowDetail, request: &flows::EditRequest) {
    if let Some(name) = &request.name {
        writeln!(out, "  name        {} -> {name}", before.flow.name).ok();
    }
    if let Some(excludes) = &request.excludes {
        let shown = if excludes.is_empty() {
            "none".to_owned()
        } else {
            excludes.join(", ")
        };
        writeln!(out, "  excludes    {shown}").ok();
    }
}

/// Forgets a flow, leaving the backed-up files alone.
fn remove(args: &FlowRefArgs, config: &Config, dry_run: bool) -> Result<()> {
    let conn = config.open_db()?;

    if dry_run {
        let detail = flows::get(&conn, &args.flow)?;
        writeln!(
            std::io::stdout().lock(),
            "Would forget the flow \"{}\". The files at {} would be left in place.",
            detail.flow.name,
            detail.dest_label()
        )
        .ok();
        return Ok(());
    }

    let detail = flows::remove(&conn, &args.flow)?;
    logger::info(&format!("event=flow_removed flow={}", detail.flow.name));

    let mut out = std::io::stdout().lock();
    writeln!(out, "Forgot the flow \"{}\".", detail.flow.name).ok();
    writeln!(
        out,
        "The files at {} were left in place: they are a plain folder tree and stay \
         readable without nodh.",
        detail.dest_label()
    )
    .ok();
    Ok(())
}

/// Writes the three lines that describe where a flow reads and writes.
fn write_summary(out: &mut impl Write, detail: &FlowDetail) {
    writeln!(
        out,
        "  from        {} ({})",
        detail.src.name,
        detail.src.path.display()
    )
    .ok();
    writeln!(
        out,
        "  to          {} ({})",
        detail.dst.name,
        detail.dst.path.display()
    )
    .ok();
    writeln!(out, "  writes into {}", detail.dest_label()).ok();
}

/// Repeats the destination's capability warning, if there is one to repeat.
///
/// `nodh location add` already reported it, but creating the flow is the moment the
/// choice becomes consequential — this is the last point before real data is at stake
/// where "reformat that drive" is still cheap advice.
fn write_lossy_warning(out: &mut impl Write, detail: &FlowDetail) {
    if detail.dst.caps.is_lossless() {
        return;
    }
    writeln!(out).ok();
    output::write_caps(out, &detail.dst.caps);
}

/// Renders one flow as a single JSON object.
fn to_json(detail: &FlowDetail) -> String {
    let excludes: Vec<String> = detail
        .flow
        .excludes
        .iter()
        .map(|g| output::json_string(g))
        .collect();
    let writes_into = match detail.dst.kind {
        LocationKind::Local => output::json_path(&detail.dest_root()),
        LocationKind::S3 => output::json_string(&detail.dest_label()),
    };
    format!(
        "{{\"name\":{},\"from\":{},\"to\":{},\"writes_into\":{},\"prefix\":{},\
         \"excludes\":[{}],\"uuid\":{},\"created_at\":{}}}",
        output::json_string(&detail.flow.name),
        output::json_string(&detail.src.name),
        output::json_string(&detail.dst.name),
        writes_into,
        output::json_path(&detail.flow.dest_prefix),
        excludes.join(","),
        output::json_string(&detail.flow.uuid),
        output::json_string(&detail.flow.created_at),
    )
}
