import { describe, expect, it } from "vitest";

import { TauriCommandError, getNativeDetails, getUserFacingMessage } from "@/lib/errors";

describe("error normalizers", () => {
  it("shows safe native catalog messages", () => {
    const error = new TauriCommandError("Command failed: check_changes", {
      code: "catalog",
      message: {
        message: "No permission to read /Users/me/Source.",
        details: "source: permission denied",
      },
    });

    expect(getUserFacingMessage(error)).toBe("No permission to read /Users/me/Source.");
    expect(getNativeDetails(error)).toBe("source: permission denied");
  });

  it("keeps a fallback for native errors without structured messages", () => {
    const error = new TauriCommandError("Command failed: check_changes", new Error("boom"));

    expect(getUserFacingMessage(error)).toBe(
      "nodh could not complete that request. Check the app status and try again.",
    );
    expect(getNativeDetails(error)).toBeUndefined();
  });
});
