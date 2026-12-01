import { useEffect, useState } from "react";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { useConfirmClose, useLifecycleState } from "@/app/queries";
import { closeRequestedSchema } from "@/schemas/lifecycle";
import { listenToEvent } from "@/lib/tauri/events";

export function LifecycleController() {
  useLifecycleState();
  const confirmClose = useConfirmClose();
  const [activeOperations, setActiveOperations] = useState(0);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    void listenToEvent("lifecycle-close-requested", closeRequestedSchema, (payload) => {
      setActiveOperations(payload.active_operations);
      setOpen(true);
    }).then((cleanup) => {
      if (cancelled) cleanup();
      else unlisten = cleanup;
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const allowClose = () => {
    void confirmClose.mutateAsync().then(() => setOpen(false));
  };

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent aria-describedby="close-running-description">
        <DialogHeader>
          <DialogTitle>Backup still running</DialogTitle>
          <DialogDescription id="close-running-description">
            {activeOperations === 1
              ? "One backup is still running. Closing now could leave it incomplete."
              : `${activeOperations} backups are still running. Closing now could leave them incomplete.`}
          </DialogDescription>
        </DialogHeader>
        <div className="dialog__actions">
          <Button type="button" variant="secondary" onClick={() => setOpen(false)}>
            Keep working
          </Button>
          <Button
            type="button"
            variant="primary"
            onClick={allowClose}
            disabled={confirmClose.isPending}
          >
            {confirmClose.isPending ? "Closing…" : "Stop and close"}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
