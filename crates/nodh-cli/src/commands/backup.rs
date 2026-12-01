//! `nodh backup` and `nodh diff`.
//!
//! Both run the same engine call. `nodh diff` is a dry run with a different renderer,
//! which is the only arrangement in which the two can be trusted to agree about what a
//! real run would do.

use crate::cli::{BackupArgs, DeleteMode, FilesCache, FlowRefArgs, GlobalArgs};
use crate::config::Config;
use crate::events::JsonOut;
use crate::logger;
use crate::output::{confirm, human_bytes, json_path, json_string};
use nodh_core::meta::Entry;
use nodh_core::{Cancel, NodhError, Result};
use nodh_engine::backup::{self, Action, CacheKey, DiffOpts, Event, Observer, Options, Summary};
use nodh_engine::{delete_source, flows, reconcile};
use nodh_index::Connection;
use nodh_index::store::settings;
use std::io::Write;
use std::path::Path;

/// Runs a flow, or every flow whose destination is a plugged-in volume.
///
/// # Errors
///
/// Returns [`NodhError::NotImplemented`] for the M4 flags, [`NodhError::Validation`] if
/// neither a flow name nor `--auto` was given, or whatever the run returns —
/// including [`NodhError::PartialRun`] when some files failed and the rest were copied,
/// or [`NodhError::AutoRunPartial`] when some flows in an `--auto` batch failed.
pub fn run(args: &BackupArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    // Checked before anything is opened. Accepting the flag and quietly ignoring it
    // would be worse than refusing: `--verify` is destructive in intent, and a user who
    // believes it ran would trust a state it never actually checked.
    if args.verify {
        return Err(NodhError::NotImplemented {
            command: "backup --verify",
            milestone: "M4",
        });
    }

    if args.auto {
        return run_auto(global, config);
    }
    let Some(flow) = &args.flow else {
        return Err(NodhError::Validation {
            message: "backup needs a flow name, or --auto to run every flow whose \
                       destination is plugged in"
                .to_owned(),
        });
    };

    let conn = config.open_db()?;
    let opts = options(&conn, flow, global, global.dry_run)?;

    let cancel = std::sync::Arc::new(Cancel::new());
    install_stop_handler(&cancel);

    // One run, two renderers. The JSON one is not a second code path through the engine:
    // it consumes the same events the log does, which is what makes it possible to
    // believe the two agree about what happened.
    let mut observer: Box<dyn Observer> = if global.json {
        Box::new(JsonOut::new())
    } else {
        Box::new(RunLog)
    };
    let summary = backup::run(&conn, flow, &opts, &cancel, observer.as_mut())?;

    // The summary is printed before the error is raised, because a run where nine files
    // of four hundred thousand failed — or one the operator stopped — is one whose
    // result the user still wants. The exit code carries the verdict; the summary
    // carries the facts.
    //
    // Not in JSON mode: `run_end` already carries every one of these numbers, and prose
    // on stdout would make the stream unparseable for the sake of repeating them.
    if !global.json {
        report(&summary);
    }

    // Interruption first: the operator's own Ctrl-C is the more useful answer than "some
    // files failed", and those files are in the summary either way.
    if let Some(err) = summary.interruption().or_else(|| summary.partial_failure()) {
        return Err(err);
    }

    // Before delete-source, so a copy the full verify finds missing or damaged is
    // `Failed` before anything looks at the source.
    run_scheduled_verify(&conn, flow, global, &cancel)?;

    // A separate phase, never interleaved with the copy that just happened — gate 5 of
    // the design in `PLAN.md`. Skipped entirely if the run above did not finish clean:
    // deleting sources against a catalog a failed or interrupted run just touched is
    // not a decision to make silently.
    if let Some(mode) = args.delete_source {
        return run_delete_source(
            &conn,
            flow,
            mode,
            args.older_than_days,
            args.yes,
            global,
            &cancel,
        );
    }

    Ok(())
}

