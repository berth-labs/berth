import { RefreshCw } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { toast } from "sonner";
import { AgentLogo } from "@/components/app/AgentLogo";
import {
  BadgePill,
  Callout,
  LoadingState,
  PathText,
} from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api } from "@/lib/api";
import { useInstallations, useRefreshIndex } from "@/lib/queries";
import {
  AGENT_KINDS,
  AGENT_LABEL,
  type AgentInstallation,
  type AgentKind,
  type AppPreferences,
  type PathOverrides,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app";
import { SettingsSection, errorMessage } from "./SettingsShared";

interface LocationConfig {
  key: keyof PathOverrides;
  directories: boolean;
  placeholder: string;
}

const LOCATION_CONFIG: Record<AgentKind, LocationConfig> = {
  "claude-code": {
    key: "claudeCodeRoot",
    directories: true,
    placeholder: "~/.claude",
  },
  opencode: {
    key: "openCodeDatabase",
    directories: false,
    placeholder: "~/.local/share/opencode/opencode.db",
  },
  zcode: {
    key: "zcodeDatabase",
    directories: false,
    placeholder: "~/.zcode/cli/db/db.sqlite",
  },
  codex: {
    key: "codexHome",
    directories: true,
    placeholder: "~/.codex",
  },
  antigravity: {
    key: "antigravityConversations",
    directories: true,
    placeholder: "~/.gemini/antigravity/conversations",
  },
};

function AgentLocationRow({
  installation,
  preferences,
  saving,
  onPathOverrideChange,
}: {
  installation: AgentInstallation;
  preferences: AppPreferences;
  saving: boolean;
  onPathOverrideChange: (key: keyof PathOverrides, value: string | null) => void;
}) {
  const config = LOCATION_CONFIG[installation.agent];
  const override = preferences.pathOverrides[config.key];
  const [value, setValue] = useState(override ?? "");
  const [focused, setFocused] = useState(false);
  const [picking, setPicking] = useState(false);
  const skipBlurCommit = useRef(false);

  useEffect(() => {
    if (!focused && !saving) setValue(override ?? "");
  }, [override, focused, saving]);

  const disabled = saving || picking;

  const commit = (raw: string) => {
    if (disabled) return;
    const trimmed = raw.trim();
    const next = trimmed.length > 0 ? trimmed : null;
    if (next !== override) onPathOverrideChange(config.key, next);
  };

  const handleBlur = () => {
    setFocused(false);
    if (skipBlurCommit.current) {
      skipBlurCommit.current = false;
      return;
    }
    commit(value);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      event.currentTarget.blur();
    } else if (event.key === "Escape") {
      event.preventDefault();
      skipBlurCommit.current = true;
      setValue(override ?? "");
      event.currentTarget.blur();
    }
  };

  const handlePick = async () => {
    if (disabled) return;
    setPicking(true);
    try {
      const chosen = await api.pickPath(config.directories);
      if (chosen && chosen !== override) {
        setValue(chosen);
        onPathOverrideChange(config.key, chosen);
      }
    } catch (error) {
      toast.error("Could not choose location", { description: errorMessage(error) });
    } finally {
      setPicking(false);
    }
  };

  const handleReset = () => {
    if (disabled || override === null) return;
    setValue("");
    onPathOverrideChange(config.key, null);
  };

  const status = installation.status;
  const statusLabel =
    status.kind === "available" ? "Available" : status.kind === "unreadable" ? "Unreadable" : "Not found";
  const statusTone = status.kind === "available" ? "success" : status.kind === "unreadable" ? "error" : "neutral";
  const hasOverride = override !== null;
  const displayPath = installation.storePath ?? installation.rootPath;

  return (
    <div className="space-y-2.5 px-3.5 py-3">
      <div className="flex items-start gap-2.5">
        <AgentLogo agent={installation.agent} size={18} className="mt-0.5 shrink-0" />
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[13px] font-medium text-foreground">
              {AGENT_LABEL[installation.agent]}
            </span>
            <BadgePill tone={statusTone}>{statusLabel}</BadgePill>
            {hasOverride && <BadgePill tone="info">Custom location</BadgePill>}
          </div>
          <div className="selectable text-[11.5px] leading-relaxed text-muted-foreground">
            {installation.detail || "No details reported."}
          </div>
          {status.kind === "unreadable" && (
            <div className="selectable text-[11.5px] leading-relaxed text-destructive">
              {status.reason}
            </div>
          )}
          {displayPath ? (
            <PathText path={displayPath} className="text-[11.5px] text-muted-foreground" selectable />
          ) : (
            <div className="text-[11.5px] text-muted-foreground">No location detected.</div>
          )}
        </div>
      </div>
      <div className="pl-[28px]">
        <div className="flex items-center gap-1.5">
          <Input
            id={`location-${installation.agent}`}
            value={value}
            onChange={(event) => setValue(event.target.value)}
            onFocus={() => setFocused(true)}
            onBlur={handleBlur}
            onKeyDown={handleKeyDown}
            placeholder={config.placeholder}
            aria-label={`${AGENT_LABEL[installation.agent]} location`}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            disabled={disabled}
            className="h-8 flex-1 font-mono text-[12px] md:text-[12px]"
          />
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void handlePick()}
            disabled={disabled}
            title={`Choose ${AGENT_LABEL[installation.agent]} location`}
          >
            Change…
          </Button>
          {hasOverride && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={handleReset}
              disabled={disabled}
              title={`Use the default ${AGENT_LABEL[installation.agent]} location`}
            >
              Use Default
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

export function AgentsSection({
  preferences,
  saving,
  onPathOverrideChange,
}: {
  preferences: AppPreferences;
  saving: boolean;
  onPathOverrideChange: (key: keyof PathOverrides, value: string | null) => void;
}) {
  const installationsQuery = useInstallations();
  const refresh = useRefreshIndex();
  const isRefreshing = useAppStore((s) => s.isRefreshing);
  const scanning = refresh.isPending || isRefreshing;

  const installations = useMemo(() => {
    const list = installationsQuery.data ?? [];
    return [...list].sort((a, b) => AGENT_KINDS.indexOf(a.agent) - AGENT_KINDS.indexOf(b.agent));
  }, [installationsQuery.data]);

  const hasRows = !installationsQuery.isLoading && !installationsQuery.isError && installations.length > 0;

  return (
    <SettingsSection title="Agent locations" className="divide-y divide-border/70">
      {installationsQuery.isLoading ? (
        <LoadingState label="Scanning agent locations…" className="min-h-[120px]" />
      ) : installationsQuery.isError ? (
        <div className="p-3">
          <Callout
            tone="error"
            title="Could not load agent locations"
            action={
              <Button variant="outline" size="xs" onClick={() => refresh.mutate()} disabled={scanning}>
                <RefreshCw className={cn("size-3", scanning && "animate-spin")} />
                Scan now
              </Button>
            }
          >
            {errorMessage(installationsQuery.error)}
          </Callout>
        </div>
      ) : installations.length === 0 ? (
        <div className="flex flex-col items-center gap-2 px-3.5 py-6 text-center">
          <div className="text-[12.5px] text-muted-foreground">
            No agent locations have been scanned yet.
          </div>
          <Button variant="outline" size="sm" onClick={() => refresh.mutate()} disabled={scanning}>
            <RefreshCw className={cn("size-3.5", scanning && "animate-spin")} />
            Scan now
          </Button>
        </div>
      ) : (
        installations.map((installation) => (
          <AgentLocationRow
            key={installation.agent}
            installation={installation}
            preferences={preferences}
            saving={saving}
            onPathOverrideChange={onPathOverrideChange}
          />
        ))
      )}
      {hasRows && (
        <div className="px-3.5 py-2.5 text-[11.5px] leading-relaxed text-muted-foreground">
          Leave a location empty to find the agent automatically. A new location is scanned as soon as it is set.
        </div>
      )}
    </SettingsSection>
  );
}
