import { z } from "zod";

export const catalogStateSchema = z.object({
  status: z.enum(["missing", "uninitialized", "ready", "error"]),
  message: z.string().min(1),
  details: z.string().nullable(),
});

/** The smallest stable payload used to prove the native bridge is connected. */
export const appBootstrapSchema = z.object({
  app_version: z.string().min(1),
  backend_ready: z.boolean(),
  catalog: catalogStateSchema,
});

export type AppBootstrap = z.infer<typeof appBootstrapSchema>;
export type CatalogState = z.infer<typeof catalogStateSchema>;

export const locationSummarySchema = z.object({
  id: z.number().int(),
  name: z.string().min(1),
  kind: z.enum(["local", "s3"]),
  location_type: z.enum(["folder", "external_drive", "s3"]),
  target: z.string().min(1),
  reachability: z.enum([
    "reachable",
    "missing_folder",
    "missing_drive",
    "needs_access",
    "not_reachable",
  ]),
  in_use: z.boolean(),
  capability_summary: z.string().min(1),
  capability_report: z.array(z.string()),
  probed_at: z.string().nullable(),
  credential_env: z.string().nullable(),
});

export const locationsSchema = z.array(locationSummarySchema);
export type LocationSummary = z.infer<typeof locationSummarySchema>;

export const flowSummarySchema = z.object({
  id: z.number().int(),
  name: z.string().min(1),
  source: locationSummarySchema,
  destination: locationSummarySchema,
  destination_prefix: z.string().min(1),
  excludes: z.array(z.string()),
  last_run_status: z.enum(["complete", "running", "failed", "interrupted"]).nullable(),
  last_run_at: z.string().nullable(),
});

export const flowsSchema = z.array(flowSummarySchema);
export type FlowSummary = z.infer<typeof flowSummarySchema>;

export const localLocationPreviewSchema = z.object({
  path: z.string().min(1),
  name: z.string().min(1),
  capability_summary: z.string().min(1),
  capability_report: z.array(z.string()),
  probed_at: z.string().nullable(),
});

export type LocalLocationPreview = z.infer<typeof localLocationPreviewSchema>;