/// Resolves how many days a source file must have been `Verified` before it is
/// eligible, then scans a flow's `Verified` rows, shows what would be removed from
/// the source, and — after confirmation, unless `--yes` — removes it.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if neither `--older-than-days` nor
/// `delete_source_days` (at any scope reachable from this flow) has a value, or
/// whatever [`delete_source::plan`]/[`delete_source::execute`] return — including
/// [`NodhError::PartialRun`] when some removals failed and [`NodhError::Interrupted`]
/// when the operator stopped it early.
fn run_delete_source(
    conn: &Connection,
    flow: &str,
    mode: DeleteMode,
    older_than_days: Option<u32>,
    skip_confirm: bool,
    global: &GlobalArgs,
    cancel: &Cancel,
) -> Result<()> {
    let detail = flows::get(conn, flow)?;

    let cutoff_days = if let Some(days) = older_than_days {
        days
    } else {
        let resolved = settings::resolve(
            conn,
            nodh_core::settings::KEY_DELETE_SOURCE_DAYS,
            Some(detail.id),
            Some(detail.flow.src_id),
        )?;
        let Some(raw) = resolved else {
            return Err(NodhError::Validation {
                message: format!(
                    "no delete_source_days is set for \"{flow}\": pass --older-than-days, or \
                     set one with `nodh settings set --global delete_source_days <DAYS>` (or \
                     --location/--flow)"
                ),
            });
        };
        nodh_core::settings::parse_delete_source_days(&raw)?
    };

    // Resolved against the flow's source, not its destination — delete-source compares
    // source-side metadata, unlike the backup/diff path's own `ignore_inode` resolution
    // in `options()`, which is destination-scoped.
    let ignore_inode =
        resolve_ignore_inode(conn, global, Some(detail.id), Some(detail.flow.src_id))?;

    let plan = delete_source::plan(conn, flow, cutoff_days, ignore_inode)?;

    log_skipped(&plan.skipped);

    if plan.candidates.is_empty() {
        writeln!(
            std::io::stdout().lock(),
            "Nothing verified to delete from the source."
        )
        .ok();
        return Ok(());
    }

    {
        let mut out = std::io::stdout().lock();
        writeln!(
            out,
            "The following {} file(s) ({}) will be removed from the source:",
            plan.candidates.len(),
            human_bytes(plan.total_bytes())
        )
        .ok();
        for candidate in &plan.candidates {
            writeln!(out, "  {}", candidate.rel_path.display()).ok();
        }
    }

    if global.dry_run {
        writeln!(std::io::stdout().lock(), "Dry run: nothing was removed.").ok();
        return Ok(());
    }

    if !skip_confirm && !confirm("Proceed? [y/N] ") {
        writeln!(std::io::stdout().lock(), "Aborted: nothing was deleted.").ok();
        return Ok(());
    }

    let engine_mode = match mode {
        DeleteMode::Trash => delete_source::Mode::Trash,
        DeleteMode::Permanent => delete_source::Mode::Permanent,
    };

    let mut observer: Box<dyn delete_source::Observer> = if global.json {
        Box::new(DeleteSourceJsonOut::new())
    } else {
        Box::new(DeleteSourceLog)
    };

    let summary = delete_source::execute(
        conn,
        flow,
        &plan.candidates,
        delete_source::Options { mode: engine_mode },
        ignore_inode,
        cancel,
        observer.as_mut(),
    )?;

    if !global.json {
        report_delete(&summary);
    }

    summary
        .interruption()
        .or_else(|| summary.partial_failure())
        .map_or(Ok(()), Err)
}

