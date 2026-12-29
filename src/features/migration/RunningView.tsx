import { AlertTriangle, CheckCircle2 } from "lucide-react";
import { BadgePill, InlineSpinner } from "@/components/app/StateViews";
import { AGENT_LABEL, type AgentKind, type MigrationJobStatus } from "@/lib/types";
import { cn } from "@/lib/utils";
import { RUN_STEPS, checklistStates, statusLabel, statusTone } from "./migration-utils";

const STEP_ACCESSIBILITY_LABELS: Record<string, string> = {
  done: "Done",
  active: "In progress",
  upcoming: "Not started",
};

export function RunningView({
  status,
  targetAgent,
}: {
  status: MigrationJobStatus;
  targetAgent: AgentKind;
}) {
  const states = checklistStates(status);
  return (
    <div className="space-y-3" role="status" aria-live="polite">
      <div className="flex items-center gap-2">
        <h3 className="text-[12.5px] font-semibold text-foreground">
          Migrating to {AGENT_LABEL[targetAgent]}
        </h3>
        <BadgePill tone={statusTone(status)} className="ml-auto">
          {statusLabel(status)}
        </BadgePill>
      </div>
      <ol className="overflow-hidden rounded-lg border border-border/80 bg-card">
        {RUN_STEPS.map((step, index) => {
          const state = states[index] ?? "upcoming";
          return (
            <li
              key={step.key}
              aria-current={state === "active" ? "step" : undefined}
              className={cn(index > 0 && "border-t border-border/70")}
            >
              <div className="flex items-center gap-3 px-3.5 py-2.5">
                <span className="flex size-5 shrink-0 items-center justify-center" aria-hidden>
                  {state === "done" ? (
                    <CheckCircle2 className="size-4 text-emerald-600 dark:text-emerald-400" />
                  ) : state === "active" ? (
                    <InlineSpinner className="size-4 text-primary" />
                  ) : (
                    <span className="flex size-[18px] items-center justify-center rounded-full border border-border font-mono text-[10px] tabular-nums text-muted-foreground">
                      {index + 1}
                    </span>
                  )}
                </span>
                <span
                  className={cn(
                    "text-[12.5px]",
                    state === "upcoming"
                      ? "text-muted-foreground"
                      : state === "active"
                        ? "font-medium text-foreground"
                        : "text-foreground/80",
                  )}
                >
                  {step.title}
                </span>
                <span className="sr-only">, {STEP_ACCESSIBILITY_LABELS[state]}</span>
              </div>
            </li>
          );
        })}
      </ol>
      <div className="flex items-start gap-1.5 text-[11px] leading-relaxed text-muted-foreground">
        <AlertTriangle className="mt-px size-3 shrink-0 text-amber-600 dark:text-amber-400" aria-hidden />
        <span>
          Do not quit Berth until this finishes. The verification step decides what is reported as
          successful.
        </span>
      </div>
    </div>
  );
}
