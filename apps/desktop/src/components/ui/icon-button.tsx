import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";

import { cn } from "@/lib/utils";

type IconButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label" | "children"> & {
  /** The accessible name. An icon-only button has no visible text to name it. */
  label: string;
  children?: ReactNode;
};

/** A square icon-only button. Forwards its ref so it can be a Radix trigger. */
export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton(
  { label, children, className, ...props },
  ref,
) {
  return (
    <button
      {...props}
      ref={ref}
      aria-label={label}
      title={props.title ?? label}
      className={cn("icon-button", className)}
    >
      {children}
    </button>
  );
});
