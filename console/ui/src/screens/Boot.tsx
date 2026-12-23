import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { AlertTriangle, RefreshCw, Volume2 } from "lucide-react";
import builtinBootVideoUrl from "../assets/boot/sofalud-boot.webm";
import sofaludEmblemUrl from "../assets/boot/sofalud-emblem.webp";
import { BootParticles } from "../components/BootParticles";
import { Glyph } from "../components/Glyph";
import { resolveMediaUrl, type BridgeInitState } from "../lib/bridge";
import { useActions, type Action } from "../lib/input";
import { sfx, sound } from "../lib/sound";
import { useNightActive, useSettings } from "../lib/settings";

export interface BootProps {
  initState: BridgeInitState;
  onRetryInit?: () => void;
  /** Fired right as Boot begins its reveal dissolve so the PS5 particle & tile choreography bridges seamlessly. */
  onRevealStart?: () => void;
  onDone: () => void;
  previewMode?: boolean;
}

const BUILTIN_DURATION_MS = 2850;
const BUILTIN_REDUCED_MS = 420;
const IMAGE_DURATION_MS = 1950;
const IMAGE_REDUCED_MS = 450;
const VIDEO_STALL_TIMEOUT_MS = 3500;
const LEAVE_WIPE_MS = 740;
const LEAVE_FADE_NO_PARTICLES_MS = 380;

/**
 * SOFALUD startup & PS5-choreographed reveal screen:
 * - Built-in 1080p60 edited PS5-style plasma-to-golden-bokeh cinema sequence paired with the tactile
 *   3D SOFALUD Modular Matrix emblem, anamorphic supernova flare, and real-time PS5 optical bokeh handoff.
 * - Custom local video (MP4/WebM) or image (PNG/JPG/WebP) served from managed `ms-media` handles.
 * - Tied directly to real bridge initialization; surfaces init errors with retry instead of faking progress.
 * - Respects mute/volume/night/reduced-motion, handles autoplay restrictions, prevents skip bleed-through,
 *   fires `onRevealStart` / `onDone` strictly once, and cleans up every timer/media element on unmount.
 */
