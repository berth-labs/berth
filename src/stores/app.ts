import { create } from "zustand";
import type { AppPreferences, AppStatus, IndexHealth, ThemePreference } from "@/lib/types";

export type AppRoute = "sessions" | "projects" | "migration" | "mcp" | "skills" | "context" | "settings";

export const ROUTES: { id: AppRoute; title: string; shortcut: string }[] = [
  { id: "sessions", title: "Sessions", shortcut: "1" },
  { id: "projects", title: "Projects", shortcut: "2" },
  { id: "migration", title: "Migration", shortcut: "3" },
  { id: "mcp", title: "MCP", shortcut: "4" },
  { id: "skills", title: "Skills", shortcut: "5" },
  { id: "context", title: "Context Files", shortcut: "6" },
  { id: "settings", title: "Settings", shortcut: "," },
];

const storedRoute = (typeof localStorage !== "undefined" ? localStorage.getItem("berth.route") : null) as AppRoute | null;

function applyTheme(theme: ThemePreference) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  const dark = theme === "dark" || (theme === "system" && prefersDark);
  root.classList.toggle("dark", dark);
  root.dataset.theme = theme;
}

interface AppStore {
  route: AppRoute;
  sidebarCollapsed: boolean;
  commandOpen: boolean;
  startup: "loading" | "ready" | "blocked" | "failed";
  startupMessage: string | null;
  preferences: AppPreferences | null;
  indexHealth: IndexHealth | null;
  isRefreshing: boolean;
  refreshProgress: Record<string, { completed: number; total: number }>;
  lastRefresh: string | null;
  selectedSessionId: string | null;
  explorerProjectId: string | null;
  pendingContextFile: string | null;
  focusSearchRequest: number;
  setRoute: (route: AppRoute) => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  setCommandOpen: (open: boolean) => void;
  setBootstrap: (status: AppStatus) => void;
  setStartup: (startup: AppStore["startup"], message?: string | null) => void;
  setPreferences: (prefs: AppPreferences) => void;
  setIndexHealth: (health: IndexHealth) => void;
  setRefreshing: (refreshing: boolean) => void;
  setProgress: (agent: string, completed: number, total: number) => void;
  clearProgress: () => void;
  setLastRefresh: (iso: string) => void;
  selectSession: (id: string | null) => void;
  openSession: (id: string) => void;
  openProject: (id: string) => void;
  openContextFile: (path: string) => void;
  consumePendingContextFile: () => string | null;
  requestSearchFocus: () => void;
}

const initialRoute: AppRoute =
  storedRoute && ROUTES.some((r) => r.id === storedRoute)
    ? storedRoute
    : typeof localStorage !== "undefined" && localStorage.getItem("berth.route") === "dashboard"
      ? "sessions"
      : storedRoute ?? "sessions";

export const useAppStore = create<AppStore>((set, get) => ({
  route: ROUTES.some((r) => r.id === initialRoute) ? initialRoute : "sessions",
  sidebarCollapsed: typeof localStorage !== "undefined" && localStorage.getItem("berth.sidebar") === "collapsed",
  commandOpen: false,
  startup: "loading",
  startupMessage: null,
  preferences: null,
  indexHealth: null,
  isRefreshing: false,
  refreshProgress: {},
  lastRefresh: null,
  selectedSessionId: typeof localStorage !== "undefined" ? localStorage.getItem("berth.selectedSession") : null,
  explorerProjectId: null,
  pendingContextFile: null,
  focusSearchRequest: 0,
  setRoute: (route) => {
    localStorage.setItem("berth.route", route);
    set({ route });
  },
  setSidebarCollapsed: (collapsed) => {
    localStorage.setItem("berth.sidebar", collapsed ? "collapsed" : "expanded");
    set({ sidebarCollapsed: collapsed });
  },
  setCommandOpen: (commandOpen) => set({ commandOpen }),
  setBootstrap: (status) => {
    const prefs = status.preferences;
    applyTheme(prefs.theme);
    set({
      startup: status.startup,
      startupMessage: status.message,
      preferences: prefs,
      indexHealth: status.indexHealth,
    });
  },
  setStartup: (startup, startupMessage = null) => set({ startup, startupMessage }),
  setPreferences: (prefs) => {
    applyTheme(prefs.theme);
    set({ preferences: prefs });
  },
  setIndexHealth: (indexHealth) => set({ indexHealth }),
  setRefreshing: (isRefreshing) => set({ isRefreshing }),
  setProgress: (agent, completed, total) =>
    set((s) => ({ refreshProgress: { ...s.refreshProgress, [agent]: { completed, total } } })),
  clearProgress: () => set({ refreshProgress: {} }),
  setLastRefresh: (lastRefresh) => set({ lastRefresh }),
  selectSession: (id) => {
    if (id) localStorage.setItem("berth.selectedSession", id);
    else localStorage.removeItem("berth.selectedSession");
    set({ selectedSessionId: id });
  },
  openSession: (id) => {
    localStorage.setItem("berth.selectedSession", id);
    localStorage.setItem("berth.route", "sessions");
    set({ selectedSessionId: id, route: "sessions" });
  },
  openProject: (id) => {
    localStorage.setItem("berth.route", "sessions");
    set({ explorerProjectId: id, route: "sessions" });
  },
  openContextFile: (path) => {
    localStorage.setItem("berth.route", "context");
    set({ pendingContextFile: path, route: "context" });
  },
  consumePendingContextFile: () => {
    const value = get().pendingContextFile;
    if (value) set({ pendingContextFile: null });
    return value;
  },
  requestSearchFocus: () => set((s) => ({ focusSearchRequest: s.focusSearchRequest + 1 })),
}));

export function bootstrapTheme(prefs: AppPreferences | null) {
  applyTheme(prefs?.theme ?? "system");
}

export { applyTheme };
