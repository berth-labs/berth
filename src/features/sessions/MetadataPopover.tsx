import { Braces } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { formatJson } from "./sessionUtils";

/** Read-only pretty-printed metadata behind a compact `{}` button. Hidden when empty. */
export function MetadataPopover({ metadata }: { metadata: Record<string, unknown> }) {
  if (!metadata || Object.keys(metadata).length === 0) return null;
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          className="size-5 shrink-0 text-muted-foreground hover:text-foreground"
          aria-label="Message metadata"
          title="Message metadata"
        >
          <Braces className="size-3" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" sideOffset={4} className="w-[420px] max-w-[calc(100vw-24px)] p-2.5">
        <div className="mb-1.5 text-[12px] font-medium text-foreground">Message metadata</div>
        <pre className="max-h-[272px] selectable overflow-auto whitespace-pre rounded-md border border-border/70 bg-muted/35 p-2 font-mono text-[11.5px] leading-[1.5] text-foreground">
          {formatJson(metadata)}
        </pre>
      </PopoverContent>
    </Popover>
  );
}
