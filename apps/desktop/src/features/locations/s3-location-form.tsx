import type { ReactNode } from "react";

import { useS3Keys } from "@/app/queries";
import { FormField } from "@/components/ui/form-field";
import { Select } from "@/components/ui/select";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/toggle-group";
import { changeProvider, type S3Form } from "@/features/locations/s3-form";
import { S3KeyFields } from "@/features/locations/s3-key-fields";
import { AMAZON_S3, OTHER_S3, s3Provider, s3Providers } from "@/features/locations/s3-providers";
import type { S3KeySet } from "@/schemas/s3-keys";

type S3LocationFormProps = {
  form: S3Form;
  onChange: (form: S3Form) => void;
  /** The Location name, which the dialog owns for every kind of Location. */
  nameField: ReactNode;
};

const providerOptions = s3Providers.map(({ id, label }) => ({ value: id, label }));

function keySetLabel(set: S3KeySet) {
  const names = set.location_names.join(", ");
  return set.masked_id ? `${names} (${set.masked_id})` : names;
}

/** The bucket, its provider and its keys, as the Add Location dialog asks for them. */
export function S3LocationForm({ form, onChange, nameField }: S3LocationFormProps) {
  const keySets = useS3Keys();
  const usable = (keySets.data ?? []).filter(
    (set) => set.source === "file" || set.source === "environment",
  );
  const provider = s3Provider(form.provider);
  const isAmazon = form.provider === AMAZON_S3;

  const chooseKeysMode = (mode: string) => {
    const keysMode = mode === "shared" ? "shared" : "new";
    onChange({
      ...form,
      keysMode,
      keysFrom: keysMode === "shared" ? (usable[0]?.location_ids[0] ?? null) : null,
    });
  };

  return (
    <>
      <div className="location-form-grid">
        {nameField}
        <div className="form-field">
          <label htmlFor="s3-provider">Storage provider</label>
          <Select
            id="s3-provider"
            className="select__trigger--field"
            value={form.provider}
            options={providerOptions}
            onValueChange={(id) => onChange(changeProvider(form, id))}
          />
          {provider.hint ? <p className="form-field__hint">{provider.hint}</p> : null}
        </div>
        <FormField
          id="s3-bucket"
          label="Bucket"
          value={form.bucket}
          onChange={(event) => onChange({ ...form, bucket: event.target.value })}
          placeholder="my-backups"
        />
        <FormField
          id="s3-region"
          label={isAmazon ? "Region" : "Region (optional)"}
          value={form.region}
          onChange={(event) => onChange({ ...form, region: event.target.value })}
          placeholder={provider.regionPlaceholder}
        />
        {isAmazon ? null : (
          <div className="location-form-grid__wide">
            <FormField
              id="s3-endpoint"
              label="Endpoint"
              value={form.endpoint}
              onChange={(event) => onChange({ ...form, endpoint: event.target.value })}
              placeholder={provider.endpointPlaceholder}
            />
          </div>
        )}
        {form.provider === OTHER_S3 ? (
          <label className="location-checkbox location-form-grid__wide">
            <input
              type="checkbox"
              checked={form.pathStyle}
              onChange={(event) => onChange({ ...form, pathStyle: event.target.checked })}
            />{" "}
            Use path-style addressing
          </label>
        ) : null}
      </div>

      <section className="s3-access" aria-labelledby="s3-access-heading">
        <div className="s3-access__head">
          <h3 id="s3-access-heading">Access keys</h3>
          {usable.length > 0 ? (
            <SegmentedControl
              aria-labelledby="s3-access-heading"
              value={form.keysMode}
              onValueChange={chooseKeysMode}
            >
              <SegmentedControlItem value="new">New keys</SegmentedControlItem>
              <SegmentedControlItem value="shared">Same as another Location</SegmentedControlItem>
            </SegmentedControl>
          ) : null}
        </div>
        {form.keysMode === "shared" ? (
          <div className="form-field">
            <label htmlFor="s3-keys-from">Use the keys of</label>
            <Select
              id="s3-keys-from"
              className="select__trigger--field"
              value={String(form.keysFrom ?? "")}
              options={usable.map((set) => ({
                value: String(set.location_ids[0]),
                label: keySetLabel(set),
              }))}
              onValueChange={(id) => onChange({ ...form, keysFrom: Number(id) })}
            />
            <p className="form-field__hint">
              When you replace the keys, they change for every Location that uses them.
            </p>
          </div>
        ) : (
          <>
            <S3KeyFields
              idPrefix="s3"
              value={form.keys}
              onChange={(keys) => onChange({ ...form, keys })}
            />
            <p className="form-field__hint">
              nodh saves the keys in a file on this computer that only your user account can read.
            </p>
          </>
        )}
      </section>
    </>
  );
}
