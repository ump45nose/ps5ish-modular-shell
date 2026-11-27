import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Plus, HardDrive, MoreHorizontal, Globe, Play } from "lucide-react";
import { TopBar, TOP_ITEMS, type TopItem } from "../components/TopBar";
import { HintBar, Glyph } from "../components/Glyph";
import { Eq } from "../components/Eq";
import { Spec } from "../components/Spec";
import { useActions } from "../lib/input";
import { sfx, pad } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

type Service = { id: string; name: string; status: "connected" | "off" | "add"; detail: string; hue: number; mark: string };
const SERVICES: Service[] = [
  { id: "emby", name: "Emby", status: "connected", detail: "已连接 · 家庭媒体服务器 · 恢复上次网页登录会话", hue: 145, mark: "E" },
  { id: "jellyfin", name: "Jellyfin", status: "off", detail: "未连接 · 添加服务器地址后可用", hue: 265, mark: "J" },
  { id: "plex", name: "Plex", status: "off", detail: "未连接 · 规划中的服务样例", hue: 42, mark: "P" },
  { id: "local", name: "本地媒体", status: "connected", detail: "D:\\Media · 1,284 个文件 · 由 LocalVideo 解码", hue: 205, mark: "" },
  { id: "add", name: "添加服务", status: "add", detail: "任何声明 hubView 的插件都会出现在这里", hue: 220, mark: "" },
];

type Item = { title: string; sub: string; progress: number; hue: number; theme: string };
const CONTINUE: Item[] = [
  { title: "神雕侠侣", sub: "第 1 集 · 剩余 41:50", progress: 0.07, hue: 18, theme: "神雕侠侣 · 片头曲" },
  { title: "繁花", sub: "第 12 集 · 剩余 17:05", progress: 0.62, hue: 345, theme: "繁花 · 主题曲" },
  { title: "漫长的季节", sub: "第 5 集 · 剩余 30:12", progress: 0.35, hue: 95, theme: "漫长的季节 · 片尾曲" },
  { title: "沙丘：第二部", sub: "剩余 1:33:20", progress: 0.44, hue: 32, theme: "Dune: Part Two · Theme" },
  { title: "葬送的芙莉莲", sub: "第 9 集 · 剩余 12:00", progress: 0.5, hue: 190, theme: "葬送的芙莉莲 · OP" },
  { title: "流浪地球 2", sub: "剩余 34:40", progress: 0.8, hue: 210, theme: "流浪地球 2 · 主题" },
  { title: "星际穿越", sub: "剩余 2:16:00", progress: 0.2, hue: 230, theme: "Interstellar · Main Theme" },
];

const ANCHOR = 96;
const SMALL = 116;
const BIG = 174;
const GAP = 18;

