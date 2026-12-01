import { describe, expect, it } from "vitest";

import { closeRequestedSchema, lifecycleStateSchema } from "@/schemas/lifecycle";

describe("lifecycle schemas", () => {
  it("accepts a native close request with active operation count", () => {
    expect(closeRequestedSchema.parse({ active_operations: 2 })).toEqual({
      active_operations: 2,
    });
  });

  it("rejects a close request without active operations", () => {
    expect(closeRequestedSchema.safeParse({ active_operations: 0 }).success).toBe(false);
  });

  it("keeps lifecycle state boolean-only", () => {
    expect(lifecycleStateSchema.parse({ active_operations: true, stop_requested: false })).toEqual({
      active_operations: true,
      stop_requested: false,
    });
  });
});
