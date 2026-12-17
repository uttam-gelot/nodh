import { Link } from "react-router-dom";

import { useS3Keys } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { SkeletonList } from "@/components/ui/skeleton";
import { ReplaceKeysControl } from "@/features/locations/replace-keys-control";
import { getUserFacingMessage } from "@/lib/errors";
import type { S3KeySet } from "@/schemas/s3-keys";

function sourceText(keySet: S3KeySet) {
  switch (keySet.source) {
    case "file":
      return "Saved on this computer.";
    case "environment":
      return `From the environment variables ${keySet.prefix}_*. Change them where you set them.`;
    case "missing":
      return "nodh cannot open the bucket until you add them.";
    case "unusable":
      return keySet.problem ?? "nodh cannot read these keys.";
  }
}

/** Every set of S3 keys in use, the Locations that share it, and a way to replace it. */
export function S3KeysTab() {
  const keySets = useS3Keys();

  return (
    <section className="flow-detail-section" aria-labelledby="settings-s3-keys-heading">
      <div className="flow-detail-section__header">
        <div>
          <h2 id="settings-s3-keys-heading">S3 keys</h2>
          <p>
            The access keys of your S3 Locations. nodh saves them in a file on this computer that
            only your user account can read.
          </p>
        </div>
      </div>
      {keySets.isPending ? (
        <SkeletonList label="Loading S3 keys" count={2} />
      ) : keySets.isError ? (
        <p className="form-field__error" role="alert">
          {getUserFacingMessage(keySets.error)}
        </p>
      ) : keySets.data.length > 0 ? (
        <dl className="flow-detail-settings__list">
          {keySets.data.map((keySet) => (
            <div key={keySet.prefix} className="setting-row">
              <dt>{keySet.masked_id ?? "No keys found"}</dt>
              <dd className="setting-row__info">
                <div>Used by {keySet.location_names.join(", ")}</div>
                <div className="setting-row__hint">{sourceText(keySet)}</div>
              </dd>
              <dd className="setting-row__control">
                <ReplaceKeysControl keySet={keySet} />
              </dd>
            </div>
          ))}
        </dl>
      ) : (
        <EmptyState
          title="No S3 keys yet"
          description="Add an S3 Location and type its access keys there. They are listed here after that."
          action={
            <Button type="button" variant="secondary" asChild>
              <Link to="/locations">Go to Locations</Link>
            </Button>
          }
        />
      )}
    </section>
  );
}
