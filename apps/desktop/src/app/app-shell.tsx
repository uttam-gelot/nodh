import { useEffect, useState } from "react";
import { NavLink, Outlet } from "react-router-dom";
import {
  CircleDashed,
  Files,
  House,
  LayoutDashboard,
  MapPin,
  PanelLeftClose,
  PanelLeftOpen,
  RefreshCw,
  Settings,
  ShieldCheck,
  TriangleAlert,
  Workflow,
} from "lucide-react";
import type { StatusTone } from "@/components/ui/status-badge";

import { cn } from "@/lib/utils";
import { NodhMark, NodhWordmark } from "@/components/nodh-mark";
import { DeleteSourceOfferHost } from "@/app/delete-source-offer-host";
import { LifecycleController } from "@/app/lifecycle-controller";
import { useFlowsWithLiveRuns } from "@/app/backup-operations";
import type { FlowSummary } from "@/schemas/app-bootstrap";
import { useFlows, useStaleRunSweep } from "@/app/queries";
import { summarizeSafety } from "@/features/flows/flow-status";
import { QuickSearch } from "@/features/search/quick-search";
import { searchShortcutAria, searchShortcutLabel } from "@/lib/platform";
import { useMediaQuery } from "@/hooks/use-media-query";

export const navigationItems = [
  { to: "/", label: "Home", icon: House, end: true },
  { to: "/overview", label: "Overview", icon: LayoutDashboard },
  { to: "/flows", label: "Flows", icon: Workflow },
  { to: "/files", label: "Browse", icon: Files },
  { to: "/locations", label: "Locations", icon: MapPin },
  { to: "/settings", label: "Settings", icon: Settings },
];

/** Below this window width the sidebar shrinks to icons so the page keeps its room. */
const NARROW_WINDOW = "(max-width: 1199px)";

/**
 * Whether the sidebar shows icons only. It follows the window width until the user
 * toggles it. Crossing the width threshold again hands control back to the width,
 * so a resize never leaves the sidebar in a state that does not fit.
 */
function useSidebarCollapsed() {
  const narrow = useMediaQuery(NARROW_WINDOW);
  const [override, setOverride] = useState<boolean | null>(null);

  useEffect(() => setOverride(null), [narrow]);

  const collapsed = override ?? narrow;
  return { collapsed, toggle: () => setOverride(!collapsed) };
}

/** Mark height in px; .brand-mark's --brand-mark-width in globals.css follows it. */
const BRAND_MARK_HEIGHT = 32;
/** Wordmark box height in px; the glyphs fill about two thirds of it. */
const BRAND_NAME_HEIGHT = 28;

export function AppShell() {
  useStaleRunSweep();
  const { collapsed, toggle } = useSidebarCollapsed();
  const toggleLabel = collapsed ? "Expand sidebar" : "Collapse sidebar";
  const ToggleIcon = collapsed ? PanelLeftOpen : PanelLeftClose;

  return (
    <>
      <div className={cn("app-shell", collapsed && "app-shell--collapsed")}>
        <aside className="sidebar" aria-label="Primary navigation" data-tauri-drag-region>
          <div className="sidebar__top" data-tauri-drag-region>
            <NavLink className="brand-mark" to="/" aria-label="nodh home">
              <NodhMark className="brand-mark__glyph" height={BRAND_MARK_HEIGHT} />
              <NodhWordmark className="brand-mark__name" height={BRAND_NAME_HEIGHT} />
            </NavLink>
          </div>
          <nav className="sidebar__nav">
            {navigationItems.map(({ to, label, icon: Icon, end }) => (
              <NavLink
                key={to}
                to={to}
                end={end}
                title={collapsed ? label : undefined}
                aria-keyshortcuts={to === "/files" ? searchShortcutAria() : undefined}
                className={({ isActive }) => cn("nav-item", isActive && "nav-item--active")}
              >
                <Icon className="nav-item__icon" strokeWidth={1.9} aria-hidden="true" />
                <span className="nav-item__label">{label}</span>
                {to === "/files" ? (
                  <kbd className="kbd nav-item__shortcut" aria-hidden="true">
                    {searchShortcutLabel()}
                  </kbd>
                ) : null}
              </NavLink>
            ))}
          </nav>
          <div className="sidebar__footer">
            <SafetyStatus />
            <button
              type="button"
              className="nav-item sidebar__toggle"
              onClick={toggle}
              aria-label={toggleLabel}
              aria-expanded={!collapsed}
              title={toggleLabel}
            >
              <ToggleIcon className="nav-item__icon" strokeWidth={1.9} aria-hidden="true" />
              <span className="nav-item__label">Collapse</span>
            </button>
          </div>
        </aside>
        <div className="app-content">
          <Outlet />
        </div>
      </div>
      <QuickSearch />
      <LifecycleController />
      <DeleteSourceOfferHost />
    </>
  );
}

/** Stable empty list, so the live-run overlay does not recompute on every render. */
const NO_FLOWS: FlowSummary[] = [];

/** A shape per state, so the sidebar status reads without relying on colour alone. */
function SafetyIcon({ tone }: { tone: StatusTone }) {
  const props = { size: 15, "aria-hidden": true, className: "safety-summary__icon" } as const;
  if (tone === "safe") return <ShieldCheck {...props} />;
  if (tone === "running") return <RefreshCw {...props} />;
  if (tone === "failed" || tone === "needs-backup") return <TriangleAlert {...props} />;
  return <CircleDashed {...props} />;
}

/** Sidebar footer that answers "am I safe?" from live Flow statuses on every screen. */
function SafetyStatus() {
  const flows = useFlows();
  const liveFlows = useFlowsWithLiveRuns(flows.data ?? NO_FLOWS);
  const summary = flows.data
    ? summarizeSafety(liveFlows)
    : flows.isError
      ? { tone: "neutral" as const, label: "Status unavailable" }
      : { tone: "neutral" as const, label: "Checking…" };
  const markTone =
    summary.tone === "neutral" || summary.tone === "missing" ? "quiet" : summary.tone;

  return (
    <NavLink className="safety-summary" to="/" aria-live="polite" title={summary.label}>
      <span className={cn("safety-summary__mark", `safety-summary__mark--${markTone}`)}>
        <SafetyIcon tone={summary.tone} />
      </span>
      <span className="safety-summary__text">
        <strong>Safety status</strong>
        <small>{summary.label}</small>
      </span>
    </NavLink>
  );
}
