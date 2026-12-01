import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";

import type * as Api from "@/app/api";
import { useNameCheck } from "@/app/queries";
import { nativeError } from "../../test/fixtures/query-results";

const checkLocationName = vi.hoisted(() => vi.fn());

vi.mock("@/app/api", async (importOriginal) => ({
  ...(await importOriginal<typeof Api>()),
  checkLocationName,
}));

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient();
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

describe("useNameCheck", () => {
  // The native check resolves with no value. A query that resolves to undefined is an
  // error in TanStack Query, which would report every free name as a failure.
  it("reports a free name as passed", async () => {
    checkLocationName.mockResolvedValue(undefined);
    const { result } = renderHook(() => useNameCheck("location", "Photos"), { wrapper });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.isError).toBe(false);
  });

  it("reports a taken name with the native reason", async () => {
    checkLocationName.mockRejectedValue(
      nativeError('Another Location is already called "Photos".'),
    );
    const { result } = renderHook(() => useNameCheck("location", "Photos"), { wrapper });

    await waitFor(() => expect(result.current.isError).toBe(true));
  });

  it("does not check an empty name", () => {
    const { result } = renderHook(() => useNameCheck("location", ""), { wrapper });

    expect(result.current.fetchStatus).toBe("idle");
    expect(checkLocationName).not.toHaveBeenCalledWith(expect.objectContaining({ name: "" }));
  });
});
