import { AlertTriangle, CheckCircle2, XCircle } from "lucide-react";
import { BadgePill, Callout, PathText, type Tone } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { filesSize } from "@/lib/format";
import type { AgentKind, BackupRecord, MigrationJobStatus, MigrationReport } from "@/lib/types";
import { cn } from "@/lib/utils";
import { InfoRow, MappingsCollapsible, ValidationList } from "./ValidationList";
import { statusLabel, statusTone } from "./migration-utils";

export interface ResultViewProps {
  report: MigrationReport;
  targetAgent: AgentKind;
  onRequestRestore: (backup: BackupRecord) => void;
}

function resultTitle(status: MigrationJobStatus): string {
  switch (status) {
    case "succeeded":
      return "Migration verified";
    case "succeededWithWarnings":
      return "Migration verified with warnings";
    case "failedVerification":
      return "Migration failed verification";
    case "failed":
      return "Migration failed";
    case "restored":
      return "Restored from backup";
    case "backingUp":
    case "migrating":
    case "verifying":
      return statusLabel(status);
  }
}

function toneTextClass(tone: Tone): string {
  switch (tone) {
    case "success":
      return "text-emerald-600 dark:text-emerald-400";
    case "warning":
      return "text-amber-600 dark:text-amber-400";
    case "error":
      return "text-red-600 dark:text-red-400";
    case "info":
      return "text-sky-600 dark:text-sky-400";
    case "neutral":
      return "text-muted-foreground";
  }
}

export function ResultView({ report, onRequestRestore }: ResultViewProps) {
  const { job, backup, validations, mappings, publishWarning } = report;
  const tone = statusTone(job.status);
  const HeaderIcon =
    job.status === "failed" || job.status === "failedVerification"
      ? XCircle
      : job.status === "succeededWithWarnings"
        ? AlertTriangle
        : CheckCircle2;

  return (
    <div className="space-y-4">
      <div className="space-y-2">
        <div className="flex items-center gap-2">
          <HeaderIcon className={cn("size-5 shrink-0", toneTextClass(tone))} aria-hidden />
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">
            {resultTitle(job.status)}
          </h2>
          <BadgePill tone={tone} className="ml-auto">
            {statusLabel(job.status)}
          </BadgePill>
        </div>
        {job.status === "failedVerification" && (
          <Callout
            tone="error"
            action={
              backup ? (
                <Button
                  type="button"
                  variant="destructive"
                  size="xs"
                  onClick={() => onRequestRestore(backup)}
                  title="Use this only if the verification failed and the migration result is not usable."
                >
                  Restore backup…
                </Button>
              ) : undefined
            }
          >
            Verification found errors in the destination. Review the checks below
            {backup ? " and restore the backup if the result is not usable" : ""}.
          </Callout>
        )}
        {job.status === "failed" && (
          <Callout tone="error">The migration did not complete successfully. Review the details below.</Callout>
        )}
        {job.summary && (
          <p className="text-[12.5px] leading-relaxed text-foreground selectable">{job.summary}</p>
        )}
      </div>

      {backup && (
        <section className="space-y-1.5">
          <h3 className="px-0.5 text-[12px] font-semibold text-foreground">Backup</h3>
          <div className="space-y-2 rounded-lg border border-border/80 bg-card px-3.5 py-3">
            <InfoRow label="Backup file">
              <PathText path={backup.backupPath} className="text-[11px] text-foreground/85" />
            </InfoRow>
            <InfoRow label="SHA-256">
              <span className="font-mono text-[11px]" title={backup.sha256}>
                {backup.sha256.slice(0, 12)}
                {backup.sha256.length > 12 ? "…" : ""}
              </span>
            </InfoRow>
            <InfoRow label="Integrity">
              <span className="text-[12px] selectable">{backup.integrityResult}</span>
            </InfoRow>
            <InfoRow label="Size">
              <span className="text-[12px] tabular-nums">{filesSize(backup.sizeBytes)}</span>
            </InfoRow>
          </div>
        </section>
      )}

      {publishWarning && (
        <Callout tone="warning" title="Context Index not updated">
          {publishWarning}
        </Callout>
      )}

      <section className="space-y-1.5">
        <h3 className="px-0.5 text-[12px] font-semibold text-foreground">Validation</h3>
        <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
          <ValidationList results={validations} />
        </div>
      </section>

      <MappingsCollapsible mappings={mappings} />
    </div>
  );
}
