import { AnimatePresence, motion } from "motion/react";
import Hls, {
  type HlsConfig,
  type Loader,
  type LoaderCallbacks,
  type LoaderConfiguration,
  type LoaderContext,
  type LoaderStats,
} from "hls.js";
import { useEffect, useRef, useState } from "react";
import { onPrepareSuspend, resolveMediaUrl } from "../lib/bridge";
import { useMotion } from "../lib/settings";
import { SmartImg } from "./SmartImg";

export type VideoState = "idle" | "loading" | "playing" | "ended" | "error";

const SEGMENT_BUDGET_BYTES = 16 * 1024 * 1024;
const BUDGET_ERROR_CODE = 413;

function parseContentRange(header: string | null): { start: number; end: number; total: number } | null {
  if (!header) return null;
  const m = /^bytes\s+(\d+)-(\d+)\/(\d+)$/i.exec(header.trim());
  if (!m) return null;
  return { start: Number(m[1]), end: Number(m[2]), total: Number(m[3]) };
}

function createBoundedRangeLoader(onBudgetExceeded: () => void) {
  return class BoundedRangeLoader implements Loader<LoaderContext> {
    context: LoaderContext | null = null;
    stats: LoaderStats;
    private controller: AbortController | null = null;

    constructor(_config: HlsConfig) {
      this.stats = {
        aborted: false,
        loaded: 0,
        retry: 0,
        total: 0,
        chunkCount: 0,
        bwEstimate: 0,
        loading: { start: 0, first: 0, end: 0 },
        parsing: { start: 0, end: 0 },
        buffering: { start: 0, first: 0, end: 0 },
      };
    }

    destroy() {
      this.abort();
      this.context = null;
    }

    abort() {
      if (this.controller) {
        this.stats.aborted = true;
        this.controller.abort();
        this.controller = null;
      }
    }

    load(
      context: LoaderContext,
      _config: LoaderConfiguration,
      callbacks: LoaderCallbacks<LoaderContext>,
    ) {
      this.context = context;
      this.controller = new AbortController();
      const signal = this.controller.signal;
      const resolvedUrl = resolveMediaUrl(context.url) ?? context.url;
      const startTime = performance.now();
      this.stats.loading.start = startTime;

      void (async () => {
        try {
          const chunks: Uint8Array[] = [];
          const reqStart = context.rangeStart ?? 0;
          const reqEnd =
            context.rangeEnd !== undefined && context.rangeEnd > 0 ? context.rangeEnd - 1 : undefined;
          let nextStart = reqStart;
          let totalReceived = 0;

          while (true) {
            const headers: Record<string, string> = {};
            if (nextStart > 0 || reqEnd !== undefined) {
              headers.Range = `bytes=${nextStart}-${reqEnd !== undefined ? reqEnd : ""}`;
            }

            const res = await fetch(resolvedUrl, { headers, signal });
            if (res.status !== 200 && res.status !== 206) {
              callbacks.onError(
                { code: res.status, text: res.statusText || "HTTP error" },
                context,
                res,
                this.stats,
              );
              return;
            }

            const buf = new Uint8Array(await res.arrayBuffer());
            if (this.stats.loading.first === 0) {
              this.stats.loading.first = performance.now();
            }

            totalReceived += buf.byteLength;
            this.stats.chunkCount += 1;
            this.stats.loaded = totalReceived;

            if (totalReceived > SEGMENT_BUDGET_BYTES) {
              onBudgetExceeded();
              callbacks.onError(
                { code: BUDGET_ERROR_CODE, text: "Segment exceeds 16 MiB budget" },
                context,
                res,
                this.stats,
              );
              return;
            }

            chunks.push(buf);

            if (res.status === 200) {
              this.stats.total = totalReceived;
              break;
            }

            const cr = parseContentRange(res.headers.get("Content-Range"));
            if (!cr) {
              this.stats.total = totalReceived;
              break;
            }

            const targetEnd = reqEnd !== undefined ? Math.min(reqEnd, cr.total - 1) : cr.total - 1;
            const plannedBytes = targetEnd - reqStart + 1;
            this.stats.total = plannedBytes;

            if (plannedBytes > SEGMENT_BUDGET_BYTES) {
              onBudgetExceeded();
              callbacks.onError(
                { code: BUDGET_ERROR_CODE, text: "Segment exceeds 16 MiB budget" },
                context,
                res,
                this.stats,
              );
              return;
            }

            if (cr.end >= targetEnd) {
              break;
            }
            nextStart = cr.end + 1;
          }

          const merged = new Uint8Array(totalReceived);
          let offset = 0;
          for (const c of chunks) {
            merged.set(c, offset);
            offset += c.byteLength;
          }

          this.stats.loading.end = performance.now();
          const data: string | ArrayBuffer =
            context.responseType === "text"
              ? new TextDecoder("utf-8").decode(merged)
              : merged.buffer;

          callbacks.onSuccess({ url: context.url, data }, this.stats, context, null);
        } catch (err) {
          if (signal.aborted) return;
          callbacks.onError(
            { code: 0, text: err instanceof Error ? err.message : "Network error" },
            context,
            null,
            this.stats,
          );
        }
      })();
    }
  };
}

