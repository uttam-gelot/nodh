/** The four canonical `files_cache` values, in display order. */
export const FILES_CACHE_OPTIONS: { value: string; label: string }[] = [
  { value: "ctime,inode,size", label: "ctime, inode, size" },
  { value: "mtime,size", label: "mtime, size" },
  { value: "size", label: "size only" },
  { value: "disabled", label: "disabled" },
];

/** The two values a boolean advanced backup flag (`ignore_inode`/`clone_files`) accepts. */
export const BOOLEAN_OPTIONS: { value: string; label: string }[] = [
  { value: "true", label: "On" },
  { value: "false", label: "Off" },
];

/** The two `durability` values. */
export const DURABILITY_OPTIONS: { value: string; label: string }[] = [
  { value: "safe", label: "Safe" },
  { value: "fast", label: "Fast" },
];

/**
 * What the `durability` choice does, shown under it wherever it can be set. The user
 * picks a risk here, so the text names it plainly.
 */
export const DURABILITY_HINT =
  "Safe waits until each file is on the drive before it gets its final name. Fast skips " +
  "that wait and writes the whole drive once per batch, which is faster with many small " +
  "files. Either way the catalog lists only files that are on the drive. With Fast, a " +
  "power cut or an unplugged drive during a backup can leave files at the destination " +
  "that look complete but are empty or cut short. The next backup copies them again " +
  "from the source, and Verify reports them. Not available on Windows.";

/** The one `stop_behavior` value that exists today. */
export const STOP_BEHAVIOR_OPTIONS: { value: string; label: string }[] = [
  { value: "after_current_file", label: "After current file" },
];

/** "1 writer" / "4 writers". */
export function formatWriters(count: number) {
  return count === 1 ? "1 writer" : `${count} writers`;
}
