import { useMemo, useState } from "react";
import { ChevronsDownUp, ChevronsUpDown, List, TreePine } from "lucide-react";

import { Button } from "@/components/ui/button";
import { DataToolbar } from "@/components/ui/data-toolbar";
import { FilterMenu, matchesAny, toggleValue } from "@/components/ui/filter-menu";
import { SortMenu, type SortDirection } from "@/components/ui/sort-menu";
import { StatusBadge, type StatusTone } from "@/components/ui/status-badge";
import { ViewSwitcher, type ViewOption } from "@/components/ui/view-switcher";
import { VirtualizedList } from "@/components/ui/virtualized-list";
import { EntryRow, entryKindLabels, type EntryKind } from "@/features/files/entry-row";
import type { CheckChangesGroup } from "@/schemas/backup-operation";
import { formatBytes } from "@/lib/format";

type ChangeAction = CheckChangesGroup["action"];
type ChangesView = "tree" | "list";
type ChangeSortKey = "path" | "name" | "size" | "kind" | "change";

/** One previewed path with the change the next backup makes to it. */
type ChangeItem = {
  key: string;
  path: string;
  name: string;
  kind: EntryKind | null;
  bytes: number;
  action: ChangeAction;
  label: string;
};

/** A row of the tree: a previewed path, or a folder made up from the paths under it. */
type TreeNode = {
  key: string;
  path: string;
  name: string;
  depth: number;
  kind: EntryKind | null;
  bytes: number;
  /** Changed paths at or under this node. */
  count: number;
  /** Set when the next backup changes this exact path. */
  change?: ChangeItem;
  children: TreeNode[];
};

const viewOptions: ViewOption<ChangesView>[] = [
  { value: "tree", label: "Tree", icon: TreePine },
  { value: "list", label: "List", icon: List },
];

const sortFields: Record<ChangeSortKey, string> = {
  path: "Path",
  name: "Name",
  size: "Size",
  kind: "Kind",
  change: "Change",
};

const actionOrder: ChangeAction[] = [
  "new",
  "changed",
  "replace",
  "metadata_only",
  "retry",
  "gone_from_source",
  "unchanged",
];

const kindOrder: EntryKind[] = ["file", "folder", "symlink", "fifo", "socket", "device"];

function changeTone(action: ChangeAction): StatusTone {
  if (action === "unchanged") return "neutral";
  if (action === "gone_from_source" || action === "retry") return "needs-backup";
  return "running";
}

function baseName(path: string) {
  return path.split("/").pop() || path || ".";
}

function flatten(groups: CheckChangesGroup[]): ChangeItem[] {
  return groups.flatMap((group) =>
    group.entries.map((entry) => ({
      key: `${group.action}:${entry.path}`,
      path: entry.path,
      name: baseName(entry.path),
      kind: entry.kind,
      bytes: entry.bytes ?? 0,
      action: group.action,
      label: group.label,
    })),
  );
}

function compareItems(a: ChangeItem, b: ChangeItem, key: ChangeSortKey) {
  switch (key) {
    case "name":
      return a.name.localeCompare(b.name);
    case "size":
      return a.bytes - b.bytes;
    case "kind":
      return (a.kind ?? "").localeCompare(b.kind ?? "");
    case "change":
      return actionOrder.indexOf(a.action) - actionOrder.indexOf(b.action);
    default:
      return a.path.localeCompare(b.path);
  }
}

/**
 * Builds a folder tree from flat paths. The preview lists changed paths only, so a
 * folder that holds changes but does not change itself is made up here, carrying the
 * count and size of everything under it.
 */
