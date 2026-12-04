import { z } from "zod";

export const driveSpaceSchema = z.object({
  location_id: z.number().int(),
  name: z.string(),
  connected: z.boolean(),
  total: z.number().int().nonnegative().nullable(),
  free: z.number().int().nonnegative().nullable(),
  measured_at: z.string().nullable(),
  flows: z.array(z.object({ flow_id: z.number().int(), bytes: z.number().int().nonnegative() })),
});

export const driveSpaceListSchema = z.array(driveSpaceSchema);

export type DriveSpace = z.infer<typeof driveSpaceSchema>;
