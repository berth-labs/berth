import { AlertTriangle, ArrowRight, CheckCircle2, ChevronRight, Info, XCircle } from "lucide-react";
import type { ReactNode } from "react";
import { BadgePill } from "@/components/app/StateViews";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import type { MigrationValidationResult, SessionMapping } from "@/lib/types";
import { cn } from "@/lib/utils";
import {
  mappingStatusLabel,
  mappingStatusTone,
  validationSeverityLabel,
  validationSeverityTone,
} from "./migration-utils";

export function ValidationList({
  results,
  emptyMessage = "No validation checks were recorded.",
  className,
}: {
  results: MigrationValidationResult[];
  emptyMessage?: string;
  className?: string;
}) {
  if (results.length === 0) {
    return <div className={cn("px-3.5 py-3 text-[12px] text-muted-foreground", className)}>{emptyMessage}</div>;
  }
  return (
    <div role="list" className={cn("divide-y divide-border/70", className)}>
      {results.map((result) => {
        const Icon = result.passed
          ? CheckCircle2
          : result.severity === "error"
            ? XCircle
            : result.severity === "warning"
              ? AlertTriangle
              : Info;
        const iconClass = result.passed
          ? "text-emerald-600 dark:text-emerald-400"
          : result.severity === "error"
            ? "text-red-600 dark:text-red-400"
            : result.severity === "warning"
              ? "text-amber-600 dark:text-amber-400"
              : "text-sky-600 dark:text-sky-400";
        return (
          <div key={result.id} role="listitem" className="flex items-start gap-2.5 px-3.5 py-2.5">
            <Icon className={cn("mt-0.5 size-3.5 shrink-0", iconClass)} aria-hidden />
            <div className="min-w-0 flex-1 space-y-0.5">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-[12.5px] font-medium text-foreground">{result.check}</span>
                <BadgePill tone={validationSeverityTone(result.severity)}>
                  {validationSeverityLabel(result.severity)}
                </BadgePill>
                <span className="sr-only">{result.passed ? "Passed" : "Failed"}</span>
              </div>
              <div className="text-[12px] leading-relaxed break-words text-muted-foreground selectable">
                {result.detail}
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
}

export function MappingsCollapsible({
  mappings,
  framed = true,
  className,
}: {
  mappings: SessionMapping[];
  framed?: boolean;
  className?: string;
}) {
  const countLabel = `${mappings.length} ${mappings.length === 1 ? "mapping" : "mappings"}`;
  return (
    <Collapsible className={cn(framed && "rounded-lg border border-border/80 bg-card", className)}>
      <CollapsibleTrigger
        type="button"
        aria-label={`Mappings, ${countLabel}`}
        className="group flex w-full items-center gap-2 px-3.5 py-2.5 text-left"
      >
        <ChevronRight
          className="size-3.5 shrink-0 text-muted-foreground transition-transform group-data-[state=open]:rotate-90"
          aria-hidden
        />
        <span className="text-[12px] font-medium text-foreground">Mappings</span>
        <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">{mappings.length}</span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="border-t border-border/70">
          {mappings.length === 0 ? (
            <div className="px-3.5 py-2.5 text-[12px] text-muted-foreground">No mappings were recorded.</div>
          ) : (
            <div className="divide-y divide-border/70">
              {mappings.map((mapping) => (
                <div
                  key={mapping.id}
                  title={`${mapping.sourceSessionId} → ${mapping.targetSessionId ?? "none"}`}
                  className="flex items-center gap-2 px-3.5 py-2"
                >
                  <code className="min-w-0 flex-1 truncate font-mono text-[11px] text-foreground selectable">
                    {mapping.sourceSessionId}
                  </code>
                  <ArrowRight className="size-3 shrink-0 text-muted-foreground" aria-hidden />
                  <code
                    className={cn(
                      "min-w-0 flex-1 truncate font-mono text-[11px] selectable",
                      mapping.targetSessionId ? "text-foreground" : "text-muted-foreground",
                    )}
                  >
                    {mapping.targetSessionId ?? "—"}
                  </code>
                  <BadgePill tone={mappingStatusTone(mapping.status)} className="shrink-0">
                    {mappingStatusLabel(mapping.status)}
                  </BadgePill>
                </div>
              ))}
            </div>
          )}
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

export function InfoRow({
  label,
  children,
  className,
}: {
  label: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex items-baseline gap-2", className)}>
      <span className="w-[84px] shrink-0 text-[11px] text-muted-foreground">{label}</span>
      <div className="min-w-0 flex-1 text-[12px] text-foreground">{children}</div>
    </div>
  );
}
