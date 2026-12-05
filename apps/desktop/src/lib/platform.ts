import type { Platform } from "@/schemas/platform";

/**
 * The OS this window runs on. The entry point sets it once from the native side before
 * the first render, since the title bar depends on it and it never changes while the
 * app runs. That is why it is a plain value and not a TanStack Query cache entry.
 * `other` outside the Tauri shell (a plain browser or a test). The user agent is not
 * used: a web view can report whatever it likes.
 */
let current: Platform = "other";

/** The OS set by {@link setPlatform}. */
export function currentPlatform(): Platform {
  return current;
}

/** Records the OS. Called once at start-up, and by tests. */
export function setPlatform(platform: Platform): void {
  current = platform;
}

/**
 * Whether the window draws its own title bar area. On macOS the Tauri window uses an
 * overlay title bar: the traffic lights sit on top of the app, and the app must leave
 * room for them and offer its own drag regions. Windows and Linux keep the native bar.
 */
export function hasOverlayTitleBar(): boolean {
  return current === "macos";
}

/** Marks the document so the stylesheet can make room for the overlay title bar. */
export function applyTitleBarStyle(): void {
  if (hasOverlayTitleBar()) document.documentElement.dataset.titlebar = "overlay";
}

/** Where deleted files go, as a label ("Move to …") and inside a sentence. */
export interface TrashName {
  label: string;
  inSentence: string;
}

/** "Recycle Bin" on Windows, "Trash" elsewhere. */
export function trashName(): TrashName {
  return current === "windows"
    ? { label: "Recycle Bin", inSentence: "the Recycle Bin" }
    : { label: "Trash", inSentence: "Trash" };
}

/** The search shortcut as this OS writes it: "⌘K" on macOS, "Ctrl+K" elsewhere. */
export function searchShortcutLabel(): string {
  return current === "macos" ? "⌘K" : "Ctrl+K";
}

/** The search shortcut for `aria-keyshortcuts`: "Meta+K" on macOS, "Control+K" elsewhere. */
export function searchShortcutAria(): string {
  return current === "macos" ? "Meta+K" : "Control+K";
}

/**
 * Whether a key press is the search shortcut: Command-K on macOS, Control-K elsewhere.
 * Shift and Option/Alt must be up, so other shortcuts on K stay free.
 */
export function isSearchShortcut(
  event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">,
): boolean {
  if (event.key.toLowerCase() !== "k" || event.altKey || event.shiftKey) return false;
  return current === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
}

/**
 * How to give the app access to a folder the OS blocks. Only macOS asks per folder
 * (privacy controls for Desktop, Documents, Downloads and removable volumes). On other
 * systems a blocked folder is a file-permission problem.
 */
export function grantAccessHint(): string {
  return current === "macos"
    ? "Allow nodh in System Settings › Privacy & Security › Files and Folders."
    : "Check that your user account can read and write this folder.";
}
