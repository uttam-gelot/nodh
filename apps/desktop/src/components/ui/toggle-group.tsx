import * as ToggleGroupPrimitive from "@radix-ui/react-toggle-group";
import type { ComponentPropsWithoutRef } from "react";

import { cn } from "@/lib/utils";

type SegmentedControlProps = Omit<
  ComponentPropsWithoutRef<typeof ToggleGroupPrimitive.Root>,
  "type" | "value" | "defaultValue" | "onValueChange"
> & {
  value: string;
  onValueChange: (value: string) => void;
};

/**
 * One choice out of a few, shown side by side. Arrow keys move between items.
 *
 * Radix lets a single toggle group be cleared by pressing the active item again. A
 * setting always has a value, so that empty change is ignored here.
 */
export function SegmentedControl({
  className,
  value,
  onValueChange,
  ...props
}: SegmentedControlProps) {
  return (
    <ToggleGroupPrimitive.Root
      {...props}
      type="single"
      value={value}
      onValueChange={(next) => {
        if (next) onValueChange(next);
      }}
      className={cn("segmented", className)}
    />
  );
}

export function SegmentedControlItem({
  className,
  ...props
}: ComponentPropsWithoutRef<typeof ToggleGroupPrimitive.Item>) {
  return <ToggleGroupPrimitive.Item {...props} className={cn("segmented__item", className)} />;
}

type ToggleChipsProps = Omit<
  ComponentPropsWithoutRef<typeof ToggleGroupPrimitive.Root>,
  "type" | "value" | "defaultValue" | "onValueChange"
> & {
  value: string[];
  onValueChange: (value: string[]) => void;
};

/**
 * Several choices out of a few, shown side by side, such as weekdays. Unlike
 * {@link SegmentedControl}, any number of items can be on, none included.
 */
export function ToggleChips({ className, ...props }: ToggleChipsProps) {
  return (
    <ToggleGroupPrimitive.Root {...props} type="multiple" className={cn("chips", className)} />
  );
}

/** One item of {@link ToggleChips}. Pressed items fill with the primary color. */
export function ToggleChip({
  className,
  ...props
}: ComponentPropsWithoutRef<typeof ToggleGroupPrimitive.Item>) {
  return <ToggleGroupPrimitive.Item {...props} className={cn("chips__item", className)} />;
}
