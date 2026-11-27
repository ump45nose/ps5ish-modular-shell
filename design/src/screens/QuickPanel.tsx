import { useState } from "react";
import { motion } from "motion/react";
import { Home, LayoutGrid, Volume2, VolumeX, Settings2, X, NotebookPen, Target, Music2, Camera, Gamepad2, Moon, Sun } from "lucide-react";
import { SmartImg } from "../components/SmartImg";
import { Eq } from "../components/Eq";
import { TrophyIcon } from "../components/TrophyIcon";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import type { Game } from "../data/games";
import type { Nav } from "../App";

const CARDS = ["game", "notes", "goal", "music", "shots"] as const;

/** Standalone quick panel (Ctrl+Alt+Space): per-game notes and a manually tracked goal. */
export function QuickPanel({ game, nav, onClose }: { game: Game; nav: Nav; onClose: () => void }) {
  const { s, set } = useSettings();
  const [zone, setZone] = useState<"cards" | "icons">("cards");
  const [c, setC] = useState(1);
  const [ic, setIc] = useState(0);
  const ICONS = [
    { k: "home", icon: Home, label: "主页", run: () => nav.go("home") },
    { k: "lib", icon: LayoutGrid, label: "游戏库", run: () => nav.go("library") },
    { k: "trophy", icon: () => <TrophyIcon tier="gold" size={30} />, label: "奖杯", run: () => nav.go("trophies", { game }) },
    { k: "mute", icon: s.sound ? Volume2 : VolumeX, label: s.sound ? "静音" : "开启声音", run: () => set("sound", !s.sound) },
    { k: "night", icon: s.night ? Sun : Moon, label: s.night ? "关闭夜间" : "夜间模式", run: () => set("night", !s.night) },
    { k: "set", icon: Settings2, label: "设置", run: () => nav.go("settings") },
    { k: "close", icon: X, label: "关闭面板", run: () => {} },
  ];
  useActions((a) => {
    if (a === "back" || a === "quick") return (sfx.back(), onClose());
    if (zone === "cards") {
      if (a === "left") setC((i) => (sfx.move(), Math.max(0, i - 1)));
      if (a === "right") setC((i) => (sfx.move(), Math.min(CARDS.length - 1, i + 1)));
      if (a === "down") (sfx.move(), setZone("icons"));
      if (a === "confirm") {
        sfx.confirm();
        const k = CARDS[c];
        toast.push({ kind: "info", title: k === "notes" ? "笔记已保存" : k === "goal" ? "追踪目标已更新" : k === "music" ? "已暂停主题曲" : k === "shots" ? "截图已保存" : game.name, body: k === "notes" ? "按游戏 GUID 存储，宿主退出后保留" : k === "goal" ? "目标为手动记录，不读取平台进度" : undefined });
      }
      return;
    }
    if (a === "left") setIc((i) => (sfx.move(), Math.max(0, i - 1)));
    if (a === "right") setIc((i) => (sfx.move(), Math.min(ICONS.length - 1, i + 1)));
    if (a === "up") (sfx.move(), setZone("cards"));
    if (a === "confirm") {
      sfx.confirm();
      ICONS[ic].run();
      onClose();
    }
  });
  const card = (k: (typeof CARDS)[number], w: number, children: React.ReactNode) => {
    const f = zone === "cards" && CARDS[c] === k;
    return (
      <div key={k} onClick={() => (setZone("cards"), setC(CARDS.indexOf(k)))} className={`relative h-[250px] flex-none cursor-pointer rounded-[20px] border border-white/10 p-6 ${f ? "pop" : ""}`} style={{ width: w, background: f ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.06)", ["--r" as string]: "20px" }}>
        {children}
        {f && <span className="focus-ring" style={{ inset: -7 }} />}
      </div>
    );
  };
  const label = (icon: React.ReactNode, t: string) => <div className="flex items-center gap-2 text-[16px] text-white/60">{icon}{t}</div>;
  return (
    <motion.div className="absolute inset-0 z-40" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }}>
      <div className="absolute inset-0 bg-black/45" onClick={onClose} />
      <motion.div initial={{ y: 480 }} animate={{ y: 0 }} exit={{ y: 480 }} transition={{ duration: 0.32, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-x-0 bottom-0 h-[500px] border-t border-white/10 px-[96px] pt-8" style={{ background: "rgba(14,17,25,.93)", backdropFilter: "blur(36px)" }}>
        <div className="flex items-baseline justify-between">
          <div className="text-[26px] font-medium">快捷面板</div>
          <div className="text-[16px] text-white/45">Ctrl+Alt+Space · 独立进程 · 宿主退出后释放热键</div>
        </div>
        <div className="mt-6 flex gap-6">
          {card("game", 420, (
            <div className="flex h-full gap-5">
              <SmartImg srcs={game.cover} className="h-full w-[134px] rounded-[12px] object-cover" />
              <div className="flex flex-col">
                {label(<Gamepad2 size={17} />, "正在游玩")}
                <div className="mt-2 line-clamp-2 text-[22px] font-medium leading-snug">{game.name}</div>
                <div className="mt-auto tabular text-[30px] font-light">1:24:10</div>
                <div className="text-[14px] text-white/45">本次会话</div>
              </div>
            </div>
          ))}
          {card("notes", 400, (
            <div className="flex h-full flex-col">
              {label(<NotebookPen size={17} />, "笔记")}
              <p className="mt-3 text-[18px] leading-relaxed text-white/85">下次从第三章营地出发；优先升级弓箭。隐藏商人在瀑布右侧的山洞。</p>
              <div className="mt-auto text-[14px] text-white/40">已保存 · 21:56</div>
            </div>
          ))}
          {card("goal", 320, (
            <div className="flex h-full flex-col">
              {label(<Target size={17} />, "追踪目标")}
              <div className="mt-3 text-[20px] leading-snug">收集全部 30 个神社</div>
              <div className="mt-auto tabular text-[34px] font-semibold">19<span className="text-[20px] text-white/50">/30</span></div>
              <div className="mt-2 h-[5px] rounded-full bg-white/15"><div className="h-full w-[63%] rounded-full bg-white" /></div>
            </div>
          ))}
          {card("music", 300, (
            <div className="flex h-full flex-col">
              {label(<Music2 size={17} />, "音乐")}
              <div className="mt-3 line-clamp-2 text-[19px] leading-snug">{game.theme.title}</div>
              <div className="mt-auto flex items-center gap-3 text-white/70"><Eq /> 主题曲 · 循环</div>
            </div>
          ))}
          {card("shots", 340, (
            <div className="flex h-full flex-col">
              {label(<Camera size={17} />, "最近截图")}
              <div className="mt-3 grid flex-1 grid-cols-2 gap-2">
                {game.screens.slice(0, 2).map((src) => <img key={src} src={src} className="h-full w-full rounded-[8px] object-cover" />)}
              </div>
            </div>
          ))}
        </div>
        <div className="mt-8 flex justify-center gap-10">
          {ICONS.map((it, i) => {
            const f = zone === "icons" && ic === i;
            const Icon = it.icon;
            return (
              <button key={it.k} onClick={() => (it.run(), onClose())} className="flex flex-col items-center gap-2.5">
                <span className="relative flex h-[68px] w-[68px] items-center justify-center rounded-full" style={{ background: f ? "#fff" : "rgba(255,255,255,.1)", color: f ? "#000" : "#fff", ["--r" as string]: "999px" }}>
                  <Icon size={28} strokeWidth={1.8} />
                </span>
                <span className="text-[15px]" style={{ color: f ? "#fff" : "rgba(255,255,255,.5)" }}>{it.label}</span>
              </button>
            );
          })}
        </div>
      </motion.div>
    </motion.div>
  );
}
