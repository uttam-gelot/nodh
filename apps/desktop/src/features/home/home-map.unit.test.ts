import { describe, expect, it } from "vitest";

import {
  dailyRuns,
  latestBackup,
  dueLabel,
  hubLanes,
  upcomingBackups,
  liveCopies,
  buildHomeMap,
  cardKey,
  chipNote,
  flowsToBringUpToDate,
  homeTotals,
  lineTone,
  placeState,
} from "@/features/home/home-map";

import { makeFlow, makeLocation } from "../../../test/fixtures/flows";

const photos = makeLocation({ id: 1, name: "Photos" });
const drive = makeLocation({ id: 2, name: "Backup drive", location_type: "external_drive" });
const cloud = makeLocation({ id: 3, name: "Cloud", kind: "s3", location_type: "s3" });
const spare = makeLocation({ id: 4, name: "Spare" });
const newDrive = makeLocation({ id: 5, name: "New drive", location_type: "external_drive" });

const keys = (cards: { key: string }[]) => cards.map((card) => card.key);

describe("buildHomeMap", () => {
  it("puts sources on the desk and destinations on the shelf", () => {
    const flow = makeFlow({ id: 1, source: photos, destination: drive });
    const map = buildHomeMap([photos, drive], [flow]);

    expect(keys(map.desk)).toEqual(["source:1"]);
    expect(keys(map.shelf)).toEqual(["destination:2"]);
  });

  it("gives a Location used both ways one card in each place", () => {
    const toDrive = makeFlow({ id: 1, source: photos, destination: drive });
    const driveToCloud = makeFlow({ id: 2, source: drive, destination: cloud });
    const map = buildHomeMap([photos, drive, cloud], [toDrive, driveToCloud]);

    expect(keys(map.desk).sort()).toEqual(["source:1", "source:2"]);
    expect(keys(map.shelf).sort()).toEqual(["destination:2", "destination:3"]);
  });

  it("puts a new folder on the desk and a new drive on the shelf", () => {
    const map = buildHomeMap([spare, newDrive], []);

    expect(keys(map.desk)).toEqual(["source:4"]);
    expect(keys(map.shelf)).toEqual(["destination:5"]);
  });
});

describe("buildHomeMap order", () => {
  it("puts copying first, then problems, then the rest, and drives that are away last", () => {
    const away = makeLocation({
      id: 6,
      name: "Away drive",
      location_type: "external_drive",
      reachability: "missing_drive",
    });
    const busy = makeLocation({ id: 7, name: "Zed" });
    const map = buildHomeMap(
      [photos, drive, busy, away, spare],
      [
        makeFlow({
          id: 1,
          source: photos,
          destination: away,
          last_run_at: new Date().toISOString(),
        }),
        makeFlow({ id: 2, source: busy, destination: drive, last_run_status: "running" }),
      ],
    );
    expect(map.desk.map((card) => card.location.name)).toEqual(["Zed", "Spare", "Photos"]);
    expect(map.shelf.map((card) => card.location.name)).toEqual(["Backup drive", "Away drive"]);
  });

  it("names a place's state from its reachability", () => {
    expect(placeState(drive)).toBe("ready");
    expect(placeState({ ...drive, reachability: "missing_drive" })).toBe("away");
    expect(placeState({ ...drive, reachability: "needs_access" })).toBe("problem");
  });
});

describe("homeTotals", () => {
  const row = (flowId: number, verified: number, copied: number, pending: number, failed = 0) => ({
    flow_id: flowId,
    verified: { files: verified, bytes: 0 },
    copied: { files: copied, bytes: 0 },
    pending: { files: pending, bytes: 0 },
    failed: { files: failed, bytes: 0 },
    deleted_from_source: { files: 0, bytes: 0 },
  });

  it("counts copied, verified and failed files over the saved Flows only", () => {
    const stats = {
      flows: [row(1, 60, 20, 15, 5), row(99, 1000, 0, 0)],
      categories: [],
      last_verified_at: null,
    };
    const totals = homeTotals(stats, [makeFlow({ id: 1 })]);

    expect(totals).toEqual({
      copied: 80,
      known: 100,
      copiedPercent: 80,
      verifiedPercent: 75,
      failed: 5,
    });
  });

  it("has no percentages before anything is known", () => {
    const totals = homeTotals({ flows: [], categories: [], last_verified_at: null }, []);
    expect(totals.copiedPercent).toBeNull();
    expect(totals.verifiedPercent).toBeNull();
  });
});

