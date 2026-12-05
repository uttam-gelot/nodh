import type { FlowSummary, LocationSummary } from "@/schemas/app-bootstrap";
import type { CatalogStats } from "@/schemas/catalog-stats";
import type { DriveSpace } from "@/schemas/drive-space";
import type { BrowseFileEntry } from "@/schemas/files-browse";
import type { FlowRunSummary } from "@/schemas/flow-runs";

/**
 * Which story the demo tells, from `?demo=` in the URL.
 * - `healthy`: three Flows with history. The default.
 * - `setup`: catalog made and two Locations added, no Flow yet. Shows the setup guide.
 * - `unplugged`: as `healthy`, but the Samsung T7 is not connected.
 */
export type Scenario = "healthy" | "setup" | "unplugged";

export function readScenario(): Scenario {
  const value = new URLSearchParams(window.location.search).get("demo");
  return value === "setup" || value === "unplugged" ? value : "healthy";
}

const HOUR = 3_600_000;
const GB = 1_000_000_000;

/** A time `hours` before now, as the native side writes it. */
export function hoursAgo(hours: number): string {
  return new Date(Date.now() - hours * HOUR).toISOString();
}

function location(fields: Partial<LocationSummary> & Pick<LocationSummary, "id" | "name">) {
  return {
    kind: "local",
    location_type: "folder",
    target: `/Users/sam/${fields.name}`,
    reachability: "reachable",
    in_use: true,
    capability_summary: "Full metadata fidelity",
    capability_report: ["Permissions, owners, extended attributes, ACLs and flags are kept"],
    probed_at: hoursAgo(30),
    credential_env: null,
    ...fields,
  } satisfies LocationSummary;
}

/** Everything the demo backend answers from. Commands that change data change this. */
export type DemoState = {
  scenario: Scenario;
  locations: LocationSummary[];
  flows: FlowSummary[];
  runs: FlowRunSummary[];
  files: BrowseFileEntry[];
  globalExcludes: string[];
};

const PHOTO_NAMES = ["IMG_", "DSC_", "PXL_"];
const TRIPS = ["2026/Lisbon", "2026/Kyoto", "2025/Iceland", "2025/Family"];
const DOCS = [
  "Taxes/2025/return.pdf",
  "Taxes/2025/receipts.zip",
  "Work/contract-signed.pdf",
  "Work/invoice-1042.pdf",
  "Home/lease.pdf",
  "Home/insurance-policy.pdf",
  "Notes/ideas.md",
  "Notes/reading-list.md",
];

function makeFiles(flows: FlowSummary[], unplugged: boolean): BrowseFileEntry[] {
  const [photos, docs] = flows;
  if (!photos || !docs) return [];
  const entries: BrowseFileEntry[] = [];
  const add = (flow: FlowSummary, path: string, size: number, index: number) => {
    const slash = path.lastIndexOf("/");
    entries.push({
      id: entries.length + 1,
      flow_id: flow.id,
      flow_name: flow.name,
      destination_name: flow.destination.name,
      path,
      name: path.slice(slash + 1),
      parent: slash === -1 ? "" : path.slice(0, slash),
      kind: "file",
      state: index % 23 === 7 ? "copied" : "verified",
      size,
      modified_ms: Date.now() - (index + 2) * 26 * HOUR,
      meta_offloaded: flow.destination.location_type === "external_drive",
      error: null,
      state_changed_at: hoursAgo(3 + index),
      destination_path: `${flow.destination.target}/${flow.destination_prefix}/${path}`,
      destination_reachable: !unplugged || flow.destination.location_type !== "external_drive",
      tags: index % 9 === 0 ? ["favorite"] : index % 13 === 0 ? ["print"] : [],
      note: index === 0 ? "Cover shot for the photo book." : null,
    });
  };
  TRIPS.forEach((folder, t) => {
    for (let i = 0; i < 40; i++) {
      const prefix = PHOTO_NAMES[(t + i) % PHOTO_NAMES.length] ?? "IMG_";
      const ext = i % 10 === 4 ? "MOV" : i % 5 === 0 ? "DNG" : "HEIC";
      const size =
        ext === "MOV" ? 180_000_000 + i * 3_100_000 : 2_400_000 + ((i * 731_337) % 21_000_000);
      add(photos, `${folder}/${prefix}${4000 + t * 100 + i}.${ext}`, size, t * 40 + i);
    }
  });
  DOCS.forEach((path, i) => add(docs, path, 80_000 + i * 412_000, i));
  return withFolders(entries);
}

/** Adds a folder row for every parent path, as the catalog has, and sorts by path. */
function withFolders(files: BrowseFileEntry[]): BrowseFileEntry[] {
  const folders = new Map<string, BrowseFileEntry>();
  for (const file of files) {
    const parts = file.path.split("/");
    for (let depth = 1; depth < parts.length; depth++) {
      const path = parts.slice(0, depth).join("/");
      const key = `${file.flow_id}:${path}`;
      const folder = folders.get(key);
      if (folder) {
        folder.size += file.size;
        continue;
      }
      folders.set(key, {
        ...file,
        id: 0,
        path,
        name: parts[depth - 1] ?? path,
        parent: parts.slice(0, depth - 1).join("/"),
        kind: "folder",
        state: "verified",
        tags: [],
        note: null,
        destination_path: file.destination_path?.replace(file.path, path) ?? null,
      });
    }
  }
  const all = [...folders.values(), ...files].sort(
    (a, b) => a.flow_id - b.flow_id || a.path.localeCompare(b.path),
  );
  return all.map((entry, index) => ({ ...entry, id: index + 1 }));
}

