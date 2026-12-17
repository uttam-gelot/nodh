//! Command-line front-end for `nodh`.
//!
//! This crate holds zero engine logic. Parsing, configuration, logging and output
//! live here; walking, copying, metadata and persistence live in `nodh-core`,
//! `nodh-fs-local` and `nodh-index`. The split is what makes a future GUI a linking
//! exercise rather than a rewrite — it would bind the same core crates directly, with
//! no IPC protocol to invent and nothing to extract from here first.
//!
//! The logic is in the library rather than in `main.rs` so integration tests exercise
//! the same code path the binary does.

#![forbid(unsafe_code)]

pub mod cli;
pub mod commands;
pub mod config;
pub mod events;
pub mod keys_input;
pub mod logger;
pub mod output;

use cli::{Cli, Commands};
use config::Config;
use nodh_core::Result;

/// Runs one invocation, from parsed arguments to a result.
///
/// The binary's `main` is this plus error rendering and an exit code. Splitting them
/// is what lets a test drive a full command without spawning a process.
///
/// # Errors
///
/// Returns whatever the dispatched command returns. Errors are *not* logged here —
/// they are logged where they are handled, which is `main`, so one failure produces
/// one line.
pub fn run(cli: &Cli) -> Result<()> {
    let config = Config::from_env()?;
    nodh_fs_s3::credentials::use_folder(&config.index_dir);
    logger::init(config.log_level, cli.global.verbose, cli.global.quiet);

    logger::debug(&format!(
        "event=start command={} dry_run={} index_dir=\"{}\"",
        cli.command.name(),
        cli.global.dry_run,
        config.index_dir.display()
    ));

    match &cli.command {
        Commands::Location(cmd) => commands::location::run(cmd, &cli.global, &config),
        Commands::Flow(cmd) => commands::flow::run(cmd, &cli.global, &config),
        Commands::Settings(cmd) => commands::settings::run(cmd, &cli.global, &config),
        Commands::Backup(args) => commands::backup::run(args, &cli.global, &config),
        Commands::Schedule(cmd) => commands::schedule::run(cmd, &cli.global, &config),
        Commands::Diff(args) => commands::backup::diff(args, &cli.global, &config),
        Commands::Status(args) => commands::status::run(args, &cli.global, &config),
        Commands::Ls(args) => commands::ls::run(args, &cli.global, &config),
        Commands::Find(args) => commands::find::run(args, &cli.global, &config),
        Commands::Verify(args) => commands::verify::run(args, &cli.global, &config),
        Commands::Restore(args) => commands::restore::run(args, &cli.global, &config),
        Commands::Reindex(args) => commands::reindex::run(args, &cli.global, &config),
        Commands::Devices(args) => commands::devices::run(args, &cli.global, &config),
        Commands::Prune(args) => commands::prune::run(args, &cli.global, &config),
        Commands::Tag(cmd) => commands::tag::run(cmd, &cli.global, &config),
        Commands::Note(cmd) => commands::note::run(cmd, &config),
        Commands::Mcp(args) => commands::mcp::run(args, &config),
    }
}
