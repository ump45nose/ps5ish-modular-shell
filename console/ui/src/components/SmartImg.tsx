import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { resolveMediaUrl } from "../lib/bridge";

const MAX_MS_MEDIA_CONCURRENT = 3;
const RETRY_DELAYS_MS = [150, 400];

let activeMsMediaLoads = 0;
const msMediaWaitQueue: (() => void)[] = [];

function isMsMediaUrl(url: string): boolean {
  return /^https?:\/\/ms-media\.localhost\//i.test(url) || url.startsWith("ms-media://");
}

function pumpQueue() {
  while (activeMsMediaLoads < MAX_MS_MEDIA_CONCURRENT && msMediaWaitQueue.length > 0) {
    const next = msMediaWaitQueue.shift();
    if (next) next();
  }
}

function acquireMsMediaSlot(onGrant: () => void): () => void {
  let granted = false;
  let released = false;

  const grant = () => {
    if (released) return;
    granted = true;
    activeMsMediaLoads += 1;
    onGrant();
  };

  if (activeMsMediaLoads < MAX_MS_MEDIA_CONCURRENT) {
    grant();
  } else {
    msMediaWaitQueue.push(grant);
  }

  return () => {
    if (released) return;
    released = true;
    if (granted) {
      activeMsMediaLoads = Math.max(0, activeMsMediaLoads - 1);
      pumpQueue();
    } else {
      const idx = msMediaWaitQueue.indexOf(grant);
      if (idx >= 0) msMediaWaitQueue.splice(idx, 1);
    }
  };
}

/**
 * Resolves ms-media:// URLs and tries each source in order; renders fallback when all fail.
 * Limits concurrent ms-media:// image fetches to 3 (leaving 1 host slot for Backdrop)
 * and performs up to 2 short backoff retries on transient failures.
 */
export function SmartImg({
  srcs,
  className,
  style,
  fallback,
  alt = "",
}: {
  srcs: (string | null | undefined)[];
  className?: string;
  style?: CSSProperties;
  fallback?: ReactNode;
  alt?: string;
}) {
  const list = srcs.map((s) => resolveMediaUrl(s)).filter(Boolean) as string[];
  const key = list.join("|");
  const [i, setI] = useState(0);
  const [attempt, setAttempt] = useState(0);
  const url = list[i] ?? null;
  const queued = Boolean(url && isMsMediaUrl(url));
  const [permitted, setPermitted] = useState(!queued);
  const releaseRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    setI(0);
    setAttempt(0);
  }, [key]);

  useEffect(() => {
    if (!url) {
      setPermitted(false);
      return;
    }
    if (!isMsMediaUrl(url)) {
      setPermitted(true);
      return;
    }

    setPermitted(false);
    let cancelled = false;
    let timer: number | null = null;

    const startAcquire = () => {
      if (cancelled) return;
      releaseRef.current = acquireMsMediaSlot(() => {
        if (!cancelled) setPermitted(true);
      });
    };

    if (attempt > 0) {
      const delay = RETRY_DELAYS_MS[attempt - 1] ?? RETRY_DELAYS_MS[RETRY_DELAYS_MS.length - 1];
      timer = window.setTimeout(startAcquire, delay);
    } else {
      startAcquire();
    }

    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
      releaseRef.current?.();
      releaseRef.current = null;
    };
  }, [url, attempt]);

  if (i >= list.length || !url) return <>{fallback ?? null}</>;
  if (!permitted) return null;

  const releaseSlot = () => {
    releaseRef.current?.();
    releaseRef.current = null;
  };

  return (
    <img
      key={`${url}#${attempt}`}
      src={url}
      alt={alt}
      draggable={false}
      className={className}
      style={style}
      onLoad={releaseSlot}
      onError={() => {
        releaseSlot();
        if (queued && attempt < RETRY_DELAYS_MS.length) {
          setAttempt((a) => a + 1);
        } else {
          setAttempt(0);
          setI((n) => n + 1);
        }
      }}
    />
  );
}
