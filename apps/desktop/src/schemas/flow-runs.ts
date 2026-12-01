import { z } from "zod";

export const flowRunSummarySchema = z.object({
  id: z.number().int(),
  flow_id: z.number().int(),
  kind: z.enum(["backup", "verify", "restore", "prune", "reindex", "delete_source"]),
  status: z.enum(["running", "complete", "interrupted", "failed"]),
  started_at: z.string().min(1),
  finished_at: z.string().nullable(),
  host: z.string().min(1),
  files: z.number().int(),
  bytes: z.number().int(),
  summary: z.record(z.string(), z.unknown()).nullable(),
});

export const flowRunsSchema = z.array(flowRunSummarySchema);

export type FlowRunSummary = z.infer<typeof flowRunSummarySchema>;

/** What one stale-run sweep did. Mirrors the native `StaleRunSweep`. */
export const staleRunSweepSchema = z.object({
  reclaimed: z.number().int().nonnegative(),
  unchecked: z.array(z.string()),
});

export type StaleRunSweep = z.infer<typeof staleRunSweepSchema>;
