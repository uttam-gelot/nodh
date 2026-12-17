import { PathText } from "@/components/ui/path-text";
import { useEffect, useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { Link, useLocation, useSearchParams } from "react-router-dom";
import {
  ChevronsDownUp,
  ChevronsUpDown,
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  FolderOpen,
  Filter,
  Files,
  Grid2X2,
  Info,
  List,
  RotateCcw,
  SearchX,
  ShieldCheck,
  Tag,
  Trash2,
  TreePine,
  Undo2,
  X,
} from "lucide-react";

import { PageHeader, InspectorLayout } from "@/app/page-shell";
import {
  useAddFileTag,
  useBrowseFiles,
  useFlows,
  useRemoveFileTag,
  useOpenFileInDestination,
  useRevealFileInDestination,
  useSaveFileNote,
} from "@/app/queries";
import { Button } from "@/components/ui/button";
import { DataToolbar } from "@/components/ui/data-toolbar";
import { DisabledHint } from "@/components/ui/disabled-hint";
import { EmptyState } from "@/components/ui/empty-state";
import { InspectorPanel } from "@/components/ui/inspector-panel";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@/components/ui/menu";
import { Select } from "@/components/ui/select";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { ViewSwitcher, type ViewOption } from "@/components/ui/view-switcher";
import { FilterMenu, matchesAny, toggleValue } from "@/components/ui/filter-menu";
import { SortMenu, type SortDirection } from "@/components/ui/sort-menu";
import { VirtualizedList } from "@/components/ui/virtualized-list";
import { entryErrorText } from "@/features/files/entry-error";
import { RelativeTime } from "@/features/flows/relative-time";
import { EntryIcon, EntryRow, entryKindLabels, type EntryKind } from "@/features/files/entry-row";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import type { BrowseFileEntry } from "@/schemas/files-browse";
import { getUserFacingMessage } from "@/lib/errors";
import { formatBytes } from "@/lib/format";
import { SkeletonList } from "@/components/ui/skeleton";

type BrowseView = "tree" | "list" | "grid";
type FileSortKey = "name" | "path" | "kind" | "size" | "modified" | "state";
const FILE_FILTERS = [
  "verified",
  "deleted_from_source",
  "failed",
  "in_progress",
  "metadata_offloaded",
] as const;
type FileFilter = (typeof FILE_FILTERS)[number];

/** A state filter from the URL (`?state=failed`), so other pages can link to it. */
function filtersFromUrl(value: string | null): FileFilter[] {
  return FILE_FILTERS.find((filter) => filter === value) ? [value as FileFilter] : [];
}

const emptyFileEntries: BrowseFileEntry[] = [];

const LIMIT_OPTIONS = [100, 500, 1000, 2000].map((count) => ({
  value: String(count),
  label: `${count.toLocaleString("en-US")} entries`,
}));

const viewOptions: ViewOption<BrowseView>[] = [
  { value: "tree", label: "Tree", icon: TreePine },
  { value: "list", label: "List", icon: List },
  { value: "grid", label: "Grid", icon: Grid2X2 },
];

const kindLabels = entryKindLabels;

const stateLabels: Record<BrowseFileEntry["state"], string> = {
  pending: "Pending",
  copying: "Copying",
  copied: "Copied",
  verified: "Verified",
  failed: "Failed",
  deleted_from_source: "Deleted from source",
};

const filterLabels: Record<FileFilter, string> = {
  verified: "Verified or copied",
  deleted_from_source: "Deleted from source",
  failed: "Failed",
  in_progress: "In progress",
  metadata_offloaded: "Metadata in index",
};

const sortLabels: Record<FileSortKey, string> = {
  name: "Name",
  path: "Path",
  kind: "Kind",
  size: "Size",
  modified: "Modified",
  state: "State",
};

type FileBrowserSurfaceProps = {
  lockedFlow?: FlowSummary;
};

function fileEntryKey(entry: BrowseFileEntry) {
  return `${entry.flow_id}:${entry.path}`;
}

function fileStateTone(state: BrowseFileEntry["state"]): StatusTone {
  if (state === "verified" || state === "copied") return "safe";
  if (state === "failed") return "failed";
  if (state === "copying") return "running";
  return "neutral";
}

function FileTypeIcon({ entry }: { entry: BrowseFileEntry }) {
  return <EntryIcon kind={entry.kind} name={entry.name} />;
}

function FileTagPreview({ tags, compact = false }: { tags?: string[]; compact?: boolean }) {
  const safeTags = tags ?? [];
  if (safeTags.length === 0) {
    return compact ? null : <span className="file-tag-preview file-tag-preview--empty">None</span>;
  }

  if (compact) {
    return (
      <span
        className="file-tag-preview file-tag-preview--compact"
        aria-label={`${safeTags.length} tags`}
      >
        <Tag size={12} aria-hidden="true" />
        <span>{safeTags.length === 1 ? safeTags[0] : `${safeTags.length} tags`}</span>
      </span>
    );
  }

  const visibleTags = compact ? safeTags.slice(0, 2) : safeTags.slice(0, 3);
  const overflow = safeTags.length - visibleTags.length;

  return (
    <span className="file-tag-preview" aria-label={`${safeTags.length} tags`}>
      {visibleTags.map((tag) => (
        <span key={tag} className="file-tag-chip">
          {tag}
        </span>
      ))}
      {overflow > 0 ? (
        <span className="file-tag-chip file-tag-chip--muted">+{overflow}</span>
      ) : null}
    </span>
  );
}

function FileNotePreview({ note, compact = false }: { note: string | null; compact?: boolean }) {
  if (!note) {
    return compact ? null : (
      <span className="file-note-preview file-note-preview--empty">No note</span>
    );
  }

  return (
    <span className="file-note-preview" aria-label="Has note">
      <Info size={13} aria-hidden="true" />
      {compact ? <span>Note</span> : <span>{note}</span>}
    </span>
  );
}

function entryMatchesState(entry: BrowseFileEntry, filter: FileFilter) {
  if (filter === "verified") return entry.state === "verified" || entry.state === "copied";
  if (filter === "in_progress") return entry.state === "pending" || entry.state === "copying";
  return entry.state === filter;
}

function mbFilterToBytes(value: string) {
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || parsed < 0) return undefined;
  return Math.round(parsed * 1024 * 1024);
}

