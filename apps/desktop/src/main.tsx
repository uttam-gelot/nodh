import React from "react";
import ReactDOM from "react-dom/client";

import { AppProviders } from "@/app/providers";
import { AppRouter } from "@/app/router";
import { logger } from "@/lib/logger";
import { applyTitleBarStyle, loadPlatform } from "@/lib/platform";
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

// The OS decides the title bar and some wording, so it is read before the first render.
void loadPlatform().then(render);
