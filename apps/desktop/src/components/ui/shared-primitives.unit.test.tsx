import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { Disclosure } from "@/components/ui/disclosure";
import { FormField } from "@/components/ui/form-field";
import { StatusBadge } from "@/components/ui/status-badge";

describe("shared UI primitives", () => {
  it("exposes status in text as well as color", () => {
    render(<StatusBadge tone="needs-backup">Needs backup</StatusBadge>);

    expect(screen.getByText("Needs backup")).toBeVisible();
  });

  it("associates form labels and errors with the input", () => {
    render(
      <FormField
        id="location-name"
        label="Location name"
        hint="Use a name you will recognize."
        error="A name is required."
      />,
    );

    const input = screen.getByLabelText("Location name");
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(input).toHaveAttribute("aria-describedby", "location-name-hint location-name-error");
  });

  it("supports keyboard disclosure", async () => {
    const user = userEvent.setup();
    render(<Disclosure title="Advanced details">Additional information</Disclosure>);

    const trigger = screen.getByRole("button", { name: "Advanced details" });
    await user.click(trigger);

    expect(screen.getByText("Additional information")).toBeVisible();
  });
});
