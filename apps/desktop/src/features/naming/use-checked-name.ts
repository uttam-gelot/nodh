import { useNameCheck } from "@/app/queries";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { getUserFacingMessage } from "@/lib/errors";

/**
 * Checks a Location or Flow name while the user types it, with the same rules the
 * save uses. The error appears under the name field, so a taken or invalid name is
 * not reported later as a failure of some other part of the form.
 *
 * `checking` stays true until the check for the current text has answered, so a save
 * button can wait for it instead of racing it.
 */
export function useCheckedName(kind: "location" | "flow", name: string, exceptId?: number) {
  const trimmed = name.trim();
  const debounced = useDebouncedValue(trimmed);
  const check = useNameCheck(kind, debounced, exceptId);
  const settled = debounced === trimmed && !check.isFetching;

  return {
    error: settled && check.isError ? getUserFacingMessage(check.error) : undefined,
    checking: trimmed.length > 0 && !settled,
  };
}
