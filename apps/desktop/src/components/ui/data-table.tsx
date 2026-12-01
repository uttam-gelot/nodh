import {
  flexRender,
  getCoreRowModel,
  useReactTable,
  type ColumnDef,
  type RowData,
} from "@tanstack/react-table";
import type { KeyboardEvent } from "react";

import { TableShell } from "@/components/ui/table-shell";

type DataTableProps<TData extends RowData> = {
  caption: string;
  columns: readonly ColumnDef<TData, unknown>[];
  data: TData[];
  getRowId?: (row: TData, index: number) => string;
  selectedRowId?: string;
  onSelectedRowIdChange?: (rowId: string) => void;
  emptyMessage?: string;
  loading?: boolean;
  error?: string;
};

function handleRowKeyDown(
  event: KeyboardEvent<HTMLTableRowElement>,
  rowId: string,
  onSelectedRowIdChange?: (rowId: string) => void,
) {
  if ((event.key === "Enter" || event.key === " ") && onSelectedRowIdChange) {
    event.preventDefault();
    onSelectedRowIdChange(rowId);
  }
}

/** Renders a semantic, selectable table while keeping TanStack details out of feature screens. */
export function DataTable<TData extends RowData>({
  caption,
  columns,
  data,
  getRowId,
  selectedRowId,
  onSelectedRowIdChange,
  emptyMessage = "No results.",
  loading = false,
  error,
}: DataTableProps<TData>) {
  const table = useReactTable<TData>({
    data,
    columns: [...columns],
    getCoreRowModel: getCoreRowModel(),
    getRowId,
    enableRowSelection: Boolean(onSelectedRowIdChange),
  });

  return (
    <TableShell caption={caption}>
      <thead>
        {table.getHeaderGroups().map((headerGroup) => (
          <tr key={headerGroup.id}>
            {headerGroup.headers.map((header) => (
              <th key={header.id} scope="col">
                {header.isPlaceholder
                  ? null
                  : flexRender(header.column.columnDef.header, header.getContext())}
              </th>
            ))}
          </tr>
        ))}
      </thead>
      <tbody>
        {loading || error || table.getRowModel().rows.length === 0 ? (
          <tr>
            <td className="table-shell__state" colSpan={columns.length}>
              {loading ? "Loading results…" : (error ?? emptyMessage)}
            </td>
          </tr>
        ) : (
          table.getRowModel().rows.map((row) => {
            const isSelected = row.id === selectedRowId;

            return (
              <tr
                key={row.id}
                aria-selected={isSelected}
                tabIndex={onSelectedRowIdChange ? 0 : undefined}
                onClick={() => onSelectedRowIdChange?.(row.id)}
                onKeyDown={(event) => handleRowKeyDown(event, row.id, onSelectedRowIdChange)}
              >
                {row.getVisibleCells().map((cell) => (
                  <td key={cell.id}>{flexRender(cell.column.columnDef.cell, cell.getContext())}</td>
                ))}
              </tr>
            );
          })
        )}
      </tbody>
    </TableShell>
  );
}