/// Scans mounted volumes and runs every flow resolved by [`nodh_engine::devices`] against
/// them, through the same [`backup::run`] a named `nodh backup <flow>` uses.
///
/// One [`Cancel`] is shared across the whole batch — Ctrl-C stops it after the flow in
/// progress finishes, rather than only stopping that one flow and moving on to the
/// next. A busy flow ([`NodhError::FlowBusy`]) is a routine skip: another process already
/// has it, which is not this batch's problem to report as a failure. Any other per-flow
/// error is logged and the batch continues to the next flow.
fn run_auto(global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let reports = nodh_engine::devices::list(&conn, &config.volumes_dir)?;
    let targets = nodh_engine::devices::targets_for(&conn, &reports)?;

    if targets.is_empty() {
        writeln!(
            std::io::stdout().lock(),
            "Nothing to back up: no plugged-in volume has a flow pointed at it."
        )
        .ok();
        return Ok(());
    }

    let cancel = std::sync::Arc::new(Cancel::new());
    install_stop_handler(&cancel);

    let mut attempted = 0usize;
    let mut failed = 0usize;

    for target in &targets {
        if cancel.is_requested() {
            break;
        }

        if target.volume_id_mismatch {
            logger::warn(&format!(
                "event=auto_volume_id_mismatch flow=\"{}\" mount=\"{}\" detail=\"the \
                 mounted volume's id does not match the catalog's recorded id for this \
                 location\"",
                target.flow_name,
                target.mount_path.display()
            ));
        }

        // Resolved per flow, not once up front — each target can have its own settings
        // overrides at its own destination.
        let opts = match options(&conn, &target.flow_name, global, global.dry_run) {
            Ok(opts) => opts,
            Err(e) => {
                attempted += 1;
                failed += 1;
                logger::warn(&format!(
                    "event=auto_flow_failed flow=\"{}\" reason=\"{}\"",
                    target.flow_name,
                    e.user_message()
                ));
                continue;
            }
        };

        let mut observer: Box<dyn Observer> = if global.json {
            Box::new(JsonOut::new())
        } else {
            Box::new(RunLog)
        };

        match backup::run(&conn, &target.flow_name, &opts, &cancel, observer.as_mut()) {
            Ok(summary) => {
                attempted += 1;
                if !global.json {
                    report(&summary);
                }
                if let Some(err) = summary.interruption() {
                    // The operator's Ctrl-C is the whole batch's answer, not just this
                    // flow's — same verdict a single-flow run would give.
                    return Err(err);
                }
                if summary.partial_failure().is_some() {
                    failed += 1;
                } else {
                    match run_scheduled_verify(&conn, &target.flow_name, global, &cancel) {
                        Ok(()) => {}
                        Err(e @ NodhError::Interrupted { .. }) => return Err(e),
                        Err(e) => {
                            failed += 1;
                            logger::warn(&format!(
                                "event=auto_flow_failed flow=\"{}\" reason=\"{}\"",
                                target.flow_name,
                                e.user_message()
                            ));
                        }
                    }
                }
            }
            Err(NodhError::FlowBusy { flow }) => {
                logger::warn(&format!("event=auto_skip_busy flow=\"{flow}\""));
            }
            Err(e) => {
                attempted += 1;
                failed += 1;
                logger::warn(&format!(
                    "event=auto_flow_failed flow=\"{}\" reason=\"{}\"",
                    target.flow_name,
                    e.user_message()
                ));
            }
        }
    }

    if failed > 0 {
        return Err(NodhError::AutoRunPartial {
            failed,
            total: attempted,
        });
    }
    Ok(())
}

