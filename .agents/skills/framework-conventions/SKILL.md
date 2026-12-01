---
name: "framework-conventions"
description: "Idiomatic patterns, project structure, and common pitfalls for the chosen framework."
metadata:
  generator: payo
  payo-version: "2.3.3"
---

# clap conventions — backup CLI (Rust)

This project is a file-backup CLI. Commands operate on user data and on a SQLite
catalog of backup runs/snapshots. Every rule below assumes that: destructive
subcommands must be explicit, long-running ones must report progress, and the
catalog must survive interruption.

## Project structure

The CLI is `crates/nodh-cli`. Keep the CLI surface separate from the logic it drives.

```
crates/nodh-cli/
  src/
    main.rs            # arg parsing + dispatch only; thin
    cli.rs             # #[derive(Parser)] root, Commands enum, shared arg groups
    commands/          # one module per subcommand — orchestration only
    config.rs          # env var loading + validation at startup
    logger.rs          # the one logging module
    output.rs          # stdout printers for command results
  tests/
    common/mod.rs      # fixtures/factories: tempdir trees, temp DB
    cli_backup.rs      # integration tests, one file per command area
```

Domain logic is in `nodh-engine`, SQL in `nodh-index`, errors in `nodh-core`.

Rules:
- `main.rs` does: parse → init logger → load+validate config → open DB → dispatch → map error to exit code. Nothing else.
- `commands/*.rs` functions take already-parsed, already-validated arg structs plus a `&Connection` (or a repository type). They never call `std::env::var`, never call `Cli::parse()`, never print with `println!`.
- Domain code in `nodh-engine` and `nodh-index` must not depend on clap types. This keeps it unit-testable without constructing a CLI. If a domain fn needs an option, pass a plain struct/enum, not the clap arg struct.

## Root CLI definition

Use the derive API (`features = ["derive"]`). Builder API only if an arg set must be
computed at runtime — which this project does not need.

```rust
// src/cli.rs
use clap::{Parser, Subcommand, Args, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "nodh", version, about = "Back up and restore files", long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Args, Debug)]
pub struct GlobalArgs {
    /// Increase log verbosity (-v, -vv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Suppress non-error output
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Path to the backup catalog database
    #[arg(long, value_name = "FILE", env = "NODH_INDEX_DIR", global = true)]
    pub db: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Create a new snapshot of one or more source paths
    Backup(BackupArgs),
    /// Restore files from a snapshot
    Restore(RestoreArgs),
    /// List snapshots in the catalog
    List(ListArgs),
    /// Delete old snapshots according to a retention policy
    Prune(PruneArgs),
}
```

- Doc comments on every struct field and enum variant — clap turns them into help text.
  The first line becomes the short help; keep it one sentence, imperative, no trailing period issues.
- `propagate_version = true` so `nodh restore --version` works.
- One `Args` struct per subcommand, named `<Verb>Args`, colocated in `cli.rs` or in a
  `cli/` module if it grows past ~300 lines. Do not inline args into the `Commands` enum
  variants as tuple/struct fields — the separate struct is what `commands/*.rs` accepts.

## Dispatch

```rust
// src/main.rs
fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    logger::init(cli.global.verbose, cli.global.quiet);

    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            logger::error(&format!("{err}"));
            for cause in err.chain().skip(1) {
                logger::debug(&format!("caused by: {cause}"));
            }
            ExitCode::from(err.exit_code())
        }
    }
}
```

- `Cli::parse()` exactly once, in `main`. Tests use `Cli::try_parse_from(["nodh", ...])`.
- Match on `Commands` in a single `run` fn; each arm is one call into `commands::*`. No logic in the match arms.
- Distinct exit codes per error class, defined once in `NodhError::exit_code` (2 usage/validation, 3 source, 4 destination, 5 catalog, 6 partial run, 7 not implemented, 8 interrupted).

## Argument typing and validation

Two layers, both required:

1. **clap-level** — type-driven and cheap. Use them so bad input never reaches your code.
2. **validator-level** — semantic rules that clap can't express.

