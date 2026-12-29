import { Check, Copy } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

async function copyText(text: string): Promise<boolean> {
  try {
    if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall through to the selection based copy below.
  }
  try {
    if (typeof document !== "undefined" && typeof document.execCommand === "function") {
      const textarea = document.createElement("textarea");
      textarea.value = text;
      textarea.style.position = "fixed";
      textarea.style.opacity = "0";
      document.body.appendChild(textarea);
      textarea.select();
      const copied = document.execCommand("copy");
      document.body.removeChild(textarea);
      return copied;
    }
  } catch {
    // Clipboard access is unavailable.
  }
  return false;
}

export function MaskedConfigBlock({
  config,
  compact = false,
  className,
  ariaLabel,
}: {
  config: string;
  compact?: boolean;
  className?: string;
  ariaLabel?: string;
}) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    };
  }, []);

  const handleCopy = async () => {
    const ok = await copyText(config);
    if (!ok) return;
    setCopied(true);
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1600);
  };

  return (
    <div
      className={cn("group relative rounded-md border border-border/80 bg-background/80", className)}
      aria-label={ariaLabel}
    >
      <Button
        type="button"
        variant="ghost"
        size="icon-xs"
        onClick={() => void handleCopy()}
        aria-label={copied ? "Copied configuration" : "Copy configuration"}
        title={copied ? "Copied" : "Copy configuration"}
        className="absolute top-1.5 right-1.5 z-10 size-6 text-muted-foreground opacity-80 transition-opacity hover:opacity-100"
      >
        {copied ? (
          <Check className="size-3.5 text-emerald-600 dark:text-emerald-400" />
        ) : (
          <Copy className="size-3.5" />
        )}
      </Button>
      <pre
        className={cn(
          "selectable overflow-auto px-2.5 py-2 pr-9 font-mono text-[11px] leading-relaxed break-words whitespace-pre-wrap text-foreground/90",
          compact ? "max-h-[104px]" : "max-h-[240px]",
        )}
      >
        {config}
      </pre>
    </div>
  );
}
