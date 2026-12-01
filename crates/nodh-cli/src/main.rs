//! `nodh` — the binary.
//!
//! Deliberately the thinnest file in the workspace: parse, run, render, exit. Any
//! logic that appears here has escaped from a command module.

#![forbid(unsafe_code)]

use clap::Parser;
use nodh_cli::{cli::Cli, events, logger, run};
use std::process::ExitCode;

fn main() -> ExitCode {
    // `clap` owns usage errors: it exits with its own message and code before this
    // returns. Hand-rolling "missing argument" checks would lose that.
    let cli = Cli::parse();

    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // The only place an error becomes output. The plain-language sentence goes
            // at `error`, where every user sees it; the developer chain goes at
            // `debug`, so `-vv` produces something worth pasting into a bug report
            // without making the default output unreadable.
            // In JSON mode the reason goes into the stream as well as the log. A
            // consumer watching stdout would otherwise see the run stop and have to
            // parse English off stderr to find out why.
            if cli.global.json {
                events::write_error(&err);
            }
            logger::error(&format!("event=failed {}", err.user_message()));
            logger::debug(&format!("event=failed_detail {err}"));

            let mut cause = std::error::Error::source(&err);
            while let Some(c) = cause {
                logger::debug(&format!("event=caused_by {c}"));
                cause = c.source();
            }

            ExitCode::from(err.exit_code())
        }
    }
}
