import { z } from "zod";

/**
 * Where the bundled `nodh` command-line tool is. `unavailable` means this build has no
 * bundled tool (a development build). `conflict` means some other file is at the link
 * path, and the app does not touch it.
 */
export const cliStateSchema = z.enum(["unavailable", "not_installed", "installed", "conflict"]);

export const cliInstallStatusSchema = z.object({
  state: cliStateSchema,
  link_path: z.string().min(1),
  bin_dir: z.string(),
});

export type CliState = z.infer<typeof cliStateSchema>;
export type CliInstallStatus = z.infer<typeof cliInstallStatusSchema>;
