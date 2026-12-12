import { useCallback, useEffect, useRef, useState } from "preact/hooks";

interface VirtualWindowOptions {
  count: number;
  rowHeight: number | ((index: number) => number);
  threshold?: number;
  overscan?: number;
}

function heightAt(rowHeight: VirtualWindowOptions["rowHeight"], index: number): number {
  return typeof rowHeight === "function" ? rowHeight(index) : rowHeight;
}

function offsetOf(rowHeight: VirtualWindowOptions["rowHeight"], index: number): number {
  if (typeof rowHeight === "number") return index * rowHeight;

  let offset = 0;
  for (let i = 0; i < index; i += 1) offset += rowHeight(i);
  return offset;
}

function rangeFor(
  rowHeight: VirtualWindowOptions["rowHeight"],
  count: number,
  scrollTop: number,
  viewportHeight: number,
  overscan: number,
) {
  if (typeof rowHeight === "number") {
    const visible = Math.ceil(viewportHeight / rowHeight);
    const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
    return { start, end: Math.min(count, start + visible + overscan * 2) };
  }

  let start = 0;
  let offset = 0;
  while (start < count && offset + heightAt(rowHeight, start) < scrollTop) {
    offset += heightAt(rowHeight, start);
    start += 1;
  }
  start = Math.max(0, start - overscan);

  let end = start;
  let endOffset = offsetOf(rowHeight, start);
  const limit = scrollTop + viewportHeight;
  while (end < count && (endOffset < limit || end - start < overscan * 2)) {
    endOffset += heightAt(rowHeight, end);
    end += 1;
  }

  return { start, end: Math.min(count, end + overscan) };
}

/**
 * Tiny fixed/known-row virtualization for internal browser pages.
 * Keeps long history/download lists cheap without pulling a list library.
 */
export function useVirtualWindow<T extends HTMLElement = HTMLElement>({
  count,
  rowHeight,
  threshold = 240,
  overscan = 8,
}: VirtualWindowOptions) {
  const containerRef = useRef<T>(null);
  const enabled = count > threshold;
  const [range, setRange] = useState({ start: 0, end: Math.min(count, threshold) });

  const recalculate = useCallback(() => {
    if (!enabled) {
      setRange((previous) =>
        previous.start === 0 && previous.end === count ? previous : { start: 0, end: count },
      );
      return;
    }

    const element = containerRef.current;
    if (!element) return;

    const next = rangeFor(rowHeight, count, element.scrollTop, element.clientHeight, overscan);
    setRange((previous) =>
      previous.start === next.start && previous.end === next.end ? previous : next,
    );
  }, [count, enabled, overscan, rowHeight]);

  useEffect(() => {
    recalculate();
    window.addEventListener("resize", recalculate);
    return () => window.removeEventListener("resize", recalculate);
  }, [recalculate]);

  return {
    containerRef,
    enabled,
    start: enabled ? range.start : 0,
    end: enabled ? range.end : count,
    before: enabled ? offsetOf(rowHeight, range.start) : 0,
    after: enabled ? Math.max(0, offsetOf(rowHeight, count) - offsetOf(rowHeight, range.end)) : 0,
    onScroll: recalculate,
  };
}
