//! The `--json` event stream: one JSON object per line, on stdout.
//!
//! This is a **public interface**, versioned by the `v` field on every line. It is
//! additive-only: a new event name or a new field on an existing event can appear in any
//! release, and a consumer must ignore what it does not recognise. Renaming or removing
//! either is what a `v` of 2 would be for.
//!
//! Written out by hand rather than derived, for the reason [`crate::output::json_string`]
//! gives: the wire shape is the interface, and a `#[derive(Serialize)]` on the engine's
//! types would ship a protocol change every time one of them grew a field.
//!
//! Lines go to **stdout**, where results go; the `key=value` diagnostics keep going to
//! stderr through [`crate::logger`], so `nodh --json backup nightly | jq` works while the
//! log is still readable in the terminal. In JSON mode the human summary is not printed
//! at all — `run_end` carries the same numbers, and prose interleaved into the stream
//! would make it unparseable.

use crate::output::{json_path, json_string, kind_label};
use nodh_core::NodhError;
use nodh_engine::backup::{Event, Observer, Progress, Summary};
use nodh_engine::reconcile;
use std::io::{StdoutLock, Write};
use std::time::{Duration, Instant};

/// The protocol version, on every line.
const VERSION: u32 = 1;

/// The shortest gap between two `progress` lines.
///
/// The engine emits one per entry, which for four hundred thousand small files is four
/// hundred thousand lines nobody reads — and the cost of writing them is charged to the
/// backup. A consumer that wants a smooth bar needs a handful a second; one that wants
/// the totals reads `run_end`.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// Writes the event stream.
pub struct JsonOut {
    out: StdoutLock<'static>,
    last_progress: Option<Instant>,
}

impl Default for JsonOut {
    fn default() -> Self {
        Self::new()
    }
}

impl JsonOut {
    /// Takes the stdout lock for the life of the run.
    ///
    /// Held rather than re-taken per line because every line of a run comes from here,
    /// and the alternative is a lock acquisition per entry on the copy path.
    #[must_use]
    pub fn new() -> Self {
        Self {
            out: std::io::stdout().lock(),
            last_progress: None,
        }
    }

    /// Writes one line and flushes it.
    ///
    /// Flushed per line because the point of a stream is that a consumer sees an event
    /// when it happens; a block-buffered stdout would deliver a run's worth in one burst
    /// at the end. Write failures are dropped, per the rule in [`crate::output`]: a
    /// consumer that closed the pipe must not fail a backup that is otherwise succeeding.
    fn line(&mut self, body: &str) {
        writeln!(self.out, "{{\"v\":{VERSION},{body}}}").ok();
        self.out.flush().ok();
    }

