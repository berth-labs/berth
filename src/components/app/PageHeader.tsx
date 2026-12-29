import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Compact workbench toolbar used at the top of every screen. Height is 44px and the left
 * portion doubles as the window drag region; interactive controls are marked `no-drag`.
 */
export function PageToolbar({
  title,
  subtitle,
  actions,
  children,
  className,
}: {
  title?: string;
  subtitle?: string;
  actions?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div
      data-tauri-drag-region
      className={cn(
        "drag-region flex h-11 shrink-0 items-center gap-3 border-b border-border/70 bg-background px-4",
        className,
      )}
    >
      {title && (
        <div className="no-drag flex min-w-0 items-baseline gap-2.5">
          <h1 className="truncate text-[15px] font-semibold tracking-[-0.01em] text-foreground">{title}</h1>
          {subtitle && <span className="truncate text-[12px] text-muted-foreground">{subtitle}</span>}
        </div>
      )}
      {children && <div className="no-drag flex min-w-0 flex-1 items-center gap-2">{children}</div>}
      {actions && <div className="no-drag ml-auto flex shrink-0 items-center gap-1.5">{actions}</div>}
    </div>
  );
}

export function SectionHeading({ title, count, actions }: { title: string; count?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="flex h-8 items-center gap-2 px-1">
      <h2 className="text-[12px] font-semibold text-foreground">{title}</h2>
      {count !== undefined && <span className="font-mono text-[11px] tabular-nums text-muted-foreground">{count}</span>}
      <div className="ml-auto flex items-center gap-1">{actions}</div>
    </div>
  );
}

export function Panel({ children, className, padded = true }: { children: ReactNode; className?: string; padded?: boolean }) {
  return (
    <div className={cn("rounded-lg border border-border/80 bg-card", padded && "p-3", className)}>{children}</div>
  );
}
