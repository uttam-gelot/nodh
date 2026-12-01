/**
 * Whether the window draws its own title bar area. On macOS the Tauri window uses an
 * overlay title bar: the traffic lights sit on top of the app, and the app must leave
 * room for them and offer its own drag regions. Other platforms keep the native bar.
 */
export function hasOverlayTitleBar(): boolean {
  return "__TAURI_INTERNALS__" in window && /Mac/.test(navigator.userAgent);
}

/** Marks the document so the stylesheet can make room for the overlay title bar. */
export function applyTitleBarStyle(): void {
  if (hasOverlayTitleBar()) document.documentElement.dataset.titlebar = "overlay";
}