/// Runs `nodh verify --all` on `flow` after a clean backup, when `verify_all_days` says
/// one is due (see [`nodh_engine::verify::full_verify_due`]).
///
/// This is how a destination copy that was deleted or damaged after it was verified is
/// found: the backup itself trusts the index and calls such a file unchanged. The full
/// verify marks it `Failed`, and the next backup copies it again. Skipped on a dry run,
/// and when the setting is `off`.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] for a bad stored `verify_all_days`, or whatever the
/// verify returns — [`NodhError::PartialRun`] when copies did not match.
fn run_scheduled_verify(
    conn: &Connection,
    flow: &str,
    global: &GlobalArgs,
    cancel: &Cancel,
) -> Result<()> {
    if global.dry_run {
        return Ok(());
    }
    let detail = flows::get(conn, flow)?;
    let every_days = match settings::resolve(
        conn,
        nodh_core::settings::KEY_VERIFY_ALL_DAYS,
        Some(detail.id),
        Some(detail.flow.dst_id),
    )? {
        Some(raw) => nodh_core::settings::parse_verify_all_days(&raw)?,
        None => Some(nodh_core::settings::DEFAULT_VERIFY_ALL_DAYS),
    };
    let Some(every_days) = every_days else {
        return Ok(());
    };
    if !nodh_engine::verify::full_verify_due(conn, flow, every_days, nodh_core::time::now_secs())? {
        return Ok(());
    }
    logger::info(&format!(
        "event=scheduled_verify_start flow=\"{flow}\" every_days={every_days}"
    ));
    super::verify::run_flow(conn, flow, true, global, cancel)
}

/// Points Ctrl-C, `SIGTERM` and `SIGHUP` at `cancel`.
///
/// The handler does one relaxed atomic store and nothing else — no allocation, no
/// logging, no lock. Anything more is not safe to do from a signal context, and the
/// thing that most needs saying (that the run is winding down) is said by the run loop
/// through [`Event::Stopping`], which is not in a signal context at all.
///
/// `SIGTERM` and `SIGHUP` are included because a `launchd` stop or a closed SSH session
/// should end a backup the same clean way a Ctrl-C does, rather than killing it mid-copy
/// and leaving a run row that says `running`.
///
/// A handler that cannot be installed is logged and ignored: an uninterruptible backup
/// is worse than no backup only if it also refuses to start.
pub(crate) fn install_stop_handler(cancel: &std::sync::Arc<Cancel>) {
    let cancel = std::sync::Arc::clone(cancel);
    if let Err(e) = ctrlc::set_handler(move || cancel.request()) {
        logger::warn(&format!(
            "event=no_stop_handler detail=\"Ctrl-C will not stop this run cleanly: {e}\""
        ));
    }
}

/// Shows what the next run would do, without doing it.
///
/// # Errors
///
/// As [`run`], minus the write failures.
pub fn diff(args: &FlowRefArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let opts = options(&conn, &args.flow, global, true)?;
    let mut observer: Box<dyn Observer> = if global.json {
        Box::new(JsonOut::new())
    } else {
        Box::new(DiffOut)
    };

    // `nodh diff` is not interruptible in any interesting way: it writes nothing, so
    // stopping it early would only produce an answer that is quietly incomplete.
    let summary = backup::run(&conn, &args.flow, &opts, &Cancel::new(), observer.as_mut())?;

    // As in `run`: the stream said all of this as it went, and the totals are in
    // `run_end`.
    if global.json {
        return Ok(());
    }

    let mut out = std::io::stdout().lock();
    if summary.considered() == 0 && summary.deleted == 0 {
        writeln!(out, "Nothing tracked yet.").ok();
        return Ok(());
    }

    writeln!(out).ok();
    writeln!(
        out,
        "{} to copy ({}), {} metadata only, {} unchanged, {} gone from the source.",
        summary.files_copied + summary.dirs + summary.symlinks,
        human_bytes(summary.bytes_copied),
        summary.meta_only,
        summary.skipped,
        summary.deleted
    )
    .ok();
    Ok(())
}

/// Resolves `ignore_inode`: the CLI flag if passed, else whichever of `flow_id`/
/// `location_id` has a setting, else `false`. Shared by [`options`] (destination-scoped)
/// and [`run_delete_source`] (source-scoped) — the two callers differ only in which
/// location id they resolve against.
fn resolve_ignore_inode(
    conn: &Connection,
    global: &GlobalArgs,
    flow_id: Option<i64>,
    location_id: Option<i64>,
) -> Result<bool> {
    if global.ignore_inode {
        return Ok(true);
    }
    let Some(raw) = settings::resolve(
        conn,
        nodh_core::settings::KEY_IGNORE_INODE,
        flow_id,
        location_id,
    )?
    else {
        return Ok(false);
    };
    nodh_core::settings::parse_ignore_inode(&raw)
}