describe("lineTone", () => {
  it("is calm for a healthy Flow and loud for a run or a problem", () => {
    expect(lineTone(makeFlow())).toBe("calm");
    expect(lineTone(makeFlow({ last_run_status: "running" }))).toBe("running");
    expect(lineTone(makeFlow({ last_run_status: "failed" }))).toBe("error");
    expect(lineTone(makeFlow({ last_run_status: "interrupted" }))).toBe("warning");
  });
});

describe("chipNote", () => {
  const now = Date.parse("2026-12-10T12:00:00Z");
  const daysAgo = (days: number) => new Date(now - days * 24 * 60 * 60 * 1000).toISOString();

  it("stays quiet for a recent copy, even when the drive is away", () => {
    const away = makeLocation({ ...drive, reachability: "missing_drive" });
    const flow = makeFlow({
      destination: away,
      last_run_status: "complete",
      last_run_at: daysAgo(1),
    });
    expect(chipNote(flow, now)).toBeNull();
  });

  it("names an old, failed, stopped or missing copy in a few words", () => {
    const base = { last_run_status: "complete" as const, last_run_at: daysAgo(9) };
    expect(chipNote(makeFlow(base), now)).toEqual({ text: "9 days old", tone: "stale" });
    expect(chipNote(makeFlow({ ...base, last_run_status: "failed" }), now)?.tone).toBe("failed");
    expect(chipNote(makeFlow({ ...base, last_run_status: "interrupted" }), now)?.text).toBe(
      "stopped",
    );
    expect(chipNote(makeFlow({ last_run_status: null, last_run_at: null }), now)?.text).toBe(
      "not copied yet",
    );
  });

  it("offers to bring only reachable, behind Flows up to date", () => {
    const old = makeFlow({
      id: 1,
      destination: drive,
      last_run_status: "complete",
      last_run_at: daysAgo(9),
    });
    const fresh = makeFlow({
      id: 2,
      destination: drive,
      last_run_status: "complete",
      last_run_at: daysAgo(1),
    });
    const card = {
      key: cardKey("destination", drive.id),
      role: "destination" as const,
      location: drive,
      flows: [old, fresh],
    };
    expect(flowsToBringUpToDate(card, now).map((flow) => flow.id)).toEqual([1]);
    const away = { ...card, location: makeLocation({ ...drive, reachability: "missing_drive" }) };
    expect(flowsToBringUpToDate(away, now)).toEqual([]);
  });
});

describe("liveCopies", () => {
  const progress = (flowId: number) => ({
    operation_id: `op-${flowId}`,
    flow_id: flowId,
    phase: "Copying",
    files_done: 1,
    files_known: 2,
    bytes_done: 1,
    bytes_known: 2,
    total_known: true,
    percent: 50,
    current_path: null,
  });

  it("drops finished Flows and orders the rest by Flow id", () => {
    const copies = liveCopies({ 9: progress(9), 4: undefined, 2: progress(2) });
    expect(copies.map((copy) => copy.flow_id)).toEqual([2, 9]);
  });
});

