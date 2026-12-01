---
name: "tooling"
description: "Respecting the selected formatter, linter, package manager, and runtime, and keeping code passing them."
metadata:
  generator: payo
  payo-version: "2.4.3"
---

# Tooling

This project is a Rust Cargo workspace for a CLI that manages backups. Keep tooling choices aligned with that purpose: predictable formatting, lint-clean error handling, and package-scoped checks that protect backup behavior without creating unrelated churn.

## Formatter

- Use `rustfmt` for all Rust formatting. Do not hand-align code in a way that fights `rustfmt`.
- Keep formatting configuration at the workspace root. If `rustfmt.toml` exists, treat it as authoritative for every crate under `crates/*`.
- Format the package you changed when the change is local to one crate:

```bash
cargo fmt -p nodh-cli
```

- Format the workspace when editing shared APIs, workspace configuration, or multiple crates:

```bash
cargo fmt --all
```

- Let `rustfmt` own import ordering, line wrapping, match arm layout, struct literal layout, and chained method formatting. Avoid cosmetic rewrites outside the files needed for the backup CLI task.

## Linter

- Use `clippy` as the Rust linter. Keep code clean under the repository's root Clippy configuration.
- Run `clippy` scoped to the changed package for isolated crate work:

```bash
cargo clippy -p nodh-index --all-targets
```

- Run workspace Clippy only when changing public APIs, workspace settings, dependency versions, or behavior shared across crates:

```bash
cargo clippy --workspace --all-targets
```

- Treat Clippy findings as design feedback for backup correctness, not just style. In this project, lints around `unwrap`, `expect`, and `panic` matter because a failed backup, restore, filesystem scan, or SQLite index write must return typed errors instead of aborting midway.
- Do not silence Clippy with `#[allow(...)]` unless the exception is narrow, local, and justified by the backup CLI behavior. Prefer changing the code.
- Keep tests clear and isolated. If test-only panics are allowed by the repository configuration, use them only for test failure clarity, never in production backup, filesystem, CLI, engine, or SQLite code.

## Cargo Workspace

- Use Cargo as the package manager and task runner for this Rust monorepo.
- Respect package boundaries when running tooling:
  - `nodh-cli`: `clap` command parsing, validation handoff, exit behavior.
  - `nodh-core`: shared backup domain types and public contracts.
  - `nodh-engine`: backup orchestration and execution logic.
  - `nodh-fs-local`: local filesystem behavior.
  - `nodh-fs-s3`: S3-compatible location behavior.
  - `nodh-index`: SQLite raw-SQL persistence.
  - `nodh-bench`: benchmark CLI workflows.
- Add dependencies to the crate that uses them. Do not add a dependency at the workspace root unless it is genuinely shared workspace tooling.
- Use package-scoped commands for single-crate edits and workspace commands for cross-crate changes. This keeps feedback fast while still protecting the backup CLI's integrated behavior.

## Tests With Tooling

- Use `cargo test` for unit and integration tests after behavior changes.
- Scope tests to the changed package when possible:

```bash
cargo test -p nodh-fs-local
```

- Use workspace tests when changing shared types, public crate APIs, validation behavior, or backup/index flows that cross package boundaries:

```bash
cargo test --workspace
```

- Keep tests compatible with `rustfmt` and `clippy`: avoid unchecked indexing, unnecessary clones, unused fixtures, and production-style `unwrap`/`expect` outside test-only failure setup.

## Before Pushing

- `lefthook` runs the secret scan, `cargo test --workspace`, `cargo clippy`, `cargo fmt --check`, and the desktop app's checks at pre-push. Do not run those checks manually first.
- If the hook blocks, fix the reported failure and retry.
- Do not claim the code is formatter-, linter-, or test-clean unless a check ran and passed.
