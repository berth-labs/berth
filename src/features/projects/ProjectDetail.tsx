import {
  AlertTriangle,
  ChevronRight,
  Copy,
  CornerDownRight,
  FolderOpen,
  MessagesSquare,
  Play,
} from "lucide-react";
import { useMemo, useState, type KeyboardEvent, type MouseEvent } from "react";
import { toast } from "sonner";
import { AgentLogo } from "@/components/app/AgentLogo";
import { SectionHeading } from "@/components/app/PageHeader";
import {
  BadgePill,
  Callout,
  InlineSpinner,
  LoadingState,
  PathText,
  StatCell,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { CONTEXT_KIND_ICON, CONTEXT_KIND_LABEL } from "@/features/context/contextMeta";
import { api } from "@/lib/api";
import {
  abbreviatePath,
  absoluteDateTime,
  messagesLabel,
  parentPath,
  relativeTime,
  resumeCommand,
} from "@/lib/format";
import { useContextFiles, useSessions } from "@/lib/queries";
import {
  AGENT_LABEL,
  type ContextFile,
  type ProjectSummary,
  type SessionSummary,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { projectAgents } from "./ProjectRow";

const SCROLL_CONTENT_BLOCK = "[&_[data-slot=scroll-area-viewport]>div]:block!";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

async function copyText(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Fall through to the textarea copy path below.
    }
  }
  const textarea = document.createElement("textarea");
  textarea.value = text;
  textarea.setAttribute("readonly", "");
  textarea.style.position = "fixed";
  textarea.style.opacity = "0";
  document.body.appendChild(textarea);
  textarea.select();
  const copied = document.execCommand("copy");
  document.body.removeChild(textarea);
  if (!copied) throw new Error("Clipboard is not available in this environment.");
}

function RecentSessionRow({ session, projectPath }: { session: SessionSummary; projectPath: string }) {
  const openSession = useAppStore((s) => s.openSession);
  const [resuming, setResuming] = useState(false);
  const command = resumeCommand(session.agent, session.originalId);
  const timestamp = session.updatedAt ?? session.createdAt;

  const handleRowClick = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target;
    if (target instanceof Element && target.closest("button")) return;
    openSession(session.id);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      openSession(session.id);
    }
  };

  const handleResume = async (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (!command || resuming) return;
    setResuming(true);
    try {
      await api.resumeSession(session.agent, session.originalId, projectPath);
    } catch (error) {
      toast.error("Could not resume session", { description: errorMessage(error) });
    } finally {
      setResuming(false);
    }
  };

  const handleCopyResume = async (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (!command) return;
    try {
      await copyText(command);
      toast.success("Resume command copied");
    } catch (error) {
      toast.error("Could not copy resume command", { description: errorMessage(error) });
    }
  };

  const handleReveal = async (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (!session.sourcePath) return;
    try {
      await api.revealPath(session.sourcePath);
    } catch (error) {
      toast.error("Could not reveal session file", { description: errorMessage(error) });
    }
  };

  return (
    <div
      role="button"
      tabIndex={0}
      aria-label={`Open session ${session.title}`}
      onClick={handleRowClick}
      onKeyDown={handleKeyDown}
      className={cn(
        "group flex cursor-pointer items-center gap-2.5 px-3 py-2 outline-none transition-colors hover:bg-accent/40 focus-visible:bg-accent/50",
        session.isSubagent && "pl-6",
      )}
    >
      {session.isSubagent && (
        <CornerDownRight className="size-3.5 shrink-0 text-muted-foreground/70" aria-hidden />
      )}
      <AgentLogo agent={session.agent} size={15} className="shrink-0" />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-[13px] font-medium" title={session.title}>
            {session.title}
          </span>
          {session.isSubagent && (
            <BadgePill
              tone="neutral"
              title={session.subagentType ? `Subagent · ${session.subagentType}` : "Subagent session"}
            >
              Subagent
            </BadgePill>
          )}
        </div>
        <div className="mt-0.5 flex min-w-0 items-center gap-1 text-[11.5px] text-muted-foreground">
          <span title={absoluteDateTime(timestamp)}>{relativeTime(timestamp)}</span>
          <span aria-hidden>·</span>
          <span>{messagesLabel(session.messageCount)}</span>
          {session.isSubagent && session.subagentType && (
            <>
              <span aria-hidden>·</span>
              <span className="truncate">{session.subagentType}</span>
            </>
          )}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-0.5 opacity-70 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          disabled={!command || resuming}
          onClick={(event) => void handleResume(event)}
          title={command ? "Resume session" : "Resume is not available for ZCode"}
          aria-label="Resume session"
          className="pointer-events-auto text-muted-foreground hover:text-foreground disabled:pointer-events-auto"
        >
          {resuming ? <InlineSpinner /> : <Play className="size-3" />}
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          disabled={!command}
          onClick={(event) => void handleCopyResume(event)}
          title="Copy resume command"
          aria-label="Copy resume command"
          className="pointer-events-auto text-muted-foreground hover:text-foreground disabled:pointer-events-auto"
        >
          <Copy className="size-3" />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          disabled={!session.sourcePath}
          onClick={(event) => void handleReveal(event)}
          title={session.sourcePath ? "Reveal session file" : "No source file recorded"}
          aria-label="Reveal session file"
          className="pointer-events-auto text-muted-foreground hover:text-foreground disabled:pointer-events-auto"
        >
          <FolderOpen className="size-3" />
        </Button>
      </div>
    </div>
  );
}

