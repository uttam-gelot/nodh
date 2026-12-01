---
name: "git-workflow"
description: "Branching, commit message conventions, PR practices, and .gitignore hygiene for this workflow."
metadata:
  generator: payo
  payo-version: "2.4.3"
---

# Git Workflow

Use this skill when changing the Rust/Cargo workspace for the backup-management CLI, including `crates/nodh-bench`, `crates/nodh-cli`, `crates/nodh-core`, `crates/nodh-engine`, `crates/nodh-fs-local`, `crates/nodh-fs-s3`, `crates/nodh-index`, and `apps/desktop`.

## Branches

- Use type-prefixed branch names: `feature/...`, `fix/...`, or `chore/...`.
- Choose the prefix from the actual change:
  - `feature/backup-schedule-command` for new CLI behavior.
  - `fix/sqlite-index-path-resolution` for a bug fix in backup indexing.
  - `chore/update-rustfmt-config` for tooling or maintenance.
- Keep each branch focused on one backup CLI task or one workspace-maintenance task.

## Commits

- Use Conventional Commits: `type(scope): description`.
- Keep commits small and atomic: one logical change per commit.
- Scope each commit to the task at hand. Exclude unrelated workspace changes, generated scratch files, local notes, and incidental formatting outside the touched Rust package.
- Do not mention AI assistants in commit messages.
- Do not add AI co-authorship trailers or similar metadata.
- Before committing scratch or planning artifacts, ask the user. This includes `.md` or `.html` files created only for planning, research, experiments, or local review.
- Commit only files that belong to the current change. In this monorepo, respect package boundaries and avoid committing unrelated files from other crates.

## Hooks And Checks

- This repo uses `lefthook` at pre-push. It runs a secret scan, the tests, the linter, and a format check.
- The commit or push is blocked when a hook check fails.
- Do not run those hook checks manually before committing or pushing.
- Commit or push normally; if `lefthook` blocks the operation, read the reported failure, fix that specific issue, and retry.
- Never bypass hooks unless the user explicitly instructs it.

## Pull Requests

- Keep each PR aligned with one branch and one logical backup CLI change.
- In the PR description, describe the user-visible behavior or maintenance outcome, affected crates, and any SQLite/indexing impact when relevant.
- Do not mention AI assistants in PR descriptions.
- Do not add AI co-authorship trailers or similar metadata.
- Call out intentionally omitted unrelated changes when the working tree contains them.
- Never push to a remote or update a remote branch without explicit user confirmation.

## `.gitignore` Hygiene

- Maintain a comprehensive root `.gitignore` for this Rust/Cargo backup CLI workspace.
- Ignore build outputs and dependency artifacts, including Cargo `target/` directories.
- Ignore environment and secret files, including real `.env` files. Keep `.env.example` tracked when required variables need documentation.
- Ignore OS and editor artifacts such as `.DS_Store`, swap files, and local IDE metadata.
- Do not ignore source files, Cargo manifests, lockfiles, migrations, fixtures, or test data needed to build and test the workspace.
- When adding a generated file pattern, confirm it is not required by `nodh-cli`, `nodh-index`, or another workspace crate at runtime or test time.
