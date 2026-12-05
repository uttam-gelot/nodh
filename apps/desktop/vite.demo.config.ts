import { defineConfig, mergeConfig } from "vite";

import baseConfig from "./vite.config";

/** Serves the demo entry (`demo/index.html`): the real app with a fake native side. */
export default mergeConfig(
  baseConfig,
  defineConfig({
    root: "demo",
    server: { port: 1421 },
  }),
);
