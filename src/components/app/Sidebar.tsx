import {
  ArrowLeftRight,
  ChevronLeft,
  ChevronRight,
  FileText,
  FolderKanban,
  Hammer,
  MessagesSquare,
  Plug,
  RefreshCw,
  Search,
  Settings,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { api } from "@/lib/api";
import { relativeTime } from "@/lib/format";
import { useInstallations, useRefreshIndex } from "@/lib/queries";
import { AGENT_KINDS, AGENT_LABEL, type AgentInstallation } from "@/lib/types";
import { cn } from "@/lib/utils";
import { ROUTES, useAppStore, type AppRoute } from "@/stores/app";
import { AgentLogo } from "@/components/app/AgentLogo";
import { BrandMark } from "@/components/app/BrandMark";
import { BadgePill, StatusDot } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

const ROUTE_ICONS: Record<AppRoute, LucideIcon> = {
  sessions: MessagesSquare,
  projects: FolderKanban,
  migration: ArrowLeftRight,
  mcp: Plug,
  skills: Hammer,
  context: FileText,
  settings: Settings,
};

const PRIMARY: AppRoute[] = ["sessions", "projects", "migration"];
const CATALOG: AppRoute[] = ["mcp", "skills", "context"];

function IndexStatusPopover({ collapsed }: { collapsed: boolean }) {
  const { indexHealth, setIndexHealth, isRefreshing } = useAppStore();
  const refresh = useRefreshIndex();
  const [busy, setBusy] = useState<string | null>(null);

  const run = async (action: "start" | "stop" | "restart" | "reindex") => {
    setBusy(action);
    try {
      if (action === "reindex") {
        await api.reindexContextIndex();
        toast.success("Sessions published to the local index");
      } else {
        const fn = action === "start" ? api.startContextIndex : action === "stop" ? api.stopContextIndex : api.restartContextIndex;
        const health = await fn();
        setIndexHealth(health);
      }
    } catch (error) {
      toast.error("Local index action failed", { description: error instanceof Error ? error.message : String(error) });
    } finally {
      setBusy(null);
    }
  };

  const status = indexHealth?.status ?? "stopped";
  const label =
    status === "healthy"
      ? "Local index ready"
      : status === "starting"
        ? "Local index starting"
        : status === "failed"
          ? "Local index unavailable"
          : "Local index stopped";
  const tone = status === "healthy" ? "success" : status === "failed" ? "error" : status === "starting" ? "info" : "neutral";
  const detail = indexHealth?.detail || "The local Context Index has not been checked yet.";

  return (
    <Popover>
      <PopoverTrigger asChild>
        <button
          title={label}
          aria-label={label}
          className={cn(
            "flex h-7 w-full items-center gap-2 rounded-md px-1.5 text-left text-[12px] hover:bg-sidebar-accent/60",
            collapsed && "justify-center px-0",
          )}
        >
          <StatusDot tone={tone} />
          {!collapsed && <span className="truncate font-medium text-sidebar-foreground">{label}</span>}
        </button>
      </PopoverTrigger>
      <PopoverContent side="right" align="end" className="w-80 p-3">
        <div className="mb-2 flex items-center justify-between gap-2">
          <div className="text-[12.5px] font-semibold">Local index</div>
          <BadgePill tone={tone}>{status}</BadgePill>
        </div>
        <p className="text-[12px] leading-relaxed text-muted-foreground">{detail}</p>
        {indexHealth?.apiHost && (
          <div className="mt-2 font-mono text-[11px] text-muted-foreground selectable">{indexHealth.apiHost}</div>
        )}
        <div className="mt-3 grid grid-cols-2 gap-1.5">
          <Button size="sm" variant="outline" disabled={busy !== null || isRefreshing} onClick={() => void run("start")}>
            Start
          </Button>
          <Button size="sm" variant="outline" disabled={busy !== null} onClick={() => void run("stop")}>
            Stop
          </Button>
          <Button size="sm" variant="outline" disabled={busy !== null} onClick={() => void run("restart")}>
            Restart
          </Button>
          <Button size="sm" variant="outline" disabled={busy !== null || refresh.isPending} onClick={() => void run("reindex")}>
            Reindex
          </Button>
        </div>
      </PopoverContent>
    </Popover>
  );
}

function AgentsPopover({ collapsed }: { collapsed: boolean }) {
  const installations = useInstallations();
  const setRoute = useAppStore((s) => s.setRoute);
  const list = installations.data ?? [];
  const available = AGENT_KINDS.filter((a) => list.find((i) => i.agent === a)?.status.kind === "available").length;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <button
          className={cn(
            "flex h-7 w-full items-center gap-1.5 rounded-md px-1.5 text-[11.5px] text-sidebar-foreground/80 hover:bg-sidebar-accent/60",
            collapsed && "justify-center",
          )}
          title={`${available} of ${AGENT_KINDS.length} agents available`}
        >
          <span className="flex items-center gap-0.5">
            {AGENT_KINDS.map((agent) => {
              const installed = list.find((i) => i.agent === agent);
              const ok = installed?.status.kind === "available";
              return (
                <AgentLogo key={agent} agent={agent} size={12} className={ok ? undefined : "opacity-30 grayscale"} />
              );
            })}
          </span>
          {!collapsed && (
            <span className="ml-1 truncate text-muted-foreground">
              {available} of {AGENT_KINDS.length} agents
            </span>
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent side="right" align="end" className="w-80 p-3">
        <div className="mb-2 flex items-baseline justify-between">
          <div className="text-[12.5px] font-semibold">Agents</div>
          <div className="text-[11px] text-muted-foreground">
            {available} of {AGENT_KINDS.length} available
          </div>
        </div>
        <div className="divide-y divide-border/70">
          {list.map((inst) => (
            <AgentRow key={inst.agent} installation={inst} />
          ))}
          {list.length === 0 && <div className="py-3 text-[12px] text-muted-foreground">No agents scanned yet.</div>}
        </div>
        <Button
          size="sm"
          variant="outline"
          className="mt-3 w-full"
          onClick={() => {
            setRoute("settings");
          }}
        >
          Manage locations…
        </Button>
      </PopoverContent>
    </Popover>
  );
}

function AgentRow({ installation }: { installation: AgentInstallation }) {
  const ok = installation.status.kind === "available";
  return (
    <div className="flex items-start gap-2 py-2">
      <AgentLogo agent={installation.agent} size={15} className={cn("mt-0.5", !ok && "opacity-40 grayscale")} />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="text-[12.5px] font-medium text-foreground">{AGENT_LABEL[installation.agent]}</span>
          <BadgePill tone={ok ? "success" : installation.status.kind === "unreadable" ? "error" : "neutral"}>
            {installation.status.kind === "available" ? "Available" : installation.status.kind === "unreadable" ? "Unreadable" : "Not found"}
          </BadgePill>
        </div>
        <div className="text-[11px] text-muted-foreground">
          {installation.sessionCount} session{installation.sessionCount === 1 ? "" : "s"}
          {installation.projectCount ? ` · ${installation.projectCount} project${installation.projectCount === 1 ? "" : "s"}` : ""}
        </div>
        {installation.status.kind === "unreadable" && (
          <div className="mt-0.5 text-[11px] text-destructive">{installation.status.reason}</div>
        )}
      </div>
    </div>
  );
}

function RouteButton({ route, collapsed }: { route: AppRoute; collapsed: boolean }) {
  const active = useAppStore((s) => s.route === route);
  const setRoute = useAppStore((s) => s.setRoute);
  const Icon = ROUTE_ICONS[route];
  const meta = ROUTES.find((r) => r.id === route)!;
  const button = (
    <button
      key={route}
      onClick={() => setRoute(route)}
      className={cn(
        "flex h-8 w-full items-center gap-2 rounded-md px-2 text-[13px] transition-colors duration-100",
        collapsed && "justify-center px-0",
        active
          ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground"
          : "text-sidebar-foreground/85 hover:bg-sidebar-accent/50 hover:text-sidebar-foreground",
      )}
      aria-current={active ? "page" : undefined}
    >
      <Icon className="size-4 shrink-0" strokeWidth={1.8} />
      {!collapsed && <span className="truncate">{meta.title}</span>}
      {!collapsed && <span className="ml-auto font-mono text-[10px] text-muted-foreground/70">⌘{meta.shortcut}</span>}
    </button>
  );
  if (!collapsed) return button;
  return (
    <Tooltip>
      <TooltipTrigger asChild>{button}</TooltipTrigger>
      <TooltipContent side="right">
        {meta.title} · ⌘{meta.shortcut}
      </TooltipContent>
    </Tooltip>
  );
}

export function Sidebar() {
  const collapsed = useAppStore((s) => s.sidebarCollapsed);
  const setCollapsed = useAppStore((s) => s.setSidebarCollapsed);
  const setCommandOpen = useAppStore((s) => s.setCommandOpen);
  const isRefreshing = useAppStore((s) => s.isRefreshing);
  const refreshProgress = useAppStore((s) => s.refreshProgress);
  const lastRefresh = useAppStore((s) => s.lastRefresh);
  const refresh = useRefreshIndex();

  const [tick, setTick] = useState(0);
  useEffect(() => {
    const id = window.setInterval(() => setTick((v) => v + 1), 15_000);
    return () => window.clearInterval(id);
  }, []);

  const progressEntries = Object.entries(refreshProgress);
  const activeProgress = progressEntries.find(([, p]) => p.total === 0 || p.completed < p.total);
  const refreshLabel = activeProgress
    ? activeProgress[1].total > 0
      ? `${AGENT_LABEL[activeProgress[0] as keyof typeof AGENT_LABEL] ?? activeProgress[0]} ${activeProgress[1].completed}/${activeProgress[1].total}`
      : "Indexing…"
    : "Indexing…";

  return (
    <aside
      className={cn(
        "flex h-full shrink-0 flex-col border-r border-sidebar-border bg-sidebar/85 backdrop-blur-xl select-none",
        collapsed ? "w-[76px]" : "w-[216px]",
      )}
    >
      {/* macOS traffic lights live over this drag strip */}
      <div data-tauri-drag-region className="drag-region h-[38px] shrink-0" />
      <div className={cn("flex items-center gap-2 px-3 pb-2", collapsed && "flex-col px-2")}>
        {!collapsed && (
          <div className="flex min-w-0 items-center gap-2">
            <BrandMark size={20} />
            <span className="truncate text-[14px] font-semibold tracking-[-0.01em]">Berth</span>
          </div>
        )}
        {collapsed && <BrandMark size={22} />}
        <Button
          variant="ghost"
          size="icon-xs"
          className={cn("ml-auto text-muted-foreground", collapsed && "ml-0")}
          onClick={() => setCollapsed(!collapsed)}
          title={collapsed ? "Expand sidebar" : "Collapse sidebar"}
        >
          {collapsed ? <ChevronRight className="size-3.5" /> : <ChevronLeft className="size-3.5" />}
        </Button>
      </div>

      <div className="px-2 pb-2">
        <button
          onClick={() => setCommandOpen(true)}
          className={cn(
            "flex h-8 w-full items-center gap-2 rounded-md border border-sidebar-border bg-background/60 px-2 text-[12px] text-muted-foreground hover:bg-background",
            collapsed && "justify-center px-0",
          )}
          title="Jump to… (⌘K)"
        >
          <Search className="size-3.5" />
          {!collapsed && (
            <>
              <span>Jump to…</span>
              <kbd className="ml-auto rounded border border-border bg-card px-1 font-sans text-[10px]">⌘K</kbd>
            </>
          )}
        </button>
      </div>

      <nav className="flex-1 overflow-y-auto px-2 pb-2">
        <div className="space-y-0.5">
          {PRIMARY.map((route) => (
            <RouteButton key={route} route={route} collapsed={collapsed} />
          ))}
        </div>
        {!collapsed && (
          <div className="mt-4 mb-1 px-2 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground/70">
            Catalog
          </div>
        )}
        {collapsed && <div className="mx-2 my-2 border-t border-sidebar-border" />}
        <div className="space-y-0.5">
          {CATALOG.map((route) => (
            <RouteButton key={route} route={route} collapsed={collapsed} />
          ))}
        </div>
      </nav>

      <div className={cn("space-y-1 border-t border-sidebar-border p-2", collapsed && "px-1.5")}>
        <IndexStatusPopover collapsed={collapsed} />
        {!collapsed && (
          <div className="flex items-center gap-1 px-1.5 text-[11px] text-muted-foreground">
            {isRefreshing ? (
              <>
                <span className="size-3 animate-spin rounded-full border-[1.5px] border-muted-foreground/30 border-t-muted-foreground" />
                <span className="truncate">{refreshLabel}</span>
              </>
            ) : (
              <span className="truncate" key={tick}>
                {lastRefresh ? `Indexed ${relativeTime(lastRefresh)}` : "Not indexed yet"}
              </span>
            )}
            <Button
              variant="ghost"
              size="icon-xs"
              className="ml-auto"
              title="Refresh index (⌘R)"
              disabled={refresh.isPending}
              onClick={() => refresh.mutate()}
            >
              <RefreshCw className={cn("size-3", isRefreshing && "animate-spin")} />
            </Button>
          </div>
        )}
        <AgentsPopover collapsed={collapsed} />
        <RouteButton route="settings" collapsed={collapsed} />
      </div>
    </aside>
  );
}
