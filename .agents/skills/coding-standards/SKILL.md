---
name: "coding-standards"
description: "Naming, file organization, error handling, and environment/secret conventions for this codebase."
metadata:
  generator: payo
  payo-version: "2.3.3"
---

# Coding Standards

Project: a Rust CLI that backs up files. Stack: `clap` (CLI parsing), `validator` (input validation), `rusqlite` + SQLite (backup catalog/state), `rustfmt`, `clippy`, `cargo test`.

These rules apply to every change. DRY, modular, separation of concerns are non-negotiable: CLI parsing, backup logic, and persistence never mix in one module.

## Folder Structure

Cargo workspace. Binaries are thin; logic lives in library crates so integration tests can link it.

```
crates/
  nodh-core/src/error.rs      # NodhError + Result alias
  nodh-engine/src/            # orchestration: backup/, restore.rs, prune.rs, ...
  nodh-fs-local/src/          # local filesystem source and sink
  nodh-fs-s3/src/             # S3-compatible source and sink
  nodh-index/src/             # connection.rs, migrations.rs, store/ — all SQL lives here
  nodh-index/migrations/      # numbered .sql files
  nodh-cli/src/               # main.rs, cli.rs, config.rs, logger.rs, commands/
  nodh-cli/tests/common/      # fixtures/factories shared by integration tests
.env.example
```

Rules:
- Raw SQL strings appear **only** in `nodh-index` (tests excepted). Other crates call its store functions, never `conn.execute("INSERT ...")`.
- `clap` types appear **only** in `nodh-cli` and `nodh-bench`. Domain functions take plain typed params/structs, not `ArgMatches` or `Cli`.
- Backup filesystem work belongs in `nodh-engine` and the `nodh-fs-*` crates, not in `nodh-index` or the CLI command handlers.
- No module over ~300 lines — split by responsibility, not by line count games.
- New module = new file + `pub mod` in the parent `mod.rs`. No `mod.rs` monoliths.

## Naming

- Crates/modules/files: `snake_case` (`db/snapshots.rs`). Types/traits/enum variants: `UpperCamelCase`. Functions/vars/fields: `snake_case`. Consts/statics: `SCREAMING_SNAKE_CASE`.
- Subcommands and flags: `kebab-case` on the CLI (`backup --dry-run --exclude-glob`), `snake_case` on the Rust field (`dry_run`, `exclude_glob`). Let `clap` derive do the mapping; don't hand-write `#[arg(long = "dry-run")]` when the derived name already matches.
- Env vars: `NODH_` prefix, `SCREAMING_SNAKE_CASE` (`NODH_INDEX_DIR`, `NODH_LOG_LEVEL`).
- SQLite identifiers: `snake_case`, tables plural (`snapshots`, `file_entries`), timestamp columns `*_at` storing UTC RFC3339 text or unix seconds — pick one per column and keep it consistent.
- Constructors `new`/`with_*`; fallible ones return `Result`, no `new` that panics. Getters have no `get_` prefix (`path()`, not `get_path()`).
- Booleans read as assertions: `is_dry_run`, `has_manifest`, `should_follow_symlinks`.

## Error Handling

One error type, `NodhError` in `nodh-core/src/error.rs`. Typed, wrapped, `#[source]` preserved. Fail fast; never swallow. The sketch below shows the shape, not the real variants.

```rust
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("config: {0}")]
    Config(String),
    #[error("validation failed: {0}")]
    Validation(#[from] validator::ValidationErrors),
    #[error("database error")]
    Db(#[from] rusqlite::Error),
    #[error("io error at {path}")]
    Io { path: std::path::PathBuf, #[source] source: std::io::Error },
}

pub type Result<T> = std::result::Result<T, Error>;
```

- Every fallible fn returns `nodh_core::Result<T>`. No `Box<dyn Error>` in public signatures.
- Banned in `src/` (non-test): `unwrap()`, `expect()`, `panic!`, `process::exit` outside `main.rs`. Allowed in `tests/`.
- Bare `std::io::Error` loses the filename — a backup tool must say *which* file failed. Attach the path via `Error::Io { path, source }` (helper: `.map_err(|e| Error::io(&path, e))`).
- `?` for propagation. Add context when crossing a module boundary, not at every call site.
- Partial-failure work (scanning thousands of files): collect per-file failures into a report and keep going; return `Err` only when the whole operation is unsound. Never silently drop a per-file error — it goes in the report and gets logged at `warn`.
- `main.rs` is the only place that renders an error to the user and picks the exit code:

```rust
fn main() {
    if let Err(e) = run() {
        log::error(&format!("{e}"));      // via crate logger, not eprintln!
        std::process::exit(1);
    }
}
```

## Logging

One module: `nodh-cli/src/logger.rs`. Thin wrapper over stdlib output (`std::io::stderr` / `stdout`). No `log`, `tracing`, `env_logger`, or any third-party logging crate.

- Public API: `error`, `warn`, `info`, `debug`. Level threshold comes from config (`NODH_LOG_LEVEL`, default `info`); `--verbose` on the CLI raises it.
- Diagnostics go to **stderr**. Machine-readable output (file lists, snapshot IDs) goes to **stdout**, so `nodh ls | grep` works.
- No `println!`/`eprintln!`/`dbg!` anywhere except `main.rs`'s final error render and intentional stdout data output.
- Never log secrets, env var *values*, or file contents. Log paths and counts. If a path could be sensitive, log it at `debug`, not `info`.

