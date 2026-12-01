---
name: "documentation"
description: "What each selected documentation artifact should contain and how to keep it current."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

# Documentation Conventions

## README

Root README must cover, for this Tauri standalone desktop app (React + TypeScript + Vite, bun, shadcn/ui, zod):

- **Purpose**: what app does, that it's a standalone Tauri desktop app (not a web frontend) — call this out explicitly so contributors don't treat `src/` as a browser SPA.
- **Setup**:
  - Prereqs: bun, Rust toolchain (Tauri requires it), platform-specific Tauri deps (e.g. webview libs).
  - Install: `bun install`.
  - Required env vars: point to `.env.example`, note real `.env` is never committed and never read by tooling/agents.
- **Common commands**:
  - Dev: Tauri dev command (runs Vite + Rust shell together) — name the exact script from `package.json`, e.g. `bun run tauri dev`.
  - Build: `bun run tauri build`.
  - Lint: `bun run lint` (eslint).
  - Format: `bun run format` (prettier).
  - Test: `bun run test` (vitest, unit + integration).
  - shadcn add: `bunx shadcn@latest add <name>`.
- Keep command names in sync with actual `package.json` scripts — if a script is renamed, update README same commit.

## Code comments (TSDoc)

- Use TSDoc (`/** ... */`) on exported functions, types, hooks, Tauri command wrappers, and zod schemas — this is TypeScript, no JSDoc `@param` types needed since strict TS types already convey shape.
- Comment explains **why**, not what:
  - Bad: `/** Fetches user settings */`
  - Good: `/** Reads settings via Tauri fs plugin, not fetch — app has no HTTP backend, settings live in local app-data dir. */`
- Document non-obvious IPC/state boundaries specifically:
  - Why a call goes through a Tauri `invoke` vs. runs in-process.
  - Why something lives in server-state cache vs. local UI-state store, when the split isn't obvious from naming.
- Don't add doc-comments restating parameter names or return types — strict mode + zod schemas already make that explicit.
- shadcn components in `components/ui`: don't add file-level doc headers implying they're vendored/read-only — they're owned/edited in place, per project convention. Add comments only where you've customized them beyond generated defaults, noting what changed and why.

## Keeping docs current

- Docs live beside code: README at repo root, TSDoc inline in the file it documents — no separate doc tree to fall out of sync.
- Any change to a script, env var, exported public function signature, or state-management boundary updates the relevant README section / doc-comment in the **same commit** as the code change, not a follow-up.
- Adding a new zod-validated env var: update both `.env.example` and README setup section together.
- Adding a new shadcn component or state store: no README entry needed unless it changes setup/commands — TSDoc on the module is enough.
