//! Fixture generator and benchmark harness for `nodh`.
//!
//! Not shipped. `nodh-cli` is the product; this is the thing that tells you whether the
//! product is fast, and it lives in the workspace so it cannot drift away from the engine
//! it measures.
//!
//! Two jobs, deliberately in one binary. A benchmark number is only worth reading if the
//! tree it was taken over is described precisely, and the surest way to describe a tree is
//! to ship the code that built it.

#![forbid(unsafe_code)]

mod bench;
mod fixture;

use clap::{Parser, Subcommand};
use nodh_core::Result;
use std::path::PathBuf;
use std::process::ExitCode;

/// Command-line surface.
#[derive(Debug, Parser)]
#[command(
    name = "nodh-bench",
    about = "Fixture generator and benchmark harness for nodh"
)]
struct Cli {
    /// What to do.
    #[command(subcommand)]
    command: Command,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
enum Command {
    /// Build the torture-test tree.
    Fixture(FixtureArgs),
    /// Time a backup of a tree, optionally against `rsync -aX`.
    Run(RunArgs),
}

/// Arguments to `nodh-bench run`.
///
/// Five independent switches, which `clippy::struct_excessive_bools` reads as a state
/// machine waiting to be extracted. It is not one: these are command-line flags, each
/// orthogonal to the others, and the "two-variant enum" the lint suggests would give the
/// derive nothing to generate `--rsync` from.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, clap::Args)]
struct RunArgs {
    /// The tree to back up.
    #[arg(long)]
    src: PathBuf,

    /// Destination root for `nodh`.
    #[arg(long)]
    dst: PathBuf,

    /// Also time `rsync -aX` into a separate tree, and print the ratios.
    #[arg(long)]
    rsync: bool,

    /// Where `rsync` writes. Defaults to `<dst>-rsync`.
    #[arg(long)]
    rsync_dst: Option<PathBuf>,

    /// Which `rsync` to compare against.
    ///
    /// The one macOS ships is `openrsync`, which gives up on the fixture tree; point this
    /// at a Homebrew rsync 3.x to get a comparison rather than a note saying there is none.
    #[arg(long, default_value = "rsync")]
    rsync_bin: String,

    /// Where the throwaway catalog goes. Defaults to a temp directory.
    #[arg(long)]
    catalog: Option<PathBuf>,

    /// Delete the destinations and the catalog first.
    ///
    /// A benchmark over a destination that already holds the tree is measuring an
    /// incremental run and calling it a first one, which is the easiest number in this
    /// whole exercise to report by accident.
    #[arg(long)]
    force: bool,

    /// Keep the destinations and the catalog afterwards, for inspection.
    #[arg(long)]
    keep: bool,

    /// Always copy bytes, so the same-volume clone path can be measured against itself.
    #[arg(long)]
    no_clone: bool,

    /// Copier pool size. Auto-tuned from the destination's rotational-ness when unset,
    /// same as `nodh backup --writers`.
    #[arg(long)]
    writers: Option<usize>,

    /// How many times to run everything, keeping the fastest of each phase.
    ///
    /// Wall-clock timings on a laptop are noisy — two passes over the same fixture have
    /// differed by 6× here — and the slow ones are the passes that also caught a
    /// background flush. The fastest pass is the one that measured the tool.
    #[arg(long, default_value_t = 1)]
    repeat: u32,
}

/// Arguments to `nodh-bench fixture`.
#[derive(Debug, clap::Args)]
struct FixtureArgs {
    /// Where to build the tree.
    #[arg(long)]
    out: PathBuf,

    /// How much of it to build.
    #[arg(long, value_enum, default_value = "quick")]
    profile: fixture::Profile,

    /// Small files spread over `many/`, overriding the profile.
    #[arg(long)]
    small_files: Option<usize>,

    /// Entries in the single wide directory, overriding the profile.
    #[arg(long)]
    wide_entries: Option<usize>,

    /// Size of the one large file in bytes, overriding the profile.
    #[arg(long)]
    large_bytes: Option<u64>,

    /// Unlock and delete an existing tree at `--out` before building.
    ///
    /// Without this, a rebuild fails on the `uchg` and deny-delete entries the last build
    /// deliberately left behind — which is the point of having them.
    #[arg(long)]
    force: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("nodh-bench: {err}");
            ExitCode::from(err.exit_code())
        }
    }
}

/// One invocation, from parsed arguments to a result.
fn run(cli: &Cli) -> Result<()> {
    match &cli.command {
        Command::Fixture(args) => build_fixture(args),
        Command::Run(args) => benchmark(args),
    }
}

/// Times a backup of `--src` and prints the table.
fn benchmark(args: &RunArgs) -> Result<()> {
    let rsync_dst = args.rsync.then(|| {
        args.rsync_dst.clone().unwrap_or_else(|| {
            let mut path = args.dst.clone().into_os_string();
            path.push("-rsync");
            PathBuf::from(path)
        })
    });
    let catalog = args.catalog.clone().unwrap_or_else(|| {
        std::env::temp_dir()
            .join(format!("nodh-bench-{}", std::process::id()))
            .join("nodh.sqlite")
    });

    let plan = bench::Plan {
        src: args.src.clone(),
        dst: args.dst.clone(),
        rsync_dst,
        catalog,
        bin: args.rsync_bin.clone(),
        clone_files: !args.no_clone,
        writers: args.writers,
    };

    if !args.force && plan.dst.exists() {
        return Err(nodh_core::NodhError::Validation {
            message: format!(
                "{} already exists; pass --force to measure a first run into it",
                plan.dst.display()
            ),
        });
    }

    let mut measured = bench::measure(&plan)?;
    for _ in 1..args.repeat {
        measured = bench::best(measured, bench::measure(&plan)?);
    }
    print!("{}", bench::table(&measured));

    if !args.keep {
        bench::reset(&plan);
    }

    Ok(())
}

/// Builds the tree and reports what landed.
fn build_fixture(args: &FixtureArgs) -> Result<()> {
    if args.out.exists() {
        if !args.force {
            return Err(nodh_core::NodhError::Validation {
                message: format!(
                    "{} already exists; pass --force to unlock and rebuild it",
                    args.out.display()
                ),
            });
        }
        let cleared = fixture::clear(&args.out)?;
        std::fs::remove_dir_all(&args.out)
            .map_err(|e| nodh_core::NodhError::destination_io(&args.out, e))?;
        println!("cleared flags on {cleared} entries and removed the old tree");
    }

    let mut shape = fixture::Shape::for_profile(args.profile);
    if let Some(n) = args.small_files {
        shape.small_files = n;
    }
    if let Some(n) = args.wide_entries {
        shape.wide_entries = n;
    }
    if let Some(n) = args.large_bytes {
        shape.large_bytes = n;
    }

    let started = std::time::Instant::now();
    let report = fixture::build(&args.out, &shape)?;
    let elapsed = started.elapsed();

    println!("built {} in {:.1?}", args.out.display(), elapsed);
    println!(
        "  {} files, {} dirs, {} symlinks, {} special, {} logical bytes",
        report.files, report.dirs, report.links, report.special, report.bytes
    );
    if !report.skipped.is_empty() {
        // The tree is honest about being incomplete rather than quietly smaller — a
        // benchmark over a tree missing its hardlinks is measuring a different tree.
        println!("  this filesystem refused: {}", report.skipped.join(", "));
    }

    Ok(())
}
