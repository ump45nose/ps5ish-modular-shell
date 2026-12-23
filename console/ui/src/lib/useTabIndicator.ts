import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

export interface TabIndicatorRect {
  x: number;
  w: number;
  ready: boolean;
}

const EMPTY_RECT: TabIndicatorRect = { x: 0, w: 0, ready: false };

function readRect(el: HTMLElement | null | undefined): TabIndicatorRect {
  if (!el) return EMPTY_RECT;
  return { x: el.offsetLeft, w: el.offsetWidth, ready: true };
}

function sameRect(a: TabIndicatorRect, b: TabIndicatorRect): boolean {
  return a.ready === b.ready && a.x === b.x && a.w === b.w;
}

/**
 * Measures active (and optional focused) tab button's local unscaled
 * offsetLeft/offsetWidth inside its positioned flex container. Using local
 * layout metrics instead of motion's cross-element `layoutId` avoids FLIP
 * drift/snapping inside Stage's CSS scale().
 */
export function useTabIndicator(activeIndex: number, depsKey = "", focusIndex?: number | null) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const itemRefs = useRef<(HTMLElement | null)[]>([]);
  const [rect, setRect] = useState<TabIndicatorRect>(EMPTY_RECT);
  const [focusRect, setFocusRect] = useState<TabIndicatorRect>(EMPTY_RECT);

  const measure = useCallback(() => {
    const nextActive = readRect(itemRefs.current[activeIndex]);
    if (nextActive.ready) {
      setRect((prev) => (sameRect(prev, nextActive) ? prev : nextActive));
    }
    if (focusIndex !== undefined) {
      const nextFocus =
        focusIndex !== null && focusIndex >= 0 ? readRect(itemRefs.current[focusIndex]) : EMPTY_RECT;
      setFocusRect((prev) => (sameRect(prev, nextFocus) ? prev : nextFocus));
    }
  }, [activeIndex, focusIndex]);

  useLayoutEffect(() => {
    measure();
  }, [measure, depsKey]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    let raf = 0;
    const schedule = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(measure);
    };
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(schedule) : null;
    ro?.observe(container);
    const fonts = (document as Document & { fonts?: FontFaceSet }).fonts;
    fonts?.ready.then(schedule).catch(() => {});
    window.addEventListener("resize", schedule);
    return () => {
      cancelAnimationFrame(raf);
      ro?.disconnect();
      window.removeEventListener("resize", schedule);
    };
  }, [measure]);

  const setItemRef = useCallback((index: number) => {
    return (el: HTMLElement | null) => {
      itemRefs.current[index] = el;
    };
  }, []);

  return { containerRef, setItemRef, rect, focusRect };
}
