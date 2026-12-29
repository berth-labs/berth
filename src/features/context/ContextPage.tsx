import { useQueryClient } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { PageToolbar } from "@/components/app/PageHeader";
import { Button } from "@/components/ui/button";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { plural } from "@/lib/format";
import { queryKeys, useContextFiles } from "@/lib/queries";
import type { ContextCopyResult, ContextFile } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { ContextList } from "./ContextList";
import { ContextPreview } from "./ContextPreview";
import { CopyDialog } from "./CopyDialog";

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function ContextPage() {
  const queryClient = useQueryClient();
  const filesQuery = useContextFiles();
  const pendingContextFile = useAppStore((s) => s.pendingContextFile);
  const consumePendingContextFile = useAppStore((s) => s.consumePendingContextFile);

  const [search, setSearch] = useState("");
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [copyTarget, setCopyTarget] = useState<ContextFile | null>(null);
  const [copyResult, setCopyResult] = useState<ContextCopyResult | null>(null);
  const [copyError, setCopyError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const files = useMemo(() => filesQuery.data ?? [], [filesQuery.data]);

  useEffect(() => {
    if (!pendingContextFile || !filesQuery.data) return;
    const target = files.find((file) => file.path === pendingContextFile);
    consumePendingContextFile();
    if (target) {
      setSelectedPath(target.path);
      setSearch("");
      setCopyTarget(null);
      setCopyResult(null);
      setCopyError(null);
    }
  }, [pendingContextFile, filesQuery.data, files, consumePendingContextFile]);

  useEffect(() => {
    if (!filesQuery.data) return;
    if (selectedPath && !filesQuery.data.some((file) => file.path === selectedPath)) {
      setSelectedPath(null);
      setCopyResult(null);
      setCopyError(null);
    }
  }, [filesQuery.data, selectedPath]);

  const selectedFile = useMemo(
    () => files.find((file) => file.path === selectedPath) ?? null,
    [files, selectedPath],
  );

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.contextFiles }),
        queryClient.invalidateQueries({ queryKey: ["context-preview"] }),
      ]);
    } finally {
      setRefreshing(false);
    }
  };

  const handleSelect = useCallback((file: ContextFile) => {
    setSelectedPath(file.path);
    setCopyResult(null);
    setCopyError(null);
    setCopyTarget(null);
  }, []);

  const handleCopied = useCallback(
    (result: ContextCopyResult) => {
      setCopyTarget(null);
      setCopyResult(result);
      setCopyError(null);
      void queryClient.invalidateQueries({ queryKey: queryKeys.contextFiles });
    },
    [queryClient],
  );

  const handleFailed = useCallback((message: string) => {
    setCopyError(message);
  }, []);

  const busy = refreshing || filesQuery.isFetching;
  const subtitle = filesQuery.data ? `${plural(files.length, "file")} · read-only` : "Read-only";

  return (
    <div className="flex h-full flex-col">
      <PageToolbar
        title="Context Files"
        subtitle={subtitle}
        actions={
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Refresh context files"
            title="Refresh context files"
            disabled={busy}
            onClick={() => void handleRefresh()}
          >
            <RefreshCw className={cn("size-3.5", busy && "animate-spin")} />
          </Button>
        }
      />

      <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
        <ResizablePanel
          defaultSize={320}
          minSize={260}
          maxSize={380}
          className="min-w-0"
          style={{ overflow: "hidden" }}
        >
          <ContextList
            files={files}
            loading={filesQuery.isLoading}
            error={filesQuery.isError ? errorMessage(filesQuery.error) : null}
            onRetry={() => void filesQuery.refetch()}
            search={search}
            onSearchChange={setSearch}
            selectedPath={selectedFile ? selectedFile.path : null}
            onSelect={handleSelect}
            onOpenSettings={() => useAppStore.getState().setRoute("settings")}
          />
        </ResizablePanel>
        <ResizableHandle withHandle />
        <ResizablePanel className="min-w-0" style={{ overflow: "hidden" }}>
          <ContextPreview
            file={selectedFile}
            copyResult={copyResult}
            copyError={copyError}
            onDismissCopyResult={() => setCopyResult(null)}
            onDismissCopyError={() => setCopyError(null)}
            onCopyToProject={(file) => setCopyTarget(file)}
          />
        </ResizablePanel>
      </ResizablePanelGroup>

      <CopyDialog
        key={copyTarget?.path ?? "closed"}
        open={copyTarget !== null}
        source={copyTarget}
        onOpenChange={(open) => {
          if (!open) setCopyTarget(null);
        }}
        onCopied={handleCopied}
        onFailed={handleFailed}
      />
    </div>
  );
}
