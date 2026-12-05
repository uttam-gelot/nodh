import { z } from "zod";

export const driveSpaceSchema = z.object({
  /** The drive's mount point. Two Locations on one drive share it. */
  key: z.string(),
  name: z.string(),
  location_ids: z.array(z.number().int()),
  connected: z.boolean(),
  total: z.number().int().nonnegative().nullable(),
  free: z.number().int().nonnegative().nullable(),
  measured_at: z.string().nullable(),
  flows: z.array(z.object({ flow_id: z.number().int(), bytes: z.number().int().nonnegative() })),
});

export const driveSpaceListSchema = z.array(driveSpaceSchema);

export type DriveSpace = z.infer<typeof driveSpaceSchema>;
