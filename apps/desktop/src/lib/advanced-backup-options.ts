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

/** The one `stop_behavior` value that exists today. */
export const STOP_BEHAVIOR_OPTIONS: { value: string; label: string }[] = [
  { value: "after_current_file", label: "After current file" },
];

/** "1 writer" / "4 writers". */
export function formatWriters(count: number) {
  return count === 1 ? "1 writer" : `${count} writers`;
}