function buildTree(items: ChangeItem[], key: ChangeSortKey, direction: SortDirection) {
  const root: TreeNode = {
    key: "",
    path: "",
    name: "",
    depth: -1,
    kind: "folder",
    bytes: 0,
    count: 0,
    children: [],
  };
  const folders = new Map<string, TreeNode>([["", root]]);

  const folderFor = (path: string): TreeNode => {
    const existing = folders.get(path);
    if (existing) return existing;
    const slash = path.lastIndexOf("/");
    const parent = folderFor(slash === -1 ? "" : path.slice(0, slash));
    const node: TreeNode = {
      key: `dir:${path}`,
      path,
      name: baseName(path),
      depth: parent.depth + 1,
      kind: "folder",
      bytes: 0,
      count: 0,
      children: [],
    };
    parent.children.push(node);
    folders.set(path, node);
    return node;
  };

  for (const item of items) {
    const slash = item.path.lastIndexOf("/");
    const parent = folderFor(slash === -1 ? "" : item.path.slice(0, slash));
    for (let node: TreeNode | undefined = parent; node;) {
      node.count += 1;
      node.bytes += item.bytes;
      const up = node.path.lastIndexOf("/");
      node = node === root ? undefined : folders.get(up === -1 ? "" : node.path.slice(0, up));
    }
    const folder = item.kind === "folder" ? folders.get(item.path) : undefined;
    if (folder) {
      folder.change = item;
      continue;
    }
    const node: TreeNode = {
      key: item.key,
      path: item.path,
      name: item.name,
      depth: parent.depth + 1,
      kind: item.kind,
      bytes: item.bytes,
      count: 1,
      change: item,
      children: [],
    };
    if (item.kind === "folder") folders.set(item.path, node);
    parent.children.push(node);
  }

  const sign = direction === "asc" ? 1 : -1;
  const sortChildren = (node: TreeNode) => {
    node.children.sort((a, b) => {
      const aFolder = a.children.length > 0;
      const bFolder = b.children.length > 0;
      if (aFolder !== bFolder) return aFolder ? -1 : 1;
      if (key === "size") return sign * (a.bytes - b.bytes);
      if (a.change && b.change) return sign * compareItems(a.change, b.change, key);
      return sign * a.name.localeCompare(b.name);
    });
    node.children.forEach(sortChildren);
  };
  sortChildren(root);
  return root;
}

function visibleNodes(root: TreeNode, expanded: Set<string>) {
  const out: TreeNode[] = [];
  const walk = (node: TreeNode) => {
    for (const child of node.children) {
      out.push(child);
      if (child.children.length > 0 && expanded.has(child.key)) walk(child);
    }
  };
  walk(root);
  return out;
}

function folderKeys(root: TreeNode) {
  const keys: string[] = [];
  const walk = (node: TreeNode) => {
    for (const child of node.children) {
      if (child.children.length > 0) {
        keys.push(child.key);
        walk(child);
      }
    }
  };
  walk(root);
  return keys;
}

/**
 * The file list of the Changes tab. It uses the same toolbar, rows, and views as
 * Browse, so a preview reads like the backup it describes.
 */
