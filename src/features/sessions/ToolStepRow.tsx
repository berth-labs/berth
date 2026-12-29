import {
  CheckCircle2,
  ChevronRight,
  FilePenLine,
  FileText,
  Folder,
  Globe,
  Image as ImageIcon,
  ListChecks,
  Lock,
  Search,
  Terminal,
  Wrench,
  XCircle,
  type LucideIcon,
} from "lucide-react";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { CodeBlock } from "./CodeBlock";
import { formatJson } from "./sessionUtils";
import type { ToolStep } from "./TurnBuilder";

function toolIcon(name: string): LucideIcon {
  const lower = name.toLowerCase();
  if (["bash", "shell", "terminal", "command", "exec"].some((token) => lower.includes(token))) return Terminal;
  if (["write", "edit", "patch", "replace", "create"].some((token) => lower.includes(token))) return FilePenLine;
  if (["read", "file", "view"].some((token) => lower.includes(token))) return FileText;
  if (["grep", "search", "find", "glob"].some((token) => lower.includes(token))) return Search;
  if (["list", "dir", "ls"].some((token) => lower.includes(token))) return Folder;
  if (["web", "fetch", "http", "browser"].some((token) => lower.includes(token))) return Globe;
  if (["task", "agent", "todo", "plan"].some((token) => lower.includes(token))) return ListChecks;
  if (["image", "screenshot"].some((token) => lower.includes(token))) return ImageIcon;
  return Wrench;
}

function isEmptyObject(value: unknown): boolean {
  return typeof value === "object" && value !== null && !Array.isArray(value) && Object.keys(value as Record<string, unknown>).length === 0;
}

/** Collapsible read-only tool call / result row inside a turn. Collapsed by default. */
export function ToolStepRow({ step }: { step: ToolStep }) {
  const { call, result } = step;
  const showsInput = call.input !== undefined && !(call.name === "Tool result" && isEmptyObject(call.input));
  const inputText = formatJson(call.input);
  const Icon = toolIcon(call.name);

  return (
    <Collapsible className="group/step rounded-md border border-border/70 bg-card/80">
      <CollapsibleTrigger className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left outline-none transition-colors hover:bg-muted/45 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/50">
        <ChevronRight className="size-3.5 shrink-0 text-muted-foreground transition-transform group-data-[state=open]/step:rotate-90" />
        <Icon className="size-3.5 shrink-0 text-muted-foreground" />
        <span className="min-w-0 truncate text-[12.5px] font-medium text-foreground" title={call.name}>
          {call.name}
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-1">
          {result ? (
            result.isError ? (
              <span className="flex items-center gap-1 text-[11px] font-medium text-red-600 dark:text-red-400">
                <XCircle className="size-3.5" />
                Error
              </span>
            ) : (
              <span className="flex items-center gap-1 text-[11px] font-medium text-emerald-700 dark:text-emerald-400">
                <CheckCircle2 className="size-3.5" />
                Done
              </span>
            )
          ) : (
            <span className="text-[11px] text-muted-foreground">No result</span>
          )}
        </span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="space-y-2.5 border-t border-border/70 px-2 py-2.5">
          {showsInput ? (
            <div className="space-y-1">
              <div className="text-[11px] font-medium text-muted-foreground">Input</div>
              <CodeBlock text={inputText} language="json" />
            </div>
          ) : null}
          {result ? (
            <div className="space-y-1">
              <div className="text-[11px] font-medium text-muted-foreground">Result</div>
              {result.output ? (
                <CodeBlock text={result.output} wrap />
              ) : (
                <div className="rounded-md border border-border/70 bg-muted/35 px-2.5 py-2 text-[12px] text-muted-foreground">
                  No output
                </div>
              )}
            </div>
          ) : null}
          <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
            <Lock className="size-3 shrink-0" />
            <span>Historical record. Cannot be run from Berth.</span>
          </div>
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}
