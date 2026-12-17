import { z } from "zod";

export const s3KeySetSchema = z.object({
  prefix: z.string().min(1),
  location_ids: z.array(z.number().int()).min(1),
  location_names: z.array(z.string()).min(1),
  source: z.enum(["file", "environment", "missing", "unusable"]),
  /** The ends of the access key ID, such as `AKIA…7Q2X`. Null when there are no keys. */
  masked_id: z.string().nullable(),
  problem: z.string().nullable(),
});

export const s3KeySetsSchema = z.array(s3KeySetSchema);
export type S3KeySet = z.infer<typeof s3KeySetSchema>;

export const replaceS3KeysResultSchema = z.object({
  location_names: z.array(z.string()),
  /** Locations the new keys can read but not write, so a backup to them will fail. */
  read_only: z.array(z.string()),
});
