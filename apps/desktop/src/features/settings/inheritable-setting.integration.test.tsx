import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ChoiceSetting, NumberSetting } from "@/features/settings/inheritable-setting";
import { nativeError } from "../../../test/fixtures/query-results";
import { settingRow } from "../../../test/fixtures/setting-row";

afterEach(() => cleanup());

function renderNumber(overrides: Partial<Parameters<typeof NumberSetting>[0]> = {}) {
  const props = {
    label: "Retention",
    value: { own: null, effective: "30 days", source: "the global default" },
    initial: 30,
    unsetText: "Not set.",
    min: 1,
    max: 3650,
    unit: "days",
    resetTo: "the global default",
    isPending: false,
    onSave: vi.fn().mockResolvedValue(undefined),
    onReset: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
  render(
    <dl>
      <NumberSetting {...props} />
    </dl>,
  );
  return props;
}

function renderChoice(overrides: Partial<Parameters<typeof ChoiceSetting>[0]> = {}) {
  const props = {
    label: "Change-detection cache",
    value: { own: null, effective: "ctime", source: "the global default" },
    options: [
      { value: "ctime", label: "ctime" },
      { value: "mtime", label: "mtime" },
    ],
    unsetText: "Not set.",
    inheritLabel: "Inherit",
    isPending: false,
    onSelect: vi.fn().mockResolvedValue(undefined),
    onReset: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
  render(
    <dl>
      <ChoiceSetting {...props} />
    </dl>,
  );
  return props;
}

describe("NumberSetting", () => {
  it("says where an inherited value comes from", () => {
    renderNumber();

    const row = settingRow("Retention");
    expect(within(row).getByText("30 days")).toBeTruthy();
    expect(within(row).getByText("from the global default")).toBeTruthy();
    expect(within(row).queryByRole("button", { name: "Reset" })).toBeNull();
  });

  it("saves on Enter", async () => {
    const user = userEvent.setup();
    const props = renderNumber();

    await user.click(screen.getByRole("button", { name: "Set" }));
    const input = screen.getByLabelText("Retention");
    await user.clear(input);
    await user.type(input, "45{Enter}");

    expect(props.onSave).toHaveBeenCalledWith(45);
    expect(screen.queryByLabelText("Retention")).toBeNull();
  });

  it("cancels on Escape without saving", async () => {
    const user = userEvent.setup();
    const props = renderNumber();

    await user.click(screen.getByRole("button", { name: "Set" }));
    await user.type(screen.getByLabelText("Retention"), "9{Escape}");

    expect(props.onSave).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Set" })).toBeTruthy();
  });

  it("names the allowed range and blocks Save outside it", async () => {
    const user = userEvent.setup();
    renderNumber();

    await user.click(screen.getByRole("button", { name: "Set" }));
    const input = screen.getByLabelText("Retention");
    await user.clear(input);
    await user.type(input, "0");

    expect(screen.getByRole("alert")).toHaveTextContent("Use a whole number from 1 to 3650.");
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("keeps the editor open and shows the cause when the save fails", async () => {
    const user = userEvent.setup();
    renderNumber({
      onSave: vi
        .fn()
        .mockRejectedValue(nativeError("nodh could not save Retention. The disk is full.")),
    });

    await user.click(screen.getByRole("button", { name: "Set" }));
    await user.type(screen.getByLabelText("Retention"), "{Enter}");

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "nodh could not save Retention. The disk is full.",
    );
    expect(screen.getByLabelText("Retention")).toBeTruthy();
  });

  it("offers Reset only for a value set at this scope", async () => {
    const user = userEvent.setup();
    const props = renderNumber({ value: { own: "7 days", effective: "7 days" }, initial: 7 });

    expect(screen.getByText("Set here")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Reset" }));
    expect(props.onReset).toHaveBeenCalled();
  });
});

describe("ChoiceSetting", () => {
  it("starts on the inherit choice and says what it inherits", () => {
    renderChoice();

    expect(screen.getByRole("combobox", { name: "Change-detection cache" })).toHaveTextContent(
      "Inherit",
    );
    expect(screen.getByText("Inherits “ctime” from the global default.")).toBeTruthy();
  });

  it("saves the choice picked from the dropdown", async () => {
    const user = userEvent.setup();
    const props = renderChoice();

    await user.click(screen.getByRole("combobox", { name: "Change-detection cache" }));
    await user.click(await screen.findByRole("option", { name: "mtime" }));

    expect(props.onSelect).toHaveBeenCalledWith("mtime");
  });

  it("clears this scope's value from the inherit choice", async () => {
    const user = userEvent.setup();
    const props = renderChoice({ value: { own: "mtime", effective: "mtime" } });

    await user.click(screen.getByRole("combobox", { name: "Change-detection cache" }));
    await user.click(await screen.findByRole("option", { name: "Inherit" }));

    expect(props.onReset).toHaveBeenCalled();
  });

  it("shows the cause in the row when the change fails", async () => {
    const user = userEvent.setup();
    renderChoice({
      onSelect: vi
        .fn()
        .mockRejectedValue(nativeError("nodh could not save the cache mode. The disk is full.")),
    });

    await user.click(screen.getByRole("combobox", { name: "Change-detection cache" }));
    await user.click(await screen.findByRole("option", { name: "mtime" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "nodh could not save the cache mode. The disk is full.",
    );
  });
});
