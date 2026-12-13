import { invoke } from "@tauri-apps/api/core";
import type { output, ZodType } from "zod";

import { TauriCommandError, ValidationError, getNativeDetails } from "@/lib/errors";
import { logger } from "@/lib/logger";

/** Keeps the untyped Rust-to-TypeScript boundary in one place. */
export async function invokeCommand<S extends ZodType>(
  command: string,
  // Generic over the schema, so the result type is what the schema outputs.
  schema: S,
  args?: Record<string, unknown>,
): Promise<output<S>> {
  let payload: unknown;

  try {
    payload = await invoke<unknown>(command, args);
  } catch (error) {
    const failure = new TauriCommandError(`Command failed: ${command}`, error);
    logger.warn("Native command failed", { command, details: getNativeDetails(failure) });
    throw failure;
  }

  const result = schema.safeParse(payload);
  if (!result.success) {
    logger.error("Native command returned an unexpected payload", {
      command,
      issues: result.error.issues.map((issue) => `${issue.path.join(".")}: ${issue.message}`),
    });
    throw new ValidationError(`Invalid response from command: ${command}`, result.error);
  }

  return result.data;
}
