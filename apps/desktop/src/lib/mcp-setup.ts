/**
 * The setup text each AI tool needs to start `nodh mcp`.
 *
 * Every snippet uses the full path of the installed `nodh` tool, not the bare name.
 * Apps opened from the Dock or the Start menu do not read the shell's PATH, so a bare
 * `nodh` works in a terminal but not in Claude Desktop or Cursor.
 */

export type McpClient = "claude-code" | "claude-desktop" | "cursor";

export interface McpClientSetup {
  client: McpClient;
  label: string;
  /** Where the copied text goes, in words the user can follow. */
  hint: string;
}

export const MCP_CLIENTS: McpClientSetup[] = [
  {
    client: "claude-code",
    label: "Claude Code",
    hint: "Copies one command. Paste it in a terminal and press Return.",
  },
  {
    client: "claude-desktop",
    label: "Claude Desktop",
    hint:
      "Copies the setup. In Claude Desktop, open Settings › Developer › Edit Config, " +
      "paste it into the file, and restart Claude Desktop.",
  },
  {
    client: "cursor",
    label: "Cursor",
    hint: "Copies the setup. Paste it into ~/.cursor/mcp.json and restart Cursor.",
  },
];

/** Quotes a path for a shell command when it has a space, as `C:\Program Files\…` does. */
function shellPath(path: string): string {
  return /\s/.test(path) ? `"${path}"` : path;
}

/** The `mcpServers` JSON that Claude Desktop and Cursor both read. */
function mcpServersJson(nodhPath: string): string {
  return JSON.stringify({ mcpServers: { nodh: { command: nodhPath, args: ["mcp"] } } }, null, 2);
}

/** The text to copy for `client`, given the full path of the installed `nodh` tool. */
export function mcpSetupText(client: McpClient, nodhPath: string): string {
  switch (client) {
    case "claude-code":
      return `claude mcp add nodh -- ${shellPath(nodhPath)} mcp`;
    case "claude-desktop":
    case "cursor":
      return mcpServersJson(nodhPath);
  }
}