    /// Whether enough time has passed to write another `progress` line.
    ///
    /// The last one is never dropped: it is the only line that carries
    /// `"total_known":true`, and a consumer that missed it would be left showing a
    /// fraction of a denominator it was never told was final.
    fn progress_is_due(&mut self, progress: &Progress) -> bool {
        let now = Instant::now();
        if progress.total_known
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

impl Observer for JsonOut {
    fn on(&mut self, event: &Event<'_>) {
        match event {
            Event::RunStart {
                flow,
                destination,
                dry_run,
            } => {
                let body = format!(
                    "\"ev\":\"run_start\",\"flow\":{},\"destination\":{},\"dry_run\":{dry_run}",
                    json_string(flow),
                    json_path(destination)
                );
                self.line(&body);
            }
            Event::Entry { action, entry } => {
                let body = format!(
                    "\"ev\":\"entry\",\"action\":{},\"kind\":{},\"path\":{},\"bytes\":{}",
                    json_string(action.label()),
                    json_string(kind_label(entry.kind)),
                    json_path(&entry.rel_path),
                    entry.meta.size
                );
                self.line(&body);
            }
            Event::Progress(progress) => {
                if self.progress_is_due(progress) {
                    let body = progress_body(progress);
                    self.line(&body);
                }
            }
            Event::Checkpoint {
                rel_path,
                bytes_done,
            } => {
                let body = format!(
                    "\"ev\":\"checkpoint\",\"path\":{},\"bytes_done\":{bytes_done}",
                    json_path(rel_path)
                );
                self.line(&body);
            }
            Event::Failed { rel_path, error } => {
                let body = failure_body("failed", rel_path, error);
                self.line(&body);
            }
            Event::Deleted { rel_path } => {
                let body = format!("\"ev\":\"deleted\",\"path\":{}", json_path(rel_path));
                self.line(&body);
            }
            Event::Stopping => self.line("\"ev\":\"stopping\""),
            Event::Snapshot { rows } => {
                let body = format!("\"ev\":\"snapshot\",\"rows\":{rows}");
                self.line(&body);
            }
            Event::Reconciled(decision) => {
                let body = reconciled_body(decision);
                self.line(&body);
            }
            Event::Warn(message) => {
                let body = format!("\"ev\":\"warn\",\"message\":{}", json_string(message));
                self.line(&body);
            }
            Event::RunEnd { summary } => {
                let body = run_end_body(summary);
                self.line(&body);
            }
            // Additive-only: an event this build does not know about is one a newer
            // engine emits, and dropping it is the whole point of the promise.
            _ => {}
        }
    }
}

/// Writes the one line an error produces, for a caller that has no observer left.
///
/// `nodh` renders an error in exactly one place — `main` — and in JSON mode that rendering
/// belongs in the stream rather than only in the log, so a consumer learns why the
/// process is about to exit non-zero without parsing English off stderr.
pub fn write_error(error: &NodhError) {
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "{{\"v\":{VERSION},\"ev\":\"error\",\"code\":{},\"message\":{}}}",
        error.exit_code(),
        json_string(&error.user_message())
    )
    .ok();
    out.flush().ok();
}

/// The body of a `progress` line.
fn progress_body(progress: &Progress) -> String {
    format!(
        "\"ev\":\"progress\",\"files_done\":{},\"files_known\":{},\"bytes_done\":{},\
         \"bytes_known\":{},\"total_known\":{}",
        progress.files_done,
        progress.files_known,
        progress.bytes_done,
        progress.bytes_known,
        progress.total_known
    )
}

/// The body of a line about one entry that went wrong.
///
/// Carries `code` — the exit code family — so a consumer can classify a failure without
/// matching on the English in `message`.
fn failure_body(name: &str, rel_path: &std::path::Path, error: &NodhError) -> String {
    format!(
        "\"ev\":{},\"path\":{},\"code\":{},\"message\":{}",
        json_string(name),
        json_path(rel_path),
        error.exit_code(),
        json_string(&error.user_message())
    )
}

/// The body of the `reconciled` line.
fn reconciled_body(decision: &reconcile::Decision) -> String {
    match decision {
        reconcile::Decision::Fresh => "\"ev\":\"reconciled\",\"decision\":\"fresh\"".to_owned(),
        reconcile::Decision::InSync => "\"ev\":\"reconciled\",\"decision\":\"in_sync\"".to_owned(),
        reconcile::Decision::LocalAhead { local, drive } => format!(
            "\"ev\":\"reconciled\",\"decision\":\"local_ahead\",\"local\":{local},\"drive\":{drive}"
        ),
        reconcile::Decision::Adopted {
            generation,
            rows,
            replayed,
            skipped,
        } => {
            let skipped = skipped
                .iter()
                .map(|f| json_string(f))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "\"ev\":\"reconciled\",\"decision\":\"adopted\",\"generation\":{generation},\
                 \"rows\":{rows},\"replayed\":{replayed},\"skipped\":[{skipped}]"
            )
        }
    }
}

