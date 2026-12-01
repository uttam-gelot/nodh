---
name: "error-handling-logging"
description: "Consistent error strategy and structured logging conventions with appropriate levels."
metadata:
  generator: payo
  payo-version: "2.3.3"
---

# Error Handling & Logging

Rules for this backup CLI (Rust, clap, rusqlite/SQLite, validator).

## Layout

```
crates/nodh-core/src/error.rs   # NodhError — the one error type, plus exit codes
crates/nodh-cli/src/logger.rs   # the one logger module (stdlib only)
crates/nodh-cli/src/config.rs   # env var loading + validation (fail fast at startup)
crates/nodh-cli/src/main.rs     # top-level error rendering
crates/nodh-index/              # rusqlite access, maps rusqlite::Error -> NodhError
crates/nodh-engine/             # copy/scan/restore logic
```

## Error Strategy

### One typed error enum

`nodh-core/src/error.rs` defines `NodhError` and `pub type Result<T> = std::result::Result<T, NodhError>;`.
Every fallible function in the crate returns `crate::Result<T>`. No `Box<dyn Error>`, no
`unwrap()`/`expect()` outside tests and `main`-level setup that is provably infallible.

The sketch below shows the shape. The real enum has more variants.

```rust
// nodh-core/src/error.rs
#[derive(Debug)]
pub enum NodhError {
    /// Source path missing/unreadable; carries the path for the operator.
    Source { path: PathBuf, source: std::io::Error },
    /// Destination write failed (permissions, disk full).
    Destination { path: PathBuf, source: std::io::Error },
    /// Catalog DB failure (rusqlite). Wrapped so callers never see rusqlite types.
    Catalog { op: &'static str, source: rusqlite::Error },
    /// Snapshot/job row not found in the catalog.
    NotFound { entity: &'static str, id: String },
    /// Bad CLI args or config values rejected by `validator`.
    Validation(validator::ValidationErrors),
    /// Missing/malformed environment variable at startup.
    Config { var: &'static str, reason: String },
}
```

Implement `Display` (operator-facing, one line, no secrets) and
`std::error::Error::source()` (returns the wrapped cause) for `NodhError`. Never
`impl Display` by printing the raw env value or DB connection string.

### Wrap, don't leak

Convert foreign errors at the module boundary with context, not with a bare `From`
that loses the path/op:

```rust
// crates/nodh-index/src/store/runs.rs
fn insert_snapshot(conn: &Connection, s: &Snapshot) -> crate::Result<i64> {
    conn.execute("INSERT INTO snapshots (job_id, started_at) VALUES (?1, ?2)", params![s.job_id, s.started_at])
        .map_err(|source| NodhError::Catalog { op: "insert_snapshot", source })?;
    Ok(conn.last_insert_rowid())
}
```

`?` is the propagation mechanism. Adding context via `map_err` is required whenever the
underlying error lacks the path, table, or operation name.

### Fail fast

- Validate config at startup before any file or DB work: `Config::from_env()?` then
  `config.validate()?` (`validator` derive). A malformed `NODH_INDEX_DIR` aborts the run —
  no defaults invented at runtime.
- Validate clap args (parsed struct) with `validator` before opening the DB or touching
  the filesystem.
- Open the SQLite catalog and set `PRAGMA journal_mode=WAL;` once at startup; a failure
  here is fatal, not retried silently.

### Never swallow

- No `let _ = fallible();`, no `.ok()` to discard an error, no empty `Err(_) => {}` arm.
- The only permitted "continue past an error" case is a per-file backup failure during a
  multi-file run: log it at `error` with the path, record it in the run summary, keep
  going, and exit non-zero at the end. That is a *collected* error, not a swallowed one.

```rust
let mut failed = 0usize;
for path in files {
    if let Err(err) = backup_file(&ctx, path) {
        log::error(&format!("file backup failed path={} err={}", path.display(), err));
        failed += 1;
    }
}
if failed > 0 { return Err(NodhError::PartialRun { failed }); }
```

### Surfacing to the caller (the shell)

`main` is the only place errors become output and exit codes:

```rust
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            logger::error(&format!("{err}"));
            let mut cause = std::error::Error::source(&err);
            while let Some(c) = cause {                 // full chain, one line each
                logger::error(&format!("caused by: {c}"));
                cause = c.source();
            }
            ExitCode::from(err.exit_code())
        }
    }
}
```