function ContextFileRow({ file }: { file: ContextFile }) {
  const openContextFile = useAppStore((s) => s.openContextFile);
  const Icon = CONTEXT_KIND_ICON[file.kind];
  const location = abbreviatePath(parentPath(file.path));
  return (
    <button
      type="button"
      onClick={() => openContextFile(file.path)}
      title={file.path}
      className="group flex w-full items-center gap-2.5 px-3 py-2 text-left outline-none transition-colors hover:bg-accent/40 focus-visible:bg-accent/50"
    >
      <Icon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13px] font-medium" title={file.displayName}>
          {file.displayName}
        </div>
        <div className="mt-0.5 flex min-w-0 items-center gap-1 text-[11.5px] text-muted-foreground">
          <span className="shrink-0">{CONTEXT_KIND_LABEL[file.kind]}</span>
          <span aria-hidden>·</span>
          <span className="truncate">{location}</span>
        </div>
      </div>
      <ChevronRight
        className="size-3.5 shrink-0 text-muted-foreground/70 transition-transform group-hover:translate-x-0.5"
        aria-hidden
      />
    </button>
  );
}

export function ProjectDetail({ project }: { project: ProjectSummary }) {
  const setRoute = useAppStore((s) => s.setRoute);
  const openProject = useAppStore((s) => s.openProject);

  const sessionsQuery = useSessions({
    projectId: project.id,
    sort: "recentActivity",
    includeSubagents: true,
    limit: 25,
  });
  const contextQuery = useContextFiles();

  const agents = projectAgents(project);
  const sessions = useMemo(
    () => (sessionsQuery.data?.sessions ?? []).filter((session) => session.projectId === project.id),
    [sessionsQuery.data, project.id],
  );
  const contextFiles = useMemo(
    () => (contextQuery.data ?? []).filter((file) => file.projectPath === project.path),
    [contextQuery.data, project.path],
  );

  const handleReveal = async () => {
    if (!project.path) return;
    try {
      await api.revealPath(project.path);
    } catch (error) {
      toast.error("Could not reveal project in Finder", { description: errorMessage(error) });
    }
  };

  const sessionsLoading = sessionsQuery.isLoading || sessionsQuery.isPlaceholderData;

  return (
    <ScrollArea className={cn("h-full", SCROLL_CONTENT_BLOCK)}>
      <div className="mx-auto w-full max-w-[860px] space-y-5 px-6 py-5">
        <section>
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="min-w-0 truncate text-[19px] font-semibold tracking-[-0.01em]" title={project.name}>
                  {project.name}
                </h2>
                {project.pathIsInferred && (
                  <BadgePill tone="warning" title="Path inferred from folder name">
                    <AlertTriangle className="size-3" aria-hidden />
                    Inferred path
                  </BadgePill>
                )}
              </div>
              <div className="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[12px] text-muted-foreground">
                {agents.map((agent) => (
                  <span key={agent} className="inline-flex items-center gap-1">
                    <AgentLogo agent={agent} size={13} />
                    {AGENT_LABEL[agent]}
                  </span>
                ))}
              </div>
            </div>
            <div className="flex shrink-0 items-center gap-1.5">
              <Button
                variant="outline"
                size="sm"
                onClick={() => void handleReveal()}
                disabled={!project.path}
                title="Reveal in Finder"
              >
                <FolderOpen className="size-3.5" />
                Reveal in Finder
              </Button>
              <Button size="sm" onClick={() => openProject(project.id)} title="Open in Sessions">
                <MessagesSquare className="size-3.5" />
                Open in Sessions
              </Button>
            </div>
          </div>

          <div className="mt-2.5 flex min-w-0 items-center gap-1.5 text-muted-foreground">
            <FolderOpen className="size-3.5 shrink-0" aria-hidden />
            <PathText path={project.path} className="min-w-0 flex-1 text-[12px]" />
          </div>

          {project.pathIsInferred && (
            <Callout tone="warning" title="Path inferred from folder name" className="mt-3">
              Session records did not include a full project path, so this location was inferred from the folder name.
              Verify it before revealing the folder or resuming sessions.
            </Callout>
          )}
        </section>

        <section className="grid grid-cols-3 gap-4 rounded-lg border border-border/80 bg-card px-4 py-3.5">
          <StatCell value={project.sessionCount} label="Sessions" />
          <StatCell value={project.subagentCount} label="Subagents" />
          <div title={absoluteDateTime(project.lastActivityAt)}>
            <StatCell value={relativeTime(project.lastActivityAt)} label="Last activity" />
          </div>
        </section>

        <section className="space-y-1.5">
          <SectionHeading
            title="Recent sessions"
            count={!sessionsLoading && sessionsQuery.data ? sessionsQuery.data.totalMatches : undefined}
            actions={
              <Button
                variant="link"
                size="xs"
                className="h-6 px-1 text-[12px]"
                onClick={() => openProject(project.id)}
                title="Show all sessions for this project in Sessions"
              >
                Show all in Sessions
              </Button>
            }
          />
          <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
            {sessionsLoading ? (
              <LoadingState label="Loading sessions…" className="min-h-[96px]" />
            ) : sessionsQuery.isError ? (
              <div className="p-3">
                <Callout
                  tone="error"
                  title="Could not load sessions"
                  action={
                    <Button variant="outline" size="xs" onClick={() => void sessionsQuery.refetch()}>
                      Retry
                    </Button>
                  }
                >
                  {errorMessage(sessionsQuery.error)}
                </Callout>
              </div>
            ) : sessions.length === 0 ? (
              <div className="px-3 py-4 text-[12.5px] text-muted-foreground">
                No sessions indexed for this project.
              </div>
            ) : (
              <div className="divide-y divide-border/60">
                {sessions.map((session) => (
                  <RecentSessionRow key={session.id} session={session} projectPath={project.path} />
                ))}
              </div>
            )}
          </div>
        </section>

        <section className="space-y-1.5">
          <SectionHeading
            title="Context files"
            count={contextQuery.data ? contextFiles.length : undefined}
            actions={
              contextFiles.length > 0 ? (
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() => setRoute("context")}
                  title="Open Context Files"
                >
                  Open Context Files
                </Button>
              ) : undefined
            }
          />
          <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
            {contextQuery.isLoading ? (
              <LoadingState label="Loading context files…" className="min-h-[84px]" />
            ) : contextQuery.isError ? (
              <div className="p-3">
                <Callout
                  tone="error"
                  title="Could not load context files"
                  action={
                    <Button variant="outline" size="xs" onClick={() => void contextQuery.refetch()}>
                      Retry
                    </Button>
                  }
                >
                  {errorMessage(contextQuery.error)}
                </Callout>
              </div>
            ) : contextFiles.length === 0 ? (
              <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-3">
                <span className="text-[12.5px] text-muted-foreground">
                  No context files found for this project.
                </span>
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() => setRoute("context")}
                  title="Open Context Files"
                >
                  Open Context Files
                </Button>
              </div>
            ) : (
              <div className="divide-y divide-border/60">
                {contextFiles.map((file) => (
                  <ContextFileRow key={file.path} file={file} />
                ))}
              </div>
            )}
          </div>
        </section>
      </div>
    </ScrollArea>
  );
}
