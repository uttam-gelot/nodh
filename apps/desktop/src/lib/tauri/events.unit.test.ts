import { describe, expect, it, vi } from "vitest";
import { z } from "zod";

import { listenToEvent } from "@/lib/tauri/events";

const listenMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/event", () => ({
  listen: listenMock,
}));

describe("listenToEvent", () => {
  it("validates payloads before invoking the handler", async () => {
    const handler = vi.fn();
    listenMock.mockImplementationOnce((_name: string, callback: (event: unknown) => void) => {
      callback({ payload: { value: "ready" } });
      return Promise.resolve(vi.fn());
    });

    await listenToEvent("status", z.object({ value: z.string() }), handler);

    expect(handler).toHaveBeenCalledWith({ value: "ready" });
  });

  it("reports invalid payloads without throwing from the event callback", async () => {
    const onError = vi.fn();
    listenMock.mockImplementationOnce((_name: string, callback: (event: unknown) => void) => {
      callback({ payload: { value: 42 } });
      return Promise.resolve(vi.fn());
    });

    await expect(
      listenToEvent("status", z.object({ value: z.string() }), vi.fn(), onError),
    ).resolves.toEqual(expect.any(Function));
    expect(onError).toHaveBeenCalledOnce();
  });
});