function formatDate(ms: number) {
  if (ms <= 0) return "Unknown";
  return new Intl.DateTimeFormat(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(ms));
}

function formatCompactDate(ms: number) {
  if (ms <= 0) return "Unknown";
  return new Intl.DateTimeFormat(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  }).format(new Date(ms));
}

function pathDepth(path: string) {
  return path.split(/[\\/]/).filter(Boolean).length - 1;
}

function parentPath(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.slice(0, -1).join("/");
}

function ancestorPaths(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.slice(0, -1).map((_, index) => parts.slice(0, index + 1).join("/"));
}

function compareEntries(a: BrowseFileEntry, b: BrowseFileEntry, key: FileSortKey) {
  if (key === "size") return a.size - b.size;
  if (key === "modified") return a.modified_ms - b.modified_ms;

  const left =
    key === "name"
      ? a.name || a.path
      : key === "path"
        ? a.path
        : key === "kind"
          ? kindLabels[a.kind]
          : stateLabels[a.state];
  const right =
    key === "name"
      ? b.name || b.path
      : key === "path"
        ? b.path
        : key === "kind"
          ? kindLabels[b.kind]
          : stateLabels[b.state];

  return left.localeCompare(right, undefined, { numeric: true, sensitivity: "base" });
}

function FlowScopeMenu({
  flows,
  selectedFlowId,
  onSelect,
}: {
  flows: FlowSummary[];
  selectedFlowId: number | undefined;
  onSelect: (flowId: number | undefined) => void;
}) {
  const selectedFlow = flows.find((flow) => flow.id === selectedFlowId);

  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="file-scope-trigger" aria-label="File browse scope">
          <Files size={16} aria-hidden="true" />
          <span>{selectedFlow ? selectedFlow.name : "All backups"}</span>
          <ChevronDown size={15} aria-hidden="true" />
        </button>
      </MenuTrigger>
      <MenuContent className="file-scope-menu" align="end" sideOffset={6}>
        <MenuItem className="file-scope-menu__item" onSelect={() => onSelect(undefined)}>
          <span>
            <strong>All backups</strong>
            <small>Search every Flow</small>
          </span>
        </MenuItem>
        {flows.map((flow) => (
          <MenuItem
            key={flow.id}
            className="file-scope-menu__item"
            onSelect={() => onSelect(flow.id)}
          >
            <span>
              <strong>{flow.name}</strong>
              <small>
                {flow.source.name} to {flow.destination.name}
              </small>
            </span>
          </MenuItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

const stateFilters: FileFilter[] = ["verified", "in_progress", "failed", "deleted_from_source"];
const kindFilters = Object.keys(entryKindLabels) as EntryKind[];

function FileFilterMenu({
  filters,
  kinds,
  tagQuery,
  noteQuery,
  minSize,
  maxSize,
  limit,
  onToggle,
  onToggleKind,
  onTagQuery,
  onNoteQuery,
  onMinSize,
  onMaxSize,
  onLimit,
  onClear,
}: {
  filters: FileFilter[];
  kinds: EntryKind[];
  tagQuery: string;
  noteQuery: string;
  minSize: string;
  maxSize: string;
  limit: number;
  onToggle: (filter: FileFilter) => void;
  onToggleKind: (kind: EntryKind) => void;
  onTagQuery: (value: string) => void;
  onNoteQuery: (value: string) => void;
  onMinSize: (value: string) => void;
  onMaxSize: (value: string) => void;
  onLimit: (value: number) => void;
  onClear: () => void;
}) {
  const extraActive =
    (tagQuery.trim() ? 1 : 0) +
    (noteQuery.trim() ? 1 : 0) +
    (minSize.trim() ? 1 : 0) +
    (maxSize.trim() ? 1 : 0) +
    (limit !== 500 ? 1 : 0);

  return (
    <FilterMenu
      label="File filters"
      extraActive={extraActive}
      onClear={onClear}
      sections={[
        {
          title: "Kind",
          columns: 2,
          options: kindFilters.map((kind) => ({ value: kind, label: entryKindLabels[kind] })),
          selected: kinds,
          onToggle: (value) => onToggleKind(value as EntryKind),
        },
        {
          title: "State",
          options: stateFilters.map((filter) => ({ value: filter, label: filterLabels[filter] })),
          selected: filters,
          onToggle: (value) => onToggle(value as FileFilter),
        },
        {
          title: "Index",
          options: [{ value: "metadata_offloaded", label: filterLabels.metadata_offloaded }],
          selected: filters,
          onToggle: (value) => onToggle(value as FileFilter),
        },
      ]}
    >
      {/* Keys stay in the fields: the menu's type-ahead would move focus to an option. */}
      <div
        className="file-filter-menu__fields"
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => event.stopPropagation()}
      >
        <label>
          <span>Tag</span>
          <input
            value={tagQuery}
            onChange={(event) => onTagQuery(event.currentTarget.value)}
            placeholder="keyword"
          />
        </label>
        <label>
          <span>Note contains</span>
          <input
            value={noteQuery}
            onChange={(event) => onNoteQuery(event.currentTarget.value)}
            placeholder="text"
          />
        </label>
        <div className="file-filter-menu__size-row">
          <label>
            <span>Min MB</span>
            <input
              inputMode="decimal"
              value={minSize}
              onChange={(event) => onMinSize(event.currentTarget.value)}
              placeholder="0"
            />
          </label>
          <label>
            <span>Max MB</span>
            <input
              inputMode="decimal"
              value={maxSize}
              onChange={(event) => onMaxSize(event.currentTarget.value)}
              placeholder="Any"
            />
          </label>
        </div>
        <div className="file-filter-menu__field">
          <span>Limit</span>
          <Select
            aria-label="Limit"
            value={String(limit)}
            onValueChange={(next) => onLimit(Number(next))}
            options={LIMIT_OPTIONS}
          />
        </div>
      </div>
    </FilterMenu>
  );
}

function FileBreadcrumbs({
  selectedFlow,
  prefix,
  onRoot,
  onPrefix,
}: {
  selectedFlow: FlowSummary | undefined;
  prefix: string;
  onRoot: () => void;
  onPrefix: (prefix: string) => void;
}) {
  const parts = prefix.split(/[\\/]/).filter(Boolean);
  return (
    <nav className="file-breadcrumbs" aria-label="Browse path">
      <button type="button" onClick={onRoot}>
        All backups
      </button>
      {selectedFlow ? (
        <>
          <ChevronRight size={14} aria-hidden="true" />
          <button type="button" onClick={() => onPrefix("")}>
            {selectedFlow.name}
          </button>
        </>
      ) : null}
      {parts.map((part, index) => {
        const crumbPrefix = parts.slice(0, index + 1).join("/");
        return (
          <span key={crumbPrefix} className="file-breadcrumbs__part">
            <ChevronRight size={14} aria-hidden="true" />
            <button type="button" onClick={() => onPrefix(crumbPrefix)}>
              {part}
            </button>
          </span>
        );
      })}
    </nav>
  );
}

function FileRow({
  entry,
  selected,
  depth = 0,
  showFlow,
  expanded,
  hasChildren,
  onToggle,
  onSelect,
  onOpen,
}: {
  entry: BrowseFileEntry;
  selected: boolean;
  depth?: number;
  showFlow: boolean;
  expanded?: boolean;
  hasChildren?: boolean;
  onToggle?: () => void;
  onSelect: () => void;
  onOpen?: () => void;
}) {
  const canExpand = entry.kind === "folder" && hasChildren;
  return (
    <EntryRow
      kind={entry.kind}
      name={entry.name}
      path={entry.path}
      selected={selected}
      depth={depth}
      expanded={canExpand ? expanded : undefined}
      onToggle={canExpand ? onToggle : undefined}
      onSelect={onSelect}
      onOpen={canOpenEntry(entry) ? onOpen : undefined}
      size={formatBytes(entry.size)}
      badge={
        <StatusBadge tone={fileStateTone(entry.state)}>{stateLabels[entry.state]}</StatusBadge>
      }
      meta={
        <>
          <span className="file-row__meta-line">
            {showFlow ? (
              <span className="file-row__flow">
                {entry.flow_name} on {entry.destination_name}
              </span>
            ) : null}
            <span className="file-row__kind">{kindLabels[entry.kind]}</span>
          </span>
          {(entry.tags?.length ?? 0) > 0 || entry.note ? (
            <span className="file-entry-badges">
              <FileTagPreview tags={entry.tags} compact />
              <FileNotePreview note={entry.note} compact />
            </span>
          ) : null}
        </>
      }
    />
  );
}

function TreeView({
  entries,
  selectedId,
  expandedFolderKeys,
  showFlow,
  onSelect,
  onToggleFolder,
  onOpenEntry,
}: {
  entries: BrowseFileEntry[];
  selectedId: number | undefined;
  expandedFolderKeys: Set<string>;
  showFlow: boolean;
  onSelect: (entry: BrowseFileEntry) => void;
  onToggleFolder: (entry: BrowseFileEntry) => void;
  onOpenEntry: (entry: BrowseFileEntry) => void;
}) {
  const entryByPath = useMemo(() => {
    const nextEntries = new Map<string, BrowseFileEntry>();
    for (const entry of entries) nextEntries.set(fileEntryKey(entry), entry);
    return nextEntries;
  }, [entries]);

  const visibleEntries = useMemo(
    () =>
      entries.filter((entry) =>
        ancestorPaths(entry.path).every((ancestor) => {
          const ancestorEntry = entryByPath.get(`${entry.flow_id}:${ancestor}`);
          return !ancestorEntry || expandedFolderKeys.has(fileEntryKey(ancestorEntry));
        }),
      ),
    [entries, entryByPath, expandedFolderKeys],
  );

  const childCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const entry of entries) {
      const parent = parentPath(entry.path);
      if (!parent) continue;
      const parentKey = `${entry.flow_id}:${parent}`;
      counts.set(parentKey, (counts.get(parentKey) ?? 0) + 1);
    }
    return counts;
  }, [entries]);

  return (
    <VirtualizedList
      className="file-tree"
      items={visibleEntries}
      getKey={(entry) => String(entry.id)}
      ariaLabel={showFlow ? "Backed-up files grouped by Flow" : "Backed-up files"}
      selectedKey={selectedId === undefined ? undefined : String(selectedId)}
      onSelectedKeyChange={(key) => {
        const entry = visibleEntries.find((item) => String(item.id) === key);
        if (entry) onSelect(entry);
      }}
      estimateSize={62}
      height="100%"
      renderItem={(entry) => (
        <FileRow
          entry={entry}
          selected={entry.id === selectedId}
          depth={pathDepth(entry.path)}
          showFlow={showFlow}
          expanded={expandedFolderKeys.has(fileEntryKey(entry))}
          hasChildren={(childCounts.get(fileEntryKey(entry)) ?? 0) > 0}
          onToggle={() => onToggleFolder(entry)}
          onSelect={() => onSelect(entry)}
          onOpen={() => onOpenEntry(entry)}
        />
      )}
    />
  );
}

