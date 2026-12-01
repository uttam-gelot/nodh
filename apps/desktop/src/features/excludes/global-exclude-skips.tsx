import { Link } from "react-router-dom";

import type { SkipScope } from "@/app/api";
import {
  useGlobalExcludes,
  useSetSkippedGlobalExcludes,
  useSkippedGlobalExcludes,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { getUserFacingMessage } from "@/lib/errors";

type GlobalExcludeSkipsProps = {
  /** The Location or Flow whose skip list this edits. */
  target: SkipScope;
  /** For a Flow: its source Location, whose skips also apply and are shown read-only. */
  source?: { id: number; name: string };
};

/**
 * Lists every global exclude pattern and lets one Location or Flow skip it. A Flow
 * drops a global pattern if the Flow or its source Location skips it.
 */
export function GlobalExcludeSkips({ target, source }: GlobalExcludeSkipsProps) {
  const global = useGlobalExcludes();
  const own = useSkippedGlobalExcludes(target);
  const inherited = useSkippedGlobalExcludes(source ? { scope: "location", id: source.id } : null);
  const save = useSetSkippedGlobalExcludes();

  const error = global.error ?? own.error ?? inherited.error ?? save.error;
  const patterns = global.data ?? [];
  const skipped = own.data ?? [];
  const skippedBySource = inherited.data ?? [];

  const toggle = (pattern: string) => {
    // Keep only patterns still in the global list, so removed rules do not linger.
    const next = skipped.includes(pattern)
      ? skipped.filter((item) => item !== pattern)
      : [...skipped, pattern];
    save.mutate({ ...target, patterns: next.filter((item) => patterns.includes(item)) });
  };

  if (global.isPending || own.isPending) {
    return <p className="pattern-list__note">Loading global rules…</p>;
  }

  return (
    <div className="global-skips">
      {patterns.length === 0 ? (
        <p className="pattern-list__note">
          No global rules. Add them in <Link to="/settings">Settings</Link>, on the Exclusions tab.
        </p>
      ) : (
        <ul aria-label="Global exclude rules">
          {patterns.map((pattern) => {
            const bySource = skippedBySource.includes(pattern);
            const here = skipped.includes(pattern);
            return (
              <li
                key={pattern}
                className={here || bySource ? "global-skips__item--off" : undefined}
              >
                <code>{pattern}</code>
                <span className="global-skips__state">
                  {bySource ? `Skipped by ${source?.name}` : here ? "Skipped here" : "Applies"}
                </span>
                {bySource ? null : (
                  <Button
                    type="button"
                    variant="secondary"
                    size="small"
                    disabled={save.isPending}
                    onClick={() => toggle(pattern)}
                  >
                    {here ? "Apply" : "Skip"}
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {error ? (
        <p className="form-field__error" role="alert">
          {getUserFacingMessage(error)}
        </p>
      ) : null}
    </div>
  );
}
