import { useState } from "react";
import { OctagonAlert } from "lucide-react";

import { useReplaceS3Keys } from "@/app/queries";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { emptyS3Keys, s3KeysInput, s3KeysReady } from "@/features/locations/s3-form";
import { S3KeyFields } from "@/features/locations/s3-key-fields";
import { getUserFacingMessage } from "@/lib/errors";
import type { S3KeySet } from "@/schemas/s3-keys";

function joinNames(names: string[]) {
  return new Intl.ListFormat("en", { type: "conjunction" }).format(names);
}

/**
 * Button plus dialog that gives one set of S3 keys new values. Nothing to do here for keys
 * from environment variables: those win over saved ones, so it renders nothing.
 */
export function ReplaceKeysControl({ keySet }: { keySet: S3KeySet }) {
  const [open, setOpen] = useState(false);
  const [keys, setKeys] = useState(emptyS3Keys);
  const replace = useReplaceS3Keys();
  if (keySet.source === "environment") return null;

  const label = keySet.source === "missing" ? "Add keys" : "Replace keys";
  const names = joinNames(keySet.location_names);
  const readOnly = replace.data?.read_only ?? [];

  const close = () => {
    if (replace.isPending) return;
    setOpen(false);
    setKeys(emptyS3Keys);
    replace.reset();
  };

  const submit = () => {
    const locationId = keySet.location_ids[0];
    if (locationId === undefined) return;
    replace.mutate(
      { location_id: locationId, keys: s3KeysInput(keys) },
      {
        onSuccess: (result) => {
          setKeys(emptyS3Keys);
          // Stays open to say which Locations can no longer take a backup.
          if (result.read_only.length === 0) close();
        },
      },
    );
  };

  return (
    <Dialog open={open} onOpenChange={(next) => (next ? setOpen(true) : close())}>
      <Button type="button" variant="secondary" size="small" onClick={() => setOpen(true)}>
        {label}
      </Button>
      <DialogContent aria-describedby="replace-keys-description" className="location-dialog">
        <DialogHeader>
          <DialogTitle>{label}</DialogTitle>
          <DialogDescription id="replace-keys-description">
            For {names}. nodh tests the new keys first
            {keySet.source === "missing"
              ? "."
              : " and keeps the old ones if a bucket refuses them."}
          </DialogDescription>
        </DialogHeader>
        {replace.isSuccess && readOnly.length > 0 ? (
          <>
            <div className="location-probe-state location-probe-state--error" role="alert">
              <OctagonAlert size={16} aria-hidden="true" />
              <div>
                <strong>The new keys are saved, but they cannot write</strong>
                <p>
                  nodh can read {joinNames(readOnly)} but not write there, so a backup to it will
                  fail. Give the keys write access at your provider.
                </p>
              </div>
            </div>
            <div className="dialog__actions">
              <Button type="button" onClick={close}>
                Done
              </Button>
            </div>
          </>
        ) : (
          <>
            <div className="location-dialog__body">
              <S3KeyFields
                idPrefix="replace"
                value={keys}
                onChange={(value) => {
                  setKeys(value);
                  if (replace.isError) replace.reset();
                }}
              />
              {replace.isError ? (
                <p className="form-field__error" role="alert">
                  {getUserFacingMessage(replace.error)}
                </p>
              ) : null}
            </div>
            <div className="dialog__actions">
              <Button type="button" variant="ghost" onClick={close} disabled={replace.isPending}>
                Cancel
              </Button>
              <Button
                type="button"
                onClick={submit}
                disabled={!s3KeysReady(keys) || replace.isPending}
              >
                {replace.isPending ? "Testing…" : "Test and save"}
              </Button>
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