/**
 * Whether a double-click can open `entry`. A folder opens in Browse. A file opens in its
 * app: the native side picks the original on this computer first, then the backup copy,
 * and says why when it can reach neither.
 */
function canOpenEntry(entry: BrowseFileEntry) {
  return entry.kind === "folder" || entry.kind === "file";
}

/**
 * Click handlers for a list row or card. A single click selects the entry so the
 * inspector can tag or note it, folders included. Double-click or Enter opens it, as
 * in Finder and Explorer.
 */
function entryActivation(
  entry: BrowseFileEntry,
  onSelect: (entry: BrowseFileEntry) => void,
  onOpenEntry: (entry: BrowseFileEntry) => void,
) {
  if (!canOpenEntry(entry)) return { onClick: () => onSelect(entry) };
  return {
    onClick: () => onSelect(entry),
    onDoubleClick: () => onOpenEntry(entry),
    onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => {
      if (event.key !== "Enter") return;
      event.preventDefault();
      onOpenEntry(entry);
    },
  };
}

function ListView({
  entries,
  selectedId,
  showFlow,
  onSelect,
  onOpenEntry,
  sortKey,
  sortDirection,
  onSort,
}: {
  entries: BrowseFileEntry[];
  selectedId: number | undefined;
  showFlow: boolean;
  onSelect: (entry: BrowseFileEntry) => void;
  onOpenEntry: (entry: BrowseFileEntry) => void;
  sortKey: FileSortKey;
  sortDirection: SortDirection;
  onSort: (key: FileSortKey) => void;
}) {
  const sortLabel = (key: FileSortKey) =>
    `${sortLabels[key]}${sortKey === key ? `, sorted ${sortDirection}` : ""}`;
  const sortMark = (key: FileSortKey) => {
    if (sortKey !== key) return null;
    const Icon = sortDirection === "asc" ? ArrowUpNarrowWide : ArrowDownWideNarrow;
    return <Icon size={13} aria-hidden="true" />;
  };

  return (
    <div
      className={`file-list${showFlow ? " file-list--with-flow" : ""}`}
      role="table"
      aria-label="Backed-up files"
    >
      <div className="file-list__header" role="row">
        <button
          type="button"
          role="columnheader"
          aria-label={sortLabel("name")}
          onClick={() => onSort("name")}
        >
          <span>{sortLabels.name}</span>
          {sortMark("name")}
        </button>
        {showFlow ? (
          <span role="columnheader" className="file-list__flow-heading">
            Flow
          </span>
        ) : null}
        <button
          type="button"
          role="columnheader"
          aria-label={sortLabel("kind")}
          onClick={() => onSort("kind")}
        >
          <span>{sortLabels.kind}</span>
          {sortMark("kind")}
        </button>
        <button
          type="button"
          role="columnheader"
          aria-label={sortLabel("size")}
          onClick={() => onSort("size")}
        >
          <span>{sortLabels.size}</span>
          {sortMark("size")}
        </button>
        <button
          type="button"
          role="columnheader"
          aria-label={sortLabel("modified")}
          onClick={() => onSort("modified")}
        >
          <span>{sortLabels.modified}</span>
          {sortMark("modified")}
        </button>
        <span role="columnheader">Tags</span>
        <span role="columnheader">Note</span>
        <button
          type="button"
          role="columnheader"
          aria-label={sortLabel("state")}
          onClick={() => onSort("state")}
        >
          <span>{sortLabels.state}</span>
          {sortMark("state")}
        </button>
      </div>
      {entries.map((entry) => (
        <button
          key={entry.id}
          type="button"
          className={`file-list-row${entry.id === selectedId ? " file-list-row--selected" : ""}`}
          role="row"
          aria-pressed={entry.id === selectedId}
          {...entryActivation(entry, onSelect, onOpenEntry)}
        >
          <span className="file-list-row__name" role="cell">
            <span className="file-row__icon">
              <FileTypeIcon entry={entry} />
            </span>
            <span>
              <strong>{entry.name || entry.path}</strong>
              <small>
                <PathText path={entry.path} />
              </small>
            </span>
          </span>
          {showFlow ? (
            <span role="cell">
              {entry.flow_name} on {entry.destination_name}
            </span>
          ) : null}
          <span role="cell">{kindLabels[entry.kind]}</span>
          <span role="cell" className="file-list-row__number">
            {formatBytes(entry.size)}
          </span>
          <span role="cell">{formatCompactDate(entry.modified_ms)}</span>
          <span role="cell" className="file-list-row__quiet">
            <FileTagPreview tags={entry.tags} />
          </span>
          <span role="cell" className="file-list-row__quiet">
            <FileNotePreview note={entry.note} />
          </span>
          <span role="cell" className="file-list-row__state">
            <StatusBadge tone={fileStateTone(entry.state)}>{stateLabels[entry.state]}</StatusBadge>
          </span>
        </button>
      ))}
    </div>
  );
}

