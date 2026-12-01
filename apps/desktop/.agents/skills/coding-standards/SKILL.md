---
name: "coding-standards"
description: "Naming, file organization, error handling, and environment/secret conventions for this codebase."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

This is a standalone Tauri desktop app (React + TypeScript frontend, Bun runtime/package manager). Do not apply web-app assumptions (e.g. browser-only APIs, server-rendered routing) — treat the frontend as the UI layer of a desktop app that talks to a Rust backend via Tauri commands.

## TypeScript: strict types

- `strict` mode is on (tsconfig target ES2022, moduleResolution Bundler). Never weaken it to unblock a build (no `any`, no `// @ts-ignore` to silence a real error, no `!` non-null assertion as a substitute for a real narrowing check).
- No implicit `any`. If a type is genuinely unknown (e.g. IPC payload before validation), type it `unknown` and narrow it — with a zod schema at trust boundaries (see below), or a type guard elsewhere.
- Prefer `type` for data shapes and unions, `interface` only when you need declaration merging or a class implements it. Pick one per file consistently.
- Derive types from schemas instead of hand-duplicating them (see zod section).
- Use path aliases (already enabled) instead of long `../../../` chains, e.g. `@/lib/logger`, `@/features/notes/types`.

## Naming

- Files: `kebab-case.ts` / `kebab-case.tsx` (e.g. `use-notes-store.ts`, `note-card.tsx`). shadcn files in `components/ui` keep whatever casing the CLI generates — don't rename generated primitives.
- Components: `PascalCase` matching the exported component name (`NoteCard` in `note-card.tsx`).
- Hooks: `useXxx`, one hook per file when the hook has real logic.
- Types/interfaces: `PascalCase` (`NoteRecord`, `SyncStatus`). Zod schemas: `xxxSchema` (`noteSchema`), inferred type: `Xxx` (`type Note = z.infer<typeof noteSchema>`).
- Constants: `SCREAMING_SNAKE_CASE` only for true module-level constants; otherwise `camelCase`.
- Env vars: `SCREAMING_SNAKE_CASE`, prefixed `VITE_` only if the value must reach frontend bundle code (Vite convention) — never prefix secrets this way (see below).

## File organization (modular, SoC)

- Group by feature/domain, not by technical layer: `src/features/<feature>/` holding that feature's components, hooks, types, and zod schemas together. Shared cross-feature primitives go in `src/components/ui` (shadcn) and `src/lib`.
- Keep Tauri command bindings (the `invoke("...")` calls and their param/return zod schemas) in `src/app/api.ts`, built on the `src/lib/tauri/` wrappers, and their TanStack Query hooks in `src/app/queries.ts` — don't scatter raw `invoke` calls through components.
- One React component per file. Colocate a component's own hook/types only if they are not reused elsewhere; promote to a shared location once a second consumer appears (DRY, but don't pre-abstract for a single use).
- Barrel files (`index.ts`) only at feature boundaries to define the public surface — don't add them purely for import shortening.

## DRY

- Extract shared logic once it's used a second time, not preemptively. Three near-identical inline blocks is the trigger, not two.
- Validation, types, and error shapes for a given data structure live in exactly one zod schema — never hand-write a parallel TS `interface` next to a schema that already describes the same shape.

## Error handling

- Fail fast: validate inputs at the boundary and throw/reject immediately on invalid data — don't let bad data propagate deeper and fail confusingly later.
- Use typed/wrapped errors, not raw strings thrown. Define a small set of app error classes (e.g. `class TauriCommandError extends Error`) that carry a `cause` and enough context to log usefully; catch at the boundary that can act on it (UI layer shows a message, doesn't just log-and-swallow).
- Never swallow exceptions with an empty `catch {}`. If a caught error is genuinely not actionable, still log it via the centralized logger at an appropriate level before continuing.
- Wrap every `invoke(...)` call to a Tauri command in a helper that catches the rejection, validates the resolved payload with zod, and rethrows a typed error — components should never see a raw `invoke` promise or an unvalidated payload.
- Log through the one centralized logger module — no raw `console.log`/`console.error` in app code. Never log secrets (env values, tokens, S3 credentials) even at debug level.

## Environment & configuration

- All config and secrets come from environment variables — never hardcode a URL, key, or credential in source.
- `apps/desktop/.env.example` must list every required variable name (no real values, no secrets) and is committed. The real `.env` is never committed (must be in `.gitignore`) and you must never read or open the real `.env` file — treat `.env.example` as the source of truth for which variable names exist.
- Validate required env vars at startup: parse `import.meta.env` (Vite) through a zod schema once, at app entry, and fail fast with a clear error if a required var is missing/malformed. Don't scatter `import.meta.env.X` reads through the codebase — read through the validated config object.
- Only variables meant to reach the bundled frontend get the `VITE_` prefix; true secrets belong to the Rust/Tauri backend side (Rust env/config), not the frontend bundle, since anything in the frontend bundle is readable by whoever can inspect the built app.

## Validation with zod (trust boundaries)

Validate at every boundary where data enters the frontend from outside its own TS type system:
- Tauri `invoke()` responses (Rust backend payloads)
- Tauri event listener payloads (`listen("event-name", ...)`)
- Data loaded from disk/config files
- Env vars at startup (see above)
- Any external API response, if applicable

Pattern:
```ts
const noteSchema = z.object({
  id: z.string(),
  title: z.string(),
  updatedAt: z.coerce.date(),
});
type Note = z.infer<typeof noteSchema>;

export async function fetchNote(id: string): Promise<Note> {
  const raw = await invoke("get_note", { id });
  return noteSchema.parse(raw); // throws typed ZodError on mismatch — let the invoke wrapper catch and rethrow as TauriCommandError
}
```
- Always derive the TS type from the schema (`z.infer`) — don't write a duplicate hand-authored type next to the schema.
- Internal, already-typed function calls between your own TS modules don't need re-validation — zod is for boundaries, not internal plumbing.
