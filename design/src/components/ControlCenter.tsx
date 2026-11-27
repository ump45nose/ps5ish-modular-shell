import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Home, LayoutGrid, Camera, Video, Volume2, Gamepad2, Gauge, Moon, Accessibility, Power, Bell, Download, NotebookPen, BatteryMedium } from "lucide-react";
import { SmartImg } from "./SmartImg";
import { TrophyIcon } from "./TrophyIcon";
import { Dialog, Menu } from "./Dialog";
import { OptionValue, stepOption, type OptionSpec } from "./Options";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { AUDIO_OUT, useSettings, type Settings } from "../lib/settings";
import { fmtSession, system, useSystem } from "../lib/system";
import { toast } from "../lib/toast";
import { pct, type Game } from "../data/games";
import type { Nav } from "../App";

const ICONS = [
  { k: "home", label: "主页", icon: Home },
  { k: "library", label: "游戏库", icon: LayoutGrid },
  { k: "capture", label: "截图", icon: Camera },
  { k: "record", label: "录像", icon: Video },
  { k: "audio", label: "音频", icon: Volume2 },
  { k: "pad", label: "手柄", icon: Gamepad2 },
  { k: "perf", label: "性能", icon: Gauge },
  { k: "night", label: "夜间", icon: Moon },
  { k: "a11y", label: "无障碍", icon: Accessibility },
  { k: "power", label: "电源", icon: Power },
] as const;
type IconKey = (typeof ICONS)[number]["k"];
type PopRow = { k: keyof Settings; label: string; spec: OptionSpec };
const POPS: Partial<Record<IconKey, PopRow[]>> = {
  audio: [
    { k: "audioOut", label: "输出设备", spec: { type: "choice", options: Object.entries(AUDIO_OUT).map(([v, label]) => ({ v, label: label.split(" · ")[0] })) } },
    { k: "volume", label: "音量", spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" } },
    { k: "monoAudio", label: "单声道", spec: { type: "toggle" } },
  ],
  pad: [
    { k: "vibration", label: "振动", spec: { type: "toggle" } },
    { k: "triggers", label: "自适应扳机", spec: { type: "toggle" } },
    { k: "virtualMouseSpeed", label: "虚拟鼠标速度", spec: { type: "slider", min: 1, max: 10, step: 1 } },
  ],
  perf: [{ k: "perfOverlay", label: "性能叠加层", spec: { type: "choice", options: [{ v: "off", label: "关闭" }, { v: "fps", label: "仅帧率" }, { v: "standard", label: "标准" }, { v: "detail", label: "详细" }] } }],
  a11y: [
    { k: "highContrast", label: "高对比度", spec: { type: "toggle" } },
    { k: "textSize", label: "文字大小", spec: { type: "choice", options: [{ v: "normal", label: "标准" }, { v: "large", label: "大" }, { v: "xlarge", label: "特大" }] } },
    { k: "screenReader", label: "屏幕朗读", spec: { type: "toggle" } },
  ],
};

/** 控制中心: opened with the Home button from anywhere, including over a running game. */
export function ControlCenter({ nav, onClose, onPower, current }: { nav: Nav; onClose: () => void; onPower: () => void; current: Game }) {
  const { s, set } = useSettings();
  const sys = useSystem();
  const session = sys.session;
  const game = session?.game ?? current;
  const [zone, setZone] = useState<"cards" | "icons">(session ? "cards" : "icons");
  const [c, setC] = useState(0);
  const [ic, setIc] = useState(0);
  const [pop, setPop] = useState<IconKey | null>(null);
  const [pr, setPr] = useState(0);
  const [dir, setDir] = useState(1);
  const [menu, setMenu] = useState(false);
  const [dialog, setDialog] = useState<null | "close" | "force">(null);
  const [flash, setFlash] = useState(0);
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, []);

  const cards = ["game", "notices", "downloads", "trophies", "notes"] as const;
  const unread = sys.notices.filter((n) => !n.read).length;
  const head = sys.downloads[0];

  const leave = (fn: () => void) => {
    if (session?.foreground) system.foreground(false);
    fn();
    onClose();
  };
  const closeGame = () => {
    const g = session!.game;
    const mins = Math.max(1, Math.round((Date.now() - session!.startedAt) / 60000));
    system.close();
    setDialog(null);
    onClose();
    nav.go("home");
    toast.push({ kind: "info", title: "欢迎回来", body: `${g.name} · 本次游玩 ${mins} 分钟` });
  };

  const runIcon = (k: IconKey) => {
    if (POPS[k]) return (sfx.open(), setPop(k), setPr(0));
    if (k === "home") return (sfx.confirm(), leave(() => nav.go("home")));
    if (k === "library") return (sfx.confirm(), leave(() => nav.go("library")));
    if (k === "capture") {
      setFlash((n) => n + 1);
      sfx.confirm();
      system.capture(game, "image");
      if (s.notifyDownload) toast.push({ kind: "info", title: "已保存截图", body: `${game.name} · 相册` });
      return;
    }
    if (k === "record") {
      if (!session) return (sfx.edge(), toast.push({ kind: "info", title: "录像仅在游戏中可用", body: "启动游戏后，在控制中心开始录像" }));
      sfx.toggle(!session.recording);
      if (session.recording) {
        system.capture(game, "video");
        toast.push({ kind: "info", title: "已保存录像", body: `${game.name} · 相册` });
      }
      system.record(!session.recording);
      return;
    }
    if (k === "night") return (sfx.toggle(!s.night), set("night", !s.night));
    if (k === "power") return (sfx.open(), onPower());
  };

  const runCard = (k: (typeof cards)[number]) => {
    sfx.confirm();
    if (k === "game") return session ? setMenu(true) : leave(() => nav.launch(game));
    if (k === "notices") return leave(() => nav.go("notifications"));
    if (k === "downloads") return leave(() => nav.go("downloads"));
    if (k === "trophies") return leave(() => nav.go("trophies", { game }));
    if (k === "notes") toast.push({ kind: "info", title: "笔记已保存", body: "按游戏保存，切换用户后互不可见" });
  };

  useActions((a) => {
    if (a === "quick" || (a === "back" && !pop)) return (sfx.back(), onClose());
    if (pop) {
      const rows = POPS[pop]!;
      const row = rows[pr];
      if (a === "up") pr > 0 ? (sfx.move("up"), setPr(pr - 1)) : sfx.edge();
      if (a === "down") pr < rows.length - 1 ? (sfx.move("down"), setPr(pr + 1)) : sfx.edge();
      if (a === "left" || a === "right" || a === "confirm") {
        const d = a === "left" ? -1 : 1;
        setDir(d);
        const v = stepOption(row.spec, s[row.k], d);
        if (v !== undefined) set(row.k, v as never);
      }
      if (a === "back") (sfx.back(), setPop(null));
      return;
    }
    if (zone === "cards") {
      if (a === "left") c > 0 ? (sfx.move("left"), setC(c - 1)) : sfx.edge();
      if (a === "right") c < cards.length - 1 ? (sfx.move("right"), setC(c + 1)) : sfx.edge();
      if (a === "down") (sfx.move("down"), setZone("icons"));
      if (a === "confirm") runCard(cards[c]);
      return;
    }
    if (a === "left") ic > 0 ? (sfx.move("left"), setIc(ic - 1)) : sfx.edge();
    if (a === "right") ic < ICONS.length - 1 ? (sfx.move("right"), setIc(ic + 1)) : sfx.edge();
    if (a === "up") (sfx.move("up"), setZone("cards"));
    if (a === "confirm") runIcon(ICONS[ic].k);
    if (a === "power") (sfx.open(), onPower());
  }, !menu && !dialog);

  const card = (k: (typeof cards)[number], w: number, children: React.ReactNode) => {
    const f = zone === "cards" && cards[c] === k && !pop;
    return (
      <div key={k} onClick={() => (setZone("cards"), setC(cards.indexOf(k)), runCard(k))} className={`relative h-[232px] flex-none cursor-pointer rounded-[20px] border border-white/10 p-5 ${f ? "pop" : ""}`} style={{ width: w, background: f ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.06)", ["--r" as string]: "20px" }}>
        {children}
        {f && <span className="focus-ring" style={{ inset: -7 }} />}
      </div>
    );
  };
  const label = (icon: React.ReactNode, t: string, extra?: React.ReactNode) => (
    <div className="flex items-center gap-2 text-[15px] text-white/60">
      {icon}
      {t}
      {extra}
    </div>
  );

  return (
    <motion.div className="absolute inset-0 z-[65]" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }}>
      <div className="absolute inset-0 bg-black/45" onClick={onClose} />
      <AnimatePresence>{flash > 0 && <motion.div key={flash} className="absolute inset-0 bg-white" initial={{ opacity: 0.85 }} animate={{ opacity: 0 }} transition={{ duration: 0.5 }} />}</AnimatePresence>
      <motion.div initial={{ y: 540 }} animate={{ y: 0 }} exit={{ y: 540 }} transition={{ duration: 0.32, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-x-0 bottom-0 h-[520px] border-t border-white/10 px-[96px] pt-7" style={{ background: "rgba(14,17,25,.94)", backdropFilter: "blur(36px)" }}>
        <div className="flex items-center justify-between">
          <div className="text-[24px] font-medium">控制中心</div>
          <div className="flex items-center gap-6 text-[16px] text-white/60">
            <span className="flex items-center gap-2"><BatteryMedium size={20} /> DualSense 80%</span>
            <span>{AUDIO_OUT[s.audioOut]}</span>
            <span className="tabular text-white/85">{new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })}</span>
          </div>
        </div>
        <div className="mt-5 flex gap-5">
          {card("game", 470, session ? (
            <div className="flex h-full gap-5">
              <SmartImg srcs={game.cover} className="h-full w-[128px] rounded-[12px] object-cover" />
              <div className="flex min-w-0 flex-col">
                {label(<span className="h-2 w-2 rounded-full bg-emerald-400" />, session.foreground ? "正在游玩" : "后台运行中")}
                <div className="mt-2 line-clamp-2 text-[22px] font-medium leading-snug">{game.name}</div>
                <div className="tabular mt-auto text-[30px] font-light">{fmtSession(Date.now() - session.startedAt)}</div>
                <div className="text-[14px] text-white/45">✕ 返回 / 关闭 / 覆盖层</div>
              </div>
            </div>
          ) : (
            <div className="flex h-full gap-5">
              <SmartImg srcs={game.cover} className="h-full w-[128px] rounded-[12px] object-cover opacity-80" />
              <div className="flex flex-col">
                {label(<span className="h-2 w-2 rounded-full bg-white/40" />, "没有运行中的游戏")}
                <div className="mt-2 line-clamp-2 text-[22px] font-medium leading-snug">{game.name}</div>
                <div className="mt-auto text-[16px] text-white/60">✕ 开始游戏</div>
              </div>
            </div>
          ))}
          {card("notices", 380, (
            <div className="flex h-full flex-col">
              {label(<Bell size={16} />, "通知", unread ? <span className="ml-1 rounded-full bg-[color:var(--glow)] px-2 text-[12px] font-semibold text-black">{unread}</span> : null)}
              <div className="mt-3 space-y-2.5">
                {sys.notices.slice(0, 3).map((n) => (
                  <div key={n.id} className="flex items-center gap-3 text-[16px]">
                    <span className="h-1.5 w-1.5 flex-none rounded-full" style={{ background: n.read ? "transparent" : "var(--glow)" }} />
                    <span className="truncate">{n.title}</span>
                    <span className="ml-auto flex-none text-[13px] text-white/40">{n.time}</span>
                  </div>
                ))}
              </div>
              <div className="mt-auto text-[14px] text-white/45">✕ 打开通知中心</div>
            </div>
          ))}
          {card("downloads", 320, (
            <div className="flex h-full flex-col">
              {label(<Download size={16} />, "下载")}
              {head ? (
                <>
                  <div className="mt-3 line-clamp-2 text-[19px] leading-snug">{head.name}</div>
                  <div className="text-[14px] text-white/50">{head.kind === "update" ? `更新 ${head.version}` : "安装"} · {head.source}</div>
                  <div className="mt-auto h-[5px] overflow-hidden rounded-full bg-white/12"><div className="h-full rounded-full bg-white" style={{ width: `${head.done * 100}%` }} /></div>
                  <div className="tabular mt-2 text-[14px] text-white/55">{head.paused ? "已暂停" : `${Math.round(head.done * 100)}% · ${head.speed.toFixed(1)} MB/s`}</div>
                </>
              ) : (
                <div className="mt-3 text-[17px] text-white/50">没有进行中的下载</div>
              )}
            </div>
          ))}
          {card("trophies", 300, (
            <div className="flex h-full flex-col">
              {label(<TrophyIcon tier="gold" size={18} />, "奖杯")}
              <div className="tabular mt-3 text-[40px] font-semibold leading-none">{game.achTotal ? `${pct(game)}%` : "—"}</div>
              <div className="text-[14px] text-white/50">{game.achTotal ? `${game.earned}/${game.achTotal}` : "暂无奖杯数据"}</div>
              <div className="mt-auto h-[5px] overflow-hidden rounded-full bg-white/12"><div className="h-full rounded-full" style={{ width: `${pct(game)}%`, background: "var(--glow)" }} /></div>
            </div>
          ))}
          {card("notes", 300, (
            <div className="flex h-full flex-col">
              {label(<NotebookPen size={16} />, "笔记")}
              <p className="mt-3 line-clamp-4 text-[16px] leading-relaxed text-white/80">下次从第三章营地出发；优先升级弓箭。隐藏商人在瀑布右侧的山洞。</p>
            </div>
          ))}
        </div>

        <div className="mt-8 flex justify-center gap-7">
          {ICONS.map((it, i) => {
            const f = zone === "icons" && ic === i;
            const Icon = it.icon;
            const on = (it.k === "night" && s.night) || (it.k === "record" && !!session?.recording) || (it.k === "perf" && s.perfOverlay !== "off");
            return (
              <button key={it.k} onClick={() => (setZone("icons"), setIc(i), runIcon(it.k))} className="relative flex w-[82px] flex-col items-center gap-2.5">
                <motion.span animate={{ scale: f ? 1.08 : 1 }} className="relative flex h-[68px] w-[68px] items-center justify-center rounded-full" style={{ background: f ? "#fff" : on ? "color-mix(in srgb, var(--glow) 40%, rgba(255,255,255,.1))" : "rgba(255,255,255,.1)", color: f ? "#000" : "#fff" }}>
                  <Icon size={28} strokeWidth={1.8} />
                  {it.k === "record" && session?.recording && <span className="absolute right-1 top-1 h-3 w-3 rounded-full bg-red-500" style={{ animation: "rec 1.2s infinite" }} />}
                </motion.span>
                <span className="text-[14px]" style={{ color: f ? "#fff" : "rgba(255,255,255,.5)" }}>{it.label}</span>
                <AnimatePresence>
                  {pop === it.k && POPS[it.k] && (
                    <motion.div initial={{ opacity: 0, y: 10, scale: 0.97 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: 8 }} transition={{ duration: 0.18 }} className="absolute bottom-[112px] z-10 w-[520px] rounded-[20px] border border-white/10 p-3 text-left shadow-2xl" style={{ background: "rgba(26,30,42,.98)", left: i > 6 ? "auto" : -40, right: i > 6 ? -40 : "auto" }}>
                      <div className="px-4 pb-2 pt-1 text-[15px] text-white/50">{it.label}</div>
                      {it.k === "pad" && (
                        <div className="mx-4 mb-3 flex items-center gap-4 rounded-[14px] bg-white/[.06] p-4">
                          <Gamepad2 size={34} />
                          <div className="flex-1">
                            <div className="text-[17px]">DualSense · 蓝牙</div>
                            <div className="mt-2 h-[6px] rounded-full bg-white/15"><div className="h-full w-[80%] rounded-full bg-emerald-400" /></div>
                          </div>
                          <span className="tabular text-[18px]">80%</span>
                        </div>
                      )}
                      {POPS[it.k]!.map((row, n) => (
                        <div key={row.k} className="relative flex items-center justify-between rounded-[12px] px-4 py-3">
                          {n === pr && <motion.span layoutId="cc-pop" className="absolute inset-0 rounded-[12px] bg-white/12" transition={{ type: "spring", stiffness: 520, damping: 40 }} />}
                          <span className="relative text-[18px]">{row.label}</span>
                          <span className="relative"><OptionValue spec={row.spec} value={s[row.k]} dir={dir} focused={n === pr} /></span>
                        </div>
                      ))}
                    </motion.div>
                  )}
                </AnimatePresence>
              </button>
            );
          })}
        </div>
      </motion.div>

      <AnimatePresence>
        {menu && session && (
          <Menu
            key="m"
            title="当前游戏"
            style={{ left: 96, bottom: 300 }}
            onClose={() => setMenu(false)}
            items={[
              { label: session.foreground ? "返回游戏" : "切回游戏", run: () => (setMenu(false), system.foreground(true), onClose()) },
              { label: "关闭游戏", run: () => (setMenu(false), setDialog("close")) },
              { label: "强制关闭", hint: "无响应时", danger: true, run: () => (setMenu(false), setDialog("force")) },
              session.game.source === "steam"
                ? { label: "打开 Steam 覆盖层", hint: "Shift+Tab", run: () => (setMenu(false), onClose(), toast.push({ kind: "info", title: "已打开 Steam 覆盖层", body: "好友、指南与浏览器由 Steam 提供" })) }
                : { label: "打开 Xbox Game Bar", hint: "Win+G", run: () => (setMenu(false), onClose(), toast.push({ kind: "info", title: "已打开 Xbox Game Bar", body: "音量混合与系统录制由 Windows 提供" })) },
              { label: "游戏配置", run: () => (setMenu(false), leave(() => nav.go("config", { game: session.game }))) },
            ]}
          />
        )}
      </AnimatePresence>
      <AnimatePresence>
        {dialog === "close" && session && (
          <Dialog key="close" title={`关闭《${session.game.name}》？`} body="未保存的进度可能会丢失。" buttons={[{ label: "关闭游戏", tone: "danger", run: closeGame }, { label: "取消", run: () => setDialog(null) }]} initial={1} onCancel={() => setDialog(null)} />
        )}
        {dialog === "force" && session && (
          <Dialog key="force" title={`强制关闭《${session.game.name}》？`} body="仅在游戏无响应时使用。会立即结束进程，未保存的进度会丢失。" buttons={[{ label: "强制关闭", tone: "danger", delay: 2000, run: closeGame }, { label: "取消", run: () => setDialog(null) }]} initial={1} onCancel={() => setDialog(null)} />
        )}
      </AnimatePresence>
    </motion.div>
  );
}
