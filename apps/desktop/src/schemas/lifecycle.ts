import { z } from "zod";

export const lifecycleStateSchema = z.object({
  active_operations: z.boolean(),
  stop_requested: z.boolean(),
});

export const closeRequestedSchema = z.object({
  active_operations: z.number().int().positive(),
});

export type LifecycleState = z.infer<typeof lifecycleStateSchema>;
export type CloseRequested = z.infer<typeof closeRequestedSchema>;
