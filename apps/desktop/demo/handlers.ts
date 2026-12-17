import type { BrowseFilesInput, FlowInput } from "@/app/api";
import type { FlowSummary } from "@/schemas/app-bootstrap";

import { catalogStats, driveSpace, hoursAgo, s3KeySets, type DemoState } from "./data";
import { previewAutoBackup, simulateAutoBackup, simulateBackup } from "./progress";

type Args = Record<string, unknown> | undefined;
type Handler = (args: Args) => unknown;

/** The `input` object most commands take. */
function input(args: Args): Record<string, unknown> {
  const value = args?.input;
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
}

function inherited<T>(effective: T, source: string) {
  return {
    flow_override: null,
    location_override: null,
    global_value: source === "global" ? effective : null,
    effective,
    effective_source: source,
  };
}

/**
 * One answer per native command. A command with no entry answers `null` and logs a
 * warning, which the screenshot script treats as a failure.
 */
export function createHandlers(state: DemoState): Record<string, Handler> {
  const flowById = (args: Args): FlowSummary => {
    const id = input(args).flow_id;
    const flow = state.flows.find((candidate) => candidate.id === id) ?? state.flows[0];
    if (!flow) throw new Error("demo: no Flow");
    return flow;
  };
  const ready = { status: "ready", message: "Catalog ready", details: null };

  return {
    get_platform: () => "macos",
    get_app_bootstrap: () => ({ app_version: "0.2.3", backend_ready: true, catalog: ready }),
    get_catalog_state: () => ready,
    initialize_catalog: () => ready,
    get_lifecycle_state: () => ({ active_operations: false, stop_requested: false }),
    reclaim_stale_runs: () => ({ reclaimed: 0, unchecked: [] }),
    list_locations: () => state.locations,
    list_s3_keys: () => s3KeySets(state),
    preview_s3_location: (args) => {
      const bucket = String(input(args).bucket);
      return {
        path: bucket,
        name: bucket,
        capability_summary: "Files up to 5 TB. Modification times are kept.",
        capability_report: [],
        probed_at: hoursAgo(0),
      };
    },
    list_flows: () => state.flows,
    list_recent_runs: (args) => {
      const days = Number(input(args).days ?? 7);
      const since = hoursAgo(days * 24);
      const recent = state.runs.filter((run) => run.started_at >= since);
      return recent.length > 0 ? recent : state.runs.slice(0, Number(input(args).min_count ?? 5));
    },
    list_flow_runs: (args) => state.runs.filter((run) => run.flow_id === flowById(args).id),
    get_catalog_stats: () => catalogStats(state),
    get_drive_space: () => driveSpace(state),

    browse_files: (args) => {
      const query = input(args) as BrowseFilesInput;
      const text = query.query?.toLowerCase();
      const entries = state.files.filter(
        (file) =>
          (query.flow_id === undefined || file.flow_id === query.flow_id) &&
          (!query.prefix || file.path.startsWith(query.prefix)) &&
          (!text || file.path.toLowerCase().includes(text)) &&
          (!query.tags?.length || query.tags.some((tag) => file.tags.includes(tag))) &&
          (!query.states?.length || query.states.includes(file.state)),
      );
      const limit = query.limit ?? 500;
      return {
        scope: query.flow_id === undefined ? "all_backups" : "flow",
        flow_id: query.flow_id ?? null,
        prefix: query.prefix ?? null,
        query: query.query ?? null,
        returned: Math.min(entries.length, limit),
        limit,
        truncated: entries.length > limit,
        entries: entries.slice(0, limit),
      };
    },

    check_changes: (args) => {
      const flow = flowById(args);
      const entry = (path: string, bytes: number) => ({ path, kind: "file", bytes });
      return {
        flow_id: flow.id,
        flow_name: flow.name,
        destination_available: flow.destination.reachability === "reachable",
        limited_reason: null,
        files_to_copy: 46,
        bytes_to_copy: 412_000_000,
        metadata_only: 3,
        gone_from_source: 2,
        unchanged: 12_434,
        failed: 0,
        groups: [
          {
            action: "new",
            label: "New",
            count: 38,
            entries: [
              entry("2026/Porto/IMG_5101.HEIC", 3_120_000),
              entry("2026/Porto/IMG_5102.HEIC", 2_980_000),
              entry("2026/Porto/IMG_5103.MOV", 214_000_000),
              entry("2026/Porto/DSC_5104.DNG", 24_600_000),
            ],
          },
          {
            action: "changed",
            label: "Changed",
            count: 8,
            entries: [
              entry("2026/Lisbon/IMG_4012.HEIC", 3_400_000),
              entry("2026/Lisbon/IMG_4017.HEIC", 2_700_000),
            ],
          },
          {
            action: "metadata_only",
            label: "Metadata only",
            count: 3,
            entries: [entry("2025/Family/PXL_4302.HEIC", 2_100_000)],
          },
          {
            action: "gone_from_source",
            label: "Gone from source",
            count: 2,
            entries: [entry("2025/Iceland/IMG_4220.HEIC", 2_500_000)],
          },
        ],
        warnings: [],
      };
    },

    add_file_tag: (args) => {
      const { file_id, tag } = input(args) as { file_id: number; tag: string };
      const file = state.files.find((entry) => entry.id === file_id);
      if (file && !file.tags.includes(tag)) file.tags = [...file.tags, tag];
      return null;
    },
    remove_file_tag: (args) => {
      const { file_id, tag } = input(args) as { file_id: number; tag: string };
      const file = state.files.find((entry) => entry.id === file_id);
      if (file) file.tags = file.tags.filter((existing) => existing !== tag);
      return null;
    },
    save_file_note: (args) => {
      const { file_id, body } = input(args) as { file_id: number; body: string };
      const file = state.files.find((entry) => entry.id === file_id);
      if (file) file.note = body.trim() || null;
      return null;
    },

    add_flow: (args) => {
      // add_flow takes its fields at the top level, not under `input`.
      const fields = args as unknown as FlowInput;
      const byName = (name: string) => {
        const found = state.locations.find((location) => location.name === name);
        if (!found) throw new Error(`demo: no Location named ${name}`);
        found.in_use = true;
        return found;
      };
      const flow: FlowSummary = {
        id: Math.max(0, ...state.flows.map((existing) => existing.id)) + 1,
        name: fields.name ?? `${fields.source} to ${fields.destination}`,
        source: byName(fields.source),
        destination: byName(fields.destination),
        destination_prefix: fields.prefix ?? fields.name ?? fields.source,
        excludes: fields.excludes,
        last_run_status: null,
        last_run_at: null,
      };
      state.flows = [...state.flows, flow];
      return flow;
    },

    run_backup: (args) => simulateBackup(state, flowById(args)),

    get_global_excludes: () => state.globalExcludes,
    set_global_excludes: (args) => {
      state.globalExcludes = (input(args).patterns as string[] | undefined) ?? [];
      return null;
    },
    get_skipped_global_excludes: () => [],

    get_backup_schedule_settings: () => ({
      ...inherited("daily:21", "global"),
      last_attempt_at: hoursAgo(3),
      next_due_at: hoursAgo(-6),
      present: true,
      conditions: { skip_on_battery: true, catch_up: true },
      inherited_conditions: { skip_on_battery: true, catch_up: true },
    }),
    get_global_backup_schedule: () => ({
      value: "daily:21",
      conditions: { skip_on_battery: true, catch_up: true },
    }),
    get_schedule_job_status: () => ({ state: "on" }),
    get_cli_install_status: () => ({
      state: "installed",
      method: "symlink",
      link_path: "/Users/sam/.local/bin/nodh",
      bin_dir: "/Applications/nodh.app/Contents/MacOS",
    }),
    get_verify_all_settings: () => ({
      flow_override: null,
      location_override: null,
      global_value: "30",
      effective_days: 30,
      effective_source: "global",
      last_full_verify_at: hoursAgo(20),
      due: false,
    }),
    get_prune_days_settings: () => inherited(null, "none"),
    get_delete_source_days_settings: () => inherited(null, "none"),
    get_stop_behavior_settings: () => inherited("after_current_file", "default"),
    get_advanced_backup_settings: () => ({
      writers: inherited("4", "default"),
      files_cache: inherited("on", "default"),
      ignore_inode: inherited("off", "default"),
      clone_files: inherited("on", "default"),
      durability: inherited("fast", "default"),
    }),
    get_global_advanced_backup_overrides: () => ({
      writers: null,
      files_cache: null,
      ignore_inode: null,
      clone_files: null,
      durability: null,
    }),
    get_global_prune_days: () => null,
    get_global_stop_behavior: () => null,
    get_location_prune_days: () => null,
    get_location_delete_source_days: () => null,
    get_location_stop_behavior: () => null,
    get_location_advanced_backup_overrides: () => ({
      writers: null,
      files_cache: null,
      ignore_inode: null,
      clone_files: null,
      durability: null,
    }),
    preview_prune: (args) => ({
      flow_id: flowById(args).id,
      flow_name: flowById(args).name,
      older_than_days: Number(input(args).older_than_days ?? 30),
      candidate_count: 0,
      bytes_recoverable: 0,
      candidates: [],
      truncated: false,
      warnings: [],
    }),
    preview_delete_source: (args) => ({
      flow_id: flowById(args).id,
      flow_name: flowById(args).name,
      older_than_days: Number(input(args).older_than_days ?? 30),
      candidate_count: 0,
      bytes_recoverable: 0,
      candidates: [],
      truncated: false,
      skipped_changed: 0,
      skipped_gone: 0,
      warnings: [],
    }),
    preview_auto_backup: () => previewAutoBackup(state),
    run_auto_backup: () => simulateAutoBackup(state),
    "plugin:dialog|open": () => "/Users/sam/Music",
  };
}