interface Props {
  images: (string | null | undefined)[];
  video?: string | null;
  playVideo?: boolean;
  muted?: boolean;
  blur?: number;
  dim?: number;
  vignette?: "home" | "flat" | "none";
  kenBurns?: boolean;
  onVideo?: (s: VideoState) => void;
  onProgress?: (p: number) => void;
  tint?: string;
}

/**
 * Background image shows immediately; local MP4 or ms-media:// HLS trailer decodes underneath
 * and fades in only after the first frame is confirmed ("playing"). Stops immediately on suspend.
 */
export function Backdrop({
  images,
  video,
  playVideo = false,
  muted = true,
  blur = 0,
  dim = 0,
  vignette = "home",
  kenBurns = true,
  onVideo,
  onProgress,
  tint,
}: Props) {
  const m = useMotion();
  const ref = useRef<HTMLVideoElement>(null);
  const [shown, setShown] = useState(false);
  const [unsupportedHint, setUnsupportedHint] = useState<string | null>(null);
  const cb = useRef({ onVideo, onProgress });
  cb.current = { onVideo, onProgress };
  const key = images.find(Boolean) ?? "none";

  useEffect(() => {
    const el = ref.current;
    const resolved = resolveMediaUrl(video);
    setUnsupportedHint(null);

    if (!el || !resolved || !playVideo) {
      setShown(false);
      cb.current.onVideo?.("idle");
      return;
    }

    let hls: Hls | null = null;
    let cancelled = false;
    const probeAbort = new AbortController();

    const stopPlayback = () => {
      cancelled = true;
      probeAbort.abort();
      setShown(false);
      el.pause();
      hls?.destroy();
      hls = null;
      el.removeAttribute("src");
      el.load();
    };

    const unsubSuspend = onPrepareSuspend(() => {
      stopPlayback();
      cb.current.onVideo?.("idle");
    });

    cb.current.onVideo?.("loading");

    const onPlaying = () => {
      if (cancelled) return;
      setShown(true);
      cb.current.onVideo?.("playing");
    };
    const onEnded = () => {
      setShown(false);
      cb.current.onVideo?.("ended");
    };
    const onTime = () => el.duration && cb.current.onProgress?.(el.currentTime / el.duration);
    const fail = () => {
      if (cancelled) return;
      setShown(false);
      cb.current.onVideo?.("error");
    };

    el.addEventListener("playing", onPlaying);
    el.addEventListener("ended", onEnded);
    el.addEventListener("timeupdate", onTime);
    el.addEventListener("error", fail);

    const start = () => {
      if (cancelled) return;
      el.play().catch(() => {
        if (cancelled) return;
        el.muted = true;
        el.play().catch(fail);
      });
    };

    const startHls = () => {
      if (cancelled) return;
      if (Hls.isSupported()) {
        const loader = createBoundedRangeLoader(() => {
          if (!cancelled) {
            setUnsupportedHint("预告片分片超过 16 MiB 限制，暂不支持播放");
          }
        });
        hls = new Hls({
          capLevelToPlayerSize: true,
          maxBufferLength: 20,
          startLevel: -1,
          loader,
        });
        hls.on(Hls.Events.ERROR, (_, d) => {
          if (d.fatal) fail();
        });
        hls.loadSource(resolved);
        hls.attachMedia(el);
        hls.on(Hls.Events.MANIFEST_PARSED, start);
      } else if (el.canPlayType("application/vnd.apple.mpegurl")) {
        el.src = resolved;
        start();
      } else {
        setUnsupportedHint("当前环境不支持该预告片格式");
        fail();
      }
    };

    const startNativeMp4 = () => {
      if (cancelled) return;
      el.src = resolved;
      start();
    };

    void (async () => {
      const lower = (video ?? "").toLowerCase();
      if (lower.endsWith(".m3u8")) {
        startHls();
        return;
      }
      if (lower.endsWith(".mp4")) {
        startNativeMp4();
        return;
      }
      // Opaque ms-media:// handles carry no file extension; probe Content-Type via HEAD.
      try {
        const head = await fetch(resolved, { method: "HEAD", signal: probeAbort.signal });
        if (cancelled) return;
        if (!head.ok) {
          fail();
          return;
        }
        const ct = (head.headers.get("Content-Type") ?? "").toLowerCase();
        if (ct.includes("mpegurl")) {
          startHls();
        } else {
          startNativeMp4();
        }
      } catch {
        if (!cancelled) fail();
      }
    })();

    return () => {
      unsubSuspend();
      el.removeEventListener("playing", onPlaying);
      el.removeEventListener("ended", onEnded);
      el.removeEventListener("timeupdate", onTime);
      el.removeEventListener("error", fail);
      stopPlayback();
    };
  }, [video, playVideo]);

  useEffect(() => {
    if (ref.current) {
      ref.current.muted = muted;
      ref.current.volume = 0.6;
    }
  }, [muted, shown]);

  return (
    <div className="absolute inset-0 overflow-hidden">
      <div
        className="absolute inset-0"
        style={{
          filter: blur ? `blur(${blur}px) saturate(1.1)` : undefined,
          transform: blur ? "scale(1.06)" : undefined,
          transition: "filter 450ms ease, transform 450ms ease",
        }}
      >
        <AnimatePresence initial={false}>
          <motion.div
            key={key}
            className="absolute inset-0"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: m.bg / 1000, ease: "easeOut" }}
          >
            <SmartImg
              srcs={images}
              className={`h-full w-full object-cover ${kenBurns ? "kenburns" : ""}`}
              fallback={
                <div
                  className="h-full w-full"
                  style={{
                    background: tint ?? "radial-gradient(120% 90% at 70% 20%, #1d2a44, #05070d 70%)",
                  }}
                />
              }
            />
          </motion.div>
        </AnimatePresence>
        <video
          ref={ref}
          playsInline
          className="absolute inset-0 h-full w-full object-cover"
          style={{ opacity: shown ? 1 : 0, transition: `opacity ${m.video}ms ease` }}
        />
      </div>
      {unsupportedHint && (
        <div className="blur-surface pointer-events-none absolute bottom-[120px] right-[96px] z-20 rounded-[12px] border border-white/15 bg-black/65 px-4 py-2 text-[15px] text-white/80">
          {unsupportedHint}
        </div>
      )}
      {dim > 0 && (
        <div
          className="absolute inset-0 bg-black"
          style={{ opacity: dim, transition: "opacity 450ms ease" }}
        />
      )}
      {vignette === "home" && (
        <>
          <div
            className="absolute inset-0"
            style={{ background: "linear-gradient(180deg, rgba(0,0,0,.62) 0%, rgba(0,0,0,0) 26%)" }}
          />
          <div
            className="absolute inset-0"
            style={{
              background:
                "linear-gradient(0deg, rgba(0,0,0,.82) 0%, rgba(0,0,0,.25) 42%, rgba(0,0,0,0) 60%)",
            }}
          />
          <div
            className="absolute inset-0"
            style={{ background: "linear-gradient(90deg, rgba(0,0,0,.6) 0%, rgba(0,0,0,0) 50%)" }}
          />
        </>
      )}
      {vignette === "flat" && (
        <div
          className="absolute inset-0"
          style={{ background: "linear-gradient(180deg, rgba(0,0,0,.5), rgba(0,0,0,.2) 30%, rgba(0,0,0,.7))" }}
        />
      )}
    </div>
  );
}
