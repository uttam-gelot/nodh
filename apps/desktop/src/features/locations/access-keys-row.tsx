import { useS3Keys } from "@/app/queries";
import { ReplaceKeysControl } from "@/features/locations/replace-keys-control";
import { getUserFacingMessage } from "@/lib/errors";

/** The keys an S3 Location uses and who else uses them, as one row of its facts. */
export function AccessKeysRow({ locationId }: { locationId: number }) {
  const keySets = useS3Keys();
  const keySet = keySets.data?.find((set) => set.location_ids.includes(locationId));
  const others = keySet?.location_names.filter(
    (_, index) => keySet.location_ids[index] !== locationId,
  );

  return (
    <div>
      <dt>Access keys</dt>
      <dd className="location-details__status">
        {keySets.isError ? (
          <span className="form-field__error">{getUserFacingMessage(keySets.error)}</span>
        ) : keySet ? (
          <>
            <span>
              {keySet.masked_id ? <code>{keySet.masked_id}</code> : null}
              {keySet.source === "missing" ? "No keys found" : null}
              {keySet.source === "unusable" ? keySet.problem : null}
              {keySet.source === "environment" ? " from environment variables" : null}
            </span>
            <ReplaceKeysControl keySet={keySet} />
            {others && others.length > 0 ? (
              <span className="location-details__shared">Also used by {others.join(", ")}</span>
            ) : null}
          </>
        ) : null}
      </dd>
    </div>
  );
}
