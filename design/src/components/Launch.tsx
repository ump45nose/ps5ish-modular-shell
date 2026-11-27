import { useEffect, useState } from "react";
import { motion } from "motion/react";
import { SmartImg } from "./SmartImg";
import { HintBar } from "./Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import type { Game } from "../data/games";
import { PLAYED_TODAY, useSettings } from "../lib/settings";

/** Launch hand-off: home media is suspended for the whole session and resumes on return. */
export function Launch({ game, onExit }: { game: Game; onExit: () => void }) {
  const [phase, setPhase] = useState<"launch" | "running">("launch");
  const { s } = useSettings();
  useEffect(() => {
    const t = setTimeout(() => setPhase("running"), 2200);
    return () => clearTimeout(t);
  }, []);
  useActions((a) => {
    if (phase === "running" && (a === "back" || a === "confirm")) {
      sfx.back();
      onExit();
    }
    if (a === "quick") return false;
  });
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.5 }} className="absolute inset-0 z-50 bg-black">
      <motion.div className="absolute inset-0" initial={{ opacity: 0.55, scale: 1.05 }} animate={{ opacity: phase === "launch" ? 0.4 : 0.12, scale: 1 }} transition={{ duration: 2 }}>
        <SmartImg srcs={game.hero} className="h-full w-full object-cover" />
      </motion.div>
      <div className="absolute inset-0 flex flex-col items-center justify-center">
        <motion.div initial={{ scale: 0.6, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} transition={{ duration: 0.6, ease: [0.2, 0.7, 0.2, 1] }}>
          <SmartImg srcs={game.cover} className="h-[220px] w-[220px] rounded-[30px] object-cover shadow-2xl" style={{ objectPosition: "50% 22%" }} />
        </motion.div>
        <div className="mt-10 text-[30px] font-medium">{game.name}</div>
        {s.dailyLimit > 0 && <div className="mt-3 rounded-full bg-amber-200/15 px-4 py-1.5 text-[16px] text-amber-100/90">今日剩余 {s.dailyLimit - PLAYED_TODAY} 分钟 · 到时提醒，不强制结束</div>}
        {phase === "launch" ? (
          <div className="mt-5 flex items-center gap-3 text-[19px] text-white/65">
            <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />
            正在通过 Playnite 启动…
          </div>
        ) : (
          <div className="mt-5 text-center text-[19px] leading-relaxed text-white/60">
            游戏运行中 · 主页音乐与预告已暂停，退出游戏前不会恢复
            <br />
            <span className="text-white/40">（原型：按 ✕ / ○ 模拟退出游戏并返回首页）</span>
          </div>
        )}
      </div>
      {phase === "running" && <HintBar items={[{ g: "circle", label: "模拟退出游戏" }]} />}
    </motion.div>
  );
}