/// The body of the `run_end` line.
///
/// Everything [`Summary`] counts, because this is the line a consumer that ignored the
/// rest of the stream reads. `status` names the four outcomes the engine already
/// distinguishes; it is derived here rather than carried on the summary so there is one
/// place that decides what to call them.
fn run_end_body(summary: &Summary) -> String {
    let status = if summary.destination_gone {
        "destination_gone"
    } else if summary.interrupted {
        "interrupted"
    } else if summary.failed > 0 {
        "partial"
    } else {
        "complete"
    };

    // `cloned` is the first field added since the stream shipped, and it is what `v:1`
    // promised: a new key on an existing event, no version bump and no new variant. It is
    // always present, `0` included — a consumer that has to tell "absent" from "none"
    // apart is a consumer the additive promise did not actually help.
    format!(
        "\"ev\":\"run_end\",\"status\":{},\"flow\":{},\"dry_run\":{},\"files_copied\":{},\
         \"bytes_copied\":{},\"cloned\":{},\"resumed\":{},\"dirs\":{},\"symlinks\":{},\
         \"hardlinks\":{},\"meta_only\":{},\"skipped\":{},\"special\":{},\"failed\":{},\
         \"deleted\":{},\"durability\":{}",
        json_string(status),
        json_string(&summary.flow),
        summary.dry_run,
        summary.files_copied,
        summary.bytes_copied,
        summary.cloned,
        summary.resumed,
        summary.dirs,
        summary.symlinks,
        summary.hardlinks,
        summary.meta_only,
        summary.skipped,
        summary.special,
        summary.failed,
        summary.deleted,
        json_string(summary.durability.as_str())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn parse(line: &str) -> serde_json::Value {
        serde_json::from_str(line).unwrap_or_else(|e| panic!("not JSON: {line}\n{e}"))
    }

    /// The same wrapping [`JsonOut::line`] does, without needing stdout.
    fn wrapped(body: &str) -> serde_json::Value {
        parse(&format!("{{\"v\":{VERSION},{body}}}"))
    }

    #[test]
    fn every_line_carries_the_protocol_version() {
        let line = wrapped(&progress_body(&Progress::default()));
        assert_eq!(line["v"], 1);
        assert_eq!(line["ev"], "progress");
    }

    #[test]
    fn a_path_that_would_break_a_parser_survives() {
        // Filenames are the least trustworthy input this tool has, and a quote in one
        // must not end the JSON string early.
        let error = NodhError::source_io(
            Path::new("x"),
            std::io::Error::other("he said \"no\"\nthen left"),
        );
        let line = wrapped(&failure_body(
            "failed",
            Path::new("a/\"quoted\"\nname.txt"),
            &error,
        ));
        assert_eq!(line["path"], "a/\"quoted\"\nname.txt");
        assert!(line["code"].is_number());
    }

    #[test]
    fn run_end_names_the_four_outcomes() {
        let complete = Summary::default();
        assert_eq!(wrapped(&run_end_body(&complete))["status"], "complete");

        let partial = Summary {
            failed: 1,
            ..Summary::default()
        };
        assert_eq!(wrapped(&run_end_body(&partial))["status"], "partial");

        let stopped = Summary {
            interrupted: true,
            failed: 1,
            ..Summary::default()
        };
        assert_eq!(
            wrapped(&run_end_body(&stopped))["status"],
            "interrupted",
            "a stop the operator asked for outranks the files that failed before it"
        );

        let gone = Summary {
            interrupted: true,
            destination_gone: true,
            ..Summary::default()
        };
        assert_eq!(wrapped(&run_end_body(&gone))["status"], "destination_gone");
    }

    #[test]
    fn run_end_carries_every_count_the_summary_has() {
        // The line a consumer that ignored the stream reads. A counter missing from it is
        // one it can only get by adding up events it was not required to keep.
        let summary = Summary {
            flow: "nightly".to_owned(),
            destination: PathBuf::from("/Volumes/HDD"),
            files_copied: 9,
            bytes_copied: 4_100,
            cloned: 11,
            resumed: 1,
            dirs: 2,
            symlinks: 3,
            hardlinks: 4,
            meta_only: 5,
            skipped: 6,
            special: 7,
            failed: 8,
            deleted: 10,
            ..Summary::default()
        };
        let line = wrapped(&run_end_body(&summary));

        assert_eq!(line["flow"], "nightly");
        for (field, expected) in [
            ("files_copied", 9),
            ("bytes_copied", 4_100),
            ("cloned", 11),
            ("resumed", 1),
            ("dirs", 2),
            ("symlinks", 3),
            ("hardlinks", 4),
            ("meta_only", 5),
            ("skipped", 6),
            ("special", 7),
            ("failed", 8),
            ("deleted", 10),
        ] {
            assert_eq!(line[field], expected, "{field}");
        }
    }

    #[test]
    fn an_adopted_reconcile_lists_the_flows_it_could_not_place() {
        let line = wrapped(&reconciled_body(&reconcile::Decision::Adopted {
            generation: 7,
            rows: 1_200,
            replayed: 3,
            skipped: vec!["photos".to_owned(), "music".to_owned()],
        }));
        assert_eq!(line["decision"], "adopted");
        assert_eq!(line["generation"], 7);
        assert_eq!(line["skipped"][1], "music");
    }

    #[test]
    fn the_final_progress_line_is_never_throttled_away() {
        // It is the only one that says the total is known. Dropping it leaves a bar at
        // whatever fraction it had reached, for ever.
        let mut out = JsonOut {
            out: std::io::stdout().lock(),
            last_progress: Some(Instant::now()),
        };
        let mid = Progress::default();
        assert!(!out.progress_is_due(&mid), "throttled as expected");

        let last = Progress {
            total_known: true,
            ..Progress::default()
        };
        assert!(out.progress_is_due(&last));
    }
}