```rust
#[derive(Args, Debug)]
pub struct BackupArgs {
    /// Source paths to back up
    #[arg(required = true, num_args = 1.., value_name = "PATH")]
    pub sources: Vec<PathBuf>,

    /// Destination repository directory
    #[arg(short, long, value_name = "DIR")]
    pub dest: PathBuf,

    /// Glob patterns to exclude; repeatable
    #[arg(long = "exclude", value_name = "GLOB")]
    pub excludes: Vec<String>,

    /// Human-readable label for this snapshot
    #[arg(long, value_name = "TEXT")]
    pub tag: Option<String>,

    /// Follow symlinks instead of storing the link itself
    #[arg(long)]
    pub follow_symlinks: bool,

    /// Report what would be backed up without writing anything
    #[arg(long)]
    pub dry_run: bool,

    /// Compression level
    #[arg(long, value_enum, default_value_t = Compression::Default)]
    pub compression: Compression,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
pub enum Compression { None, Fast, Default, Max }
```

- Use `PathBuf` for paths, never `String`. Use `ValueEnum` for closed sets — you get
  validation, help listing, and shell completions free. Never a `String` matched later.
- Bounded numerics use `value_parser = clap::value_parser!(u16).range(1..=64)` rather than
  a manual check (e.g. `--jobs`).
- Repeatable options: plural field name, singular `long` (`--exclude` → `excludes`).
- Express mutual exclusion in clap, not in code: `conflicts_with`, `requires`,
  `ArgGroup` with `required = true, multiple = false`. A runtime `if a && b { bail }`
  loses the good usage error and is invisible in `--help`.
- Anything clap can't express — glob syntax validity, "dest must not sit inside a source",
  retention policy coherence, tag length/charset — goes into a `validator` derive on a
  *domain* struct that the arg struct converts into:

```rust
use validator::Validate;

#[derive(Debug, Validate)]
pub struct BackupPlan {
    #[validate(length(min = 1, max = 64))]
    pub tag: Option<String>,
    // ...
}

impl TryFrom<BackupArgs> for BackupPlan {
    type Error = crate::error::Error;
    fn try_from(args: BackupArgs) -> Result<Self, Self::Error> {
        let plan = BackupPlan { /* ... */ };
        plan.validate()?;          // validator errors -> usage-class error, exit 1
        Ok(plan)
    }
}
```

  Do the `TryFrom` conversion at the top of the command fn, before opening the DB or
  touching the filesystem. Fail fast, one place. Convert `validator::ValidationErrors`
  into the crate error type in `error.rs` so messages are formatted consistently.
- `env = "..."` on an arg is the right way to source config a user may override per-invocation.
  Config that has no flag (e.g. connection tuning) is read in `config.rs` and validated at
  startup. Never `std::env::var` inside a command module.

## Destructive commands

`prune`, `restore` (overwrites), and anything that deletes snapshots or DB rows:

- Require an explicit opt-in flag; default to preview:
  ```rust
  /// Actually delete; without this the command only reports what it would delete
  #[arg(long)]
  pub confirm: bool,
  ```
  Without `--confirm`, print the plan and exit 0. This makes the safe path the default
  and keeps the destructive path scriptable.
- Interactive confirmation is additional, not a substitute, and must be skipped when
  stdout is not a TTY — otherwise the command hangs in cron. Gate on
  `std::io::IsTerminal`.
- Never let a subcommand run destructive SQL implicitly. Opening the catalog runs the
  additive, forward-only migrations; a migration that drops or rewrites data needs
  explicit user confirmation before it ships.
- Restore writes outside the repo — require `--to <DIR>` explicitly; never default the
  restore target to the original absolute paths.

## Output, logging and progress

- All diagnostics go through `logger` (the single stdlib wrapper). No `println!`,
  `eprintln!`, `dbg!` anywhere outside `logger.rs`.
- Map `-v` count to levels: 0 = warn+error, 1 = info, 2+ = debug. `--quiet` = error only.
  Do this once, in `logger::init`, driven by `GlobalArgs`.