/// Builds the engine options from the global flags, falling back to the settings
/// store — resolved against the flow's destination, since that is where each of these
/// flags' effects land — for whichever of `writers`/`files_cache`/`ignore_inode`/
/// `clone_files` no flag was passed for.
///
/// # Errors
///
/// Returns [`NodhError::NotFound`] if `flow` is unregistered, or [`NodhError::Validation`]
/// if a resolved settings value is no longer valid for its key.
fn options(conn: &Connection, flow: &str, global: &GlobalArgs, dry_run: bool) -> Result<Options> {
    let detail = flows::get(conn, flow)?;
    let flow_id = Some(detail.id);
    let dst_id = Some(detail.flow.dst_id);

    let writers = if let Some(writers) = global.writers {
        Some(writers)
    } else if let Some(raw) =
        settings::resolve(conn, nodh_core::settings::KEY_WRITERS, flow_id, dst_id)?
    {
        Some(nodh_core::settings::parse_writers(&raw)?)
    } else {
        None
    };

    let cache_key = if let Some(files_cache) = global.files_cache {
        match files_cache {
            FilesCache::CtimeInodeSize => CacheKey::CtimeInodeSize,
            FilesCache::MtimeSize => CacheKey::MtimeSize,
            FilesCache::Size => CacheKey::Size,
            FilesCache::Disabled => CacheKey::Disabled,
        }
    } else if let Some(raw) =
        settings::resolve(conn, nodh_core::settings::KEY_FILES_CACHE, flow_id, dst_id)?
    {
        match nodh_core::settings::parse_files_cache(&raw)? {
            "ctime,inode,size" => CacheKey::CtimeInodeSize,
            "mtime,size" => CacheKey::MtimeSize,
            "size" => CacheKey::Size,
            "disabled" => CacheKey::Disabled,
            other => unreachable!("parse_files_cache only returns a known key, got {other:?}"),
        }
    } else {
        CacheKey::CtimeInodeSize
    };

    let ignore_inode = resolve_ignore_inode(conn, global, flow_id, dst_id)?;

    let clone_files = if global.no_clone {
        false
    } else if let Some(raw) =
        settings::resolve(conn, nodh_core::settings::KEY_CLONE_FILES, flow_id, dst_id)?
    {
        nodh_core::settings::parse_clone_files(&raw)?
    } else {
        true
    };

    Ok(Options {
        dry_run,
        excludes: global.excludes.clone(),
        diff: DiffOpts {
            cache_key,
            ignore_inode,
        },
        clone_files,
        // No flag drives this. The interval is a property of what makes resume worth
        // paying for, not a preference; tests are the only caller that overrides it.
        checkpoint_bytes: None,
        writers: writers.map(usize::from),
    })
}

/// Writes the end-of-run summary to stdout.
fn report(summary: &Summary) {
    let mut out = std::io::stdout().lock();

    if summary.dry_run {
        writeln!(out, "Dry run: nothing was written.").ok();
    }

    writeln!(
        out,
        "{}: {} files ({}), {} directories, {} links.",
        summary.flow,
        summary.files_copied,
        human_bytes(summary.bytes_copied),
        summary.dirs,
        summary.symlinks + summary.hardlinks
    )
    .ok();

    writeln!(
        out,
        "  {} unchanged, {} metadata only, {} no longer at the source.",
        summary.skipped, summary.meta_only, summary.deleted
    )
    .ok();

    if summary.cloned > 0 {
        writeln!(
            out,
            "  {} shared their blocks with the source instead of being copied.",
            summary.cloned
        )
        .ok();
    }

    if summary.resumed > 0 {
        writeln!(
            out,
            "  {} carried on from where an earlier run stopped.",
            summary.resumed
        )
        .ok();
    }

    if summary.special > 0 {
        writeln!(
            out,
            "  {} entries skipped: sockets, pipes and device nodes are not mirrored.",
            summary.special
        )
        .ok();
    }

    if summary.failed > 0 {
        writeln!(
            out,
            "  {} failed: see the log above for which, and why.",
            summary.failed
        )
        .ok();
    }

    // Said last, so it is the line still on screen. And said explicitly, because the
    // difference between "stopped early" and "finished" is the whole question the user has
    // after pressing Ctrl-C — or after noticing the drive is not spinning.
    if summary.destination_gone {
        writeln!(
            out,
            "  {} disappeared. Everything copied so far is kept, including the file that \
             was in progress; plug it back in and run this again.",
            summary.destination.display()
        )
        .ok();
    } else if summary.interrupted {
        writeln!(
            out,
            "  Stopped before the end. Nothing was lost; run it again to carry on."
        )
        .ok();
    }
}

