//! `nodh note` — set, show, and remove the freeform note on a tracked file or directory.

use crate::cli::{NoteCmd, NoteRefArgs, NoteSetArgs};
use crate::config::Config;
use crate::logger;
use nodh_core::Result;
use std::io::Write;

/// Dispatches a `nodh note` subcommand.
///
/// # Errors
///
/// Returns [`nodh_core::NodhError::NotFound`] if the flow or path is untracked (or, for
/// `unset`, if the entry had no note), or whatever the underlying store call returns.
pub fn run(cmd: &NoteCmd, config: &Config) -> Result<()> {
    match cmd {
        NoteCmd::Set(args) => set(args, config),
        NoteCmd::Show(args) => show(args, config),
        NoteCmd::Unset(args) => unset(args, config),
    }
}

fn set(args: &NoteSetArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    nodh_engine::notes::set(&conn, &args.flow, &args.path, &args.text)?;
    logger::info(&format!(
        "event=note_set flow={} path=\"{}\"",
        args.flow,
        args.path.display()
    ));
    writeln!(
        std::io::stdout().lock(),
        "Set note on {}.",
        args.path.display()
    )
    .ok();
    Ok(())
}

fn show(args: &NoteRefArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let note = nodh_engine::notes::show(&conn, &args.flow, &args.path)?;
    let mut out = std::io::stdout().lock();
    match note {
        Some(body) => writeln!(out, "{body}").ok(),
        None => writeln!(out, "No note on {}.", args.path.display()).ok(),
    };
    Ok(())
}

fn unset(args: &NoteRefArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    nodh_engine::notes::unset(&conn, &args.flow, &args.path)?;
    logger::info(&format!(
        "event=note_unset flow={} path=\"{}\"",
        args.flow,
        args.path.display()
    ));
    writeln!(
        std::io::stdout().lock(),
        "Removed note on {}.",
        args.path.display()
    )
    .ok();
    Ok(())
}
