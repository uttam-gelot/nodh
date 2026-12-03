import { z } from "zod";

/**
 * Where the bundled `nodh` command-line tool is. `unavailable` means this build has no
 * bundled tool (a development build). `conflict` means some other file is at the link
 * path, and the app does not touch it.
 */
export const cliStateSchema = z.enum(["unavailable", "not_installed", "installed", "conflict"]);

/**
 * How Install works: a `symlink` at `link_path` (macOS, Linux), or `user_path`, which
 * adds `bin_dir` to the user PATH (Windows, where a symlink needs administrator rights).
 */
export const cliMethodSchema = z.enum(["symlink", "user_path"]);

export const cliInstallStatusSchema = z.object({
  state: cliStateSchema,
  method: cliMethodSchema,
  link_path: z.string().min(1),
  bin_dir: z.string(),
});

export type CliState = z.infer<typeof cliStateSchema>;
export type CliMethod = z.infer<typeof cliMethodSchema>;
export type CliInstallStatus = z.infer<typeof cliInstallStatusSchema>;