function GridView({
  entries,
  selectedId,
  onSelect,
  onOpenEntry,
}: {
  entries: BrowseFileEntry[];
  selectedId: number | undefined;
  onSelect: (entry: BrowseFileEntry) => void;
  onOpenEntry: (entry: BrowseFileEntry) => void;
}) {
  return (
    <div className="file-card-grid" role="list" aria-label="Backed-up files">
      {entries.map((entry) => (
        <button
          type="button"
          key={entry.id}
          className={`file-card${entry.id === selectedId ? " file-card--selected" : ""}`}
          aria-pressed={entry.id === selectedId}
          {...entryActivation(entry, onSelect, onOpenEntry)}
        >
          <span className="file-card__icon">
            <FileTypeIcon entry={entry} />
          </span>
          <span className="file-card__text">
            <strong title={entry.name || entry.path}>{entry.name || entry.path}</strong>
            <small>
              <PathText path={entry.path} />
            </small>
          </span>
          {(entry.tags?.length ?? 0) > 0 || entry.note ? (
            <span className="file-card__badges">
              <FileTagPreview tags={entry.tags} compact />
              <FileNotePreview note={entry.note} compact />
            </span>
          ) : null}
          <span className="file-card__footer">
            {/* The icon already shows file or folder. Keep the word for screen readers
                only, so the size and the state fit on one line in a narrow card. */}
            <span className="file-card__size">
              <span className="sr-only">{kindLabels[entry.kind]}, </span>
              {formatBytes(entry.size)}
            </span>
            <StatusBadge tone={fileStateTone(entry.state)}>{stateLabels[entry.state]}</StatusBadge>
          </span>
        </button>
      ))}
    </div>
  );
}

