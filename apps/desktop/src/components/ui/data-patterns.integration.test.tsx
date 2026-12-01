import { createColumnHelper } from "@tanstack/react-table";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";

import { Breadcrumbs } from "@/components/ui/breadcrumbs";
import { DataTable } from "@/components/ui/data-table";
import { DataToolbar } from "@/components/ui/data-toolbar";
import { InspectorPanel } from "@/components/ui/inspector-panel";
import { VirtualizedList } from "@/components/ui/virtualized-list";

type LocationRow = { id: string; name: string; kind: string };

const columnHelper = createColumnHelper<LocationRow>();
const columns = [
  columnHelper.accessor("name", { header: "Location" }),
  columnHelper.accessor("kind", { header: "Kind" }),
] as const;

function SelectableTable() {
  const [selectedRowId, setSelectedRowId] = useState<string>();

  return (
    <>
      <DataTable<LocationRow>
        caption="Saved locations"
        columns={columns}
        data={[{ id: "local", name: "Local drive", kind: "Local" }]}
        getRowId={(row) => row.id}
        selectedRowId={selectedRowId}
        onSelectedRowIdChange={setSelectedRowId}
      />
      <output>Selected: {selectedRowId ?? "none"}</output>
    </>
  );
}

describe("shared data patterns", () => {
  it("renders a semantic table and selects rows with the keyboard", async () => {
    const user = userEvent.setup();
    render(<SelectableTable />);

    const row = screen.getByRole("row", { name: "Local drive Local" });
    row.focus();
    await user.keyboard("{Enter}");

    expect(screen.getByRole("row", { name: "Local drive Local" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(screen.getByText("Selected: local")).toBeVisible();
  });

  it("keeps virtualized rows selectable with stable keys", async () => {
    const user = userEvent.setup();
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      value: 420,
    });

    function Example() {
      const [selectedKey, setSelectedKey] = useState<string>();

      return (
        <VirtualizedList
          items={["alpha", "beta", "gamma"]}
          getKey={(item) => item}
          selectedKey={selectedKey}
          onSelectedKeyChange={setSelectedKey}
          ariaLabel="Files"
          renderItem={(item) => <span>{item}</span>}
        />
      );
    }

    render(<Example />);
    const list = screen.getByRole("listbox", { name: "Files" });
    list.focus();
    await user.keyboard("{ArrowDown}");

    expect(list).toHaveAttribute("aria-activedescendant", "virtual-row-beta");
  });

  it("exposes toolbar search, filters, breadcrumbs, and inspector labels", () => {
    render(
      <>
        <DataToolbar
          label="Browse tools"
          search={{ label: "Search files", placeholder: "Search by path" }}
          filterCount={2}
          onFilterClick={() => undefined}
        />
        <Breadcrumbs items={[{ label: "Browse", href: "/files" }, { label: "Documents" }]} />
        <InspectorPanel title="File details" description="Metadata for the selected entry.">
          <p>Read-only details</p>
        </InspectorPanel>
      </>,
    );

    expect(screen.getByRole("searchbox", { name: "Search files" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Filters, 2 active" })).toBeVisible();
    expect(screen.getByRole("navigation", { name: "Breadcrumb" })).toBeVisible();
    expect(screen.getByRole("region", { name: "File details" })).toBeVisible();
  });
});
