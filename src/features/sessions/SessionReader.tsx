import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  ChevronDown,
  ChevronUp,
  Copy,
  CornerDownRight,
  CornerUpLeft,
  FileCode2,
  FolderOpen,
  Loader2,
  MessagesSquare,
  MoreHorizontal,
  PanelRight,
  Play,
} from "lucide-react";
import { toast } from "sonner";
import { AgentLogo } from "@/components/app/AgentLogo";
import {
  BadgePill,
  Callout,
  EmptyState,
  Kbd,
  LoadingState,
  PathChip,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { api } from "@/lib/api";
import {
  absoluteDateTime,
  dateRangeLabel,
  plural,
  resumeCommand,
  sessionMetaLabel,
} from "@/lib/format";
import { useSessionBundle } from "@/lib/queries";
import type {
  Message,
  ReaderFilter,
  SessionBundle,
  SessionSummary,
  SourceIssue,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { IconTip } from "./IconTip";
import { OutlinePanel } from "./OutlinePanel";
import { TranscriptTurn } from "./TranscriptTurn";
import { buildTurns } from "./TurnBuilder";
import { buildSessionMarkdown, copyText, errorMessage, prefersReducedMotion } from "./sessionUtils";

const PAGE_SIZE = 40;
const ISSUE_PREVIEW_LIMIT = 3;

export function SessionReader({ orderedIds }: { orderedIds: string[] }) {
  const selectedSessionId = useAppStore((s) => s.selectedSessionId);
  const bundleQuery = useSessionBundle(selectedSessionId);

  if (!selectedSessionId) {
    return (
      <div className="flex h-full min-h-0 flex-col bg-background">
        <EmptyState
          icon={MessagesSquare}
          title="Select a session"
          message="Choose a session from the list to read its transcript."
          action={
            <div className="flex flex-wrap items-center justify-center gap-x-4 gap-y-1.5 text-[11.5px] text-muted-foreground">
              <span className="inline-flex items-center gap-1.5">
                <Kbd>↑</Kbd>
                <Kbd>↓</Kbd>
                <span>Move</span>
              </span>
              <span className="inline-flex items-center gap-1.5">
                <Kbd>↩</Kbd>
                <span>Open</span>
              </span>
              <span className="inline-flex items-center gap-1.5">
                <Kbd>⌘F</Kbd>
                <span>Search</span>
              </span>
            </div>
          }
        />
      </div>
    );
  }

  const bundle =
    bundleQuery.data && bundleQuery.data.session.id === selectedSessionId ? bundleQuery.data : undefined;

  if (bundleQuery.isError && !bundle) {
    return (
      <div className="flex h-full min-h-0 items-center justify-center bg-background p-6">
        <div className="w-full max-w-[520px]">
          <Callout
            tone="error"
            title="Session could not be loaded"
            action={
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => void bundleQuery.refetch()}
              >
                Retry
              </Button>
            }
          >
            <span className="break-words">{errorMessage(bundleQuery.error)}</span>
          </Callout>
        </div>
      </div>
    );
  }

  if (!bundle) {
    return (
      <div className="flex h-full min-h-0 flex-col bg-background">
        <LoadingState label="Loading session…" />
      </div>
    );
  }

  return <ReaderPane key={bundle.session.id} bundle={bundle} orderedIds={orderedIds} />;
}

function mergeIssues(previous: SourceIssue[], next: SourceIssue[]): SourceIssue[] {
  const seen = new Set(previous.map((issue) => issue.id));
  const merged = [...previous];
  for (const issue of next) {
    if (!seen.has(issue.id)) {
      seen.add(issue.id);
      merged.push(issue);
    }
  }
  return merged;
}

function renderEmptyNotice(filter: ReaderFilter, hasMessages: boolean): string {
  if (filter === "chat") return "No messages in the loaded transcript";
  if (filter === "changes") return "No tool changes in the loaded messages";
  return hasMessages ? "No messages to display" : "This session has no transcript messages.";
}

function ReaderPane({ bundle, orderedIds }: { bundle: SessionBundle; orderedIds: string[] }) {
  const { session, parent, children, copiedToOpenCode } = bundle;
  const selectSession = useAppStore((s) => s.selectSession);

  const [messages, setMessages] = useState<Message[]>([]);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [issues, setIssues] = useState<SourceIssue[]>([]);
  const [isLoadingPage, setIsLoadingPage] = useState(true);
  const [pageError, setPageError] = useState<string | null>(null);
  const [filter, setFilter] = useState<ReaderFilter>("all");
  const [outlineOpen, setOutlineOpen] = useState(false);
  const [activeOutlineId, setActiveOutlineId] = useState<string | null>(null);
  const [resuming, setResuming] = useState(false);
  const requestSeq = useRef(0);

  const loadPage = useCallback(
    async (offset: number, replace: boolean) => {
      const seq = ++requestSeq.current;
      setPageError(null);
      setIsLoadingPage(true);
      try {
        const page = await api.readSessionPage(session.id, offset, PAGE_SIZE);
        if (seq !== requestSeq.current) return;
        if (replace) {
          setMessages(page.messages);
          setIssues(page.issues);
        } else {
          setMessages((previous) => [...previous, ...page.messages]);
          setIssues((previous) => mergeIssues(previous, page.issues));
        }
        setNextOffset(page.nextOffset);
      } catch (error) {
        if (seq !== requestSeq.current) return;
        setPageError(errorMessage(error));
      } finally {
        if (seq === requestSeq.current) setIsLoadingPage(false);
      }
    },
    [session.id],
  );

  useEffect(() => {
    setMessages([]);
    setNextOffset(null);
    setIssues([]);
    setActiveOutlineId(null);
    void loadPage(0, true);
    return () => {
      requestSeq.current += 1;
    };
  }, [loadPage]);

  const loadMore = useCallback(() => {
    if (nextOffset === null || isLoadingPage) return;
    void loadPage(nextOffset, false);
  }, [isLoadingPage, loadPage, nextOffset]);

  const turns = useMemo(() => buildTurns(messages, filter), [messages, filter]);

  const resumeCmd = useMemo(
    () => resumeCommand(session.agent, session.originalId),
    [session.agent, session.originalId],
  );

  const currentIndex = orderedIds.indexOf(session.id);
  const prevId = currentIndex > 0 ? orderedIds[currentIndex - 1] : null;
  const nextId = currentIndex >= 0 && currentIndex < orderedIds.length - 1 ? orderedIds[currentIndex + 1] : null;

  const handleResume = async () => {
    if (!resumeCmd || resuming) return;
    setResuming(true);
    try {
      await api.resumeSession(session.agent, session.originalId, session.projectPath);
    } catch (error) {
      toast.error("Could not resume session", { description: errorMessage(error) });
    } finally {
      setResuming(false);
    }
  };

  const handleCopyResume = () => {
    if (resumeCmd) void copyText(resumeCmd, "Resume command copied");
  };

  const handleCopyMarkdown = () => {
    void copyText(buildSessionMarkdown(session, messages), "Transcript copied as Markdown");
  };

  const handleReveal = () => {
    const sourcePath = session.sourcePath;
    if (!sourcePath) return;
    void api.revealPath(sourcePath).catch((error) => {
      toast.error("Could not reveal in Finder", { description: errorMessage(error) });
    });
  };

  const handleFilterChange = (value: string) => {
    if (value === "all" || value === "chat" || value === "changes") {
      setFilter(value);
      setActiveOutlineId(null);
    }
  };

  const handleOutlineSelect = (turnId: string) => {
    setActiveOutlineId(turnId);
    const element = document.getElementById(`turn-${turnId}`);
    if (!element) return;
    element.scrollIntoView({
      block: "start",
      behavior: prefersReducedMotion() ? "auto" : "smooth",
    });
  };

  const rangeLabel = dateRangeLabel(session.createdAt, session.updatedAt);
  const rangeTitle = [absoluteDateTime(session.createdAt), absoluteDateTime(session.updatedAt)]
    .filter((value) => value !== "—")
    .join(" → ");

  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col bg-background">
      <header className="shrink-0 border-b border-border/70 bg-background">
        <div className="flex flex-col gap-2 px-5 pb-2.5 pt-3">
          <div className="flex min-w-0 items-start gap-2">
            <AgentLogo agent={session.agent} size={18} className="mt-0.5 size-[18px] shrink-0" />
            <h1
              className="line-clamp-2 min-w-0 flex-1 selectable break-words text-[15.5px] font-semibold leading-snug tracking-[-0.01em] text-foreground"
              title={session.title}
            >
              {session.title}
            </h1>
            <div className="flex shrink-0 items-center gap-1">
              <IconTip label="Previous session">
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  className="size-7 text-muted-foreground hover:text-foreground"
                  aria-label="Previous session"
                  disabled={!prevId}
                  onClick={() => {
                    if (prevId) selectSession(prevId);
                  }}
                >
                  <ChevronUp className="size-4" />
                </Button>
              </IconTip>
              <IconTip label="Next session">
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  className="size-7 text-muted-foreground hover:text-foreground"
                  aria-label="Next session"
                  disabled={!nextId}
                  onClick={() => {
                    if (nextId) selectSession(nextId);
                  }}
                >
                  <ChevronDown className="size-4" />
                </Button>
              </IconTip>
              {resumeCmd ? (
                <Button
                  type="button"
                  size="sm"
                  className="ml-1 h-7 gap-1.5 px-2.5 text-[12px]"
                  disabled={resuming}
                  onClick={() => void handleResume()}
                >
                  {resuming ? <Loader2 className="size-3 animate-spin" /> : <Play className="size-3 fill-current" />}
                  Resume
                </Button>
              ) : null}
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    className="size-7 text-muted-foreground hover:text-foreground"
                    aria-label="More actions"
                  >
                    <MoreHorizontal className="size-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-[200px]">
                  <DropdownMenuItem
                    disabled={!resumeCmd}
                    onSelect={handleCopyResume}
                    className="text-[12.5px]"
                  >
                    <Copy className="size-3.5" />
                    Copy resume command
                  </DropdownMenuItem>
                  <DropdownMenuItem onSelect={handleCopyMarkdown} className="text-[12.5px]">
                    <FileCode2 className="size-3.5" />
                    Copy Markdown
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    disabled={!session.sourcePath}
                    onSelect={handleReveal}
                    className="text-[12.5px]"
                  >
                    <FolderOpen className="size-3.5" />
                    Reveal in Finder
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[11.5px] text-muted-foreground">
            <PathChip path={session.projectPath} className="max-w-[220px]" />
            {rangeLabel ? (
              <span className="min-w-0 truncate" title={rangeTitle}>
                {rangeLabel}
              </span>
            ) : null}
            <span className="whitespace-nowrap">{sessionMetaLabel(session)}</span>
            {session.model ? (
              <BadgePill tone="neutral" title={`Model: ${session.model}`} className="max-w-[180px]">
                <span className="truncate font-mono">{session.model}</span>
              </BadgePill>
            ) : null}
            {session.isSubagent ? (
              <BadgePill
                tone="info"
                title={session.subagentType ? `Subagent type: ${session.subagentType}` : "Subagent session"}
              >
                Subagent
              </BadgePill>
            ) : null}
            {copiedToOpenCode ? (
              <BadgePill tone="success" title="A copy of this session exists in OpenCode">
                In OpenCode
              </BadgePill>
            ) : null}
            <div className="ml-auto flex shrink-0 items-center gap-1.5">
              <ToggleGroup
                type="single"
                value={filter}
                onValueChange={handleFilterChange}
                variant="outline"
                size="sm"
                aria-label="Transcript filter"
                className="h-7 shrink-0 rounded-md"
              >
                <ToggleGroupItem
                  value="all"
                  className="h-7 px-2 text-[11.5px] data-[state=on]:border-primary/35"
                >
                  All
                </ToggleGroupItem>
                <ToggleGroupItem
                  value="chat"
                  className="h-7 px-2 text-[11.5px] data-[state=on]:border-primary/35"
                >
                  Chat
                </ToggleGroupItem>
                <ToggleGroupItem
                  value="changes"
                  className="h-7 px-2 text-[11.5px] data-[state=on]:border-primary/35"
                >
                  Changes
                </ToggleGroupItem>
              </ToggleGroup>
              <IconTip label={outlineOpen ? "Hide outline" : "Show outline"}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon-sm"
                  aria-label={outlineOpen ? "Hide outline" : "Show outline"}
                  aria-pressed={outlineOpen}
                  onClick={() => setOutlineOpen((value) => !value)}
                  className={cn(
                    "size-7 shadow-none",
                    outlineOpen &&
                      "border-primary/40 bg-accent text-accent-foreground hover:bg-accent/80 hover:text-accent-foreground",
                  )}
                >
                  <PanelRight className="size-3.5" />
                </Button>
              </IconTip>
            </div>
          </div>
        </div>
      </header>

      <div className="flex min-h-0 flex-1">
        <section className="flex min-h-0 min-w-0 flex-1 flex-col bg-background">
          <div className="min-h-0 flex-1 overflow-y-auto">
            <div className="mx-auto flex w-full max-w-[760px] flex-col gap-5 px-6 py-5 selectable">
              {parent || children.length > 0 ? (
                <ReaderRelations parent={parent} children={children} onSelect={selectSession} />
              ) : null}
              {issues.length > 0 ? <IssuesCallout issues={issues} /> : null}

              {isLoadingPage && messages.length === 0 ? (
                <LoadingState label="Loading transcript…" className="py-12" />
              ) : pageError && messages.length === 0 ? (
                <Callout
                  tone="error"
                  title="Transcript could not be loaded"
                  action={
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      onClick={() => void loadPage(0, true)}
                    >
                      Retry
                    </Button>
                  }
                >
                  <span className="break-words">{pageError}</span>
                </Callout>
              ) : (
                <>
                  {turns.length === 0 ? (
                    <div className="py-10 text-center text-[12.5px] text-muted-foreground">
                      {renderEmptyNotice(filter, messages.length > 0)}
                    </div>
                  ) : (
                    <div className="flex flex-col gap-6">
                      {turns.map((turn) => (
                        <TranscriptTurn key={turn.id} turn={turn} agent={session.agent} />
                      ))}
                    </div>
                  )}

                  {pageError ? (
                    <Callout
                      tone="error"
                      title="Could not load more messages"
                      action={
                        <Button
                          type="button"
                          variant="outline"
                          size="xs"
                          onClick={loadMore}
                          disabled={isLoadingPage}
                        >
                          Retry
                        </Button>
                      }
                    >
                      <span className="break-words">{pageError}</span>
                    </Callout>
                  ) : null}

                  {nextOffset !== null ? (
                    <div className="flex justify-center pt-1">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="h-7 px-2.5 text-[12px]"
                        onClick={loadMore}
                        disabled={isLoadingPage}
                      >
                        {isLoadingPage ? (
                          <Loader2 className="size-3 animate-spin" />
                        ) : (
                          <ChevronDown className="size-3.5" />
                        )}
                        Load {PAGE_SIZE} more messages
                      </Button>
                    </div>
                  ) : !isLoadingPage && messages.length > 0 ? (
                    <div className="pt-1 text-center text-[11.5px] text-muted-foreground">
                      End of transcript · {plural(messages.length, "message")}
                    </div>
                  ) : null}
                </>
              )}
            </div>
          </div>
        </section>

        {outlineOpen ? (
          <OutlinePanel
            turns={turns}
            agent={session.agent}
            activeTurnId={activeOutlineId}
            onSelect={handleOutlineSelect}
          />
        ) : null}
      </div>
    </div>
  );
}

