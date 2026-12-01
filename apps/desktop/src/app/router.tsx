import { createMemoryRouter, RouterProvider } from "react-router-dom";

import { AppShell } from "@/app/app-shell";
import { DashboardPage } from "@/features/dashboard/dashboard-page";
import { FilesPage } from "@/features/files/files-page";
import { FlowDetailPage } from "@/features/flows/flow-detail-page";
import { FlowsPage } from "@/features/flows/flows-page";
import { LocationsPage } from "@/features/locations/locations-page";
import { SettingsPage } from "@/features/settings/settings-page";

const router = createMemoryRouter([
  {
    path: "/",
    element: <AppShell />,
    children: [
      { index: true, element: <DashboardPage /> },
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
]);

export function AppRouter() {
  return <RouterProvider router={router} />;
}
