import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { AlertTriangle, RefreshCw, Volume2 } from "lucide-react";
import { Glyph } from "../components/Glyph";
import { resolveMediaUrl, type BridgeInitState } from "../lib/bridge";
import { useActions, type Action } from "../lib/input";
import { sfx, sound } from "../lib/sound";
import { useNightActive, useSettings } from "../lib/settings";

export interface BootProps {
  initState: BridgeInitState;
  onRetryInit?: () => void;
  onDone: () => void;
  previewMode?: boolean;
}

const BUILTIN_DURATION_MS = 1650;
const BUILTIN_REDUCED_MS = 420;
const IMAGE_DURATION_MS = 1850;
const IMAGE_REDUCED_MS = 450;
const VIDEO_STALL_TIMEOUT_MS = 3500;

/**
 * SOFALUD startup & reveal screen:
 * - Built-in Modular Matrix emblem with restrained cool halo, optional particles, and synthesized boot chime.
 * - Custom local video (MP4/WebM) or image (PNG/JPG/WebP) served from managed `ms-media` handles.
 * - Tied directly to real bridge initialization; surfaces init errors with retry instead of faking progress.
 * - Respects mute/volume/night/reduced-motion, handles autoplay restrictions, prevents skip bleed-through,
 *   fires `onDone` strictly once, and cleans up every timer/media element on unmount.
 */
