import { AlertTriangle, Copy, Loader2, RotateCcw } from "lucide-react";
import { toast } from "sonner";
import type { IndexHealth } from "@/lib/types";
import { BrandMark } from "@/components/app/BrandMark";
import { Callout } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";

export function StartupLoading({ detail = "Starting UltraContext." }: { detail?: string }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 bg-background">
      <BrandMark size={52} />
      <div className="text-[15px] font-semibold tracking-[-0.01em]">Starting Berth</div>
      <div className="flex items-center gap-2 text-[12px] text-muted-foreground">
        <Loader2 className="size-3.5 animate-spin" />
        {detail}
      </div>
    </div>
  );
}

export function StartupFailed({ message, onRetry }: { message: string | null; onRetry: () => void }) {
  return (
    <div className="flex h-full items-center justify-center bg-background p-8">
      <div className="w-full max-w-[440px] space-y-4">
        <div className="flex items-center gap-2.5">
          <BrandMark size={32} />
          <div>
            <div className="text-[15px] font-semibold">Berth could not start</div>
            <div className="text-[12px] text-muted-foreground">The local database could not be opened.</div>
          </div>
        </div>
        <Callout tone="error" title="Startup error">
          <span className="selectable break-words">{message ?? "Unknown error"}</span>
        </Callout>
        <div className="flex gap-2">
          <Button size="sm" onClick={onRetry}>
            <RotateCcw className="size-3.5" />
            Retry
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              void navigator.clipboard?.writeText(message ?? "");
              toast.success("Details copied");
            }}
          >
            <Copy className="size-3.5" />
            Copy details
          </Button>
        </div>
      </div>
    </div>
  );
}

export function StartupBlocked({
  health,
  onRetry,
  busy,
}: {
  health: IndexHealth | null;
  onRetry: () => void;
  busy: boolean;
}) {
  const settingUp = health?.status === "starting";
  return (
    <div className="flex h-full items-center justify-center bg-background p-8">
      <div className="w-full max-w-[460px] space-y-4">
        <div className="flex items-center gap-3">
          <BrandMark size={40} />
          <div>
            <div className="text-[16px] font-semibold tracking-[-0.01em]">
              {settingUp ? "Setting up UltraContext" : "UltraContext unavailable"}
            </div>
            <div className="text-[12px] text-muted-foreground">Berth uses UltraContext at ~/.berth to share context across harnesses.</div>
          </div>
        </div>
        <Callout tone={settingUp ? "info" : "warning"} title={settingUp ? "Preparing" : "Setup needed"}>
          <span className="selectable break-words">{health?.detail || "UltraContext has not been checked yet."}</span>
        </Callout>
        {health?.step && health.step !== "idle" && (
          <div className="text-[11px] text-muted-foreground">
            Stage: <span className="font-mono">{health.step}</span>
          </div>
        )}
        <div className="flex gap-2">
          <Button size="sm" disabled={busy} onClick={onRetry}>
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <RotateCcw className="size-3.5" />}
            Retry
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              void navigator.clipboard?.writeText(`${health?.detail ?? ""}\n${health?.step ?? ""}`);
              toast.success("Details copied");
            }}
          >
            <Copy className="size-3.5" />
            Copy details
          </Button>
        </div>
        {health?.logExcerpt && (
          <details className="rounded-lg border border-border bg-card p-2 text-[11px]">
            <summary className="flex cursor-pointer items-center gap-1.5 text-muted-foreground">
              <AlertTriangle className="size-3.5" /> Log excerpt
            </summary>
            <pre className="selectable mt-2 max-h-40 overflow-auto whitespace-pre-wrap font-mono text-[10.5px] text-muted-foreground">
              {health.logExcerpt}
            </pre>
          </details>
        )}
      </div>
    </div>
  );
}
