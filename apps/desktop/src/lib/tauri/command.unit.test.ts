import { describe, expect, it, vi } from "vitest";
import { z } from "zod";

import { TauriCommandError, ValidationError } from "@/lib/errors";
import { logger } from "@/lib/logger";
import { invokeCommand } from "@/lib/tauri/command";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

describe("invokeCommand", () => {
  it("returns a validated payload", async () => {
    invokeMock.mockResolvedValueOnce({ value: "ready" });

    await expect(invokeCommand("ping", z.object({ value: z.string() }))).resolves.toEqual({
      value: "ready",
    });
  });

  it("wraps a rejected IPC call", async () => {
    invokeMock.mockRejectedValueOnce(new Error("native failure"));

    await expect(invokeCommand("ping", z.object({ value: z.string() }))).rejects.toBeInstanceOf(
      TauriCommandError,
    );
  });

  it("keeps native catalog messages available to the UI", async () => {
    invokeMock.mockRejectedValueOnce({
      code: "catalog",
      message: {
        message: "No permission to read /Users/me/Source.",
        details: "source: permission denied",
      },
    });

    await expect(invokeCommand("ping", z.object({ value: z.string() }))).rejects.toMatchObject({
      cause: {
        code: "catalog",
        message: {
          message: "No permission to read /Users/me/Source.",
          details: "source: permission denied",
        },
      },
    });
  });

  it("logs native details instead of handing them to the UI", async () => {
    const warn = vi.spyOn(logger, "warn").mockImplementation(() => undefined);
    invokeMock.mockRejectedValueOnce({
      code: "catalog",
      message: { message: "No permission.", details: "source: permission denied" },
    });

    await expect(invokeCommand("ping", z.object({}))).rejects.toBeInstanceOf(TauriCommandError);
    expect(warn).toHaveBeenCalledWith("Native command failed", {
      command: "ping",
      details: "source: permission denied",
    });
    warn.mockRestore();
  });

  it("rejects an invalid IPC payload", async () => {
    invokeMock.mockResolvedValueOnce({ value: 42 });

    await expect(invokeCommand("ping", z.object({ value: z.string() }))).rejects.toBeInstanceOf(
      ValidationError,
    );
  });
});
