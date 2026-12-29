import { CheckCircle2, Loader2, RefreshCw } from "lucide-react";
import { BadgePill, Callout, EmptyState, StatusDot, type Tone } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Skeleton } from "@/components/ui/skeleton";
import { shortHash } from "@/features/catalog/catalog-utils";
import { HarnessChip } from "@/features/catalog/HarnessMatrix";
import { plural } from "@/lib/format";
import type { SkillMigrationPreview, SkillMigrationPreviewItem } from "@/lib/types";
import { cn } from "@/lib/utils";
import { previewStats } from "./skills-utils";

const ACTION_META: Record<SkillMigrationPreviewItem["action"], { label: string; tone: Tone }> = {
  create: { label: "Create", tone: "success" },
  adopt: { label: "Adopt", tone: "info" },
  conflict: { label: "Conflict", tone: "warning" },
  skip: { label: "Skip", tone: "neutral" },
};

export function SkillMigrateDialog({
  open,
  onOpenChange,
  loading,
  retrying,
  error,
  onRetry,
  preview,
  pending,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  loading: boolean;
  retrying: boolean;
  error: string | null;
  onRetry: () => void;
  preview: SkillMigrationPreview | null;
  pending: boolean;
  onConfirm: () => void;
}) {
  const stats = preview ? previewStats(preview) : null;
  const confirmDisabled = pending || loading || Boolean(error) || !preview || preview.totalValid === 0;

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!pending) onOpenChange(next);
      }}
    >
      <DialogContent className="gap-0 p-0 sm:max-w-[640px]" showCloseButton={false}>
        <DialogHeader className="gap-1 border-b border-border/70 px-5 pt-4 pb-3">
          <DialogTitle className="text-[15px] leading-tight font-semibold tracking-[-0.01em]">
            Migrate skills
          </DialogTitle>
          <DialogDescription className="text-[12.5px] leading-relaxed text-muted-foreground">
            Review what will be created before migrating. Conflicting copies are not overwritten and stay in
            their harness folders.
          </DialogDescription>
        </DialogHeader>

        <div className="max-h-[440px] min-h-[180px] overflow-y-auto px-5 py-4">
          {loading ? (
            <div className="space-y-3" aria-busy="true">
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                {Array.from({ length: 4 }).map((_, index) => (
                  <Skeleton key={index} className="h-[58px] rounded-md" />
                ))}
              </div>
              <Skeleton className="h-4 w-28" />
              <div className="space-y-2">
                {Array.from({ length: 3 }).map((_, index) => (
                  <Skeleton key={index} className="h-12 w-full rounded-md" />
                ))}
              </div>
              <div className="flex items-center justify-center gap-2 pt-1 text-[12px] text-muted-foreground">
                <Loader2 className="size-3.5 animate-spin" />
                Preparing migration preview…
              </div>
            </div>
          ) : error ? (
            <Callout
              tone="error"
              title="Couldn't prepare the migration preview"
              action={
                <Button
                  variant="outline"
                  size="xs"
                  onClick={onRetry}
                  disabled={retrying}
                  className="h-6 px-2 text-[11px]"
                >
                  <RefreshCw className={cn("size-3", retrying && "animate-spin")} />
                  Retry
                </Button>
              }
            >
              {error}
            </Callout>
          ) : !preview || !stats ? null : preview.items.length === 0 ? (
            <EmptyState
              icon={CheckCircle2}
              title="Nothing to migrate"
              message="No unmanaged skills were found for this selection."
              className="min-h-[180px]"
            />
          ) : (
            <div className="space-y-4">
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                <PreviewStat label="Will create" value={stats.willCreate} tone="success" />
                <PreviewStat
                  label="Adopt copies"
                  value={stats.adoptHarnesses}
                  tone="info"
                  suffix={stats.adoptHarnesses === 1 ? "harness" : "harnesses"}
                />
                <PreviewStat label="Conflicts skipped" value={stats.conflicts} tone="warning" />
                <PreviewStat label="Broken links skipped" value={stats.brokenLinks} tone="neutral" />
              </div>

              {stats.conflicts > 0 ? (
                <Callout tone="warning" title="Conflicting copies are not overwritten" className="px-2.5 py-2">
                  {plural(stats.conflicts, "skill")} with differing copies will stay in place for manual review.
                </Callout>
              ) : null}

              {stats.brokenLinks > 0 ? (
                <p className="text-[11.5px] leading-relaxed text-muted-foreground">
                  {plural(stats.brokenLinks, "broken link")} skipped. Dangling symlinks point to missing folders
                  and cannot be migrated.
                </p>
              ) : null}

              <div>
                <div className="mb-1.5 flex items-center justify-between gap-2">
                  <h3 className="text-[10.5px] font-semibold tracking-wider text-muted-foreground/80 uppercase">
                    Preview
                  </h3>
                  <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
                    {plural(preview.items.length, "skill")}
                  </span>
                </div>
                <ul className="divide-y divide-border/60 rounded-md border border-border/70 bg-card/40">
                  {preview.items.map((item) => (
                    <PreviewItemRow key={item.name} item={item} />
                  ))}
                </ul>
              </div>
            </div>
          )}
        </div>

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
            disabled={confirmDisabled}
            onClick={onConfirm}
          >
            {pending ? <Loader2 className="size-3.5 animate-spin" /> : null}
            {pending ? "Migrating…" : "Migrate valid skills"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function PreviewStat({
  label,
  value,
  tone,
  suffix,
}: {
  label: string;
  value: number;
  tone: Tone;
  suffix?: string;
}) {
  return (
    <div className="rounded-md border border-border/70 bg-card/70 px-2.5 py-2">
      <div className="flex items-baseline gap-1.5">
        <span className="font-mono text-[18px] font-semibold leading-none tabular-nums text-foreground">
          {value}
        </span>
        {suffix ? <span className="text-[10.5px] text-muted-foreground">{suffix}</span> : null}
      </div>
      <div className="mt-1.5 flex items-center gap-1.5 text-[10.5px] text-muted-foreground">
        <StatusDot tone={tone} />
        <span>{label}</span>
      </div>
    </div>
  );
}

function PreviewItemRow({ item }: { item: SkillMigrationPreviewItem }) {
  const meta = ACTION_META[item.action];
  return (
    <li className={cn("px-3 py-2.5", item.action === "conflict" && "bg-amber-500/[0.05]")}>
      <div className="flex items-center gap-2">
        <span className="truncate text-[12.5px] font-medium text-foreground" title={item.name}>
          {item.name}
        </span>
        <BadgePill tone={meta.tone}>{meta.label}</BadgePill>
        <span className="ml-auto shrink-0 font-mono text-[10.5px] tabular-nums text-muted-foreground">
          {plural(item.harnesses.length, "harness", "harnesses")}
        </span>
      </div>
      {item.detail ? (
        <div className="mt-0.5 text-[11.5px] leading-relaxed text-muted-foreground">{item.detail}</div>
      ) : null}
      <div className="mt-1.5 flex flex-wrap items-center gap-1">
        {item.harnesses.map((harness) => (
          <HarnessChip key={harness} harness={harness} short />
        ))}
      </div>
      {item.sources.length > 0 ? (
        <div className="mt-1.5 space-y-0.5">
          {item.sources.map((source, index) => (
            <div
              key={`${source.harness}:${source.path}:${index}`}
              className="flex items-center gap-1.5 text-[10.5px] text-muted-foreground"
            >
              <HarnessChip harness={source.harness} short className="h-[18px] px-1 text-[10px]" />
              <span className="min-w-0 flex-1 font-mono break-all" title={source.path}>
                {source.path}
              </span>
              {source.contentHash ? (
                <span className="shrink-0 font-mono" title={`Content hash ${source.contentHash}`}>
                  {shortHash(source.contentHash)}
                </span>
              ) : null}
              {!source.valid ? <BadgePill tone="error" className="h-[18px] px-1 text-[9.5px]">Invalid</BadgePill> : null}
            </div>
          ))}
        </div>
      ) : null}
    </li>
  );
}
