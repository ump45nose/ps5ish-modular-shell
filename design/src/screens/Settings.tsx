import { Fragment, useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronLeft, ChevronRight, Moon, Hourglass, Play, Volume2 } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { HintBar } from "../components/Glyph";
import { TrophyIcon } from "../components/TrophyIcon";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { celebrate } from "../lib/toast";
import { DEFAULTS, MOTION, PRESETS, useSettings, type Settings as S } from "../lib/settings";
import { GAMES } from "../data/games";
import type { Nav } from "../App";

type Opt = { v: S[keyof S]; label: string };
type Row =
  | { k: keyof S; label: string; desc: string; type: "toggle" }
  | { k: keyof S; label: string; desc: string; type: "choice"; options: Opt[] }
  | { k: keyof S; label: string; desc: string; type: "slider"; min: number; max: number; step: number; unit?: string }
  | { k: string; label: string; desc: string; type: "action"; run: (nav: Nav) => void };

type Cat = { id: string; name: string; rows: Row[] };

const CATS: Cat[] = [
  {
    id: "preset",
    name: "主题预设",
    rows: [
      { k: "preset", label: "配色与氛围", desc: "共用 layout.ps5ish 布局；切换不改变内容库与进度", type: "choice", options: Object.entries(PRESETS).map(([v, p]) => ({ v: v as S["preset"], label: p.name })) },
      { k: "dynamicColor", label: "动态主题色", desc: "从当前游戏封面提取主色，作用于焦点光晕、进度与均衡器", type: "toggle" },
    ],
  },
  {
    id: "home",
    name: "首页",
    rows: [
      { k: "homeBg", label: "背景模式", desc: "预告优先：背景 → 主题曲 → 预告；轮播：主视觉与截图交叉淡入", type: "choice", options: [{ v: "trailer", label: "预告优先" }, { v: "slideshow", label: "壁纸轮播" }, { v: "static", label: "静态壁纸" }] },
      { k: "slideInterval", label: "轮播间隔", desc: "轮播 12 秒无操作后界面退场，只留壁纸", type: "slider", min: 4, max: 20, step: 2, unit: " 秒" },
      { k: "homeInfo", label: "游戏信息栏", desc: "简介、类型、评分、手柄与中文支持、开发商与发行日期", type: "toggle" },
      { k: "homeCount", label: "首页数量", desc: "独立于游戏库，退出设置后应用", type: "choice", options: [5, 9, 12, 16].map((v) => ({ v, label: `${v} 款` })) },
      { k: "homeSort", label: "首页排序", desc: "从游戏库打开的游戏会移到最前", type: "choice", options: [{ v: "recent", label: "最近游玩" }, { v: "name", label: "名称" }] },
    ],
  },
  {
    id: "immersive",
    name: "沉浸预览",
    rows: [
      { k: "trailerAutoplay", label: "自动播放预告", desc: "仅在“预告优先”背景模式下生效", type: "toggle" },
      { k: "trailerDelay", label: "预告等待", desc: "首帧确认后才淡入，慢速片源不会黑屏", type: "slider", min: 1, max: 6, step: 0.5, unit: " 秒" },
      { k: "immersiveUi", label: "沉浸模式", desc: "预告播放 5 秒无操作后界面退场，任意键恢复", type: "toggle" },
      { k: "trailerAudio", label: "预告原声接管", desc: "预告结束自动恢复当前主题曲；夜间模式下静音", type: "toggle" },
    ],
  },
  {
    id: "motion",
    name: "动效与焦点",
    rows: [
      { k: "motion", label: "动效包", desc: "柔和 260ms / 轻快 140ms；减少动效使用静态回退", type: "choice", options: Object.entries(MOTION).map(([v, m]) => ({ v: v as S["motion"], label: m.name })) },
      { k: "focusSweep", label: "焦点光带", desc: "停留 4.8 秒后 1.2 秒自左向右扫过，7 秒一周期", type: "toggle" },
      { k: "particles", label: "启屏光尘粒子", desc: "自选启屏视频时不叠加粒子", type: "toggle" },
    ],
  },
  {
    id: "sound",
    name: "声音",
    rows: [
      { k: "sound", label: "界面音效与主题曲", desc: "原创合成：空气瞬态 + 正弦，按方向左右声像，共享混响", type: "toggle" },
      { k: "volume", label: "音量", desc: "滑块视觉值 140ms 缓动，业务值立即保存到草稿", type: "slider", min: 0, max: 100, step: 10, unit: "%" },
      { k: "try-nav", label: "试听 · 导航", desc: "横条移动 / 网格移动 / 到达边界 / 切换标签", type: "action", run: () => { sfx.move("left"); setTimeout(() => sfx.tick("right"), 260); setTimeout(() => sfx.edge(), 520); setTimeout(() => sfx.tab(), 800); } },
      { k: "try-confirm", label: "试听 · 确认与返回", desc: "确认 / 打开页面 / 返回 / 开关", type: "action", run: () => { sfx.confirm(); setTimeout(() => sfx.open(), 380); setTimeout(() => sfx.back(), 820); setTimeout(() => sfx.toggle(true), 1150); } },
      { k: "try-trophy", label: "试听 · 奖杯", desc: "FM 铃声三连音", type: "action", run: () => sfx.trophy() },
    ],
  },
  {
    id: "trophy",
    name: "奖杯",
    rows: [
      { k: "trophySummary", label: "首页奖杯摘要", desc: "左奖杯 · 中完成度 · 右已获得，底部细进度线", type: "toggle" },
      { k: "trophyLayout", label: "奖杯页布局", desc: "两种布局独立实现，默认纵向", type: "choice", options: [{ v: "vertical", label: "纵向列表" }, { v: "horizontal", label: "横向卡片" }] },
      { k: "platinumCelebrate", label: "白金全屏庆祝", desc: "获得白金时播放全屏动画；关闭后只显示通知", type: "toggle" },
      { k: "try-plat", label: "预览白金庆祝", desc: "使用艾尔登法环的白金记录", type: "action", run: () => { const g = GAMES.find((x) => x.appid === 1245620)!; celebrate.show({ game: g, date: "2026-08-30 23:41", replay: true }); } },
    ],
  },
  {
    id: "library",
    name: "游戏库",
    rows: [
      { k: "libCols", label: "列数", desc: "默认六列紧密封面", type: "slider", min: 5, max: 8, step: 1, unit: " 列" },
      { k: "coverAspect", label: "封面比例", desc: "Steam 竖版封面在方形模式下居上裁切", type: "choice", options: [{ v: "square", label: "方形" }, { v: "portrait", label: "竖版 2:3" }] },
      { k: "libTitles", label: "显示标题", desc: "默认仅焦点项显示标题", type: "toggle" },
    ],
  },
  {
    id: "night",
    name: "夜间与家长",
    rows: [
      { k: "night", label: "夜间模式", desc: "降低亮度与暖色滤镜，音量上限 30%，预告静音", type: "toggle" },
      { k: "nightWindow", label: "自动夜间时段", desc: "时段内自动启用夜间模式", type: "choice", options: [{ v: "off", label: "关闭" }, { v: "22-7", label: "22:00–07:00" }, { v: "23-8", label: "23:00–08:00" }] },
      { k: "dailyLimit", label: "每日游玩上限", desc: "到时提醒，不强制结束游戏；顶栏显示剩余时间", type: "choice", options: [0, 60, 120, 180].map((v) => ({ v, label: v ? `${v / 60} 小时` : "不限" })) },
      { k: "ageLimit", label: "年龄分级过滤", desc: "按 Steam 年龄要求隐藏首页与游戏库中的游戏", type: "choice", options: [0, 12, 16, 18].map((v) => ({ v, label: v ? `${v}+ 以下` : "不限" })) },
    ],
  },
  {
    id: "proto",
    name: "原型",
    rows: [
      { k: "specs", label: "规格标注", desc: "在界面上显示尺寸与动效时长，供 WPF 实现对照", type: "toggle" },
      { k: "boot", label: "重播启屏", desc: "", type: "action", run: (nav) => nav.go("boot") },
      { k: "reset", label: "恢复默认设置", desc: "", type: "action", run: () => {} },
    ],
  },
];

