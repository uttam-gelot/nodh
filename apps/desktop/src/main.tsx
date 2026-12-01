import React from "react";
import ReactDOM from "react-dom/client";

import { AppProviders } from "@/app/providers";
import { AppRouter } from "@/app/router";
import { logger } from "@/lib/logger";
import { applyTitleBarStyle } from "@/lib/platform";
import "@/styles/globals.css";

applyTitleBarStyle();

const root = document.getElementById("root");

if (root) {
  ReactDOM.createRoot(root).render(
    <React.StrictMode>
      <AppProviders>
        <AppRouter />
      </AppProviders>
    </React.StrictMode>,
  );
} else {
  logger.error("application root element is missing");
}
