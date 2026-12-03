import { z } from "zod";

/** The OS the native side reports. An OS this build does not know reads as `other`. */
export const platformSchema = z.enum(["macos", "windows", "linux", "other"]).catch("other");

export type Platform = z.infer<typeof platformSchema>;
