import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useBackupOperation, useBackupOperationStore } from "@/app/backup-operations";

function OperationProbe({ flowId }: { flowId: number }) {
  const operation = useBackupOperation(flowId);

  return (
    <button type="button" onClick={operation.clearResult}>
      {operation.active?.phase ?? operation.result?.message ?? operation.error ?? "Idle"}
    </button>
  );
}

describe("backup operation store hooks", () => {
  afterEach(() => {
    useBackupOperationStore.setState({
      activeByFlow: {},
      resultByFlow: {},
      errorByFlow: {},
    });
  });

  it("returns a stable hook result without triggering nested render updates", () => {
    render(<OperationProbe flowId={7} />);

    expect(screen.getByRole("button", { name: "Idle" })).toBeTruthy();
  });
});