export function Media({ nav }: { nav: Nav }) {
  const [zone, setZone] = useState<"top" | "rail" | "row">("rail");
  const [topIdx, setTopIdx] = useState(1);
  const [sel, setSel] = useState(0);
  const [row, setRow] = useState(0);
  const [web, setWeb] = useState(false);
  const svc = SERVICES[sel];
  const item = zone === "row" ? CONTINUE[row] : null;

  useEffect(() => {
    if (item) pad.start(140 + item.hue / 3);
    else pad.stop();
  }, [item?.title]);
  useEffect(() => () => pad.stop(), []);

  const pickTop = (k: TopItem) => {
    sfx.confirm();
    if (k === "games") nav.go("home");
    if (k === "settings") nav.go("settings");
    if (k === "downloads" || k === "notifications") nav.go(k);
    if (k === "profile") nav.go("users");
    if (k === "search") toast.push({ kind: "info", title: "影视搜索", body: "在 Emby 网页中使用原生搜索" });
  };

  const open = () => {
    sfx.confirm();
    if (svc.id === "emby") setWeb(true);
    else if (svc.status === "connected") toast.push({ kind: "info", title: svc.name, body: "本地媒体浏览沿用游戏库网格" });
    else toast.push({ kind: "info", title: svc.status === "add" ? "添加影视服务" : `连接 ${svc.name}`, body: "输入服务器地址，登录由服务网页负责" });
  };

  useActions((a) => {
    if (a === "quick") return false;
    if (zone === "top") {
      if (a === "left") setTopIdx((i) => (sfx.move(), Math.max(0, i - 1)));
      if (a === "right") setTopIdx((i) => (sfx.move(), Math.min(TOP_ITEMS.length - 1, i + 1)));
      if (a === "down" || a === "back") (sfx.move(), setZone("rail"));
      if (a === "confirm") pickTop(TOP_ITEMS[topIdx]);
      return;
    }
    if (zone === "rail") {
      if (a === "left" && sel > 0) (sfx.move(), setSel(sel - 1));
      if (a === "right" && sel < SERVICES.length - 1) (sfx.move(), setSel(sel + 1));
      if (a === "up") (sfx.move(), setZone("top"));
      if (a === "down") (sfx.move(), setZone("row"));
      if (a === "confirm") open();
      if (a === "back") (sfx.back(), nav.go("home"));
      return;
    }
    if (a === "left" && row > 0) (sfx.move(), setRow(row - 1));
    if (a === "right" && row < CONTINUE.length - 1) (sfx.move(), setRow(row + 1));
    if (a === "up" || a === "back") (a === "back" ? sfx.back() : sfx.move(), setZone("rail"));
    if (a === "confirm") (sfx.confirm(), setWeb(true));
  }, !web);

  const tileX = (i: number) => ANCHOR + (i - sel) * (SMALL + GAP) + (i > sel ? BIG - SMALL : 0);
  const bg = item ? posterBg(item.hue, 0.9) : `radial-gradient(120% 100% at 75% 0%, hsl(${svc.hue} 45% 22%), hsl(${svc.hue} 30% 8%) 55%, #05070d)`;

  return (
    <div className="absolute inset-0">
      <AnimatePresence initial={false}>
        <motion.div key={item?.title ?? svc.id} className="absolute inset-0" style={{ background: bg }} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.65 }} />
      </AnimatePresence>
      <div className="absolute inset-0" style={{ background: "linear-gradient(0deg, rgba(0,0,0,.7), transparent 55%), linear-gradient(90deg, rgba(0,0,0,.5), transparent 60%)" }} />
      {item && (
        <div className="pointer-events-none absolute right-[120px] top-[170px] text-right font-bold leading-none text-white/[.07]" style={{ fontSize: 260, writingMode: "vertical-rl" }}>
          {item.title.slice(0, 4)}
        </div>
      )}

      <TopBar section="media" focus={zone === "top" ? TOP_ITEMS[topIdx] : null} onPick={pickTop} />

      {SERVICES.map((s, i) => {
        const selected = i === sel;
        const size = selected ? BIG : SMALL;
        return (
          <div key={s.id} onClick={() => (selected ? open() : setSel(i))} className="absolute cursor-pointer" style={{ top: 124, width: size, height: size, transform: `translateX(${tileX(i)}px)`, opacity: i < sel ? 0 : 1, transition: "transform var(--slide-ms) cubic-bezier(.25,.8,.25,1), width var(--slide-ms), height var(--slide-ms), opacity var(--slide-ms)", ["--r" as string]: selected ? "22px" : "18px" }}>
            <div className={`relative h-full w-full ${selected && zone === "rail" ? "pop" : ""}`}>
              <div className={`flex h-full w-full items-center justify-center overflow-hidden ${selected ? "sweep relative" : ""}`} style={{ borderRadius: selected ? 22 : 18, background: s.status === "add" ? "rgba(255,255,255,.12)" : `linear-gradient(145deg, hsl(${s.hue} 55% 46%), hsl(${s.hue} 60% 22%))`, boxShadow: "0 10px 30px rgba(0,0,0,.4)" }}>
                {s.id === "add" ? <Plus size={selected ? 56 : 40} strokeWidth={1.5} /> : s.id === "local" ? <HardDrive size={selected ? 60 : 42} strokeWidth={1.4} /> : <span className="font-semibold" style={{ fontSize: selected ? 82 : 56 }}>{s.mark}</span>}
                {s.status === "off" && <span className="absolute inset-0 bg-black/35" />}
              </div>
              {selected && zone === "rail" && <span className="focus-ring" />}
            </div>
          </div>
        );
      })}
      <div className="absolute" style={{ left: ANCHOR + BIG + 24, top: 124 + SMALL + 14 }}>
        <div className="text-[26px] font-medium">{svc.name}</div>
        <div className="mt-1 text-[16px] text-white/60">{svc.status === "connected" ? "影视服务" : svc.status === "off" ? "未连接" : "扩展"}</div>
      </div>

      <AnimatePresence mode="wait">
        <motion.div key={svc.id} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }} className="absolute left-[96px] top-[372px]">
          <div className="text-[76px] font-bold leading-none tracking-tight">{svc.name}</div>
          <div className="mt-4 flex items-center gap-3 text-[19px] text-white/70">
            <span className="h-2.5 w-2.5 rounded-full" style={{ background: svc.status === "connected" ? "#5ee39b" : "rgba(255,255,255,.35)" }} />
            {svc.detail}
          </div>
          <div className="mt-7 flex items-center gap-5">
            <button onClick={open} className="flex h-[64px] items-center gap-3 rounded-full bg-white px-9 text-[22px] font-semibold text-[#0b0d12]">
              {svc.id === "emby" ? <><Globe size={22} /> 打开 Emby（全屏网页）</> : svc.status === "connected" ? "浏览" : svc.status === "add" ? "添加" : "连接"}
            </button>
            <span className="flex h-[64px] w-[64px] items-center justify-center rounded-full bg-white/15 backdrop-blur"><MoreHorizontal size={26} /></span>
          </div>
        </motion.div>
      </AnimatePresence>

      {/* Continue watching: vertical posters keep their 2:3 ratio (never squashed into game squares) */}
      <div className="absolute left-[96px] top-[690px]">
        <div className="mb-4 flex items-center gap-4 text-[21px]">
          <span className="font-medium">继续观看</span>
          <span className="text-[16px] text-white/45">来自 Emby · 服务器进度</span>
          {item && (
            <span className="ml-4 flex items-center gap-2.5 rounded-full bg-black/35 px-4 py-1.5 text-[15px] text-white/85 backdrop-blur">
              <Eq /> 主题曲 · {item.theme}
            </span>
          )}
        </div>
        <div className="flex gap-6">
          {CONTINUE.map((it, i) => {
            const f = zone === "row" && i === row;
            return (
              <div key={it.title} onClick={() => (setZone("row"), setRow(i))} className="w-[160px] cursor-pointer">
                <div className={`relative h-[240px] w-[160px] ${f ? "pop" : ""}`} style={{ ["--r" as string]: "10px" }}>
                  <Poster it={it} />
                  {f && <span className="focus-ring" style={{ inset: -7 }} />}
                </div>
                <div className="mt-3 truncate text-[16px]" style={{ color: f ? "#fff" : "rgba(255,255,255,.55)" }}>{it.sub}</div>
              </div>
            );
          })}
        </div>
      </div>
      <Spec style={{ left: 96, top: 660 }}>竖海报 2:3 · 160×240 · 不拉伸为方卡 · 选中切换背景并淡入剧集主题曲</Spec>
      <HintBar items={[{ g: "cross", label: zone === "row" ? "续播" : "打开" }, { g: "dpad", label: "向下 · 继续观看" }, { g: "circle", label: "返回" }]} />

      <AnimatePresence>{web && <EmbyWeb onExit={() => (sfx.back(), setWeb(false))} start={zone === "row" ? CONTINUE[row] : null} />}</AnimatePresence>
    </div>
  );
}

