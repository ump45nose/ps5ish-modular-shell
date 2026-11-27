import { AnimatePresence, motion } from "motion/react";
import Hls from "hls.js";
import { useEffect, useRef, useState } from "react";
import { SmartImg } from "./SmartImg";
import { useMotion } from "../lib/settings";

export type VideoState = "idle" | "loading" | "playing" | "ended" | "error";

interface Props {
  images: string[];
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
 * Background shows immediately; the trailer is decoded underneath and only fades in
 * once its first frame is confirmed ("playing"), so a slow stream never shows black.
 */
export function Backdrop({ images, video, playVideo = false, muted = true, blur = 0, dim = 0, vignette = "home", kenBurns = true, onVideo, onProgress, tint }: Props) {
  const m = useMotion();
  const ref = useRef<HTMLVideoElement>(null);
  const [shown, setShown] = useState(false);
  const cb = useRef({ onVideo, onProgress });
  cb.current = { onVideo, onProgress };
  const key = images[0] ?? "none";

  useEffect(() => {
    const el = ref.current;
    if (!el || !video || !playVideo) {
      setShown(false);
      cb.current.onVideo?.("idle");
      return;
    }
    let hls: Hls | null = null;
    let cancelled = false;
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
      el.play().catch(() => {
        el.muted = true;
        el.play().catch(fail);
      });
    };
    if (Hls.isSupported()) {
      hls = new Hls({ capLevelToPlayerSize: true, maxBufferLength: 20, startLevel: -1 });
      hls.on(Hls.Events.ERROR, (_, d) => d.fatal && fail());
      hls.loadSource(video);
      hls.attachMedia(el);
      hls.on(Hls.Events.MANIFEST_PARSED, start);
    } else if (el.canPlayType("application/vnd.apple.mpegurl")) {
      el.src = video;
      start();
    } else fail();
    return () => {
      cancelled = true;
      el.removeEventListener("playing", onPlaying);
      el.removeEventListener("ended", onEnded);
      el.removeEventListener("timeupdate", onTime);
      el.removeEventListener("error", fail);
      setShown(false);
      el.pause();
      hls?.destroy();
      el.removeAttribute("src");
      el.load();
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
        style={{ filter: blur ? `blur(${blur}px) saturate(1.1)` : undefined, transform: blur ? "scale(1.06)" : undefined, transition: "filter 450ms ease, transform 450ms ease" }}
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
              fallback={<div className="h-full w-full" style={{ background: tint ?? "radial-gradient(120% 90% at 70% 20%, #1d2a44, #05070d 70%)" }} />}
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
      {dim > 0 && <div className="absolute inset-0 bg-black" style={{ opacity: dim, transition: "opacity 450ms ease" }} />}
      {vignette === "home" && (
        <>
          <div className="absolute inset-0" style={{ background: "linear-gradient(180deg, rgba(0,0,0,.62) 0%, rgba(0,0,0,0) 26%)" }} />
          <div className="absolute inset-0" style={{ background: "linear-gradient(0deg, rgba(0,0,0,.82) 0%, rgba(0,0,0,.25) 42%, rgba(0,0,0,0) 60%)" }} />
          <div className="absolute inset-0" style={{ background: "linear-gradient(90deg, rgba(0,0,0,.6) 0%, rgba(0,0,0,0) 50%)" }} />
        </>
      )}
      {vignette === "flat" && <div className="absolute inset-0" style={{ background: "linear-gradient(180deg, rgba(0,0,0,.5), rgba(0,0,0,.2) 30%, rgba(0,0,0,.7))" }} />}
    </div>
  );
}
