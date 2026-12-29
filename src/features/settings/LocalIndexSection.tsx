import { ChevronRight, RotateCcw } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import {
  BadgePill,
  Callout,
  InlineSpinner,
  StatusDot,
  type Tone,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { api } from "@/lib/api";
import { absoluteDateTime, relativeTime } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { SettingsSection, errorMessage } from "./SettingsShared";

type IndexAction = "start" | "stop" | "restart" | "reindex";

const STATUS_LABEL: Record<string, string> = {
  healthy: "Context Index is running",
  starting: "Context Index is starting",
  stopped: "Context Index is stopped",
  failed: "Context Index failed",
};

const STATUS_TONE: Record<string, Tone> = {
  healthy: "success",
  starting: "info",
  stopped: "neutral",
  failed: "error",
};

export function LocalIndexSection() {
  const indexHealth = useAppStore((s) => s.indexHealth);
  const setIndexHealth = useAppStore((s) => s.setIndexHealth);
  const [busy, setBusy] = useState<IndexAction | null>(null);
  const [logOpen, setLogOpen] = useState(false);

  const run = async (action: IndexAction) => {
    if (busy) return;
    setBusy(action);
    try {
      if (action === "reindex") {
        await api.reindexContextIndex();
        toast.success("Sessions published to the local index");
      } else {
        const request =
          action === "start"
            ? api.startContextIndex
            : action === "stop"
              ? api.stopContextIndex
              : api.restartContextIndex;
        const health = await request();
        setIndexHealth(health);
      }
    } catch (error) {
      const title =
        action === "start"
          ? "Could not start the local index"
          : action === "stop"
            ? "Could not stop the local index"
            : action === "restart"
              ? "Could not restart the local index"
              : "Reindex failed";
      toast.error(title, { description: errorMessage(error) });
    } finally {
      setBusy(null);
    }
  };

  const status = indexHealth?.status ?? "stopped";
  const tone = STATUS_TONE[status] ?? "neutral";
  const statusLabel = STATUS_LABEL[status] ?? "Context Index is stopped";

  return (
    <SettingsSection title="Local index" className="divide-y divide-border/70">
      {!indexHealth ? (
        <div className="px-3.5 py-4 text-[12.5px] text-muted-foreground">
          Local index status is not available yet. Refresh the index from the sidebar to check again.
        </div>
      ) : (
        <>
          <div className="space-y-2.5 px-3.5 py-3">
            <div className="flex flex-wrap items-center gap-2">
              <StatusDot tone={tone} />
              <span className="text-[13px] font-medium text-foreground">{statusLabel}</span>
              <BadgePill tone={tone}>{status}</BadgePill>
            </div>

            {indexHealth.status === "failed" ? (
              <Callout tone="error" title="Local index failed">
                <span className="selectable">
                  {indexHealth.detail || "The local Context Index stopped unexpectedly."}
                </span>
              </Callout>
            ) : (
              <p className="selectable text-[12px] leading-relaxed text-muted-foreground">
                {indexHealth.detail || "No status detail reported."}
              </p>
            )}

            <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-muted-foreground">
              {indexHealth.apiHost && (
                <span className="inline-flex items-center gap-1.5">
                  API host
                  <span className="font-mono text-[11.5px] text-foreground/80 selectable">
                    {indexHealth.apiHost}
                  </span>
                </span>
              )}
              {indexHealth.lastIngestAt && (
                <span title={absoluteDateTime(indexHealth.lastIngestAt)}>
                  Last ingest {relativeTime(indexHealth.lastIngestAt)}
                </span>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void run("start")}
                disabled={busy !== null}
              >
                {busy === "start" && <InlineSpinner />}
                Start
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void run("stop")}
                disabled={busy !== null}
              >
                {busy === "stop" && <InlineSpinner />}
                Stop
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void run("restart")}
                disabled={busy !== null}
              >
                {busy === "restart" && <InlineSpinner />}
                Restart
              </Button>
              <Button
                type="button"
                size="sm"
                className="ml-auto"
                onClick={() => void run("reindex")}
                disabled={busy !== null}
                title="Publish all sessions to the local index again"
              >
                {busy === "reindex" ? (
                  <InlineSpinner />
                ) : (
                  <RotateCcw className="size-3.5" />
                )}
                Reindex
              </Button>
            </div>
          </div>

          <div className="px-3.5 py-2.5">
            <Collapsible open={logOpen} onOpenChange={setLogOpen}>
              <CollapsibleTrigger asChild>
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  className="-ml-1.5 text-[12px] text-muted-foreground hover:text-foreground"
                  title="Show or hide the local index log"
                >
                  <ChevronRight
                    className={cn(
                      "size-3.5 transition-transform duration-150",
                      logOpen && "rotate-90",
                    )}
                  />
                  Log
                </Button>
              </CollapsibleTrigger>
              <CollapsibleContent className="mt-2">
                <div className="max-h-[180px] overflow-auto rounded-md border border-border/70 bg-background/60 p-2.5 font-mono text-[11px] leading-relaxed break-words whitespace-pre-wrap selectable">
                  {indexHealth.logExcerpt || (
                    <span className="text-muted-foreground">No log output yet.</span>
                  )}
                </div>
              </CollapsibleContent>
            </Collapsible>
          </div>
        </>
      )}
    </SettingsSection>
  );
}
