export class AppError extends Error {
  constructor(
    message: string,
    public override readonly cause?: unknown,
  ) {
    super(message);
    this.name = new.target.name;
  }
}

export class TauriCommandError extends AppError {}

export class ValidationError extends AppError {}

function nativeErrorPayload(error: unknown): { message?: string; details?: string; code?: string } {
  if (!error || typeof error !== "object") return {};

  const payload = error as { code?: unknown; message?: unknown; details?: unknown };
  const code = typeof payload.code === "string" ? payload.code : undefined;
  if (!code) return {};

  if (typeof payload.message === "string") {
    return {
      code,
      message: payload.message,
      details: typeof payload.details === "string" ? payload.details : undefined,
    };
  }

  if (payload.message && typeof payload.message === "object") {
    const nested = payload.message as { message?: unknown; details?: unknown };
    return {
      code,
      message: typeof nested.message === "string" ? nested.message : undefined,
      details: typeof nested.details === "string" ? nested.details : undefined,
    };
  }

  return {};
}

/** Converts boundary failures into short, actionable UI copy. */
export function getUserFacingMessage(error: unknown): string {
  if (error instanceof ValidationError) {
    return "The application received an unexpected response. Restart nodh and try again.";
  }

  if (error instanceof TauriCommandError) {
    return (
      nativeErrorPayload(error.cause).message ??
      "nodh could not complete that request. Check the app status and try again."
    );
  }

  if (error instanceof AppError) {
    return error.message;
  }

  return "Something went wrong. Restart nodh and try again.";
}

/**
 * Returns the raw native error chain, when one exists.
 *
 * The UI never shows it: each native message already names the cause. It exists so
 * the IPC wrapper can write the chain to the log for bug reports.
 */
export function getNativeDetails(error: unknown): string | undefined {
  if (!(error instanceof AppError) || !error.cause || typeof error.cause !== "object") {
    return undefined;
  }

  return nativeErrorPayload(error.cause).details;
}
