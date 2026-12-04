import { describe, expect, it } from "vitest";

import { entryErrorText } from "@/features/files/entry-error";

describe("entryErrorText", () => {
  it("turns a known engine reason into a sentence", () => {
    expect(entryErrorText("verify: missing at destination")).toBe(
      "The backup copy is missing from the backup drive.",
    );
    expect(entryErrorText("delete-source: destination content hash mismatch")).toBe(
      "The backup copy does not match the original.",
    );
  });

  it("drops the step prefix from an unknown reason", () => {
    expect(entryErrorText("copy: permission denied")).toBe("Permission denied");
  });

  it("keeps text that has no step prefix", () => {
    expect(entryErrorText("Disk full")).toBe("Disk full");
  });
});
