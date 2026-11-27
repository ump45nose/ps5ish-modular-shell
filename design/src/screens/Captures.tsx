import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Play, Image as ImageIcon, Video } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Dialog, Menu } from "../components/Dialog";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { system, useSystem } from "../lib/system";
import { toast } from "../lib/toast";
import { GAMES } from "../data/games";
import type { Nav } from "../App";

const COLS = 5;

/** 相册: screenshots and clips captured from the control center, grouped by game. */
export function Captures({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const [zone, setZone] = useState<"filters" | "grid">("grid");
  const [f, setF] = useState(0);
  const [i, setI] = useState(0);
  const [view, setView] = useState<number | null>(null);
  const [menu, setMenu] = useState(false);
  const [del, setDel] = useState(false);
  const games = useMemo(() => [null, ...Array.from(new Set(sys.captures.map((c) => c.appid)))], [sys.captures]);
  const list = sys.captures.filter((c) => !games[f] || c.appid === games[f]);
  const cur = list[view ?? i];
  const name = (id: number) => GAMES.find((g) => g.appid === id)?.name ?? "本地游戏";

  useActions((a) => {
    if (a === "quick") return false;
    if (view !== null) {
      if (a === "left") view > 0 ? (sfx.move("left"), setView(view - 1)) : sfx.edge();
      if (a === "right") view < list.length - 1 ? (sfx.move("right"), setView(view + 1)) : sfx.edge();
      if (a === "options" || a === "confirm") (sfx.open(), setMenu(true));
      if (a === "back") (sfx.back(), setView(null));
      return;
    }
    if (a === "back") return (sfx.back(), nav.back());
    if (zone === "filters") {
      if (a === "left") f > 0 ? (sfx.move("left"), setF(f - 1), setI(0)) : sfx.edge();
      if (a === "right") f < games.length - 1 ? (sfx.move("right"), setF(f + 1), setI(0)) : sfx.edge();
      if (a === "down") (sfx.move("down"), setZone("grid"));
      return;
    }
    if (a === "left") i % COLS > 0 ? (sfx.tick("left"), setI(i - 1)) : sfx.edge();
    if (a === "right") i % COLS < COLS - 1 && i < list.length - 1 ? (sfx.tick("right"), setI(i + 1)) : sfx.edge();
    if (a === "down") i + COLS < list.length ? (sfx.tick("down"), setI(i + COLS)) : sfx.edge();
    if (a === "up") i >= COLS ? (sfx.tick("up"), setI(i - COLS)) : (sfx.move("up"), setZone("filters"));
    if (a === "confirm" && list[i]) (sfx.open(), setView(i));
  }, !menu && !del);

  const row = Math.floor(i / COLS);
  return (
    <div className="absolute inset-0" style={{ background: "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)" }}>
      <div className="absolute left-[96px] right-[96px] top-[56px] flex items-end justify-between">
        <span className="text-[34px] font-light">相册</span>
        <span className="flex gap-6 text-[17px] text-white/55">
          <span className="flex items-center gap-2"><ImageIcon size={18} /> {sys.captures.filter((c) => c.kind === "image").length} 张截图</span>
          <span className="flex items-center gap-2"><Video size={18} /> {sys.captures.filter((c) => c.kind === "video").length} 段录像</span>
        </span>
      </div>
      <div className="absolute left-[96px] right-[96px] top-[130px] flex gap-3 overflow-hidden">
        {games.map((g, k) => (
          <button key={g ?? "all"} onClick={() => (setF(k), setI(0))} className="relative h-[46px] flex-none rounded-full px-5 text-[17px]" style={{ background: k === f ? "#fff" : "rgba(255,255,255,.1)", color: k === f ? "#000" : "#fff", ["--r" as string]: "999px" }}>
            {g ? name(g) : "全部"}
            {zone === "filters" && k === f && <span className="focus-ring" style={{ inset: -6 }} />}
          </button>
        ))}
      </div>
      <div className="absolute bottom-[100px] left-[82px] right-[82px] top-[200px] overflow-hidden">
        <div className="grid gap-5 p-[14px]" style={{ gridTemplateColumns: `repeat(${COLS}, 1fr)`, transform: `translateY(${-Math.max(0, (row - 1) * 220)}px)`, transition: "transform 180ms" }}>
          {list.map((c, k) => {
            const focused = zone === "grid" && k === i;
            return (
              <div key={c.id} onClick={() => (setZone("grid"), setI(k), setView(k))} className={`relative aspect-video cursor-pointer ${focused ? "pop" : ""}`} style={{ ["--r" as string]: "12px" }}>
                <img src={c.src} className="h-full w-full rounded-[12px] object-cover" />
                {c.kind === "video" && (
                  <span className="absolute bottom-2 right-2 flex items-center gap-1.5 rounded-full bg-black/65 px-2.5 py-1 text-[13px]"><Play size={12} fill="#fff" /> {c.duration}</span>
                )}
                {c.date === "刚刚" && <span className="absolute left-2 top-2 rounded-full bg-[color:var(--glow)] px-2.5 py-0.5 text-[12px] font-semibold text-black">新</span>}
                {focused && <span className="focus-ring" style={{ inset: -7 }} />}
              </div>
            );
          })}
        </div>
      </div>
      {zone === "grid" && list[i] && <div className="absolute bottom-[44px] left-[96px] text-[17px] text-white/60">{name(list[i].appid)} · {list[i].date}</div>}
      <HintBar items={[{ g: "cross", label: "查看" }, { g: "circle", label: "返回" }]} />

      <AnimatePresence>
        {view !== null && cur && (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="absolute inset-0 z-30 bg-black">
            <AnimatePresence mode="wait">
              <motion.img key={cur.id} src={cur.src} initial={{ opacity: 0, scale: 0.98 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }} className="absolute inset-0 h-full w-full object-contain" />
            </AnimatePresence>
            {cur.kind === "video" && <div className="absolute left-1/2 top-1/2 flex h-[110px] w-[110px] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/45 backdrop-blur"><Play size={48} fill="#fff" /></div>}
            <div className="absolute inset-x-0 bottom-0 flex items-end justify-between bg-gradient-to-t from-black/85 to-transparent px-[96px] pb-[44px] pt-20">
              <div>
                <div className="text-[24px]">{name(cur.appid)}</div>
                <div className="text-[16px] text-white/55">{cur.kind === "video" ? `录像 · ${cur.duration}` : "截图"} · {cur.date} · {(view ?? 0) + 1}/{list.length}</div>
              </div>
              <div className="text-[16px] text-white/70">← → 切换 · ✕ 选项 · ○ 关闭</div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
      <AnimatePresence>
        {menu && cur && (
          <Menu
            key="m"
            title="截图选项"
            style={{ right: 96, bottom: 150 }}
            onClose={() => setMenu(false)}
            items={[
              { label: "设为首页壁纸", run: () => (setMenu(false), toast.push({ kind: "info", title: "已设为首页壁纸", body: `${name(cur.appid)} · 加入壁纸轮播` })) },
              { label: "用作此游戏背景", run: () => (setMenu(false), toast.push({ kind: "info", title: "已锁定为游戏背景", body: "自动素材不会再替换" })) },
              { label: "删除", danger: true, run: () => (setMenu(false), setDel(true)) },
            ]}
          />
        )}
        {del && cur && (
          <Dialog key="d" title="删除这张截图？" body="删除后无法恢复。" buttons={[{ label: "删除", tone: "danger", run: () => (system.deleteCapture(cur.id), setDel(false), setView(null)) }, { label: "取消", run: () => setDel(false) }]} initial={1} onCancel={() => setDel(false)} />
        )}
      </AnimatePresence>
    </div>
  );
}
