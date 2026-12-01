//! `nodh verify` — re-read the destination and confirm it still matches the index.

use crate::cli::{GlobalArgs, VerifyArgs};
use crate::config::Config;
use crate::logger;
use crate::output::{human_bytes, json_path, json_string};
use nodh_core::{Cancel, Result};
use nodh_engine::verify::{Event, Observer, Options, Summary};
use nodh_index::Connection;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// The shortest gap between two `progress` lines, for the same reason `nodh backup
/// --json` throttles its own: one per row is unreadable noise for a large flow, and a
/// consumer that wants the totals reads `verify_end` instead.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// Runs a verify pass over a flow.
///
/// # Errors
///
/// Returns whatever the pass returns — including [`nodh_core::NodhError::PartialRun`] when
/// some files did not verify, and [`nodh_core::NodhError::Interrupted`] when the operator
/// stopped it early.
pub fn run(args: &VerifyArgs, global: &GlobalArgs, config: &Config) -> Result<()> {
    let conn = config.open_db()?;

    let cancel = std::sync::Arc::new(Cancel::new());
    super::backup::install_stop_handler(&cancel);

    run_flow(&conn, &args.flow, args.all, global, &cancel)
}

/// Verifies one flow with the usual log or JSON output and the end summary.
///
/// Shared by `nodh verify` and the full verify `nodh backup` runs on a schedule, so both
/// read and exit the same way.
///
/// # Errors
///
/// As [`run`].
pub(crate) fn run_flow(
    conn: &Connection,
    flow: &str,
    all: bool,
    global: &GlobalArgs,
    cancel: &Cancel,
) -> Result<()> {
    let opts = Options { all };
    let mut observer: Box<dyn Observer> = if global.json {
        Box::new(VerifyJsonOut::new())
    } else {
        Box::new(VerifyLog)
    };
    let summary = nodh_engine::verify::run(conn, flow, opts, cancel, observer.as_mut())?;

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
        "{}: {} verified ({}), {} mismatched, {} missing.",
        summary.flow,
        summary.files_verified,
        human_bytes(summary.bytes_hashed),
        summary.mismatched,
        summary.missing
    )
    .ok();

    if summary.interrupted {
        writeln!(
            out,
            "  Stopped before the end. Nothing was changed for the rows it never reached."
        )
        .ok();
    }
}

/// Logs each outcome as a `key=value` line on stderr.
struct VerifyLog;

impl Observer for VerifyLog {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started { flow, all } => {
                logger::info(&format!("event=verify_start flow=\"{flow}\" all={all}"));
            }
            // Loud on purpose: a mismatch or a missing file is the whole reason to run
            // this command, not bookkeeping to bury at debug level.
            Event::Mismatched { rel_path } => log_problem("mismatch", rel_path),
            Event::Missing { rel_path } => log_problem("missing", rel_path),
            Event::Verified { rel_path } => {
                if logger::enabled(logger::Level::Debug) {
                    logger::debug(&format!("event=verified path=\"{}\"", rel_path.display()));
                }
            }
            Event::Warn(message) => logger::warn(&format!("event=note detail=\"{message}\"")),
            // `Ended` is covered by `report`, which prints the counts, and `Progress`
            // is for a bar — one line per row here would bury the mismatch/missing
            // lines this log exists for.
            Event::Ended { .. } | Event::Progress { .. } => {}
        }
    }
}

fn log_problem(kind: &str, rel_path: &Path) {
    logger::warn(&format!(
        "event=verify_{kind} path=\"{}\"",
        rel_path.display()
    ));
}

/// Writes the `--json` event stream, one line per event, on stdout.
struct VerifyJsonOut {
    out: std::io::StdoutLock<'static>,
    last_progress: Option<Instant>,
}

impl VerifyJsonOut {
    fn new() -> Self {
        Self {
            out: std::io::stdout().lock(),
            last_progress: None,
        }
    }

    fn line(&mut self, body: &str) {
        writeln!(self.out, "{{\"v\":1,{body}}}").ok();
        self.out.flush().ok();
    }

    /// Whether enough time has passed to write another `progress` line.
    ///
    /// The last one is never dropped, the same rule `nodh backup --json` follows: it is
    /// the one line a consumer can rely on to mean "this is really how many, and how
    /// far".
    fn progress_is_due(&mut self, files_done: u64, files_known: u64) -> bool {
        let now = Instant::now();
        if files_done == files_known
            || self
                .last_progress
                .is_none_or(|last| now.duration_since(last) >= PROGRESS_EVERY)
        {
            self.last_progress = Some(now);
            return true;
        }
        false
    }
}

impl Observer for VerifyJsonOut {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::Started { flow, all } => {
                let body = format!(
                    "\"ev\":\"verify_start\",\"flow\":{},\"all\":{all}",
                    json_string(flow)
                );
                self.line(&body);
            }
            Event::Verified { rel_path } => {
                let body = format!("\"ev\":\"verified\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            Event::Mismatched { rel_path } => {
                let body = format!("\"ev\":\"mismatched\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            Event::Missing { rel_path } => {
                let body = format!("\"ev\":\"missing\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            Event::Progress {
                files_done,
                files_known,
                bytes_done,
                bytes_known,
            } => {
                if self.progress_is_due(*files_done, *files_known) {
                    let body = format!(
                        "\"ev\":\"progress\",\"files_done\":{files_done},\"files_known\":{files_known},\
                         \"bytes_done\":{bytes_done},\"bytes_known\":{bytes_known}"
                    );
                    self.line(&body);
                }
            }
            Event::Warn(message) => {
                let body = format!("\"ev\":\"warn\",\"detail\":{}", json_string(message));
                self.line(&body);
            }
            Event::Ended { summary } => {
                let body = format!(
                    "\"ev\":\"verify_end\",\"flow\":{},\"files_verified\":{},\"mismatched\":{},\
                     \"missing\":{},\"bytes_hashed\":{},\"interrupted\":{}",
                    json_string(&summary.flow),
                    summary.files_verified,
                    summary.mismatched,
                    summary.missing,
                    summary.bytes_hashed,
                    summary.interrupted
                );
                self.line(&body);
            }
        }
    }
}
