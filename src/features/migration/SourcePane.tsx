import { CornerDownRight, Folder, Inbox, Info, RefreshCw, Search, X } from "lucide-react";
import { BadgePill, Callout, EmptyState, InlineSpinner, LoadingState } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { sessionMetaLabel } from "@/lib/format";
import {
  AGENT_LABEL,
  type AgentKind,
  type SessionGroup,
  type SessionGroupNode,
  type SessionSummary,
} from "@/lib/types";
import { cn } from "@/lib/utils";

export interface SourcePaneProps {
  sourceAgent: AgentKind;
  targetAgent: AgentKind;
  groups: SessionGroup[];
  visibleGroups: SessionGroup[];
  searchText: string;
  onSearchTextChange: (text: string) => void;
  selectedIds: Set<string>;
  copiesAtDestination: string[];
  loading: boolean;
  error: string | null;
  refreshing: boolean;
  disabled: boolean;
  onRetry: () => void;
  onRefresh: () => void;
  onToggle: (id: string) => void;
  onSelectGroup: (group: SessionGroup, on: boolean) => void;
  onClear: () => void;
}

export function SourcePane({
  sourceAgent,
  targetAgent,
  groups,
  visibleGroups,
  searchText,
  onSearchTextChange,
  selectedIds,
  copiesAtDestination,
  loading,
  error,
  refreshing,
  disabled,
  onRetry,
  onRefresh,
  onToggle,
  onSelectGroup,
  onClear,
}: SourcePaneProps) {
  const sourceName = AGENT_LABEL[sourceAgent];
  const selectedCount = selectedIds.size;
  const copiedSet = new Set(copiesAtDestination);

  return (
    <div className="flex h-full min-h-0 flex-col bg-card/40">
      <div className="flex shrink-0 items-center gap-2 px-3 pb-2 pt-2.5">
        <h2 className="text-[12.5px] font-semibold text-foreground">Select sessions</h2>
        <span
          className={cn(
            "ml-auto font-mono text-[11px] tabular-nums text-muted-foreground",
            selectedCount === 0 && "text-muted-foreground/70",
          )}
        >
          {selectedCount} selected
        </span>
        <button
          type="button"
          onClick={onClear}
          disabled={selectedCount === 0 || disabled}
          title={selectedCount === 0 ? "No sessions are selected." : "Clear the selection."}
          aria-label="Clear selection"
          className="rounded px-1 py-0.5 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
        >
          Clear
        </button>
      </div>

      <div className="shrink-0 px-3 pb-2">
        <div className="relative">
          <Search
            className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            value={searchText}
            onChange={(event) => onSearchTextChange(event.target.value)}
            placeholder="Filter sessions"
            aria-label="Filter sessions"
            disabled={disabled}
            className="h-8 bg-background px-7 text-[12px] shadow-none md:text-[12px]"
          />
          {searchText && (
            <button
              type="button"
              onClick={() => onSearchTextChange("")}
              disabled={disabled}
              aria-label="Clear search"
              title="Clear search"
              className="absolute right-1.5 top-1/2 flex size-5 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
            >
              <X className="size-3" aria-hidden />
            </button>
          )}
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        {loading ? (
          <LoadingState label="Loading sessions…" className="h-full" />
        ) : error ? (
          <div className="p-3">
            <Callout
              tone="error"
              title="Sessions could not be loaded"
              action={
                <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                  Retry
                </Button>
              }
            >
              <span className="selectable break-words">{error}</span>
            </Callout>
          </div>
        ) : groups.length === 0 ? (
          <EmptyState
            icon={Inbox}
            title={`No ${sourceName} sessions`}
            message={`Refresh after ${sourceName} has written a session, or scan again for new files.`}
            action={
              <Button type="button" variant="outline" size="sm" onClick={onRefresh} disabled={refreshing}>
                {refreshing ? <InlineSpinner className="size-3.5" /> : <RefreshCw className="size-3.5" aria-hidden />}
                Refresh
              </Button>
            }
          />
        ) : visibleGroups.length === 0 ? (
          <EmptyState
            icon={Search}
            title="No matching sessions"
            message={`No session titles or projects match “${searchText.trim()}”.`}
            action={
              <Button type="button" variant="ghost" size="sm" onClick={() => onSearchTextChange("")}>
                Clear search
              </Button>
            }
          />
        ) : (
          <div className="space-y-1 px-2 pb-3">
            {visibleGroups.map((group) => (
              <ProjectGroupSection
                key={group.id}
                group={group}
                selectedIds={selectedIds}
                copiedSet={copiedSet}
                targetAgent={targetAgent}
                disabled={disabled}
                onToggle={onToggle}
                onSelectGroup={onSelectGroup}
              />
            ))}
          </div>
        )}
      </div>

      <div className="flex shrink-0 items-start gap-1.5 border-t border-border/70 px-3 py-2 text-[11px] leading-snug text-muted-foreground">
        <Info className="mt-px size-3 shrink-0" aria-hidden />
        <span>Subagents move with their parent. Selecting a subagent alone also brings its parent.</span>
      </div>
    </div>
  );
}

