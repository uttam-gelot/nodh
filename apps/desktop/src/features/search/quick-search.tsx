import { useEffect, useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { Search } from "lucide-react";

import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { isSearchShortcut, searchShortcutLabel } from "@/lib/platform";

/** Marks the field that the search shortcut focuses when the page already has one. */
export const QUICK_SEARCH_TARGET = "data-quick-search-target";

/** Where a search opens: Browse, with the words in its search field. */
export function browseSearchPath(query: string) {
  const trimmed = query.trim();
  return trimmed ? `/files?query=${encodeURIComponent(trimmed)}` : "/files";
}

/**
 * Search from any page with ⌘K (Ctrl+K on Windows and Linux). Browse is the one place
 * that searches, so this box only takes the words and opens Browse with them. On a page
 * that has its own search field (Browse), the shortcut focuses that field instead.
 * The shortcut does nothing while another window is open, so it never stacks dialogs.
 */
export function QuickSearch() {
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isSearchShortcut(event)) return;
      const field = document.querySelector<HTMLInputElement>(`[${QUICK_SEARCH_TARGET}]`);
      if (field) {
        event.preventDefault();
        field.focus();
        field.select();
        return;
      }
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      setQuery("");
      setOpen(true);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setOpen(false);
    navigate(browseSearchPath(query));
  };

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent className="quick-search" aria-describedby="quick-search-hint">
        <DialogTitle className="sr-only">Search backups</DialogTitle>
        <form onSubmit={submit}>
          <label className="quick-search__field">
            <Search size={18} aria-hidden="true" />
            <input
              autoFocus
              type="search"
              aria-label="Search backed-up files"
              value={query}
              placeholder="Search backed-up files by name or path"
              onChange={(event) => setQuery(event.currentTarget.value)}
            />
            <kbd className="kbd" aria-hidden="true">
              {searchShortcutLabel()}
            </kbd>
          </label>
        </form>
        <DialogDescription id="quick-search-hint" className="quick-search__hint">
          Press Enter to open the results in Browse. Searches work with the drives unplugged.
        </DialogDescription>
      </DialogContent>
    </Dialog>
  );
}
