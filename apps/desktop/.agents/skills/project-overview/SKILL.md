---
name: "project-overview"
description: "This project's purpose, scope, and high-level architecture, and how its stack fits together."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

## Purpose

Standalone desktop app built with **Tauri**. Treat it as a desktop application, not a web frontend — no assumptions about browser-only constraints (SPA routing for URLs, SEO, server-side rendering, etc.) apply here. The React/TypeScript layer is the Tauri webview UI; it runs inside a native shell with access to OS-level APIs via Tauri commands, not a browser tab.

## Architecture

- **Shell**: Tauri (Rust backend/native shell + webview frontend). Frontend code lives in this `apps/desktop` directory; it is one part of a larger repo (see parent `Cargo.toml` at the repo root — Rust workspace context).
- **Frontend runtime**: Bun (both runtime and package manager — use `bun`, not `npm`/`yarn`/`pnpm`).
- **UI framework**: React, built with **Vite**.
- **Language**: TypeScript, strict mode, compiled to ES2022, module resolution `Bundler`, with path aliases enabled — always prefer alias imports (e.g. `@/components/...`) over deep relative paths.
- **Styling/components**: shadcn/ui — components are generated via `bunx shadcn@latest add <name>` into `components/ui` and are owned/edited in-repo (not an upstream dependency to reinstall over). Theming is CSS-variable-driven (`:root` / `.dark` tokens); switch themes by toggling a class, never by hand-editing component styles. Use the shared `cn()` helper (clsx + tailwind-merge) for all class merging.
- **Validation**: Zod — validate inputs/config at boundaries (env vars at startup, Tauri command payloads, external data).
- **Routing**: use React Router's `MemoryRouter` for real screens; use local component state or a small UI store for in-page controls. Do not use browser-history routing.

## State management

- Separate **server/async state** (data fetched from Tauri commands, external APIs, or the Rust backend) from **client/UI state** (view state, form state, layout).
- Keep stores small and colocated near the feature that owns them rather than one large global store.

## How the stack fits together

1. Bun installs deps and runs Vite dev/build for the React+TS frontend.
2. React components are composed from shadcn/ui primitives in `components/ui`, styled via Tailwind + CSS-variable tokens.
3. Zod schemas validate data crossing boundaries: env vars at startup, and payloads to/from Tauri's Rust backend.
4. The built frontend is embedded by Tauri as the webview; Rust (parent workspace `Cargo.toml`) provides the native shell and any OS-level commands the frontend calls into.
5. TypeScript strict mode + path aliases + ES2022/Bundler resolution keep the frontend codebase type-safe and import-clean, matching Vite's bundling model.
