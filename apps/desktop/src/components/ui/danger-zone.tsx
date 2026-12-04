import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

type DangerZoneProps = {
  title?: string;
  description: string;
  action: ReactNode;
  /** One row: the text on the left, the action on the right. For a short page or a modal. */
  inline?: boolean;
};

export function DangerZone({
  title = "Danger zone",
  description,
  action,
  inline = false,
}: DangerZoneProps) {
  return (
    <section
      className={cn("danger-zone", inline && "danger-zone--inline")}
      aria-labelledby="danger-zone-title"
    >
      <div className="danger-zone__text">
        <h2 id="danger-zone-title">{title}</h2>
        <p>{description}</p>
      </div>
      <div>{action}</div>
    </section>
  );
}