/// Logs why each entry `plan` left out was left out. Loud on purpose: a kept source
/// is worth seeing without `-v`.
fn log_skipped(skipped: &[delete_source::Skipped]) {
    for skipped in skipped {
        match skipped {
            delete_source::Skipped::Changed { rel_path } => logger::warn(&format!(
                "event=delete_source_skip_changed path=\"{}\" detail=\"source changed since \
             it was verified\"",
                rel_path.display()
            )),
            delete_source::Skipped::Gone { rel_path } => logger::warn(&format!(
                "event=delete_source_skip_gone path=\"{}\"",
                rel_path.display()
            )),
            delete_source::Skipped::DestinationMissing { rel_path } => logger::warn(&format!(
                "event=delete_source_skip_dest_missing path=\"{}\" detail=\"backup copy is \
             missing; source kept\"",
                rel_path.display()
            )),
            delete_source::Skipped::DestinationChanged { rel_path } => logger::warn(&format!(
                "event=delete_source_skip_dest_changed path=\"{}\" detail=\"backup copy \
             changed size; source kept\"",
                rel_path.display()
            )),
        }
    }
}

/// Writes the end-of-pass summary for `--delete-source` to stdout.
fn report_delete(summary: &delete_source::Summary) {
    let mut out = std::io::stdout().lock();

    writeln!(
        out,
        "{}: {} removed from the source ({}), {} skipped, {} kept (backup copy not safe), \
         {} failed.",
        summary.flow,
        summary.deleted,
        human_bytes(summary.bytes_freed),
        summary.skipped_stale,
        summary.skipped_unsafe,
        summary.failed
    )
    .ok();

    if summary.interrupted {
        writeln!(out, "  Stopped before the end. Nothing else was removed.").ok();
    }
}

/// Logs each decision as a `key=value` line on stderr.
///
/// Counts nothing: the engine's [`Summary`] is the one tally, and keeping a second one
/// here would be two things to keep in step. Per-entry lines are debug-level, because
/// a first run emits one per file and a hundred thousand of them is not a progress
/// report.
struct RunLog;

impl Observer for RunLog {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Entry { action, entry } => log_entry(*action, entry),
            Event::Failed { rel_path, error } => log_failed(rel_path, error),
            Event::Deleted { rel_path } => logger::debug(&format!(
                "event=source_gone path=\"{}\"",
                rel_path.display()
            )),
            Event::Warn(message) => logger::warn(&format!("event=note detail=\"{message}\"")),
            Event::Checkpoint {
                rel_path,
                bytes_done,
            } => log_checkpoint(rel_path, *bytes_done),
            // Debug: bookkeeping the drive needed, not an answer the user asked for. It
            // goes in the log rather than the summary because the summary is about their
            // files.
            Event::Snapshot { rows } => logger::debug(&format!("event=snapshot rows={rows}")),
            Event::Reconciled(decision) => log_reconciled(decision),
            Event::Stopping => log_stopping(),
            // `RunStart` and `RunEnd` are already covered — `lib.rs` logs the command at
            // start and `report` prints the counts at the end — and `Progress` is for a
            // bar, which would bury everything else in this log at one line per entry.
            _ => {}
        }
    }
}

