import { FileQuestion, Info, ListTree, User, Wrench } from "lucide-react";
import { AgentLogo } from "@/components/app/AgentLogo";
import { plural, shortTime } from "@/lib/format";
import type { AgentKind } from "@/lib/types";
import { cn } from "@/lib/utils";
import type { Turn } from "./TurnBuilder";

function outlineRoleLabel(role: Turn["role"]): string {
  switch (role) {
    case "user":
      return "You";
    case "assistant":
      return "Assistant";
    case "system":
      return "System";
    case "tool":
      return "Tool";
    case "unknown":
      return "Record";
  }
}

function OutlineRoleIcon({ role, agent }: { role: Turn["role"]; agent: AgentKind }) {
  if (role === "assistant") return <AgentLogo agent={agent} size={13} />;
  if (role === "user") return <User className="size-3" />;
  if (role === "system") return <Info className="size-3" />;
  if (role === "tool") return <Wrench className="size-3" />;
  return <FileQuestion className="size-3" />;
}

function collapse(text: string): string {
  return text
    .replace(/```[\w-]*\s*/g, " ")
    .replace(/`/g, "")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/\s+/g, " ")
    .trim();
}

function outlineSnippet(turn: Turn): string {
  const firstText = turn.texts.find((text) => text.trim().length > 0);
  if (firstText) return collapse(firstText);
  const firstReasoning = turn.reasoning.find((text) => text.trim().length > 0);
  if (firstReasoning) return collapse(firstReasoning);
  if (turn.steps.length > 0) return turn.steps.map((step) => step.call.name).join(", ");
  if (turn.files.length > 0) return turn.files.map((file) => file.path).join(", ");
  if (turn.unknown.length > 0) return turn.unknown.join(", ");
  return "Metadata only";
}

/** Right-side inline outline listing the turns of the current transcript filter. */
export function OutlinePanel({
  turns,
  agent,
  activeTurnId,
  onSelect,
  className,
}: {
  turns: Turn[];
  agent: AgentKind;
  activeTurnId: string | null;
  onSelect: (turnId: string) => void;
  className?: string;
}) {
  return (
    <aside
      aria-label="Transcript outline"
      className={cn(
        "flex w-[236px] shrink-0 flex-col border-l border-border/70 bg-muted/20",
        className,
      )}
    >
      <div className="flex h-9 shrink-0 items-center gap-2 border-b border-border/60 px-2.5">
        <h2 className="text-[12px] font-semibold text-foreground">Outline</h2>
        {turns.length > 0 ? (
          <span className="ml-auto font-mono text-[10.5px] tabular-nums text-muted-foreground">
            {plural(turns.length, "turn")}
          </span>
        ) : null}
      </div>
      {turns.length === 0 ? (
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-1.5 px-4 py-6 text-center">
          <ListTree className="size-4 text-muted-foreground/70" />
          <div className="text-[12px] font-medium text-foreground">No turns to show</div>
          <p className="text-[11.5px] leading-relaxed text-muted-foreground">
            Turns for the current filter appear here.
          </p>
        </div>
      ) : (
        <div className="min-h-0 flex-1 space-y-0.5 overflow-y-auto p-1.5">
          {turns.map((turn) => {
            const active = activeTurnId === turn.id;
            return (
              <button
                key={turn.id}
                type="button"
                onClick={() => onSelect(turn.id)}
                aria-current={active ? "true" : undefined}
                className={cn(
                  "flex w-full flex-col gap-0.5 rounded-md border-l-2 border-transparent px-2 py-1.5 text-left outline-none transition-colors hover:bg-muted/60 focus-visible:ring-2 focus-visible:ring-ring/50",
                  active && "border-primary bg-accent/80",
                )}
              >
                <span className="flex items-center gap-1.5 text-[10.5px] text-muted-foreground">
                  <OutlineRoleIcon role={turn.role} agent={agent} />
                  <span className="font-medium">{outlineRoleLabel(turn.role)}</span>
                  {turn.timestamp ? (
                    <span className="ml-auto font-mono tabular-nums">{shortTime(turn.timestamp)}</span>
                  ) : null}
                </span>
                <span className="line-clamp-2 break-words text-[11.5px] leading-snug text-foreground/85">
                  {outlineSnippet(turn)}
                </span>
              </button>
            );
          })}
        </div>
      )}
    </aside>
  );
}
