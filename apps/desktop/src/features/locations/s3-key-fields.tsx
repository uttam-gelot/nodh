import { useState } from "react";

import { Button } from "@/components/ui/button";
import { FormField } from "@/components/ui/form-field";
import { needsSessionToken, type S3KeyFieldsValue } from "@/features/locations/s3-form";

type S3KeyFieldsProps = {
  idPrefix: string;
  value: S3KeyFieldsValue;
  onChange: (value: S3KeyFieldsValue) => void;
};

const asTyped = { autoComplete: "off", autoCapitalize: "none", spellCheck: false } as const;

/** The access key ID and the secret, plus the session token when the ID is a temporary one. */
export function S3KeyFields({ idPrefix, value, onChange }: S3KeyFieldsProps) {
  const [shown, setShown] = useState(false);

  return (
    <div className="s3-keys">
      <FormField
        id={`${idPrefix}-access-key-id`}
        label="Access key ID"
        value={value.accessKeyId}
        onChange={(event) => onChange({ ...value, accessKeyId: event.target.value })}
        {...asTyped}
      />
      <FormField
        id={`${idPrefix}-secret-access-key`}
        label="Secret access key"
        type={shown ? "text" : "password"}
        value={value.secretAccessKey}
        onChange={(event) => onChange({ ...value, secretAccessKey: event.target.value })}
        suffix={
          <Button
            type="button"
            variant="ghost"
            size="small"
            aria-label={shown ? "Hide the secret access key" : "Show the secret access key"}
            onClick={() => setShown(!shown)}
          >
            {shown ? "Hide" : "Show"}
          </Button>
        }
        {...asTyped}
      />
      {needsSessionToken(value.accessKeyId) ? (
        <FormField
          id={`${idPrefix}-session-token`}
          label="Session token"
          type="password"
          value={value.sessionToken}
          onChange={(event) => onChange({ ...value, sessionToken: event.target.value })}
          hint="IDs that start with ASIA are temporary. They stop working when the token expires."
          {...asTyped}
        />
      ) : null}
    </div>
  );
}
