import { useEffect, useMemo } from "react";
import { motion } from "motion/react";
import { SmartImg } from "./SmartImg";
import { TrophyIcon } from "./TrophyIcon";
import { HintBar } from "./Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { celebrate, type Celebration } from "../lib/toast";

/**
 * Full-screen platinum moment: light rays, shockwave, rising motes and a staged text reveal.
 * Any input dismisses after the first 1.2 s so the trophy is never skipped by an accidental press.
 */
export function PlatinumCelebration({ c }: { c: Celebration }) {
  const motes = useMemo(() => Array.from({ length: 46 }, (_, i) => ({ x: (i * 61.8) % 100, d: 5 + (i % 6), delay: -(i % 9) * 0.6, s: 2 + (i % 3) })), []);
  const t0 = useMemo(() => performance.now(), []);
  useEffect(() => {
    sfx.platinum();
    const t = setTimeout(() => celebrate.hide(), 11000);
    return () => clearTimeout(t);
  }, []);
  useActions(() => {
    if (performance.now() - t0 > 1200) celebrate.hide();
  });
  const g = c.game;
  const total = g.achTotal || g.trophies.length;
  return (
    <motion.div className="absolute inset-0 z-[70] overflow-hidden" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, transition: { duration: 0.6 } }} transition={{ duration: 0.5 }} onClick={() => celebrate.hide()}>
      <SmartImg srcs={g.hero} className="absolute inset-0 h-full w-full scale-110 object-cover blur-[40px]" />
      <div className="absolute inset-0" style={{ background: "radial-gradient(60% 60% at 50% 42%, rgba(30,50,90,.55), rgba(2,4,10,.94) 75%)" }} />

      {/* Rotating light rays */}
      <motion.div
        className="absolute left-1/2 top-[40%] h-[1800px] w-[1800px] -translate-x-1/2 -translate-y-1/2"
        initial={{ opacity: 0, scale: 0.6, rotate: 0 }}
        animate={{ opacity: 0.55, scale: 1, rotate: 360 }}
        transition={{ opacity: { duration: 1.2, delay: 0.4 }, scale: { duration: 1.6, delay: 0.4, ease: [0.2, 0.7, 0.2, 1] }, rotate: { duration: 60, ease: "linear", repeat: Infinity } }}
        style={{
          background: "repeating-conic-gradient(from 0deg, rgba(190,215,255,.18) 0deg 4deg, transparent 4deg 15deg)",
          maskImage: "radial-gradient(circle, #000 8%, transparent 55%)",
          WebkitMaskImage: "radial-gradient(circle, #000 8%, transparent 55%)",
        }}
      />
      {/* Shockwave rings */}
      {[0, 0.25].map((d) => (
        <motion.div key={d} className="absolute left-1/2 top-[40%] h-[300px] w-[300px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-[#cfe0ff]" initial={{ scale: 0.3, opacity: 0.9 }} animate={{ scale: 4.2, opacity: 0 }} transition={{ duration: 1.8, delay: 0.55 + d, ease: "easeOut" }} />
      ))}
      {motes.map((m, i) => (
        <span key={i} className="absolute rounded-full bg-white" style={{ left: `${m.x}%`, bottom: -10, width: m.s, height: m.s, boxShadow: "0 0 10px #bcd6ff", animation: `rise ${m.d}s linear ${m.delay}s infinite` }} />
      ))}

      <div className="absolute inset-x-0 top-[150px] flex flex-col items-center">
        <motion.div className="relative" initial={{ y: 220, scale: 0.3, opacity: 0, rotateY: -90 }} animate={{ y: 0, scale: 1, opacity: 1, rotateY: 0 }} transition={{ type: "spring", stiffness: 90, damping: 13, delay: 0.3 }} style={{ perspective: 800 }}>
          <div className="absolute -inset-24 rounded-full" style={{ background: "radial-gradient(circle, rgba(170,205,255,.55), transparent 62%)" }} />
          <motion.div animate={{ y: [0, -10, 0] }} transition={{ duration: 4, repeat: Infinity, ease: "easeInOut", delay: 1.6 }} className="relative">
            <TrophyIcon tier="platinum" size={340} glow />
            <div className="sweep absolute inset-0 overflow-hidden" style={{ maskImage: "radial-gradient(circle at 50% 45%, #000 30%, transparent 60%)", WebkitMaskImage: "radial-gradient(circle at 50% 45%, #000 30%, transparent 60%)" }} />
          </motion.div>
        </motion.div>

        <motion.div initial={{ opacity: 0, letterSpacing: "0.9em" }} animate={{ opacity: 1, letterSpacing: "0.5em" }} transition={{ duration: 1.4, delay: 1.1, ease: [0.2, 0.7, 0.2, 1] }} className="metal-text mt-4 pl-[0.5em] text-[30px] font-semibold">
          白金奖杯
        </motion.div>
        <motion.div initial={{ opacity: 0, y: 16, filter: "blur(10px)" }} animate={{ opacity: 1, y: 0, filter: "blur(0px)" }} transition={{ duration: 0.8, delay: 1.6 }} className="mt-5 max-w-[1300px] text-center text-[60px] font-semibold leading-tight">
          {g.name}
        </motion.div>
        <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.8, delay: 2.2 }} className="mt-5 flex items-center gap-6 text-[21px] text-white/70">
          <span>已获得全部 {total} 个奖杯</span>
          <span className="h-1.5 w-1.5 rounded-full bg-white/40" />
          <span>{g.tiers.gold.total} 金 · {g.tiers.silver.total} 银 · {g.tiers.bronze.total} 铜</span>
          <span className="h-1.5 w-1.5 rounded-full bg-white/40" />
          <span>1.8% 的玩家获得 · 极为稀有</span>
        </motion.div>
        <motion.div initial={{ opacity: 0, y: 20 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.7, delay: 2.8 }} className="mt-10 flex items-center gap-5 rounded-full border border-white/15 bg-white/[.06] py-2.5 pl-2.5 pr-7 backdrop-blur">
          <SmartImg srcs={g.cover} className="h-[56px] w-[56px] rounded-full object-cover" style={{ objectPosition: "50% 22%" }} />
          <div className="text-left">
            <div className="text-[17px]">{c.replay ? "奖杯柜 · 重温" : "已加入奖杯柜"}</div>
            <div className="text-[15px] text-white/55">{c.date} · 游玩 {g.hours} 小时</div>
          </div>
        </motion.div>
      </div>
      <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 3.2 }}>
        <HintBar items={[{ g: "cross", label: "继续" }]} />
      </motion.div>
    </motion.div>
  );
}