export function ChangesBrowser({ groups }: { groups: CheckChangesGroup[] }) {
  const [query, setQuery] = useState("");
  const [actions, setActions] = useState<ChangeAction[]>([]);
  const [kinds, setKinds] = useState<EntryKind[]>([]);
  const [view, setView] = useState<ChangesView>("tree");
  const [sortKey, setSortKey] = useState<ChangeSortKey>("path");
  const [sortDirection, setSortDirection] = useState<SortDirection>("asc");
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [selectedKey, setSelectedKey] = useState<string | undefined>();

  const allItems = useMemo(() => flatten(groups), [groups]);
  const labels = useMemo(
    () => new Map(groups.map((group) => [group.action, group.label] as const)),
    [groups],
  );
  const availableActions = actionOrder.filter((action) => labels.has(action));
  const availableKinds = useMemo(
    () => kindOrder.filter((kind) => allItems.some((item) => item.kind === kind)),
    [allItems],
  );
  const shownCount = allItems.length;
  const totalCount = groups.reduce((sum, group) => sum + group.count, 0);

  const items = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const sign = sortDirection === "asc" ? 1 : -1;
    return allItems
      .filter(
        (item) =>
          (needle === "" || item.path.toLowerCase().includes(needle)) &&
          matchesAny(actions, item.action) &&
          matchesAny(kinds, item.kind),
      )
      .sort((a, b) => sign * compareItems(a, b, sortKey));
  }, [actions, allItems, kinds, query, sortDirection, sortKey]);

  const tree = useMemo(
    () => buildTree(items, sortKey, sortDirection),
    [items, sortDirection, sortKey],
  );
  const allFolderKeys = useMemo(() => folderKeys(tree), [tree]);
  // A search or filter usually targets something deep, so open every folder for it.
  const filtering = query.trim() !== "" || actions.length > 0 || kinds.length > 0;
  const openKeys = useMemo(
    () => (filtering ? new Set(allFolderKeys) : expanded),
    [allFolderKeys, expanded, filtering],
  );
  const noneExpanded = allFolderKeys.every((key) => !openKeys.has(key));
  const rows = useMemo(() => visibleNodes(tree, openKeys), [tree, openKeys]);

  const toggleFolder = (key: string) =>
    setExpanded((current) => {
      const next = new Set(filtering ? allFolderKeys : current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const badgeFor = (node: TreeNode) =>
    node.change ? (
      <StatusBadge tone={changeTone(node.change.action)}>{node.change.label}</StatusBadge>
    ) : (
      <StatusBadge tone="neutral">{`${node.count} ${node.count === 1 ? "change" : "changes"}`}</StatusBadge>
    );

  return (
    <section className="file-browser changes-browser" aria-label="Previewed paths">
      <DataToolbar
        label="Change preview tools"
        search={{
          label: "Search preview paths",
          placeholder: "Search by name or path",
          value: query,
          onChange: (event) => setQuery(event.currentTarget.value),
        }}
        filterMenu={
          <>
            <FilterMenu
              label="Change filters"
              onClear={() => {
                setActions([]);
                setKinds([]);
              }}
              sections={[
                {
                  title: "Change",
                  options: availableActions.map((action) => ({
                    value: action,
                    label: labels.get(action) ?? action,
                  })),
                  selected: actions,
                  onToggle: (value) =>
                    setActions((current) => toggleValue(current, value as ChangeAction)),
                },
                {
                  title: "Kind",
                  columns: 2,
                  options: availableKinds.map((kind) => ({
                    value: kind,
                    label: entryKindLabels[kind],
                  })),
                  selected: kinds,
                  onToggle: (value) =>
                    setKinds((current) => toggleValue(current, value as EntryKind)),
                },
              ]}
            />
            <SortMenu
              label="Sort previewed paths"
              fields={sortFields}
              sortKey={sortKey}
              sortDirection={sortDirection}
              onSortKey={setSortKey}
              onSortDirection={setSortDirection}
            />
          </>
        }
      >
        <ViewSwitcher
          label="Preview view mode"
          value={view}
          options={viewOptions}
          onChange={setView}
        />
      </DataToolbar>
      <div className="file-browser__subbar">
        <span className="file-browser__scope">Next backup</span>
        {view === "tree" && allFolderKeys.length > 0 && !filtering ? (
          <div className="file-browser__tree-actions">
            <Button
              type="button"
              variant="ghost"
              size="small"
              onClick={() => setExpanded(noneExpanded ? new Set(allFolderKeys) : new Set())}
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
          {items.length === shownCount ? `${items.length}` : `${items.length} of ${shownCount}`}{" "}
          entries
        </span>
      </div>
      <div className="file-browser__content">
        {items.length === 0 ? (
          <div className="file-browser__state" role="status">
            <p>No previewed paths match. Change the search or filters.</p>
          </div>
        ) : view === "tree" ? (
          <VirtualizedList
            className="file-tree"
            items={rows}
            getKey={(node) => node.key}
            ariaLabel="Previewed paths by folder"
            selectedKey={selectedKey}
            onSelectedKeyChange={setSelectedKey}
            estimateSize={62}
            height="100%"
            renderItem={(node) => {
              const isFolder = node.children.length > 0;
              return (
                <EntryRow
                  kind={node.kind}
                  name={node.name}
                  path={node.path}
                  depth={node.depth}
                  selected={node.key === selectedKey}
                  expanded={isFolder ? openKeys.has(node.key) : undefined}
                  onToggle={isFolder ? () => toggleFolder(node.key) : undefined}
                  onOpen={isFolder ? () => toggleFolder(node.key) : undefined}
                  onSelect={() => setSelectedKey(node.key)}
                  meta={
                    <span className="file-row__meta-line">
                      <span className="file-row__kind">
                        {node.kind ? entryKindLabels[node.kind] : "Tracked"}
                      </span>
                    </span>
                  }
                  size={formatBytes(node.bytes)}
                  badge={badgeFor(node)}
                />
              );
            }}
          />
        ) : (
          <VirtualizedList
            className="file-tree"
            items={items}
            getKey={(item) => item.key}
            ariaLabel="Previewed paths"
            selectedKey={selectedKey}
            onSelectedKeyChange={setSelectedKey}
            estimateSize={62}
            height="100%"
            renderItem={(item) => (
              <EntryRow
                kind={item.kind}
                name={item.name}
                path={item.path}
                selected={item.key === selectedKey}
                onSelect={() => setSelectedKey(item.key)}
                meta={
                  <span className="file-row__meta-line">
                    <span className="file-row__kind">
                      {item.kind ? entryKindLabels[item.kind] : "Tracked"}
                    </span>
                  </span>
                }
                size={formatBytes(item.bytes)}
                badge={<StatusBadge tone={changeTone(item.action)}>{item.label}</StatusBadge>}
              />
            )}
          />
        )}
      </div>
      {shownCount < totalCount ? (
        <p className="file-browser__footer-note">
          Showing the first {shownCount} of {totalCount} previewed paths.
        </p>
      ) : null}
    </section>
  );
}
