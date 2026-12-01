import { describe, expect, it } from "vitest";

import { appBootstrapSchema } from "@/schemas/app-bootstrap";

describe("appBootstrapSchema", () => {
  it("accepts a valid native bootstrap payload", () => {
    expect(
      appBootstrapSchema.parse({
        app_version: "0.1.0",
        backend_ready: true,
        catalog: {
          status: "ready",
          message: "Your backup catalog is ready.",
          details: null,
        },
      }),
    ).toEqual({
      app_version: "0.1.0",
      backend_ready: true,
      catalog: {
        status: "ready",
        message: "Your backup catalog is ready.",
        details: null,
      },
    });
  });

  it("rejects a malformed native bootstrap payload", () => {
    expect(() => appBootstrapSchema.parse({ app_version: "", backend_ready: "yes" })).toThrow();
  });
});
