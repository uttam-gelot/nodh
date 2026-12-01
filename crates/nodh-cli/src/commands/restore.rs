//! `nodh restore` — replays a flow's files, including metadata the destination could
//! not store natively, into an arbitrary directory.

use crate::cli::{GlobalArgs, RestoreArgs};
use crate::config::Config;
use crate::logger;
use crate::output::{human_bytes, json_path, json_string, kind_label};
use nodh_core::Cancel;
use nodh_core::Result;
use nodh_engine::restore::{Event, Observer, Options, Summary};
use std::io::Write;
use std::path::Path;

/// Restores a flow's eligible files into `args.into`.
///
/// # Errors
///
/// Returns whatever the pass returns — including [`nodh_core::NodhError::PartialRun`] when
/// some files did not restore cleanly, and [`nodh_core::NodhError::Interrupted`] when the
/// operator stopped it early.
pub fn run(args: &RestoreArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;
    let opts = Options {
        paths: args.paths.clone(),
        dry_run: global.dry_run,
        on_conflict: args.on_conflict.into(),
    };

    let cancel = std::sync::Arc::new(Cancel::new());
    super::backup::install_stop_handler(&cancel);

    let mut observer: Box<dyn Observer> = if global.json {
        Box::new(RestoreJsonOut::new())
    } else {
        Box::new(RestoreLog)
    };
    let summary = nodh_engine::restore::run(
        &conn,
        &args.flow,
        &args.into,
        &opts,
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

/// Writes the end-of-pass summary to stdout.
fn report(summary: &Summary) {
    let mut out = std::io::stdout().lock();

    writeln!(
        out,
        "{}: {} restored ({}) into {}, {} skipped, {} mismatched, {} failed.",
        summary.flow,
        summary.restored,
        human_bytes(summary.bytes_restored),
        summary.into.display(),
        summary.skipped,
        summary.mismatched,
        summary.failed
    )
    .ok();

    if summary.interrupted {
        writeln!(
            out,
            "  Stopped before the end. Run the same command again to carry on: restore \
             targets can be reused."
        )
        .ok();
    }
}

/// Logs each outcome as a `key=value` line on stderr.
struct RestoreLog;

impl Observer for RestoreLog {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started {
                flow,
                into,
                candidates,
            } => {
                logger::info(&format!(
                    "event=restore_start flow=\"{flow}\" into=\"{}\" candidates={candidates}",
                    into.display()
                ));
            }
            Event::Restored { rel_path, .. } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!("event=restored path=\"{}\"", rel_path.display()));
                }
            }
            // Loud on purpose: a mismatch or a failure is the reason to look, not
            // bookkeeping to bury at debug level.
            Event::Mismatched { rel_path } => log_problem("mismatch", rel_path),
            Event::Failed { rel_path, reason } => logger::warn(&format!(
                "event=restore_failed path=\"{}\" reason=\"{reason}\"",
                rel_path.display()
            )),
            Event::Skipped { rel_path, reason } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!(
                        "event=restore_skip path=\"{}\" reason=\"{reason}\"",
                        rel_path.display()
                    ));
                }
            }
            Event::Warn(message) => logger::warn(&format!("event=note detail=\"{message}\"")),
            // `Ended` is covered by `report`, which prints the counts.
            Event::Ended { .. } => {}
        }
    }
}

fn log_problem(kind: &str, rel_path: &Path) {
    logger::warn(&format!(
        "event=restore_{kind} path=\"{}\"",
        rel_path.display()
    ));
}

/// Writes the `--json` event stream, one line per event, on stdout.
struct RestoreJsonOut {
    out: std::io::StdoutLock<'static>,
}

impl RestoreJsonOut {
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

impl Observer for RestoreJsonOut {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started {
                flow,
                into,
                candidates,
            } => {
                let body = format!(
                    "\"ev\":\"restore_start\",\"flow\":{},\"into\":{},\"candidates\":{candidates}",
                    json_string(flow),
                    json_path(into)
                );
                self.line(&body);
            }
            Event::Restored {
                rel_path,
                kind,
                bytes,
            } => {
                let body = format!(
                    "\"ev\":\"restored\",\"path\":{},\"kind\":{},\"bytes\":{bytes}",
                    json_path(rel_path),
                    json_string(kind_label(*kind))
                );
                self.line(&body);
            }
            Event::Skipped { rel_path, reason } => {
                let body = format!(
                    "\"ev\":\"skipped\",\"path\":{},\"reason\":{}",
                    json_path(rel_path),
                    json_string(reason)
                );
                self.line(&body);
            }
            Event::Mismatched { rel_path } => {
                let body = format!("\"ev\":\"mismatched\",\"path\":{}", json_path(rel_path));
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
                    "\"ev\":\"restore_end\",\"flow\":{},\"into\":{},\"restored\":{},\
                     \"bytes_restored\":{},\"skipped\":{},\"mismatched\":{},\"failed\":{},\
                     \"interrupted\":{}",
                    json_string(&summary.flow),
                    json_path(&summary.into),
                    summary.restored,
                    summary.bytes_restored,
                    summary.skipped,
                    summary.mismatched,
                    summary.failed,
                    summary.interrupted
                );
                self.line(&body);
            }
        }
    }
}
