import { Copy, FileText, FolderOpen, X } from "lucide-react";
import { toast } from "sonner";
import { AgentLogo } from "@/components/app/AgentLogo";
import {
  BadgePill,
  Callout,
  EmptyState,
  PathText,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Skeleton } from "@/components/ui/skeleton";
import { api } from "@/lib/api";
import { absoluteDateTime, filesSize } from "@/lib/format";
import { useContextPreview } from "@/lib/queries";
import {
  AGENT_LABEL,
  type ContextCopyResult,
  type ContextFile,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { CONTEXT_KIND_LABEL, isCopyableInstruction } from "./contextMeta";

const SCROLL_CONTENT_BLOCK = "[&_[data-slot=scroll-area-viewport]>div]:block!";
const SKELETON_WIDTHS = ["w-2/3", "w-full", "w-11/12", "w-4/5", "w-full", "w-3/5", "w-1/2"];

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function ContextPreview({
  file,
  copyResult,
  copyError,
  onDismissCopyResult,
  onDismissCopyError,
  onCopyToProject,
}: {
  file: ContextFile | null;
  copyResult: ContextCopyResult | null;
  copyError: string | null;
  onDismissCopyResult: () => void;
  onDismissCopyError: () => void;
  onCopyToProject: (file: ContextFile) => void;
}) {
  const previewQuery = useContextPreview(file?.path ?? null, file?.kind ?? null);

  if (!file) {
    return (
      <EmptyState
        icon={FileText}
        title="Select a file"
        message="Choose a context file from the list to preview its contents."
        className="h-full"
      />
    );
  }

  const preview = previewQuery.data;
  const copyable = isCopyableInstruction(file);
  const sensitive = file.kind === "settings" || file.kind === "configuration";

  const handleReveal = async () => {
    try {
      await api.revealPath(file.path);
    } catch (error) {
      toast.error("Could not reveal file in Finder", { description: errorMessage(error) });
    }
  };

  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col">
      <div className="shrink-0 space-y-2.5 px-5 pt-4 pb-3">
        <div className="flex flex-wrap items-start justify-between gap-2.5">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-1.5">
              <h2
                className="min-w-0 truncate text-[17px] font-semibold tracking-[-0.01em]"
                title={file.path}
              >
                {file.displayName}
              </h2>
              <BadgePill>{CONTEXT_KIND_LABEL[file.kind]}</BadgePill>
              {file.agent && (
                <BadgePill>
                  <AgentLogo agent={file.agent} size={11} />
                  {AGENT_LABEL[file.agent]}
                </BadgePill>
              )}
              {sensitive && (
                <BadgePill
                  tone="neutral"
                  title="Settings and configuration values can contain credentials, so only keys and types are shown."
                >
                  Values hidden
                </BadgePill>
              )}
            </div>
            <PathText
              path={file.path}
              className="mt-1.5 text-[12px] text-muted-foreground"
              selectable
            />
            <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-[11.5px] text-muted-foreground">
              <span>
                {file.modifiedAt
                  ? `Modified ${absoluteDateTime(file.modifiedAt)}`
                  : "Modified date unknown"}
              </span>
              <span aria-hidden>·</span>
              <span>{filesSize(file.sizeBytes)}</span>
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            {copyable && (
              <Button
                size="sm"
                onClick={() => onCopyToProject(file)}
                title="Copy to project…"
              >
                <Copy className="size-3.5" />
                Copy to project…
              </Button>
            )}
            <Button
              variant="outline"
              size="icon-sm"
              onClick={() => void handleReveal()}
              title="Reveal in Finder"
              aria-label="Reveal in Finder"
            >
              <FolderOpen className="size-3.5" />
            </Button>
          </div>
        </div>

        {copyResult && (
          <Callout
            tone="success"
            action={
              <Button
                variant="ghost"
                size="icon-xs"
                onClick={onDismissCopyResult}
                aria-label="Dismiss copy result"
                title="Dismiss"
              >
                <X className="size-3" />
              </Button>
            }
          >
            <div className="break-words">
              Copied to{" "}
              <span className="font-mono text-[12px] break-all selectable">{copyResult.destination}</span>.
            </div>
            {copyResult.previousVersionBackup && (
              <div className="mt-0.5 break-words">
                The previous version was kept as a backup at{" "}
                <span className="font-mono text-[12px] break-all selectable">
                  {copyResult.previousVersionBackup}
                </span>
                .
              </div>
            )}
          </Callout>
        )}

        {copyError && (
          <Callout
            tone="error"
            title="Copy failed"
            action={
              <Button
                variant="ghost"
                size="icon-xs"
                onClick={onDismissCopyError}
                aria-label="Dismiss copy error"
                title="Dismiss"
              >
                <X className="size-3" />
              </Button>
            }
          >
            <span className="break-words selectable">{copyError}</span>
          </Callout>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col gap-1.5 px-5 pb-4">
        {previewQuery.isLoading ? (
          <div
            className="flex-1 space-y-2.5 rounded-md border border-border/80 bg-card p-4"
            role="status"
            aria-label="Loading preview"
          >
            {SKELETON_WIDTHS.map((width, index) => (
              <Skeleton key={index} className={cn("h-3.5", width)} />
            ))}
          </div>
        ) : previewQuery.isError ? (
          <Callout
            tone="error"
            title="Could not load preview"
            action={
              <Button variant="outline" size="xs" onClick={() => void previewQuery.refetch()}>
                Retry
              </Button>
            }
          >
            {errorMessage(previewQuery.error)}
          </Callout>
        ) : preview && !preview.isReadable ? (
          <Callout tone="warning" title="Preview not available">
            This file cannot be shown as text. Use Reveal in Finder to inspect it directly.
          </Callout>
        ) : preview ? (
          <>
            <ScrollArea
              className={cn(
                "min-h-0 flex-1 rounded-md border border-border/80 bg-card",
                SCROLL_CONTENT_BLOCK,
              )}
            >
              <pre className="selectable p-3.5 font-mono text-[12px] leading-[1.55] break-words whitespace-pre-wrap text-foreground">
                {preview.text || (
                  <span className="text-muted-foreground">This file is empty.</span>
                )}
              </pre>
            </ScrollArea>
            {preview.truncated && (
              <div className="shrink-0 text-[11.5px] text-muted-foreground">
                Showing the first 200 KB.
              </div>
            )}
          </>
        ) : null}
      </div>
    </div>
  );
}
