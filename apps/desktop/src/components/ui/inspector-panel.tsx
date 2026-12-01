import { X } from "lucide-react";
import type { ReactNode } from "react";

import { IconButton } from "@/components/ui/icon-button";

type InspectorPanelProps = {
  title: string;
  description?: string;
  onClose?: () => void;
  /** Header buttons placed before Close, such as Edit. */
  actions?: ReactNode;
  children: ReactNode;
};

export function InspectorPanel({
  title,
  description,
  onClose,
  actions,
  children,
}: InspectorPanelProps) {
  return (
    <section className="inspector-panel" aria-label={title}>
      <header className="inspector-panel__header">
        <div>
          <h2>{title}</h2>
          {description ? <p>{description}</p> : null}
        </div>
        <div className="inspector-panel__actions">
          {actions}
          {onClose ? (
            <IconButton label="Close details" type="button" onClick={onClose}>
              <X size={16} aria-hidden="true" />
            </IconButton>
          ) : null}
        </div>
      </header>
      <div className="inspector-panel__body">{children}</div>
    </section>
  );
}
