---
name: "testing"
description: "Test setup, what to test, and naming/organization conventions for the chosen runners and types."
metadata:
  generator: payo
  payo-version: "2.4.3"
---

# Testing

Use this guidance when adding or changing tests for this Rust Cargo workspace CLI for managing backups.

## Test Runner

- Use `cargo test` for unit and integration tests.
- Prefer package-scoped runs while working on one crate, for example `cargo test -p nodh-index` or `cargo test -p nodh-cli`.
- Use workspace-wide `cargo test --workspace` only when a change affects public APIs, shared domain types, or cross-crate backup behavior.
- Do not add test guidance or tooling for languages, frameworks, or runners outside this stack.

## Test Layout

Keep test types separated by Rust convention:

```text
crates/<crate-name>/
  src/
    <module>.rs        # unit tests in #[cfg(test)] mod tests
  tests/
    <feature>.rs       # integration tests through public APIs (nodh-cli: cli_<command>.rs)
    common/mod.rs      # shared fixtures/factories
```

- Unit tests live next to the code they exercise under `#[cfg(test)]`.
- Integration tests live in the changed crate's `tests/` directory and use that crate's public API.
- Keep fixtures in the crate that owns the behavior being tested. Do not reach into another crate's private files or modules to set up tests.
- Put reusable factories/builders in `tests/common/mod.rs` or a `#[cfg(test)]` module.

## Unit Tests

Use unit tests for small, deterministic logic inside one crate:

- `nodh-core`: backup domain types, ID/newtype behavior, retention rules, path/config validation, and error conversion.
- `nodh-engine`: backup planning, restore planning, conflict decisions, pruning decisions, and orchestration branches using fakes where needed.
- `nodh-fs-s3`: key mapping, credential lookup by env prefix, and error mapping, without a live bucket.
- `nodh-fs-local`: path normalization, source/destination validation, symlink policy, exclude matching, and filesystem error mapping.
- `nodh-index`: SQL row mapping, query parameter construction, typed error mapping, and validation of SQLite data converted into domain structs.
- `nodh-cli`: `clap` parsing with `Cli::try_parse_from`, command/flag conflicts, required arguments, value enums, and conversion from CLI args into validated request structs.
- `nodh-bench`: benchmark command parsing and benchmark-specific configuration without testing production backup behavior there.

Unit tests may call private functions in the same module when that keeps behavior focused, but public behavior should still have coverage at the crate boundary when it affects users.

## Integration Tests

Use integration tests for behavior visible through a crate's public API or CLI command flow:

- Backup creation with temporary source trees and destinations.
- Restore/list/prune workflows that cross engine, filesystem, and index behavior.
- `nodh-cli` command dispatch around parsed `clap` inputs and user-facing error cases.
- `nodh-index` repository operations against a temporary SQLite database.
- Regression cases for backup correctness: unchanged files, modified files, removed files, duplicate names, empty directories, invalid paths, and restore conflicts.

Integration tests must not depend on developer machine state. Each test creates its own temporary directory tree and, when needed, its own temporary SQLite database file.

## SQLite Test Setup

- Test raw-SQL persistence in `crates/nodh-index`.
- Prefer temporary SQLite files over in-memory databases so WAL, locking, path handling, and connection behavior stay close to real backup usage.
- Use bound parameters in test setup helpers too; do not interpolate paths or user values into SQL.
- Keep test schema setup explicit and local to the test or fixture factory.
- Do not run destructive SQL or migrations against real backup indexes. Migration tests, if present, must use temporary database files.
- Assert both success paths and failure paths: missing snapshot, invalid row data, transaction rollback, duplicate records, and constrained updates/deletes.

## Fixtures And Factories

Use factories for common backup objects and fixture source trees:

```rust
fn fixture_snapshot() -> Snapshot { /* valid default */ }
fn write_source_tree(root: &Path) -> Result<()> { /* files for one test */ }
```

- Start factories with valid defaults, then override only fields relevant to the test.
- Keep fixture file contents small and explicit.
- Name fixture directories after the behavior they support, for example `fixtures/source_tree_with_excludes`.
- Never use the user's home directory, real backup targets, real `.env`, or a developer database in tests.
- If environment variables are needed, set only test-specific values and restore or isolate them per test.

## What To Test

Focus coverage on backup correctness and user-data safety:

- Input validation before any filesystem or SQLite writes.
- Dry-run behavior and explicit confirmation paths for destructive operations.
- Correct separation of CLI parsing, domain requests, engine orchestration, filesystem work, and SQLite access.
- File metadata and content decisions that affect whether data is backed up, skipped, restored, or pruned.
- Atomic SQLite writes for backup/index updates; failed operations should not leave partial committed state.
- Error messages and typed errors with actionable path or operation context, without leaking secrets or file contents.
- Logging/output boundaries: diagnostics through the central logger, scriptable command output through CLI output functions.

## Naming

- Test function names use `snake_case` and describe the expected behavior: `rejects_destination_inside_source`, `records_snapshot_in_transaction`.
- Integration test files are named after the feature, such as `backup_run.rs`; in `nodh-cli` use `cli_<command>.rs`, such as `cli_restore.rs`.
- Use test names that read as behavior, not implementation details.
- For regression tests, include the observed failure condition in the name, for example `restore_preserves_existing_file_without_overwrite`.

## Conventions

- One test should validate one behavior or failure mode.
- Avoid sleeps, real time assumptions, and nondeterministic ordering. Inject timestamps or sort results before asserting.
- Prefer public APIs in integration tests; do not expose production internals only to make a test easier.
- Tests may use `unwrap()` or `expect()` when setup failure should abort the test clearly.
- Add tests with every new backup behavior and every bug fix.
