import { Label } from "@radix-ui/react-label";
import type { InputHTMLAttributes, ReactNode } from "react";

import { cn } from "@/lib/utils";

type FormFieldProps = InputHTMLAttributes<HTMLInputElement> & {
  id: string;
  label: string;
  hint?: string;
  error?: string;
  suffix?: ReactNode;
};

export function FormField({ id, label, hint, error, suffix, className, ...props }: FormFieldProps) {
  const describedBy = [hint ? `${id}-hint` : undefined, error ? `${id}-error` : undefined]
    .filter(Boolean)
    .join(" ");

  return (
    <div className="form-field">
      <Label htmlFor={id}>{label}</Label>
      <div className={cn("form-field__control", error && "form-field__control--error")}>
        <input
          {...props}
          id={id}
          className={className}
          aria-describedby={describedBy || undefined}
          aria-invalid={!!error}
        />
        {suffix ? <span className="form-field__suffix">{suffix}</span> : null}
      </div>
      {hint ? (
        <p id={`${id}-hint`} className="form-field__hint">
          {hint}
        </p>
      ) : null}
      {error ? (
        <p id={`${id}-error`} className="form-field__error" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
