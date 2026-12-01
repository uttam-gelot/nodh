//! `nodh prune` — remove destination copies whose source has been gone long enough.

use crate::cli::{GlobalArgs, PruneArgs};
use crate::commands::backup::install_stop_handler;
use crate::config::Config;
use crate::logger;
use crate::output::{confirm, human_bytes, json_path, json_string};
use nodh_core::{Cancel, NodhError, Result};
use nodh_engine::{flows, prune};
use nodh_index::store::settings;
use std::io::Write;

/// Resolves how many days a `DeletedFromSource` row must sit before it is pruned,
/// then scans, confirms, and removes.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if neither `--older-than-days` nor `prune_days`
/// (at any scope reachable from this flow) has a value, or whatever
/// [`prune::plan`]/[`prune::execute`] return — including [`NodhError::PartialRun`] when
/// some removals failed and [`NodhError::Interrupted`] when the operator stopped it
/// early.
pub fn run(args: &PruneArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let detail = flows::get(&conn, &args.flow)?;

    let cutoff_days = if let Some(days) = args.older_than_days {
        days
    } else {
        let resolved = settings::resolve(
            &conn,
            nodh_core::settings::KEY_PRUNE_DAYS,
            Some(detail.id),
            Some(detail.flow.dst_id),
        )?;
        let Some(raw) = resolved else {
            return Err(NodhError::Validation {
                message: format!(
                    "no prune_days is set for \"{}\": pass --older-than-days, or set one \
                     with `nodh settings set --global prune_days <DAYS>` (or \
                     --location/--flow)",
                    args.flow
                ),
            });
        };
        nodh_core::settings::parse_prune_days(&raw)?
    };

    let plan = prune::plan(&conn, &args.flow, cutoff_days)?;

    if plan.candidates.is_empty() {
        writeln!(std::io::stdout().lock(), "Nothing eligible to prune.").ok();
        return Ok(());
    }

    {
        let mut out = std::io::stdout().lock();
        writeln!(
            out,
            "The following {} file(s) ({}) will be removed from the destination:",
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

    if !args.confirm && !confirm("Proceed? [y/N] ") {
        writeln!(std::io::stdout().lock(), "Aborted: nothing was pruned.").ok();
        return Ok(());
    }

    let cancel = std::sync::Arc::new(Cancel::new());
    install_stop_handler(&cancel);

    let mut observer: Box<dyn prune::Observer> = if global.json {
        Box::new(PruneJsonOut::new())
    } else {
        Box::new(PruneLog)
    };

    let summary = prune::execute(
        &conn,
        &args.flow,
        &plan.candidates,
        cutoff_days,
        &cancel,
        observer.as_mut(),
    )?;

    if !global.json {
        report(&summary);
    }

    summary
        .interruption()
        .or_else(|| summary.partial_failure())
        .map_or(Ok(()), Err)
}

/// Prints the human summary of a finished prune pass.
fn report(summary: &prune::Summary) {
    let mut out = std::io::stdout().lock();

    writeln!(
        out,
        "{}: {} removed from the destination ({}), {} skipped, {} failed.",
        summary.flow,
        summary.pruned,
        human_bytes(summary.bytes_freed),
        summary.skipped_stale,
        summary.failed
    )
    .ok();

    if summary.interrupted {
        writeln!(out, "  Stopped before the end. Nothing else was removed.").ok();
    }
}

/// Logs each decision as a `key=value` line on stderr.
struct PruneLog;

impl prune::Observer for PruneLog {
    fn on(&mut self, event: &prune::Event<'_>) {
        match event {
            prune::Event::Started { flow, candidates } => {
                logger::info(&format!(
                    "event=prune_start flow=\"{flow}\" candidates={candidates}"
                ));
            }
            prune::Event::Pruned { rel_path, bytes } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!(
                        "event=pruned path=\"{}\" bytes={bytes}",
                        rel_path.display()
                    ));
                }
            }
            // Loud on purpose: a stale skip or a removal failure is worth seeing without
            // `-v`, the same as a verify mismatch or a delete-source failure is.
            prune::Event::SkippedStale { rel_path } => logger::warn(&format!(
                "event=prune_skip_stale path=\"{}\"",
                rel_path.display()
            )),
            prune::Event::Failed { rel_path, reason } => logger::warn(&format!(
                "event=prune_failed path=\"{}\" reason=\"{reason}\"",
                rel_path.display()
            )),
            prune::Event::Warn(message) => {
                logger::warn(&format!("event=note detail=\"{message}\""));
            }
            // `Ended` is covered by `report`, which prints the counts.
            prune::Event::Ended { .. } => {}
        }
    }
}

/// Writes the `nodh prune --json` event stream, one line per event, on stdout.
struct PruneJsonOut {
    out: std::io::StdoutLock<'static>,
}

impl PruneJsonOut {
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

impl prune::Observer for PruneJsonOut {
    fn on(&mut self, event: &prune::Event<'_>) {
        match event {
            prune::Event::Started { flow, candidates } => {
                let body = format!(
                    "\"ev\":\"prune_start\",\"flow\":{},\"candidates\":{candidates}",
                    json_string(flow)
                );
                self.line(&body);
            }
            prune::Event::Pruned { rel_path, bytes } => {
                let body = format!(
                    "\"ev\":\"pruned\",\"path\":{},\"bytes\":{bytes}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            prune::Event::SkippedStale { rel_path } => {
                let body = format!("\"ev\":\"skipped_stale\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            prune::Event::Failed { rel_path, reason } => {
                let body = format!(
                    "\"ev\":\"failed\",\"path\":{},\"reason\":{}",
                    json_path(rel_path),
                    json_string(reason)
                );
                self.line(&body);
            }
            prune::Event::Warn(message) => {
                let body = format!("\"ev\":\"warn\",\"detail\":{}", json_string(message));
                self.line(&body);
            }
            prune::Event::Ended { summary } => {
                let body = format!(
                    "\"ev\":\"prune_end\",\"flow\":{},\"pruned\":{},\"bytes_freed\":{},\
                     \"skipped_stale\":{},\"failed\":{},\"interrupted\":{}",
                    json_string(&summary.flow),
                    summary.pruned,
                    summary.bytes_freed,
                    summary.skipped_stale,
                    summary.failed,
                    summary.interrupted
                );
                self.line(&body);
            }
        }
    }
}
