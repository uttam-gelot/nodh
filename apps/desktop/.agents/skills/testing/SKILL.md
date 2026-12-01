---
name: "testing"
description: "Test setup, what to test, and naming/organization conventions for the chosen runners and types."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

Standalone Tauri desktop app, React + TypeScript frontend, Bun runtime/package manager, zod validation, strict TS. Tests below cover the frontend (`src/`) only — this app talks to a Rust backend via `invoke()`, so Tauri IPC is a mock boundary, not something the frontend test suite spins up for real.

## Setup: dedicated test config, separate from app config

- Use **Vitest** for both unit and integration tests — no other test runner. Bun is the package manager/runtime; Vitest still runs as the test tool (`bun run test`, `bun x vitest`).
- Two Vitest projects/configs, not one flat suite:
  - `vitest.unit.config.ts` — `environment: "node"`, no DOM, targets `src/**/*.unit.test.ts(x)`.
  - `vitest.integration.config.ts` — `environment: "jsdom"` (or `happy-dom`), targets `src/**/*.integration.test.ts(x)`, loads Testing Library setup.
  - Wire both as named scripts: `"test:unit"`, `"test:integration"`, `"test"` runs both. CI and pre-push must run `"test"`.
- Shared Vitest setup file (`test/setup.ts`) registers `@testing-library/jest-dom` matchers and resets mocks (`afterEach(() => vi.restoreAllMocks())`) — referenced from the integration config only; unit tests shouldn't need jsdom globals.
- Directory layout: colocate both unit and integration tests next to the source they cover (`src/features/excludes/global-exclude-skips.integration.test.tsx` beside `global-exclude-skips.tsx`). Fixtures live in `test/fixtures/`.
- Fixtures/factories: put reusable builders in `test/fixtures/`, one file per domain shape (e.g. `test/fixtures/setting-row.ts`). Build via factory functions returning objects that satisfy the zod-inferred type, with overrides:

```ts
// test/fixtures/note.factory.ts
import type { Note } from "@/features/notes/types";

export function makeNote(overrides: Partial<Note> = {}): Note {
  return {
    id: "note-1",
    title: "Untitled",
    updatedAt: new Date("2026-01-01T00:00:00Z"),
    ...overrides,
  };
}
```

Never hand-roll ad hoc literal objects for the same shape in multiple test files — use the factory (DRY applies to test code too).

## Mocking the Tauri boundary

- Never let a test attempt a real IPC round trip; there is no live Tauri backend in the test runner.
- Component integration tests mock the hooks in `@/app/queries` with `vi.mock(...)`, with shared results in `test/fixtures/query-results.ts`.
- The `src/lib/tauri/*.unit.test.ts` files mock `@tauri-apps/api` and cover the `invoke`/`listen` wrappers. Assert on wrapper functions (`src/app/api.ts`, `src/lib/tauri/`), not on raw `invoke` call internals.

## What to test

- **Unit** — pure logic with no DOM and no IPC: zod schemas (valid/invalid payloads parse as expected), error classes (`AppError` subtypes carry `cause`/`message` correctly), store/state reducers and derived selectors, utility functions in `src/lib`. If a function needs jsdom or renders a component, it isn't a unit test.
- **Integration** — component behavior plus its immediate collaborators: a feature component rendered with Testing Library, user interaction (`userEvent`) triggering a mocked `invoke()` call, resulting UI state (loading/error/success) rendering correctly, error boundary catching a thrown `AppError` and rendering fallback. Also cover state-management wiring: a store hook used inside a component actually re-renders on change.
- Always test the **failure path** for every `invoke()` wrapper and zod boundary: rejected promise → typed error thrown; malformed payload → `ValidationError`, not a silent pass-through. This lines up with the fail-fast rule in error handling — an untested failure path is an unverified fail-fast.
- Don't test shadcn primitives in `components/ui` themselves (they're vendored, not app logic) — test how a feature composes them.

## Naming & organization

- Test file suffix encodes the type: `*.unit.test.ts` / `*.unit.test.tsx`, `*.integration.test.ts` / `*.integration.test.tsx`. This is what the two Vitest configs glob on — a misnamed file silently runs in the wrong suite (or not at all).
- `describe` block name matches the unit under test exactly (`describe("noteSchema", ...)`, `describe("<NoteCard />", ...)`); nested `describe` for distinct methods/branches.
- `it`/`test` names state behavior, not implementation: `it("throws ValidationError when title is empty")`, not `it("test 1")` or `it("works")`.
- One `describe` root per file; don't merge unrelated units into one test file for convenience.
