import { useState, type ReactNode } from "react";
import { OctagonAlert } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { getUserFacingMessage } from "@/lib/errors";

type ForgetControlProps = {
  /** Visible label on both the trigger and the confirm button, e.g. "Forget Flow". */
  label: string;
  title: string;
  description: ReactNode;
  disabled?: boolean;
  describedBy?: string;
  isPending: boolean;
  onConfirm: () => Promise<unknown>;
  onDone?: () => void;
};

/**
 * Trigger plus confirm dialog for catalog-only removals. Forgetting never touches files,
 * but it drops history the user cannot get back, so it always asks once.
 */
export function ForgetControl({
  label,
  title,
  description,
  disabled,
  describedBy,
  isPending,
  onConfirm,
  onDone,
}: ForgetControlProps) {
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function confirm() {
    setError(null);
    try {
      await onConfirm();
      setOpen(false);
      onDone?.();
    } catch (caught) {
      setError(getUserFacingMessage(caught));
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setError(null);
        setOpen(next);
      }}
    >
      <Button
        type="button"
        variant="secondary"
        disabled={disabled}
        aria-describedby={describedBy}
        onClick={() => setOpen(true)}
      >
        {label}
      </Button>
      <DialogContent aria-describedby="forget-dialog-description">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription id="forget-dialog-description">{description}</DialogDescription>
        </DialogHeader>
        {error ? (
          <p className="backup-run__error" role="alert">
            <OctagonAlert size={15} aria-hidden="true" /> {error}
          </p>
        ) : null}
        <div className="dialog__actions">
          <DialogClose asChild>
            <Button type="button" variant="secondary">
              Cancel
            </Button>
          </DialogClose>
          <Button type="button" variant="danger" disabled={isPending} onClick={confirm}>
            {isPending ? "Forgetting…" : label}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
