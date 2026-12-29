import { useEffect, useRef, useState } from "react";
import { Archive, ChevronRight, History } from "lucide-react";
import {
  BadgePill,
  Callout,
  EmptyState,
  InlineSpinner,
  LoadingState,
  PathText,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { api } from "@/lib/api";
import { absoluteDateTime, filesSize, relativeTime, sessionsLabel } from "@/lib/format";
import {
  AGENT_LABEL,
  type AgentKind,
  type BackupRecord,
  type MigrationJob,
  type MigrationValidationResult,
  type SessionMapping,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { InfoRow, MappingsCollapsible, ValidationList } from "./ValidationList";
import { toErrorMessage, statusLabel, statusTone } from "./migration-utils";

export interface HistoryViewProps {
  jobs: MigrationJob[];
  backups: BackupRecord[];
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  targetAgent: AgentKind;
  busy: boolean;
  restoringId: string | null;
  onRequestRestore: (backup: BackupRecord) => void;
}

interface JobDetailState {
  jobId: string;
  loading: boolean;
  error: string | null;
  validations: MigrationValidationResult[];
  mappings: SessionMapping[];
}

type HistorySection = "runs" | "backups";

export function HistoryView({
  jobs,
  backups,
  loading,
  error,
  onRetry,
  targetAgent,
  busy,
  restoringId,
  onRequestRestore,
}: HistoryViewProps) {
  const [section, setSection] = useState<HistorySection>("runs");
  const [selectedJobId, setSelectedJobId] = useState<string | null>(null);
  const [detail, setDetail] = useState<JobDetailState | null>(null);
  const [detailReload, setDetailReload] = useState(0);
  const requestRef = useRef(0);

  useEffect(() => {
    if (!selectedJobId) {
      setDetail(null);
      return;
    }
    const requestId = ++requestRef.current;
    setDetail({ jobId: selectedJobId, loading: true, error: null, validations: [], mappings: [] });
    let cancelled = false;
    api
      .migrationJobDetails(selectedJobId)
      .then((result) => {
        if (cancelled || requestRef.current !== requestId) return;
        setDetail({
          jobId: selectedJobId,
          loading: false,
          error: null,
          validations: result.validations,
          mappings: result.mappings,
        });
      })
      .catch((fetchError: unknown) => {
        if (cancelled || requestRef.current !== requestId) return;
        setDetail({
          jobId: selectedJobId,
          loading: false,
          error: `Run details could not be loaded: ${toErrorMessage(fetchError)}`,
          validations: [],
          mappings: [],
        });
      });
    return () => {
      cancelled = true;
    };
  }, [selectedJobId, detailReload]);

  const selectedJob = selectedJobId ? jobs.find((job) => job.id === selectedJobId) ?? null : null;

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="flex w-full max-w-[840px] flex-col gap-3 px-5 pb-6 pt-3">
        {loading ? (
          <LoadingState label="Loading history…" className="min-h-[180px]" />
        ) : error && jobs.length === 0 && backups.length === 0 ? (
          <Callout
            tone="error"
            title="History could not be loaded"
            action={
              <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                Retry
              </Button>
            }
          >
            <span className="selectable break-words">{error}</span>
          </Callout>
        ) : (
          <>
            {error && (
              <Callout
                tone="error"
                title="History could not be refreshed"
                action={
                  <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                    Retry
                  </Button>
                }
              >
                <span className="selectable break-words">{error}</span>
              </Callout>
            )}
            <Tabs
              value={section}
              onValueChange={(value) => {
                if (value === "runs" || value === "backups") setSection(value);
              }}
              className="gap-0"
            >
              <TabsList className="h-8 rounded-md bg-muted/70 p-0.5">
                <TabsTrigger value="runs" className="h-7 flex-none px-2.5 text-[12px]">
                  Runs
                  <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
                    {jobs.length}
                  </span>
                </TabsTrigger>
                <TabsTrigger value="backups" className="h-7 flex-none px-2.5 text-[12px]">
                  Backups
                  <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
                    {backups.length}
                  </span>
                </TabsTrigger>
              </TabsList>
              <TabsContent value="runs" className="mt-3">
                {jobs.length === 0 ? (
                  <EmptyState
                    icon={History}
                    title="No migrations yet"
                    message="Completed runs and their verification results appear here."
                    className="min-h-[180px]"
                  />
                ) : (
                  <div className="space-y-4">
                    <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
                      <div className="divide-y divide-border/70">
                        {jobs.map((job) => {
                          const isSelected = job.id === selectedJobId;
                          return (
                            <button
                              key={job.id}
                              type="button"
                              onClick={() => setSelectedJobId(job.id)}
                              aria-pressed={isSelected}
                              title="Show run details."
                              className={cn(
                                "flex w-full items-center gap-2 px-3.5 py-2.5 text-left transition-colors",
                                isSelected ? "bg-accent/70" : "hover:bg-muted/50",
                              )}
                            >
                              <BadgePill tone={statusTone(job.status)}>{statusLabel(job.status)}</BadgePill>
                              <span className="truncate text-[12.5px] text-foreground">
                                {sessionsLabel(job.sessionCount)}
                              </span>
                              <span
                                className="ml-auto shrink-0 text-[11px] text-muted-foreground"
                                title={absoluteDateTime(job.createdAt)}
                              >
                                {relativeTime(job.createdAt)}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                    {selectedJob && (
                      <section className="space-y-1.5">
                        <h3 className="px-0.5 text-[12px] font-semibold text-foreground">Run details</h3>
                        <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
                          <JobDetail
                            job={selectedJob}
                            detail={
                              detail && detail.jobId === selectedJob.id ? detail : null
                            }
                            onRetry={() => setDetailReload((value) => value + 1)}
                          />
                        </div>
                      </section>
                    )}
                  </div>
                )}
              </TabsContent>
              <TabsContent value="backups" className="mt-3">
                {backups.length === 0 ? (
                  <EmptyState
                    icon={Archive}
                    title="No backups yet"
                    message="A backup is created before every write."
                    className="min-h-[180px]"
                  />
                ) : (
                  <div className="space-y-1.5">
                    <div className="overflow-hidden rounded-lg border border-border/80 bg-card">
                      <div className="divide-y divide-border/70">
                        {backups.map((backup) => {
                          const restored = backup.restoredAt != null;
                          const isRestoring = restoringId === backup.id;
                          const disabled = busy || restoringId !== null || restored;
                          const title = restored
                            ? "This backup has already been restored."
                            : busy
                              ? "Wait for the current operation to finish."
                              : restoringId !== null
                                ? "Another restore is in progress."
                                : `Restore this backup over the live ${AGENT_LABEL[targetAgent]} store. You will be asked to confirm.`;
                          return (
                            <div key={backup.id} className="flex items-center gap-3 px-3.5 py-2.5">
                              <div className="min-w-0 flex-1 space-y-0.5">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="text-[12.5px] font-medium text-foreground">
                                    {absoluteDateTime(backup.createdAt)}
                                  </span>
                                  {restored && (
                                    <BadgePill
                                      tone="success"
                                      title={`Restored ${absoluteDateTime(backup.restoredAt)}.`}
                                    >
                                      Restored
                                    </BadgePill>
                                  )}
                                  <span className="text-[11px] tabular-nums text-muted-foreground">
                                    {filesSize(backup.sizeBytes)}
                                  </span>
                                </div>
                                <PathText
                                  path={backup.backupPath}
                                  className="text-[11px] text-muted-foreground"
                                />
                              </div>
                              <span title={title} className="inline-flex shrink-0">
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="xs"
                                  disabled={disabled}
                                  onClick={() => onRequestRestore(backup)}
                                  className="h-6 px-2 text-[11.5px]"
                                >
                                  {isRestoring && <InlineSpinner className="size-3" />}
                                  Restore…
                                </Button>
                              </span>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                    <p className="px-0.5 text-[11px] leading-relaxed text-muted-foreground">
                      Restore a backup only while the destination agent is not running. Berth asks
                      for confirmation first.
                    </p>
                  </div>
                )}
              </TabsContent>
            </Tabs>
          </>
        )}
      </div>
    </div>
  );
}

function JobDetail({
  job,
  detail,
  onRetry,
}: {
  job: MigrationJob;
  detail: JobDetailState | null;
  onRetry: () => void;
}) {
  return (
    <>
      <div className="space-y-2 px-3.5 py-3">
        <p className="text-[12.5px] leading-relaxed text-foreground">
          {job.summary || "No summary was recorded."}
        </p>
        <div className="space-y-1.5">
          <InfoRow label="Operation">{job.operation || "—"}</InfoRow>
          <InfoRow label="Writer">{job.writerVersion ?? "—"}</InfoRow>
          <InfoRow label="Finished">
            {job.finishedAt ? absoluteDateTime(job.finishedAt) : "—"}
          </InfoRow>
        </div>
        {job.stderrExcerpt && (
          <Collapsible className="rounded-md border border-border/70 bg-background/40">
            <CollapsibleTrigger
              type="button"
              className="group flex w-full items-center gap-1.5 px-2.5 py-2 text-left text-[11.5px] font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              <ChevronRight
                className="size-3 shrink-0 transition-transform group-data-[state=open]:rotate-90"
                aria-hidden
              />
              Error details
            </CollapsibleTrigger>
            <CollapsibleContent>
              <pre className="max-h-56 overflow-auto border-t border-border/70 px-2.5 py-2 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-foreground selectable">
                {job.stderrExcerpt}
              </pre>
            </CollapsibleContent>
          </Collapsible>
        )}
      </div>
      <div className="border-t border-border/70">
        {!detail || detail.loading ? (
          <div className="flex items-center gap-2 px-3.5 py-3 text-[12px] text-muted-foreground">
            <InlineSpinner />
            Loading run details…
          </div>
        ) : detail.error ? (
          <div className="p-2.5">
            <Callout
              tone="error"
              action={
                <Button type="button" variant="outline" size="xs" onClick={onRetry}>
                  Retry
                </Button>
              }
            >
              <span className="selectable break-words">{detail.error}</span>
            </Callout>
          </div>
        ) : (
          <>
            <ValidationList results={detail.validations} />
            <div className="border-t border-border/70">
              <MappingsCollapsible mappings={detail.mappings} framed={false} />
            </div>
          </>
        )}
      </div>
    </>
  );
}
