import { invokeCommand } from "@/lib/tauri/command";
import { platformSchema, type Platform } from "@/schemas/platform";

/**
 * The OS this window runs on, read once from the native side before the first render.
 * `other` until then, and outside the Tauri shell (a plain browser or a test).
 * The user agent is not used: a web view can report whatever it likes.
 */
let current: Platform = "other";

/** Asks the native side for the OS. Keeps `other` if it cannot answer. */
export async function loadPlatform(): Promise<Platform> {
  if (!("__TAURI_INTERNALS__" in window)) return current;
  try {
    current = await invokeCommand("get_platform", platformSchema);
  } catch {
    // invokeCommand has logged the failure. The app still works with neutral wording.
  }
  return current;
}

/** The OS read by {@link loadPlatform}. */
export function currentPlatform(): Platform {
  return current;
}

/** Test hook: sets the OS without the native side. */
export function setPlatformForTest(platform: Platform): void {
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
