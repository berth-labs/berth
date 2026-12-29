import { useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { PageToolbar } from "@/components/app/PageHeader";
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
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { api, onEvent } from "@/lib/api";
import { basename, groupByProject } from "@/lib/format";
import {
  queryKeys,
  useMigrationExecute,
  useMigrationOverview,
  useMigrationPlan,
  useProjects,
  useRefreshIndex,
  useSessions,
} from "@/lib/queries";
import {
  AGENT_LABEL,
  type AgentKind,
  type BackupRecord,
  type MigrationJobStatus,
  type MigrationPlan,
  type MigrationReport,
  type MigrationSelection,
  type MigrationValidationResult,
  type SessionGroup,
} from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { HistoryView } from "./HistoryView";
import { PairSelector } from "./PairSelector";
import { PlanView } from "./PlanView";
import { SourcePane } from "./SourcePane";
import {
  filterSessionGroups,
  toErrorMessage,
  type ErrorRetryKind,
  type MigrationPhase,
} from "./migration-utils";

type PanelTab = "plan" | "history";

export function MigrationPage() {
  const queryClient = useQueryClient();
  const [sourceAgent, setSourceAgent] = useState<AgentKind>("claude-code");
  const [targetAgent, setTargetAgent] = useState<AgentKind>("opencode");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [searchText, setSearchText] = useState("");
  const [panel, setPanel] = useState<PanelTab>("plan");

  const [phase, setPhase] = useState<MigrationPhase>("idle");
  const [runningStatus, setRunningStatus] = useState<MigrationJobStatus>("backingUp");
  const [plan, setPlan] = useState<MigrationPlan | null>(null);
  const [report, setReport] = useState<MigrationReport | null>(null);
  const [verification, setVerification] = useState<MigrationValidationResult[] | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [errorRetryKind, setErrorRetryKind] = useState<ErrorRetryKind | null>(null);
  const [pendingRestore, setPendingRestore] = useState<BackupRecord | null>(null);
  const [restoringId, setRestoringId] = useState<string | null>(null);

  const planTokenRef = useRef(0);
  const runTokenRef = useRef(0);
  const runActiveRef = useRef(false);

  const sessionQuery = useMemo(
    () => ({ agent: sourceAgent, includeSubagents: true, sort: "recentActivity" as const, limit: 1000 }),
    [sourceAgent],
  );
  const sessionsQuery = useSessions(sessionQuery);
  const projectsQuery = useProjects();
  const overviewQuery = useMigrationOverview(sourceAgent, targetAgent);
  const planMutation = useMigrationPlan();
  const executeMutation = useMigrationExecute();
  const refreshIndex = useRefreshIndex();
  const isRefreshing = useAppStore((state) => state.isRefreshing);
  const refreshing = isRefreshing || refreshIndex.isPending;

  const groups = useMemo(() => {
    const sourceSessions = (sessionsQuery.data?.sessions ?? []).filter(
      (session) => session.agent === sourceAgent,
    );
    return groupByProject(sourceSessions, projectsQuery.data ?? [], { showSubagents: true });
  }, [sessionsQuery.data, projectsQuery.data, sourceAgent]);
  const visibleGroups = useMemo(() => filterSessionGroups(groups, searchText), [groups, searchText]);

  const overview = overviewQuery.data;
  const isRunning = phase === "running";
  const isBusy = phase === "planning" || phase === "running";
  const overviewError = overviewQuery.isError ? toErrorMessage(overviewQuery.error) : null;
  const sessionsError = sessionsQuery.isError ? toErrorMessage(sessionsQuery.error) : null;
  const sessionsLoading =
    sessionsQuery.isPending || (sessionsQuery.isPlaceholderData && !sessionsQuery.isError);

  useEffect(() => {
    const handleStatus = (payload: { status?: MigrationJobStatus } | string) => {
      if (!runActiveRef.current) return;
      const status = typeof payload === "string" ? payload : payload?.status;
      if (status === "backingUp" || status === "migrating" || status === "verifying") {
        setRunningStatus(status);
      }
    };
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void onEvent<{ status: MigrationJobStatus } | string>("migration://status", handleStatus).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      runActiveRef.current = false;
      runTokenRef.current += 1;
      unlisten?.();
    };
  }, []);

  function invalidatePlan() {
    planTokenRef.current += 1;
    if (phase === "running") return;
    setPlan(null);
    setReport(null);
    setVerification(null);
    setActionError(null);
    setErrorRetryKind(null);
    setPhase("idle");
  }

  function resetForPairChange() {
    planTokenRef.current += 1;
    runTokenRef.current += 1;
    runActiveRef.current = false;
    setSelectedIds(new Set());
    setPlan(null);
    setReport(null);
    setVerification(null);
    setActionError(null);
    setErrorRetryKind(null);
    setRunningStatus("backingUp");
    setPhase("idle");
    setPendingRestore(null);
  }

  function handleSelectSource(agent: AgentKind) {
    if (phase === "running" || agent === sourceAgent) return;
    const previousSource = sourceAgent;
    setSourceAgent(agent);
    if (agent === targetAgent) setTargetAgent(previousSource);
    resetForPairChange();
  }

  function handleSelectTarget(agent: AgentKind) {
    if (phase === "running" || agent === targetAgent) return;
    const previousTarget = targetAgent;
    setTargetAgent(agent);
    if (agent === sourceAgent) setSourceAgent(previousTarget);
    resetForPairChange();
  }

  function handleToggle(id: string) {
    if (isRunning) return;
    setSelectedIds((previous) => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    invalidatePlan();
  }

  function handleSelectGroup(group: SessionGroup, on: boolean) {
    if (isRunning) return;
    const ids = group.nodes.flatMap((node) => [
      node.session.id,
      ...node.children.map((child) => child.id),
    ]);
    if (ids.length === 0) return;
    setSelectedIds((previous) => {
      const next = new Set(previous);
      for (const id of ids) {
        if (on) next.add(id);
        else next.delete(id);
      }
      return next;
    });
    invalidatePlan();
  }

  function handleClearSelection() {
    if (isRunning || selectedIds.size === 0) return;
    setSelectedIds(new Set());
    invalidatePlan();
  }

  const canPreview =
    !isBusy &&
    selectedIds.size > 0 &&
    sourceAgent !== targetAgent &&
    overview?.destinationStatus.kind === "available";

  async function handlePreview() {
    if (!canPreview) return;
    const token = ++planTokenRef.current;
    const selection: MigrationSelection = {
      sourceAgent,
      targetAgent,
      selectedSessionIds: Array.from(selectedIds),
    };
    setPlan(null);
    setReport(null);
    setVerification(null);
    setActionError(null);
    setErrorRetryKind(null);
    setPhase("planning");
    try {
      const result = await planMutation.mutateAsync(selection);
      if (planTokenRef.current !== token) return;
      setPlan(result);
      setActionError(null);
      setPhase("planned");
    } catch (error) {
      if (planTokenRef.current !== token) return;
      setPlan(null);
      setActionError(toErrorMessage(error));
      setErrorRetryKind("preview");
      setPhase("idle");
    }
  }

  const canVerify = !isBusy && selectedIds.size > 0;

  async function handleVerify() {
    if (!canVerify) return;
    const token = ++planTokenRef.current;
    const selection: MigrationSelection = {
      sourceAgent,
      targetAgent,
      selectedSessionIds: Array.from(selectedIds),
    };
    setPlan(null);
    setReport(null);
    setVerification(null);
    setActionError(null);
    setErrorRetryKind(null);
    setPhase("planning");
    try {
      const results = await api.migrationVerifyExisting(selection);
      if (planTokenRef.current !== token) return;
      setVerification(results);
      setActionError(null);
      setPhase("finished");
    } catch (error) {
      if (planTokenRef.current !== token) return;
      setVerification(null);
      setActionError(toErrorMessage(error));
      setErrorRetryKind("verify");
      setPhase("idle");
    }
  }

  function handleRetryError() {
    if (errorRetryKind === "verify") void handleVerify();
    else void handlePreview();
  }

  async function handleExecute(currentPlan: MigrationPlan) {
    if (isBusy) return;
    const token = ++runTokenRef.current;
    runActiveRef.current = true;
    planTokenRef.current += 1;
    setPhase("running");
    setRunningStatus("backingUp");
    setActionError(null);
    setErrorRetryKind(null);
    setReport(null);
    setVerification(null);
    try {
      const result = await executeMutation.mutateAsync(currentPlan);
      if (runTokenRef.current !== token) return;
      runActiveRef.current = false;
      setReport(result);
      setPhase("finished");
    } catch (error) {
      if (runTokenRef.current !== token) return;
      runActiveRef.current = false;
      setPlan(null);
      setReport(null);
      setVerification(null);
      setActionError(toErrorMessage(error));
      setErrorRetryKind("preview");
      setPhase("idle");
      void queryClient.invalidateQueries({
        queryKey: queryKeys.migrationOverview(sourceAgent, targetAgent),
      });
    }
  }

  function handleRetryOverview() {
    void overviewQuery.refetch();
  }

  function handleRetrySource() {
    void sessionsQuery.refetch();
    void projectsQuery.refetch();
  }

  function handleRefreshSource() {
    refreshIndex.mutate();
    void sessionsQuery.refetch();
    void projectsQuery.refetch();
    void overviewQuery.refetch();
  }

  async function handleRestore(backup: BackupRecord) {
    if (restoringId) return;
    setPendingRestore(null);
    setRestoringId(backup.id);
    try {
      const job = await api.migrationRestore(backup.id, targetAgent);
      toast.success(job.summary || "Backup restored");
      if (phase === "finished" && report?.backup?.id === backup.id) {
        invalidatePlan();
      }
      await queryClient.invalidateQueries();
    } catch (error) {
      toast.error("Restore failed", { description: toErrorMessage(error) });
    } finally {
      setRestoringId(null);
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-background">
      <PageToolbar
        title="Migration"
        subtitle={`${AGENT_LABEL[sourceAgent]} → ${AGENT_LABEL[targetAgent]}`}
        actions={
          <PairSelector
            sourceAgent={sourceAgent}
            targetAgent={targetAgent}
            disabled={isRunning}
            onSelectSource={handleSelectSource}
            onSelectTarget={handleSelectTarget}
          />
        }
      />

      <div className="flex min-h-0 flex-1 flex-col overflow-hidden bg-background">
        <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
          <ResizablePanel id="source" defaultSize={340} minSize={280} maxSize={400} className="min-h-0">
            <SourcePane
              sourceAgent={sourceAgent}
              targetAgent={targetAgent}
              groups={groups}
              visibleGroups={visibleGroups}
              searchText={searchText}
              onSearchTextChange={setSearchText}
              selectedIds={selectedIds}
              copiesAtDestination={overview?.copiesAtDestination ?? []}
              loading={sessionsLoading}
              error={sessionsError}
              refreshing={refreshing}
              disabled={isRunning}
              onRetry={handleRetrySource}
              onRefresh={handleRefreshSource}
              onToggle={handleToggle}
              onSelectGroup={handleSelectGroup}
              onClear={handleClearSelection}
            />
          </ResizablePanel>
          <ResizableHandle withHandle />
          <ResizablePanel id="detail" minSize={480} className="min-h-0">
            <div className="flex h-full min-h-0 flex-col bg-background">
              <Tabs
                value={panel}
                onValueChange={(value) => {
                  if (value === "plan" || value === "history") setPanel(value);
                }}
                className="flex min-h-0 flex-1 flex-col gap-0"
              >
                <div className="flex shrink-0 items-center border-b border-border/70 px-4 py-2">
                  <TabsList className="h-8 rounded-md bg-muted/70 p-0.5">
                    <TabsTrigger value="plan" className="h-7 flex-none px-3 text-[12px]">
                      Plan
                    </TabsTrigger>
                    <TabsTrigger value="history" className="h-7 flex-none px-3 text-[12px]">
                      History
                    </TabsTrigger>
                  </TabsList>
                </div>
                <TabsContent
                  value="plan"
                  className="flex min-h-0 flex-1 flex-col overflow-hidden"
                >
                  <PlanView
                    sourceAgent={sourceAgent}
                    targetAgent={targetAgent}
                    overview={overview}
                    overviewLoading={overviewQuery.isPending}
                    overviewFetching={overviewQuery.isFetching}
                    overviewError={overviewError}
                    onRetryOverview={handleRetryOverview}
                    selectedCount={selectedIds.size}
                    phase={phase}
                    runningStatus={runningStatus}
                    plan={plan}
                    report={report}
                    verification={verification}
                    errorMessage={actionError}
                    errorRetryKind={errorRetryKind}
                    onRetryError={handleRetryError}
                    onPreview={() => void handlePreview()}
                    onVerify={() => void handleVerify()}
                    onDiscard={invalidatePlan}
                    onExecute={(currentPlan) => void handleExecute(currentPlan)}
                    onResetFinished={invalidatePlan}
                    onRequestRestore={setPendingRestore}
                    onOpenHistory={() => setPanel("history")}
                  />
                </TabsContent>
                <TabsContent
                  value="history"
                  className="flex min-h-0 flex-1 flex-col overflow-hidden"
                >
                  <HistoryView
                    jobs={overview?.jobs ?? []}
                    backups={overview?.backups ?? []}
                    loading={overviewQuery.isPending}
                    error={overviewError}
                    onRetry={handleRetryOverview}
                    targetAgent={targetAgent}
                    busy={isBusy || restoringId !== null}
                    restoringId={restoringId}
                    onRequestRestore={setPendingRestore}
                  />
                </TabsContent>
              </Tabs>
            </div>
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>

      <AlertDialog
        open={pendingRestore !== null}
        onOpenChange={(open) => {
          if (!open) setPendingRestore(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle className="text-[15px] font-semibold">
              Restore this backup over the live {AGENT_LABEL[targetAgent]} store?
            </AlertDialogTitle>
            <AlertDialogDescription className="text-[12.5px] leading-relaxed">
              {pendingRestore
                ? `Restores ${basename(pendingRestore.backupPath)} (${pendingRestore.sessionCount} session rows). Quit ${AGENT_LABEL[targetAgent]} first; Berth refuses to restore while it runs. The current state is kept as a pre-restore backup.`
                : ""}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel size="sm">Cancel</AlertDialogCancel>
            <AlertDialogAction
              size="sm"
              variant="destructive"
              onClick={() => {
                if (pendingRestore) void handleRestore(pendingRestore);
              }}
            >
              Restore backup
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
