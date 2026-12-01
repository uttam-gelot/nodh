import { screen } from "@testing-library/react";

/**
 * The setting row whose label is `label`. Pages show several rows with the same
 * buttons (Set, Reset), so tests query inside one row instead of the whole page.
 */
export function settingRow(label: string): HTMLElement {
  const row = screen.getByText(label, { selector: "dt" }).closest(".setting-row");
  if (!(row instanceof HTMLElement)) throw new Error(`No setting row is labelled "${label}".`);
  return row;
}
