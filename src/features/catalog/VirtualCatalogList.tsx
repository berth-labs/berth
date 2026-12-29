import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useRef, type ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Dense virtualized list used by both catalogs. A sticky header (matrix column
 * labels or bulk actions) lives inside the same scroll container so columns stay
 * aligned with the rows. When the viewport has no measurable height (headless
 * renderers), rows fall back to a plain flow so every item stays reachable.
 */
export function VirtualCatalogList<T>({
  rows,
  estimateSize,
  renderRow,
  getKey,
  header,
  empty,
  className,
  overscan = 8,
  measure,
  resetKey,
}: {
  rows: T[];
  estimateSize: (row: T, index: number) => number;
  renderRow: (row: T, index: number) => ReactNode;
  getKey: (row: T, index: number) => string | number;
  header?: ReactNode;
  empty?: ReactNode;
  className?: string;
  overscan?: number;
  measure?: (row: T, index: number) => boolean;
  resetKey?: string;
}) {
  const parentRef = useRef<HTMLDivElement | null>(null);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: (index) => estimateSize(rows[index] as T, index),
    overscan,
    getItemKey: (index) => getKey(rows[index] as T, index),
  });

  useEffect(() => {
    if (parentRef.current) parentRef.current.scrollTop = 0;
  }, [resetKey]);

  const virtualItems = virtualizer.getVirtualItems();
  const showFallback = rows.length > 0 && virtualItems.length === 0;

  return (
    <div ref={parentRef} className={cn("min-h-0 flex-1 overflow-x-hidden overflow-y-auto", className)}>
      {header ? <div className="sticky top-0 z-20 bg-card">{header}</div> : null}
      {rows.length === 0 ? empty : null}
      {rows.length > 0 && showFallback ? (
        <div>
          {rows.map((row, index) => (
            <div key={getKey(row, index)}>{renderRow(row, index)}</div>
          ))}
        </div>
      ) : null}
      {rows.length > 0 && !showFallback ? (
        <div style={{ height: virtualizer.getTotalSize(), position: "relative", width: "100%" }}>
          {virtualItems.map((item) => {
            const row = rows[item.index] as T;
            const shouldMeasure = measure ? measure(row, item.index) : false;
            const size = estimateSize(row, item.index);
            return (
              <div
                key={item.key}
                data-index={item.index}
                ref={shouldMeasure ? virtualizer.measureElement : undefined}
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  transform: `translateY(${item.start}px)`,
                  ...(shouldMeasure ? {} : { height: size }),
                }}
              >
                {renderRow(row, item.index)}
              </div>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}
