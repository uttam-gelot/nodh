---
name: "error-handling-logging"
description: "Consistent error strategy and structured logging conventions with appropriate levels."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

# Error Handling & Logging

Desktop app (Tauri), TS/React frontend, strict TS, zod for validation. Rules below cover frontend (`src/`) code only.

## Error strategy

**Typed errors, not raw throws.** Define a small error hierarchy in `src/lib/errors.ts`:

```ts
export class AppError extends Error {
  constructor(message: string, public readonly cause?: unknown) {
    super(message);
    this.name = new.target.name;
  }
}

export class TauriCommandError extends AppError {}
export class ValidationError extends AppError {}
```

Throw these, never bare `Error` or string throws. Catch blocks must check `instanceof` on a known type, not `unknown` string-matching.

**Fail fast.** Validate inputs at boundaries with zod and throw `ValidationError` immediately on parse failure — do not pass unvalidated data deeper into the app.

```ts
const result = SettingsSchema.safeParse(raw);
if (!result.success) {
  throw new ValidationError("invalid settings payload", result.error);
}
```

**Never swallow exceptions.** No empty `catch {}`. Every catch either:
- rethrows (wrapped in a typed error, with `cause` set to the original), or
- handles it fully (user-facing recovery) and logs it via the logger — never both silently discard and continue.

```ts
try {
  await invoke("save_note", { note });
} catch (err) {
  throw new TauriCommandError("failed to save note", err);
}
```

**Errors surfacing to callers — Tauri IPC boundary.** `invoke()` calls into the Rust backend reject with whatever the Rust side returns (string or serialized error). Wrap every `invoke()` call site in a try/catch that converts the rejection into a `TauriCommandError` before it reaches UI code — do not let raw Tauri rejection values leak into components. UI components catch only `AppError` subtypes and render user-facing messages from `err.message`; they never inspect Tauri's raw error shape.

**React boundary.** Wrap top-level routes/views in an error boundary that logs the caught error via the logger and renders a fallback — this is the last line of defense, not a substitute for typed handling upstream.

## Logging

**One logger module, no third-party lib.** `src/lib/logger.ts` is a thin wrapper over `console` — this is the only file allowed to call `console.*` directly. Every other module imports from it.

```ts
type Level = "debug" | "info" | "warn" | "error";

function log(level: Level, msg: string, meta?: Record<string, unknown>) {
  const line = { ts: new Date().toISOString(), level, msg, ...meta };
  const out = level === "error" ? console.error : level === "warn" ? console.warn : console.log;
  out(JSON.stringify(line));
}

export const logger = {
  debug: (msg: string, meta?: Record<string, unknown>) => log("debug", msg, meta),
  info: (msg: string, meta?: Record<string, unknown>) => log("info", msg, meta),
  warn: (msg: string, meta?: Record<string, unknown>) => log("warn", msg, meta),
  error: (msg: string, meta?: Record<string, unknown>) => log("error", msg, meta),
};
```

**Level rules:**
- `debug` — dev-only detail (IPC payloads sizes, state transitions). Strip or gate behind a dev flag in production builds.
- `info` — normal lifecycle events (app started, command succeeded, settings saved).
- `warn` — recovered/degraded situations (retry succeeded, fallback used, non-fatal validation issue).
- `error` — caught `AppError`s and anything reaching a React error boundary. Always include `err.name` and `err.message` in `meta`; include `cause` only if it's already a sanitized value.

**No raw `console.*` outside `logger.ts`.** Enforce via ESLint `no-console` (allow only inside `src/lib/logger.ts`).

**Never log secrets.** No env var values, API keys, tokens, file contents, or full request/response bodies from S3/location credentials in `meta`. Log identifiers (note id, location name) not payloads. When wrapping an `invoke()` error, log `err.message` only — never the full args passed to the command if they contain credentials (e.g. S3 secret keys entered in `nodh location add --kind s3` flows).
