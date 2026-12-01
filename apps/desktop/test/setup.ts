import "@testing-library/jest-dom/vitest";
import { afterEach, vi } from "vitest";

// Radix Select uses pointer capture and scrolls the chosen item into view. jsdom has
// neither, so the tests stub them.
if (!Element.prototype.hasPointerCapture) {
  Element.prototype.hasPointerCapture = () => false;
  Element.prototype.releasePointerCapture = () => undefined;
}
if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => undefined;
}

afterEach(() => {
  vi.restoreAllMocks();
});
