import { useEffect, useRef, type RefObject } from "react";

export interface ScrollFocusedOptions {
  axis?: "y" | "x";
  /** Clearance margin (unscaled layout px) so .focus-ring and outer glow are never clipped. */
  margin?: number;
  instant?: boolean;
}

function isReducedMotion(el: HTMLElement): boolean {
  return Boolean(el.closest(".reduced")) || document.documentElement.classList.contains("reduced");
}

/**
 * Scrolls `container` so `target` sits comfortably inside the viewport with `margin` px
 * of clearance, accounting for any CSS transform scaling on ancestor Stage elements.
 */
export function scrollFocusedIntoView(
  container: HTMLElement | null,
  target: HTMLElement | null,
  opts: ScrollFocusedOptions = {},
): void {
  if (!container || !target) return;
  const axis = opts.axis ?? "y";
  const margin = opts.margin ?? 20;
  const cRect = container.getBoundingClientRect();
  const tRect = target.getBoundingClientRect();
  const behavior: ScrollBehavior = opts.instant || isReducedMotion(container) ? "instant" : "smooth";

  if (axis === "y") {
    if (cRect.height <= 0 || container.clientHeight <= 0) return;
    const scale = cRect.height / container.clientHeight;
    const relTop = (tRect.top - cRect.top) / scale;
    const relBottom = (tRect.bottom - cRect.top) / scale;
    const view = container.clientHeight;
    const pad = Math.min(margin, Math.max(0, (view - (relBottom - relTop)) / 2));
    let next = container.scrollTop;
    if (relTop < pad) {
      next += relTop - pad;
    } else if (relBottom > view - pad) {
      next += relBottom - (view - pad);
    } else {
      return;
    }
    const maxScroll = Math.max(0, container.scrollHeight - view);
    next = Math.max(0, Math.min(maxScroll, next));
    if (Math.abs(next - container.scrollTop) < 0.5) return;
    container.scrollTo({ top: next, behavior });
    return;
  }

  if (cRect.width <= 0 || container.clientWidth <= 0) return;
  const scale = cRect.width / container.clientWidth;
  const relLeft = (tRect.left - cRect.left) / scale;
  const relRight = (tRect.right - cRect.left) / scale;
  const view = container.clientWidth;
  const pad = Math.min(margin, Math.max(0, (view - (relRight - relLeft)) / 2));
  let next = container.scrollLeft;
  if (relLeft < pad) {
    next += relLeft - pad;
  } else if (relRight > view - pad) {
    next += relRight - (view - pad);
  } else {
    return;
  }
  const maxScroll = Math.max(0, container.scrollWidth - view);
  next = Math.max(0, Math.min(maxScroll, next));
  if (Math.abs(next - container.scrollLeft) < 0.5) return;
  container.scrollTo({ left: next, behavior });
}

export interface UseScrollFocusedOptions {
  axis?: "y" | "x";
  margin?: number;
  /** When false, suppresses scrolling (e.g. when focus is in another pane or modal). */
  active?: boolean;
  /** When this key changes (e.g. switching settings category), resets scroll to 0 immediately. */
  resetKey?: string | number | null;
}

/**
 * Automatically keeps the focused child (`[data-focus-item="true"]`) within `containerRef`
 * visible with safe clearance whenever `focusKey` changes. Skips jump on initial mount.
 */
export function useScrollFocused(
  containerRef: RefObject<HTMLElement | null>,
  focusKey: string | number | null | undefined,
  opts: UseScrollFocusedOptions = {},
): void {
  const { axis = "y", margin = 20, active = true, resetKey } = opts;
  const mountedRef = useRef(false);
  const prevResetRef = useRef(resetKey);

  useEffect(() => {
    if (prevResetRef.current === resetKey) return;
    prevResetRef.current = resetKey;
    const container = containerRef.current;
    if (!container) return;
    if (axis === "y") container.scrollTop = 0;
    else container.scrollLeft = 0;
  }, [containerRef, resetKey, axis]);

  useEffect(() => {
    if (!mountedRef.current) {
      mountedRef.current = true;
      return;
    }
    if (!active) return;
    const container = containerRef.current;
    if (!container) return;
    const target = container.querySelector<HTMLElement>('[data-focus-item="true"]');
    scrollFocusedIntoView(container, target, { axis, margin });
  }, [containerRef, focusKey, active, axis, margin]);
}
