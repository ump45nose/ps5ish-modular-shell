import { useEffect, useMemo, useState } from "react";
import { motion } from "motion/react";
import { useActions } from "../lib/input";
import { sfx, sound } from "../lib/sound";
import { useSettings } from "../lib/settings";

/** Boot: light dust rises, mark resolves, then hands off to the first home tile. */
export function Boot({ onDone }: { onDone: () => void }) {
  const { s } = useSettings();
  const [ready, setReady] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const dust = useMemo(() => Array.from({ length: 70 }, (_, i) => ({ x: (i * 137.5) % 100, d: 6 + ((i * 7) % 9), delay: -((i * 1.3) % 12), s: 1.5 + ((i * 3) % 4) })), []);
  useEffect(() => {
    const t = setTimeout(() => setReady(true), 1500);
    return () => clearTimeout(t);
  }, []);
  const go = () => {
    if (leaving) return;
    sound.unlock();
    window.setTimeout(() => sfx.boot(), 30);
    setLeaving(true);
    window.setTimeout(onDone, 900);
  };
  useActions(() => go());
  return (
    <motion.div className="absolute inset-0 cursor-pointer overflow-hidden" onClick={go} animate={{ opacity: leaving ? 0 : 1 }} transition={{ duration: 0.8, delay: leaving ? 0.1 : 0 }} style={{ background: "radial-gradient(70% 60% at 50% 55%, color-mix(in srgb, var(--glow) 22%, #0a1020), #020308 70%)" }}>
      {s.particles &&
        dust.map((p, i) => (
          <span key={i} className="absolute rounded-full bg-white" style={{ left: `${p.x}%`, bottom: -10, width: p.s, height: p.s, opacity: 0.7, boxShadow: "0 0 8px rgba(190,220,255,.9)", animation: `rise ${p.d}s linear ${p.delay}s infinite` }} />
        ))}
      <motion.div initial={{ opacity: 0, scale: 0.94, filter: "blur(14px)" }} animate={{ opacity: 1, scale: leaving ? 1.08 : 1, filter: "blur(0px)" }} transition={{ duration: 1.3, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-0 flex flex-col items-center justify-center">
        <svg width="128" height="128" viewBox="0 0 128 128" className="mb-10" style={{ filter: "drop-shadow(0 0 28px rgba(120,200,255,.55))" }}>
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
      <motion.div animate={{ opacity: ready && !leaving ? 1 : 0 }} className="absolute bottom-[120px] left-0 right-0 text-center text-[20px] text-white/70">
        按任意键或 ✕ 开始 · 声音将在交互后启用
      </motion.div>
    </motion.div>
  );
}
