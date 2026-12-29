import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import type { AppPreferences } from "@/lib/types";
import { cn } from "@/lib/utils";
import { NumberStepper, SettingsSection } from "./SettingsShared";

export function IndexingSection({
  preferences,
  saving,
  onUpdate,
}: {
  preferences: AppPreferences;
  saving: boolean;
  onUpdate: (patch: Partial<AppPreferences>) => void;
}) {
  const interval = preferences.scanIntervalMinutes;
  return (
    <SettingsSection title="Indexing" className="divide-y divide-border/70">
      <div className="flex items-start justify-between gap-4 px-3.5 py-3">
        <div className="min-w-0 space-y-0.5">
          <Label
            htmlFor="setting-auto-refresh"
            className="text-[13px] leading-snug font-medium text-foreground"
          >
            Auto-refresh index
          </Label>
          <p
            id="setting-auto-refresh-desc"
            className="text-[11.5px] leading-relaxed text-muted-foreground"
          >
            Scan agent sources on a schedule while Berth is open.
          </p>
        </div>
        <Switch
          id="setting-auto-refresh"
          checked={preferences.autoScanEnabled}
          onCheckedChange={(checked) => onUpdate({ autoScanEnabled: checked })}
          disabled={saving}
          aria-describedby="setting-auto-refresh-desc"
          className="mt-0.5"
        />
      </div>

      <div className="flex flex-wrap items-start justify-between gap-3 px-3.5 py-3">
        <div className="min-w-0 space-y-0.5">
          <div className="text-[13px] leading-snug font-medium text-foreground">Scan interval</div>
          <p className="text-[11.5px] leading-relaxed text-muted-foreground">
            How often sources are checked while auto-refresh is on.
          </p>
        </div>
        <NumberStepper
          value={interval}
          min={1}
          max={120}
          onChange={(value) => {
            if (value !== interval) onUpdate({ scanIntervalMinutes: value });
          }}
          disabled={!preferences.autoScanEnabled || saving}
          label="Scan interval"
          valueLabel={`Every ${interval} ${interval === 1 ? "minute" : "minutes"}`}
          decreaseLabel="Decrease scan interval"
          increaseLabel="Increase scan interval"
          valueClassName="min-w-[116px]"
          className={cn("mt-0.5", !preferences.autoScanEnabled && "opacity-60")}
        />
      </div>

      <div className="flex items-start justify-between gap-4 px-3.5 py-3">
        <div className="min-w-0 space-y-0.5">
          <Label
            htmlFor="setting-show-subagents"
            className="text-[13px] leading-snug font-medium text-foreground"
          >
            Show subagents in explorer
          </Label>
          <p
            id="setting-show-subagents-desc"
            className="text-[11.5px] leading-relaxed text-muted-foreground"
          >
            Include subagent sessions under their parent in the Sessions explorer.
          </p>
        </div>
        <Switch
          id="setting-show-subagents"
          checked={preferences.showSubagentsInExplorer}
          onCheckedChange={(checked) => onUpdate({ showSubagentsInExplorer: checked })}
          disabled={saving}
          aria-describedby="setting-show-subagents-desc"
          className="mt-0.5"
        />
      </div>
    </SettingsSection>
  );
}
