import { Minus, Plus } from "lucide-react";
import type { ReactNode } from "react";
import { SectionHeading } from "@/components/app/PageHeader";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function SettingsSection({
  title,
  count,
  actions,
  children,
  className,
}: {
  title: string;
  count?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className="space-y-1.5">
      <SectionHeading title={title} count={count} actions={actions} />
      <div className={cn("overflow-hidden rounded-lg border border-border/80 bg-card", className)}>
        {children}
      </div>
    </section>
  );
}

export function NumberStepper({
  value,
  min,
  max,
  onChange,
  disabled = false,
  label,
  valueLabel,
  decreaseLabel,
  increaseLabel,
  valueClassName,
  className,
}: {
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
  disabled?: boolean;
  label: string;
  valueLabel: string;
  decreaseLabel: string;
  increaseLabel: string;
  valueClassName?: string;
  className?: string;
}) {
  const clamp = (next: number) => Math.min(max, Math.max(min, next));
  return (
    <div
      className={cn("inline-flex shrink-0 items-center gap-1", className)}
      role="group"
      aria-label={label}
    >
      <Button
        type="button"
        variant="outline"
        size="icon-xs"
        onClick={() => onChange(clamp(value - 1))}
        disabled={disabled || value <= min}
        aria-label={decreaseLabel}
        title={decreaseLabel}
      >
        <Minus className="size-3" />
      </Button>
      <span
        className={cn(
          "px-1 text-center text-[12.5px] tabular-nums whitespace-nowrap text-foreground",
          valueClassName,
        )}
        aria-live="polite"
        title={valueLabel}
      >
        {valueLabel}
      </span>
      <Button
        type="button"
        variant="outline"
        size="icon-xs"
        onClick={() => onChange(clamp(value + 1))}
        disabled={disabled || value >= max}
        aria-label={increaseLabel}
        title={increaseLabel}
      >
        <Plus className="size-3" />
      </Button>
    </div>
  );
}
