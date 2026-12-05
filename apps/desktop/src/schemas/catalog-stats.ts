import { z } from "zod";

const statTotalSchema = z.object({
  files: z.number().int().nonnegative(),
  bytes: z.number().int().nonnegative(),
});

export const fileCategorySchema = z.enum([
  "photos",
  "videos",
  "documents",
  "music",
  "code",
  "archives",
  "other",
]);

export const catalogStatsSchema = z.object({
  flows: z.array(
    z.object({
      flow_id: z.number().int(),
      verified: statTotalSchema,
      copied: statTotalSchema,
      pending: statTotalSchema,
      failed: statTotalSchema,
      deleted_from_source: statTotalSchema,
    }),
  ),
  categories: z.array(
    z.object({
      category: fileCategorySchema,
      files: z.number().int().nonnegative(),
      bytes: z.number().int().nonnegative(),
    }),
  ),
  last_verified_at: z.string().nullable(),
});

export type StatTotal = z.infer<typeof statTotalSchema>;
export type FileCategory = z.infer<typeof fileCategorySchema>;
export type CatalogStats = z.infer<typeof catalogStatsSchema>;
