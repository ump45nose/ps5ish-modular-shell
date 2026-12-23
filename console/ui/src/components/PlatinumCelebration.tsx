import { useCallback, useEffect, useId, useMemo, useRef } from "react";
import { motion } from "motion/react";
import { SmartImg } from "./SmartImg";
import { PlatinumVitrineParticles } from "./PlatinumParticles";
import { TrophyIcon } from "./TrophyIcon";
import { HintBar } from "./Glyph";
import { api, isTauriRuntime, onPrepareSuspend, resolveMediaUrl, type TrophyDisplayTier } from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx, sound } from "../lib/sound";
import { useNightActive, useSettings } from "../lib/settings";
import { celebrate, type Celebration } from "../lib/toast";
import { formatPlaytime } from "../screens/HomeInfo";

/**
 * Full-screen choreographed PS5 cinematic platinum celebration.
 * Synchronized with sfx.platinum() beats; auto-closes after 11s;
 * confirm/back skips after a 1.2s guard and notifies the host.
 */
export function PlatinumCelebration({ c }: { c: Celebration }) {
  const { s } = useSettings();
  const night = useNightActive();
  const reduced = s.motion === "reduced";
  const uid = useId().replace(/:/g, "");

  // Radial crystalline spark burst synchronized with trophy materialization at 0.25s
  const burst = useMemo(
    () =>
      Array.from({ length: 30 }, (_, i) => {
        const angle = (i / 30) * Math.PI * 2 + ((i % 3) - 1) * 0.05;
        const dist = 160 + (i % 5) * 52;
        return {
          dx: Math.cos(angle) * dist,
          dy: Math.sin(angle) * dist * 0.84,
          size: i % 5 === 0 ? 8 : i % 2 === 0 ? 5 : 3,
          diamond: i % 2 === 0,
          delay: 0.24 + (i % 6) * 0.028,
          dur: 1.05 + (i % 4) * 0.22,
          color: i % 3 === 0 ? "#ffffff" : i % 3 === 1 ? "#b6e5ff" : "#5cb4ff",
        };
      }),
    [],
  );

  // Ambient rising sapphire diamond bokeh dust
  const motes = useMemo(
    () =>
      Array.from({ length: 38 }, (_, i) => ({
        x: (i * 61.803) % 100,
        d: 6.2 + (i % 6) * 1.15,
        delay: -(i % 11) * 0.65,
        s: i % 5 === 0 ? 4 : 2 + (i % 2),
        alpha: i % 3 === 0 ? 0.82 : 0.44,
      })),
    [],
  );

  const t0 = useMemo(() => performance.now(), []);
  const dismissedRef = useRef(false);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const fadeRafRef = useRef(0);
  const fadeDoneRef = useRef(false);
  const targetVolRef = useRef(s.sound && !night ? Math.min(1, s.volume / 100) * 0.45 : 0);
  const initialSoundRef = useRef(s.sound);

  const g = c.game;
  const tierCounts = c.tierCounts ?? null;
  const totalTrophies = c.totalTrophies ?? g.trophyProgress?.total ?? 0;

  const tierItems: { tier: TrophyDisplayTier; count: number }[] = tierCounts
    ? [
        { tier: "platinum", count: 1 },
        { tier: "gold", count: tierCounts.gold },
        { tier: "silver", count: tierCounts.silver },
        { tier: "bronze", count: tierCounts.bronze },
      ]
    : [];

  const stopTheme = useCallback(() => {
    if (fadeRafRef.current) (cancelAnimationFrame(fadeRafRef.current), (fadeRafRef.current = 0));
    const el = audioRef.current;
    if (el) (el.pause(), el.removeAttribute("src"), el.load());
  }, []);

  const dismiss = useCallback(() => {
    if (dismissedRef.current) return;
    dismissedRef.current = true;
    stopTheme();
    celebrate.hide();
    if (isTauriRuntime()) void api.presentationDismissCelebration().catch(() => {});
  }, [stopTheme]);

  useEffect(() => {
    if (initialSoundRef.current) (sound.unlock(), sfx.platinum());
    const timer = window.setTimeout(dismiss, 11_000);
    const unsubSuspend = onPrepareSuspend(stopTheme);
    const themeUrl = resolveMediaUrl(g.media.theme);
    const el = audioRef.current;
    if (themeUrl && el && targetVolRef.current > 0) {
      el.src = themeUrl;
      el.loop = true;
      el.volume = 0;
      void el
        .play()
        .then(() => {
          const start = performance.now();
          const step = () => {
            if (dismissedRef.current || !audioRef.current) return;
            const p = Math.min(1, (performance.now() - start) / 2400);
            audioRef.current.volume = targetVolRef.current * p;
            if (p < 1) fadeRafRef.current = requestAnimationFrame(step);
            else fadeDoneRef.current = true;
          };
          fadeRafRef.current = requestAnimationFrame(step);
        })
        .catch(() => {});
    }
    return () => (window.clearTimeout(timer), unsubSuspend(), stopTheme());
  }, [dismiss, g.media.theme, stopTheme]);

  useEffect(() => {
    const nextVol = s.sound && !night ? Math.min(1, s.volume / 100) * 0.45 : 0;
    targetVolRef.current = nextVol;
    const el = audioRef.current;
    if (el && !el.paused && (nextVol === 0 || fadeDoneRef.current)) {
      el.volume = nextVol;
    }
  }, [s.sound, s.volume, night]);

  useActions((a) => {
    if ((a === "confirm" || a === "back") && performance.now() - t0 > 1200) (sfx.confirm(), dismiss());
  });

  return (
    <motion.div
      className="absolute inset-0 z-[70] overflow-hidden bg-[#03050b]"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0, transition: { duration: 0.42 } }}
      transition={{ duration: reduced ? 0.1 : 0.34 }}
      onClick={() => performance.now() - t0 > 1200 && dismiss()}
    >
      <audio ref={audioRef} className="hidden" />

      {/* Act 0: Atmospheric hero art cinema backdrop */}
      <motion.div
        className="absolute inset-0 will-change-transform"
        initial={reduced ? false : { scale: 1.04, opacity: 0.14 }}
        animate={{ scale: 1.12, opacity: 0.68 }}
        transition={{ duration: 9, ease: "easeOut" }}
      >
        <SmartImg
          srcs={[g.media.hero, g.media.cover]}
          className="h-full w-full object-cover blur-[38px]"
          fallback={
            <div
              className="h-full w-full"
              style={{ background: "radial-gradient(80% 70% at 50% 34%, #1f3c75, #03060e 76%)" }}
            />
          }
        />
      </motion.div>

      {/* Deep obsidian-sapphire vignette aperture */}
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          background:
            "radial-gradient(54% 52% at 50% 34%, rgba(44,104,196,.42) 0%, rgba(9,16,34,.84) 52%, rgba(2,4,10,.97) 86%)",
        }}
      />

      {/* Overhead ceremonial spotlight cone */}
      <motion.div
        className="pointer-events-none absolute inset-x-0 top-0 h-[560px]"
        initial={reduced ? { opacity: 0.6 } : { opacity: 0 }}
        animate={{ opacity: 0.72 }}
        transition={{ duration: 1.1, delay: 0.12 }}
        style={{
          background:
            "radial-gradient(38% 85% at 50% 0%, rgba(125,205,255,.32) 0%, rgba(72,140,235,.1) 46%, transparent 76%)",
        }}
      />

      {/* Cathedral volumetric light shafts rotating gently behind the trophy */}
      <motion.div
        className="pointer-events-none absolute left-1/2 top-[280px] h-[1560px] w-[1560px] -translate-x-1/2 -translate-y-1/2 will-change-transform"
        initial={reduced ? { opacity: 0.32 } : { opacity: 0, scale: 0.68, rotate: -20 }}
        animate={{ opacity: 0.4, scale: 1, rotate: reduced ? 0 : 340 }}
        transition={{
          opacity: { duration: 1.2, delay: 0.16 },
          scale: { duration: 1.5, delay: 0.16, ease: [0.16, 0.84, 0.28, 1] },
          rotate: { duration: 72, ease: "linear", repeat: Infinity },
        }}
        style={{
          background:
            "conic-gradient(from 0deg, transparent 0deg, rgba(165,220,255,.18) 14deg, transparent 34deg, transparent 66deg, rgba(220,242,255,.15) 84deg, transparent 108deg, transparent 152deg, rgba(135,202,255,.18) 174deg, transparent 202deg, transparent 248deg, rgba(205,235,255,.16) 268deg, transparent 294deg, transparent 330deg, rgba(160,214,255,.15) 346deg, transparent 360deg)",
          maskImage: "radial-gradient(circle, #000 10%, transparent 56%)",
          WebkitMaskImage: "radial-gradient(circle, #000 10%, transparent 56%)",
        }}
      />

      {/* Act 1: Razor-sharp anamorphic sapphire-white horizon light blade */}
      <motion.div
        className="pointer-events-none absolute left-1/2 top-[280px] h-[3.5px] w-[1640px] -translate-x-1/2 will-change-transform"
        initial={reduced ? { opacity: 0.25, scaleX: 0.65 } : { opacity: 0, scaleX: 0.02 }}
        animate={
          reduced
            ? { opacity: 0.25, scaleX: 0.65 }
            : { opacity: [0, 1, 0.85, 0.28], scaleX: [0.02, 1.12, 0.92, 0.68] }
        }
        transition={{ duration: 1.65, delay: 0.14, times: [0, 0.22, 0.45, 1], ease: [0.16, 0.88, 0.25, 1] }}
        style={{
          background:
            "linear-gradient(90deg, transparent, rgba(100,192,255,.58) 24%, rgba(255,255,255,1) 50%, rgba(100,192,255,.58) 76%, transparent)",
          boxShadow: "0 0 26px rgba(155,222,255,.92), 0 0 76px rgba(95,180,255,.5)",
        }}
      />

      {/* Brief central core starlight ignition flash synchronized with trophy arrival */}
      {!reduced && (
        <motion.div
          className="pointer-events-none absolute left-1/2 top-[280px] h-[380px] w-[380px] -translate-x-1/2 -translate-y-1/2 rounded-full will-change-transform"
          initial={{ scale: 0.22, opacity: 0 }}
          animate={{ scale: [0.22, 1.28, 1.55], opacity: [0, 0.88, 0] }}
          transition={{ duration: 0.95, delay: 0.2, times: [0, 0.28, 1], ease: [0.16, 0.86, 0.25, 1] }}
          style={{
            background:
              "radial-gradient(circle, rgba(255,255,255,.92) 0%, rgba(140,215,255,.45) 36%, transparent 70%)",
          }}
        />
      )}

      {/* Dual counter-rotating engraved celestial orbital rings */}
      <motion.svg
        width="436"
        height="436"
        viewBox="0 0 470 470"
        className="pointer-events-none absolute left-1/2 top-[280px] -translate-x-1/2 -translate-y-1/2 will-change-transform"
        initial={reduced ? { opacity: 0.56 } : { opacity: 0, scale: 0.52, rotate: -42 }}
        animate={{ opacity: 0.64, scale: 1, rotate: reduced ? 0 : 318 }}
        transition={{
          opacity: { duration: 0.95, delay: 0.22 },
          scale: { duration: 1.15, delay: 0.22, ease: [0.16, 0.84, 0.26, 1] },
          rotate: { duration: 54, ease: "linear", repeat: Infinity },
        }}
      >
        <defs>
          <linearGradient id={`orbit-out-${uid}`} x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor="#ffffff" stopOpacity="0.9" />
            <stop offset="45%" stopColor="#8ed4ff" stopOpacity="0.22" />
            <stop offset="75%" stopColor="#ffffff" stopOpacity="0.68" />
            <stop offset="100%" stopColor="#5aa2eb" stopOpacity="0.1" />
          </linearGradient>
        </defs>
        <circle
          cx="235"
          cy="235"
          r="222"
          fill="none"
          stroke={`url(#orbit-out-${uid})`}
          strokeWidth="1.3"
          strokeDasharray="92 22 14 22"
        />
        {Array.from({ length: 12 }, (_, k) => (
          <line
            key={k}
            x1="235"
            y1="20"
            x2="235"
            y2={k % 3 === 0 ? "35" : "28"}
            stroke="#d9f0ff"
            strokeWidth={k % 3 === 0 ? "1.6" : "1"}
            strokeOpacity={k % 3 === 0 ? "0.78" : "0.38"}
            transform={`rotate(${k * 30} 235 235)`}
          />
        ))}
      </motion.svg>

      {/* Inner counter-rotating fine dashed halo ring */}
      <motion.svg
        width="344"
        height="344"
        viewBox="0 0 360 360"
        className="pointer-events-none absolute left-1/2 top-[280px] -translate-x-1/2 -translate-y-1/2 will-change-transform"
        initial={reduced ? { opacity: 0.42 } : { opacity: 0, scale: 0.64, rotate: 28 }}
        animate={{ opacity: 0.46, scale: 1, rotate: reduced ? 0 : -332 }}
        transition={{
          opacity: { duration: 1.0, delay: 0.28 },
          scale: { duration: 1.1, delay: 0.28, ease: [0.16, 0.84, 0.26, 1] },
          rotate: { duration: 42, ease: "linear", repeat: Infinity },
        }}
      >
        <circle
          cx="180"
          cy="180"
          r="168"
          fill="none"
          stroke="rgba(198,232,255,0.34)"
          strokeWidth="1"
          strokeDasharray="6 8"
        />
        <circle cx="180" cy="180" r="154" fill="none" stroke="rgba(140,208,255,0.18)" strokeWidth="1" />
      </motion.svg>

      {/* Dual staggered refractive shockwave ripples */}
      {!reduced &&
        [0, 0.18].map((d, idx) => (
          <motion.div
            key={d}
            className="pointer-events-none absolute left-1/2 top-[280px] h-[220px] w-[220px] -translate-x-1/2 -translate-y-1/2 rounded-full will-change-transform"
            style={{
              border: idx === 0 ? "2px solid rgba(220,242,255,.92)" : "1.5px solid rgba(110,196,255,.68)",
              boxShadow: "0 0 26px rgba(130,206,255,.55)",
            }}
            initial={{ scale: 0.3, opacity: 0.95 }}
            animate={{ scale: idx === 0 ? 4.2 : 3.2, opacity: 0 }}
            transition={{ duration: 1.55, delay: 0.24 + d, ease: [0.16, 0.86, 0.3, 1] }}
          />
        ))}

      {/* Radial crystalline diamond spark burst on materialization */}
      {s.particles && !reduced && (
        <div className="pointer-events-none absolute left-1/2 top-[280px]">
          {burst.map((b, i) => (
            <motion.span
              key={i}
              className="absolute will-change-transform"
              style={{
                width: b.size,
                height: b.size,
                marginLeft: -b.size / 2,
                marginTop: -b.size / 2,
                background: b.color,
                borderRadius: b.diamond ? 1 : 999,
                boxShadow: `0 0 12px ${b.color}`,
              }}
              initial={{ x: 0, y: 0, scale: 0.15, opacity: 0, rotate: b.diamond ? 45 : 0 }}
              animate={{
                x: b.dx,
                y: b.dy,
                scale: [0.2, 1.35, 0],
                opacity: [0, 1, 0],
                rotate: b.diamond ? 180 : 0,
              }}
              transition={{ duration: b.dur, delay: b.delay, ease: [0.16, 0.86, 0.3, 1] }}
            />
          ))}
        </div>
      )}

      {/* Drifting sapphire bokeh dust */}
      {s.particles &&
        motes.map((m, i) => (
          <span
            key={i}
            className="pointer-events-none absolute rounded-full bg-white"
            style={{
              left: `${m.x}%`,
              bottom: -12,
              width: m.s,
              height: m.s,
              opacity: m.alpha,
              boxShadow: "0 0 12px #a4d6ff",
              animation: `rise ${m.d}s linear ${m.delay}s infinite`,
            }}
          />
        ))}

      {/* Main Ceremonial Content Column */}
      <div className="absolute inset-x-0 top-[128px] flex flex-col items-center">
        {/* Act 2: Official PS5 Platinum Trophy Materialization + Sculpted Light Pedestal */}
        <motion.div
          className="relative flex flex-col items-center will-change-transform"
          initial={reduced ? { opacity: 0 } : { y: 64, scale: 0.38, opacity: 0 }}
          animate={{ y: 0, scale: 1, opacity: 1 }}
          transition={
            reduced
              ? { duration: 0.2 }
              : { type: "spring", stiffness: 128, damping: 16, mass: 0.88, delay: 0.2 }
          }
        >
          {/* Breathing sapphire-cyan orb corona behind the trophy */}
          <motion.div
            className="pointer-events-none absolute -inset-24 rounded-full"
            animate={reduced ? undefined : { scale: [0.96, 1.07, 0.96], opacity: [0.72, 1, 0.72] }}
            transition={{ duration: 3.6, repeat: Infinity, ease: "easeInOut", delay: 0.9 }}
            style={{
              background:
                "radial-gradient(circle, rgba(130,210,255,.58) 0%, rgba(75,155,245,.24) 44%, transparent 68%)",
            }}
          />

          <motion.div
            animate={reduced ? undefined : { y: [0, -8, 0] }}
            transition={{ duration: 4.4, repeat: Infinity, ease: "easeInOut", delay: 1.1 }}
            className="relative z-20 will-change-transform"
          >
            {s.particles && <PlatinumVitrineParticles density="hero" reduced={reduced} />}
            <TrophyIcon tier="platinum" size={264} glow />
            {/* Sweeping specular highlight across the official PS5 Platinum trophy */}
            <div
              className="sweep sweep-plat pointer-events-none absolute inset-0 overflow-hidden"
              style={{
                maskImage: "radial-gradient(circle at 50% 44%, #000 32%, transparent 64%)",
                WebkitMaskImage: "radial-gradient(circle at 50% 44%, #000 32%, transparent 64%)",
              }}
            />
          </motion.div>

          {/* Sculpted 3D PS5 Light Pedestal unfolding beneath the trophy */}
          <motion.div
            initial={reduced ? { opacity: 0.88 } : { opacity: 0, scaleX: 0.28, y: 12 }}
            animate={{ opacity: 0.94, scaleX: 1, y: 0 }}
            transition={{ duration: 0.78, delay: 0.34, ease: [0.16, 0.86, 0.28, 1] }}
            className="relative z-10 -mt-7 will-change-transform"
          >
            <svg width="320" height="58" viewBox="0 0 260 48" className="block overflow-visible">
              <defs>
                <radialGradient id={`cped-top-${uid}`} cx="50%" cy="38%" r="54%">
                  <stop offset="0%" stopColor="#eff8ff" stopOpacity="0.88" />
                  <stop offset="50%" stopColor="#58a4f2" stopOpacity="0.4" />
                  <stop offset="100%" stopColor="#091328" stopOpacity="0" />
                </radialGradient>
                <linearGradient id={`cped-rim-${uid}`} x1="0" y1="0" x2="1" y2="0">
                  <stop offset="0%" stopColor="#1b3158" stopOpacity="0.15" />
                  <stop offset="50%" stopColor="#d8efff" stopOpacity="0.88" />
                  <stop offset="100%" stopColor="#1b3158" stopOpacity="0.15" />
                </linearGradient>
              </defs>
              <path
                d="M34 24 C34 38 76 46 130 46 C184 46 226 38 226 24 L216 19 C216 30 178 38 130 38 C82 38 44 30 44 19 Z"
                fill={`url(#cped-rim-${uid})`}
              />
              <ellipse
                cx="130"
                cy="19"
                rx="102"
                ry="13"
                fill={`url(#cped-top-${uid})`}
                stroke="rgba(216,240,255,0.75)"
                strokeWidth="1.15"
              />
              <ellipse
                cx="130"
                cy="18.5"
                rx="74"
                ry="8.5"
                fill="none"
                stroke="rgba(255,255,255,0.58)"
                strokeWidth="0.9"
                strokeDasharray="4 4"
              />
            </svg>
          </motion.div>
        </motion.div>

        {/* Act 3: Ceremonial Engraved Badge Header */}
        <motion.div
          initial={reduced ? { opacity: 0 } : { opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.72, delay: 0.68, ease: [0.2, 0.75, 0.2, 1] }}
          className="mt-7 flex items-center gap-5"
        >
          <motion.span
            initial={reduced ? { scaleX: 1 } : { scaleX: 0 }}
            animate={{ scaleX: 1 }}
            transition={{ duration: 0.7, delay: 0.72, ease: [0.2, 0.8, 0.2, 1] }}
            className="h-px w-[84px] origin-right bg-gradient-to-r from-transparent to-[#c5e2ff]/80"
          />
          <span className="text-[14px] font-semibold tracking-[0.42em] text-[#d2eaff]/88">
            PLATINUM TROPHY
          </span>
          <motion.span
            initial={reduced ? { scaleX: 1 } : { scaleX: 0 }}
            animate={{ scaleX: 1 }}
            transition={{ duration: 0.7, delay: 0.72, ease: [0.2, 0.8, 0.2, 1] }}
            className="h-px w-[84px] origin-left bg-gradient-to-l from-transparent to-[#c5e2ff]/80"
          />
        </motion.div>

        <motion.div
          initial={reduced ? { opacity: 0 } : { opacity: 0, letterSpacing: "0.72em", y: 6 }}
          animate={{ opacity: 1, letterSpacing: "0.38em", y: 0 }}
          transition={{ duration: 0.95, delay: 0.78, ease: [0.18, 0.82, 0.22, 1] }}
          className="metal-text mt-2 pl-[0.38em] text-[30px] font-semibold"
        >
          白金奖杯
        </motion.div>

        {/* Game Title (GPU-composited crisp rise, no heavy blur repaints) */}
        <motion.div
          initial={reduced ? { opacity: 0 } : { opacity: 0, y: 20, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ duration: 0.72, delay: 1.04, ease: [0.18, 0.82, 0.24, 1] }}
          className="mt-3.5 max-w-[1360px] truncate text-center text-[56px] font-semibold leading-tight text-white drop-shadow-[0_8px_28px_rgba(0,0,0,.68)]"
        >
          {g.title}
        </motion.div>

        {/* Act 4: Compact Official PS5 4-Tier Icon + Number Breakdown (staggered pop-in) */}
        <motion.div
          initial={reduced ? { opacity: 0 } : { opacity: 0, y: 14 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.62, delay: 1.36, ease: [0.2, 0.8, 0.2, 1] }}
          className="mt-5 flex items-center gap-6 text-[20px] text-white/85"
        >
          {tierItems.length > 0 ? (
            <div className="blur-surface flex items-center gap-8 rounded-full border border-white/14 bg-white/[.06] px-8 py-2.5 shadow-[0_12px_34px_rgba(0,0,0,.42)]">
              {tierItems.map((item, idx) => (
                <motion.span
                  key={item.tier}
                  initial={reduced ? { opacity: 1 } : { opacity: 0, scale: 0.72, y: 6 }}
                  animate={{ opacity: 1, scale: 1, y: 0 }}
                  transition={{ duration: 0.36, delay: 1.44 + idx * 0.08, ease: [0.2, 0.85, 0.25, 1] }}
                  className="tabular flex items-center gap-2.5"
                >
                  <TrophyIcon tier={item.tier} size={28} glow={item.tier === "platinum"} />
                  <span className={item.tier === "platinum" ? "metal-text font-semibold" : "font-semibold text-white"}>
                    {item.count}
                  </span>
                </motion.span>
              ))}
            </div>
          ) : (
            <span className="text-white/75">
              {totalTrophies > 0 ? `全部 ${totalTrophies} 座奖杯已达成` : "已达成全成就白金"}
            </span>
          )}
        </motion.div>

        {/* Collector's Seal Footer Capsule */}
        <motion.div
          initial={reduced ? { opacity: 0 } : { opacity: 0, y: 18, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ duration: 0.65, delay: 1.78, ease: [0.18, 0.82, 0.24, 1] }}
          className="blur-surface relative mt-6 flex items-center gap-5 rounded-full border border-white/15 bg-white/[.065] py-2.5 pl-2.5 pr-8 shadow-[0_18px_46px_rgba(0,0,0,.5)]"
        >
          <span className="plat-edge" style={{ borderRadius: 999 }} />
          <SmartImg
            srcs={[g.media.cover, g.media.hero]}
            className="h-[58px] w-[58px] rounded-full object-cover ring-2 ring-white/28"
            style={{ objectPosition: "50% 22%" }}
            fallback={
              <span className="flex h-[58px] w-[58px] items-center justify-center rounded-full bg-white/10">
                <TrophyIcon tier="platinum" size={34} glow />
              </span>
            }
          />
          <div className="text-left">
            <div className="text-[17px] font-medium text-white">
              {c.replay ? "白金展柜 · 重温时刻" : "已镌刻至白金展柜"}
            </div>
            <div className="mt-0.5 text-[14.5px] text-white/60">
              {c.date}
              {totalTrophies > 0 ? ` · ${totalTrophies}/${totalTrophies}` : ""}
              {g.playtimeSeconds > 0 ? ` · 游玩 ${formatPlaytime(g.playtimeSeconds)}` : ""}
            </div>
          </div>
        </motion.div>
      </div>

      <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 1.8 }}>
        <HintBar items={[{ g: "cross", label: "继续" }, { g: "circle", label: "跳过" }]} />
      </motion.div>
    </motion.div>
  );
}
