import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, Copy } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { copyText } from "./sessionUtils";

const TRUNCATION_LIMIT = 6000;

/**
 * Bordered monospace surface with a copy action, optional language label and safe truncation for
 * large tool outputs. Highlighted Markdown code passes its rehype-highlight children through.
 */
export function CodeBlock({
  text,
  language,
  highlighted,
  wrap = false,
  className,
}: {
  text: string;
  language?: string | null;
  highlighted?: ReactNode;
  wrap?: boolean;
  className?: string;
}) {
  const [expanded, setExpanded] = useState(false);
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    };
  }, []);

  const isLong = text.length > TRUNCATION_LIMIT;
  const truncated = isLong && !expanded;
  const displayText = truncated ? text.slice(0, TRUNCATION_LIMIT) : text;

  const handleCopy = async () => {
    const ok = await copyText(text, "Copied to clipboard");
    if (!ok) return;
    setCopied(true);
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1600);
  };

  return (
    <div className={cn("overflow-hidden rounded-md border border-border/80 bg-card", className)}>
      <div className="flex h-7 items-center justify-between gap-2 border-b border-border/70 bg-muted/40 pl-2.5 pr-1">
        <span className="truncate font-mono text-[10.5px] text-muted-foreground">{language ?? ""}</span>
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          className="size-5 shrink-0 text-muted-foreground hover:text-foreground"
          onClick={() => void handleCopy()}
          aria-label={copied ? "Copied" : "Copy code"}
          title="Copy code"
        >
          {copied ? (
            <Check className="size-3 text-emerald-600 dark:text-emerald-400" />
          ) : (
            <Copy className="size-3" />
          )}
        </Button>
      </div>
      <pre
        className={cn(
          "overflow-x-auto px-2.5 py-2 font-mono text-[12px] leading-[1.55] text-foreground selectable",
          wrap && "whitespace-pre-wrap break-words",
        )}
      >
        {truncated || highlighted === undefined ? (
          <code className={cn("font-mono", wrap && "whitespace-pre-wrap break-words")}>{displayText}</code>
        ) : (
          <code className={cn("hljs font-mono", wrap && "whitespace-pre-wrap break-words")}>{highlighted}</code>
        )}
      </pre>
      {isLong ? (
        <div className="flex items-center justify-between gap-2 border-t border-border/70 bg-muted/30 px-2.5 py-1.5 text-[11px] text-muted-foreground">
          <span>
            {truncated
              ? `Showing ${TRUNCATION_LIMIT.toLocaleString()} of ${text.length.toLocaleString()} characters`
              : `${text.length.toLocaleString()} characters`}
          </span>
          <button
            type="button"
            onClick={() => setExpanded((value) => !value)}
            className="shrink-0 rounded-sm px-1.5 py-0.5 text-[11px] font-medium text-primary outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {expanded ? "Show less" : `Show all ${text.length.toLocaleString()} characters`}
          </button>
        </div>
      ) : null}
    </div>
  );
}