fn log_entry(action: Action, entry: &Entry) {
    // Checked before the format! so the hot path does not build a string it is
    // about to throw away.
    if logger::enabled(logger::Level::Debug) {
        logger::debug(&format!(
            "event=entry action={} kind={:?} path=\"{}\"",
            action.label(),
            entry.kind,
            entry.rel_path.display()
        ));
    }
}

fn log_failed(rel_path: &Path, error: &NodhError) {
    // Warn, not error: the run continues and its exit code carries the verdict.
    // Logging this at error level would make a successful backup of 400k files
    // look like a failure because one of them had awkward permissions.
    logger::warn(&format!(
        "event=file_failed path=\"{}\" reason=\"{}\"",
        rel_path.display(),
        error.user_message()
    ));
}

fn log_checkpoint(rel_path: &Path, bytes_done: u64) {
    // Debug: one line per 64 MiB of a large file is a progress trace, not news. It is
    // logged at all because "how far did it get before the drive went" is the first
    // question anyone asks afterwards, and the answer is otherwise only in the index.
    logger::debug(&format!(
        "event=checkpoint path=\"{}\" bytes_done={bytes_done}",
        rel_path.display()
    ));
}

fn log_reconciled(decision: &reconcile::Decision) {
    match decision {
        // The two quiet ones. Nothing was decided that the operator did not already
        // expect, so they stay in the log with the rest of the bookkeeping.
        reconcile::Decision::Fresh => logger::debug("event=reconcile decision=fresh"),
        reconcile::Decision::InSync => logger::debug("event=reconcile decision=in_sync"),
        reconcile::Decision::LocalAhead { local, drive } => logger::debug(&format!(
            "event=reconcile decision=local_ahead local={local} drive={drive}"
        )),
        // Warned, not logged. Adopting rewrote index rows the operator did not ask to
        // have rewritten, on the word of a drive another machine has been writing to.
        // That is worth a line even when it is exactly the right thing to have done.
        reconcile::Decision::Adopted {
            generation,
            rows,
            replayed,
            skipped,
        } => {
            logger::warn(&format!(
                "event=reconcile decision=adopted generation={generation} rows={rows} \
                     replayed={replayed} detail=\"this drive was backed up by another \
                     machine; its index was newer and has been adopted\""
            ));
            for flow in skipped {
                logger::warn(&format!(
                    "event=reconcile skipped=\"{flow}\" detail=\"the drive carries a \
                         flow this machine does not know; `nodh reindex` will register it\""
                ));
            }
        }
    }
}

fn log_stopping() {
    // At info, not debug: this is the acknowledgement of a key the user pressed, and
    // a terminal that shows nothing while a large file finishes looks like a tool
    // that ignored them. It also names the second press, which is the only way to
    // find out that it does something.
    logger::info(
        "event=stopping detail=\"finishing the current file: press Ctrl-C again to \
             stop immediately\"",
    );
}

/// Prints one line per entry that would change. Backs `nodh diff`.
#[derive(Debug, Default)]
struct DiffOut;

impl Observer for DiffOut {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            // Unchanged entries are the overwhelming majority and saying so for each one
            // buries the answer the command was asked for.
            Event::Entry { action, entry } if *action != Action::Skip => {
                let mut out = std::io::stdout().lock();
                writeln!(out, "{:<8} {}", action.label(), entry.rel_path.display()).ok();
            }
            Event::Deleted { rel_path } => {
                let mut out = std::io::stdout().lock();
                writeln!(out, "{:<8} {}", "gone", rel_path.display()).ok();
            }
            Event::Failed { rel_path, error } => logger::warn(&format!(
                "event=unreadable path=\"{}\" reason=\"{}\"",
                rel_path.display(),
                error.user_message()
            )),
            _ => {}
        }
    }
}

/// Logs each `--delete-source` outcome as a `key=value` line on stderr.
struct DeleteSourceLog;

