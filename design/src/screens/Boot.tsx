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
        <svg width="120" height="120" viewBox="0 0 120 120" className="mb-10" style={{ filter: "drop-shadow(0 0 24px rgba(170,210,255,.6))" }}>
          <rect x="22" y="22" width="34" height="34" rx="9" fill="none" stroke="#fff" strokeWidth="4" />
          <rect x="64" y="22" width="34" height="34" rx="17" fill="#fff" />
          <rect x="22" y="64" width="34" height="34" rx="17" fill="none" stroke="#fff" strokeWidth="4" />
          <rect x="64" y="64" width="34" height="34" rx="9" fill="none" stroke="#fff" strokeWidth="4" opacity=".6" />
        </svg>
        <div className="text-[44px] font-light tracking-[0.42em] text-white">MODULAR SHELL</div>
        <div className="mt-4 text-[18px] tracking-[0.3em] text-white/50">PS5ISH · 0.8.0</div>
      </motion.div>
      <motion.div animate={{ opacity: ready && !leaving ? 1 : 0 }} className="absolute bottom-[120px] left-0 right-0 text-center text-[20px] text-white/70">
        按任意键或 ✕ 开始 · 声音将在交互后启用
      </motion.div>
    </motion.div>
  );
}