- Keep the channels separate: machine-readable results (snapshot ids, file lists) to
  stdout; logs, progress and errors to stderr. `nodh ls | head` must work.
- Offer `--format <human|json>` (a `ValueEnum`) on read commands (`list`) so output is
  scriptable. Human format is the default.
- Never log source file contents, credentials, or any value read from an `env`-backed
  arg. If a secret ever gets an arg, mark it `#[arg(hide_env_values = true)]` and keep it
  out of debug output — `#[derive(Debug)]` on the arg struct will print it otherwise.
- Long operations: emit periodic progress to stderr, throttled, and suppress it entirely
  under `--quiet` or when stderr is not a TTY.

## Errors

- One crate error enum in `error.rs` wrapping IO, `rusqlite::Error`,
  `validator::ValidationErrors`, and domain errors. Typed variants, `#[from]` conversions,
  no `unwrap`/`expect` on anything reachable from user input, no swallowed `let _ =`.
- Let clap own *usage* errors. Do not hand-roll "missing argument" checks and do not call
  `std::process::exit` in a command — return `Err` and let `main` map it. If you need a
  clap-styled usage error at runtime, use `Cli::command().error(ErrorKind::InvalidValue, msg).exit()`.
- Errors must name the offending path or snapshot id. `"IO error"` is not acceptable for
  a tool walking thousands of files.
- A partially completed backup must leave the catalog consistent: wrap snapshot insertion
  and its file rows in a single rusqlite transaction, commit only on success, and mark
  interrupted runs so `list` can show them. Enable WAL journal mode on open; use
  snake_case identifiers in all SQL.

## Testing

- Unit tests next to the code (`#[cfg(test)] mod tests`) for domain logic in `backup/`
  and `db/` — no CLI involved.
- Parser tests are unit tests on `Cli::try_parse_from`: assert defaults, assert conflicts
  produce `ErrorKind::ArgumentConflict`, assert `ValueEnum` rejects unknown values.
- Add `#[test] fn verify_cli() { use clap::CommandFactory; Cli::command().debug_assert(); }`
  — it catches duplicate short flags, bad `requires` targets, and other definition bugs
  at test time instead of at runtime.
- Integration tests in `tests/` run the built binary end to end. Fixtures/factories in
  `tests/common/mod.rs`: build a temp source tree, a temp dest dir, and a temp DB path;
  pass the index dir via `NODH_INDEX_DIR` so tests never touch a real catalog.
- Every destructive command gets a test proving the no-`--confirm` path changes nothing on
  disk and nothing in the DB.
- `cargo test` runs both. `cargo fmt --check` and `cargo clippy` must be clean; prefer
  restructuring over `#[allow(...)]`.

## Pitfalls

- **Logic drifting into `main.rs`.** The dispatch match is the ceiling; when an arm grows
  past a few lines, move it into `commands/`.
- **Validating in code what clap can express.** Conflicts and ranges belong in attributes
  so they appear in `--help`.
- **`Vec<PathBuf>` positional next to options.** `nodh backup /a /b --exclude x` parses, but
  `nodh backup --exclude x /a /b` can swallow positionals into the option unless the option's
  `num_args` is 1. Keep repeatable options at exactly one value each and test both orders.
- **Making a value optional in clap and then `.unwrap()`.** Use `default_value_t` or
  `Option` handled explicitly.
- **Global flags declared per subcommand.** Declare once with `global = true` in
  `GlobalArgs` and `#[command(flatten)]`.
- **`--dry-run` that still writes.** Thread it into the domain layer as a field on the
  plan struct; every write site checks it. Test it.
- **Holding a `rusqlite::Connection` across threads.** It is not `Sync`; if backup work is
  parallelized, keep DB writes on one thread/channel consumer.
- **Long help lines.** Use `long_about` / `#[arg(long_help = "...")]` for detail and keep
  the doc-comment first line short, or `--help` becomes unreadable.
- **Renaming a flag or ValueEnum variant.** It is a breaking change to users' scripts;
  keep the old name via `#[arg(alias = "...")]` or `#[value(alias = "...")]` and note it
  in the README.
