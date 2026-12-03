import { useCliInstallStatus, useSetCliInstalled } from "@/app/queries";
import { Button } from "@/components/ui/button";
import { getUserFacingMessage } from "@/lib/errors";
import type { CliInstallStatus } from "@/schemas/cli-install";

/** The sentence under the label for each state, when Install adds a folder to PATH. */
function describeUserPath(status: CliInstallStatus): string {
  switch (status.state) {
    case "installed":
      return `Added ${status.bin_dir} to your PATH. Open a new terminal to run nodh, or add nodh mcp to an AI tool.`;
    case "not_installed":
      return `Adds ${status.bin_dir}, which holds the nodh tool, to your PATH. Use it in a terminal, scripts, and AI tools through nodh mcp. No administrator rights are needed.`;
    case "conflict":
    case "unavailable":
      return "This build of the app has no command-line tool to install. The Windows installer includes it.";
  }
}

/** The sentence under the label for each state. */
function describe(status: CliInstallStatus): string {
  if (status.method === "user_path") return describeUserPath(status);
  switch (status.state) {
    case "installed":
      return `Linked at ${status.link_path}. Run nodh in Terminal, or add nodh mcp to an AI tool. If Terminal cannot find nodh, add ${status.bin_dir} to your PATH.`;
    case "not_installed":
      return `Links the nodh tool from this app to ${status.link_path}. Use it in Terminal, scripts, and AI tools through nodh mcp. No administrator password is needed.`;
    case "conflict":
      return `A different file is at ${status.link_path}. nodh does not replace it. Move that file to link this app's tool.`;
    case "unavailable":
      return "This build of the app cannot link the command-line tool. The macOS app and the Linux .deb package can.";
  }
}

/**
 * The Settings row that links the `nodh` tool bundled in the app onto the user's `PATH`.
 *
 * Someone who installed only the app gets the same tool that the README tells AI tools
 * to start with `nodh mcp`. The native side owns the safety rules: it makes a symlink,
 * and never replaces or removes a file it did not make.
 */
export function CommandLineToolSetting() {
  const status = useCliInstallStatus();
  const setInstalled = useSetCliInstalled();

  const installed = status.data?.state === "installed";
  const canAct = status.data?.state === "installed" || status.data?.state === "not_installed";
  const error = status.isError ? status.error : setInstalled.isError ? setInstalled.error : null;

  return (
    <div className="setting-row">
      <dt>Command-line tool</dt>
      <dd className="setting-row__info">
        <div className="setting-row__hint">
          {status.data ? describe(status.data) : status.isPending ? "Loading…" : null}
        </div>
        {error ? (
          <p className="setting-row__error" role="alert">
            {getUserFacingMessage(error)}
          </p>
        ) : null}
      </dd>
      <dd className="setting-row__control">
        {canAct ? (
          <Button
            variant="secondary"
            size="small"
            disabled={setInstalled.isPending}
            onClick={() => setInstalled.mutate(!installed)}
          >
            {installed ? "Remove" : "Install"}
          </Button>
        ) : null}
      </dd>
    </div>
  );
}