export function Boot({ initState, onRetryInit, onDone, previewMode = false }: BootProps) {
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

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const doneRef = useRef(false);
  const leavingRef = useRef(false);
  const bootChimePlayedRef = useRef(false);
  const autoTimerRef = useRef<number | null>(null);
  const stallTimerRef = useRef<number | null>(null);
  const leaveTimerRef = useRef<number | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;

  const ready = previewMode || initState.status === "ready";
  const isError = !previewMode && initState.status === "error";

  const resolvedMediaUrl = useMemo(() => resolveMediaUrl(s.bootMediaUrl), [s.bootMediaUrl]);
  const requestedMode = ready ? s.bootMode : "builtin";
  const missingCustom =
    ready && requestedMode !== "builtin" && (s.bootMediaMissing || !resolvedMediaUrl);
  const activeMode: "builtin" | "video" | "image" =
    !ready || fallbackToBuiltin || missingCustom ? "builtin" : requestedMode;

  // Report missing managed media immediately and fall back to built-in startup.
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

  const dust = useMemo(
    () =>
      Array.from({ length: 48 }, (_, i) => ({
        x: (i * 137.5) % 100,
        d: 7 + ((i * 7) % 8),
        delay: -((i * 1.3) % 12),
        s: 1.5 + ((i * 3) % 3.5),
      })),
    [],
  );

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

  const stopVideoElement = useCallback(() => {
    const el = videoRef.current;
    if (!el) return;
    try {
      el.pause();
      el.removeAttribute("src");
      el.load();
    } catch {
      // Ignore media teardown errors in headless environments.
    }
  }, []);

  const finish = useCallback(() => {
    if (doneRef.current || leavingRef.current) return;
    if (!ready) {
      setSkipQueued(true);
      return;
    }
    leavingRef.current = true;
    clearTimers();
    const el = videoRef.current;
    if (el) {
      try {
        el.pause();
      } catch {
        // ignore
      }
    }
    setLeaving(true);
    const fadeMs = reduced ? 70 : 420;
    leaveTimerRef.current = window.setTimeout(() => {
      if (doneRef.current) return;
      doneRef.current = true;
      stopVideoElement();
      onDoneRef.current();
    }, fadeMs);
  }, [clearTimers, ready, reduced, stopVideoElement]);

  // Complete immediately once ready if the user already pressed skip during init.
  useEffect(() => {
    if (ready && skipQueued && !leavingRef.current && !doneRef.current) {
      finish();
    }
  }, [ready, skipQueued, finish]);

  // Halt timers/video if initialization enters error state.
  useEffect(() => {
    if (!isError) return;
    clearTimers();
    stopVideoElement();
  }, [isError, clearTimers, stopVideoElement]);

  // Built-in boot chime (never played during custom video to prevent audio overlap).
  useEffect(() => {
    if (!ready || isError || activeMode === "video" || bootChimePlayedRef.current) return;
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
  }, [ready, isError, activeMode, s.sound, effectiveVolume]);

  // Built-in & image auto-completion timer (crisp, never forces long waits).
  useEffect(() => {
    if (!ready || isError || leavingRef.current || doneRef.current) return;
    if (activeMode === "video") return;
    if (activeMode === "image" && !imageReady) {
      // Guard against an image that hangs without firing load/error.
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

  // Video playback setup, autoplay fallback, and decode-stall timeout.
  useEffect(() => {
    if (!ready || isError || activeMode !== "video" || !resolvedMediaUrl) return;
    const el = videoRef.current;
    if (!el) return;

    let cancelled = false;
    setVideoReady(false);
    setAutoplayMuted(false);

    stallTimerRef.current = window.setTimeout(() => {
      if (cancelled || leavingRef.current) return;
      stopVideoElement();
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
          // Autoplay with sound was blocked by browser policy: retry muted and offer unmute.
          el.muted = true;
          setAutoplayMuted(true);
          try {
            await el.play();
          } catch {
            if (cancelled || leavingRef.current) return;
            stopVideoElement();
            setFallbackNotice("启动视频无法自动播放，已切换为内置启动画面");
            setFallbackToBuiltin(true);
          }
        } else {
          stopVideoElement();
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
  }, [ready, isError, activeMode, resolvedMediaUrl, s.sound, effectiveVolume, stopVideoElement]);

  // Keep live volume synced if user adjusts settings during preview.
  useEffect(() => {
    const el = videoRef.current;
    if (!el || activeMode !== "video") return;
    el.volume = effectiveVolume;
    if (!s.sound || effectiveVolume === 0) {
      el.muted = true;
    }
  }, [activeMode, s.sound, effectiveVolume]);

  // Cleanup everything on unmount.
  useEffect(() => {
    return () => {
      clearTimers();
      stopVideoElement();
    };
  }, [clearTimers, stopVideoElement]);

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

  // Consume all gamepad/keyboard actions while Boot is active so skip NEVER bleeds into Home.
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

  return (
    <motion.div
      data-boot-screen
      data-boot-mode={activeMode}
      data-boot-state={isError ? "error" : ready ? (leaving ? "leaving" : "active") : "loading"}
      className="absolute inset-0 z-[60] cursor-pointer overflow-hidden"
      onClick={(e) => {
        e.stopPropagation();
        e.preventDefault();
        if (!isError) triggerSkip();
      }}
      initial={{ opacity: 1, scale: 1 }}
      animate={{ opacity: leaving ? 0 : 1, scale: leaving && !reduced ? 1.03 : 1 }}
      transition={{ duration: reduced ? 0.07 : 0.42, ease: [0.22, 0.8, 0.25, 1] }}
      style={{
        background:
          "radial-gradient(70% 60% at 50% 55%, color-mix(in srgb, var(--glow) 22%, #0a1020), #020308 70%)",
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
              stopVideoElement();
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

      {/* Built-in SOFALUD Modular Matrix ambient screen */}
      {(activeMode === "builtin" || (activeMode === "video" && !videoReady) || (activeMode === "image" && !imageReady)) && (
        <>
          {s.particles &&
            !reduced &&
            dust.map((p, i) => (
              <span
                key={i}
                className="pointer-events-none absolute rounded-full bg-white"
                style={{
                  left: `${p.x}%`,
                  bottom: -10,
                  width: p.s,
                  height: p.s,
                  opacity: 0.65,
                  boxShadow: "0 0 8px rgba(190,220,255,.85)",
                  animation: `rise ${p.d}s linear ${p.delay}s infinite`,
                }}
              />
            ))}
          <motion.div
            initial={{ opacity: reduced ? 1 : 0, scale: reduced ? 1 : 0.95, filter: reduced ? "none" : "blur(10px)" }}
            animate={{ opacity: 1, scale: leaving && !reduced ? 1.06 : 1, filter: "blur(0px)" }}
            transition={{ duration: reduced ? 0 : 0.85, ease: [0.2, 0.7, 0.2, 1] }}
            className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center"
          >
            <svg
              width="128"
              height="128"
              viewBox="0 0 128 128"
              className="mb-10"
              style={{ filter: "drop-shadow(0 0 28px rgba(120,200,255,.55))" }}
            >
              <defs>
                <linearGradient id="boot-ceramic" x1="18%" y1="14%" x2="84%" y2="88%">
                  <stop offset="0%" stopColor="#ffffff" />
                  <stop offset="65%" stopColor="#e4ecf7" />
                  <stop offset="100%" stopColor="#bac9df" />
                </linearGradient>
                <radialGradient id="boot-orb" cx="46%" cy="42%" r="54%">
                  <stop offset="0%" stopColor="#f0fbff" />
                  <stop offset="48%" stopColor="#7ee0ff" />
                  <stop offset="82%" stopColor="#2c8dff" />
                  <stop offset="100%" stopColor="#1248b8" />
                </radialGradient>
                <linearGradient id="boot-ti-rim" x1="15%" y1="12%" x2="85%" y2="88%">
                  <stop offset="0%" stopColor="#9ed8ff" stopOpacity="0.85" />
                  <stop offset="55%" stopColor="#526b8c" stopOpacity="0.55" />
                  <stop offset="100%" stopColor="#2a3950" stopOpacity="0.7" />
                </linearGradient>
              </defs>
              <rect x="18" y="18" width="40" height="40" rx="10" fill="url(#boot-ceramic)" />
              <circle cx="90" cy="38" r="20" fill="url(#boot-orb)" stroke="#9be4ff" strokeWidth="1.5" strokeOpacity="0.8" />
              <circle cx="38" cy="90" r="20" fill="url(#boot-ceramic)" />
              <rect x="70" y="70" width="40" height="40" rx="10" fill="#1b2333" stroke="url(#boot-ti-rim)" strokeWidth="2.5" />
            </svg>
            <div className="pl-[0.42em] text-[46px] font-light tracking-[0.42em] text-white">SOFALUD</div>
            <div className="mt-4 pl-[0.3em] text-[18px] tracking-[0.3em] text-white/50">CONSOLE SHELL</div>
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
