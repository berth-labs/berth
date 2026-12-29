import type { ReactNode } from "react";
import { HarnessLogo } from "@/components/app/AgentLogo";
import { Switch } from "@/components/ui/switch";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { HARNESS_APPS, HARNESS_LABEL, HARNESS_SHORT, type HarnessApp } from "@/lib/types";
import { cn } from "@/lib/utils";

export const HARNESS_GRID_TEMPLATE = `minmax(0, 1fr) repeat(${HARNESS_APPS.length}, 60px)`;

export function HarnessMatrixHeader({
  installed,
  leading,
  className,
}: {
  installed: HarnessApp[];
  leading?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "grid h-10 items-stretch border-b border-border/70 bg-card/95 px-4 backdrop-blur",
        className,
      )}
      style={{ gridTemplateColumns: HARNESS_GRID_TEMPLATE }}
    >
      <div className="flex items-center text-[11px] font-medium text-muted-foreground">
        {leading ?? "Server"}
      </div>
      {HARNESS_APPS.map((harness) => {
        const available = installed.includes(harness);
        return (
          <div
            key={harness}
            title={available ? HARNESS_LABEL[harness] : `${HARNESS_LABEL[harness]} · Not detected on this Mac`}
            aria-label={available ? HARNESS_LABEL[harness] : `${HARNESS_LABEL[harness]}, not detected on this Mac`}
            className={cn(
              "flex flex-col items-center justify-center gap-0.5",
              !available && "opacity-45",
            )}
          >
            <HarnessLogo harness={harness} size={13} />
            <span className="max-w-full truncate text-[9.5px] font-medium leading-none text-muted-foreground">
              {HARNESS_SHORT[harness]}
            </span>
          </div>
        );
      })}
    </div>
  );
}

export function HarnessMatrixCell({
  itemName,
  harness,
  checked,
  installed,
  saving,
  locked = false,
  onCheckedChange,
}: {
  itemName: string;
  harness: HarnessApp;
  checked: boolean;
  installed: boolean;
  saving: boolean;
  locked?: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  const disabled = !installed || saving || locked;
  const label = `Enable ${itemName} for ${HARNESS_LABEL[harness]}`;
  const help = locked
    ? "Required by Berth"
    : !installed
      ? "Not detected on this Mac"
      : saving
        ? "Saving…"
        : label;
  return (
    <div className="flex items-center justify-center" onClick={(event) => event.stopPropagation()}>
      <Tooltip>
        <TooltipTrigger asChild>
          <span className="inline-flex" title={help}>
            <Switch
              size="sm"
              checked={checked}
              disabled={disabled}
              onCheckedChange={(next) => onCheckedChange(next)}
              aria-label={locked ? `${itemName} is required for ${HARNESS_LABEL[harness]}` : label}
              className={cn(!installed && "opacity-40", saving && "opacity-60", locked && "opacity-70")}
            />
          </span>
        </TooltipTrigger>
        <TooltipContent side="top">{help}</TooltipContent>
      </Tooltip>
    </div>
  );
}

export function HarnessChip({
  harness,
  short = true,
  className,
  title,
}: {
  harness: HarnessApp;
  short?: boolean;
  className?: string;
  title?: string;
}) {
  return (
    <span
      title={title ?? HARNESS_LABEL[harness]}
      className={cn(
        "inline-flex h-5 shrink-0 items-center gap-1 rounded border border-border/70 bg-muted/45 px-1.5 text-[10.5px] font-medium leading-none text-muted-foreground",
        className,
      )}
    >
      <HarnessLogo harness={harness} size={11} />
      <span>{short ? HARNESS_SHORT[harness] : HARNESS_LABEL[harness]}</span>
    </span>
  );
}

export function HarnessChips({
  harnesses,
  short = true,
  className,
  chipClassName,
}: {
  harnesses: HarnessApp[];
  short?: boolean;
  className?: string;
  chipClassName?: string;
}) {
  return (
    <div className={cn("flex flex-wrap items-center gap-1", className)}>
      {harnesses.map((harness) => (
        <HarnessChip key={harness} harness={harness} short={short} className={chipClassName} />
      ))}
    </div>
  );
}
