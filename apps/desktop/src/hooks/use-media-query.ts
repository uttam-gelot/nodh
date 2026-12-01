import { useSyncExternalStore } from "react";

/**
 * Whether a CSS media query matches now, updated live as the window resizes.
 *
 * Returns false where `matchMedia` is missing (the jsdom test environment), so the
 * wide layout is the default.
 */
export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (onChange) => {
      if (typeof window.matchMedia !== "function") return () => undefined;
      const media = window.matchMedia(query);
      media.addEventListener("change", onChange);
      return () => media.removeEventListener("change", onChange);
    },
    () => typeof window.matchMedia === "function" && window.matchMedia(query).matches,
  );
}
