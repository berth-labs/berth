import { useState, type ReactNode } from "react";
import {
  CheckCircle2,
  ChevronRight,
  CornerDownRight,
  Eye,
  History,
  ListChecks,
  Lock,
  MessageSquare,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
} from "lucide-react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  BadgePill,
  Callout,
  InlineSpinner,
  PathText,
  StatCell,
  StatusDot,
  type Tone,
} from "@/components/app/StateViews";
import { messagesLabel, sessionsLabel, toolCallsLabel } from "@/lib/format";
import {
  AGENT_LABEL,
  type AgentKind,
  type AlreadyMigratedSession,
  type BackupRecord,
  type MigrationJobStatus,
  type MigrationOverview,
  type MigrationPlan,
  type MigrationReport,
  type MigrationValidationResult,
  type PlannedSession,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { ResultView } from "./ResultView";
import { RunningView } from "./RunningView";
import { InfoRow, ValidationList } from "./ValidationList";
import {
  inclusionBadge,
  planIssueTitle,
  planIssueTone,
  type ErrorRetryKind,
  type MigrationPhase,
} from "./migration-utils";

export interface PlanViewProps {
  sourceAgent: AgentKind;
  targetAgent: AgentKind;
  overview: MigrationOverview | undefined;
  overviewLoading: boolean;
  overviewFetching: boolean;
  overviewError: string | null;
  onRetryOverview: () => void;
  selectedCount: number;
  phase: MigrationPhase;
  runningStatus: MigrationJobStatus | null;
  plan: MigrationPlan | null;
  report: MigrationReport | null;
  verification: MigrationValidationResult[] | null;
  errorMessage: string | null;
  errorRetryKind: ErrorRetryKind | null;
  onRetryError: () => void;
  onPreview: () => void;
  onVerify: () => void;
  onDiscard: () => void;
  onExecute: (plan: MigrationPlan) => void;
  onResetFinished: () => void;
  onRequestRestore: (backup: BackupRecord) => void;
  onOpenHistory: () => void;
}

export function PlanView({
  sourceAgent,
  targetAgent,
  overview,
  overviewLoading,
  overviewFetching,
  overviewError,
  onRetryOverview,
  selectedCount,
  phase,
  runningStatus,
  plan,
  report,
  verification,
  errorMessage,
  errorRetryKind,
  onRetryError,
  onPreview,
  onVerify,
  onDiscard,
  onExecute,
  onResetFinished,
  onRequestRestore,
  onOpenHistory,
}: PlanViewProps) {
  const [confirmOpen, setConfirmOpen] = useState(false);
  const targetName = AGENT_LABEL[targetAgent];
  const isPlanning = phase === "planning";
  const isRunning = phase === "running";
  const isBusy = isPlanning || isRunning;
  const sameAgent = sourceAgent === targetAgent;
  const destinationAvailable = overview?.destinationStatus.kind === "available";

  const previewBlockedReason = (() => {
    if (isBusy) return "Wait for the current operation to finish.";
    if (selectedCount === 0) return "Select at least one session on the left.";
    if (sameAgent) return "Choose two different agents.";
    if (overviewLoading) return "Checking the destination…";
    if (!destinationAvailable) return `The ${targetName} destination is not available.`;
    return null;
  })();

  const verifyBlockedReason = (() => {
    if (isBusy) return "Wait for the current operation to finish.";
    if (selectedCount === 0) return "Select at least one session to verify. Read-only; nothing is written.";
    return null;
  })();

  const executeBlockedReason = (currentPlan: MigrationPlan): string | null => {
    if (isBusy) return "Wait for the current operation to finish.";
    if (!currentPlan.canExecute) {
      if (currentPlan.issues.some((issue) => issue.severity === "blocker")) {
        return "Resolve the blockers above first.";
      }
      if (currentPlan.sessionsToMigrate.length === 0) {
        return "There is nothing new to write.";
      }
      return "Resolve the blockers above first.";
    }
    return null;
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="flex w-full max-w-[840px] flex-col gap-4 px-5 pb-6 pt-3">
          <ReadinessStrip
            overview={overview}
            overviewLoading={overviewLoading}
            overviewFetching={overviewFetching}
            targetAgent={targetAgent}
            onRefresh={onRetryOverview}
          />

          {overviewError && (
            <Callout
              tone="error"
              title="Destination could not be loaded"
              action={
                <Button type="button" variant="outline" size="xs" onClick={onRetryOverview}>
                  Retry
                </Button>
              }
            >
              <span className="selectable break-words">{overviewError}</span>
            </Callout>
          )}

          {errorMessage && (
            <Callout
              tone="error"
              action={
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={onRetryError}
                  disabled={isBusy}
                  title={errorRetryKind === "verify" ? "Verify existing copies again." : "Preview the migration again."}
                >
                  Retry
                </Button>
              }
            >
              <span className="selectable break-words">{errorMessage}</span>
            </Callout>
          )}

          <div className="space-y-4">
            {phase === "idle" && (
              <IdleContent
                targetName={targetName}
                plan={plan}
                verification={verification}
                errorMessage={errorMessage}
                previewBlockedReason={previewBlockedReason}
                verifyBlockedReason={verifyBlockedReason}
                onPreview={onPreview}
                onVerify={onVerify}
                onDone={onResetFinished}
              />
            )}
            {phase === "planning" && <PlanningCard />}
            {phase === "planned" && plan && <PlannedContent plan={plan} targetAgent={targetAgent} />}
            {phase === "running" && (
              <RunningView status={runningStatus ?? "backingUp"} targetAgent={targetAgent} />
            )}
            {phase === "finished" &&
              (report ? (
                <div className="space-y-4">
                  <ResultView
                    report={report}
                    targetAgent={targetAgent}
                    onRequestRestore={onRequestRestore}
                  />
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={onResetFinished}
                      title="Clears this result and returns to the preview actions. Your selection stays as it is."
                      className="h-8 gap-1.5 text-[12px]"
                    >
                      <RotateCcw className="size-3.5" aria-hidden />
                      Migrate more
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={onOpenHistory}
                      className="h-8 gap-1.5 text-[12px]"
                    >
                      <History className="size-3.5" aria-hidden />
                      Open History
                    </Button>
                  </div>
                </div>
              ) : verification ? (
                <VerificationPanel results={verification} onDone={onResetFinished} />
              ) : null)}
          </div>
        </div>
      </div>

      {phase === "planned" && plan && (
        <div className="flex shrink-0 items-center gap-3 border-t border-border/70 bg-background px-4 py-2.5">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onDiscard}
            className="h-8 text-[12px]"
          >
            Discard preview
          </Button>
          <div className="min-w-0 flex-1" />
          <div className="flex flex-col items-end gap-0.5">
            <span
              title={
                executeBlockedReason(plan) ??
                "Creates a verified backup, runs the migration and verifies the result."
              }
              className="inline-flex"
            >
              <Button
                type="button"
                size="sm"
                onClick={() => setConfirmOpen(true)}
                disabled={!plan.canExecute || isBusy}
                className="h-8 gap-1.5 text-[12px]"
              >
                <ShieldCheck className="size-3.5" aria-hidden />
                Back up and migrate
              </Button>
            </span>
            <span className="text-[10.5px] text-muted-foreground">
              Backup first · one transaction · verified after
            </span>
          </div>
        </div>
      )}

      <AlertDialog open={confirmOpen} onOpenChange={setConfirmOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle className="text-[15px] font-semibold">
              Back up {targetName} and migrate {sessionsLabel(plan?.sessionsToMigrate.length ?? 0)}?
            </AlertDialogTitle>
            <AlertDialogDescription className="text-[12.5px] leading-relaxed">
              A verified backup of the {targetName} store is written first. Source files are never modified.
              Results are checked against the destination before anything is reported as successful.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel size="sm">Cancel</AlertDialogCancel>
            <AlertDialogAction
              size="sm"
              onClick={() => {
                if (!plan) return;
                setConfirmOpen(false);
                onExecute(plan);
              }}
            >
              Back up and migrate
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

function StatusItem({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span className="inline-flex min-w-0 items-center gap-1.5 text-[12px] font-medium text-foreground">
      <StatusDot tone={tone} />
      <span className="truncate">{children}</span>
    </span>
  );
}

function ReadinessStrip({
  overview,
  overviewLoading,
  overviewFetching,
  targetAgent,
  onRefresh,
}: {
  overview: MigrationOverview | undefined;
  overviewLoading: boolean;
  overviewFetching: boolean;
  targetAgent: AgentKind;
  onRefresh: () => void;
}) {
  const targetName = AGENT_LABEL[targetAgent];
  const writer = overview?.writerStatus ?? null;
  const writerLabel = writer ? (writer.isReady ? "Writer ready" : "Writer not ready") : "Writer unavailable";
  const writerTone: Tone = writer ? (writer.isReady ? "success" : "error") : "neutral";
  const destinationStatus = overview?.destinationStatus;
  const destinationLabel = !destinationStatus
    ? overviewLoading
      ? "Checking destination…"
      : "Destination unknown"
    : destinationStatus.kind === "available"
      ? "Destination available"
      : destinationStatus.kind === "notFound"
        ? "Destination not found"
        : "Destination unreadable";
  const destinationTone: Tone = !destinationStatus
    ? "neutral"
    : destinationStatus.kind === "available"
      ? "success"
      : destinationStatus.kind === "notFound"
        ? "warning"
        : "error";
  const running = overview?.destinationRunning ?? [];
  const runningLabel = !overview
    ? overviewLoading
      ? "Checking running state…"
      : `${targetName} status unknown`
    : running.length > 0
      ? `${targetName} running`
      : `${targetName} not running`;
  const runningTone: Tone = !overview ? "neutral" : running.length > 0 ? "warning" : "success";
  const writerCaption = writer
    ? writer.detail && writer.writerVersion && writer.detail.includes(writer.writerVersion)
      ? writer.detail
      : [writer.writerVersion ? `Built-in writer ${writer.writerVersion}` : "", writer.detail]
          .filter(Boolean)
          .join(" · ")
    : "";

  return (
    <div className="space-y-2">
      <div className="space-y-2 rounded-lg border border-border/80 bg-card px-3.5 py-2.5">
        <div className="flex items-center gap-3">
          <div className="flex min-w-0 items-center gap-2">
            <StatusItem tone={writerTone}>{writerLabel}</StatusItem>
            {writer?.writerVersion && (
              <span className="truncate font-mono text-[10.5px] text-muted-foreground">
                {writer.writerVersion}
              </span>
            )}
          </div>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={onRefresh}
            disabled={overviewFetching}
            title="Re-read the writer, destination and running state."
            className="ml-auto h-6 shrink-0 gap-1 px-1.5 text-[11.5px] text-muted-foreground"
          >
            <RefreshCw className={cn("size-3", overviewFetching && "animate-spin")} aria-hidden />
            Check again
          </Button>
        </div>
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <StatusItem tone={destinationTone}>{destinationLabel}</StatusItem>
          <StatusItem tone={runningTone}>{runningLabel}</StatusItem>
        </div>
        {overview?.destinationPath ? (
          <PathText path={overview.destinationPath} className="text-[11px] text-muted-foreground" />
        ) : (
          <div className="text-[11px] text-muted-foreground">No destination path</div>
        )}
        {writerCaption && (
          <div className="text-[11px] leading-relaxed text-muted-foreground">{writerCaption}</div>
        )}
      </div>

      {overview && destinationStatus?.kind === "notFound" && (
        <Callout tone="warning" title="Destination unavailable">
          {targetName} was not found on this Mac. Choose another destination or refresh the scan.
        </Callout>
      )}
      {overview && destinationStatus?.kind === "unreadable" && (
        <Callout tone="error" title="Destination unavailable">
          {`The ${targetName} store could not be read.${
            destinationStatus.reason ? ` ${destinationStatus.reason}` : ""
          }`}
        </Callout>
      )}
      {overview && destinationStatus?.kind === "available" && (!writer || !writer.isReady) && (
        <Callout tone="error" title="Writer not ready">
          {writer?.detail || `The built-in writer is not ready for ${targetName}.`}
        </Callout>
      )}
      {running.length > 0 && (
        <Callout tone="warning" title={`${targetName} is running`}>
          {targetName} is running ({running.join(", ")}). It may change the store during migration. Quit it
          before restoring a backup.
        </Callout>
      )}
    </div>
  );
}

function IdleContent({
  targetName,
  plan,
  verification,
  errorMessage,
  previewBlockedReason,
  verifyBlockedReason,
  onPreview,
  onVerify,
  onDone,
}: {
  targetName: string;
  plan: MigrationPlan | null;
  verification: MigrationValidationResult[] | null;
  errorMessage: string | null;
  previewBlockedReason: string | null;
  verifyBlockedReason: string | null;
  onPreview: () => void;
  onVerify: () => void;
  onDone: () => void;
}) {
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <span
          title={
            previewBlockedReason ??
            "Reads the destination and builds the rows in memory. Nothing is written."
          }
          className="inline-flex"
        >
          <Button
            type="button"
            size="sm"
            onClick={onPreview}
            disabled={previewBlockedReason !== null}
            className="h-8 gap-1.5 text-[12px]"
          >
            <Eye className="size-3.5" aria-hidden />
            Preview migration
          </Button>
        </span>
        <span
          title={
            verifyBlockedReason ??
            `Read-only. Checks copies that already exist in ${targetName} against the source sessions. Nothing is written.`
          }
          className="inline-flex"
        >
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onVerify}
            disabled={verifyBlockedReason !== null}
            className="h-8 gap-1.5 text-[12px]"
          >
            <ShieldCheck className="size-3.5" aria-hidden />
            Verify existing copies
          </Button>
        </span>
      </div>

      {verification && <VerificationPanel results={verification} onDone={onDone} />}

      {plan === null && verification === null && !errorMessage && (
        <div className="flex items-start gap-2.5 rounded-lg border border-dashed border-border/80 px-3.5 py-3">
          <ListChecks className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
          <div className="min-w-0 space-y-0.5">
            <div className="text-[12.5px] font-medium text-foreground">Preview before you write</div>
            <p className="text-[12px] leading-relaxed text-muted-foreground">
              Select sessions on the left, then preview. The preview reads the destination and never writes
              to it.
            </p>
          </div>
        </div>
      )}
    </div>
  );
}

function PlanningCard() {
  return (
    <div
      role="status"
      aria-live="polite"
      className="flex items-center gap-3 rounded-lg border border-border/80 bg-card px-4 py-3.5"
    >
      <InlineSpinner className="size-4 shrink-0 text-primary" />
      <div className="min-w-0">
        <div className="text-[12.5px] font-medium text-foreground">Previewing</div>
        <div className="text-[12px] text-muted-foreground">
          Reading transcripts and building rows in memory. Nothing is written.
        </div>
      </div>
    </div>
  );
}

function VerificationPanel({
  results,
  onDone,
}: {
  results: MigrationValidationResult[];
  onDone: () => void;
}) {
  return (
    <div className="space-y-3">
      <section className="space-y-1.5">
        <h3 className="px-0.5 text-[12px] font-semibold text-foreground">Verification of existing copies</h3>
        <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
          <div className="flex items-center gap-1.5 border-b border-border/70 px-3.5 py-2 text-[11.5px] text-muted-foreground">
            <Lock className="size-3 shrink-0" aria-hidden />
            Read-only. Nothing was written.
          </div>
          <ValidationList results={results} />
        </div>
      </section>
      <div>
        <Button type="button" variant="outline" size="sm" onClick={onDone} className="h-8 text-[12px]">
          Done
        </Button>
      </div>
    </div>
  );
}

function PlanSection({
  title,
  footer,
  children,
}: {
  title: string;
  footer?: string;
  children: ReactNode;
}) {
  return (
    <section className="space-y-1.5">
      <h3 className="px-0.5 text-[12px] font-semibold text-foreground">{title}</h3>
      <div className="overflow-hidden rounded-lg border border-border/80 bg-card">{children}</div>
      {footer && <div className="px-0.5 text-[11px] text-muted-foreground">{footer}</div>}
    </section>
  );
}

function PlannedContent({ plan, targetAgent }: { plan: MigrationPlan; targetAgent: AgentKind }) {
  const targetName = AGENT_LABEL[targetAgent];
  const subagentCount = plan.sessionsToMigrate.filter((session) => session.isSubagent).length;
  const skippedCount = Object.keys(plan.skipped).length;
  const skippedMessage = Object.entries(plan.skipped)
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([key, value]) => `${value} ${key}`)
    .join(", ");

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-start gap-x-10 gap-y-3">
        <StatCell value={plan.sessionsToMigrate.length} label="To write" tone="info" />
        <StatCell value={plan.alreadyMigrated.length} label={`Already in ${targetName}`} tone="success" />
        <StatCell value={subagentCount} label="Subagents" />
      </div>

      {plan.issues.length > 0 && (
        <div className="space-y-2">
          {plan.issues.map((issue, index) => (
            <Callout
              key={`${issue.code}-${index}`}
              tone={planIssueTone(issue.severity)}
              title={planIssueTitle(issue.severity)}
            >
              {issue.message}
            </Callout>
          ))}
        </div>
      )}

      <PlanSection title="Will write">
        {plan.sessionsToMigrate.length === 0 ? (
          <div className="px-3.5 py-3 text-[12px] text-muted-foreground">
            Nothing new to write. Existing copies are left untouched.
          </div>
        ) : (
          <div className="divide-y divide-border/70">
            {plan.sessionsToMigrate.map((session) => (
              <PlannedSessionRow key={session.id} session={session} />
            ))}
          </div>
        )}
      </PlanSection>

      {plan.alreadyMigrated.length > 0 && (
        <PlanSection
          title={`Already in ${targetName}, left untouched`}
          footer="Existing copies are never modified."
        >
          <div className="divide-y divide-border/70">
            {plan.alreadyMigrated.map((existing) => (
              <AlreadyMigratedRow key={existing.id} existing={existing} targetAgent={targetAgent} />
            ))}
            {plan.alreadyMigrated.some((existing) => existing.sourceIsNewer) && (
              <div className="p-2.5">
                <Callout tone="warning" title="Source is newer">
                  Some source sessions have more messages than their existing copies. Those copies are left
                  as they are.
                </Callout>
              </div>
            )}
          </div>
        </PlanSection>
      )}

      <PlanSection title="Rows to write">
        <div className="grid grid-cols-5 gap-3 px-3.5 py-3">
          <StatCell value={plan.expected.sessions} label="Sessions" />
          <StatCell value={plan.expected.messages} label="Messages" />
          <StatCell value={plan.expected.parts} label="Parts" />
          <StatCell value={plan.expected.toolCalls} label="Tool calls" />
          <StatCell value={plan.expected.projects} label="Projects" />
        </div>
        {skippedCount > 0 && (
          <>
            <div className="border-t border-border/70" />
            <div className="p-2.5">
              <Callout tone="warning" title="Some records are skipped">
                Not written because {targetName} has no equivalent: {skippedMessage}
              </Callout>
            </div>
          </>
        )}
      </PlanSection>

      <Collapsible className="rounded-lg border border-border/80 bg-card">
        <CollapsibleTrigger
          type="button"
          className="group flex w-full items-center gap-2 px-3.5 py-2.5 text-left text-[12px] font-medium text-muted-foreground transition-colors hover:text-foreground"
        >
          <ChevronRight
            className="size-3.5 shrink-0 transition-transform group-data-[state=open]:rotate-90"
            aria-hidden
          />
          Paths and backup
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="space-y-2 border-t border-border/70 px-3.5 py-3">
            <InfoRow label="Source root">
              <PathText path={plan.sourceRoot || "—"} className="text-[11px] text-foreground/85" />
            </InfoRow>
            <InfoRow label="Destination">
              <PathText path={plan.destinationDatabase || "—"} className="text-[11px] text-foreground/85" />
            </InfoRow>
            <InfoRow label="Backup">
              <span className="text-[12px] leading-relaxed text-foreground/85">
                A verified copy of the destination is saved to the backup folder before any write. The
                write runs in one transaction and is verified by reading the destination afterwards.
              </span>
            </InfoRow>
          </div>
        </CollapsibleContent>
      </Collapsible>
    </div>
  );
}