/**
 * Details for the selected entry: the facts, then tags and a note, then Restore and Reveal.
 * The Flow shows only in All backups, because on a Flow's page the header already names it.
 */
function FileInspector({
  entry,
  showFlow,
  onClose,
}: {
  entry: BrowseFileEntry;
  showFlow: boolean;
  onClose: () => void;
}) {
  const addTag = useAddFileTag();
  const removeTag = useRemoveFileTag();
  const saveNote = useSaveFileNote();
  const reveal = useRevealFileInDestination();
  const [tagInput, setTagInput] = useState("");
  const [tagError, setTagError] = useState<string | undefined>();
  const [removedTag, setRemovedTag] = useState<string | undefined>();
  const [noteDraft, setNoteDraft] = useState(entry.note ?? "");
  const [message, setMessage] = useState<string | undefined>();
  const [error, setError] = useState<string | undefined>();
  const noteDirty = noteDraft !== (entry.note ?? "");
  const isMutating = addTag.isPending || removeTag.isPending || saveNote.isPending;
  const entryTags = entry.tags ?? [];

  useEffect(() => {
    setTagInput("");
    setTagError(undefined);
    setRemovedTag(undefined);
    setNoteDraft(entry.note ?? "");
    setMessage(undefined);
    setError(undefined);
  }, [entry.id, entry.note]);

  const submitTag = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextTag = tagInput.trim();
    setTagError(undefined);
    setMessage(undefined);
    setError(undefined);

    if (!nextTag) {
      setTagError("Enter a tag first.");
      return;
    }
    if (entryTags.some((tag) => tag.toLowerCase() === nextTag.toLowerCase())) {
      setTagError("That tag is already on this entry.");
      return;
    }

    try {
      await addTag.mutateAsync({ fileId: entry.id, tag: nextTag });
      setTagInput("");
      setMessage(`Added tag "${nextTag}".`);
    } catch (mutationError) {
      setError(getUserFacingMessage(mutationError));
    }
  };

  const removeExistingTag = async (tag: string) => {
    setMessage(undefined);
    setError(undefined);
    try {
      await removeTag.mutateAsync({ fileId: entry.id, tag });
      setRemovedTag(tag);
      setMessage(`Removed tag "${tag}".`);
    } catch (mutationError) {
      setError(getUserFacingMessage(mutationError));
    }
  };

  const undoTagRemoval = async () => {
    if (!removedTag) return;
    const tag = removedTag;
    setMessage(undefined);
    setError(undefined);
    try {
      await addTag.mutateAsync({ fileId: entry.id, tag });
      setRemovedTag(undefined);
      setMessage(`Restored tag "${tag}".`);
    } catch (mutationError) {
      setError(getUserFacingMessage(mutationError));
    }
  };

  const saveNoteDraft = async (body: string) => {
    setMessage(undefined);
    setError(undefined);
    try {
      await saveNote.mutateAsync({ fileId: entry.id, body });
      setMessage(body.trim() ? "Note saved." : "Note removed.");
    } catch (mutationError) {
      setError(getUserFacingMessage(mutationError));
    }
  };

  const removeExistingNote = async () => {
    if (entry.note && noteDirty) {
      const confirmed = window.confirm(
        "Discard the unsaved note changes and remove the saved note?",
      );
      if (!confirmed) return;
    }
    setNoteDraft("");
    await saveNoteDraft("");
  };

  const revealDestination = async () => {
    setMessage(undefined);
    setError(undefined);
    try {
      await reveal.mutateAsync(entry.id);
      setMessage("Opened in the file browser.");
    } catch (mutationError) {
      setError(getUserFacingMessage(mutationError));
    }
  };

  const inBucket = entry.destination_path?.startsWith("s3://");
  const revealDisabledReason =
    !entry.destination_path || inBucket
      ? "Only a backup copy on a local drive can be shown."
      : !entry.destination_reachable
        ? "The backup drive is not connected."
        : undefined;
  const revealDisabledHintId = useId();

  const showSize = entry.kind === "file";

  return (
    <InspectorPanel title={entry.name || entry.path} description={entry.path} onClose={onClose}>
      <div className="file-inspector">
        <dl className="file-inspector__details">
          <div>
            <dt>Status</dt>
            <dd className="file-inspector__status">
              <StatusBadge tone={fileStateTone(entry.state)}>
                {stateLabels[entry.state]}
              </StatusBadge>
              {entry.state_changed_at ? <RelativeTime value={entry.state_changed_at} /> : null}
            </dd>
          </div>
          {entry.error ? (
            <div>
              <dt>Problem</dt>
              <dd className="file-inspector__problem">{entryErrorText(entry.error)}</dd>
            </div>
          ) : null}
          {showFlow ? (
            <div>
              <dt>Flow</dt>
              <dd>{entry.flow_name}</dd>
            </div>
          ) : null}
          {showSize ? (
            <div>
              <dt>Size</dt>
              <dd>{formatBytes(entry.size)}</dd>
            </div>
          ) : null}
          <div>
            <dt>Modified</dt>
            <dd>{formatDate(entry.modified_ms)}</dd>
          </div>
          <div>
            <dt>Backup copy</dt>
            <dd>{entry.destination_path ?? entry.destination_name}</dd>
          </div>
        </dl>

        <section className="file-inspector__section" aria-labelledby={`tags-${entry.id}`}>
          <h3 id={`tags-${entry.id}`}>Tags</h3>
          {entryTags.length > 0 ? (
            <div className="file-inspector__tags" aria-label="Saved tags">
              {entryTags.map((tag) => (
                <span key={tag} className="file-inspector__tag">
                  <span>{tag}</span>
                  <button
                    type="button"
                    onClick={() => void removeExistingTag(tag)}
                    disabled={removeTag.isPending}
                    aria-label={`Remove ${tag} tag`}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                </span>
              ))}
            </div>
          ) : null}
          <form className="file-inspector__tag-form" onSubmit={submitTag}>
            <input
              id={`tag-input-${entry.id}`}
              aria-label="Add tag"
              value={tagInput}
              onChange={(event) => {
                setTagInput(event.currentTarget.value);
                setTagError(undefined);
              }}
              placeholder="Add a tag"
            />
            <Button type="submit" size="small" disabled={addTag.isPending || !tagInput.trim()}>
              Add
            </Button>
          </form>
          {tagError ? <p className="file-inspector__field-error">{tagError}</p> : null}
          {removedTag ? (
            <button type="button" className="file-inspector__undo" onClick={undoTagRemoval}>
              <Undo2 size={14} aria-hidden="true" />
              Undo remove "{removedTag}"
            </button>
          ) : null}
        </section>

        <section className="file-inspector__section" aria-labelledby={`note-${entry.id}`}>
          <h3 id={`note-${entry.id}`}>Note</h3>
          <textarea
            id={`note-input-${entry.id}`}
            className="file-inspector__note"
            aria-labelledby={`note-${entry.id}`}
            value={noteDraft}
            onChange={(event) => setNoteDraft(event.currentTarget.value)}
            placeholder="Add a note. Search finds it."
            rows={3}
          />
          {noteDirty || entry.note ? (
            <div className="file-inspector__note-actions">
              {noteDirty ? (
                <Button
                  type="button"
                  size="small"
                  disabled={saveNote.isPending}
                  onClick={() => void saveNoteDraft(noteDraft)}
                >
                  Save note
                </Button>
              ) : null}
              {entry.note ? (
                <Button
                  type="button"
                  size="small"
                  variant="ghost"
                  disabled={saveNote.isPending}
                  onClick={() => void removeExistingNote()}
                >
                  <Trash2 size={15} aria-hidden="true" />
                  Remove note
                </Button>
              ) : null}
            </div>
          ) : null}
        </section>

        {message ? (
          <p className="file-inspector__message" aria-live="polite">
            {message}
          </p>
        ) : null}
        {error ? (
          <p className="file-inspector__error" role="alert">
            {error}
          </p>
        ) : null}
        <div className="file-inspector__actions">
          <Button asChild size="small">
            <Link
              to={`/flows/${entry.flow_id}?restore=1`}
              aria-label="Open Flow Restore"
              title="Open Flow Restore"
            >
              <RotateCcw size={15} aria-hidden="true" />
              Restore
            </Link>
          </Button>
          <DisabledHint id={revealDisabledHintId} reason={revealDisabledReason}>
            <Button
              type="button"
              size="small"
              variant="secondary"
              disabled={Boolean(revealDisabledReason) || reveal.isPending}
              onClick={revealDestination}
              title="Show the backup copy in the file browser"
              aria-describedby={revealDisabledReason ? revealDisabledHintId : undefined}
            >
              <FolderOpen size={15} aria-hidden="true" />
              Show backup copy
            </Button>
          </DisabledHint>
        </div>

        {isMutating ? (
          <span className="sr-only" role="status">
            Saving file metadata
          </span>
        ) : null}
      </div>
    </InspectorPanel>
  );
}

