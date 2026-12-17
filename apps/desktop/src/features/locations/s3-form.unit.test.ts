import { describe, expect, it } from "vitest";

import {
  changeProvider,
  emptyS3Form,
  s3FormReady,
  s3KeysInput,
  s3KeysReady,
  s3LocationInput,
} from "@/features/locations/s3-form";

const keys = { accessKeyId: "AKIA1", secretAccessKey: "hush", sessionToken: "" };

describe("S3 form", () => {
  it("needs a region at Amazon and an endpoint anywhere else", () => {
    const amazon = { ...emptyS3Form, bucket: "b", keys };
    expect(s3FormReady(amazon)).toBe(false);
    expect(s3FormReady({ ...amazon, region: "us-east-1" })).toBe(true);

    const r2 = changeProvider(amazon, "r2");
    expect(r2.region).toBe("auto");
    expect(s3FormReady(r2)).toBe(false);
    expect(s3FormReady({ ...r2, endpoint: "https://acc.r2.cloudflarestorage.com" })).toBe(true);
  });

  it("does not send an endpoint left from another provider to Amazon", () => {
    const form = { ...changeProvider(emptyS3Form, "gcs"), bucket: "b", keys };
    expect(s3LocationInput(form, "").endpoint).toBe("https://storage.googleapis.com");
    expect(s3LocationInput(changeProvider(form, "aws"), "")).not.toHaveProperty("endpoint");
  });

  it("needs both keys", () => {
    const form = { ...emptyS3Form, bucket: "b", region: "us-east-1" };
    expect(s3FormReady(form)).toBe(false);
    expect(s3FormReady({ ...form, keys: { ...keys, secretAccessKey: "" } })).toBe(false);
  });

  it("turns path-style on for self-hosted servers only", () => {
    const other = changeProvider(emptyS3Form, "other");
    expect(other.pathStyle).toBe(true);
    expect(changeProvider(other, "r2").pathStyle).toBe(false);
  });

  it("asks temporary keys for a token and sends it only with them", () => {
    const temporary = { ...keys, accessKeyId: "ASIA1" };
    expect(s3KeysReady(temporary)).toBe(false);
    expect(s3KeysReady({ ...temporary, sessionToken: "t" })).toBe(true);
    expect(s3KeysInput({ ...keys, sessionToken: "t" })).not.toHaveProperty("session_token");
  });

  it("sends no typed key when another Location's keys are used", () => {
    const form = { ...emptyS3Form, bucket: "b", keys, keysMode: "shared" as const, keysFrom: 4 };
    const input = s3LocationInput(form, "");
    expect(input.keys_from).toBe(4);
    expect(input).not.toHaveProperty("keys");
  });
});
