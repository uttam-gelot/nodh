import { describe, expect, it } from "vitest";

import {
  backupRunResultSchema,
  deleteSourceDaysSettingsSchema,
  deleteSourcePreviewSchema,
  deleteSourceRunResultSchema,
  prunePreviewSchema,
  pruneRunResultSchema,
  reindexPreviewSchema,
  reindexRunResultSchema,
} from "@/schemas/backup-operation";

describe("backupRunResultSchema", () => {
  const validResult = {
    operation_id: "backup-flow-4",
    flow_id: 4,
    flow_name: "Archive backup",
    status: "diverged",
    message:
      '"Backup drive" and this machine\'s catalog have both reached snapshot 3, but they are ' +
      "not the same snapshot.",
    files_copied: 0,
    bytes_copied: 0,
    files_seen: 0,
    files_failed: 0,
    failed_paths: [],
    warnings: [],
  };

  it("accepts a diverged-catalog result reported before any files are touched", () => {
    expect(backupRunResultSchema.parse(validResult)).toEqual(validResult);
  });
});

describe("prunePreviewSchema", () => {
  const validPreview = {
    flow_id: 4,
    flow_name: "Archive backup",
    older_than_days: 30,
    candidate_count: 2,
    bytes_recoverable: 2048,
    candidates: [{ path: "Old/archive.zip", bytes: 2048 }],
    truncated: false,
    warnings: [],
  };

  it("accepts a well-formed cleanup preview", () => {
    expect(prunePreviewSchema.parse(validPreview)).toEqual(validPreview);
  });

  it("rejects a retention window of zero days", () => {
    expect(prunePreviewSchema.safeParse({ ...validPreview, older_than_days: 0 }).success).toBe(
      false,
    );
  });

  it("rejects a negative candidate byte size", () => {
    expect(
      prunePreviewSchema.safeParse({
        ...validPreview,
        candidates: [{ path: "Old/archive.zip", bytes: -1 }],
      }).success,
    ).toBe(false);
  });
});

describe("pruneRunResultSchema", () => {
  const validResult = {
    operation_id: "prune-flow-4",
    flow_id: 4,
    flow_name: "Archive backup",
    status: "complete",
    message: "Cleaned up 2 old destination file(s).",
    older_than_days: 30,
    pruned: 2,
    bytes_freed: 2048,
    skipped_stale: 0,
    failed: 0,
    failed_paths: [],
    warnings: [],
  };

  it("accepts a well-formed cleanup result", () => {
    expect(pruneRunResultSchema.parse(validResult)).toEqual(validResult);
  });

  it("rejects an unknown status value", () => {
    expect(pruneRunResultSchema.safeParse({ ...validResult, status: "unknown" }).success).toBe(
      false,
    );
  });

  it("rejects an empty result message", () => {
    expect(pruneRunResultSchema.safeParse({ ...validResult, message: "" }).success).toBe(false);
  });
});

describe("deleteSourcePreviewSchema", () => {
  const validPreview = {
    flow_id: 4,
    flow_name: "Archive backup",
    older_than_days: 30,
    candidate_count: 2,
    bytes_recoverable: 2048,
    candidates: [{ path: "Photos/vacation.jpg", bytes: 2048 }],
    truncated: false,
    skipped_changed: 1,
    skipped_gone: 0,
    warnings: [],
  };

  it("accepts a well-formed source-deletion preview", () => {
    expect(deleteSourcePreviewSchema.parse(validPreview)).toEqual(validPreview);
  });

  it("rejects an age window of zero days", () => {
    expect(
      deleteSourcePreviewSchema.safeParse({ ...validPreview, older_than_days: 0 }).success,
    ).toBe(false);
  });

  it("rejects a negative skipped count", () => {
    expect(deleteSourcePreviewSchema.safeParse({ ...validPreview, skipped_gone: -1 }).success).toBe(
      false,
    );
  });
});

describe("deleteSourceRunResultSchema", () => {
  const validResult = {
    operation_id: "delete-source-flow-4",
    flow_id: 4,
    flow_name: "Archive backup",
    status: "complete",
    message: "Deleted 2 source file(s).",
    older_than_days: 30,
    mode: "trash",
    deleted: 2,
    bytes_freed: 2048,
    skipped_stale: 0,
    skipped_unsafe: 1,
    failed: 0,
    failed_paths: [],
    kept: [{ path: "photos/a.jpg", reason: "destination copy is missing" }],
    warnings: [],
  };

  it("accepts a well-formed source-deletion result", () => {
    expect(deleteSourceRunResultSchema.parse(validResult)).toEqual(validResult);
  });

  it("rejects an unknown mode", () => {
    expect(deleteSourceRunResultSchema.safeParse({ ...validResult, mode: "shred" }).success).toBe(
      false,
    );
  });

  it("rejects an unknown status value", () => {
    expect(
      deleteSourceRunResultSchema.safeParse({ ...validResult, status: "unknown" }).success,
    ).toBe(false);
  });
});

describe("deleteSourceDaysSettingsSchema", () => {
  const validSettings = {
    flow_override: null,
    location_override: 14,
    global_value: 30,
    effective: 14,
    effective_source: "location",
  };

  it("accepts a well-formed layered settings response", () => {
    expect(deleteSourceDaysSettingsSchema.parse(validSettings)).toEqual(validSettings);
  });

  it("rejects an unknown effective_source", () => {
    expect(
      deleteSourceDaysSettingsSchema.safeParse({ ...validSettings, effective_source: "flow-ish" })
        .success,
    ).toBe(false);
  });

  it("rejects a zero override, since delete_source_days must be positive", () => {
    expect(
      deleteSourceDaysSettingsSchema.safeParse({ ...validSettings, flow_override: 0 }).success,
    ).toBe(false);
  });
});

describe("reindexPreviewSchema", () => {
  const validPreview = {
    flow_id: 4,
    flow_name: "Archive backup",
    existing_rows: 128,
  };

  it("accepts a well-formed rebuild preview", () => {
    expect(reindexPreviewSchema.parse(validPreview)).toEqual(validPreview);
  });

  it("rejects a negative row count", () => {
    expect(reindexPreviewSchema.safeParse({ ...validPreview, existing_rows: -1 }).success).toBe(
      false,
    );
  });
});

describe("reindexRunResultSchema", () => {
  const validResult = {
    operation_id: "reindex-flow-4",
    flow_id: 4,
    flow_name: "Archive backup",
    status: "complete",
    message: "Rebuilt 128 row(s) from the destination.",
    allow_unreachable_source: false,
    seeded_from_snapshot: 100,
    reconstructed: 28,
    source_confirmed: 20,
    degraded: 8,
    skipped_foreign: 0,
    bytes_hashed: 4096,
    failed: 0,
    failed_paths: [],
    warnings: [],
  };

  it("accepts a well-formed rebuild result", () => {
    expect(reindexRunResultSchema.parse(validResult)).toEqual(validResult);
  });

  it("rejects an unknown status value", () => {
    expect(reindexRunResultSchema.safeParse({ ...validResult, status: "diverged" }).success).toBe(
      false,
    );
  });

  it("rejects an empty result message", () => {
    expect(reindexRunResultSchema.safeParse({ ...validResult, message: "" }).success).toBe(false);
  });
});
