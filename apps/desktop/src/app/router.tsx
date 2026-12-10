import { createMemoryRouter, RouterProvider } from "react-router-dom";

import { AppShell } from "@/app/app-shell";
import { DashboardPage } from "@/features/dashboard/dashboard-page";
import { FilesPage } from "@/features/files/files-page";
import { FlowDetailPage } from "@/features/flows/flow-detail-page";
import { FlowsPage } from "@/features/flows/flows-page";
import { HomePage } from "@/features/home/home-page";
import { LocationsPage } from "@/features/locations/locations-page";
import { SettingsPage } from "@/features/settings/settings-page";

/**
 * Opts in to every React Router v7 behavior now. Without these flags v6 logs a
 * deprecation warning per flag on start-up, and the later move to v7 changes nothing.
 */
const router = createMemoryRouter(
  [
    {
      path: "/",
      element: <AppShell />,
      children: [
        { index: true, element: <HomePage /> },
        { path: "overview", element: <DashboardPage /> },
        {
          path: "flows",
          element: <FlowsPage />,
        },
        {
          path: "flows/:flowId",
          element: <FlowDetailPage />,
        },
        {
          path: "files",
          element: <FilesPage />,
        },
        {
          path: "locations",
          element: <LocationsPage />,
        },
        {
          path: "settings",
          element: <SettingsPage />,
        },
      ],
    },
  ],
  {
    future: {
      v7_relativeSplatPath: true,
      v7_fetcherPersist: true,
      v7_normalizeFormMethod: true,
      v7_partialHydration: true,
      v7_skipActionErrorRevalidation: true,
    },
  },
);

export function AppRouter() {
  return <RouterProvider router={router} future={{ v7_startTransition: true }} />;
}
