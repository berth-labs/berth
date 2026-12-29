import type { LucideIcon } from "lucide-react";
import { AlertTriangle, CheckCircle2, Info, Loader2, XCircle } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";
import { abbreviatePath } from "@/lib/format";

export type Tone = "success" | "warning" | "error" | "info" | "neutral";

const toneStyles: Record<Tone, { shell: string; icon: string; Icon: LucideIcon }> = {
  success: { shell: "border-emerald-600/20 bg-emerald-500/10", icon: "text-emerald-600 dark:text-emerald-400", Icon: CheckCircle2 },
  warning: { shell: "border-amber-600/25 bg-amber-500/10", icon: "text-amber-600 dark:text-amber-400", Icon: AlertTriangle },
  error: { shell: "border-red-600/25 bg-red-500/10", icon: "text-red-600 dark:text-red-400", Icon: XCircle },
  info: { shell: "border-sky-600/20 bg-sky-500/10", icon: "text-sky-600 dark:text-sky-400", Icon: Info },
  neutral: { shell: "border-border bg-muted/60", icon: "text-muted-foreground", Icon: Info },
};

export function Callout({
  tone = "info",
  title,
  children,
  action,
  className,
  icon,
}: {
  tone?: Tone;
  title?: string;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
  icon?: LucideIcon;
}) {
  const style = toneStyles[tone];
  const Icon = icon ?? style.Icon;
  return (
    <div className={cn("flex items-start gap-2.5 rounded-lg border px-3 py-2.5 text-[13px]", style.shell, className)} role={tone === "error" ? "alert" : undefined}>
      <Icon className={cn("mt-0.5 size-4 shrink-0", style.icon)} />
      <div className="min-w-0 flex-1 space-y-0.5">
        {title && <div className="font-medium text-foreground">{title}</div>}
        {children && <div className="text-[12.5px] leading-relaxed text-foreground/85">{children}</div>}
      </div>
      {action && <div className="shrink-0 self-center">{action}</div>}
    </div>
  );
}

export function StatusDot({ tone = "neutral", className }: { tone?: Tone; className?: string }) {
  const color =
    tone === "success"
      ? "bg-emerald-500"
      : tone === "warning"
        ? "bg-amber-500"
        : tone === "error"
          ? "bg-red-500"
          : tone === "info"
            ? "bg-sky-500"
            : "bg-muted-foreground/50";
  return <span className={cn("inline-block size-1.5 shrink-0 rounded-full", color, className)} aria-hidden />;
}

export function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      className={cn(
        "inline-flex h-5 min-w-5 items-center justify-center rounded border border-border bg-card px-1 font-sans text-[10px] font-medium text-muted-foreground shadow-[0_1px_0_rgba(0,0,0,0.04)]",
        className,
      )}
    >
      {children}
    </kbd>
  );
}

export function EmptyState({
  icon: Icon,
  title,
  message,
  action,
  className,
}: {
  icon?: LucideIcon;
  title: string;
  message?: string;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex h-full min-h-[180px] flex-col items-center justify-center gap-2 px-6 text-center", className)}>
      {Icon && (
        <div className="mb-1 flex size-10 items-center justify-center rounded-full border border-border bg-card text-muted-foreground">
          <Icon className="size-4.5" />
        </div>
      )}
      <div className="text-[14px] font-medium text-foreground">{title}</div>
      {message && <p className="max-w-[360px] text-[12.5px] leading-relaxed text-muted-foreground">{message}</p>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}

export function LoadingState({ label = "Loading…", className }: { label?: string; className?: string }) {
  return (
    <div className={cn("flex h-full min-h-[140px] items-center justify-center gap-2 text-[12.5px] text-muted-foreground", className)}>
      <Loader2 className="size-4 animate-spin" />
      <span>{label}</span>
    </div>
  );
}

export function InlineSpinner({ className }: { className?: string }) {
  return <Loader2 className={cn("size-3.5 animate-spin", className)} />;
}

export function PathText({
  path,
  mono = true,
  className,
  selectable = true,
}: {
  path: string;
  mono?: boolean;
  className?: string;
  selectable?: boolean;
}) {
  return (
    <span
      title={path}
      className={cn("block min-w-0 truncate", mono && "font-mono text-[11.5px]", selectable && "selectable", className)}
    >
      {abbreviatePath(path)}
    </span>
  );
}

export function PathChip({ path, className }: { path: string; className?: string }) {
  return (
    <span
      title={path}
      className={cn(
        "inline-flex h-6 max-w-[200px] items-center gap-1 rounded-md border border-border bg-card px-1.5 text-[11.5px] text-muted-foreground",
        className,
      )}
    >
      <svg viewBox="0 0 24 24" className="size-3 shrink-0" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
        <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" />
      </svg>
      <span className="truncate">{path.split("/").filter(Boolean).pop() ?? path}</span>
    </span>
  );
}

export function StatCell({
  value,
  label,
  tone,
  className,
}: {
  value: string | number;
  label: string;
  tone?: Tone;
  className?: string;
}) {
  return (
    <div className={cn("min-w-0", className)}>
      <div className="flex items-center gap-1.5 font-mono text-[19px] font-semibold leading-tight tabular-nums text-foreground">
        {tone && <StatusDot tone={tone} />}
        {value}
      </div>
      <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">{label}</div>
    </div>
  );
}

export function BadgePill({
  children,
  tone = "neutral",
  className,
  title,
}: {
  children: ReactNode;
  tone?: Tone;
  className?: string;
  title?: string;
}) {
  const toneClass =
    tone === "success"
      ? "border-emerald-600/20 bg-emerald-500/10 text-emerald-800 dark:text-emerald-300"
      : tone === "warning"
        ? "border-amber-600/25 bg-amber-500/10 text-amber-800 dark:text-amber-300"
        : tone === "error"
          ? "border-red-600/25 bg-red-500/10 text-red-800 dark:text-red-300"
          : tone === "info"
            ? "border-sky-600/20 bg-sky-500/10 text-sky-800 dark:text-sky-300"
            : "border-border bg-muted/70 text-muted-foreground";
  return (
    <span
      title={title}
      className={cn("inline-flex h-5 shrink-0 items-center gap-1 rounded px-1.5 text-[10.5px] font-medium", toneClass, className)}
    >
      {children}
    </span>
  );
}
