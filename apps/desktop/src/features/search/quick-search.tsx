import { PathText } from "@/components/ui/path-text";
import {
  useEffect,
  useId,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { useNavigate } from "react-router-dom";
import { ArrowRight, Search } from "lucide-react";

import { useBrowseFiles } from "@/app/queries";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { EntryIcon } from "@/features/files/entry-row";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { getUserFacingMessage } from "@/lib/errors";
import { isSearchShortcut, searchShortcutLabel } from "@/lib/platform";
import type { BrowseFileEntry } from "@/schemas/files-browse";

/** Matches shown in the box. More than this belongs in Browse. */
export const QUICK_SEARCH_LIMIT = 8;

/** Wait after the last key press before the catalog is asked. */
const SEARCH_DELAY_MS = 150;

/** Browse with the words in its search field. */
export function browseSearchPath(query: string) {
  const trimmed = query.trim();
  return trimmed ? `/files?query=${encodeURIComponent(trimmed)}` : "/files";
}

/** Browse, narrowed to one file's Flow and name, with that file selected. */
export function browseFilePath(entry: Pick<BrowseFileEntry, "id" | "flow_id" | "name">) {
  const params = new URLSearchParams({
    flow: String(entry.flow_id),
    query: entry.name,
    file: String(entry.id),
    view: "list",
  });
  return `/files?${params.toString()}`;
}

function ResultText({ entry }: { entry: BrowseFileEntry }) {
  return (
    <>
      <span className="quick-search__icon">
        <EntryIcon kind={entry.kind} name={entry.name} />
      </span>
      <span className="quick-search__text">
        <span className="quick-search__name">{entry.name}</span>
        <PathText className="quick-search__path" path={entry.parent || "/"} />
      </span>
      <span className="quick-search__flow">{entry.flow_name}</span>
    </>
  );
}

/**
 * The search box and its matches. Kept apart from {@link QuickSearch} so the query
 * state starts empty each time the box opens.
 */
function QuickSearchPanel({ onPick }: { onPick: (path: string) => void }) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listId = useId();
  const trimmed = query.trim();
  const debounced = useDebouncedValue(trimmed, SEARCH_DELAY_MS);
  const results = useBrowseFiles(
    { query: debounced, limit: QUICK_SEARCH_LIMIT, sort: "path" },
    debounced.length > 0,
  );
  const settled = debounced === trimmed;
  const entries = trimmed && settled ? (results.data?.entries ?? []) : [];
  // The last option is always "Show all in Browse", so Enter on words never does nothing.
  const optionCount = trimmed ? entries.length + 1 : 0;
  const activeIndex = Math.min(active, Math.max(optionCount - 1, 0));
  const optionId = (index: number) => `${listId}-${index}`;

  useEffect(() => setActive(0), [debounced]);

  const pick = (index: number) => {
    const entry = entries[index];
    onPick(entry ? browseFilePath(entry) : browseSearchPath(trimmed));
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (optionCount === 0) return;
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((activeIndex + step + optionCount) % optionCount);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (trimmed) pick(activeIndex);
      else onPick(browseSearchPath(""));
    }
  };

  let status: string | null = null;
  if (trimmed && (!settled || results.isPending)) status = "Searching…";
  else if (results.isError) status = getUserFacingMessage(results.error);
  else if (trimmed && entries.length === 0) status = `No backed-up file matches “${trimmed}”.`;

  return (
    <>
      <div className="quick-search__field">
        <Search size={18} aria-hidden="true" />
        <input
          autoFocus
          type="text"
          role="combobox"
          aria-label="Search backed-up files"
          aria-expanded={optionCount > 0}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={optionCount > 0 ? optionId(activeIndex) : undefined}
          value={query}
          placeholder="Search backed-up files by name or path"
          spellCheck={false}
          onChange={(event) => setQuery(event.currentTarget.value)}
          onKeyDown={onKeyDown}
        />
        <kbd className="kbd" aria-hidden="true">
          {searchShortcutLabel()}
        </kbd>
      </div>
      <ul
        id={listId}
        role="listbox"
        aria-label="Matching files"
        className="quick-search__results"
        hidden={optionCount === 0}
      >
        {entries.map((entry, index) => (
          <li
            key={entry.id}
            id={optionId(index)}
            role="option"
            aria-selected={index === activeIndex}
            className="quick-search__option"
            style={{ "--i": index } as CSSProperties}
            onMouseMove={() => setActive(index)}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => pick(index)}
          >
            <ResultText entry={entry} />
          </li>
        ))}
        {trimmed ? (
          <li
            id={optionId(entries.length)}
            role="option"
            aria-selected={activeIndex === entries.length}
            className="quick-search__option quick-search__option--all"
            onMouseMove={() => setActive(entries.length)}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => pick(entries.length)}
          >
            <span className="quick-search__icon">
              <ArrowRight size={17} aria-hidden="true" />
            </span>
            <span className="quick-search__text">
              <span className="quick-search__name">Show all results in Browse</span>
            </span>
          </li>
        ) : null}
      </ul>
      <p className="quick-search__status" role="status" aria-live="polite">
        {status}
      </p>
      <DialogDescription className="quick-search__hint">
        ↑ ↓ to choose, Enter to open in Browse. Search works with the drives unplugged.
      </DialogDescription>
    </>
  );
}

/** The window event that opens Quick Search from a button, as ⌘K does from the keyboard. */
const OPEN_EVENT = "nodh:open-quick-search";

/** Opens Quick Search from anywhere, such as Home's search button. */
export function openQuickSearch() {
  window.dispatchEvent(new Event(OPEN_EVENT));
}

/**
 * Search from any page with ⌘K (Ctrl+K on Windows and Linux). Matches show while you
 * type. Enter opens the chosen file in Browse, or all results there. The shortcut does
 * nothing while another window is open, so it never stacks dialogs.
 */
export function QuickSearch() {
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isSearchShortcut(event)) return;
      event.preventDefault();
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      setOpen(true);
    };
    const onOpen = () => setOpen(true);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener(OPEN_EVENT, onOpen);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener(OPEN_EVENT, onOpen);
    };
  }, []);

  const pick = (path: string) => {
    setOpen(false);
    navigate(path);
  };

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent className="quick-search">
        <DialogTitle className="sr-only">Search backups</DialogTitle>
        {open ? <QuickSearchPanel onPick={pick} /> : null}
      </DialogContent>
    </Dialog>
  );
}
