import { useState } from "react";

import { useCliInstallStatus } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { logger } from "@/lib/logger";
import { MCP_CLIENTS, mcpSetupText, type McpClientSetup } from "@/lib/mcp-setup";

/** Why the Copy buttons are off, or `undefined` when the tool is installed. */
function blockedReason(state: string | undefined, failed: boolean): string | undefined {
  if (failed) return "nodh could not check the command-line tool, so it cannot copy the setup.";
  switch (state) {
    case "installed":
      return undefined;
    case "not_installed":
      return "Install the command-line tool above first. The AI tool starts it as nodh mcp.";
    case undefined:
      return "Loading…";
    default:
      return "This build has no command-line tool, so an AI tool cannot start nodh mcp.";
  }
}

function AiClientRow({
  setup,
  nodhPath,
  blocked,
}: {
  setup: McpClientSetup;
  nodhPath: string | undefined;
  blocked: string | undefined;
}) {
  const [result, setResult] = useState<"copied" | "failed" | undefined>();

  const copy = async () => {
    if (!nodhPath) return;
    try {
      await navigator.clipboard.writeText(mcpSetupText(setup.client, nodhPath));
      setResult("copied");
    } catch (error) {
      logger.warn("Could not copy the MCP setup", { client: setup.client, error: String(error) });
      setResult("failed");
    }
  };

  return (
    <div className="setting-row">
      <dt>{setup.label}</dt>
      <dd className="setting-row__info">
        <div className="setting-row__hint">{blocked ?? setup.hint}</div>
        {result === "failed" ? (
          <p className="setting-row__error" role="alert">
            nodh could not copy to the clipboard. Try again.
          </p>
        ) : null}
      </dd>
      <dd className="setting-row__control">
        <Button
          variant="secondary"
          size="small"
          disabled={Boolean(blocked)}
          onClick={() => void copy()}
          aria-label={`Copy setup for ${setup.label}`}
        >
          {result === "copied" ? "Copied" : "Copy setup"}
        </Button>
      </dd>
    </div>
  );
}

/**
 * One row for each AI tool that can run `nodh mcp`. Copy setup puts the text that tool
 * needs on the clipboard, with the full path of the installed command-line tool.
 */
export function AiAssistantsSettings() {
  const status = useCliInstallStatus();
  const blocked = blockedReason(status.data?.state, status.isError);
  const nodhPath = status.data?.state === "installed" ? status.data.link_path : undefined;

  return (
    <>
      {MCP_CLIENTS.map((setup) => (
        <AiClientRow key={setup.client} setup={setup} nodhPath={nodhPath} blocked={blocked} />
      ))}
    </>
  );
}
