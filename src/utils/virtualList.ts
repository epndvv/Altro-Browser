import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";

const THRESHOLD = 240;
const OVERSCAN = 8;

export function rangeFor(offsets: Float64Array, scrollTop: number, viewportHeight: number) {
  // На точной границе оставляем верхнюю строку видимой, как при дробной прокрутке.
  function lowerBound(y: number) {
    let low = 0, high = offsets.length;
    while (low < high) {
      const mid = Math.floor((low + high) / 2);
      if (offsets[mid] < y) low = mid + 1;
      else high = mid;
    }
    return low;
  }
  const start = Math.max(0, lowerBound(scrollTop) - 1 - OVERSCAN);
  const end = Math.max(start + OVERSCAN * 2, lowerBound(scrollTop + viewportHeight));
  return { start, end: Math.min(offsets.length - 1, end + OVERSCAN) };
}

/** У истории и загрузок два типа строк с известной высотой. */
export function useVirtualWindow(
  rows: { type: "day" | "entry" }[],
  dayHeight: number,
  entryHeight: number,
) {
  const containerRef = useRef<HTMLElement>(null);
  const [range, setRange] = useState({ start: 0, end: THRESHOLD });
  const offsets = useMemo(() => {
    if (rows.length <= THRESHOLD) return null;
    const result = new Float64Array(rows.length + 1);
    for (let i = 0; i < rows.length; i++) {
      result[i + 1] = result[i] + (rows[i].type === "day" ? dayHeight : entryHeight);
    }
    return result;
  }, [rows, dayHeight, entryHeight]);

  const recalculate = useCallback(() => {
    const element = containerRef.current;
    if (!element || !offsets) return;
    const next = rangeFor(offsets, element.scrollTop, element.clientHeight);
    setRange((previous) =>
      previous.start === next.start && previous.end === next.end ? previous : next,
    );
  }, [offsets]);

  useLayoutEffect(() => {
    if (!offsets) return;
    recalculate();
    window.addEventListener("resize", recalculate);
    return () => window.removeEventListener("resize", recalculate);
  }, [offsets, recalculate]);

  const start = offsets ? Math.min(range.start, rows.length) : 0;
  const end = offsets ? Math.min(range.end, rows.length) : rows.length;
  return {
    containerRef,
    enabled: !!offsets,
    start,
    end,
    before: offsets ? offsets[start] : 0,
    after: offsets ? offsets[rows.length] - offsets[end] : 0,
    onScroll: offsets ? recalculate : undefined,
  };
}
