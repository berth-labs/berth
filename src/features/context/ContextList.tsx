import { FileText, FolderKanban, Search, SearchX, X } from "lucide-react";
import { useMemo } from "react";
import { AgentLogo } from "@/components/app/AgentLogo";
import { Callout, EmptyState, LoadingState } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { abbreviatePath, basename, filesSize, parentPath, truncateMiddle } from "@/lib/format";
import type { ContextFile } from "@/lib/types";
import { cn } from "@/lib/utils";
import {
  CONTEXT_KIND_ICON,
  CONTEXT_KIND_LABEL,
  normalizeSearchText,
} from "./contextMeta";

interface ContextListProps {
  files: ContextFile[];
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  search: string;
  onSearchChange: (value: string) => void;
  selectedPath: string | null;
  onSelect: (file: ContextFile) => void;
  onOpenSettings: () => void;
}

function byName(a: ContextFile, b: ContextFile): number {
  return a.displayName.localeCompare(b.displayName) || a.path.localeCompare(b.path);
}

function GroupHeading({ title, count }: { title: string; count?: number }) {
  return (
    <div className="flex items-center gap-2 px-2.5 pt-2.5 pb-1">
      <span className="text-[10.5px] font-semibold tracking-wider text-muted-foreground/80 uppercase">{title}</span>
      {count !== undefined && (
        <span className="ml-auto font-mono text-[10.5px] tabular-nums text-muted-foreground">{count}</span>
      )}
    </div>
  );
}

function ContextFileRow({
  file,
  selected,
  onSelect,
}: {
  file: ContextFile;
  selected: boolean;
  onSelect: (file: ContextFile) => void;
}) {
  const Icon = CONTEXT_KIND_ICON[file.kind];
  const parent = parentPath(file.path);
  const parentLabel = truncateMiddle(abbreviatePath(parent), 34);
  return (
    <button
      type="button"
      onClick={() => onSelect(file)}
      aria-current={selected ? "true" : undefined}
      title={file.path}
      className={cn(
        "group flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left outline-none transition-colors duration-100 focus-visible:ring-2 focus-visible:ring-ring/50",
        selected ? "bg-accent text-accent-foreground" : "hover:bg-accent/50",
      )}
    >
      <Icon
        className={cn("size-3.5 shrink-0", selected ? "text-accent-foreground" : "text-muted-foreground")}
        aria-hidden
      />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          {file.agent && <AgentLogo agent={file.agent} size={12} className="shrink-0" />}
          <span className="truncate text-[13px] font-medium" title={file.displayName}>
            {file.displayName}
          </span>
        </div>
        <div
          className={cn(
            "mt-0.5 truncate text-[11px]",
            selected ? "text-accent-foreground/70" : "text-muted-foreground",
          )}
          title={parent}
        >
          {parentLabel}
        </div>
      </div>
      <span
        className={cn(
          "shrink-0 font-mono text-[10.5px] tabular-nums",
          selected ? "text-accent-foreground/70" : "text-muted-foreground",
        )}
      >
        {filesSize(file.sizeBytes)}
      </span>
    </button>
  );
}

