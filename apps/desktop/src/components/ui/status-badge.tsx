import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

export type StatusTone = "safe" | "needs-backup" | "missing" | "failed" | "running" | "neutral";

type StatusBadgeProps = {
  tone: StatusTone;
  children: ReactNode;
  className?: string;
};

export function StatusBadge({ tone, children, className }: StatusBadgeProps) {
  return (
    <span className={cn("status-badge", `status-badge--${tone}`, className)}>
      <span>{children}</span>
    </span>
  );
}
