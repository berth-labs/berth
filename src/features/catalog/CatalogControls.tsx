import type { LucideIcon } from "lucide-react";
import { RefreshCw, Search, X } from "lucide-react";
import type { ReactNode } from "react";
import { HarnessLogo } from "@/components/app/AgentLogo";
import { Callout } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { HARNESS_APPS, HARNESS_LABEL, type HarnessApp } from "@/lib/types";
import { cn } from "@/lib/utils";
import { errorMessage } from "./catalog-utils";

export function SearchInput({
  value,
  onChange,
  placeholder,
  ariaLabel,
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  ariaLabel: string;
  className?: string;
}) {
  return (
    <div className={cn("relative min-w-0", className)}>
      <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
      <Input
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder={placeholder}
        aria-label={ariaLabel}
        className="h-8 rounded-md pr-7 pl-8 text-[12.5px] shadow-none md:text-[12.5px]"
      />
      {value.length > 0 && (
        <button
          type="button"
          onClick={() => onChange("")}
          aria-label="Clear search"
          title="Clear search"
          className="absolute top-1/2 right-1.5 -translate-y-1/2 rounded p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground"
        >
          <X className="size-3.5" />
        </button>
      )}
    </div>
  );
}

export function TabCount({ count }: { count: number }) {
  return (
    <span aria-hidden="true" className="font-mono text-[10.5px] font-normal tabular-nums text-muted-foreground/90">
      {count}
    </span>
  );
}

export function ShownCount({ shown, total }: { shown: number; total: number }) {
  return (
    <span
      aria-live="polite"
      className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground"
    >
      {shown} of {total} shown
    </span>
  );
}

export function HarnessFilterSelect({
  value,
  onChange,
  className,
}: {
  value: HarnessApp | "all";
  onChange: (value: HarnessApp | "all") => void;
  className?: string;
}) {
  return (
    <Select value={value} onValueChange={(next) => onChange(next as HarnessApp | "all")}>
      <SelectTrigger
        size="sm"
        aria-label="Filter by harness"
        className={cn("h-8 w-[140px] text-[12px]", className)}
      >
        <SelectValue placeholder="All harnesses" />
      </SelectTrigger>
      <SelectContent position="popper" align="end" className="min-w-[180px]">
        <SelectItem value="all" className="text-[12px]">
          All harnesses
        </SelectItem>
        {HARNESS_APPS.map((harness) => (
          <SelectItem key={harness} value={harness} className="text-[12px]">
            <HarnessLogo harness={harness} size={13} />
            {HARNESS_LABEL[harness]}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

export function CatalogErrorCallout({
  title,
  error,
  onRetry,
  retrying = false,
  className,
}: {
  title: string;
  error: unknown;
  onRetry: () => void;
  retrying?: boolean;
  className?: string;
}) {
  return (
    <Callout
      tone="error"
      title={title}
      className={className}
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
      {errorMessage(error)}
    </Callout>
  );
}

export function InspectorFrame({ children, label = "Details" }: { children: ReactNode; label?: string }) {
  return (
    <aside aria-label={label} className="flex h-full min-h-0 flex-col bg-card/65">
      {children}
    </aside>
  );
}

export function InspectorHeader({
  title,
  badges,
  onClose,
}: {
  title: string;
  badges?: ReactNode;
  onClose?: () => void;
}) {
  return (
    <div className="flex shrink-0 items-start gap-2 border-b border-border/70 px-4 py-3">
      <div className="min-w-0 flex-1 space-y-1.5">
        <h2 className="truncate text-[14px] font-semibold leading-tight tracking-[-0.01em] text-foreground" title={title}>
          {title}
        </h2>
        {badges ? <div className="flex flex-wrap items-center gap-1">{badges}</div> : null}
      </div>
      {onClose ? (
        <Button
          variant="ghost"
          size="icon-xs"
          onClick={onClose}
          aria-label="Close inspector"
          title="Close inspector"
          className="-mt-0.5 -mr-1.5 shrink-0 text-muted-foreground"
        >
          <X className="size-3.5" />
        </Button>
      ) : null}
    </div>
  );
}

export function InspectorBody({ children }: { children: ReactNode }) {
  return (
    <ScrollArea className="min-h-0 flex-1">
      <div className="space-y-4 px-4 py-3.5">{children}</div>
    </ScrollArea>
  );
}

export function InspectorSection({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="space-y-1.5">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-[10.5px] font-semibold tracking-wider text-muted-foreground/80 uppercase">{title}</h3>
        {action}
      </div>
      {children}
    </section>
  );
}

export function DetailItem({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="space-y-0.5">
      <div className="text-[11px] text-muted-foreground">{label}</div>
      <div className="text-[12.5px] break-words text-foreground">{children}</div>
    </div>
  );
}

export function MonoBox({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      className={cn(
        "selectable rounded-md border border-border/70 bg-background/70 px-2 py-1.5 font-mono text-[11px] leading-relaxed break-all text-foreground/90",
        className,
      )}
    >
      {children}
    </div>
  );
}

export function InspectorPlaceholder({
  icon: Icon,
  title,
  message,
}: {
  icon: LucideIcon;
  title: string;
  message: string;
}) {
  return (
    <InspectorFrame>
      <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
        <div className="mb-1 flex size-9 items-center justify-center rounded-full border border-border bg-card text-muted-foreground">
          <Icon className="size-4" />
        </div>
        <div className="text-[13px] font-medium text-foreground">{title}</div>
        <p className="max-w-[230px] text-[12px] leading-relaxed text-muted-foreground">{message}</p>
      </div>
    </InspectorFrame>
  );
}

export function CatalogLoadingSkeleton() {
  return (
    <div className="flex min-h-0 flex-1" aria-busy="true" aria-label="Loading catalog">
      <div className="flex min-w-0 flex-1 flex-col border-r border-border/70">
        <div className="flex h-[45px] items-center gap-2 border-b border-border/70 px-4">
          <Skeleton className="h-8 w-48 rounded-md" />
          <Skeleton className="h-8 w-44 rounded-md" />
          <Skeleton className="ml-auto h-4 w-20" />
        </div>
        <div className="flex h-10 items-center gap-3 border-b border-border/60 bg-muted/20 px-4">
          <Skeleton className="h-3 w-24" />
          <div className="ml-auto flex items-center gap-4">
            {Array.from({ length: 6 }).map((_, index) => (
              <Skeleton key={index} className="h-6 w-10 rounded-md" />
            ))}
          </div>
        </div>
        <div className="divide-y divide-border/40">
          {Array.from({ length: 7 }).map((_, index) => (
            <div key={index} className="flex h-11 items-center gap-3 px-4">
              <div className="flex-1 space-y-1.5">
                <Skeleton className="h-3 w-32" />
                <Skeleton className="h-2.5 w-48" />
              </div>
              {Array.from({ length: 6 }).map((__, cell) => (
                <Skeleton key={cell} className="h-3.5 w-6 rounded-full" />
              ))}
            </div>
          ))}
        </div>
      </div>
      <div className="hidden w-[340px] shrink-0 flex-col gap-3 p-4 md:flex">
        <Skeleton className="h-4 w-32" />
        <Skeleton className="h-3 w-44" />
        <Skeleton className="mt-1 h-24 w-full rounded-md" />
        <Skeleton className="h-3 w-24" />
        <Skeleton className="h-16 w-full rounded-md" />
      </div>
    </div>
  );
}
