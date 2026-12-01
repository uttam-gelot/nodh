import type { ReactNode } from "react";

import { Tooltip } from "@/components/ui/tooltip";

type DisabledHintProps = {
  /** Id for the control's `aria-describedby`, so screen readers hear the reason. */
  id: string;
  /** Why the control is off. Without one, the control renders as it is. */
  reason: string | undefined;
  /** The control the reason belongs to. */
  children: ReactNode;
};

/**
 * Explains why a control is disabled. The reason shows on hover or keyboard focus, so
 * it does not push the layout around. A disabled button takes no focus or pointer
 * events, so a focusable wrapper carries the tooltip for it.
 */
export function DisabledHint({ id, reason, children }: DisabledHintProps) {
  if (!reason) return <>{children}</>;

  return (
    <>
      <Tooltip content={reason}>
        <span className="disabled-hint" tabIndex={0}>
          {children}
        </span>
      </Tooltip>
      <span id={id} className="sr-only">
        {reason}
      </span>
    </>
  );
}
