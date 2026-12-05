import { describe, expect, it } from "vitest";

import { splitPath } from "@/components/ui/path-text";

describe("splitPath", () => {
  it("keeps the last part of a path whole", () => {
    expect(splitPath("/Users/me/Photos/2024")).toEqual({
      head: "/Users/me/Photos",
      tail: "/2024",
    });
    expect(splitPath("C:\\Backups\\Work")).toEqual({ head: "C:\\Backups", tail: "\\Work" });
  });

  it("does not cut a root, a bare name or an S3 bucket", () => {
    expect(splitPath("/Volumes")).toEqual({ head: "", tail: "/Volumes" });
    expect(splitPath("report.pdf")).toEqual({ head: "", tail: "report.pdf" });
    expect(splitPath("s3://archive")).toEqual({ head: "", tail: "s3://archive" });
  });
});
