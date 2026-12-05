import { mockIPC } from "@tauri-apps/api/mocks";

import { logger } from "@/lib/logger";

import { createState, readScenario } from "./data";
import { createEventHandlers } from "./events";
import { createHandlers } from "./handlers";

/**
 * The demo entry: the real app with a fake native side, for screenshots and video.
 * It installs the mock before it loads the app, so the app never sees a real backend.
 * Production builds read `index.html`, never this file.
 */
const state = createState(readScenario());
const handlers = { ...createHandlers(state), ...createEventHandlers() };

mockIPC((command, args) => {
  const handler = handlers[command];
  if (handler) return handler(args as Record<string, unknown> | undefined);
  logger.warn("demo: no handler for command", { command });
  return null;
});

await import("@/main");
