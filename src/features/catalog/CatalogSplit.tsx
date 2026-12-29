import type { ReactNode } from "react";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";

// The layout and virtualization primitives expect ResizeObserver. Provide a minimal
// no-op fallback in headless or legacy environments so the workbench still renders.
if (typeof window !== "undefined" && typeof window.ResizeObserver === "undefined") {
  class ResizeObserverFallback {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  (window as unknown as { ResizeObserver: unknown }).ResizeObserver = ResizeObserverFallback;
}

export function CatalogSplit({
  mainMin,
  inspectorDefault = 340,
  inspectorMin = 280,
  inspectorMax = 480,
  children,
  inspector,
}: {
  mainMin: number;
  inspectorDefault?: number;
  inspectorMin?: number;
  inspectorMax?: number;
  children: ReactNode;
  inspector: ReactNode;
}) {
  return (
    <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
      <ResizablePanel minSize={mainMin} className="min-h-0 min-w-0">
        {children}
      </ResizablePanel>
      <ResizableHandle className="bg-border/80 transition-colors hover:bg-primary/40" />
      <ResizablePanel
        defaultSize={inspectorDefault}
        minSize={inspectorMin}
        maxSize={inspectorMax}
        className="min-h-0 min-w-0"
      >
        {inspector}
      </ResizablePanel>
    </ResizablePanelGroup>
  );
}
