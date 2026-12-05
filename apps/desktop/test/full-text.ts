import type { MatcherFunction } from "@testing-library/react";

/**
 * Matches the innermost element whose whole text is `text`, even when the text is split
 * across child elements, as `PathText` splits a path into its head and last part.
 */
export function byFullText(text: string): MatcherFunction {
  return (_content, element) =>
    element?.textContent === text &&
    Array.from(element.children).every((child) => child.textContent !== text);
}
