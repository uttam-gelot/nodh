import { describe, expect, it } from "vitest";

import { cliInstallStatusSchema } from "@/schemas/cli-install";

describe("cliInstallStatusSchema", () => {
  it("accepts a native status", () => {
    const status = {
      state: "installed",
      method: "symlink",
      link_path: "/Users/me/.local/bin/nodh",
      bin_dir: "/Users/me/.local/bin",
    };
    expect(cliInstallStatusSchema.parse(status)).toEqual(status);
  });

  it("rejects an unknown state", () => {
    expect(
      cliInstallStatusSchema.safeParse({ state: "linked", link_path: "/x/nodh", bin_dir: "/x" })
        .success,
    ).toBe(false);
  });

  it("rejects a status without a link path", () => {
    expect(
      cliInstallStatusSchema.safeParse({ state: "installed", link_path: "", bin_dir: "" }).success,
    ).toBe(false);
  });
});
