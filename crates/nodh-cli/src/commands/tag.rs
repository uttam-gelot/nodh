//! `nodh tag` — attach, remove, and list keyword tags on a tracked file or directory.

use crate::cli::{GlobalArgs, TagCmd, TagLsArgs, TagRefArgs};
use crate::config::Config;
use crate::logger;
use crate::output::json_string;
use nodh_core::Result;
use std::io::Write;

/// Dispatches a `nodh tag` subcommand.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow or path is untracked (or, for
/// `rm`, if the entry did not have that tag), or whatever the underlying store call
/// returns.
pub fn run(cmd: &TagCmd, global: &GlobalArgs, config: &Config) -> Result<()> {
    match cmd {
        TagCmd::Add(args) => add(args, config),
        TagCmd::Rm(args) => remove(args, config),
        TagCmd::Ls(args) => list(args, global, config),
    }
}

fn add(args: &TagRefArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    nodh_engine::tags::add(&conn, &args.flow, &args.path, &args.tag)?;
    logger::info(&format!(
        "event=tag_add flow={} path=\"{}\" tag={}",
        args.flow,
        args.path.display(),
        args.tag
    ));
    writeln!(
        std::io::stdout().lock(),
        "Tagged {} with \"{}\".",
        args.path.display(),
        args.tag
    )
    .ok();
    Ok(())
}

fn remove(args: &TagRefArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    nodh_engine::tags::remove(&conn, &args.flow, &args.path, &args.tag)?;
    logger::info(&format!(
        "event=tag_rm flow={} path=\"{}\" tag={}",
        args.flow,
        args.path.display(),
        args.tag
    ));
    writeln!(
        std::io::stdout().lock(),
        "Removed tag \"{}\" from {}.",
        args.tag,
        args.path.display()
    )
    .ok();
    Ok(())
}

fn list(args: &TagLsArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let tags = nodh_engine::tags::list(&conn, &args.flow, &args.path)?;
    let mut out = std::io::stdout().lock();

    if global.json {
        for tag in &tags {
            writeln!(out, "{}", json_string(tag)).ok();
        }
        return Ok(());
    }

    if tags.is_empty() {
        writeln!(out, "No tags on {}.", args.path.display()).ok();
        return Ok(());
    }
    for tag in &tags {
        writeln!(out, "{tag}").ok();
    }
    Ok(())
}