const spring = { type: "spring", stiffness: 520, damping: 40 } as const;

export function Settings({ nav }: { nav: Nav }) {
  const { s, set } = useSettings();
  const [cat, setCat] = useState(0);
  const [pane, setPane] = useState<"cats" | "rows">("cats");
  const [r, setR] = useState(0);
  const [dir, setDir] = useState(1);
  const [pulse, setPulse] = useState(0);
  const rows = CATS[cat].rows;
  const row = rows[r];

  const change = (row: Row, d: number) => {
    setDir(d);
    setPulse((p) => p + 1);
    if (row.type === "toggle") {
      const v = !s[row.k];
      set(row.k, v as never);
      sfx.toggle(v);
    }
    if (row.type === "choice") {
      const i = row.options.findIndex((o) => o.v === s[row.k]);
      set(row.k, row.options[(i + d + row.options.length) % row.options.length].v as never);
      sfx.move(d < 0 ? "left" : "right");
    }
    if (row.type === "slider") {
      const cur = s[row.k] as number;
      const v = Math.max(row.min, Math.min(row.max, cur + d * row.step));
      if (v === cur) return sfx.edge();
      set(row.k, v as never);
      sfx.slider((v - row.min) / (row.max - row.min));
    }
  };
  const activate = (row: Row) => {
    if (row.type === "action") {
      sfx.confirm();
      if (row.k === "reset") Object.entries(DEFAULTS).forEach(([k, v]) => set(k as keyof S, v as never));
      else row.run(nav);
      setPulse((p) => p + 1);
    } else change(row, 1);
  };

  useActions((a) => {
    if (a === "quick") return false;
    if (pane === "cats") {
      if (a === "up") cat > 0 ? (sfx.move("up"), setCat(cat - 1)) : sfx.edge();
      if (a === "down") cat < CATS.length - 1 ? (sfx.move("down"), setCat(cat + 1)) : sfx.edge();
      if (a === "right" || a === "confirm") (sfx.open(), setPane("rows"), setR(0));
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
    if (a === "down") r < rows.length - 1 ? (sfx.move("down"), setR(r + 1)) : sfx.edge();
    if (a === "left") row.type === "toggle" || row.type === "action" ? (sfx.back(), setPane("cats")) : change(row, -1);
    if (a === "right" && row.type !== "action") change(row, 1);
    if (a === "confirm") activate(row);
    if (a === "back") (sfx.back(), setPane("cats"));
  });

  return (
    <div className="absolute inset-0">
      <Backdrop images={[]} vignette="none" tint="radial-gradient(100% 80% at 80% 0%, color-mix(in srgb, var(--glow) 18%, #0b0f19), var(--surface) 65%)" />
      <motion.div initial={{ opacity: 0, y: -10 }} animate={{ opacity: 1, y: 0 }} className="absolute left-[96px] top-[60px] text-[34px] font-light">设置</motion.div>

      {/* Categories: highlight pill slides between items */}
      <div className="absolute left-[96px] top-[146px] w-[400px]">
        {CATS.map((c, i) => (
          <motion.div
            key={c.id}
            initial={{ opacity: 0, x: -20 }}
            animate={{ opacity: 1, x: 0 }}
            transition={{ delay: i * 0.03, duration: 0.3 }}
            onClick={() => (setCat(i), setPane("rows"), setR(0))}
            className="relative mb-1.5 cursor-pointer rounded-[14px] px-6 py-[15px] text-[21px]"
            style={{ color: i === cat ? "#fff" : "rgba(255,255,255,.58)" }}
          >
            {i === cat && <motion.span layoutId="set-cat" transition={spring} className="absolute inset-0 rounded-[14px]" style={{ background: pane === "cats" ? "rgba(255,255,255,.17)" : "rgba(255,255,255,.07)" }} />}
            {pane === "cats" && i === cat && <motion.span layoutId="set-cat-ring" transition={spring} className="focus-ring" style={{ inset: -3, borderRadius: 17 }} />}
            <span className="relative flex items-center gap-3">
              {c.id === "night" && <Moon size={18} />}
              {c.name}
            </span>
          </motion.div>
        ))}
      </div>

      {/* Rows: stagger in per category */}
      <div className="absolute bottom-[120px] left-[540px] top-[146px] w-[820px] overflow-hidden rounded-[24px] border border-white/8 p-3" style={{ background: "rgba(255,255,255,.035)" }}>
        <AnimatePresence mode="wait">
          <motion.div key={cat} initial="hidden" animate="show" exit="exit" variants={{ show: { transition: { staggerChildren: 0.035 } } }}>
            {rows.map((rw, i) => {
              const f = pane === "rows" && i === r;
              return (
                <motion.div
                  key={rw.k}
                  variants={{ hidden: { opacity: 0, x: 26 }, show: { opacity: 1, x: 0, transition: { duration: 0.28, ease: [0.2, 0.7, 0.2, 1] } }, exit: { opacity: 0, x: -14, transition: { duration: 0.12 } } }}
                  onClick={() => (setPane("rows"), setR(i), activate(rw))}
                  className="relative flex cursor-pointer items-center justify-between rounded-[14px] px-7 py-[18px]"
                >
                  {f && <motion.span layoutId="set-row" transition={spring} className="absolute inset-0 rounded-[14px] bg-white/[.12]" />}
                  {f && <motion.span layoutId="set-row-ring" transition={spring} className="focus-ring" style={{ inset: -2, borderRadius: 14 }} />}
                  <div className="relative max-w-[480px]">
                    <div className="flex items-center gap-3 text-[21px]">
                      {rw.type === "action" && (rw.k.startsWith("try") ? <Volume2 size={19} className="text-white/60" /> : <Play size={17} className="text-white/60" />)}
                      {rw.label}
                    </div>
                    {rw.desc && <div className="mt-1 text-[15px] leading-snug text-white/50">{rw.desc}</div>}
                  </div>
                  <div className="relative">
                    <Value row={rw} s={s} dir={dir} focused={f} />
                  </div>
                </motion.div>
              );
            })}
          </motion.div>
        </AnimatePresence>
      </div>

      {/* Live preview */}
      <div className="absolute bottom-[120px] right-[96px] top-[146px] w-[424px] overflow-hidden rounded-[24px] border border-white/8" style={{ background: "rgba(0,0,0,.25)" }}>
        <div className="px-6 pt-5 text-[15px] tracking-wide text-white/45">实时预览</div>
        <AnimatePresence mode="wait">
          <motion.div key={CATS[cat].id} initial={{ opacity: 0, scale: 0.97 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }} className="absolute inset-x-0 bottom-0 top-[46px] p-6">
            <Preview id={CATS[cat].id} s={s} pulse={pulse} />
          </motion.div>
        </AnimatePresence>
      </div>

      <HintBar items={pane === "cats" ? [{ g: "cross", label: "进入" }, { g: "circle", label: "返回" }] : [{ g: "dpad", label: "调整" }, { g: "cross", label: "切换 / 试听" }, { g: "circle", label: "分类" }]} />
    </div>
  );
}

function Value({ row, s, dir, focused }: { row: Row; s: S; dir: number; focused: boolean }) {
  if (row.type === "action") return <ChevronRight size={22} className="text-white/40" />;
  if (row.type === "toggle") {
    const on = !!s[row.k];
    return (
      <motion.span animate={{ backgroundColor: on ? "var(--accent)" : "rgba(255,255,255,.2)" }} className="relative flex h-[34px] w-[62px] items-center rounded-full px-[3px]" style={{ justifyContent: on ? "flex-end" : "flex-start" }}>
        <motion.span layout transition={{ type: "spring", stiffness: 700, damping: 32 }} className="h-[28px] w-[28px] rounded-full shadow-md" style={{ background: on ? "#0b0d12" : "#fff" }} />
      </motion.span>
    );
  }
  if (row.type === "choice") {
    const label = row.options.find((o) => o.v === s[row.k])?.label;
    return (
      <span className="flex items-center gap-3 text-[20px]">
        <motion.span animate={{ x: focused ? -3 : 0, opacity: focused ? 1 : 0.4 }}><ChevronLeft size={20} /></motion.span>
        <span className="relative flex h-[30px] w-[150px] items-center justify-center overflow-hidden">
          <AnimatePresence mode="popLayout" initial={false} custom={dir}>
            <motion.span key={String(label)} custom={dir} initial={{ x: dir * 40, opacity: 0 }} animate={{ x: 0, opacity: 1 }} exit={{ x: -dir * 40, opacity: 0 }} transition={{ duration: 0.2, ease: [0.2, 0.7, 0.2, 1] }} className="absolute whitespace-nowrap">
              {label}
            </motion.span>
          </AnimatePresence>
        </span>
        <motion.span animate={{ x: focused ? 3 : 0, opacity: focused ? 1 : 0.4 }}><ChevronRight size={20} /></motion.span>
      </span>
    );
  }
  const v = s[row.k] as number;
  const f = (v - row.min) / (row.max - row.min);
  return (
    <span className="flex items-center gap-5">
      <span className="relative h-[6px] w-[240px] rounded-full bg-white/15">
        <motion.span className="absolute inset-y-0 left-0 rounded-full" style={{ background: "var(--accent)" }} animate={{ width: `${f * 100}%` }} transition={{ duration: 0.14, ease: "easeOut" }} />
        <motion.span className="absolute top-1/2 h-[22px] w-[22px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-white" animate={{ left: `${f * 100}%`, scale: focused ? 1 : 0.7, boxShadow: focused ? "0 0 0 6px color-mix(in srgb, var(--glow) 35%, transparent)" : "0 0 0 0 transparent" }} transition={{ duration: 0.14, ease: "easeOut" }} />
      </span>
      <span className="tabular w-[76px] text-right text-[20px]">{v}{row.unit}</span>
    </span>
  );
}

function useTicker(ms: number) {
  const [n, setN] = useState(0);
  useEffect(() => {
    const t = setInterval(() => setN((x) => x + 1), ms);
    return () => clearInterval(t);
  }, [ms]);
  return n;
}

function Preview({ id, s, pulse }: { id: string; s: S; pulse: number }) {
  const m = MOTION[s.motion];
  const tick = useTicker(1300);
  const sample = GAMES.find((g) => g.appid === 1340990)!;
  if (id === "preset")
    return (
      <div className="flex h-full flex-col gap-4">
        {Object.entries(PRESETS).map(([k, p]) => (
          <div key={k} className="relative flex flex-1 items-center gap-4 rounded-[16px] p-4" style={{ background: `linear-gradient(150deg, ${p.surface}, #000)` }}>
            {s.preset === k && <motion.span layoutId="pv-preset" transition={spring} className="absolute -inset-[5px] rounded-[20px] border-[3px]" style={{ borderColor: p.accent, boxShadow: `0 0 20px ${p.glow}66` }} />}
            <div className="flex gap-2">
              {[0, 1, 2].map((i) => <span key={i} className="h-[52px] w-[52px] rounded-[10px]" style={{ background: i === 0 ? (s.dynamicColor ? sample.accent : p.accent) : "rgba(255,255,255,.12)", transform: i === 0 ? "scale(1.1)" : "none" }} />)}
            </div>
            <div>
              <div className="text-[18px] font-medium">{p.name}</div>
              <div className="text-[13px] text-white/55">{p.note}</div>
            </div>
          </div>
        ))}
        <div className="text-[13px] text-white/45">{s.dynamicColor ? `动态主题色示例：浪人崛起 ${sample.accent}` : "动态主题色已关闭"}</div>
      </div>
    );
  if (id === "home") {
    const pos = tick % 4;
    return (
      <div className="relative h-full overflow-hidden rounded-[16px]" style={{ background: "#0a0d16" }}>
        <AnimatePresence>
          <motion.img key={s.homeBg === "slideshow" ? tick % sample.screens.length : 0} src={s.homeBg === "slideshow" ? sample.screens[tick % sample.screens.length] : sample.screens[0]} initial={{ opacity: 0 }} animate={{ opacity: 0.75 }} exit={{ opacity: 0 }} transition={{ duration: 0.8 }} className="absolute inset-0 h-full w-full object-cover" />
        </AnimatePresence>
        <div className="absolute inset-0 bg-gradient-to-t from-black/80 to-transparent" />
        <div className="absolute left-4 top-5 flex gap-2">
          {[0, 1, 2, 3, 4].map((i) => (
            <motion.span key={i} animate={{ width: i === pos ? 54 : 36, height: i === pos ? 54 : 36 }} transition={{ duration: m.slide / 1000 }} className="rounded-[8px] bg-white/30" style={{ outline: i === pos ? "2px solid #fff" : "none", outlineOffset: 3 }} />
          ))}
        </div>
        {s.homeInfo && (
          <div className="absolute right-4 top-[96px] w-[170px] space-y-1.5">
            <div className="h-2 w-[60%] rounded bg-white/50" />
            <div className="h-2 rounded bg-white/25" />
            <div className="h-2 w-[80%] rounded bg-white/25" />
            <div className="flex gap-1.5 pt-1"><span className="h-3 w-6 rounded bg-[#66cc33]" /><span className="h-3 w-10 rounded bg-white/25" /></div>
          </div>
        )}
        <div className="absolute bottom-5 left-5 right-5">
          <div className="text-[16px] font-medium">{s.homeBg === "trailer" ? "背景 → 主题曲 → 预告" : s.homeBg === "slideshow" ? `壁纸轮播 · 每 ${s.slideInterval} 秒` : "静态壁纸"}</div>
          {s.homeBg === "slideshow" && (
            <div className="mt-2 flex gap-1">
              {sample.screens.map((_, i) => <span key={i} className="h-1.5 rounded-full bg-white" style={{ width: i === tick % sample.screens.length ? 16 : 6, opacity: i === tick % sample.screens.length ? 1 : 0.4, transition: "all 300ms" }} />)}
            </div>
          )}
        </div>
      </div>
    );
  }
  if (id === "immersive") {
    const total = s.trailerDelay + 5 + 1;
    const marks = [
      { t: 0, l: "背景" },
      { t: 0.2, l: "主题曲" },
      { t: s.trailerDelay, l: "预告" },
      ...(s.immersiveUi ? [{ t: s.trailerDelay + 5, l: "沉浸" }] : []),
    ];
    return (
      <div className="flex h-full flex-col justify-center">
        <div className="relative h-[110px]">
          <div className="absolute left-0 right-0 top-[50px] h-[4px] rounded-full bg-white/15" />
          <motion.div key={`${total}-${s.immersiveUi}`} className="absolute top-[42px] h-[20px] w-[4px] rounded-full bg-white" initial={{ left: "0%" }} animate={{ left: "100%" }} transition={{ duration: total, repeat: Infinity, ease: "linear" }} />
          {marks.map((mk) => (
            <div key={mk.l} className="absolute top-0 -translate-x-1/2 text-center" style={{ left: `${(mk.t / total) * 100}%` }}>
              <div className="text-[13px] text-white/60">{mk.t}s</div>
              <div className="mx-auto mt-[18px] h-3 w-3 rotate-45" style={{ background: "var(--glow)" }} />
              <div className="mt-3 whitespace-nowrap text-[15px]">{mk.l}</div>
            </div>
          ))}
        </div>
        <div className="mt-10 text-[14px] leading-relaxed text-white/50">{s.trailerAutoplay ? "预告首帧确认后淡入；任意操作都会取消并重新计时。" : "已关闭自动预告，可在首页手动播放。"}</div>
      </div>
    );
  }
  if (id === "motion")
    return (
      <div className="flex h-full flex-col items-center justify-center gap-10">
        <div className="flex items-start gap-4">
          {[0, 1, 2].map((i) => {
            const on = tick % 3 === i;
            return (
              <motion.div key={i} animate={{ width: on ? 120 : 80, height: on ? 120 : 80 }} transition={{ duration: m.slide / 1000, ease: [0.25, 0.8, 0.25, 1] }} className="relative" style={{ ["--r" as string]: "16px" }}>
                <div className={`relative h-full w-full overflow-hidden rounded-[16px] ${on ? "sweep" : ""}`} style={{ background: `linear-gradient(145deg, hsl(${200 + i * 40} 50% 45%), hsl(${200 + i * 40} 50% 20%))` }} />
                {on && <span key={tick} className="focus-ring pop" />}
              </motion.div>
            );
          })}
        </div>
        <div className="text-center text-[15px] text-white/55">{m.name} · 切换 {m.slide}ms · 背景 {m.bg}ms · 视频淡入 {m.video}ms</div>
      </div>
    );
  if (id === "sound")
    return (
      <div className="flex h-full flex-col items-center justify-center gap-8">
        <div className="flex h-[140px] items-center gap-[5px]">
          {Array.from({ length: 32 }, (_, i) => (
            <motion.span key={`${pulse}-${i}`} className="w-[6px] rounded-full" style={{ background: "var(--glow)" }} initial={{ height: 6 }} animate={{ height: s.sound ? [6, 12 + Math.abs(Math.sin(i * 0.7 + pulse)) * 110 * (s.volume / 100), 6] : 6 }} transition={{ duration: 0.9, delay: i * 0.012, ease: "easeOut" }} />
          ))}
        </div>
        <div className="text-center text-[15px] leading-relaxed text-white/55">
          {s.sound ? `主音量 ${s.night ? Math.min(30, s.volume) : s.volume}%${s.night ? "（夜间上限 30%）" : ""}` : "声音已关闭"}
          <br />移动 85ms · 确认 170ms · 返回 140ms
        </div>
      </div>
    );
  if (id === "trophy")
    return (
      <div className="flex h-full flex-col items-center justify-center gap-6">
        <motion.div animate={{ rotateY: [0, 360] }} transition={{ duration: 6, repeat: Infinity, ease: "linear" }} style={{ perspective: 600 }}>
          <TrophyIcon tier="platinum" size={150} glow />
        </motion.div>
        <div className="metal-text text-[22px] font-semibold tracking-[0.3em]">白金奖杯</div>
        <div className="text-center text-[14px] text-white/55">{s.platinumCelebrate ? "全屏庆祝：光芒 · 冲击波 · 光尘 · 分段文字" : "仅右上角通知"}</div>
      </div>
    );
  if (id === "library") {
    const cols = s.libCols;
    return (
      <div className="grid gap-2" style={{ gridTemplateColumns: `repeat(${cols}, 1fr)` }}>
        {GAMES.slice(0, cols * 3).map((g, i) => (
          <motion.img layout key={g.appid} src={g.cover[0]} transition={{ duration: 0.25 }} className="w-full rounded-[3px] object-cover" style={{ aspectRatio: s.coverAspect === "square" ? "1" : "2/3", objectPosition: "50% 22%", outline: i === 0 ? "2px solid #fff" : "none", outlineOffset: 2 }} />
        ))}
      </div>
    );
  }
  if (id === "night")
    return (
      <div className="flex h-full flex-col gap-4">
        <div className="relative flex-1 overflow-hidden rounded-[16px]">
          <img src={sample.screens[1]} className="absolute inset-0 h-full w-full object-cover" />
          <motion.div className="absolute inset-y-0 right-0" animate={{ width: s.night ? "100%" : "50%" }} transition={{ duration: 0.5, ease: [0.2, 0.7, 0.2, 1] }} style={{ background: "rgba(40,20,0,.38)", backdropFilter: "brightness(.75) sepia(.25)" }} />
          <div className="absolute bottom-3 left-3 rounded-full bg-black/50 px-3 py-1 text-[13px]">{s.night ? "夜间模式已启用" : "← 正常 · 夜间 →"}</div>
        </div>
        <div className="flex items-center gap-3 rounded-[14px] bg-white/[.06] p-4 text-[15px]">
          <Hourglass size={18} />
          {s.dailyLimit ? `今日剩余 ${s.dailyLimit - 46} 分钟（已玩 46 分钟）` : "未设置每日上限"}
        </div>
        <div className="rounded-[14px] bg-white/[.06] p-4 text-[15px]">{s.ageLimit ? `已隐藏 ${GAMES.filter((g) => g.age > s.ageLimit).length} 款 ${s.ageLimit}+ 以上游戏` : "未启用年龄分级过滤"}</div>
      </div>
    );
  return (
    <div className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-[15px] text-white/60">
      {[["方向键 / WASD", "移动"], ["Enter / 空格", "✕ 确认"], ["Esc", "○ 返回"], ["X", "□"], ["T", "△ 奖杯"], ["O / F10", "≡ 选项"], ["Q", "快捷面板"], ["[ ]", "L1 / R1"]].map(([k, v]) => (
        <Fragment key={k}><span className="text-white/90">{k}</span><span>{v}</span></Fragment>
      ))}
    </div>
  );
}
