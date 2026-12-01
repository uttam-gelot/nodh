import { vi } from "vitest";

import { TauriCommandError } from "@/lib/errors";

/**
 * Stand-ins for TanStack Query results, for tests that mock `@/app/queries`.
 *
 * Each page test mocks only the hooks it renders. These factories keep the shape of
 * those mocks in one place, so a new field on a result changes one file, not every test.
 */
export function queryResult<T>(data: T, overrides: Record<string, unknown> = {}) {
  return {
    data,
    error: null,
    isPending: false,
    isSuccess: true,
    isError: false,
    isFetching: false,
    refetch: vi.fn(),
    ...overrides,
  };
}

/** A rejection shaped like one from the native side, carrying the sentence the UI shows. */
export function nativeError(message: string) {
  return new TauriCommandError("Native command failed", { code: "catalog", message });
}

/** A name check that has answered and found no problem. */
export function nameCheckOk() {
  return queryResult(undefined);
}

/** A name check that has answered with the reason the name can't be used. */
export function nameCheckFailed(message: string) {
  return queryResult(undefined, {
    isSuccess: false,
    isError: true,
    error: nativeError(message),
  });
}

export function mutationResult(overrides: Record<string, unknown> = {}) {
  return {
    data: undefined,
    error: null,
    isPending: false,
    isError: false,
    mutate: vi.fn(),
    mutateAsync: vi.fn(),
    reset: vi.fn(),
    ...overrides,
  };
}
