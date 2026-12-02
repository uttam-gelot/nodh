# Project Guide

## Project Overview

cli for managing backups

## Tech Stack

- Project type: cli
- Language: rust
- Framework: clap
- Validation: validator

## Data

- Database: sqlite
- Data layer: raw-sql
- Never run destructive SQL or database migrations without explicit confirmation.

## Monorepo Structure

- Organize the repo as a monorepo of independent workspace packages.
- Respect package boundaries: import another package through its public entrypoint, never by reaching into its internal files.
- Keep shared tooling and config (formatter, linter, TS config, CI) at the root; per-package config only overrides what it must.
- Run scripts scoped to the package you are changing; drive cross-package tasks through the workspace tool (Turborepo / Nx / pnpm / Cargo / Go workspaces).
- Add a dependency to the specific package that uses it, not the root, unless it is genuinely shared.

## Workspace Packages

- `crates/nodh-bench` — rust (cli)
- `crates/nodh-cli` — rust (cli)
- `crates/nodh-core` — rust
- `crates/nodh-engine` — rust
- `crates/nodh-fs-local` — rust
- `crates/nodh-fs-s3` — rust
- `crates/nodh-index` — rust, sqlite
- `crates/nodh-mcp` — rust (MCP server, run as `nodh mcp`)
- `crates/nodh-os` — rust (OS adapters; the only crate with OS `cfg` or `unsafe`)
- `apps/desktop` — Tauri desktop app (React + TypeScript, bun); see `apps/desktop/AGENTS.md`

## Coding Standards

- DRY
- modular
- soc
- Keep configuration and secrets in environment variables.
- Commit a .env.example documenting every required variable; never commit a real .env.
- Validate required environment variables at startup.
- Never read or open the real .env file; work from .env.example (it lists every variable name without secret values).

## Documentation

- Maintain a README covering project purpose, setup, and common commands/scripts.
- Document public APIs with doc-comments (JSDoc/TSDoc, docstrings); explain intent (why), not the obvious (what).

## Error Handling & Logging

- Use a consistent error strategy: typed/wrapped errors, fail fast, never swallow exceptions.
- Build one simple centralized logger module (a thin wrapper over the stdlib output) and import it everywhere; no third-party logging library, no raw console/print, with appropriate log levels.
- Never log secrets or sensitive data.

## Testing

- Test types: unit, integration.
- Keep a separate testing setup: dedicated test config and directory layout; use fixtures/factories.
- Use cargo-test for unit and integration tests.

## Tooling

- Formatter: rustfmt
- Linter: clippy

## Git Workflow

Follow the standard workflow.
- Maintain a comprehensive .gitignore (build output, dependencies, environment/secret files, OS/editor artifacts).
- Name branches using type-prefixed branches (feature/…, fix/…, chore/…).
- Write commit messages using Conventional Commits (type(scope): description).
- Do not mention AI assistants or add AI co-authorship trailers in commits or PRs.
- Scope each commit to the current task; do not include unrelated changes.
- Ask before committing scratch/planning files (e.g. .md or .html notes for planning, R&D, or local-only use); keep them out of commits unless confirmed.
- Never push to a remote without explicit confirmation.
- Git hooks: `lefthook` runs a secret scan, the tests, the linter, and a format check at pre-push, and blocks the commit or push when a check fails.
- Do not run those checks yourself first — the hook runs them. If it blocks, fix the failure and retry.
- Keep commits small and atomic — one logical change per commit.

## Tech Details

- SQLite / Migrations: in-repo forward-only runner in `crates/nodh-index` (`migrations/*.sql`, tracked with `PRAGMA user_version`)
- SQLite / Identifier casing: snake_case
- SQLite / WAL journal mode: yes

## Skills

Before writing or changing code in this project, consult the skills below and follow the ones that apply. Each skill file states when it applies; load it and obey its rules for any matching work.

- **Project Overview** — `.agents/skills/project-overview/SKILL.md`: This project's purpose, scope, and high-level architecture, and how its stack fits together.
- **Coding Standards** — `.agents/skills/coding-standards/SKILL.md`: Naming, file organization, error handling, and environment/secret conventions for this codebase.
- **Framework Conventions** — `.agents/skills/framework-conventions/SKILL.md`: Idiomatic patterns, project structure, and common pitfalls for the chosen framework.
- **Data Layer** — `.agents/skills/data-layer/SKILL.md`: Modeling schemas, writing queries/migrations, and naming, using the chosen database/ORM safely.
- **Error Handling & Logging** — `.agents/skills/error-handling-logging/SKILL.md`: Consistent error strategy and structured logging conventions with appropriate levels.
- **Testing** — `.agents/skills/testing/SKILL.md`: Test setup, what to test, and naming/organization conventions for the chosen runners and types.
- **Tooling** — `.agents/skills/tooling/SKILL.md`: Respecting the selected formatter, linter, package manager, and runtime, and keeping code passing them.
- **Git Workflow** — `.agents/skills/git-workflow/SKILL.md`: Branching, commit message conventions, PR practices, and .gitignore hygiene for this workflow.
- **Change Audit** — `.agents/skills/change-audit/SKILL.md`: Use right before pushing to a remote to check the pending change against this project's skills and report any that conflict.
