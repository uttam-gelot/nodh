import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";
import type { ComponentPropsWithoutRef } from "react";

import { cn } from "@/lib/utils";

export const Menu = DropdownMenuPrimitive.Root;
export const MenuTrigger = DropdownMenuPrimitive.Trigger;
export const MenuItem = DropdownMenuPrimitive.Item;
export const MenuCheckboxItem = DropdownMenuPrimitive.CheckboxItem;
export const MenuRadioItem = DropdownMenuPrimitive.RadioItem;
export const MenuItemIndicator = DropdownMenuPrimitive.ItemIndicator;

export function MenuContent({
  className,
  ...props
}: ComponentPropsWithoutRef<typeof DropdownMenuPrimitive.Content>) {
  return (
    <DropdownMenuPrimitive.Portal>
      <DropdownMenuPrimitive.Content {...props} className={cn("menu__content", className)} />
    </DropdownMenuPrimitive.Portal>
  );
}