export function ContextList({
  files,
  loading,
  error,
  onRetry,
  search,
  onSearchChange,
  selectedPath,
  onSelect,
  onOpenSettings,
}: ContextListProps) {
  const filtered = useMemo(() => {
    const tokens = normalizeSearchText(search).split(/\s+/).filter(Boolean);
    if (tokens.length === 0) return files;
    return files.filter((file) => {
      const haystack = normalizeSearchText(
        [file.displayName, file.path, CONTEXT_KIND_LABEL[file.kind], file.projectPath ?? ""].join(" "),
      );
      return tokens.every((token) => haystack.includes(token));
    });
  }, [files, search]);

  const groups = useMemo(() => {
    const globalFiles: ContextFile[] = [];
    const memoryFiles: ContextFile[] = [];
    const projectMap = new Map<string, ContextFile[]>();
    for (const file of filtered) {
      if (file.kind === "memory") {
        memoryFiles.push(file);
      } else if (!file.projectPath) {
        globalFiles.push(file);
      } else {
        const list = projectMap.get(file.projectPath) ?? [];
        list.push(file);
        projectMap.set(file.projectPath, list);
      }
    }
    const projects = Array.from(projectMap.entries())
      .map(([projectPath, projectFiles]) => ({
        projectPath,
        files: [...projectFiles].sort(byName),
      }))
      .sort(
        (a, b) =>
          basename(a.projectPath).localeCompare(basename(b.projectPath)) ||
          a.projectPath.localeCompare(b.projectPath),
      );
    return {
      globalFiles: [...globalFiles].sort(byName),
      memoryFiles: [...memoryFiles].sort(byName),
      projects,
    };
  }, [filtered]);

  const searchDisabled = loading || files.length === 0;

  return (
    <div className="flex h-full min-h-0 flex-col bg-card/40">
      <div className="shrink-0 border-b border-border/70 p-2.5">
        <div className="relative">
          <Search
            className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            value={search}
            onChange={(event) => onSearchChange(event.target.value)}
            placeholder="Search context files"
            aria-label="Search context files"
            spellCheck={false}
            disabled={searchDisabled}
            className="h-8 pr-7 pl-8 text-[12.5px] md:text-[12.5px]"
          />
          {search.length > 0 && (
            <button
              type="button"
              onClick={() => onSearchChange("")}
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
        {loading ? (
          <LoadingState label="Loading context files…" className="h-full" />
        ) : error && files.length === 0 ? (
          <div className="p-2">
            <Callout
              tone="error"
              title="Could not load context files"
              action={
                <Button variant="outline" size="xs" onClick={onRetry}>
                  Retry
                </Button>
              }
            >
              {error}
            </Callout>
          </div>
        ) : files.length === 0 ? (
          <EmptyState
            icon={FileText}
            title="No context files"
            message="Context files are read from agent instruction, memory, rule, and settings locations. Check agent locations in Settings if something is missing."
            action={
              <Button variant="outline" size="sm" onClick={onOpenSettings}>
                Open Settings
              </Button>
            }
          />
        ) : filtered.length === 0 ? (
          <div className="flex flex-col items-center gap-2 px-4 py-10 text-center">
            <SearchX className="size-4 text-muted-foreground" aria-hidden />
            <div className="text-[12.5px] text-muted-foreground">No context files match</div>
            <Button variant="outline" size="xs" onClick={() => onSearchChange("")}>
              Clear search
            </Button>
          </div>
        ) : (
          <div className="pb-2">
            {error && (
              <div className="px-1 pt-1 pb-1.5">
                <Callout
                  tone="error"
                  title="Could not refresh context files"
                  action={
                    <Button variant="outline" size="xs" onClick={onRetry}>
                      Retry
                    </Button>
                  }
                >
                  {error}
                </Callout>
              </div>
            )}
            {groups.globalFiles.length > 0 && (
              <section>
                <GroupHeading title="Global" count={groups.globalFiles.length} />
                <div className="space-y-0.5">
                  {groups.globalFiles.map((file) => (
                    <ContextFileRow
                      key={file.path}
                      file={file}
                      selected={file.path === selectedPath}
                      onSelect={onSelect}
                    />
                  ))}
                </div>
              </section>
            )}
            {groups.memoryFiles.length > 0 && (
              <section>
                <GroupHeading title="Memory" count={groups.memoryFiles.length} />
                <div className="space-y-0.5">
                  {groups.memoryFiles.map((file) => (
                    <ContextFileRow
                      key={file.path}
                      file={file}
                      selected={file.path === selectedPath}
                      onSelect={onSelect}
                    />
                  ))}
                </div>
              </section>
            )}
            {groups.projects.length > 0 && (
              <section>
                <GroupHeading
                  title="Projects"
                  count={groups.projects.reduce((sum, group) => sum + group.files.length, 0)}
                />
                <div className="space-y-1">
                  {groups.projects.map((group) => (
                    <div key={group.projectPath}>
                      <div className="flex items-center gap-1.5 px-2.5 pt-1 pb-1" title={group.projectPath}>
                        <FolderKanban className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
                        <span className="truncate text-[11.5px] font-medium text-foreground/80">
                          {basename(group.projectPath) || group.projectPath}
                        </span>
                        <span className="ml-auto font-mono text-[10.5px] tabular-nums text-muted-foreground">
                          {group.files.length}
                        </span>
                      </div>
                      <div className="space-y-0.5">
                        {group.files.map((file) => (
                          <ContextFileRow
                            key={file.path}
                            file={file}
                            selected={file.path === selectedPath}
                            onSelect={onSelect}
                          />
                        ))}
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
