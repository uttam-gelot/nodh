---
name: "project-overview"
description: "This project's purpose, scope, and high-level architecture, and how its stack fits together."
metadata:
  generator: payo
  payo-version: "2.3.3"
---

# Project Overview

## Purpose & scope

A command-line tool, written in Rust, for backing up files. The user runs it from a
terminal; it reads backup configuration, copies/archives the selected files, and records
what was backed up in a local SQLite catalog so later runs can report, verify, and restore.

In scope: CLI subcommands and flags, file traversal/copy, backup-run bookkeeping in SQLite,
S3-compatible locations (`nodh-fs-s3`), and the Tauri desktop app (`apps/desktop`, which has
its own skills under `apps/desktop/.agents/skills/`).
Out of scope unless asked: network/daemon services.

## Stack and how the pieces fit

| Concern | Choice | Role here |
| --- | --- | --- |
| Language | Rust (2021+) | Whole binary |
| CLI parsing | `clap` (derive) | Subcommands, flags, `--help` |
| Input validation | `validator` | Validates config/arg structs after parsing |
| Storage | SQLite via `rusqlite` | Backup catalog: runs, files, checksums |
| Tests | `cargo test` | Unit + integration |
| Format / lint | `rustfmt`, `clippy` | Enforced by lefthook at pre-push |

Flow: `nodh-cli` `main` → `clap` parses argv into a typed command struct → `validator`
checks it and env config → handler in `nodh-cli/src/commands/` calls `nodh-engine` →
filesystem work through `nodh-fs-local` / `nodh-fs-s3`, persistence through `nodh-index`
(`rusqlite`) → results reported through the central logger.

## Layout

Cargo workspace; keep the split by responsibility (SoC), one crate per concern.

```
crates/
  nodh-core/       # shared domain types, traits, NodhError + exit codes (error.rs)
  nodh-engine/     # backup/restore/prune/verify orchestration
  nodh-fs-local/   # local filesystem source and sink
  nodh-fs-s3/      # S3-compatible source and sink
  nodh-os/         # OS adapters (`Platform`); the only crate with OS cfg or unsafe
  nodh-index/      # SQLite catalog: connection, migrations/, store/ (all SQL)
  nodh-mcp/        # MCP server over stdio (`nodh mcp`): tools/, plan store
  nodh-cli/        # main.rs, cli.rs, config.rs, logger.rs, commands/, tests/
  nodh-bench/      # benchmark tool
apps/desktop/      # Tauri app; src-tauri is a workspace member
```

## Rules that follow from this stack

- **clap**: define commands with derive structs in `nodh-cli/src/cli.rs`. `main.rs` stays thin — no
  business logic in the parse layer. Every flag needs a doc-comment; clap turns it into
  `--help` text.
- **validator**: derive `Validate` on CLI/config structs and call `.validate()` right after
  parsing, before any filesystem or DB work. Fail fast with a typed error.
- **rusqlite**: all SQL lives in `nodh-index`. No SQL strings in other crates' non-test
  code. Use bound parameters, never string-formatted SQL. Table and column identifiers
  are `snake_case`, tables plural (`runs`, `files`, `created_at`).
- **SQLite pragmas**: enable WAL journal mode on connection open
  (`PRAGMA journal_mode = WAL;`) — set it in the single place that builds connections.
- **Migrations**: schema changes go through the forward-only runner in `nodh-index`
  (`migrations/*.sql`, `migrations.rs`), applied when the catalog opens; never hand-edit a live database. Ask for explicit confirmation
  before running any migration or destructive SQL (`DROP`, `DELETE`, `TRUNCATE`, `ALTER`).
- **Config & secrets**: read from environment variables, validated at startup. Keep
  `.env.example` current with every variable name (no values). Never read or open the real
  `.env`; never commit it.
- **Errors**: one error enum, `NodhError` in `nodh-core/src/error.rs`, wrapping source errors
  with context.
  No `unwrap()`/`expect()` outside tests. Never silently discard a `Result`. `main` maps the
  error to a message plus non-zero exit code.
- **Logging**: `nodh-cli/src/logger.rs` is a thin wrapper over stdlib output with levels — no third-party
  logging crate, no bare `println!`/`eprintln!` elsewhere. Program *output* (e.g. a listing
  the user asked for) goes to stdout; diagnostics go through the logger. Never log file
  contents, credentials, or env-var values.
- **DRY / modular**: shared helpers (path handling, checksums, formatting) live in one
  module and are reused, not copy-pasted per subcommand.

## Testing

- Unit tests inline (`#[cfg(test)] mod tests`) next to the logic they cover.
- Integration tests in `tests/`, driving the public API from `lib.rs`, with fixtures/factories
  for sample trees and seeded databases. Use temp directories and in-memory or temp-file
  SQLite — tests must never touch a real backup target or the developer's database.
- `cargo test` covers both.

## Docs & Git

- README covers purpose, setup, env vars, and the common commands.
- Doc-comments (`///`) on public items explain *why*, not the obvious.
- Branches: `feature/…`, `fix/…`, `chore/…`. Commits: Conventional Commits
  (`feat(backup): add incremental file scan`), small and atomic, scoped to the current task.
- `lefthook` runs secret scan, tests, clippy, and a format check at pre-push — don't
  pre-run them; if the hook blocks, fix and retry.
- Never push to a remote without explicit confirmation. Ask before committing scratch or
  planning files.
