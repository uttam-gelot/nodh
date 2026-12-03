import React from "react";
import ReactDOM from "react-dom/client";

import { AppProviders } from "@/app/providers";
import { AppRouter } from "@/app/router";
import { logger } from "@/lib/logger";
import { getPlatform } from "@/app/api";
import { applyTitleBarStyle, setPlatform } from "@/lib/platform";
import "@/styles/globals.css";

function render(): void {
  applyTitleBarStyle();
  const root = document.getElementById("root");
  if (!root) {
    logger.error("application root element is missing");
    return;
  }
  ReactDOM.createRoot(root).render(
    <React.StrictMode>
      <AppProviders>
        <AppRouter />
      </AppProviders>
    </React.StrictMode>,
  );
}

/** Reads the OS from the native side. Outside the Tauri shell, or on failure, keeps `other`. */
async function loadPlatform(): Promise<void> {
  if (!("__TAURI_INTERNALS__" in window)) return;
  try {
    setPlatform(await getPlatform());
  } catch {
    // invokeCommand has logged the cause. The app still works, with neutral layout and wording.
    logger.warn("OS unknown, using neutral layout and wording");
  }
}

// The OS decides the title bar and some wording, so it is read before the first render.
void loadPlatform().then(render);