function posterBg(h: number, a = 1) {
  return `linear-gradient(160deg, hsla(${h} 55% 42% / ${a}), hsla(${(h + 30) % 360} 50% 16% / ${a}) 60%, hsla(${(h + 60) % 360} 40% 6% / ${a}))`;
}

function Poster({ it, w = 160, h = 240 }: { it: Item; w?: number; h?: number }) {
  return (
    <div className="relative overflow-hidden rounded-[10px] shadow-xl" style={{ width: w, height: h, background: posterBg(it.hue) }}>
      <div className="absolute right-3 top-3 font-bold leading-[1.05] tracking-wider text-white/90" style={{ writingMode: "vertical-rl", fontSize: w * 0.2 }}>
        {it.title}
      </div>
      <div className="absolute bottom-0 left-0 right-0 h-[4px] bg-black/40">
        <div className="h-full bg-white" style={{ width: `${it.progress * 100}%` }} />
      </div>
    </div>
  );
}

/** Mock of the full-screen Emby web page with the injected focus style and gamepad bridge. */
function EmbyWeb({ onExit, start }: { onExit: () => void; start: Item | null }) {
  const [loading, setLoading] = useState(true);
  const [f, setF] = useState<[number, number]>([0, 0]);
  const [playing, setPlaying] = useState<Item | null>(null);
  useEffect(() => {
    const t = setTimeout(() => {
      setLoading(false);
      if (start) setPlaying(start);
    }, 900);
    return () => clearTimeout(t);
  }, [start]);
  const rows = [CONTINUE, [...CONTINUE].reverse()];
  useActions((a) => {
    if (a === "options" || a === "triangle") return onExit();
    if (playing) {
      if (a === "back") (sfx.back(), setPlaying(null));
      if (a === "square") toast.push({ kind: "info", title: "暂停 / 继续", body: "网页视频由 Emby 原生播放器控制" });
      return;
    }
    const [r, c] = f;
    if (a === "left") setF([r, Math.max(0, c - 1)]);
    if (a === "right") setF([r, Math.min(rows[r].length - 1, c + 1)]);
    if (a === "up") setF([0, c]);
    if (a === "down") setF([1, c]);
    if (a === "confirm") (sfx.confirm(), setPlaying(rows[r][c]));
    if (a === "back") toast.push({ kind: "info", title: "网页后退", body: "已在 Emby 首页 · 按 ≡ Options 返回影视入口" });
    if (a === "quick") return false;
  });
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }} className="absolute inset-0 z-40 bg-[#101010]">
      {loading ? (
        <div className="flex h-full flex-col items-center justify-center gap-5 text-white/70">
          <span className="h-10 w-10 animate-spin rounded-full border-[3px] border-white/20 border-t-[#52b54b]" />
          <div className="text-[20px]">正在载入 Emby 网页…</div>
        </div>
      ) : playing ? (
        <div className="absolute inset-0" style={{ background: posterBg(playing.hue) }}>
          <div className="absolute inset-0 bg-black/40" />
          <div className="absolute bottom-[120px] left-[96px] right-[96px]">
            <div className="text-[44px] font-semibold">{playing.title}</div>
            <div className="mt-2 text-[20px] text-white/70">{playing.sub} · Emby 原生播放器（字幕 / 音轨使用网页控件）</div>
            <div className="mt-6 h-[5px] rounded-full bg-white/25"><div className="h-full rounded-full bg-[#52b54b]" style={{ width: `${playing.progress * 100}%` }} /></div>
          </div>
          <div className="absolute left-1/2 top-1/2 flex h-[110px] w-[110px] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/40"><Play size={48} fill="#fff" /></div>
        </div>
      ) : (
        <div className="px-[72px] pt-[44px]">
          <div className="flex items-center gap-10 text-[20px]">
            <span className="text-[30px] font-semibold text-[#52b54b]">emby</span>
            <span className="text-white">首页</span>
            <span className="text-white/55">电影</span>
            <span className="text-white/55">剧集</span>
            <span className="text-white/55">收藏</span>
          </div>
          {["继续观看", "最近添加"].map((label, r) => (
            <div key={label} className="mt-12">
              <div className="mb-4 text-[24px] font-medium">{label}</div>
              <div className="flex gap-6">
                {rows[r].map((it, c) => {
                  const focused = f[0] === r && f[1] === c;
                  return (
                    <div key={it.title} className="relative">
                      <Poster it={it} w={200} h={300} />
                      {focused && <span className="absolute -inset-[5px] rounded-[14px] border-[3px] border-[#52b54b] shadow-[0_0_24px_rgba(82,181,75,.6)]" />}
                      <div className="mt-3 w-[200px] truncate text-[16px] text-white/75">{it.title}</div>
                    </div>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
      )}
      <div className="absolute bottom-[34px] left-1/2 flex -translate-x-1/2 items-center gap-6 rounded-full bg-black/70 px-7 py-3 text-[16px] text-white/85 backdrop-blur">
        <span className="flex items-center gap-2"><Glyph kind="dpad" size={22} />移动焦点</span>
        <span className="flex items-center gap-2"><Glyph kind="cross" size={22} />点击 / 文字键盘</span>
        <span className="flex items-center gap-2"><Glyph kind="circle" size={22} />网页后退</span>
        <span className="flex items-center gap-2"><Glyph kind="square" size={22} />暂停 / 继续</span>
        <span className="flex items-center gap-2"><Glyph kind="options" size={22} />返回影视入口 · F10</span>
      </div>
    </motion.div>
  );
}
