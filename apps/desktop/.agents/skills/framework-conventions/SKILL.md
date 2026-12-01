---
name: "framework-conventions"
description: "Idiomatic patterns, project structure, and common pitfalls for the chosen framework."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

# React conventions (Tauri desktop app)

This is a standalone desktop app built with Tauri, not a web frontend. React runs inside a Tauri
webview with no address bar, no SEO concerns, and no server-rendering — treat it as an app shell,
not a website.

## Project structure

```
src/
  app/            # App shell, router, providers, api.ts (IPC calls), queries.ts (TanStack hooks), app-wide stores
  components/
    ui/           # shadcn/ui primitives only — generated via CLI, edited in place
    nodh-mark.tsx # shared brand mark
  features/       # Feature-scoped modules (components + hooks + local state, colocated)
  lib/            # Framework-agnostic helpers (cn(), formatters, logger, errors, tauri/ wrappers)
  hooks/          # Cross-feature reusable hooks
  schemas/        # zod schemas (validation + inferred types)
```

- Colocate a feature's components, hooks, and local state under `features/<name>/`. Do not create
  a global `components/` dumping ground outside `components/ui`; only shared brand pieces sit there.
- `components/ui` is exclusively for shadcn-generated primitives (per project styling rules) —
  never hand-write a component there; compose app UI on top of it from `features/` or `app/`.

## Component model

- Function components + hooks only. No class components.
- Keep components small and single-purpose; a component that both fetches data and renders a
  complex layout should be split into a container (data) and presentational (view) pair.
- Co-locate a component's zod schema (if it validates form input or IPC payload shape) in the same
  feature folder, not in a shared catch-all.
- Prop types: define with `type`, not `interface`, for consistency; derive from zod schemas with
  `z.infer<typeof schema>` wherever a shape is also validated at a boundary (IPC response, form
  input) — do not hand-duplicate a type that a schema already encodes.

## Routing

Tauri desktop windows have no browser chrome, so URL-driven routing is not the point — routing here
exists to structure view state, not to produce shareable links.

- Use React Router in **memory router** mode (`createMemoryRouter`/`MemoryRouter`), not
  `BrowserRouter` — there is no address bar to sync, and `BrowserRouter` will try to read/write
  browser history APIs that don't map cleanly onto a webview window.
- Reserve router state for real navigational views (screens/pages). Use local component state or a
  Zustand store for in-page UI state (tabs, panels, modals) — don't invent a route for every UI
  toggle.
- If the app is single-view or has only a handful of fixed panels, prefer plain conditional
  rendering driven by a UI store over introducing a router at all.

## Data fetching / server state

"Server state" here means anything that crosses the Tauri IPC boundary via `invoke()` (Rust
commands, filesystem/S3 backend calls) — not HTTP fetch.

- Wrap every `invoke()` call in a typed function in `lib/tauri/` that takes/returns validated
  shapes; validate the response with a zod schema before it enters app state. Never trust an IPC
  response shape blindly, since the Rust side's types can drift from the TS side's.
- Use TanStack Query around those `invoke()` wrappers for caching, retries, and invalidation of
  backend state (locations, snapshots, jobs). This keeps server state (cache-managed, async) fully
  separate from client/UI state (Zustand), per the project's state-management rule.
- Do not put IPC response data directly into a Zustand store as if it were client state — that
  bypasses caching/invalidation and duplicates what TanStack Query already gives you.
- Long-running backend operations (backup jobs, restores) should be surfaced via Tauri events
  (`listen()`) into a query cache update or a dedicated small store, not polled from React on an
  interval.

## State management

- Zustand (or comparable minimal store) for client/UI state only: selected panel, dialog open/close,
  form draft state, theme toggle. Keep each store scoped to one feature/domain — no single global
  "app store" holding unrelated concerns.
- TanStack Query for all server/backend state (see above). If a value can be derived from a query
  result, derive it in a selector — don't mirror it into a separate store.

## Idiomatic patterns

- Strict TypeScript, ES2022 target, bundler module resolution: avoid `any`; prefer `unknown` at
  boundaries and narrow with zod `.parse()`/`.safeParse()`.
- Path aliases (e.g. `@/lib`, `@/features/...`) instead of long relative `../../../` chains.
- Theming: toggle the `dark` class on root, never override shadcn component internals to fake a
  theme — add/adjust CSS variable tokens instead.
- Logging: import the project's centralized logger module in components/hooks that need to log IPC
  errors or lifecycle events — never `console.log` directly.
- Errors from `invoke()` should be caught and turned into typed errors (per the project's error
  strategy) before they hit UI state, so components can render a specific error message instead of
  a raw Rust error string.

## Common pitfalls

- **Using `BrowserRouter`**: breaks in the Tauri webview / has no browser history to sync with —
  use memory router.
- **Treating `invoke()` like a trusted, already-typed call**: Rust-side signature changes won't be
  caught by TS alone — validate with zod at the boundary.
- **Polling instead of listening**: prefer Tauri's event system (`listen`/`emit`) over `setInterval`
  polling for backend progress/state changes.
- **One giant store**: don't grow a single Zustand store to hold both UI toggles and backend
  results — split by feature and by server/client boundary.
- **Reinstalling or hand-editing shadcn primitives from scratch**: always add via the CLI first,
  then edit in place; don't recreate a component that already exists under `components/ui`.
- **Skipping env validation in a desktop context**: even without a server, startup should still
  validate required env vars before the window renders, so a missing config fails fast instead of
  surfacing as a confusing runtime error deep in a component.
