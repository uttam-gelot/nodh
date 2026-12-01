import { listen } from "@tauri-apps/api/event";
import type { Event } from "@tauri-apps/api/event";
import type { ZodType } from "zod";

import { TauriCommandError, ValidationError } from "@/lib/errors";
import { logger } from "@/lib/logger";

/** Validates future progress events before they enter React state. */
export async function listenToEvent<T>(
  eventName: string,
  schema: ZodType<T>,
  handler: (payload: T) => void,
  onError?: (error: ValidationError) => void,
): Promise<() => void> {
  try {
    return await listen<unknown>(eventName, (event: Event<unknown>) => {
      const result = schema.safeParse(event.payload);
      if (!result.success) {
        const error = new ValidationError(`Invalid event payload: ${eventName}`, result.error);
        logger.error("invalid native event payload", { eventName });
        onError?.(error);
        return;
      }
      handler(result.data);
    });
  } catch (error) {
    if (error instanceof ValidationError) {
      throw error;
    }
    throw new TauriCommandError(`Could not listen to event: ${eventName}`, error);
  }
}
