import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ErrorBoundary } from "react-error-boundary";
import { useEffect } from "react";

import { logger } from "@/lib/logger";
import { getUserFacingMessage } from "@/lib/errors";
import { applyTheme, useThemeStore } from "@/app/theme-store";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
    },
  },
});

function AppFailure({ error }: { error: Error }) {
  return (
    <main className="fatal-state" role="alert">
      <p className="eyebrow">nodh could not start</p>
      <h1>Something went wrong.</h1>
      <p>{getUserFacingMessage(error)}</p>
    </main>
  );
}

function ThemeController() {
  const preference = useThemeStore((state) => state.preference);

  useEffect(() => {
    applyTheme(preference);
    if (preference !== "system") return;

    // Follow system appearance changes live while the app is open.
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => applyTheme("system");
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [preference]);

  return null;
}

export function AppProviders({ children }: { children: React.ReactNode }) {
  return (
    <ErrorBoundary
      FallbackComponent={AppFailure}
      onError={(error) =>
        logger.error("unhandled render error", { name: error.name, message: error.message })
      }
    >
      <QueryClientProvider client={queryClient}>
        <ThemeController />
        {children}
      </QueryClientProvider>
    </ErrorBoundary>
  );
}
