import { FolderKanban, RefreshCw, Search, SearchX, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { PageToolbar } from "@/components/app/PageHeader";
import { Callout, EmptyState, LoadingState } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { plural } from "@/lib/format";
import { useProjects, useRefreshIndex } from "@/lib/queries";
import type { ProjectSummary } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { ProjectDetail } from "./ProjectDetail";
import { ProjectRow } from "./ProjectRow";

function normalize(value: string): string {
  return value.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}

function matchesProject(project: ProjectSummary, query: string): boolean {
  const tokens = normalize(query).split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return true;
  const haystack = normalize(`${project.name} ${project.path}`);
  return tokens.every((token) => haystack.includes(token));
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function ProjectsPage() {
  const projectsQuery = useProjects();
  const refresh = useRefreshIndex();
  const isRefreshing = useAppStore((s) => s.isRefreshing);
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const projects = useMemo(() => projectsQuery.data ?? [], [projectsQuery.data]);
  const filtered = useMemo(
    () => projects.filter((project) => matchesProject(project, search)),
    [projects, search],
  );
  const searchActive = search.trim().length > 0;
  const refreshing = isRefreshing || refresh.isPending;

  useEffect(() => {
    if (projects.length === 0) {
      if (selectedId !== null) setSelectedId(null);
      return;
    }
    if (selectedId && projects.some((project) => project.id === selectedId)) {
      if (filtered.length > 0 && !filtered.some((project) => project.id === selectedId)) {
        setSelectedId(filtered[0].id);
      }
      return;
    }
    if (filtered.length > 0) {
      setSelectedId(filtered[0].id);
    } else if (selectedId !== null) {
      setSelectedId(null);
    }
  }, [projects, filtered, selectedId]);

  const selectedProject = useMemo(
    () => projects.find((project) => project.id === selectedId) ?? null,
    [projects, selectedId],
  );

  const subtitle = projectsQuery.data
    ? searchActive
      ? `${filtered.length} of ${plural(projects.length, "project")}`
      : plural(projects.length, "project")
    : undefined;

  return (
    <div className="flex h-full flex-col">
      <PageToolbar
        title="Projects"
        subtitle={subtitle}
        actions={
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Refresh index"
            title="Refresh index"
            disabled={refreshing}
            onClick={() => refresh.mutate()}
          >
            <RefreshCw className={cn("size-3.5", refreshing && "animate-spin")} />
          </Button>
        }
      />

      {projectsQuery.isPending ? (
        <LoadingState label="Loading projects…" className="flex-1" />
      ) : projectsQuery.isError ? (
        <div className="flex flex-1 items-center justify-center p-6">
          <Callout
            tone="error"
            title="Could not load projects"
            className="w-full max-w-[460px]"
            action={
              <Button variant="outline" size="sm" onClick={() => void projectsQuery.refetch()}>
                Retry
              </Button>
            }
          >
            {errorMessage(projectsQuery.error)}
          </Callout>
        </div>
      ) : projects.length === 0 ? (
        <EmptyState
          icon={FolderKanban}
          title="No projects yet"
          message="Projects appear here once sessions are indexed from an agent. Refresh to scan this Mac again."
          action={
            <Button variant="outline" size="sm" onClick={() => refresh.mutate()} disabled={refreshing}>
              <RefreshCw className={cn("size-3.5", refreshing && "animate-spin")} />
              Refresh
            </Button>
          }
          className="flex-1"
        />
      ) : (
        <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
          <ResizablePanel
            defaultSize={280}
            minSize={240}
            maxSize={340}
            className="min-w-0"
            style={{ overflow: "hidden" }}
          >
            <div className="flex h-full min-h-0 flex-col bg-card/40">
              <div className="shrink-0 border-b border-border/70 p-2.5">
                <div className="relative">
                  <Search
                    className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                    aria-hidden
                  />
                  <Input
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    placeholder="Search projects"
                    aria-label="Search projects"
                    spellCheck={false}
                    className="h-8 pr-7 pl-8 text-[12.5px] md:text-[12.5px]"
                  />
                  {search.length > 0 && (
                    <button
                      type="button"
                      onClick={() => setSearch("")}
                      aria-label="Clear search"
                      title="Clear search"
                      className="absolute top-1/2 right-1.5 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                    >
                      <X className="size-3.5" />
                    </button>
                  )}
                </div>
              </div>
              <div className="min-h-0 flex-1 overflow-y-auto p-1.5">
                {filtered.length === 0 ? (
                  <div className="flex flex-col items-center gap-2 px-4 py-10 text-center">
                    <SearchX className="size-4 text-muted-foreground" aria-hidden />
                    <div className="text-[12.5px] text-muted-foreground">No projects match</div>
                    <Button variant="outline" size="xs" onClick={() => setSearch("")}>
                      Clear
                    </Button>
                  </div>
                ) : (
                  <div className="space-y-0.5">
                    {filtered.map((project) => (
                      <ProjectRow
                        key={project.id}
                        project={project}
                        selected={project.id === selectedProject?.id}
                        onSelect={() => setSelectedId(project.id)}
                      />
                    ))}
                  </div>
                )}
              </div>
            </div>
          </ResizablePanel>
          <ResizableHandle withHandle />
          <ResizablePanel className="min-w-0" style={{ overflow: "hidden" }}>
            {selectedProject ? (
              <ProjectDetail key={selectedProject.id} project={selectedProject} />
            ) : (
              <EmptyState
                icon={FolderKanban}
                title="Select a project"
                message="Choose a project from the list to see its sessions and context files."
              />
            )}
          </ResizablePanel>
        </ResizablePanelGroup>
      )}
    </div>
  );
}
