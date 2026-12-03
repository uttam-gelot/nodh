import { describe, expect, it } from "vitest";

import { platformSchema } from "@/schemas/platform";

describe("platformSchema", () => {
  it("keeps a known OS", () => {
    expect(platformSchema.parse("windows")).toBe("windows");
    expect(platformSchema.parse("macos")).toBe("macos");
  });

  it("reads an unknown OS as other", () => {
    expect(platformSchema.parse("freebsd")).toBe("other");
  });

  it("reads a malformed value as other", () => {
    expect(platformSchema.parse(3)).toBe("other");
  });
});
