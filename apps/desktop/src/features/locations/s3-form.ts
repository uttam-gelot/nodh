import type { S3KeysInput, S3LocationInput } from "@/app/api";
import { AMAZON_S3, OTHER_S3, s3Provider } from "@/features/locations/s3-providers";

export type S3KeyFieldsValue = {
  accessKeyId: string;
  secretAccessKey: string;
  sessionToken: string;
};

export type S3Form = {
  provider: string;
  bucket: string;
  endpoint: string;
  region: string;
  pathStyle: boolean;
  keysMode: "new" | "shared";
  /** Location whose keys to share, or null when none is chosen. */
  keysFrom: number | null;
  keys: S3KeyFieldsValue;
};

export const emptyS3Keys: S3KeyFieldsValue = {
  accessKeyId: "",
  secretAccessKey: "",
  sessionToken: "",
};

export const emptyS3Form: S3Form = {
  provider: AMAZON_S3,
  bucket: "",
  endpoint: "",
  region: "",
  pathStyle: false,
  keysMode: "new",
  keysFrom: null,
  keys: emptyS3Keys,
};

/** AWS gives the IDs of temporary keys this start, and they work only with a token. */
export function needsSessionToken(accessKeyId: string) {
  return accessKeyId.trim().startsWith("ASIA");
}

export function s3KeysReady(keys: S3KeyFieldsValue) {
  return (
    !!keys.accessKeyId.trim() &&
    !!keys.secretAccessKey.trim() &&
    (!needsSessionToken(keys.accessKeyId) || !!keys.sessionToken.trim())
  );
}

export function s3KeysInput(keys: S3KeyFieldsValue): S3KeysInput {
  return {
    access_key_id: keys.accessKeyId,
    secret_access_key: keys.secretAccessKey,
    // A token typed for an ID that was then changed must not be sent with the new one.
    ...(needsSessionToken(keys.accessKeyId) ? { session_token: keys.sessionToken } : {}),
  };
}

/** The address belongs to a provider, so a new provider replaces all of it. */
export function changeProvider(form: S3Form, id: string): S3Form {
  const provider = s3Provider(id);
  return {
    ...form,
    provider: id,
    endpoint: provider.endpoint ?? "",
    region: provider.region ?? "",
    // Only self-hosted servers need it, and most of them do.
    pathStyle: id === OTHER_S3,
  };
}

/** Whether there is enough to try a connection. */
export function s3FormReady(form: S3Form) {
  const address = form.provider === AMAZON_S3 ? form.region : form.endpoint;
  if (!form.bucket.trim() || !address.trim()) return false;
  if (form.keysMode === "shared") return form.keysFrom !== null;
  return s3KeysReady(form.keys);
}

export function s3LocationInput(form: S3Form, name: string): S3LocationInput {
  const input: S3LocationInput = {
    bucket: form.bucket,
    region: form.region,
    path_style: form.pathStyle,
    name,
    ...(form.provider === AMAZON_S3 ? {} : { endpoint: form.endpoint }),
  };
  if (form.keysMode === "shared" && form.keysFrom !== null) {
    return { ...input, keys_from: form.keysFrom };
  }
  return { ...input, keys: s3KeysInput(form.keys) };
}