export function Boot({
  initState,
  onRetryInit,
  onRevealStart,
  onDone,
  previewMode = false,
}: BootProps) {
  const { s } = useSettings();
  const night = useNightActive();
  const reduced = s.motion === "reduced";

  const [leaving, setLeaving] = useState(false);
  const [skipQueued, setSkipQueued] = useState(false);
  const [fallbackToBuiltin, setFallbackToBuiltin] = useState(false);
  const [fallbackNotice, setFallbackNotice] = useState<string | null>(null);
  const [autoplayMuted, setAutoplayMuted] = useState(false);
  const [videoReady, setVideoReady] = useState(false);
  const [imageReady, setImageReady] = useState(false);
  const [builtinVideoReady, setBuiltinVideoReady] = useState(false);
  const [builtinVideoFailed, setBuiltinVideoFailed] = useState(false);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const builtinVideoRef = useRef<HTMLVideoElement | null>(null);
  const doneRef = useRef(false);
  const leavingRef = useRef(false);
  const revealStartedRef = useRef(false);
  const bootChimePlayedRef = useRef(false);
  const autoTimerRef = useRef<number | null>(null);
  const stallTimerRef = useRef<number | null>(null);
  const leaveTimerRef = useRef<number | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  const onRevealStartRef = useRef(onRevealStart);
  onRevealStartRef.current = onRevealStart;

  const ready = previewMode || initState.status === "ready";
  const isError = !previewMode && initState.status === "error";

  const resolvedMediaUrl = useMemo(() => resolveMediaUrl(s.bootMediaUrl), [s.bootMediaUrl]);
  const requestedMode = ready ? s.bootMode : "builtin";
  const missingCustom =
    ready && requestedMode !== "builtin" && (s.bootMediaMissing || !resolvedMediaUrl);
  const activeMode: "builtin" | "video" | "image" =
    !ready || fallbackToBuiltin || missingCustom ? "builtin" : requestedMode;

  useEffect(() => {
    if (!missingCustom) return;
    setFallbackNotice(
      requestedMode === "video"
        ? "自定义启动视频缺失或不可用，已切换为内置启动画面"
        : "自定义启动图片缺失或不可用，已切换为内置启动画面",
    );
  }, [missingCustom, requestedMode]);

  const effectiveVolume = useMemo(() => {
    if (!s.sound) return 0;
    const capped = night ? Math.min(s.volume, 30) : s.volume;
    return Math.max(0, Math.min(1, capped / 100));
  }, [s.sound, s.volume, night]);

  const clearTimers = useCallback(() => {
    if (autoTimerRef.current !== null) {
      window.clearTimeout(autoTimerRef.current);
      autoTimerRef.current = null;
    }
    if (stallTimerRef.current !== null) {
      window.clearTimeout(stallTimerRef.current);
      stallTimerRef.current = null;
    }
    if (leaveTimerRef.current !== null) {
      window.clearTimeout(leaveTimerRef.current);
      leaveTimerRef.current = null;
    }
  }, []);

  const stopMediaElement = useCallback((el: HTMLVideoElement | null) => {
    if (!el) return;
    try {
      el.pause();
      el.removeAttribute("src");
      el.load();
    } catch {
      // Ignore media teardown errors in headless environments.
    }
  }, []);

  const stopAllVideos = useCallback(() => {
    stopMediaElement(videoRef.current);
    stopMediaElement(builtinVideoRef.current);
  }, [stopMediaElement]);

  const useParticleWaveWipe = !reduced && s.particles;

  const finish = useCallback(() => {
    if (doneRef.current || leavingRef.current) return;
    if (!ready) {
      setSkipQueued(true);
      return;
    }
    leavingRef.current = true;
    clearTimers();
    // Pause custom video on leave, but keep built-in 60fps golden-bokeh video playing smoothly
    // through the spatial wave wipe so there is zero frozen frame before Home emerges!
    if (videoRef.current) {
      try {
        videoRef.current.pause();
      } catch {
        // ignore
      }
    }
    if (s.sound && effectiveVolume > 0) {
      try {
        if (sound.ready) sfx.bootReveal();
      } catch {
        // ignore
      }
    }
    if (!revealStartedRef.current) {
      revealStartedRef.current = true;
      onRevealStartRef.current?.();
    }
    setLeaving(true);
    const fadeMs = reduced
      ? 70
      : useParticleWaveWipe
        ? LEAVE_WIPE_MS
        : LEAVE_FADE_NO_PARTICLES_MS;
    leaveTimerRef.current = window.setTimeout(() => {
      if (doneRef.current) return;
      doneRef.current = true;
      stopAllVideos();
      onDoneRef.current();
    }, fadeMs);
  }, [clearTimers, effectiveVolume, ready, reduced, s.sound, stopAllVideos, useParticleWaveWipe]);

  // Drive 60/120fps lower-left -> upper-right spatial wave wipe mask synced with Ps5BootTransition wave crest.
  useEffect(() => {
    if (!leaving || !useParticleWaveWipe) return;
    const el = rootRef.current;
    if (!el) return;
    const t0 = performance.now();
    let raf = 0;
    const step = (now: number) => {
      const p = Math.min(1, Math.max(0, (now - t0) / LEAVE_WIPE_MS));
      const ease = 1 - Math.pow(1 - p, 2.2);
      const stop0 = -30 + ease * 136;
      const stop1 = stop0 + 28;
      const mask = `linear-gradient(62deg, transparent 0%, transparent ${stop0.toFixed(1)}%, #000 ${stop1.toFixed(1)}%, #000 100%)`;
      el.style.webkitMaskImage = mask;
      el.style.maskImage = mask;
      if (p < 1) raf = requestAnimationFrame(step);
    };
    step(t0);
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [leaving, useParticleWaveWipe]);

  // Complete immediately once ready if the user already pressed skip during init.
  useEffect(() => {
    if (ready && skipQueued && !leavingRef.current && !doneRef.current) {
      finish();
    }
  }, [ready, skipQueued, finish]);

  // Halt timers/videos if initialization enters error state.
  useEffect(() => {
    if (!isError) return;
    clearTimers();
    stopAllVideos();
  }, [isError, clearTimers, stopAllVideos]);

  // Built-in 1080p60 edited cinema video playback + audio policy handling.
  useEffect(() => {
    if (isError || reduced || activeMode !== "builtin" || builtinVideoFailed) return;
    const el = builtinVideoRef.current;
    if (!el) return;

    let cancelled = false;
    const wantAudible = ready && s.sound && effectiveVolume > 0;
    el.muted = !wantAudible;
    el.volume = effectiveVolume;

    const startBuiltin = async () => {
      try {
        await el.play();
        if (!cancelled && wantAudible) {
          bootChimePlayedRef.current = true;
        }
      } catch (err) {
        if (cancelled || leavingRef.current) return;
        const name = err instanceof Error ? err.name : "";
        if (wantAudible && (name === "NotAllowedError" || name === "AbortError")) {
          // Browser blocked audible autoplay prior to user gesture: play visuals muted seamlessly.
          el.muted = true;
          try {
            await el.play();
          } catch {
            if (!cancelled) setBuiltinVideoFailed(true);
          }
        } else {
          setBuiltinVideoFailed(true);
        }
      }
    };

    void startBuiltin();
    return () => {
      cancelled = true;
    };
  }, [ready, isError, reduced, activeMode, builtinVideoFailed, s.sound, effectiveVolume]);

  // Synthesized PS5-style boot chime for custom image mode or fallback when video audio isn't active.
  useEffect(() => {
    if (!ready || isError || activeMode === "video" || bootChimePlayedRef.current) return;
    if (activeMode === "builtin" && !reduced && !builtinVideoFailed) return;
    if (!s.sound || effectiveVolume <= 0) return;
    bootChimePlayedRef.current = true;
    try {
      sound.unlock();
      if (sound.ready) {
        sfx.boot();
      }
    } catch {
      // Autoplay audio context restriction is non-fatal.
    }
  }, [ready, isError, activeMode, reduced, builtinVideoFailed, s.sound, effectiveVolume]);

  // Built-in & custom image auto-completion timer (also acts as deterministic upper-bound safety timer).
  useEffect(() => {
    if (!ready || isError || leavingRef.current || doneRef.current) return;
    if (activeMode === "video") return;
    if (activeMode === "image" && !imageReady) {
      stallTimerRef.current = window.setTimeout(() => {
        setFallbackNotice("自定义启动图片加载超时，已切换为内置启动画面");
        setFallbackToBuiltin(true);
      }, VIDEO_STALL_TIMEOUT_MS);
      return () => {
        if (stallTimerRef.current !== null) {
          window.clearTimeout(stallTimerRef.current);
          stallTimerRef.current = null;
        }
      };
    }
    const dur =
      activeMode === "image"
        ? reduced
          ? IMAGE_REDUCED_MS
          : IMAGE_DURATION_MS
        : reduced
          ? BUILTIN_REDUCED_MS
          : BUILTIN_DURATION_MS;
    autoTimerRef.current = window.setTimeout(() => finish(), dur);
    return () => {
      if (autoTimerRef.current !== null) {
        window.clearTimeout(autoTimerRef.current);
        autoTimerRef.current = null;
      }
    };
  }, [ready, isError, activeMode, imageReady, reduced, finish]);

  // Custom video playback setup, autoplay fallback, and decode-stall timeout.
  useEffect(() => {
    if (!ready || isError || activeMode !== "video" || !resolvedMediaUrl) return;
    const el = videoRef.current;
    if (!el) return;

    let cancelled = false;
    setVideoReady(false);
    setAutoplayMuted(false);

    stallTimerRef.current = window.setTimeout(() => {
      if (cancelled || leavingRef.current) return;
      stopMediaElement(videoRef.current);
      setFallbackNotice("启动视频无法解码或加载超时，已切换为内置启动画面");
      setFallbackToBuiltin(true);
    }, VIDEO_STALL_TIMEOUT_MS);

    const wantAudible = s.sound && effectiveVolume > 0;
    el.muted = !wantAudible;
    el.volume = effectiveVolume;

    const tryPlay = async () => {
      try {
        await el.play();
      } catch (err) {
        if (cancelled || leavingRef.current) return;
        const name = err instanceof Error ? err.name : "";
        if (wantAudible && (name === "NotAllowedError" || name === "AbortError")) {
          el.muted = true;
          setAutoplayMuted(true);
          try {
            await el.play();
          } catch {
            if (cancelled || leavingRef.current) return;
            stopMediaElement(videoRef.current);
            setFallbackNotice("启动视频无法自动播放，已切换为内置启动画面");
            setFallbackToBuiltin(true);
          }
        } else {
          stopMediaElement(videoRef.current);
          setFallbackNotice("启动视频无法解码，已切换为内置启动画面");
          setFallbackToBuiltin(true);
        }
      }
    };

    void tryPlay();

    return () => {
      cancelled = true;
      if (stallTimerRef.current !== null) {
        window.clearTimeout(stallTimerRef.current);
        stallTimerRef.current = null;
      }
    };
  }, [ready, isError, activeMode, resolvedMediaUrl, s.sound, effectiveVolume, stopMediaElement]);

  // Keep live volume synced if user adjusts settings during preview.
  useEffect(() => {
    for (const el of [videoRef.current, builtinVideoRef.current]) {
      if (!el) continue;
      el.volume = effectiveVolume;
      if (!s.sound || effectiveVolume === 0) {
        el.muted = true;
      }
    }
  }, [s.sound, effectiveVolume]);

  // Cleanup everything on unmount.
  useEffect(() => {
    return () => {
      clearTimers();
      stopAllVideos();
    };
  }, [clearTimers, stopAllVideos]);

  const unmuteAutoplay = useCallback(() => {
    const el = videoRef.current;
    if (!el || !autoplayMuted) return;
    sound.unlock();
    el.muted = false;
    el.volume = effectiveVolume;
    setAutoplayMuted(false);
    void el.play().catch(() => {});
  }, [autoplayMuted, effectiveVolume]);

  const triggerSkip = useCallback(() => {
    if (isError) {
      onRetryInit?.();
      return;
    }
    if (leavingRef.current || doneRef.current) return;
    if (activeMode !== "video" && s.sound && effectiveVolume > 0 && !bootChimePlayedRef.current) {
      bootChimePlayedRef.current = true;
      try {
        sound.unlock();
        if (sound.ready) sfx.boot();
      } catch {
        // ignore
      }
    }
    finish();
  }, [activeMode, effectiveVolume, finish, isError, onRetryInit, s.sound]);

  // Consume all gamepad/keyboard actions while Boot is active AND leaving so skip NEVER bleeds into Home.
  useActions((a: Action) => {
    if (leavingRef.current || doneRef.current) return true;
    if (isError) {
      if (a === "confirm") {
        onRetryInit?.();
      }
      return true;
    }
    if (autoplayMuted && a === "triangle") {
      unmuteAutoplay();
      return true;
    }
    triggerSkip();
    return true;
  });

  const showBuiltinStage =
    activeMode === "builtin" ||
    (activeMode === "video" && !videoReady) ||
    (activeMode === "image" && !imageReady);

  const useBuiltinCinemaVideo =
    activeMode === "builtin" && !reduced && !builtinVideoFailed;

  return (
    <motion.div
      ref={rootRef}
      data-boot-screen
      data-boot-mode={activeMode}
      data-boot-state={isError ? "error" : ready ? (leaving ? "leaving" : "active") : "loading"}
      className="absolute inset-0 z-[60] cursor-pointer overflow-hidden"
      onClick={(e) => {
        e.stopPropagation();
        e.preventDefault();
        if (!isError) triggerSkip();
      }}
      initial={{ opacity: 1 }}
      animate={{ opacity: leaving && !useParticleWaveWipe ? 0 : 1 }}
      transition={{
        duration: reduced ? 0.07 : LEAVE_FADE_NO_PARTICLES_MS / 1000,
        ease: [0.22, 0.8, 0.25, 1],
      }}
      style={{
        background:
          "radial-gradient(78% 68% at 50% 48%, color-mix(in srgb, var(--glow) 10%, #070d1b), #02040a 60%, #000000 100%)",
      }}
    >
      {/* Custom video mode */}
      {activeMode === "video" && resolvedMediaUrl && (
        <div className="absolute inset-0">
          <video
            ref={videoRef}
            data-boot-video
            src={resolvedMediaUrl}
            playsInline
            preload="auto"
            onLoadedData={() => {
              if (stallTimerRef.current !== null) {
                window.clearTimeout(stallTimerRef.current);
                stallTimerRef.current = null;
              }
              setVideoReady(true);
            }}
            onPlaying={() => {
              if (stallTimerRef.current !== null) {
                window.clearTimeout(stallTimerRef.current);
                stallTimerRef.current = null;
              }
              setVideoReady(true);
            }}
            onEnded={() => finish()}
            onError={() => {
              if (stallTimerRef.current !== null) {
                window.clearTimeout(stallTimerRef.current);
                stallTimerRef.current = null;
              }
              stopMediaElement(videoRef.current);
              setFallbackNotice("启动视频无法解码，已切换为内置启动画面");
              setFallbackToBuiltin(true);
            }}
            className="h-full w-full object-cover transition-opacity duration-300"
            style={{ opacity: videoReady ? 1 : 0 }}
          />
          <div
            className="pointer-events-none absolute inset-x-0 bottom-0 h-[180px]"
            style={{ background: "linear-gradient(0deg, rgba(2,3,8,.62), transparent)" }}
          />
        </div>
      )}

      {/* Custom image mode */}
      {activeMode === "image" && resolvedMediaUrl && (
        <div className="absolute inset-0 overflow-hidden">
          <img
            data-boot-image
            src={resolvedMediaUrl}
            alt="自定义启动画面"
            onLoad={() => {
              if (stallTimerRef.current !== null) {
                window.clearTimeout(stallTimerRef.current);
                stallTimerRef.current = null;
              }
              setImageReady(true);
            }}
            onError={() => {
              if (stallTimerRef.current !== null) {
                window.clearTimeout(stallTimerRef.current);
                stallTimerRef.current = null;
              }
              setFallbackNotice("自定义启动图片无法加载，已切换为内置启动画面");
              setFallbackToBuiltin(true);
            }}
            className={`h-full w-full object-cover transition-opacity duration-500 ${reduced ? "" : "kenburns"}`}
            style={{ opacity: imageReady ? 1 : 0 }}
          />
          <div
            className="pointer-events-none absolute inset-0"
            style={{
              background:
                "radial-gradient(90% 80% at 50% 45%, transparent 45%, rgba(2,3,8,.55) 100%), linear-gradient(0deg, rgba(2,3,8,.65), transparent 30%)",
            }}
          />
        </div>
      )}

      {/* Built-in SOFALUD Cinema Sequence: 1080p60 PS5 Plasma-to-Golden-Bokeh Video + 3D Emblem + Live Bokeh Handoff */}
      {showBuiltinStage && (
        <>
          {useBuiltinCinemaVideo && (
            <video
              ref={builtinVideoRef}
              data-boot-builtin-video
              src={builtinBootVideoUrl}
              playsInline
              preload="auto"
              onLoadedData={() => setBuiltinVideoReady(true)}
              onPlaying={() => setBuiltinVideoReady(true)}
              onEnded={() => {
                if (ready && !isError) finish();
              }}
              onError={() => setBuiltinVideoFailed(true)}
              className="pointer-events-none absolute inset-0 h-full w-full object-cover transition-opacity duration-200"
              style={{ opacity: builtinVideoReady ? 1 : 0 }}
            />
          )}

          {/* Subtle vignette keeping typography crisp even at the 1.65s supernova peak */}
          <div
            className="pointer-events-none absolute inset-0"
            style={{
              background:
                "radial-gradient(62% 58% at 50% 47%, rgba(4,7,15,.16) 0%, rgba(3,5,12,.34) 64%, rgba(1,2,6,.62) 100%)",
            }}
          />

          {s.particles && (
            <BootParticles
              leaving={leaving}
              reduced={reduced}
              videoSync={useBuiltinCinemaVideo && builtinVideoReady}
            />
          )}

          <motion.div
            initial={{ opacity: reduced ? 1 : 0, scale: reduced ? 1 : 0.93 }}
            animate={{
              opacity: leaving && !reduced ? 0 : 1,
              scale: leaving && !reduced ? 1.16 : 1,
              filter: leaving && !reduced ? "brightness(1.75) blur(8px)" : "brightness(1) blur(0px)",
            }}
            transition={{
              duration: reduced ? 0 : leaving ? 0.28 : 0.85,
              ease: [0.2, 0.78, 0.22, 1],
            }}
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center"
          >
            <div className="relative mb-9 flex items-center justify-center">
              {/* Sapphire-to-Champagne atmospheric aura synced with the 1.65s supernova ignition */}
              <motion.div
                className="absolute h-[300px] w-[300px] rounded-full"
                initial={reduced ? false : { opacity: 0.35, scale: 0.88 }}
                animate={
                  reduced
                    ? { opacity: 0.6, scale: 1 }
                    : {
                        opacity: [0.38, 0.62, 0.95, 0.58],
                        scale: [0.88, 0.98, 1.16, 1.04],
                      }
                }
                transition={{
                  duration: 3.1,
                  times: [0, 0.44, 0.54, 1],
                  ease: "easeInOut",
                }}
                style={{
                  background:
                    "radial-gradient(circle, rgba(126,214,255,.32) 0%, rgba(255,212,148,.18) 38%, rgba(44,112,235,.08) 62%, transparent 76%)",
                  filter: "blur(20px)",
                }}
              />

              {/* Anamorphic horizontal cinema lens flare sweeping across at the 1.65s supernova flash */}
              {!reduced && (
                <motion.div
                  className="pointer-events-none absolute h-[2px] w-[760px]"
                  initial={{ opacity: 0, scaleX: 0.24 }}
                  animate={{
                    opacity: [0, 0, 0.92, 0.36, 0],
                    scaleX: [0.24, 0.4, 1.12, 1.32, 1.4],
                  }}
                  transition={{
                    duration: 3.15,
                    times: [0, 0.46, 0.53, 0.72, 1],
                    ease: [0.22, 0.8, 0.24, 1],
                  }}
                  style={{
                    background:
                      "linear-gradient(90deg, transparent 0%, rgba(132,216,255,.45) 24%, rgba(255,244,218,.98) 50%, rgba(255,204,132,.48) 76%, transparent 100%)",
                    boxShadow: "0 0 22px rgba(255, 224, 168, 0.65)",
                  }}
                />
              )}

              {/* Tactile 3D SOFALUD Modular Matrix Emblem */}
              <motion.div
                className="relative h-[144px] w-[144px]"
                initial={
                  reduced
                    ? false
                    : { opacity: 0, scale: 0.86, filter: "blur(10px)" }
                }
                animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
                transition={
                  reduced
                    ? { duration: 0 }
                    : { duration: 0.82, delay: 0.1, ease: [0.18, 0.84, 0.24, 1] }
                }
              >
                <img
                  src={sofaludEmblemUrl}
                  alt="SOFALUD"
                  width={144}
                  height={144}
                  draggable={false}
                  className="h-full w-full select-none object-contain"
                  style={{
                    filter:
                      "drop-shadow(0 16px 36px rgba(0,0,0,.72)) drop-shadow(0 0 28px rgba(108,198,255,.38))",
                  }}
                />
                {/* Living sapphire-orb luminance pulse aligned with top-right glass lens */}
                {!reduced && (
                  <motion.span
                    className="pointer-events-none absolute right-[17%] top-[17%] h-[44px] w-[44px] rounded-full"
                    animate={{
                      opacity: [0.42, 0.88, 0.52],
                      scale: [0.94, 1.12, 0.96],
                    }}
                    transition={{ duration: 2.2, repeat: Infinity, ease: "easeInOut" }}
                    style={{
                      background:
                        "radial-gradient(circle, rgba(230,252,255,.78) 0%, rgba(96,204,255,.36) 52%, transparent 76%)",
                      mixBlendMode: "screen",
                    }}
                  />
                )}
              </motion.div>
            </div>

            <motion.div
              initial={reduced ? false : { opacity: 0, y: 10, letterSpacing: "0.54em" }}
              animate={{ opacity: 1, y: 0, letterSpacing: "0.42em" }}
              transition={
                reduced
                  ? { duration: 0 }
                  : { duration: 0.92, delay: 0.22, ease: [0.2, 0.8, 0.2, 1] }
              }
              className="pl-[0.42em] text-[46px] font-light text-white"
              style={{
                textShadow:
                  "0 2px 22px rgba(0,0,0,.65), 0 0 28px rgba(255,228,184,.26)",
              }}
            >
              SOFALUD
            </motion.div>
            <motion.div
              initial={reduced ? false : { opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              transition={
                reduced
                  ? { duration: 0 }
                  : { duration: 0.8, delay: 0.38, ease: [0.2, 0.8, 0.2, 1] }
              }
              className="mt-3.5 pl-[0.34em] text-[17px] tracking-[0.34em] text-white/62"
              style={{ textShadow: "0 2px 14px rgba(0,0,0,.7)" }}
            >
              CONSOLE SHELL
            </motion.div>
          </motion.div>
        </>
      )}

      {/* Initialization failure overlay with visible retry */}
      {isError && (
        <div
          data-boot-error
          onClick={(e) => e.stopPropagation()}
          className="absolute inset-0 z-20 flex items-center justify-center bg-black/55 backdrop-blur-md"
        >
          <div
            className="w-[720px] rounded-[28px] border border-rose-400/30 p-10 text-center shadow-2xl"
            style={{ background: "rgba(18,22,32,.94)" }}
          >
            <div className="mx-auto mb-5 flex h-[72px] w-[72px] items-center justify-center rounded-full bg-rose-500/18 text-rose-200">
              <AlertTriangle size={36} />
            </div>
            <h2 className="text-[32px] font-normal text-white">无法初始化主机状态</h2>
            <p className="mt-3 text-[19px] leading-relaxed text-white/70">
              {initState.error || "连接后台服务超时，请重试初始化。"}
            </p>
            <div className="mt-8 flex items-center justify-center">
              <button
                data-boot-retry
                onClick={(e) => {
                  e.stopPropagation();
                  onRetryInit?.();
                }}
                className="ms-btn ms-btn-primary is-focus h-[60px] px-9 text-[20px]"
              >
                <RefreshCw size={20} />
                重试初始化
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Fallback feedback banner if custom media failed or went missing */}
      {fallbackNotice && !isError && !leaving && (
        <div
          data-boot-fallback-notice
          className="blur-surface pointer-events-none absolute left-1/2 top-[56px] z-10 -translate-x-1/2 rounded-full border border-amber-300/30 bg-black/60 px-6 py-2.5 text-[16px] text-amber-100/90"
        >
          {fallbackNotice}
        </div>
      )}

      {/* Bottom status / skip / unmute hint */}
      {!isError && !leaving && (
        <div className="absolute bottom-[56px] left-[96px] right-[96px] z-10 flex items-center justify-between text-[17px] text-white/75">
          <div className="flex items-center gap-3">
            {!ready && (
              <>
                <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/30 border-t-white" />
                <span>{skipQueued ? "即将进入主页…" : "正在同步主机状态…"}</span>
              </>
            )}
            {ready && autoplayMuted && (
              <button
                data-boot-unmute
                onClick={(e) => {
                  e.stopPropagation();
                  unmuteAutoplay();
                }}
                className="blur-surface flex items-center gap-2.5 rounded-full border border-white/20 bg-black/55 px-5 py-2 text-[16px] text-white hover:bg-white/15"
              >
                <Volume2 size={18} />
                <Glyph kind="triangle" size={22} />
                <span>浏览器限制自动发声 · 开启声音</span>
              </button>
            )}
          </div>
          <div className="flex items-center gap-3 text-white/65">
            {previewMode ? "按任意键或点击结束预览" : ready ? "按任意键跳过" : ""}
          </div>
        </div>
      )}
    </motion.div>
  );
}
