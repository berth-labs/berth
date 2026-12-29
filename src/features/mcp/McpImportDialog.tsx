import { Loader2 } from "lucide-react";
import { BadgePill, Callout } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { HarnessChip } from "@/features/catalog/HarnessMatrix";
import { MaskedConfigBlock } from "@/features/catalog/MaskedConfigBlock";
import { plural } from "@/lib/format";
import type { HarnessApp, UnmanagedMcpView } from "@/lib/types";
import { ScopeBadge, TransportBadge } from "./McpBits";
import { summarizeScopes } from "./mcp-utils";

export function McpImportDialog({
  open,
  onOpenChange,
  servers,
  installedHarnesses,
  pending,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  servers: UnmanagedMcpView[];
  installedHarnesses: HarnessApp[];
  pending: boolean;
  error: string | null;
  onConfirm: (names: string[]) => void;
}) {
  const names = servers.map((server) => server.name);
  const installedSet = new Set(installedHarnesses);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!pending) onOpenChange(next);
      }}
    >
      <DialogContent className="gap-0 p-0 sm:max-w-[580px]" showCloseButton={false}>
        <DialogHeader className="gap-1 border-b border-border/70 px-5 pt-4 pb-3">
          <DialogTitle className="text-[15px] leading-tight font-semibold tracking-[-0.01em]">
            Import MCP servers
          </DialogTitle>
          <DialogDescription className="text-[12.5px] leading-relaxed text-muted-foreground">
            Importing adds a managed catalog entry using the real configuration and enables it only for harnesses
            where it was found.
          </DialogDescription>
        </DialogHeader>

        <div className="max-h-[400px] overflow-y-auto px-5">
          {servers.length === 0 ? (
            <div className="py-8 text-center text-[12.5px] text-muted-foreground">Nothing to import.</div>
          ) : (
            <ul className="divide-y divide-border/60">
              {servers.map((server) => (
                <li key={server.name} className="space-y-1.5 py-3">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[13px] font-medium text-foreground" title={server.name}>
                      {server.name}
                    </span>
                    <TransportBadge transport={server.transport} />
                    {server.hasVariants ? (
                      <BadgePill tone="warning" title="Found with different configuration across harnesses">
                        Config differs by harness
                      </BadgePill>
                    ) : null}
                    <span className="ml-auto shrink-0 font-mono text-[10.5px] tabular-nums text-muted-foreground">
                      {plural(server.scopes.length, "scope")}
                    </span>
                  </div>
                  <div className="truncate font-mono text-[11px] text-muted-foreground" title={`${server.transport} · ${server.preview}`}>
                    {server.transport} · {server.preview}
                  </div>
                  <div className="flex flex-wrap items-center gap-1">
                    {server.harnesses.map((harness) => (
                      <HarnessChip
                        key={harness}
                        harness={harness}
                        short
                        className={!installedSet.has(harness) ? "opacity-50" : undefined}
                        title={
                          installedSet.has(harness)
                            ? undefined
                            : `${harness} · Not detected on this Mac`
                        }
                      />
                    ))}
                    {summarizeScopes(server.scopes).map((scope) => (
                      <ScopeBadge key={scope.key} scope={scope} label={scope.label} title={scope.title} />
                    ))}
                  </div>
                  <MaskedConfigBlock
                    config={server.maskedConfig}
                    compact
                    ariaLabel={`Masked configuration for ${server.name}`}
                  />
                </li>
              ))}
            </ul>
          )}
        </div>

        {error ? (
          <div className="px-5 pt-3">
            <Callout tone="error" title="Import failed">
              {error}
            </Callout>
          </div>
        ) : null}

        <DialogFooter className="gap-2 border-t border-border/70 px-5 py-3 sm:justify-end">
          <Button
            variant="outline"
            size="sm"
            className="h-7 text-[12px]"
            disabled={pending}
            onClick={() => onOpenChange(false)}
          >
            Cancel
          </Button>
          <Button
            size="sm"
            className="h-7 text-[12px]"
            disabled={pending || servers.length === 0}
            onClick={() => onConfirm(names)}
          >
            {pending ? <Loader2 className="size-3.5 animate-spin" /> : null}
            {pending ? "Importing…" : `Import ${plural(servers.length, "server")}`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