function ReaderRelations({
  parent,
  children,
  onSelect,
}: {
  parent: SessionSummary | null;
  children: SessionSummary[];
  onSelect: (sessionId: string) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {parent ? (
        <RelationChip
          icon={<CornerUpLeft className="size-3 shrink-0" />}
          label={`Parent: ${parent.title}`}
          title={`Parent session: ${parent.title}`}
          onClick={() => onSelect(parent.id)}
        />
      ) : null}
      {children.map((child) => (
        <RelationChip
          key={child.id}
          icon={<CornerDownRight className="size-3 shrink-0" />}
          label={`Subagent: ${child.title}`}
          title={`Subagent session: ${child.title}${child.subagentType ? ` (${child.subagentType})` : ""}`}
          onClick={() => onSelect(child.id)}
        />
      ))}
    </div>
  );
}

function RelationChip({
  icon,
  label,
  title,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  title: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      className="inline-flex h-6 max-w-[280px] items-center gap-1.5 rounded-md border border-border/80 bg-card px-2 text-[11.5px] text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
    >
      <span className="shrink-0 text-muted-foreground">{icon}</span>
      <span className="truncate">{label}</span>
    </button>
  );
}

function IssuesCallout({ issues }: { issues: SourceIssue[] }) {
  const [showAll, setShowAll] = useState(false);
  const previews = issues
    .map((issue) => issue.rawPreview ?? issue.detail)
    .filter((line): line is string => Boolean(line && line.trim().length > 0));
  const shown = showAll ? previews : previews.slice(0, ISSUE_PREVIEW_LIMIT);

  return (
    <Callout tone="warning" title={`${plural(issues.length, "source issue")} while reading`}>
      <div className="space-y-1.5">
        <div>Some records could not be parsed and were skipped.</div>
        {shown.length > 0 ? (
          <pre className="selectable overflow-x-auto whitespace-pre-wrap break-words rounded-md border border-amber-600/20 bg-background/60 p-2 font-mono text-[11px] leading-relaxed text-foreground/80">
            {shown.join("\n")}
          </pre>
        ) : null}
        {previews.length > ISSUE_PREVIEW_LIMIT ? (
          <button
            type="button"
            onClick={() => setShowAll((value) => !value)}
            className="rounded-sm text-[11.5px] font-medium text-primary outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {showAll ? "Show fewer previews" : `Show all ${previews.length} previews`}
          </button>
        ) : null}
      </div>
    </Callout>
  );
}
