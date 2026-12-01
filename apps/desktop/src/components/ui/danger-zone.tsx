import type { ReactNode } from "react";

type DangerZoneProps = {
  title?: string;
  description: string;
  action: ReactNode;
};

export function DangerZone({ title = "Danger zone", description, action }: DangerZoneProps) {
  return (
    <section className="danger-zone" aria-labelledby="danger-zone-title">
      <h2 id="danger-zone-title">{title}</h2>
      <p>{description}</p>
      <div>{action}</div>
    </section>
  );
}
