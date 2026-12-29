import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import { PageToolbar } from "@/components/app/PageHeader";
import { Button } from "@/components/ui/button";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { TooltipProvider } from "@/components/ui/tooltip";
import { basename, sessionsLabel } from "@/lib/format";
import { useProjects, useRefreshIndex, useSessions } from "@/lib/queries";
import { AGENT_LABEL, type AgentKind, type SessionQuery, type SessionSort } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { IconTip } from "./IconTip";
import { buildListRows, orderedSessionIds, type SessionGrouping } from "./SessionListModel";
import { SessionListPane } from "./SessionListPane";
import { SessionReader } from "./SessionReader";
import { errorMessage } from "./sessionUtils";

export function SessionsPage() {
  const setRoute = useAppStore((s) => s.setRoute);
  const explorerProjectId = useAppStore((s) => s.explorerProjectId);
  const isRefreshing = useAppStore((s) => s.isRefreshing);
  const focusSearchRequest = useAppStore((s) => s.focusSearchRequest);
  const refresh = useRefreshIndex();
  const projectsQuery = useProjects();

  const [searchInput, setSearchInput] = useState("");
  const [activeQuery, setActiveQuery] = useState("");
  const [agentFilter, setAgentFilter] = useState<AgentKind | null>(null);
  const [grouping, setGrouping] = useState<SessionGrouping>("project");
  const [sort, setSort] = useState<SessionSort>("recentActivity");
  const [showSubagents, setShowSubagents] = useState(true);
  const [projectFilter, setProjectFilter] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  // Debounce the raw search field before it reaches the sessions query (180ms).
  useEffect(() => {
    const timer = window.setTimeout(() => setActiveQuery(searchInput), 180);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  // Apply project navigation from the store once, then clear the store value.
  useEffect(() => {
    if (!explorerProjectId) return;
    setProjectFilter(explorerProjectId);
    useAppStore.setState({ explorerProjectId: null });
  }, [explorerProjectId]);

  const trimmedQuery = activeQuery.trim();
  const query = useMemo<SessionQuery>(
    () => ({
      agent: agentFilter,
      projectId: projectFilter,
      text: trimmedQuery,
      includeSubagents: showSubagents,
      sort,
      limit: 2000,
    }),
    [agentFilter, projectFilter, trimmedQuery, showSubagents, sort],
  );
  const sessionsQuery = useSessions(query);

  const projects = useMemo(() => projectsQuery.data ?? [], [projectsQuery.data]);
  const sessions = useMemo(() => sessionsQuery.data?.sessions ?? [], [sessionsQuery.data]);
  const totalMatches = sessionsQuery.data?.totalMatches ?? sessions.length;

  const rows = useMemo(
    () =>
      buildListRows({
        sessions,
        projects,
        grouping,
        showSubagents,
        searchQuery: trimmedQuery,
      }),
    [sessions, projects, grouping, showSubagents, trimmedQuery],
  );
  const orderedIds = useMemo(() => orderedSessionIds(rows), [rows]);

  const projectFilterInfo = useMemo(() => {
    if (!projectFilter) return null;
    const project = projects.find((item) => item.id === projectFilter);
    if (project) {
      return { name: project.name || basename(project.path) || projectFilter, path: project.path || projectFilter };
    }
    const match = sessions.find((session) => session.projectId === projectFilter);
    if (match) {
      return { name: basename(match.projectPath) || projectFilter, path: match.projectPath || projectFilter };
    }
    return { name: projectFilter.replace(/^project:/, "") || projectFilter, path: projectFilter };
  }, [projectFilter, projects, sessions]);

  const clearSearch = useCallback(() => {
    setSearchInput("");
    setActiveQuery("");
    searchInputRef.current?.focus();
  }, []);

  const handleSearchInputChange = useCallback((value: string) => {
    setSearchInput(value);
  }, []);

  const subtitle = useMemo(() => {
    if (!sessionsQuery.data) {
      return sessionsQuery.isError ? "Sessions unavailable" : "Loading sessions…";
    }
    const countLabel = sessionsLabel(totalMatches);
    if (projectFilterInfo) return `Filtered to ${projectFilterInfo.name} · ${countLabel}`;
    if (agentFilter) return `${countLabel} in ${AGENT_LABEL[agentFilter]}`;
    return `${countLabel} across all agents`;
  }, [agentFilter, projectFilterInfo, sessionsQuery.data, sessionsQuery.isError, totalMatches]);

  const isInitialLoading = !sessionsQuery.data && !sessionsQuery.isError;
  const loadError = sessionsQuery.isError ? errorMessage(sessionsQuery.error) : null;

  return (
    <TooltipProvider delayDuration={450}>
      <div className="flex h-full min-h-0 flex-col">
        <PageToolbar
          title="Sessions"
          subtitle={subtitle}
          actions={
            <IconTip label={isRefreshing ? "Refreshing index…" : "Refresh index"}>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                className="size-7 text-muted-foreground hover:text-foreground"
                aria-label="Refresh index"
                disabled={isRefreshing}
                onClick={() => refresh.mutate()}
              >
                <RefreshCw className={cn("size-3.5", isRefreshing && "animate-spin")} />
              </Button>
            </IconTip>
          }
        />
        <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
          <ResizablePanel
            defaultSize={320}
            minSize={280}
            maxSize={380}
            className="min-h-0 min-w-0"
            style={{ overflow: "hidden" }}
          >
            <SessionListPane
              rows={rows}
              isLoading={isInitialLoading || (isRefreshing && !sessionsQuery.data)}
              isFetching={sessionsQuery.isFetching}
              loadError={loadError}
              onRetry={() => void sessionsQuery.refetch()}
              searchInput={searchInput}
              searchInputRef={searchInputRef}
              onSearchInputChange={handleSearchInputChange}
              onClearSearch={clearSearch}
              focusSearchRequest={focusSearchRequest}
              activeQuery={trimmedQuery}
              agentFilter={agentFilter}
              onAgentFilterChange={setAgentFilter}
              grouping={grouping}
              onGroupingChange={setGrouping}
              sort={sort}
              onSortChange={setSort}
              showSubagents={showSubagents}
              onShowSubagentsChange={setShowSubagents}
              projectFilter={projectFilter}
              projectFilterLabel={projectFilterInfo?.name ?? ""}
              projectFilterTitle={projectFilterInfo?.path ?? ""}
              onClearProjectFilter={() => setProjectFilter(null)}
              onClearAgentFilter={() => setAgentFilter(null)}
              onOpenSettings={() => setRoute("settings")}
            />
          </ResizablePanel>
          <ResizableHandle className="w-[3px] bg-border/80 transition-colors hover:bg-primary/40 active:bg-primary/50" />
          <ResizablePanel minSize={420} className="min-h-0 min-w-0" style={{ overflow: "hidden" }}>
            <SessionReader orderedIds={orderedIds} />
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>
    </TooltipProvider>
  );
}