export function FileBrowserSurface({ lockedFlow }: FileBrowserSurfaceProps) {
  const [searchParams] = useSearchParams();
  const flows = useFlows();
  const initialFlowId = Number(searchParams.get("flow"));
  const [query, setQuery] = useState(searchParams.get("query") ?? "");
  const [selectedFlowId, setSelectedFlowId] = useState<number | undefined>(
    lockedFlow?.id ??
      (Number.isFinite(initialFlowId) && initialFlowId > 0 ? initialFlowId : undefined),
  );
  const [prefix, setPrefix] = useState("");
  const [view, setView] = useState<BrowseView>(
    searchParams.get("view") === "list" || searchParams.get("view") === "grid"
      ? (searchParams.get("view") as BrowseView)
      : "tree",
  );
  const [filters, setFilters] = useState<FileFilter[]>(() =>
    filtersFromUrl(searchParams.get("state")),
  );
  const [kinds, setKinds] = useState<EntryKind[]>([]);
  const [tagQuery, setTagQuery] = useState(searchParams.get("tag") ?? "");
  const [noteQuery, setNoteQuery] = useState(searchParams.get("note") ?? "");
  const [minSize, setMinSize] = useState(searchParams.get("min_mb") ?? "");
  const [maxSize, setMaxSize] = useState(searchParams.get("max_mb") ?? "");
  const [limit, setLimit] = useState(Number(searchParams.get("limit")) || 500);
  const [sortKey, setSortKey] = useState<FileSortKey>("path");
  const [sortDirection, setSortDirection] = useState<SortDirection>("asc");
  const [expandedFolderKeys, setExpandedFolderKeys] = useState<Set<string>>(new Set());
  const [selectedId, setSelectedId] = useState<number | undefined>(
    () => Number(searchParams.get("file")) || undefined,
  );
  const [openNotice, setOpenNotice] = useState<
    { tone: "info" | "error"; text: string } | undefined
  >();
  const openFile = useOpenFileInDestination();

  const selectedFlow = lockedFlow ?? flows.data?.find((flow) => flow.id === selectedFlowId);
  const browseInput = useMemo(
    () => ({
      flow_id: lockedFlow?.id ?? selectedFlowId,
      prefix: (lockedFlow?.id ?? selectedFlowId) && prefix ? prefix : undefined,
      query: query.trim() || undefined,
      kinds,
      states: filters.flatMap((filter) => {
        if (filter === "verified") return ["verified", "copied"];
        if (filter === "deleted_from_source") return ["deleted_from_source"];
        if (filter === "failed") return ["failed"];
        if (filter === "in_progress") return ["pending", "copying"];
        return [];
      }),
      tags: tagQuery.trim()
        ? tagQuery
            .split(",")
            .map((tag) => tag.trim())
            .filter(Boolean)
        : undefined,
      note_query: noteQuery.trim() || undefined,
      min_size: mbFilterToBytes(minSize),
      max_size: mbFilterToBytes(maxSize),
      sort: sortKey,
      descending: sortDirection === "desc",
      limit,
    }),
    [
      filters,
      kinds,
      limit,
      lockedFlow?.id,
      maxSize,
      minSize,
      noteQuery,
      prefix,
      query,
      selectedFlowId,
      sortDirection,
      sortKey,
      tagQuery,
    ],
  );
  const files = useBrowseFiles(browseInput);
  const rawEntries = files.data?.entries ?? emptyFileEntries;
  // The backend applies the same filters. This keeps the list right while a new
  // request is in flight. Options in one group widen the result, groups narrow it.
  const entries = useMemo(() => {
    if (filters.length === 0 && kinds.length === 0) return rawEntries;
    const states = filters.filter((filter) => filter !== "metadata_offloaded");
    return rawEntries.filter(
      (entry) =>
        matchesAny(kinds, entry.kind) &&
        (states.length === 0 || states.some((filter) => entryMatchesState(entry, filter))) &&
        (!filters.includes("metadata_offloaded") || entry.meta_offloaded),
    );
  }, [filters, kinds, rawEntries]);
  const sortedEntries = useMemo(() => {
    const nextEntries = [...entries].sort((a, b) => compareEntries(a, b, sortKey));
    return sortDirection === "asc" ? nextEntries : nextEntries.reverse();
  }, [entries, sortDirection, sortKey]);
  const selectedEntry = sortedEntries.find((entry) => entry.id === selectedId);
  const showFlow = selectedFlowId === undefined;
  const activeListFilters = filters.length + kinds.length;
  const hasAdvancedFilters =
    activeListFilters > 0 ||
    Boolean(tagQuery.trim()) ||
    Boolean(noteQuery.trim()) ||
    Boolean(minSize.trim()) ||
    Boolean(maxSize.trim()) ||
    limit !== 500;

  useEffect(() => {
    const nextKeys = sortedEntries.filter((entry) => entry.kind === "folder").map(fileEntryKey);
    setExpandedFolderKeys((current) => {
      if (current.size === nextKeys.length && nextKeys.every((key) => current.has(key))) {
        return current;
      }
      return new Set(nextKeys);
    });
  }, [
    browseInput.flow_id,
    browseInput.prefix,
    browseInput.query,
    activeListFilters,
    sortedEntries,
  ]);

  useEffect(() => {
    if (lockedFlow) {
      setSelectedFlowId(lockedFlow.id);
    }
  }, [lockedFlow]);

  useEffect(() => {
    if (!selectedId) return;
    if (sortedEntries.some((entry) => entry.id === selectedId)) return;
    setSelectedId(undefined);
  }, [selectedId, sortedEntries]);

  const chooseSort = (key: FileSortKey) => {
    if (sortKey === key) {
      setSortDirection((current) => (current === "asc" ? "desc" : "asc"));
      return;
    }
    setSortKey(key);
    setSortDirection(key === "modified" || key === "size" ? "desc" : "asc");
  };

  const selectFlow = (flowId: number | undefined) => {
    if (lockedFlow) return;
    setSelectedFlowId(flowId);
    setPrefix("");
    setSelectedId(undefined);
  };

  const toggleFilter = (filter: FileFilter) => {
    setFilters((current) => toggleValue(current, filter));
    setSelectedId(undefined);
  };

  const toggleKind = (kind: EntryKind) => {
    setKinds((current) => toggleValue(current, kind));
    setSelectedId(undefined);
  };

  const openPrefix = (nextPrefix: string) => {
    setPrefix(nextPrefix);
    setSelectedId(undefined);
  };

  const openFolder = (entry: BrowseFileEntry) => {
    if (entry.kind !== "folder" || query.trim()) return;

    if (!lockedFlow && selectedFlowId === undefined) {
      setSelectedFlowId(entry.flow_id);
    }
    setPrefix(entry.path);
    setSelectedId(undefined);
  };

  const selectEntry = (entry: BrowseFileEntry) => {
    setSelectedId(entry.id);
  };

  const openEntry = (entry: BrowseFileEntry) => {
    setOpenNotice(undefined);
    if (entry.kind === "folder") {
      openFolder(entry);
      return;
    }
    openFile.mutate(entry.id, {
      onSuccess: (outcome) => {
        if (outcome === "revealed") {
          setOpenNotice({
            tone: "info",
            text: `No app opened ${entry.name || entry.path}, so nodh showed it in the file browser instead.`,
          });
        }
      },
      onError: (error) => setOpenNotice({ tone: "error", text: getUserFacingMessage(error) }),
    });
  };

  const folderKeys = sortedEntries.filter((entry) => entry.kind === "folder").map(fileEntryKey);
  const noneExpanded = folderKeys.every((key) => !expandedFolderKeys.has(key));

  const toggleTreeFolder = (entry: BrowseFileEntry) => {
    const key = fileEntryKey(entry);
    setExpandedFolderKeys((current) => {
      const next = new Set(current);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      return next;
    });
  };

  return (
    <InspectorLayout
      className="file-browser-layout"
      inspector={
        selectedEntry ? (
          <FileInspector
            entry={selectedEntry}
            showFlow={!lockedFlow}
            onClose={() => setSelectedId(undefined)}
          />
        ) : undefined
      }
    >
      <section className="file-browser" aria-label="Backed-up files">
        <DataToolbar
          label="Browse files"
          search={{
            label: "Search backed-up files",
            placeholder: "Search by name or path",
            value: query,
            onChange: (event) => setQuery(event.currentTarget.value),
          }}
          filterMenu={
            <>
              {lockedFlow ? null : (
                <FlowScopeMenu
                  flows={flows.data ?? []}
                  selectedFlowId={selectedFlowId}
                  onSelect={selectFlow}
                />
              )}
              <FileFilterMenu
                filters={filters}
                kinds={kinds}
                tagQuery={tagQuery}
                noteQuery={noteQuery}
                minSize={minSize}
                maxSize={maxSize}
                limit={limit}
                onToggle={toggleFilter}
                onToggleKind={toggleKind}
                onTagQuery={(value) => {
                  setTagQuery(value);
                  setSelectedId(undefined);
                }}
                onNoteQuery={(value) => {
                  setNoteQuery(value);
                  setSelectedId(undefined);
                }}
                onMinSize={(value) => {
                  setMinSize(value);
                  setSelectedId(undefined);
                }}
                onMaxSize={(value) => {
                  setMaxSize(value);
                  setSelectedId(undefined);
                }}
                onLimit={(value) => {
                  setLimit(value);
                  setSelectedId(undefined);
                }}
                onClear={() => {
                  setFilters([]);
                  setKinds([]);
                  setTagQuery("");
                  setNoteQuery("");
                  setMinSize("");
                  setMaxSize("");
                  setLimit(500);
                  setSelectedId(undefined);
                }}
              />
              <SortMenu
                label="Sort backed-up files"
                fields={sortLabels}
                sortKey={sortKey}
                sortDirection={sortDirection}
                onSortKey={chooseSort}
                onSortDirection={setSortDirection}
              />
            </>
          }
        >
          <ViewSwitcher
            label="File view mode"
            value={view}
            options={viewOptions}
            onChange={setView}
          />
        </DataToolbar>
        <div className="file-browser__subbar">
          <FileBreadcrumbs
            selectedFlow={selectedFlow}
            prefix={prefix}
            onRoot={() => {
              if (lockedFlow) {
                openPrefix("");
                return;
              }
              selectFlow(undefined);
            }}
            onPrefix={openPrefix}
          />
          {view === "tree" && folderKeys.length > 0 ? (
            <div className="file-browser__tree-actions">
              {/* One toggle: it expands a fully closed tree and closes any other. */}
              <Button
                type="button"
                variant="ghost"
                size="small"
                onClick={() =>
                  setExpandedFolderKeys(noneExpanded ? new Set(folderKeys) : new Set())
                }
              >
                {noneExpanded ? (
                  <ChevronsUpDown size={14} aria-hidden="true" />
                ) : (
                  <ChevronsDownUp size={14} aria-hidden="true" />
                )}
                {noneExpanded ? "Expand all" : "Collapse all"}
              </Button>
            </div>
          ) : null}
          <span className="file-browser__count">
            {files.data
              ? `${sortedEntries.length}${activeListFilters > 0 ? ` of ${files.data.returned}` : ""}${
                  files.data.truncated ? "+" : ""
                } entries`
              : "Loading entries"}
          </span>
        </div>
        {flows.isError || files.isError ? (
          <section className="inline-state inline-state--error" role="alert">
            <h2>Files are unavailable</h2>
            <p>{getUserFacingMessage(flows.error ?? files.error)}</p>
          </section>
        ) : files.isPending ? (
          <SkeletonList label="Loading backed-up files" count={8} />
        ) : sortedEntries.length === 0 ? (
          <EmptyState
            title={
              query.trim() || hasAdvancedFilters ? "No matching files" : "No backed-up files yet"
            }
            description={
              query.trim()
                ? "Try a different search or clear the current filters."
                : hasAdvancedFilters
                  ? "Clear the active filters to show backed-up files again."
                  : "Run a backup Flow before browsing files here."
            }
            action={
              query.trim() ? (
                <Button type="button" variant="secondary" onClick={() => setQuery("")}>
                  <SearchX size={16} aria-hidden="true" /> Clear search
                </Button>
              ) : hasAdvancedFilters ? (
                <Button
                  type="button"
                  variant="secondary"
                  onClick={() => {
                    setFilters([]);
                    setKinds([]);
                    setTagQuery("");
                    setNoteQuery("");
                    setMinSize("");
                    setMaxSize("");
                    setLimit(500);
                    setSelectedId(undefined);
                  }}
                >
                  <Filter size={16} aria-hidden="true" /> Clear filters
                </Button>
              ) : undefined
            }
          />
        ) : (
          <div className={`file-browser__content file-browser__content--${view}`}>
            {view === "tree" ? (
              <TreeView
                entries={sortedEntries}
                selectedId={selectedId}
                expandedFolderKeys={expandedFolderKeys}
                showFlow={showFlow}
                onSelect={selectEntry}
                onToggleFolder={toggleTreeFolder}
                onOpenEntry={openEntry}
              />
            ) : view === "list" ? (
              <ListView
                entries={sortedEntries}
                selectedId={selectedId}
                showFlow={showFlow}
                onSelect={selectEntry}
                onOpenEntry={openEntry}
                sortKey={sortKey}
                sortDirection={sortDirection}
                onSort={chooseSort}
              />
            ) : (
              <GridView
                entries={sortedEntries}
                selectedId={selectedId}
                onSelect={selectEntry}
                onOpenEntry={openEntry}
              />
            )}
          </div>
        )}
        {openNotice ? (
          <p
            className={`file-browser__footer-note${openNotice.tone === "error" ? " file-browser__footer-note--warning" : ""}`}
            role={openNotice.tone === "error" ? "alert" : "status"}
          >
            <CircleAlert size={15} aria-hidden="true" />
            {openNotice.text}
          </p>
        ) : null}
        {files.data?.truncated ? (
          <p className="file-browser__footer-note file-browser__footer-note--warning">
            <CircleAlert size={15} aria-hidden="true" />
            First {files.data.limit} entries shown. Search or choose a Flow to narrow results.
            <span aria-hidden="true">·</span>
            <ShieldCheck size={15} aria-hidden="true" />
            Read-only browse.
          </p>
        ) : (
          <p className="file-browser__footer-note">
            <ShieldCheck size={15} aria-hidden="true" />
            Double-click a file to open it. nodh opens the original on this computer, or the backup
            copy if the original is gone. Nothing is restored or deleted here.
          </p>
        )}
      </section>
    </InspectorLayout>
  );
}

export function FilesPage() {
  const location = useLocation();
  return (
    <main className="page file-browser-page" id="main-content">
      <PageHeader
        eyebrow="Workspace"
        title="Browse"
        description="Search and inspect backed-up paths across every Flow."
      />
      {/* Quick search can open Browse again with new words while it is on screen. A new
          key per navigation starts the surface fresh from the URL. */}
      <FileBrowserSurface key={location.key} />
    </main>
  );
}
