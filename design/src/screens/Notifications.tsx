import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Bell, Download, Camera, BatteryLow, Hourglass, RefreshCw, Settings2 } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { system, useSystem, type Notice, type NoticeKind } from "../lib/system";
import { GAMES } from "../data/games";
import type { Nav } from "../App";

const FILTERS: { label: string; kinds: NoticeKind[] | null }[] = [
  { label: "全部", kinds: null },
  { label: "奖杯", kinds: ["trophy"] },
  { label: "下载与更新", kinds: ["download", "update"] },
  { label: "截图与录像", kinds: ["capture"] },
  { label: "系统", kinds: ["system", "battery", "limit"] },
];
const ICON: Record<NoticeKind, React.ReactNode> = {
  trophy: null,
  download: <Download size={24} />,
  update: <RefreshCw size={24} />,
  capture: <Camera size={24} />,
  system: <Settings2 size={24} />,
  battery: <BatteryLow size={24} className="text-amber-300" />,
  limit: <Hourglass size={24} />,
};
const ACTION: Partial<Record<NoticeKind, string>> = { trophy: "查看奖杯", download: "开始游戏", update: "查看下载", capture: "打开相册", battery: "手柄设置" };

/** 通知中心: history of everything that popped up (or was allowed to stay silent). */
export function Notifications({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const { s } = useSettings();
  const [zone, setZone] = useState<"filters" | "list">("list");
  const [f, setF] = useState(0);
  const [i, setI] = useState(0);
  const list = useMemo(() => sys.notices.filter((n) => !FILTERS[f].kinds || FILTERS[f].kinds!.includes(n.kind)), [sys.notices, f]);
  const cur = list[Math.min(i, list.length - 1)];
  const unread = sys.notices.filter((n) => !n.read).length;

  const act = (n: Notice) => {
    const g = GAMES.find((x) => x.appid === n.appid);
    sfx.confirm();
    if (n.kind === "trophy" && g) nav.go("trophies", { game: g });
    else if (n.kind === "download" && g) nav.launch(g);
    else if (n.kind === "update") nav.go("downloads");
    else if (n.kind === "capture") nav.go("captures");
    else if (n.kind === "battery") nav.go("settings");
  };

  useActions((a) => {
    if (a === "quick") return false;
    if (a === "triangle") return (sfx.confirm(), system.readAll());
    if (a === "square") return (sfx.back(), system.clearRead(), setI(0));
    if (a === "back") return (sfx.back(), nav.back());
    if (zone === "filters") {
      if (a === "up") f > 0 ? (sfx.move("up"), setF(f - 1), setI(0)) : sfx.edge();
      if (a === "down") f < FILTERS.length - 1 ? (sfx.move("down"), setF(f + 1), setI(0)) : sfx.edge();
      if (a === "right" || a === "confirm") (sfx.move("right"), setZone("list"));
      return;
    }
    if (a === "up") i > 0 ? (sfx.tick("up"), setI(i - 1)) : sfx.edge();
    if (a === "down") i < list.length - 1 ? (sfx.tick("down"), setI(i + 1)) : sfx.edge();
    if (a === "left") (sfx.move("left"), setZone("filters"));
    if (a === "confirm" && cur && ACTION[cur.kind]) act(cur);
  });

  let lastDay = "";
  const rowH = 104;
  const scroll = Math.max(0, i * rowH - 420);

  return (
    <div className="absolute inset-0" style={{ background: "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)" }}>
      <div className="absolute left-[96px] right-[96px] top-[56px] flex items-end justify-between">
        <div className="flex items-end gap-4">
          <span className="text-[34px] font-light">通知</span>
          <span className="pb-1.5 text-[18px] text-white/55">{unread ? `${unread} 条未读` : "全部已读"}</span>
        </div>
        <div className="flex gap-3 text-[16px] text-white/60">
          <span className="rounded-full bg-white/10 px-4 py-2">△ 全部标为已读</span>
          <span className="rounded-full bg-white/10 px-4 py-2">□ 清除已读</span>
        </div>
      </div>

      <div className="absolute left-[96px] top-[150px] w-[320px]">
        {FILTERS.map((x, k) => {
          const n = sys.notices.filter((m) => !x.kinds || x.kinds.includes(m.kind)).length;
          return (
            <div key={x.label} onClick={() => (setF(k), setI(0))} className="relative mb-1.5 flex cursor-pointer items-center justify-between rounded-[14px] px-6 py-4 text-[20px]" style={{ color: k === f ? "#fff" : "rgba(255,255,255,.58)" }}>
              {k === f && <motion.span layoutId="nf" className="absolute inset-0 rounded-[14px]" style={{ background: zone === "filters" ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.07)" }} />}
              {zone === "filters" && k === f && <span className="focus-ring" style={{ inset: -3, borderRadius: 17 }} />}
              <span className="relative">{x.label}</span>
              <span className="relative text-[16px] text-white/45">{n}</span>
            </div>
          );
        })}
        <div className="mt-8 rounded-[18px] bg-white/[.05] p-5 text-[15px] leading-relaxed text-white/60">
          <div className="mb-2 text-[16px] text-white/85">会打断游戏的通知</div>
          {[["奖杯", s.notifyTrophy], ["下载完成", s.notifyDownload], ["手柄电量低", s.notifyBattery], ["到达时长上限", s.notifyLimit], ["游戏更新", s.notifyUpdate]].map(([k, on]) => (
            <div key={String(k)} className="flex justify-between"><span>{k}</span><span style={{ color: on ? "var(--glow)" : undefined }}>{on ? "弹出" : "仅记录"}</span></div>
          ))}
          <div className="mt-2 text-white/40">设置 → 通知 中修改{s.dnd ? " · 游戏中免打扰已开启" : ""}</div>
        </div>
      </div>

      <div className="absolute bottom-[110px] left-[470px] right-[96px] top-[150px] overflow-hidden">
        {list.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-white/50"><Bell size={48} /> 没有通知</div>
        ) : (
          <div style={{ transform: `translateY(${-scroll}px)`, transition: "transform 200ms cubic-bezier(.3,.7,.3,1)" }} className="p-[10px]">
            {list.map((n, k) => {
              const head = n.day !== lastDay;
              lastDay = n.day;
              const g = GAMES.find((x) => x.appid === n.appid);
              const focused = zone === "list" && k === i;
              return (
                <div key={n.id}>
                  {head && <div className="mb-3 mt-4 px-2 text-[16px] text-white/45 first:mt-0">{n.day}</div>}
                  <div onClick={() => (setZone("list"), setI(k))} className={`relative mb-2.5 flex h-[94px] cursor-pointer items-center gap-5 rounded-[18px] px-5 ${focused ? "pop" : ""}`} style={{ background: focused ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.045)", ["--r" as string]: "18px" }}>
                    <span className="flex h-[60px] w-[60px] flex-none items-center justify-center overflow-hidden rounded-[14px] bg-white/8">
                      {n.kind === "trophy" ? <TrophyIcon tier={n.tier ?? "gold"} size={40} glow={n.tier === "platinum"} /> : g && n.kind !== "battery" && n.kind !== "system" && n.kind !== "limit" ? <SmartImg srcs={g.cover} className="h-full w-full object-cover" /> : ICON[n.kind]}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className={`truncate text-[20px] ${n.tier === "platinum" ? "metal-text font-semibold" : ""}`}>{n.title}</div>
                      <div className="truncate text-[16px] text-white/55">{n.body}</div>
                    </div>
                    <AnimatePresence>
                      {focused && ACTION[n.kind] && (
                        <motion.span initial={{ opacity: 0, x: 10 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0 }} className="rounded-full bg-white px-5 py-2 text-[16px] font-medium text-black">✕ {ACTION[n.kind]}</motion.span>
                      )}
                    </AnimatePresence>
                    <span className="w-[60px] text-right text-[15px] text-white/45">{n.time}</span>
                    <span className="h-2.5 w-2.5 flex-none rounded-full" style={{ background: n.read ? "transparent" : "var(--glow)" }} />
                    {focused && <span className="focus-ring" style={{ inset: -5 }} />}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
      <HintBar items={[{ g: "dpad", label: "浏览" }, { g: "cross", label: "执行" }, { g: "triangle", label: "全部已读" }, { g: "square", label: "清除已读" }, { g: "circle", label: "返回" }]} />
    </div>
  );
}
