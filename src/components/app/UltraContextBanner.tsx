import { useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, ChevronDown, ChevronUp, Loader2, RotateCcw, Settings2 } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { BadgePill, InlineSpinner } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { useAppStore } from "@/stores/app";
import { cn } from "@/lib/utils";

export function UltraContextBanner() {
  const indexHealth = useAppStore((s) => s.indexHealth);
  const setIndexHealth = useAppStore((s) => s.setIndexHealth);
  const setRoute = useAppStore((s) => s.setRoute);
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState<"start" | "restart" | "reindex" | null>(null);
  const [logOpen, setLogOpen] = useState(false);

  if (!indexHealth || indexHealth.status === "healthy") return null;

  const status = indexHealth.status;
  const starting = status === "starting";
  const failed = status === "failed";

  const run = async (action: "start" | "restart" | "reindex") => {
    if (busy) return;
    setBusy(action);
    try {
      if (action === "reindex") {
        await api.reindexContextIndex();
        toast.success("Publishing sessions to UltraContext");
      } else {
        const request = action === "start" ? api.startContextIndex : api.restartContextIndex;
        const health = await request();
        setIndexHealth(health);
        if (health.status === "healthy") {
          toast.success("UltraContext is ready");
          void queryClient.invalidateQueries();
        }
      }
    } catch (error) {
      toast.error("UltraContext action failed", {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div
      role="status"
      aria-live="polite"
      className={cn(
        "shrink-0 border-b",
        failed
          ? "border-destructive/25 bg-destructive/10 text-destructive"
          : "border-border/70 bg-accent/55 text-foreground",
      )}
    >
      <div className="flex min-h-10 flex-wrap items-center gap-x-2 gap-y-1 px-4 py-1.5">
        {starting ? (
          <Loader2 className="size-3.5 shrink-0 animate-spin text-primary" aria-hidden />
        ) : (
          <AlertTriangle className="size-3.5 shrink-0" aria-hidden />
        )}
        <span className="text-[12.5px] font-semibold">
          {starting
            ? "Setting up UltraContext"
            : failed
              ? "UltraContext unavailable"
              : "UltraContext is not running"}
        </span>
        <BadgePill tone="info">Required</BadgePill>
        <span
          className={cn(
            "min-w-0 flex-1 truncate text-[12px]",
            failed ? "text-destructive/85" : "text-muted-foreground",
          )}
          title={indexHealth.detail}
        >
          {indexHealth.detail || "UltraContext is required to share context across harnesses."}
        </span>
        {indexHealth.step && indexHealth.step !== "idle" && (
          <span className="hidden font-mono text-[10.5px] text-muted-foreground sm:inline">
            {indexHealth.step}
          </span>
        )}
        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            size="xs"
            variant="outline"
            className="h-7 px-2 text-[11.5px]"
            disabled={busy !== null}
            onClick={() => void run("start")}
          >
            {busy === "start" ? <InlineSpinner /> : <RotateCcw className="size-3" />}
            Retry
          </Button>
          <Button
            type="button"
            size="xs"
            variant="outline"
            className="h-7 px-2 text-[11.5px]"
            disabled={busy !== null}
            onClick={() => void run("restart")}
          >
            {busy === "restart" ? <InlineSpinner /> : <RotateCcw className="size-3" />}
            Restart
          </Button>
          <Button
            type="button"
            size="xs"
            variant="ghost"
            className={cn(
              "h-7 px-1.5 text-[11.5px]",
              failed ? "text-destructive hover:bg-destructive/10" : "text-muted-foreground",
            )}
            aria-expanded={logOpen}
            onClick={() => setLogOpen((open) => !open)}
          >
            {logOpen ? <ChevronUp className="size-3" /> : <ChevronDown className="size-3" />}
            Log
          </Button>
          <Button
            type="button"
            size="icon-xs"
            variant="ghost"
            className={cn(failed && "text-destructive hover:bg-destructive/10")}
            title="Open UltraContext settings"
            aria-label="Open UltraContext settings"
            onClick={() => setRoute("settings")}
          >
            <Settings2 className="size-3.5" />
          </Button>
        </div>
      </div>
      {logOpen && (
        <pre className="max-h-40 overflow-auto border-t border-border/50 px-4 py-2 font-mono text-[10.5px] leading-relaxed break-words whitespace-pre-wrap text-muted-foreground selectable">
          {indexHealth.logExcerpt || "No UltraContext log output yet."}
        </pre>
      )}
    </div>
  );
}