function ProjectGroupSection({
  group,
  selectedIds,
  copiedSet,
  targetAgent,
  disabled,
  onToggle,
  onSelectGroup,
}: {
  group: SessionGroup;
  selectedIds: Set<string>;
  copiedSet: Set<string>;
  targetAgent: AgentKind;
  disabled: boolean;
  onToggle: (id: string) => void;
  onSelectGroup: (group: SessionGroup, on: boolean) => void;
}) {
  return (
    <section>
      <div className="flex items-center gap-1.5 px-1.5 pb-1 pt-2">
        <Folder className="size-3 shrink-0 text-muted-foreground/70" aria-hidden />
        <span
          className="min-w-0 truncate text-[11.5px] font-semibold text-foreground/85"
          title={group.path || group.name}
        >
          {group.name}
        </span>
        <span
          className="shrink-0 font-mono text-[10.5px] tabular-nums text-muted-foreground"
          aria-label={`${group.sessionCount} ${group.sessionCount === 1 ? "session" : "sessions"}`}
        >
          {group.sessionCount}
        </span>
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            disabled={disabled}
            onClick={() => onSelectGroup(group, true)}
            title={`Select all sessions in ${group.name}.`}
            aria-label={`Select all sessions in ${group.name}`}
            className="rounded px-1 py-0.5 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
          >
            All
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={() => onSelectGroup(group, false)}
            title={`Deselect all sessions in ${group.name}.`}
            aria-label={`Deselect all sessions in ${group.name}`}
            className="rounded px-1 py-0.5 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
          >
            None
          </button>
        </div>
      </div>
      <div className="space-y-px">
        {group.nodes.map((node) => (
          <SessionNodeRows
            key={node.session.id}
            node={node}
            selectedIds={selectedIds}
            copiedSet={copiedSet}
            targetAgent={targetAgent}
            disabled={disabled}
            onToggle={onToggle}
          />
        ))}
      </div>
    </section>
  );
}

function SessionNodeRows({
  node,
  selectedIds,
  copiedSet,
  targetAgent,
  disabled,
  onToggle,
}: {
  node: SessionGroupNode;
  selectedIds: Set<string>;
  copiedSet: Set<string>;
  targetAgent: AgentKind;
  disabled: boolean;
  onToggle: (id: string) => void;
}) {
  return (
    <>
      <SessionSelectRow
        session={node.session}
        isSelected={selectedIds.has(node.session.id)}
        isCopied={copiedSet.has(node.session.originalId)}
        targetAgent={targetAgent}
        indent={false}
        disabled={disabled}
        onToggle={() => onToggle(node.session.id)}
      />
      {node.children.map((child) => (
        <SessionSelectRow
          key={child.id}
          session={child}
          isSelected={selectedIds.has(child.id)}
          isCopied={copiedSet.has(child.originalId)}
          targetAgent={targetAgent}
          indent
          disabled={disabled}
          onToggle={() => onToggle(child.id)}
        />
      ))}
    </>
  );
}

function SessionSelectRow({
  session,
  isSelected,
  isCopied,
  targetAgent,
  indent,
  disabled,
  onToggle,
}: {
  session: SessionSummary;
  isSelected: boolean;
  isCopied: boolean;
  targetAgent: AgentKind;
  indent: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  const targetName = AGENT_LABEL[targetAgent];
  return (
    <div
      title={session.title}
      onClick={(event) => {
        if (disabled) return;
        if ((event.target as HTMLElement).closest('[data-slot="checkbox"]')) return;
        onToggle();
      }}
      className={cn(
        "flex items-start gap-2 rounded-md px-2 py-1.5 transition-colors",
        indent && "pl-6",
        isSelected ? "bg-accent/60 hover:bg-accent/70" : "hover:bg-muted/60",
        disabled ? "cursor-default opacity-60 hover:bg-transparent" : "cursor-pointer",
      )}
    >
      <Checkbox
        checked={isSelected}
        disabled={disabled}
        onCheckedChange={() => onToggle()}
        aria-label={`${isSelected ? "Deselect" : "Select"} ${session.title}`}
        className="mt-0.5 size-3.5 [&_svg]:size-3"
      />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1">
          {session.isSubagent && (
            <CornerDownRight className="size-2.5 shrink-0 text-muted-foreground" aria-hidden />
          )}
          <span className="truncate text-[12.5px] leading-snug text-foreground">{session.title}</span>
        </div>
        <div className="mt-0.5 truncate text-[10.5px] tabular-nums text-muted-foreground">
          {sessionMetaLabel(session)}
        </div>
      </div>
      {isCopied && (
        <BadgePill tone="success" title={`Already in ${targetName}`} className="mt-0.5">
          in {targetName}
        </BadgePill>
      )}
    </div>
  );
}
