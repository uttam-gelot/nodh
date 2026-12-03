import { afterEach, describe, expect, it } from "vitest";

import { hasOverlayTitleBar, setPlatform, trashName } from "@/lib/platform";

afterEach(() => setPlatform("other"));

describe("platform", () => {
  it("names the Recycle Bin on Windows", () => {
    setPlatform("windows");
    expect(trashName()).toEqual({ label: "Recycle Bin", inSentence: "the Recycle Bin" });
  });

  it("names the Trash elsewhere", () => {
    setPlatform("macos");
    expect(trashName()).toEqual({ label: "Trash", inSentence: "Trash" });
  });

  it("draws the overlay title bar only on macOS", () => {
    setPlatform("windows");
    expect(hasOverlayTitleBar()).toBe(false);
    setPlatform("macos");
    expect(hasOverlayTitleBar()).toBe(true);
  });

  it("stays neutral outside the native shell", () => {
    expect(hasOverlayTitleBar()).toBe(false);
    expect(trashName().label).toBe("Trash");
  });
});