describe("latestBackup", () => {
  const run = (
    id: number,
    finishedAt: string,
    kind: "backup" | "verify" = "backup",
    status: "complete" | "failed" = "complete",
  ) => ({
    id,
    flow_id: id,
    kind,
    status,
    started_at: finishedAt,
    finished_at: finishedAt,
    host: "mac",
    files: 1,
    bytes: 1,
    summary: null,
  });

  it("picks the newest complete backup and skips other kinds and failures", () => {
    const runs = [
      run(1, "2026-12-01T10:00:00Z"),
      run(2, "2026-12-03T10:00:00Z", "verify"),
      run(3, "2026-12-04T10:00:00Z", "backup", "failed"),
      run(4, "2026-12-02T10:00:00Z"),
    ];
    expect(latestBackup(runs)?.id).toBe(4);
  });

  it("is null without a complete backup", () => {
    expect(latestBackup([])).toBeNull();
  });
});

describe("dailyRuns", () => {
  const run = (id: number, startedAt: Date, status: "complete" | "failed" | "interrupted") => ({
    id,
    flow_id: 1,
    kind: "backup" as const,
    status,
    started_at: startedAt.toISOString(),
    finished_at: startedAt.toISOString(),
    host: "mac",
    files: 1,
    bytes: 1,
    summary: null,
  });
  const now = new Date(2026, 11, 10, 15, 0);

  it("buckets runs by local day with empty days kept, today last", () => {
    const days = dailyRuns(
      [
        run(1, new Date(2026, 11, 10, 9, 0), "complete"),
        run(2, new Date(2026, 11, 10, 11, 0), "failed"),
        run(3, new Date(2026, 11, 8, 23, 30), "interrupted"),
        run(4, new Date(2026, 10, 1, 9, 0), "complete"),
      ],
      3,
      now,
    );
    expect(days.map((day) => [day.date.getDate(), day.ok, day.trouble])).toEqual([
      [8, 0, 1],
      [9, 0, 0],
      [10, 1, 1],
    ]);
  });
});

describe("hubLanes", () => {
  it("spreads lanes across the hub in the order of the folders above it", () => {
    // Folders at x 900, 100 and 500 get the right, left and middle lanes.
    expect(hubLanes([900, 100, 500], 400, 700, 30)).toEqual([630, 470, 550]);
  });

  it("puts a single line in the middle of the hub", () => {
    expect(hubLanes([10], 400, 700, 30)).toEqual([550]);
  });
});

describe("upcomingBackups", () => {
  const now = new Date("2026-12-10T12:00:00Z");
  const schedule = (next: string | null) => ({
    flow_override: null,
    location_override: null,
    global_value: "daily 21:00",
    effective: "daily 21:00",
    effective_source: "global" as const,
    last_attempt_at: null,
    next_due_at: next,
    present: true,
    conditions: { skip_on_battery: false, catch_up: true },
    inherited_conditions: { skip_on_battery: false, catch_up: true },
  });

  it("lists future backups soonest first and leaves out past and unscheduled ones", () => {
    const flows = [1, 2, 3, 4].map((id) => makeFlow({ id, source: photos, destination: drive }));
    const result = upcomingBackups(
      flows,
      [
        schedule("2026-12-12T09:00:00Z"),
        schedule("2026-12-10T21:00:00Z"),
        schedule("2026-12-09T21:00:00Z"),
        undefined,
      ],
      now,
      5,
    );
    expect(result.map((item) => item.flow.id)).toEqual([2, 1]);
  });
});

describe("dueLabel", () => {
  const now = new Date(2026, 11, 10, 12, 0);
  const time = (date: Date) =>
    date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

  it("names today and tomorrow, then the weekday, then the date", () => {
    const today = new Date(2026, 11, 10, 21, 0);
    const tomorrow = new Date(2026, 11, 11, 9, 0);
    const friday = new Date(2026, 11, 12, 9, 0);
    const later = new Date(2026, 11, 18, 9, 0);
    expect(dueLabel(today, now)).toBe(`Today ${time(today)}`);
    expect(dueLabel(tomorrow, now)).toBe(`Tomorrow ${time(tomorrow)}`);
    expect(dueLabel(friday, now)).toBe(
      `${friday.toLocaleDateString(undefined, { weekday: "short" })} ${time(friday)}`,
    );
    expect(dueLabel(later, now)).toBe(
      `${later.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${time(later)}`,
    );
  });
});
