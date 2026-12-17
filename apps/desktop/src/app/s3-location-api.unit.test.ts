import { afterEach, describe, expect, it, vi } from "vitest";

import { addS3Location, listS3Keys, previewS3Location, replaceS3Keys } from "@/app/api";
import { TauriCommandError } from "@/lib/errors";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

const input = {
  bucket: "backups",
  region: "eu-central-1",
  path_style: false,
  name: "Cloud",
  keys: { access_key_id: "AKIA1", secret_access_key: "hush" },
};

afterEach(() => invokeMock.mockReset());

describe("S3 location api", () => {
  // Tauri refuses snake_case names at the top level, so the fields go inside `input`.
  it.each([
    ["preview_s3_location", previewS3Location],
    ["add_s3_location", addS3Location],
  ] as const)("%s sends the form inside one input argument", async (command, call) => {
    invokeMock.mockRejectedValueOnce({ code: "catalog", message: { message: "No keys." } });

    await expect(call(input)).rejects.toBeInstanceOf(TauriCommandError);
    expect(invokeMock).toHaveBeenCalledWith(command, { input });
  });

  it("sends new keys inside one input argument", async () => {
    invokeMock.mockResolvedValueOnce({ location_names: ["Cloud"], read_only: [] });
    const change = { location_id: 4, keys: input.keys };

    await expect(replaceS3Keys(change)).resolves.toEqual({
      location_names: ["Cloud"],
      read_only: [],
    });
    expect(invokeMock).toHaveBeenCalledWith("replace_s3_keys", { input: change });
  });

  it("refuses a key set from an unknown source", async () => {
    invokeMock.mockResolvedValueOnce([
      {
        prefix: "NODH_S3",
        location_ids: [4],
        location_names: ["Cloud"],
        source: "keychain",
        masked_id: null,
        problem: null,
      },
    ]);
    await expect(listS3Keys()).rejects.toThrow();
  });
});
