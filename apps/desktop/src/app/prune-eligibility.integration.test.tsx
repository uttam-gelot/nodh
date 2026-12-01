import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";

import type * as Api from "@/app/api";
import { describe, expect, it, vi } from "vitest";

import { usePruneEligibility } from "@/app/queries";
import type { FlowSummary } from "@/schemas/app-bootstrap";

const api = vi.hoisted(() => ({
  getPruneDaysSettings: vi.fn(),
  previewPrune: vi.fn(),
}));

vi.mock("@/app/api", async (importOriginal) => ({
  ...(await importOriginal<typeof Api>()),
  getPruneDaysSettings: api.getPruneDaysSettings,
  previewPrune: api.previewPrune,
}));

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

function settings(effective: number | null) {
  return {
    flow_override: null,
    location_override: null,
    global_value: effective,
    effective,
    effective_source: effective === null ? "none" : "global",
  };
}

function preview(flowId: number, days: number, count: number) {
  return {
    flow_id: flowId,
    flow_name: `Flow ${flowId}`,
    older_than_days: days,
    candidate_count: count,
    bytes_recoverable: 1024,
    candidates: [],
    truncated: false,
    warnings: [],
  };
}

describe("usePruneEligibility", () => {
  it("previews each Flow at its effective retention, defaulting to 30 days when unset", async () => {
    api.getPruneDaysSettings.mockImplementation((flowId: number) =>
      Promise.resolve(settings(flowId === 1 ? 90 : null)),
    );
    api.previewPrune.mockImplementation((flowId: number, days: number) =>
      Promise.resolve(preview(flowId, days, flowId === 1 ? 4 : 0)),
    );
    const flows = [{ id: 1 }, { id: 2 }] as FlowSummary[];

    const { result } = renderHook(() => usePruneEligibility(flows), { wrapper });

    await waitFor(() => expect(result.current).toHaveLength(1));
    expect(api.previewPrune).toHaveBeenCalledWith(1, 90);
    expect(api.previewPrune).toHaveBeenCalledWith(2, 30);
    expect(api.previewPrune).not.toHaveBeenCalledWith(1, 30);
    expect(result.current[0]?.olderThanDays).toBe(90);
  });
});
