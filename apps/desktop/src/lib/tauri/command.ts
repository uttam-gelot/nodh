import { invoke } from "@tauri-apps/api/core";
import type { ZodType, ZodTypeDef } from "zod";

import { TauriCommandError, ValidationError, getNativeDetails } from "@/lib/errors";
import { logger } from "@/lib/logger";

/** Keeps the untyped Rust-to-TypeScript boundary in one place. */
export async function invokeCommand<T>(
  command: string,
  // Any input type: the payload is unknown until the schema has checked it.
  schema: ZodType<T, ZodTypeDef, unknown>,
  args?: Record<string, unknown>,
): Promise<T> {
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