export function createState(scenario: Scenario): DemoState {
  const unplugged = scenario === "unplugged";
  const pictures = location({ id: 1, name: "Pictures" });
  const documents = location({ id: 2, name: "Documents" });
  const t7 = location({
    id: 3,
    name: "Samsung T7",
    location_type: "external_drive",
    target: "/Volumes/Samsung T7",
    reachability: unplugged ? "missing_drive" : "reachable",
    capability_summary: "APFS: full metadata fidelity",
  });
  const offsite = location({
    id: 4,
    name: "Offsite",
    kind: "s3",
    location_type: "s3",
    target: "s3://sam-backups/macbook",
    capability_summary: "Object storage: content and modified time",
    capability_report: ["Owners, modes and extended attributes are saved in sidecar files"],
    credential_env: "NODH_S3",
  });

  if (scenario === "setup") {
    return {
      scenario,
      locations: [
        { ...pictures, in_use: false },
        { ...t7, in_use: false },
      ],
      flows: [],
      runs: [],
      files: [],
      globalExcludes: [".DS_Store", "*.tmp"],
    };
  }

  const flows: FlowSummary[] = [
    {
      id: 1,
      name: "Photos to T7",
      source: pictures,
      destination: t7,
      destination_prefix: "Photos to T7",
      excludes: ["*.tmp", "Photos Library.photoslibrary/resources/caches"],
      last_run_status: "complete",
      last_run_at: hoursAgo(3),
    },
    {
      id: 2,
      name: "Documents to T7",
      source: documents,
      destination: t7,
      destination_prefix: "Documents to T7",
      excludes: [],
      last_run_status: "complete",
      last_run_at: hoursAgo(5),
    },
    {
      id: 3,
      name: "Documents offsite",
      source: documents,
      destination: offsite,
      destination_prefix: "documents",
      excludes: [],
      last_run_status: "complete",
      last_run_at: hoursAgo(26),
    },
  ];

  const runs: FlowRunSummary[] = [];
  for (let day = 0; day < 30; day++) {
    for (const flow of flows) {
      if (flow.id === 3 && day % 2 === 1) continue;
      const startHours = day * 24 + (flow.id === 1 ? 3 : flow.id === 2 ? 5 : 26);
      const files = flow.id === 1 ? 12 + ((day * 7) % 40) : 1 + (day % 4);
      runs.push({
        id: runs.length + 1,
        flow_id: flow.id,
        kind: day % 7 === 6 && flow.id === 1 ? "verify" : "backup",
        status: day === 9 && flow.id === 2 ? "interrupted" : "complete",
        started_at: hoursAgo(startHours),
        finished_at: hoursAgo(startHours - 0.05),
        host: "sams-macbook",
        files,
        bytes: files * (flow.id === 1 ? 9_800_000 : 420_000),
        summary: null,
      });
    }
  }
  runs.sort((a, b) => b.started_at.localeCompare(a.started_at));

  return {
    scenario,
    locations: [pictures, documents, t7, offsite],
    flows,
    runs,
    files: makeFiles(flows, unplugged),
    globalExcludes: [".DS_Store", "*.tmp", "node_modules"],
  };
}

export function catalogStats(state: DemoState): CatalogStats {
  const total = (files: number, bytes: number) => ({ files, bytes });
  const none = total(0, 0);
  return {
    flows: state.flows.map((flow) => ({
      flow_id: flow.id,
      verified:
        flow.id === 1 ? total(12_480, Math.round(38.2 * GB)) : total(2_314, Math.round(4.6 * GB)),
      copied: flow.id === 1 ? total(46, Math.round(0.4 * GB)) : none,
      pending: none,
      failed: none,
      deleted_from_source: flow.id === 1 ? total(1_120, Math.round(6.1 * GB)) : none,
    })),
    categories:
      state.flows.length === 0
        ? []
        : [
            { category: "photos", files: 11_206, bytes: Math.round(27.9 * GB) },
            { category: "videos", files: 1_274, bytes: Math.round(10.3 * GB) },
            { category: "documents", files: 3_890, bytes: Math.round(5.2 * GB) },
            { category: "archives", files: 212, bytes: Math.round(3.1 * GB) },
            { category: "other", files: 524, bytes: Math.round(0.8 * GB) },
          ],
    last_verified_at: state.flows.length === 0 ? null : hoursAgo(20),
  };
}

export function driveSpace(state: DemoState): DriveSpace[] {
  const t7 = state.locations.find((loc) => loc.id === 3);
  if (!t7) return [];
  const connected = t7.reachability === "reachable";
  return [
    {
      key: "/Volumes/Samsung T7",
      name: "Samsung T7",
      location_ids: [3],
      connected,
      total: 1_000 * GB,
      free: 612 * GB,
      measured_at: connected ? hoursAgo(0) : hoursAgo(26),
      flows: state.flows
        .filter((flow) => flow.destination.id === 3)
        .map((flow) => ({
          flow_id: flow.id,
          bytes: flow.id === 1 ? Math.round(44.7 * GB) : Math.round(4.6 * GB),
        })),
    },
  ];
}
