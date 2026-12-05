import { afterEach, describe, expect, it } from "vitest";

import { getFlowStatus } from "@/features/flows/flow-status";
import { setPlatform } from "@/lib/platform";

import { makeFlow, makeLocation } from "../../../test/fixtures/flows";

describe("getFlowStatus", () => {
  afterEach(() => setPlatform("other"));

  it("tells the user to grant access when macOS blocks the source", () => {
    setPlatform("macos");
    const flow = makeFlow({
      source: makeLocation({ name: "Documents", reachability: "needs_access" }),
    });

    const status = getFlowStatus(flow);

    expect(status.label).toBe("Needs access");
    expect(status.reason).toBe(
      "nodh cannot open source Documents. Allow nodh in System Settings › Privacy & Security › Files and Folders.",
    );
  });

  it("names file permissions outside macOS", () => {
    setPlatform("linux");
    const flow = makeFlow({
      destination: makeLocation({ name: "Archive", reachability: "needs_access" }),
    });

    expect(getFlowStatus(flow).reason).toBe(
      "nodh cannot open destination Archive. Check that your user account can read and write this folder.",
    );
  });
});
