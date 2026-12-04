import { currentPlatform } from "@/lib/platform";

/** The four canonical `files_cache` values, in display order. */
export const FILES_CACHE_OPTIONS: { value: string; label: string }[] = [
  { value: "ctime,inode,size", label: "Time, file ID and size" },
  { value: "mtime,size", label: "Edit time and size" },
  { value: "size", label: "Size only" },
  { value: "disabled", label: "Off: read every file" },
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
 * What the `durability` choice does and what each side costs. The user picks a risk
 * here, so the text names it.
 */
export const DURABILITY_HINT =
  "Safe: a file counts as backed up only when it is fully on the drive. Use it for a " +
  "drive you may unplug. Fast: quicker with many small files, but a power cut or an " +
  "unplugged drive can leave broken copies. The next backup copies them again.";

/** The label of the `writers` setting. */
export const WRITERS_LABEL = "Files copied at once";

/** What `writers` changes, and when to move it. */
export const WRITERS_HINT =
  "More files at once makes a backup to an SSD faster. Fewer is better for a hard " +
  "drive, which slows down when it jumps between files.";

/** What the engine does when no scope sets `writers`. */
export const WRITERS_DEFAULT_TEXT = "Default: 12 on an SSD, 3 on a hard drive.";

/** A choice-type advanced backup setting, as every settings page shows it. */
export interface AdvancedChoice {
  key: "files_cache" | "ignore_inode" | "clone_files" | "durability";
  label: string;
  options: { value: string; label: string }[];
  /** What the engine does when no scope sets a value. */
  defaultText: string;
  hint: string;
}

/**
 * The four choice-type advanced settings. The labels say what each one does, not the
 * engine's name for it, because a user who has never read the code picks from them.
 */
const ADVANCED_CHOICES: AdvancedChoice[] = [
  {
    key: "files_cache",
    label: "How changes are found",
    options: FILES_CACHE_OPTIONS,
    defaultText: "Default: time, file ID and size.",
    hint:
      "nodh skips a file that matches its last backup on these, so a backup with few " +
      "changes ends fast. Off reads every file again, for a drive whose dates you do not trust.",
  },
  {
    key: "ignore_inode",
    label: "Ignore file ID changes",
    options: BOOLEAN_OPTIONS,
    defaultText: "Default: off.",
    hint:
      "Turn on for a network drive that gives files a new ID each time it mounts. If it " +
      "is off there, nodh copies every file again on each backup.",
  },
  {
    key: "clone_files",
    label: "Instant copies",
    options: BOOLEAN_OPTIONS,
    defaultText: "Default: on.",
    hint:
      "When the source and the backup are on the same drive and it supports clones, such " +
      "as APFS, a copy is done at once and uses no extra space.",
  },
  {
    key: "durability",
    label: "Durability",
    options: DURABILITY_OPTIONS,
    defaultText: "Default: Safe.",
    hint: DURABILITY_HINT,
  },
];

/**
 * The choice-type advanced settings this OS can use. Windows has no `durability`
 * choice: the engine always writes there as Safe, so the row would offer nothing.
 */
export function advancedChoices(): AdvancedChoice[] {
  return currentPlatform() === "windows"
    ? ADVANCED_CHOICES.filter((choice) => choice.key !== "durability")
    : ADVANCED_CHOICES;
}

/** "1 at once" / "4 at once". */
export function formatWriters(count: number) {
  return `${count} at once`;
}
