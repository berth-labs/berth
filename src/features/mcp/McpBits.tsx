import { Folder, Globe } from "lucide-react";
import { BadgePill } from "@/components/app/StateViews";
import { basename } from "@/lib/format";
import type { McpScope } from "@/lib/types";
import { cn } from "@/lib/utils";

type ScopeLike = Pick<McpScope, "scope" | "projectPath">;

export function TransportBadge({ transport, className }: { transport: string; className?: string }) {
  const lower = transport.toLowerCase();
  const tone = lower === "http" || lower === "sse" || lower === "streamable-http" ? "info" : "neutral";
  return (
    <BadgePill tone={tone} className={className}>
      {transport}
    </BadgePill>
  );
}

export function ScopeBadge({
  scope,
  label,
  title,
  className,
}: {
  scope: ScopeLike;
  label?: string;
  title?: string;
  className?: string;
}) {
  const isGlobal = scope.scope === "global";
  const text = label ?? (isGlobal ? "Global" : `Project · ${basename(scope.projectPath ?? "") || "project"}`);
  const defaultTitle = isGlobal ? "Global configuration" : (scope.projectPath ?? "Project configuration");
  return (
    <span
      title={title ?? defaultTitle}
      className={cn(
        "inline-flex h-5 max-w-full shrink-0 items-center gap-1 rounded border border-border/70 bg-card px-1.5 text-[10.5px] font-medium leading-none text-muted-foreground",
        className,
      )}
    >
      {isGlobal ? (
        <Globe className="size-2.5 shrink-0" aria-hidden />
      ) : (
        <Folder className="size-2.5 shrink-0" aria-hidden />
      )}
      <span className="truncate">{text}</span>
    </span>
  );
}
