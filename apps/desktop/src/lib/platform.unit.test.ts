import { afterEach, describe, expect, it } from "vitest";

import {
  hasOverlayTitleBar,
  isSearchShortcut,
  searchShortcutLabel,
  setPlatform,
  trashName,
} from "@/lib/platform";

const press = (overrides: Partial<KeyboardEvent>) => ({
  key: "k",
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...overrides,
});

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

  it("uses Command-K on macOS and Ctrl+K elsewhere", () => {
    setPlatform("macos");
    expect(searchShortcutLabel()).toBe("⌘K");
    expect(isSearchShortcut(press({ metaKey: true }))).toBe(true);
    expect(isSearchShortcut(press({ ctrlKey: true }))).toBe(false);
    setPlatform("windows");
    expect(searchShortcutLabel()).toBe("Ctrl+K");
    expect(isSearchShortcut(press({ ctrlKey: true, key: "K" }))).toBe(true);
    expect(isSearchShortcut(press({ metaKey: true }))).toBe(false);
  });

  it("leaves Shift and Alt combinations on K alone", () => {
    setPlatform("macos");
    expect(isSearchShortcut(press({ metaKey: true, shiftKey: true }))).toBe(false);
    expect(isSearchShortcut(press({ metaKey: true, altKey: true }))).toBe(false);
    expect(isSearchShortcut(press({ metaKey: true, key: "j" }))).toBe(false);
  });
});
