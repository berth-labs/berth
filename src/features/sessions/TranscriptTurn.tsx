import { ChevronRight, FileText, Lightbulb } from "lucide-react";
import { AgentLogo } from "@/components/app/AgentLogo";
import { Callout } from "@/components/app/StateViews";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { abbreviatePath, absoluteDateTime, shortTime, truncateMiddle } from "@/lib/format";
import { AGENT_LABEL, type AgentKind, type FileReference, type MessageRole } from "@/lib/types";
import { MarkdownBody } from "./MarkdownBody";
import { MetadataPopover } from "./MetadataPopover";
import { ToolStepRow } from "./ToolStepRow";
import type { Turn } from "./TurnBuilder";

function roleTitle(role: MessageRole, agent: AgentKind): string {
  switch (role) {
    case "assistant":
      return AGENT_LABEL[agent];
    case "system":
      return `${AGENT_LABEL[agent]} · System`;
    case "tool":
      return `${AGENT_LABEL[agent]} · Tool`;
    case "unknown":
      return `${AGENT_LABEL[agent]} · Record`;
    case "user":
      return "You";
  }
}

function unknownKinds(turn: Turn): string {
  const seen = new Set<string>();
  const kinds: string[] = [];
  for (const kind of turn.unknown) {
    if (kind && !seen.has(kind)) {
      seen.add(kind);
      kinds.push(kind);
    }
  }
  return kinds.length > 0 ? kinds.join(", ") : "unknown";
}

function Timestamp({ iso }: { iso: string | null }) {
  if (!iso) return null;
  return (
    <span
      title={absoluteDateTime(iso)}
      className="shrink-0 font-mono text-[10.5px] tabular-nums text-muted-foreground"
    >
      {shortTime(iso)}
    </span>
  );
}

function ReasoningRow({ text }: { text: string }) {
  return (
    <Collapsible className="group/reasoning">
      <CollapsibleTrigger className="flex w-full items-center gap-1.5 rounded-md px-1 py-1 text-left text-[12px] text-muted-foreground outline-none transition-colors hover:bg-muted/40 hover:text-foreground/80 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/50">
        <ChevronRight className="size-3.5 shrink-0 transition-transform group-data-[state=open]/reasoning:rotate-90" />
        <Lightbulb className="size-3.5 shrink-0" />
        <span className="font-medium">Thinking</span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="selectable whitespace-pre-wrap break-words px-2 pb-1.5 pt-1 text-[12px] leading-relaxed text-muted-foreground">
          {text}
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

function FileChip({ file }: { file: FileReference }) {
  const display = truncateMiddle(abbreviatePath(file.path), 54);
  return (
    <span
      title={file.path}
      className="inline-flex h-6 max-w-full items-center gap-1.5 rounded-md border border-border/70 bg-muted/40 px-1.5 text-[11.5px] text-muted-foreground"
    >
      <FileText className="size-3 shrink-0" />
      <span className="truncate font-mono text-[11px] text-foreground/80">{display}</span>
      {file.kind ? <span className="shrink-0 text-[10.5px]">{file.kind}</span> : null}
    </span>
  );
}

function StepsBlock({ turn }: { turn: Turn }) {
  if (turn.steps.length === 0) return null;
  return (
    <div className="space-y-1.5 rounded-lg border border-border/60 bg-muted/25 p-1.5">
      {turn.steps.map((step) => (
        <ToolStepRow key={step.id} step={step} />
      ))}
    </div>
  );
}

function FilesBlock({ turn }: { turn: Turn }) {
  if (turn.files.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-1.5">
      {turn.files.map((file, index) => (
        <FileChip key={`${file.path}-${index}`} file={file} />
      ))}
    </div>
  );
}

function UnknownBlock({ turn }: { turn: Turn }) {
  if (turn.unknown.length === 0) return null;
  return <Callout tone="neutral" title={`Unsupported records: ${unknownKinds(turn)}`} />;
}

function UserTurn({ turn }: { turn: Turn }) {
  const text = turn.texts.join("\n\n");
  const hasExtras =
    turn.steps.length > 0 || turn.reasoning.length > 0 || turn.files.length > 0 || turn.unknown.length > 0;
  const hasMetadata = Object.keys(turn.metadata).length > 0;

  return (
    <div className="flex flex-col gap-2.5">
      {text ? (
        <div className="rounded-lg border border-border/75 bg-muted/50 p-3">
          <div className="mb-1.5 flex items-center gap-2 text-[11.5px] text-muted-foreground">
            <span className="font-medium text-foreground/80">You</span>
            <span className="ml-auto flex items-center gap-1.5">
              <Timestamp iso={turn.timestamp} />
              <MetadataPopover metadata={turn.metadata} />
            </span>
          </div>
          <MarkdownBody text={text} />
        </div>
      ) : !hasExtras && hasMetadata ? (
        <div className="flex items-center gap-2 text-[11.5px] text-muted-foreground">
          <span className="font-medium text-foreground/80">You</span>
          <span className="ml-auto flex items-center gap-1.5">
            <Timestamp iso={turn.timestamp} />
            <MetadataPopover metadata={turn.metadata} />
          </span>
        </div>
      ) : null}
      <StepsBlock turn={turn} />
      {turn.reasoning.map((reasoning, index) => (
        <ReasoningRow key={`reasoning-${index}`} text={reasoning} />
      ))}
      <FilesBlock turn={turn} />
      <UnknownBlock turn={turn} />
    </div>
  );
}

function AssistantLikeTurn({ turn, agent }: { turn: Turn; agent: AgentKind }) {
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex min-w-0 items-center gap-2">
        <AgentLogo agent={agent} size={16} />
        <span className="shrink-0 text-[12px] font-medium text-foreground/85">{roleTitle(turn.role, agent)}</span>
        {turn.model ? (
          <span className="min-w-0 truncate font-mono text-[10.5px] text-muted-foreground" title={turn.model}>
            {turn.model}
          </span>
        ) : null}
        <span className="ml-auto flex shrink-0 items-center gap-1.5">
          <Timestamp iso={turn.timestamp} />
          <MetadataPopover metadata={turn.metadata} />
        </span>
      </div>
      {turn.reasoning.map((reasoning, index) => (
        <ReasoningRow key={`reasoning-${index}`} text={reasoning} />
      ))}
      <StepsBlock turn={turn} />
      {turn.texts.map((text, index) => (
        <MarkdownBody key={`text-${index}`} text={text} />
      ))}
      <FilesBlock turn={turn} />
      <UnknownBlock turn={turn} />
    </div>
  );
}

/** Document-style turn for the transcript timeline. User turns use a subtle surface block. */
export function TranscriptTurn({ turn, agent }: { turn: Turn; agent: AgentKind }) {
  return (
    <article id={`turn-${turn.id}`} data-turn-id={turn.id} className="min-w-0 scroll-mt-5">
      {turn.role === "user" ? <UserTurn turn={turn} /> : <AssistantLikeTurn turn={turn} agent={agent} />}
    </article>
  );
}
