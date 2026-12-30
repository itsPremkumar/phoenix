"use client";

import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useScrollParent } from "@/components/hooks/use-scroll-parent";

type VirtualizedRowsProps<T> = {
  rows: readonly T[];
  renderRow: (row: T) => ReactNode;
  getItemKey: (index: number) => string | number;
  estimateSize: () => number;
  overscan: number;
  marker: "subagent" | "thread";
  waitForScrollParent?: boolean;
};

/**
 * Window rows against the nearest existing scroll parent.
 *
 * Both callers sit partway down a parent-owned scroller, so the list's offset
 * is measured after every commit. Keeping the measurement and fallback path in
 * one place prevents either list from silently losing rows when no scroller is
 * available.
 */
export function VirtualizedRows<T>({
  rows,
  renderRow,
  getItemKey,
  estimateSize,
  overscan,
  marker,
  waitForScrollParent = false,
}: VirtualizedRowsProps<T>) {
  const listRef = useRef<HTMLDivElement>(null);
  const scrollElement = useScrollParent(listRef);
  const [scrollMargin, setScrollMargin] = useState(0);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollElement ?? null,
    estimateSize,
    overscan,
    scrollMargin,
    getItemKey,
  });

  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list || !scrollElement) return;
    const margin =
      list.getBoundingClientRect().top -
      scrollElement.getBoundingClientRect().top +
      scrollElement.scrollTop;
    setScrollMargin((previous) => (Math.abs(previous - margin) < 0.5 ? previous : margin));
  }, [renderRow, rows, scrollElement]);

  if (waitForScrollParent && scrollElement === undefined) return null;
  if (scrollElement === null) {
    return <div ref={listRef}>{rows.map(renderRow)}</div>;
  }

  const rowMarker =
    marker === "subagent" ? { "data-subagent-rows": "" } : { "data-thread-rows": "" };
  return (
    <div
      ref={listRef}
      {...rowMarker}
      style={{
        height: `${virtualizer.getTotalSize() - scrollMargin}px`,
        position: "relative",
        width: "100%",
      }}
    >
      {virtualizer.getVirtualItems().map((virtualRow) => {
        const row = rows[virtualRow.index];
        if (row === undefined) return null;
        return (
          <div
            key={virtualRow.key}
            data-index={virtualRow.index}
            ref={virtualizer.measureElement}
            className="pb-1"
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              transform: `translateY(${virtualRow.start - scrollMargin}px)`,
            }}
          >
            {renderRow(row)}
          </div>
        );
      })}
    </div>
  );
}
