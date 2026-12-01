# Project Guide

## Project Overview

Standalone desktop application built with Tauri. Treat React as the UI layer inside the native shell, not as a browser website.

## Tech Stack

- Project type: desktop application with a TypeScript frontend layer
- Language: typescript
- Runtime: bun
- Package manager: bun
- Framework: react
- Styling: shadcn
- Validation: zod

## State Management

- Use wahtever make best sense for tauri desktop app for state management.
- Separate server state (fetching/caching) from client/UI state; keep stores small and colocated.

## Folder Structure

Use a standard layout.

## Coding Standards

- DRY
- modular
- soc
- strict-types
- Keep configuration and secrets in environment variables.
- Commit a .env.example documenting every required variable; never commit a real .env.
- Validate required environment variables at startup.
- Never read or open the real .env file; work from .env.example (it lists every variable name without secret values).

## Documentation

- Maintain a README covering project purpose, setup, and common commands/scripts.
- Document public APIs with doc-comments (JSDoc/TSDoc, docstrings); explain intent (why), not the obvious (what).

## AI Writing Conventions

- Do not mention AI assistants or add AI co-authorship trailers in commits or PRs.

## Error Handling & Logging

- Use a consistent error strategy: typed/wrapped errors, fail fast, never swallow exceptions.
- Build one simple centralized logger module (a thin wrapper over the stdlib output) and import it everywhere; no third-party logging library, no raw console/print, with appropriate log levels.
- Never log secrets or sensitive data.

## Testing

- Test types: unit, integration.
- Keep a separate testing setup: dedicated test config and directory layout; use fixtures/factories.
- Use vitest for unit and integration tests.

## Tooling

- Formatter: prettier
- Linter: eslint

## Git Workflow

Follow the root repository Git workflow. This directory is part of the parent repository; do not commit or push without confirmation.

- Maintain a comprehensive .gitignore (build output, dependencies, environment/secret files, OS/editor artifacts).
- Scope each commit to the current task; do not include unrelated changes.
- Ask before committing scratch/planning files (e.g. .md or .html notes for planning, R&D, or local-only use); keep them out of commits unless confirmed.
- Never push to a remote without explicit confirmation.
- Run the formatter, linter, and tests before pushing; only push when they pass.
- Keep commits small and atomic — one logical change per commit.

## Styling — shadcn/ui

- Add components with the shadcn CLI (`bunx shadcn@latest add <name>`); generated files land in components/ui.
- shadcn components are copied into the repo and owned by you — edit them in place; do not treat them as an upstream dependency.
- Compose app UI from these primitives; do not reinstall a component that already exists.
- Keep the `cn()` helper (clsx + tailwind-merge) as the single class-merging utility.
- Drive theming through CSS variables (the generated `:root` / `.dark` tokens); switch themes by toggling the class, not by editing components.

## Tech Details

- React / Build tool: Vite
- React / Routing: React Router memory mode for real screens; local state for in-page controls
- shadcn/ui / Component directory: components/ui
- shadcn/ui / Theming: CSS variables (light/dark via tokens)
- TypeScript Config / Strict mode: yes
- TypeScript Config / Compile target: ES2022
- TypeScript Config / Module resolution: Bundler
- TypeScript Config / Path aliases: yes

## Skills

Before writing or changing code in this project, consult the skills below and follow the ones that apply. Each skill file states when it applies; load it and obey its rules for any matching work.

- **Project Overview** — `.agents/skills/project-overview/SKILL.md`: This project's purpose, scope, and high-level architecture, and how its stack fits together.
- **Coding Standards** — `.agents/skills/coding-standards/SKILL.md`: Naming, file organization, error handling, and environment/secret conventions for this codebase.
- **Framework Conventions** — `.agents/skills/framework-conventions/SKILL.md`: Idiomatic patterns, project structure, and common pitfalls for the chosen framework.
- **Error Handling & Logging** — `.agents/skills/error-handling-logging/SKILL.md`: Consistent error strategy and structured logging conventions with appropriate levels.
- **State Management** — `.agents/skills/state-management/SKILL.md`: Separating server and client/UI state and defining store, async, and loading/error patterns.
- **Testing** — `.agents/skills/testing/SKILL.md`: Test setup, what to test, and naming/organization conventions for the chosen runners and types.
- **Tooling** — `.agents/skills/tooling/SKILL.md`: Respecting the selected formatter, linter, package manager, and runtime, and keeping code passing them.
- **Documentation** — `.agents/skills/documentation/SKILL.md`: What each selected documentation artifact should contain and how to keep it current.
