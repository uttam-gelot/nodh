import { useState } from "react";

import { useCliInstallStatus, useSetCliInstalled } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { getUserFacingMessage } from "@/lib/errors";
import { logger } from "@/lib/logger";
import { MCP_CLIENTS, mcpSetupText, type McpClientSetup } from "@/lib/mcp-setup";

/**
 * Why the Copy buttons are off, or `undefined` when they work. Not installed is not a
 * reason: Copy setup installs the tool first.
 */
function blockedReason(state: string | undefined, failed: boolean): string | undefined {
  if (failed) return "nodh could not check the command-line tool, so it cannot copy the setup.";
  switch (state) {
    case "installed":
    case "not_installed":
      return undefined;
    case undefined:
      return "Loading…";
    case "conflict":
      return "Another file is where the command-line tool goes. See Command-line tool above.";
    default:
      return "This build of the app has no command-line tool, so an AI tool cannot start nodh mcp.";
  }
}

function AiClientRow({
  setup,
  nodhPath,
  needsInstall,
  blocked,
}: {
  setup: McpClientSetup;
  nodhPath: string | undefined;
  needsInstall: boolean;
  blocked: string | undefined;
}) {
  const install = useSetCliInstalled();
  const [result, setResult] = useState<"copied" | "failed" | undefined>();

  const copy = async () => {
    if (!nodhPath) return;
    try {
      // Write first, while the click still counts as a user action for the clipboard.
      await navigator.clipboard.writeText(mcpSetupText(setup.client, nodhPath));
    } catch (error) {
      logger.warn("Could not copy the MCP setup", { client: setup.client, error: String(error) });
      setResult("failed");
      return;
    }
    if (needsInstall) {
      try {
        await install.mutateAsync(true);
      } catch {
        setResult(undefined);
        return;
      }
    }
    setResult("copied");
  };

  return (
    <div className="setting-row">
      <dt>{setup.label}</dt>
      <dd className="setting-row__info">
        <div className="setting-row__hint">
          {blocked ??
            (needsInstall
              ? `${setup.hint} Also installs the command-line tool, which the AI tool starts.`
              : setup.hint)}
        </div>
        {result === "failed" ? (
          <p className="setting-row__error" role="alert">
            nodh could not copy to the clipboard. Try again.
          </p>
        ) : install.isError ? (
          <p className="setting-row__error" role="alert">
            {getUserFacingMessage(install.error)}
          </p>
        ) : null}
      </dd>
      <dd className="setting-row__control">
        <Button
          variant="secondary"
          size="small"
          disabled={Boolean(blocked) || install.isPending}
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
 * needs on the clipboard, with the full path of the command-line tool, and installs
 * that tool first when it is not installed yet.
 */
export function AiAssistantsSettings() {
  const status = useCliInstallStatus();
  const blocked = blockedReason(status.data?.state, status.isError);
  const nodhPath = blocked ? undefined : status.data?.link_path;
  const needsInstall = status.data?.state === "not_installed";

  return (
    <>
      {MCP_CLIENTS.map((setup) => (
        <AiClientRow
          key={setup.client}
          setup={setup}
          nodhPath={nodhPath}
          needsInstall={needsInstall}
          blocked={blocked}
        />
      ))}
    </>
  );
}