Stable exit codes on `NodhError::exit_code()`: `0` ok, `2` validation/config, `3`
source unreadable, `4` destination write, `5` catalog/DB, `6` partial run, `7` not
implemented, `8` interrupted. Scripts depend
on these — don't renumber without a README update.

Destructive paths (restore-over, prune, `DELETE`/`DROP`/migrations) require explicit
confirmation before execution; a refused confirmation is `Ok(())` with an `info` log, not
an error.

## Logging

### One logger module, stdlib only

`nodh-cli/src/logger.rs` is a thin wrapper over `eprintln!`/`println!`. No `log`, `tracing`,
`env_logger`, or any other crate. Every module does `use crate::logger;` — no raw
`println!`/`eprintln!`/`dbg!` anywhere else in `src/`.

```rust
// src/logger.rs
#[derive(Copy, Clone, PartialEq, PartialOrd)]
pub enum Level { Error, Warn, Info, Debug }

/// Threshold read once from NODH_LOG_LEVEL; defaults to Info.
pub fn init(level: Level) { /* store in OnceLock */ }

pub fn error(msg: &str) { emit(Level::Error, msg) }
pub fn warn(msg: &str)  { emit(Level::Warn,  msg) }
pub fn info(msg: &str)  { emit(Level::Info,  msg) }
pub fn debug(msg: &str) { emit(Level::Debug, msg) }

fn emit(level: Level, msg: &str) {
    if level > threshold() { return; }
    // structured: ts + level + key=value pairs, one line, machine-greppable
    eprintln!("{} level={} {}", now_rfc3339(), level.as_str(), msg);
}
```

Diagnostics go to **stderr**; only command results a user pipes (snapshot lists, paths)
go to **stdout** via the command's own printer. Never mix the two.

### Structured lines

One event per line, `key=value` pairs, no multi-line dumps. Quote values containing
spaces.

```
2026-08-05T09:12:44Z level=info event=backup_start job=photos files=1204 dest="/Volumes/ext/photos"
2026-08-05T09:12:51Z level=error event=file_failed path="/Users/u/a b.txt" kind=destination errno=28
```

Reuse the same key names everywhere: `event`, `job`, `snapshot_id`, `path`, `bytes`,
`duration_ms`, `kind`.

### Levels

- `error` — the operation failed: unreadable source, failed write, catalog error, aborted
  run. Always paired with a non-zero exit or a collected failure count.
- `warn` — degraded but continuing: skipped symlink, file changed mid-copy, stale lock
  reclaimed, WAL checkpoint retried.
- `info` — lifecycle a user expects: run start/end with counts, snapshot created, restore
  finished, destructive action confirmed.
- `debug` — per-file decisions, SQL statement names (not bound values), timings. Off by
  default; enabled with `NODH_LOG_LEVEL=debug`.

No `trace`. No logging inside tight per-file loops above `debug`.

### Log once

Log at the point where the error is *handled* (the loop that collects it, or `main`), not
where it is created. A function that returns `Err` must not also log it — that produces
duplicate lines for one failure.

### Never log secrets

Never log: values of any env var, DB connection strings or absolute DB paths with
embedded credentials, encryption passphrases/keys, remote destination tokens, or file
*contents*. Log the variable *name* only:

```rust
// good
return Err(NodhError::Config { var: "NODH_S3_BACKBLAZE_SECRET_ACCESS_KEY", reason: "not set".into() });
// bad — leaks the secret into stderr and any log capture
logger::error(&format!("bad key {}", std::env::var("NODH_S3_BACKBLAZE_SECRET_ACCESS_KEY").unwrap()));
```

Paths are logged (they're the point of a backup tool); file bodies never are. When
echoing config at startup for `debug`, print names and a `set`/`unset` marker, not values.
Work from `.env.example` when adding a variable — never read the real `.env`.

## Testing

- Unit-test `NodhError` `Display`, `source()` chain, and `exit_code()` mapping in the
  module under `#[cfg(test)]`.
- Integration tests in `tests/` assert exit codes and that stderr contains the expected
  `event=` key, using fixtures (temp dirs, a temp SQLite catalog) — not the real catalog.
- Add a test asserting a secret-shaped env value never appears in emitted output.
- Run `cargo test`; `cargo clippy` must be clean of `unwrap_used`/`expect_used` in `src/`
  and `cargo fmt --check` must pass. The `lefthook` pre-push hook runs these — don't
  pre-run them; fix and retry if it blocks.
