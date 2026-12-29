import { AlertTriangle, Link2 } from "lucide-react";
import { BadgePill } from "@/components/app/StateViews";
import { HarnessChip } from "@/features/catalog/HarnessMatrix";
import { shortHash } from "@/features/catalog/catalog-utils";
import { abbreviatePath } from "@/lib/format";
import { HARNESS_LABEL, type SkillSourceView } from "@/lib/types";
import { cn } from "@/lib/utils";

export function SkillStatusBadge({ hasConflict }: { hasConflict: boolean }) {
  if (hasConflict) {
    return (
      <BadgePill tone="warning" className="gap-1">
        <AlertTriangle className="size-2.5" />
        Conflict
      </BadgePill>
    );
  }
  return <BadgePill tone="success">Ready</BadgePill>;
}

export function SkillSourceList({
  sources,
  className,
  fullPaths = false,
}: {
  sources: SkillSourceView[];
  className?: string;
  fullPaths?: boolean;
}) {
  const distinctHashes = new Set(
    sources.map((source) => source.contentHash).filter((hash): hash is string => Boolean(hash)),
  );
  const hasDifferentHashes = distinctHashes.size > 1;

  return (
    <ul className={cn("space-y-1.5", className)}>
      {sources.map((source, index) => (
        <li
          key={`${source.harness}:${source.path}:${index}`}
          className="rounded-md border border-border/65 bg-card/75 px-2 py-1.5"
        >
          <div className="flex items-center gap-1.5">
            <HarnessChip harness={source.harness} short className="h-[18px] px-1 text-[10px]" />
            <span
              className={cn(
                "min-w-0 flex-1 font-mono text-[11px] text-foreground/90 selectable",
                fullPaths ? "break-all" : "truncate",
              )}
              title={source.path}
            >
              {fullPaths ? source.path : abbreviatePath(source.path)}
            </span>
            {source.isSymlink ? (
              <BadgePill
                tone="info"
                className="h-[18px] shrink-0 gap-0.5 px-1 text-[9.5px]"
                title={source.resolvedPath ? `Symlink to ${source.resolvedPath}` : "Symlink"}
              >
                <Link2 className="size-2.5" />
                Symlink
              </BadgePill>
            ) : null}
          </div>
          {source.isSymlink ? (
            <div
              className={cn(
                "mt-0.5 pl-1 font-mono text-[10.5px] text-muted-foreground",
                fullPaths ? "break-all" : "truncate",
              )}
              title={source.resolvedPath ?? undefined}
            >
              → {source.resolvedPath ? (fullPaths ? source.resolvedPath : abbreviatePath(source.resolvedPath)) : "Unresolved target"}
            </div>
          ) : null}
          <div className="mt-1 flex flex-wrap items-center gap-1.5">
            {source.contentHash ? (
              <span
                title={`Content hash ${source.contentHash}`}
                className={cn(
                  "inline-flex h-[18px] items-center rounded border px-1 font-mono text-[10px] font-medium",
                  hasDifferentHashes
                    ? "border-amber-600/25 bg-amber-500/10 text-amber-800 dark:text-amber-300"
                    : "border-border/70 bg-muted/50 text-muted-foreground",
                )}
              >
                {shortHash(source.contentHash)}
              </span>
            ) : (
              <span className="font-mono text-[10px] text-muted-foreground">No hash</span>
            )}
            <BadgePill tone={source.valid ? "success" : "error"} className="h-[18px] px-1 text-[9.5px]">
              {source.valid ? "Valid" : "Invalid"}
            </BadgePill>
            <span className="text-[10.5px] text-muted-foreground">{HARNESS_LABEL[source.harness]}</span>
          </div>
        </li>
      ))}
    </ul>
  );
}