function PlannedSessionRow({ session }: { session: PlannedSession }) {
  const badge = inclusionBadge(session.inclusionReason);
  const Icon = session.isSubagent ? CornerDownRight : MessageSquare;
  return (
    <div className="flex items-center gap-2.5 px-3.5 py-2">
      <Icon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
      <div className="flex min-w-0 flex-1 items-center gap-1.5">
        <span className="truncate text-[12.5px] text-foreground" title={session.title}>
          {session.title}
        </span>
        {badge && (
          <BadgePill tone="info" className="shrink-0">
            {badge}
          </BadgePill>
        )}
      </div>
      <span className="shrink-0 whitespace-nowrap text-[11px] tabular-nums text-muted-foreground">
        {messagesLabel(session.expectedMessageCount)} · {toolCallsLabel(session.expectedToolCallCount)}
      </span>
    </div>
  );
}

function AlreadyMigratedRow({
  existing,
  targetAgent,
}: {
  existing: AlreadyMigratedSession;
  targetAgent: AgentKind;
}) {
  const targetName = AGENT_LABEL[targetAgent];
  return (
    <div className="flex items-start gap-2.5 px-3.5 py-2">
      <CheckCircle2 className="mt-px size-3.5 shrink-0 text-muted-foreground/70" aria-hidden />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-[12.5px] text-foreground" title={existing.title}>
            {existing.title}
          </span>
          {existing.sourceIsNewer && (
            <BadgePill tone="warning" className="shrink-0">
              Source newer
            </BadgePill>
          )}
        </div>
        <div
          className="mt-0.5 text-[11px] tabular-nums text-muted-foreground"
          title={`Target session ${existing.targetSessionId}`}
        >
          {messagesLabel(existing.targetMessageCount)} in {targetName}
        </div>
      </div>
    </div>
  );
}
