import { describe, expect, it } from "vitest";

import { mcpSetupText } from "@/lib/mcp-setup";

describe("mcpSetupText", () => {
  it("gives Claude Code one command with the full tool path", () => {
    expect(mcpSetupText("claude-code", "/Users/me/.local/bin/nodh")).toBe(
      "claude mcp add nodh -- /Users/me/.local/bin/nodh mcp",
    );
  });

  it("quotes a Windows path that has a space", () => {
    expect(mcpSetupText("claude-code", "C:\\Program Files\\nodh\\nodh.exe")).toBe(
      'claude mcp add nodh -- "C:\\Program Files\\nodh\\nodh.exe" mcp',
    );
  });

  it("gives Claude Desktop and Cursor the same mcpServers JSON", () => {
    const path = "C:\\Program Files\\nodh\\nodh.exe";
    const parsed = JSON.parse(mcpSetupText("claude-desktop", path)) as unknown;

    expect(parsed).toEqual({ mcpServers: { nodh: { command: path, args: ["mcp"] } } });
    expect(mcpSetupText("cursor", path)).toBe(mcpSetupText("claude-desktop", path));
  });
});
