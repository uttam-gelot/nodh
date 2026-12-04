import { z } from "zod";

export const browseFileEntrySchema = z.object({
  id: z.number().int(),
  flow_id: z.number().int(),
  flow_name: z.string().min(1),
  destination_name: z.string().min(1),
  path: z.string(),
  name: z.string(),
  parent: z.string(),
  kind: z.enum(["file", "folder", "symlink", "fifo", "socket", "device"]),
  state: z.enum(["pending", "copying", "copied", "verified", "failed", "deleted_from_source"]),
  size: z.number().nonnegative(),
  modified_ms: z.number().int(),
  meta_offloaded: z.boolean(),
  error: z.string().nullable(),
  state_changed_at: z.string().nullable(),
  destination_path: z.string().nullable(),
  destination_reachable: z.boolean(),
  tags: z.array(z.string()),
  note: z.string().nullable(),
});

export const browseFilesResultSchema = z.object({
  scope: z.enum(["all_backups", "flow"]),
  flow_id: z.number().int().nullable(),
  prefix: z.string().nullable(),
  query: z.string().nullable(),
  returned: z.number().int().nonnegative(),
  limit: z.number().int().positive(),
  truncated: z.boolean(),
  entries: z.array(browseFileEntrySchema),
});

export type BrowseFileEntry = z.infer<typeof browseFileEntrySchema>;
export type BrowseFilesResult = z.infer<typeof browseFilesResultSchema>;
