//! `nodh reindex` — rebuilds a flow's index rows from what is on the destination drive.

use crate::cli::{GlobalArgs, ReindexArgs};
use crate::config::Config;
use crate::logger;
use crate::output::{confirm, human_bytes, json_path, json_string};
use nodh_core::Cancel;
use nodh_core::Result;
use nodh_engine::reindex::{Event, Observer, Options, Summary};
use nodh_index::store::files;
use std::io::Write;
use std::path::Path;

/// Rebuilds `args.flow`'s rows from the destination, after confirming — unless
/// `args.yes` — that discarding its current rows is intended.
///
/// # Errors
///
/// Returns whatever the pass returns — including [`nodh_core::NodhError::PartialRun`] when
/// some entries could not be reconstructed, and [`nodh_core::NodhError::Interrupted`] when
/// the operator stopped it early.
pub fn run(args: &ReindexArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let opts = Options {
        allow_unreachable_source: args.allow_unreachable_source,
        dry_run: global.dry_run,
    };

    // Nothing is discarded in a dry run — the engine never calls `delete_for_flow` on
    // that path — so there is nothing here for a confirmation to gate.
    if !global.dry_run && !args.yes {
        let detail = nodh_engine::flows::get(&conn, &args.flow)?;
        let existing = files::counts_by_state(&conn, detail.id)?.total();
        if existing > 0 {
            writeln!(
                std::io::stdout().lock(),
                "This discards {existing} existing tracked row(s) for flow \"{}\" and \
                 rebuilds them from what is on the destination.",
                args.flow
            )
            .ok();
        }
        if !confirm("Proceed? [y/N] ") {
            writeln!(std::io::stdout().lock(), "Aborted: nothing was changed.").ok();
            return Ok(());
        }
    }

    let cancel = std::sync::Arc::new(Cancel::new());
    super::backup::install_stop_handler(&cancel);

    let mut observer: Box<dyn Observer> = if global.json {
        Box::new(ReindexJsonOut::new())
    } else {
        Box::new(ReindexLog)
    };
    let summary = nodh_engine::reindex::run(&conn, &args.flow, opts, &cancel, observer.as_mut())?;

    if !global.json {
        report(&summary);
    }

    summary
        .interruption()
        .or_else(|| summary.partial_failure())
        .map_or(Ok(()), Err)
}

/// Writes the end-of-pass summary to stdout.
fn report(summary: &Summary) {
    let mut out = std::io::stdout().lock();

    writeln!(
        out,
        "{}: {} seeded from the drive's snapshot, {} reconstructed ({}, {} confirmed against \
         the source, {} degraded), {} skipped, {} failed.",
        summary.flow,
        summary.seeded_from_snapshot,
        summary.reconstructed,
        human_bytes(summary.bytes_hashed),
        summary.source_confirmed,
        summary.degraded,
        summary.skipped_foreign,
        summary.failed
    )
    .ok();

    if summary.degraded > 0 {
        writeln!(
            out,
            "  {} row(s) could only be rebuilt from destination + sidecar evidence, not \
             the source: they will not be eligible for --delete-source until a real \
             backup with the source reachable confirms them.",
            summary.degraded
        )
        .ok();
    }

    if summary.interrupted {
        writeln!(
            out,
            "  Stopped before the end. Nothing was lost; run it again to carry on."
        )
        .ok();
    }
}

/// Logs each outcome as a `key=value` line on stderr.
struct ReindexLog;

impl Observer for ReindexLog {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started {
                flow,
                existing_rows,
            } => {
                logger::info(&format!(
                    "event=reindex_start flow=\"{flow}\" existing_rows={existing_rows}"
                ));
            }
            Event::SeededFromSnapshot { rel_path } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!(
                        "event=reindex_seeded path=\"{}\"",
                        rel_path.display()
                    ));
                }
            }
            Event::Reconstructed {
                rel_path,
                confirmed,
            } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!(
                        "event=reindex_reconstructed path=\"{}\" confirmed={confirmed}",
                        rel_path.display()
                    ));
                }
            }
            Event::SkippedForeign { rel_path } => logger::warn(&format!(
                "event=reindex_skip_foreign path=\"{}\"",
                rel_path.display()
            )),
            Event::Failed { rel_path, reason } => log_failed(rel_path, reason),
            Event::Warn(message) => logger::warn(&format!("event=note detail=\"{message}\"")),
            // `Ended` is covered by `report`, which prints the counts.
            Event::Ended { .. } => {}
        }
    }
}

fn log_failed(rel_path: &Path, reason: &str) {
    logger::warn(&format!(
        "event=reindex_failed path=\"{}\" reason=\"{reason}\"",
        rel_path.display()
    ));
}

/// Writes the `--json` event stream, one line per event, on stdout.
struct ReindexJsonOut {
    out: std::io::StdoutLock<'static>,
}

impl ReindexJsonOut {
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

impl Observer for ReindexJsonOut {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started {
                flow,
                existing_rows,
            } => {
                let body = format!(
                    "\"ev\":\"reindex_start\",\"flow\":{},\"existing_rows\":{existing_rows}",
                    json_string(flow)
                );
                self.line(&body);
            }
            Event::SeededFromSnapshot { rel_path } => {
                let body = format!(
                    "\"ev\":\"seeded_from_snapshot\",\"path\":{}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            Event::Reconstructed {
                rel_path,
                confirmed,
            } => {
                let body = format!(
                    "\"ev\":\"reconstructed\",\"path\":{},\"confirmed\":{confirmed}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            Event::SkippedForeign { rel_path } => {
                let body = format!(
                    "\"ev\":\"skipped_foreign\",\"path\":{}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            Event::Failed { rel_path, reason } => {
                let body = format!(
                    "\"ev\":\"failed\",\"path\":{},\"reason\":{}",
                    json_path(rel_path),
                    json_string(reason)
                );
                self.line(&body);
            }
            Event::Warn(message) => {
                let body = format!("\"ev\":\"warn\",\"detail\":{}", json_string(message));
                self.line(&body);
            }
            Event::Ended { summary } => {
                let body = format!(
                    "\"ev\":\"reindex_end\",\"flow\":{},\"seeded_from_snapshot\":{},\
                     \"reconstructed\":{},\"source_confirmed\":{},\"degraded\":{},\
                     \"skipped_foreign\":{},\"bytes_hashed\":{},\"failed\":{},\
                     \"interrupted\":{}",
                    json_string(&summary.flow),
                    summary.seeded_from_snapshot,
                    summary.reconstructed,
                    summary.source_confirmed,
                    summary.degraded,
                    summary.skipped_foreign,
                    summary.bytes_hashed,
                    summary.failed,
                    summary.interrupted
                );
                self.line(&body);
            }
        }
    }
}
