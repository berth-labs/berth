import { AlertTriangle } from "lucide-react";
import { AgentLogo } from "@/components/app/AgentLogo";
import { PathText } from "@/components/app/StateViews";
import { plural } from "@/lib/format";
import { AGENT_LABEL, type AgentKind, type ProjectSummary } from "@/lib/types";
import { cn } from "@/lib/utils";

export function AgentLogos({
  agents,
  size = 14,
  className,
}: {
  agents: AgentKind[];
  size?: number;
  className?: string;
}) {
  const unique = Array.from(new Set(agents));
  return (
    <span className={cn("inline-flex shrink-0 items-center gap-1", className)}>
      {unique.map((agent) => (
        <span key={agent} className="inline-flex" title={AGENT_LABEL[agent]} role="img" aria-label={AGENT_LABEL[agent]}>
          <AgentLogo agent={agent} size={size} />
        </span>
      ))}
    </span>
  );
}

export function projectAgents(project: Pick<ProjectSummary, "agents" | "agent">): AgentKind[] {
  return project.agents.length > 0 ? project.agents : [project.agent];
}

export function ProjectRow({
  project,
  selected,
  onSelect,
}: {
  project: ProjectSummary;
  selected: boolean;
  onSelect: () => void;
}) {
  const totalSessions = project.sessionCount + project.subagentCount;
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-current={selected ? "true" : undefined}
      className={cn(
        "group flex w-full items-start gap-2 rounded-md px-2.5 py-2 text-left outline-none transition-colors duration-100 focus-visible:ring-2 focus-visible:ring-ring/50",
        selected ? "bg-accent text-accent-foreground" : "hover:bg-accent/50",
      )}
    >
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-[13px] font-medium" title={project.name}>
            {project.name}
          </span>
          {project.pathIsInferred && (
            <span
              className="inline-flex shrink-0 text-amber-600 dark:text-amber-400"
              title="Path inferred from folder name"
            >
              <AlertTriangle
                className="size-3.5"
                role="img"
                aria-label="Path inferred from folder name"
              />
            </span>
          )}
        </div>
        <PathText
          path={project.path}
          className={cn("mt-0.5 text-[11.5px]", selected ? "text-accent-foreground/70" : "text-muted-foreground")}
        />
        <div className="mt-1.5 flex items-center gap-1.5">
          <AgentLogos agents={projectAgents(project)} size={13} />
          <span
            className="ml-auto font-mono text-[11px] tabular-nums text-muted-foreground"
            title={`${plural(project.sessionCount, "session")} · ${plural(project.subagentCount, "subagent")}`}
          >
            {totalSessions}
          </span>
        </div>
      </div>
    </button>
  );
}
