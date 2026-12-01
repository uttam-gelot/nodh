---
name: "state-management"
description: "Separating server and client/UI state and defining store, async, and loading/error patterns."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

This is a standalone Tauri desktop app (React + TypeScript, strict mode). The Rust/Tauri backend (invoked via `invoke()`) plays the role of "server" for this app — every `invoke()` call is async I/O with its own loading/error/cache lifecycle, exactly like a network request in a web app. Treat it that way.

## Two kinds of state — never mix them

1. **Server state** — anything that originates from a Tauri command (`invoke("...")`): filesystem reads, backup jobs, DB queries, config loaded from disk, S3/location status, etc. This is owned by **TanStack Query**.
2. **Client/UI state** — state that only exists in the frontend and has no backend source of truth: dialog open/closed, selected tab, form draft values, sidebar collapsed, current wizard step. This is owned by **Zustand** (small stores) or local `useState`/`useReducer` when scoped to one component tree.

Never put server data in a Zustand store, and never route pure UI toggles through TanStack Query. If a value can be answered by re-running an `invoke()` call, it is server state.

## Server state: TanStack Query over `invoke()`

- Wrap every Tauri command call in a `useQuery`/`useMutation`, never call `invoke()` directly inside a component body.
- One hook per command, in `src/app/queries.ts`.
- Query keys are arrays that mirror the command's arguments, e.g. `["locations", "list"]`, `["backup", "status", jobId]`. Keep key builders in the same file as the hooks so cache invalidation stays in one place.
- Validate the `invoke()` response with a `zod` schema before it enters the cache. Parse at the boundary, not deeper in the component tree — this is where untyped Rust→TS JSON becomes a trust boundary.

```ts
// features/locations/queries.ts
const LocationSchema = z.object({ id: z.string(), kind: z.enum(["local", "s3"]) });
const LocationsSchema = z.array(LocationSchema);

export function useLocations() {
  return useQuery({
    queryKey: ["locations", "list"],
    queryFn: async () => LocationsSchema.parse(await invoke("list_locations")),
  });
}
```

- Mutations (`nodh prune`, `nodh find`, adding a location, starting a backup) use `useMutation` and invalidate the exact query keys they affect on success — don't blanket-invalidate the whole cache.
- Long-running backup/prune jobs that emit Tauri events (`listen()`) are still server state: bridge the event stream into the query cache with `queryClient.setQueryData`, don't shadow it in a separate store.
  - Exception: live per-flow backup progress, result, and error live in the Zustand store `src/app/backup-operations.ts`. That stream has no query to invalidate. When a run ends, invalidate the affected queries.

## Client/UI state: Zustand, small and colocated

- One store per feature/screen, not one root store. File lives next to the feature: `features/backup-wizard/store.ts`, not `store/index.ts`.
- A store only holds what can't be derived and isn't server data: `currentStep`, `isCommandPaletteOpen`, `selectedLocationId` (the *selection*, not the location record itself — that's fetched by ID from `useLocations()`/`useLocation(id)`).
- If a store would only ever be read/written by one component and its direct children, use `useState`/`useReducer` instead — don't reach for Zustand by default.
- Keep actions in the store definition, not scattered `set()` calls from components:

```ts
// features/backup-wizard/store.ts
type WizardState = {
  step: number;
  next: () => void;
  back: () => void;
};

export const useWizardStore = create<WizardState>((set) => ({
  step: 0,
  next: () => set((s) => ({ step: s.step + 1 })),
  back: () => set((s) => ({ step: Math.max(0, s.step - 1) })),
}));
```

## Avoid prop drilling without over-globalizing

- Prefer colocated Zustand stores or React context scoped to a feature subtree over lifting state to a top-level store just to skip a few prop passes.
- Reach for a store only when 3+ components across non-adjacent parts of the tree need the same piece of client state. Two levels of prop passing is fine as-is.
- Never put a single-screen concern in a store that outlives the screen (e.g. don't leave wizard step state mounted globally after the wizard unmounts) — colocate store creation with the component that owns the lifecycle, or reset on unmount.

## Async, loading, and error pattern

Standardize on TanStack Query's own status fields — don't hand-roll `isLoading`/`error` booleans in local state for anything that goes through `invoke()`.

```ts
const { data, isPending, isError, error } = useLocations();

if (isPending) return <Skeleton />;
if (isError) return <ErrorState message={error.message} />;
return <LocationList locations={data} />;
```

- Errors thrown from `queryFn`/`mutationFn` must be typed/wrapped per the project's error strategy, not raw strings — reuse whatever `AppError`/typed-error shape the backend and centralized logger module expect elsewhere in the codebase, and log unexpected ones through that centralized logger, never `console.error`.
- Never swallow a rejected `invoke()` call: let it flow into TanStack Query's `error` state (or a `try/catch` that rethrows a typed error) so the UI can render it. No silent `.catch(() => {})`.
- For mutations that show a UI-only pending indicator (button spinner), use the mutation's own `isPending` — don't duplicate it into a Zustand flag.