impl delete_source::Observer for DeleteSourceLog {
    fn on(&mut self, event: &delete_source::Event<'_>) {
        match event {
            delete_source::Event::Started { flow, candidates } => {
                logger::info(&format!(
                    "event=delete_source_start flow=\"{flow}\" candidates={candidates}"
                ));
            }
            delete_source::Event::Deleted { rel_path, bytes } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!(
                        "event=deleted path=\"{}\" bytes={bytes}",
                        rel_path.display()
                    ));
                }
            }
            // Loud on purpose: a stale skip or a removal failure is worth seeing
            // without `-v`, the same as a verify mismatch is.
            delete_source::Event::SkippedStale { rel_path } => logger::warn(&format!(
                "event=delete_source_skip_stale path=\"{}\"",
                rel_path.display()
            )),
            delete_source::Event::DestinationNotSafe { rel_path, reason } => {
                logger::warn(&format!(
                    "event=delete_source_dest_not_safe path=\"{}\" reason=\"{reason}\"",
                    rel_path.display()
                ));
            }
            delete_source::Event::Failed { rel_path, reason } => logger::warn(&format!(
                "event=delete_source_failed path=\"{}\" reason=\"{reason}\"",
                rel_path.display()
            )),
            delete_source::Event::Warn(message) => {
                logger::warn(&format!("event=note detail=\"{message}\""));
            }
            // `Ended` is covered by `report_delete`, which prints the counts.
            delete_source::Event::Ended { .. } => {}
        }
    }
}

/// Writes the `--delete-source --json` event stream, one line per event, on stdout.
struct DeleteSourceJsonOut {
    out: std::io::StdoutLock<'static>,
}

impl DeleteSourceJsonOut {
    fn new() -> Self {
        Self {
            out: std::io::stdout().lock(),
        }
    }

    fn line(&mut self, body: &str) {
        writeln!(self.out, "{{\"v\":1,{body}}}").ok();
        self.out.flush().ok();
    }
}

impl delete_source::Observer for DeleteSourceJsonOut {
    fn on(&mut self, event: &delete_source::Event<'_>) {
        match event {
            delete_source::Event::Started { flow, candidates } => {
                let body = format!(
                    "\"ev\":\"delete_source_start\",\"flow\":{},\"candidates\":{candidates}",
                    json_string(flow)
                );
                self.line(&body);
            }
            delete_source::Event::Deleted { rel_path, bytes } => {
                let body = format!(
                    "\"ev\":\"deleted\",\"path\":{},\"bytes\":{bytes}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            delete_source::Event::SkippedStale { rel_path } => {
                let body = format!("\"ev\":\"skipped_stale\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            delete_source::Event::DestinationNotSafe { rel_path, reason } => {
                let body = format!(
                    "\"ev\":\"dest_not_safe\",\"path\":{},\"reason\":{}",
                    json_path(rel_path),
                    json_string(reason)
                );
                self.line(&body);
            }
            delete_source::Event::Failed { rel_path, reason } => {
                let body = format!(
                    "\"ev\":\"failed\",\"path\":{},\"reason\":{}",
                    json_path(rel_path),
                    json_string(reason)
                );
                self.line(&body);
            }
            delete_source::Event::Warn(message) => {
                let body = format!("\"ev\":\"warn\",\"detail\":{}", json_string(message));
                self.line(&body);
            }
            delete_source::Event::Ended { summary } => {
                let body = format!(
                    "\"ev\":\"delete_source_end\",\"flow\":{},\"deleted\":{},\"bytes_freed\":{},\
                     \"skipped_stale\":{},\"skipped_unsafe\":{},\"failed\":{},\"interrupted\":{}",
                    json_string(&summary.flow),
                    summary.deleted,
                    summary.bytes_freed,
                    summary.skipped_stale,
                    summary.skipped_unsafe,
                    summary.failed,
                    summary.interrupted
                );
                self.line(&body);
            }
        }
    }
}