## Configuration & Environment

Configuration and secrets live in environment variables. Nothing else.

- **Never read, open, print, or cat the real `.env`.** Work from `.env.example`, which lists every required variable name with placeholder values.
- `.env.example` is committed and must document every variable the code reads — add a variable to the code, add it to `.env.example` in the same commit, with a one-line comment on purpose and format.
- `.env` is in `.gitignore` and never committed.
- No secrets in `src/`, no defaults that are real credentials, no secrets in `clap` args (args show up in `ps` and shell history) — read them from env.
- Validate **all** required vars at startup, before any work. Collect every failure and report them together; do not fail on the first missing one.

The real loader is `crates/nodh-cli/src/config.rs`: it reads every `NODH_*` var, validates it
with `validator`, and runs once at startup.

- `Config` is built once in `run()` and passed down by reference. No `std::env::var` calls scattered through `backup/` or `db/`.
- `Debug` on config must not print secret fields — implement `Debug` manually and redact, or don't store secrets in a `Debug` type.

## Validation at Trust Boundaries

Use `validator` derive at every boundary where untrusted data enters: CLI args, environment variables, rows read back from SQLite, and any manifest/config file parsed from disk.

- Derive the type from the schema: define one `#[derive(Validate)]` struct per boundary, call `.validate()` immediately at the edge, and pass the **validated struct** inward. Downstream code takes the typed struct and re-validates nothing.
- Convert stringly-typed input into domain types at the boundary (`String` → `PathBuf`, `&str` → `LogLevel`, `u64` → `RetentionDays`). Interior functions never take a raw `String` that "should be a path".
- Custom rules that `validator`'s built-ins can't express (path exists, path is a directory, destination is writable, source is not inside destination) go in `#[validate(custom = ...)]` functions in the same module as the struct — so the rule lives with the schema, not scattered across call sites.

```rust
#[derive(Debug, clap::Args, validator::Validate)]
pub struct BackupArgs {
    #[validate(custom(function = "existing_dir"))]
    pub source: std::path::PathBuf,
    #[validate(range(min = 1, max = 3650))]
    pub retention_days: u32,
}
```

- Validation errors surface as `Error::Validation` and exit non-zero with the field names — never a panic, never a partial backup started on unvalidated input.
- Path handling is a trust boundary too: canonicalize source and destination before comparing, and reject a backup whose destination lives inside its own source.

## SQLite / rusqlite

- Enable WAL on every connection open, in `nodh-index/src/connection.rs`: `conn.pragma_update(None, "journal_mode", "WAL")?;` plus `foreign_keys = ON`. One place, no duplicates.
- **Always** bind parameters (`params![...]` / named params). Never build SQL with `format!`.
- Prefer `prepare_cached` for statements in loops (file-entry inserts run thousands of times).
- Wrap multi-row writes in a transaction — a backup run's catalog updates commit atomically or not at all.
- Schema changes go through the versioned migration path in `nodh-index/src/migrations.rs`; never hand-edit schema at runtime and never write ad-hoc `ALTER`/`DROP` in feature modules.
- **Destructive SQL or migrations (`DROP`, `DELETE` without a narrow `WHERE`, destructive `ALTER`, any migration run against a real DB) require explicit user confirmation before running. Ask first, every time.**

## Rust Idioms

- Borrow in signatures: `&str` over `&String`, `&Path` over `&PathBuf`, `impl AsRef<Path>` for path-taking helpers. Take ownership only when you store it.
- Iterators over index loops; `?` over `match` on `Result` when just propagating.
- Newtypes for identifiers (`SnapshotId(i64)`) so a snapshot id can't be passed where a file id belongs.
- Derive `Debug` on all public types; `Clone` only when needed.
- Traits for seams that tests need to fake (e.g. a `FileStore` trait so backup logic tests run without touching the real filesystem). Don't add a trait with exactly one impl and no test need.
- No `unsafe`.

## Documentation

- `///` doc-comments on every public item — explain **why** and what the caller must know (preconditions, error cases, side effects), not a restatement of the signature.
- Module-level `//!` on each `mod.rs` stating that module's single responsibility.
- README covers purpose, setup (including copying `.env.example` to `.env` and filling it in), and common commands.

## Testing

- Unit tests: `#[cfg(test)] mod tests` in the same file as the code under test.
- Integration tests: `tests/`, exercising the public library API — plus at least one that drives the built binary end to end.
- Shared fixtures/factories in each crate's `tests/common/mod.rs`: temp source trees, temp destination dirs, in-memory or temp-file SQLite (`Connection::open_in_memory()`), sample `Config` builders. No test touches the developer's real `.env`, real home directory, or real backup destination.
- Every test gets its own temp dir and its own DB; tests must pass when run in parallel.
- New behavior ships with a test. Bug fix ships with a regression test.

## Tooling

- `cargo fmt` (rustfmt, default profile) and `cargo clippy` clean before a change is done.
- Clippy warnings are errors. Silence one only with a targeted `#[allow(...)]` plus a comment saying why — never crate-wide.
- Don't run the lint/test/format/secret-scan checks manually ahead of a push — `lefthook` runs them at pre-push. If the hook blocks, fix the failure and retry.
