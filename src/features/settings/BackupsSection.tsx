import { useState } from "react";
import { toast } from "sonner";
import { PathText } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { api } from "@/lib/api";
import { useAppInfo } from "@/lib/queries";
import type { AppPreferences } from "@/lib/types";
import { useAppStore } from "@/stores/app";
import { NumberStepper, SettingsSection, errorMessage } from "./SettingsShared";

export function BackupsSection({
  preferences,
  saving,
  onUpdate,
}: {
  preferences: AppPreferences;
  saving: boolean;
  onUpdate: (patch: Partial<AppPreferences>) => void;
}) {
  const appInfoQuery = useAppInfo();
  const setRoute = useAppStore((s) => s.setRoute);
  const [picking, setPicking] = useState(false);

  const defaultBackupDirectory = appInfoQuery.data?.defaultBackupDirectory ?? null;
  const backupDirectory = preferences.backupDirectory ?? defaultBackupDirectory;
  const retention = preferences.backupRetentionCount;
  const disabled = saving || picking;

  const handleChoose = async () => {
    if (disabled) return;
    setPicking(true);
    try {
      const chosen = await api.pickPath(true);
      if (chosen && chosen !== backupDirectory) {
        onUpdate({ backupDirectory: chosen });
      }
    } catch (error) {
      toast.error("Could not choose backup folder", { description: errorMessage(error) });
    } finally {
      setPicking(false);
    }
  };

  return (
    <SettingsSection title="Backups" className="divide-y divide-border/70">
      <div className="space-y-2 px-3.5 py-3">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="min-w-0 space-y-0.5">
            <div className="text-[13px] leading-snug font-medium text-foreground">Backup folder</div>
            <p className="text-[11.5px] leading-relaxed text-muted-foreground">
              Where verified copies are stored before a migration changes a destination.
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void handleChoose()}
              disabled={disabled}
              title="Choose backup folder"
            >
              Choose…
            </Button>
            {preferences.backupDirectory !== null && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => onUpdate({ backupDirectory: null })}
                disabled={disabled}
                title="Use the default backup folder"
              >
                Use Default
              </Button>
            )}
          </div>
        </div>
        <div className="rounded-md border border-border/70 bg-background/50 px-2.5 py-1.5">
          {preferences.backupDirectory === null && appInfoQuery.isLoading ? (
            <Skeleton className="h-4 w-2/3" />
          ) : backupDirectory ? (
            <PathText
              path={backupDirectory}
              className="text-[11.5px] text-muted-foreground"
              selectable
            />
          ) : (
            <div className="flex items-center gap-2">
              <span className="text-[11.5px] text-muted-foreground">
                Default backup folder unavailable.
              </span>
              {appInfoQuery.isError && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => void appInfoQuery.refetch()}
                >
                  Retry
                </Button>
              )}
            </div>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-start justify-between gap-3 px-3.5 py-3">
        <div className="min-w-0 space-y-0.5">
          <div className="text-[13px] leading-snug font-medium text-foreground">Retention</div>
          <p className="text-[11.5px] leading-relaxed text-muted-foreground">
            Older backups are removed after newer verified backups are saved.
          </p>
        </div>
        <NumberStepper
          value={retention}
          min={1}
          max={100}
          onChange={(value) => {
            if (value !== retention) onUpdate({ backupRetentionCount: value });
          }}
          disabled={saving}
          label="Backup retention"
          valueLabel={`Keep the newest ${retention} ${retention === 1 ? "backup" : "backups"}`}
          decreaseLabel="Decrease backup retention"
          increaseLabel="Increase backup retention"
          valueClassName="min-w-[188px]"
          className="mt-0.5"
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5">
        <p className="max-w-[480px] text-[11.5px] leading-relaxed text-muted-foreground">
          Each migration verifies a backup before writing anything. If verification fails, the backup
          is restored automatically.
        </p>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => setRoute("migration")}
          title="View backups in Migration"
        >
          View backups in Migration
        </Button>
      </div>
    </SettingsSection>
  );
}
