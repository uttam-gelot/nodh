import { X } from "lucide-react";
import type { ReactNode } from "react";

import { IconButton } from "@/components/ui/icon-button";
import { Sheet, SheetContent, SheetDescription, SheetTitle } from "@/components/ui/sheet";

type FilterDrawerProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title?: string;
  description?: string;
  children: ReactNode;
  footer?: ReactNode;
};

export function FilterDrawer({
  open,
  onOpenChange,
  title = "Filters",
  description = "Refine the results shown in this workspace.",
  children,
  footer,
}: FilterDrawerProps) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent aria-describedby="filter-drawer-description">
        <div className="filter-drawer__header">
          <div>
            <SheetTitle>{title}</SheetTitle>
            <SheetDescription id="filter-drawer-description">{description}</SheetDescription>
          </div>
          <IconButton label="Close filters" type="button" onClick={() => onOpenChange(false)}>
            <X size={16} aria-hidden="true" />
          </IconButton>
        </div>
        <div className="filter-drawer__body">{children}</div>
        {footer ? <div className="filter-drawer__footer">{footer}</div> : null}
      </SheetContent>
    </Sheet>
  );
}
