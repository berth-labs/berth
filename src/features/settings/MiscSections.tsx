import { Monitor, Moon, Sun } from "lucide-react";
import {
  BadgePill,
  Callout,
  LoadingState,
  PathText,
  StatusDot,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useAppInfo, useMigrationOverview } from "@/lib/queries";
import type { AppPreferences } from "@/lib/types";
import { SettingsSection, errorMessage } from "./SettingsShared";

export function AppearanceSection({
  preferences,
  saving,
  onUpdate,
}: {
  preferences: AppPreferences;
  saving: boolean;
  onUpdate: (patch: Partial<AppPreferences>) => void;
}) {
  return (
    <SettingsSection title="Appearance">
      <div className="flex flex-wrap items-start justify-between gap-3 px-3.5 py-3">
        <div className="min-w-0 space-y-0.5">
          <div className="text-[13px] leading-snug font-medium text-foreground">Theme</div>
          <p className="text-[11.5px] leading-relaxed text-muted-foreground">
            Choose how Berth looks. System follows this Mac’s appearance.
          </p>
        </div>
        <ToggleGroup
          type="single"
          value={preferences.theme}
          onValueChange={(value) => {
            if (value !== "system" && value !== "light" && value !== "dark") return;
            if (value !== preferences.theme) onUpdate({ theme: value });
          }}
          variant="outline"
          size="sm"
          aria-label="Theme"
          className="shrink-0"
        >
          <ToggleGroupItem
            value="system"
            disabled={saving}
            className="gap-1.5 px-2.5 text-[12px]"
            title="Follow the system appearance"
          >
            <Monitor className="size-3.5" aria-hidden />
            System
          </ToggleGroupItem>
          <ToggleGroupItem
            value="light"
            disabled={saving}
            className="gap-1.5 px-2.5 text-[12px]"
            title="Always use the light appearance"
          >
            <Sun className="size-3.5" aria-hidden />
            Light
          </ToggleGroupItem>
          <ToggleGroupItem
            value="dark"
            disabled={saving}
            className="gap-1.5 px-2.5 text-[12px]"
            title="Always use the dark appearance"
          >
            <Moon className="size-3.5" aria-hidden />
            Dark
          </ToggleGroupItem>
        </ToggleGroup>
      </div>
    </SettingsSection>
  );
}

export function WriterSection() {
  const overview = useMigrationOverview("claude-code", "opencode");
  const writer = overview.data?.writerStatus ?? null;

  return (
    <SettingsSection title="Writer" className="divide-y divide-border/70">
      {overview.isLoading ? (
        <LoadingState label="Checking the OpenCode writer…" className="min-h-[96px]" />
      ) : overview.isError ? (
        <div className="p-3">
          <Callout
            tone="error"
            title="Could not check writer status"
            action={
              <Button variant="outline" size="xs" onClick={() => void overview.refetch()}>
                Retry
              </Button>
            }
          >
            {errorMessage(overview.error)}
          </Callout>
        </div>
      ) : writer ? (
        <div className="space-y-2 px-3.5 py-3">
          <div className="flex flex-wrap items-center gap-2">
            <StatusDot tone={writer.isReady ? "success" : "error"} />
            <span className="text-[13px] font-medium text-foreground">Built-in OpenCode writer</span>
            <BadgePill tone={writer.isReady ? "success" : "error"}>
              {writer.isReady ? "Ready" : "Not ready"}
            </BadgePill>
            <span className="ml-auto text-[11.5px] text-muted-foreground" title="Writer version">
              Writer version{" "}
              <span className="font-mono text-foreground/80">{writer.writerVersion}</span>
            </span>
          </div>
          <p className="selectable text-[12px] leading-relaxed text-muted-foreground">
            {writer.detail || "No writer details reported."}
          </p>
          {overview.data?.destinationPath && (
            <div className="flex min-w-0 items-center gap-1.5 text-[11.5px] text-muted-foreground">
              <span className="shrink-0">Destination</span>
              <PathText
                path={overview.data.destinationPath}
                className="min-w-0 flex-1 text-[11.5px] text-muted-foreground"
              />
            </div>
          )}
        </div>
      ) : (
        <div className="px-3.5 py-3 text-[12.5px] leading-relaxed text-muted-foreground">
          No OpenCode database found yet. Other destinations are checked from Migration.
        </div>
      )}
      <div className="px-3.5 py-2.5 text-[11.5px] leading-relaxed text-muted-foreground">
        The built-in writer writes in a single transaction after a verified backup, so a failed
        migration never leaves partial data behind.
      </div>
    </SettingsSection>
  );
}

export function AboutSection() {
  const appInfoQuery = useAppInfo();
  const info = appInfoQuery.data;

  return (
    <SettingsSection title="About" className="divide-y divide-border/70">
      <div className="flex items-center justify-between gap-4 px-3.5 py-3">
        <div className="text-[13px] font-medium text-foreground">Version</div>
        {appInfoQuery.isLoading ? (
          <Skeleton className="h-4 w-16" />
        ) : appInfoQuery.isError ? (
          <Button variant="ghost" size="xs" onClick={() => void appInfoQuery.refetch()}>
            Retry
          </Button>
        ) : (
          <span className="font-mono text-[12px] text-muted-foreground selectable">
            {info?.version ?? "—"}
          </span>
        )}
      </div>
      <div className="flex items-start justify-between gap-4 px-3.5 py-3">
        <div className="shrink-0 text-[13px] font-medium text-foreground">Index database</div>
        <div className="min-w-0 flex-1 text-right">
          {appInfoQuery.isLoading ? (
            <Skeleton className="ml-auto h-4 w-2/3" />
          ) : appInfoQuery.isError ? (
            <span className="text-[11.5px] text-muted-foreground">
              Could not read storage details.
            </span>
          ) : info?.indexDatabasePath ? (
            <PathText
              path={info.indexDatabasePath}
              className="text-[11.5px] text-muted-foreground"
              selectable
            />
          ) : (
            <span className="text-[11.5px] text-muted-foreground">—</span>
          )}
        </div>
      </div>
    </SettingsSection>
  );
}
