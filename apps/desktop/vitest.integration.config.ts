import { defineConfig } from "vitest/config";
import { fileURLToPath } from "node:url";

const sourcePath = fileURLToPath(new URL("./src", import.meta.url));

export default defineConfig({
  resolve: {
    alias: {
      "@": sourcePath,
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.integration.test.tsx"],
    setupFiles: ["./test/setup.ts"],
  },
});
