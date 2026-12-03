import { afterEach, describe, expect, it } from "vitest";

import { hasOverlayTitleBar, setPlatformForTest, trashName } from "@/lib/platform";

afterEach(() => setPlatformForTest("other"));

describe("platform", () => {
  it("names the Recycle Bin on Windows", () => {
    setPlatformForTest("windows");
    expect(trashName()).toEqual({ label: "Recycle Bin", inSentence: "the Recycle Bin" });
  });

  it("names the Trash elsewhere", () => {
    setPlatformForTest("macos");
    expect(trashName()).toEqual({ label: "Trash", inSentence: "Trash" });
  });

  it("draws the overlay title bar only on macOS", () => {
    setPlatformForTest("windows");
    expect(hasOverlayTitleBar()).toBe(false);
    setPlatformForTest("macos");
    expect(hasOverlayTitleBar()).toBe(true);
  });

  it("stays neutral outside the native shell", () => {
    expect(hasOverlayTitleBar()).toBe(false);
    expect(trashName().label).toBe("Trash");
  });
});
