import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { api, onEvent } from "@/lib/api";
import { runRefresh } from "@/lib/queries";
import { applyTheme, ROUTES, useAppStore } from "@/stores/app";
import { Sidebar } from "@/components/app/Sidebar";
import { CommandPalette } from "@/components/app/CommandPalette";
import { StartupBlocked, StartupFailed, StartupLoading } from "@/components/app/StartupViews";
import { UltraContextBanner } from "@/components/app/UltraContextBanner";
import { SessionsPage } from "@/features/sessions/SessionsPage";
import { ProjectsPage } from "@/features/projects/ProjectsPage";
import { MigrationPage } from "@/features/migration/MigrationPage";
import { McpPage } from "@/features/mcp/McpPage";
import { SkillsPage } from "@/features/skills/SkillsPage";
import { ContextPage } from "@/features/context/ContextPage";
import { SettingsPage } from "@/features/settings/SettingsPage";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 5_000,
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});

interface ProgressPayload {
  agent: string;
  completed: number;
  total: number;
}

function Workbench() {
  const route = useAppStore((s) => s.route);
  return (
    <div className="flex h-full overflow-hidden bg-background">
      <Sidebar />
      <main className="flex min-w-0 flex-1 flex-col overflow-hidden bg-background">
        <UltraContextBanner />
        <div className="min-h-0 flex-1 overflow-hidden">
          {route === "sessions" && <SessionsPage />}
          {route === "projects" && <ProjectsPage />}
          {route === "migration" && <MigrationPage />}
          {route === "mcp" && <McpPage />}
          {route === "skills" && <SkillsPage />}
          {route === "context" && <ContextPage />}
          {route === "settings" && <SettingsPage />}
        </div>
      </main>
      <CommandPalette />
    </div>
  );
}

export default function App() {
  const startup = useAppStore((s) => s.startup);
  const startupMessage = useAppStore((s) => s.startupMessage);
  const indexHealth = useAppStore((s) => s.indexHealth);
  const preferences = useAppStore((s) => s.preferences);
  const [retrying, setRetrying] = useState(false);
  const bootstrapped = useRef(false);

  const bootstrap = useCallback(async () => {
    setRetrying(true);
    const store = useAppStore.getState();
    store.setStartup("loading");
    try {
      const status = await api.bootstrapApp();
      store.setBootstrap(status);
      if (status.startup === "ready") {
        store.setStartup("ready");
        void runRefresh(queryClient);
      } else if (status.startup === "failed") {
        store.setStartup("failed", status.message);
      } else {
        store.setStartup("blocked");
      }
    } catch (error) {
      store.setStartup("failed", error instanceof Error ? error.message : String(error));
    } finally {
      setRetrying(false);
    }
  }, []);

  useEffect(() => {
    if (bootstrapped.current) return;
    bootstrapped.current = true;
    void api.appStatus().then((status) => {
      if (status.startup === "ready" && status.preferences) {
        useAppStore.getState().setBootstrap(status);
        useAppStore.getState().setStartup("ready");
        void runRefresh(queryClient);
      } else {
        void bootstrap();
      }
    }).catch(() => void bootstrap());

    let unlisten: (() => void) | undefined;
    void onEvent<ProgressPayload>("index://progress", (payload) => {
      useAppStore.getState().setProgress(payload.agent, payload.completed, payload.total);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, [bootstrap]);

  useEffect(() => {
    if (preferences) applyTheme(preferences.theme);
  }, [preferences]);

  useEffect(() => {
    if (preferences?.theme !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = () => applyTheme("system");
    media.addEventListener("change", handler);
    return () => media.removeEventListener("change", handler);
  }, [preferences?.theme]);

  useEffect(() => {
    if (startup !== "ready" || !preferences?.autoScanEnabled) return;
    const minutes = Math.max(1, preferences.scanIntervalMinutes);
    const id = window.setInterval(() => {
      if (!useAppStore.getState().isRefreshing) void runRefresh(queryClient);
    }, minutes * 60_000);
    return () => window.clearInterval(id);
  }, [startup, preferences?.autoScanEnabled, preferences?.scanIntervalMinutes]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (!mod) return;
      const key = event.key.toLowerCase();
      const store = useAppStore.getState();
      const route = ROUTES.find((r) => r.shortcut === key);
      if (route && key !== ",") {
        event.preventDefault();
        store.setRoute(route.id);
        return;
      }
      if (key === ",") {
        event.preventDefault();
        store.setRoute("settings");
        return;
      }
      if (key === "k") {
        event.preventDefault();
        store.setCommandOpen(!store.commandOpen);
        return;
      }
      if (key === "f") {
        event.preventDefault();
        store.setRoute("sessions");
        store.requestSearchFocus();
        return;
      }
      if (key === "r") {
        event.preventDefault();
        void runRefresh(queryClient);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  return (
    <QueryClientProvider client={queryClient}>
      <TooltipProvider delayDuration={450}>
        {startup === "loading" && <StartupLoading />}
        {startup === "failed" && <StartupFailed message={startupMessage} onRetry={() => void bootstrap()} />}
        {startup === "blocked" && <StartupBlocked health={indexHealth} onRetry={() => void bootstrap()} busy={retrying} />}
        {startup === "ready" && <Workbench />}
        <Toaster position="top-center" offset={14} />
      </TooltipProvider>
    </QueryClientProvider>
  );
}
