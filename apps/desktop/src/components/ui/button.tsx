import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import { forwardRef, type ButtonHTMLAttributes } from "react";

import { cn } from "@/lib/utils";

/**
 * Button roles. Pick by what the action does, not by how loud it should look:
 *
 * - `primary`: the one main action of a page, dialog or form (Save, Back Up Now).
 *   At most one per view.
 * - `secondary`: every other real action (Change, Edit).
 * - `accent`: a check that the main action waits for, or that brings a status up to date
 *   (Test connection, Check Again). In the brand color, quieter than `primary`.
 * - `ghost`: dismissive or low-stakes actions next to a stronger one (Cancel, Reset,
 *   Close). Never the only action in a row, because it has no border to find it by.
 * - `danger`: an action that removes something the user can't get back. Only inside a
 *   confirm dialog or a Danger zone.
 *
 * Use `size="small"` inside dense rows such as settings and inspectors.
 */
const buttonVariants = cva("button", {
  variants: {
    variant: {
      primary: "button--primary",
      secondary: "button--secondary",
      accent: "button--accent",
      ghost: "button--ghost",
      danger: "button--danger",
    },
    size: {
      default: "button--default",
      small: "button--small",
    },
  },
  defaultVariants: {
    variant: "primary",
    size: "default",
  },
});

export type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> &
  VariantProps<typeof buttonVariants> & {
    asChild?: boolean;
  };

/** Forwards its ref so Radix triggers (`asChild`) can return focus to it on close. */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { className, variant, size, asChild = false, ...props },
  ref,
) {
  const Comp = asChild ? Slot : "button";
  return <Comp ref={ref} className={cn(buttonVariants({ variant, size, className }))} {...props} />;
});
