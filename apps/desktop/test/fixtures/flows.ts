import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { BackupScheduleSettings } from "@/schemas/backup-schedule";

/** A reachable folder Location. Override what the test is about. */
export function makeLocation(overrides: Partial<LocationSummary> = {}): LocationSummary {
  return {
    id: 1,
    name: "Photos",
    kind: "local",
    location_type: "folder",
    target: "/Users/me/Photos",
    reachability: "reachable",
    in_use: true,
    capability_summary: "Full metadata fidelity",
    capability_report: [],
    probed_at: "2026-08-22T08:00:00.000Z",
    credential_env: null,
    ...overrides,
  };
}

/** A Flow whose last backup completed, from a folder to an external drive. */
export function makeFlow(overrides: Partial<FlowSummary> = {}): FlowSummary {
  return {
    id: 1,
    name: "Photos archive",
    source: makeLocation({ id: 1 }),
    destination: makeLocation({
      id: 2,
      name: "Backup drive",
      location_type: "external_drive",
      target: "/Volumes/Backup",
    }),
    destination_prefix: "Photos archive",
    excludes: [],
    last_run_status: "complete",
    last_run_at: "2026-08-21T10:30:00.000Z",
    ...overrides,
  };
}

/** A Flow schedule that applies and runs next at `next_due_at`. */
export function makeSchedule(
  overrides: Partial<BackupScheduleSettings> = {},
): BackupScheduleSettings {
  return {
    flow_override: "daily:21",
    location_override: null,
    global_value: null,
    effective: "daily:21",
    effective_source: "flow",
    last_attempt_at: null,
    next_due_at: null,
    present: true,
    conditions: { skip_on_battery: false, catch_up: true },
    inherited_conditions: { skip_on_battery: false, catch_up: true },
    ...overrides,
  };
}
