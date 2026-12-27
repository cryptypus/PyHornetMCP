import React, { useMemo, useRef, useState } from "react";

interface VirtualListProps<T> {
  items: T[];
  rowHeight: number;
  overscan?: number;
  className?: string;
  emptyState?: React.ReactNode;
  getKey: (item: T, index: number) => string | number;
  renderRow: (item: T, index: number) => React.ReactNode;
}

/**
 * Lightweight fixed-row-height virtualizer for rendering large process, module,
 * variable, string, and log lists smoothly without mounting thousands of DOM nodes.
 */
export function VirtualList<T>({
  items,
  rowHeight,
  overscan = 8,
  className = "",
  emptyState,
  getKey,
  renderRow,
}: VirtualListProps<T>) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(420);

  const handleScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    setScrollTop(el.scrollTop);
    if (el.clientHeight !== viewportHeight && el.clientHeight > 0) {
      setViewportHeight(el.clientHeight);
    }
  };

  const { start, end, totalHeight, offsetY } = useMemo(() => {
    const total = items.length * rowHeight;
    const s = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
    const visibleCount = Math.ceil(viewportHeight / rowHeight) + overscan * 2;
    const e = Math.min(items.length, s + visibleCount);
    return {
      start: s,
      end: e,
      totalHeight: total,
      offsetY: s * rowHeight,
    };
  }, [items.length, rowHeight, scrollTop, viewportHeight, overscan]);

  if (items.length === 0) {
    return <div className={className}>{emptyState ?? null}</div>;
  }

  const slice = items.slice(start, end);

  return (
    <div
      ref={(node) => {
        containerRef.current = node;
        if (node && node.clientHeight > 0 && node.clientHeight !== viewportHeight) {
          setViewportHeight(node.clientHeight);
        }
      }}
      onScroll={handleScroll}
      className={`overflow-y-auto relative ${className}`}
    >
      <div style={{ height: totalHeight, position: "relative" }}>
        <div style={{ transform: `translateY(${offsetY}px)` }}>
          {slice.map((item, idx) => {
            const realIndex = start + idx;
            return (
              <div key={getKey(item, realIndex)} style={{ height: rowHeight }}>
                {renderRow(item, realIndex)}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
