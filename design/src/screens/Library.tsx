import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Search, SlidersHorizontal, ArrowDownUp, Square, RectangleVertical, Heart, Delete } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { TrophyIcon } from "../components/TrophyIcon";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { pct, hasPlatinum, type Game } from "../data/games";
import { store } from "../lib/store";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

const TABS = ["你的游戏", "已安装", "收藏"] as const;
const TOOLS = ["filter", "sort", "search", "aspect"] as const;
const SORTS = ["最近游玩", "名称", "游玩时长", "奖杯进度"] as const;
const LEFT = 96;
const WIDTH = 1920 - LEFT * 2;
const GRID_TOP = 262;
const VIEW_H = 1080 - GRID_TOP - 120;
const KEYS = ["1234567890", "QWERTYUIOP", "ASDFGHJKL:", "ZXCVBNM-'", ["空格", "删除", "完成"]] as const;

export function Library({ games, nav, initial }: { games: Game[]; nav: Nav; initial?: { search?: boolean; focus?: number } }) {
  const { s, set } = useSettings();
  const [tab, setTab] = useState(0);
  const [zone, setZone] = useState<"head" | "grid">("grid");
  const [head, setHead] = useState(0); // 0..2 tabs, 3.. tools
  const [i, setI] = useState(0);
  const [sort, setSort] = useState(0);
  const [genre, setGenre] = useState(0);
  const [query, setQuery] = useState("");
  const [osk, setOsk] = useState<[number, number] | null>(initial?.search ? [1, 0] : null);

  const genres = useMemo(() => ["全部类型", ...Array.from(new Set(games.flatMap((g) => g.genres))).slice(0, 5)], [games]);
  const list = useMemo(() => {
    let l = games.filter((g) => (tab === 1 ? g.installed : tab === 2 ? g.favorite : true));
    if (genre) l = l.filter((g) => g.genres.includes(genres[genre]));
    if (query) l = l.filter((g) => g.name.toLowerCase().includes(query.toLowerCase()) || String(g.appid).includes(query));
    const by = [
      (a: Game, b: Game) => a.lastPlayedRank - b.lastPlayedRank,
      (a: Game, b: Game) => a.name.localeCompare(b.name, "zh"),
      (a: Game, b: Game) => b.hours - a.hours,
      (a: Game, b: Game) => pct(b) - pct(a),
    ][sort];
    return [...l].sort(by);
  }, [games, tab, genre, query, sort, genres]);

  useEffect(() => {
    if (initial?.focus) {
      const n = list.findIndex((g) => g.appid === initial.focus);
      if (n >= 0) setI(n);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => setI((n) => Math.min(n, Math.max(0, list.length - 1))), [list.length]);

  const cols = s.libCols;
  const gap = cols >= 8 ? 20 : 26;
  const tileW = (WIDTH - (cols - 1) * gap) / cols;
  const tileH = s.coverAspect === "square" ? tileW : tileW * 1.5;
  const rowH = tileH + gap + (s.libTitles ? 44 : 30);
  const row = Math.floor(i / cols);
  const rows = Math.ceil(list.length / cols);
  const maxScroll = Math.max(0, rows * rowH - VIEW_H + 20);
  const scroll = Math.min(maxScroll, row <= 0 ? 0 : (row - 0.35) * rowH);
  const focused = list[i];

  const runTool = (k: (typeof TOOLS)[number]) => {
    sfx.confirm();
    if (k === "filter") setGenre((g) => (g + 1) % genres.length);
    if (k === "sort") setSort((x) => (x + 1) % SORTS.length);
    if (k === "search") setOsk([1, 0]);
    if (k === "aspect") set("coverAspect", s.coverAspect === "square" ? "portrait" : "square");
  };

  const typeKey = (k: string) => {
    sfx.confirm();
    if (k === "删除") setQuery((q) => q.slice(0, -1));
    else if (k === "空格") setQuery((q) => q + " ");
    else if (k === "完成") {
      setOsk(null);
      setZone("grid");
      setI(0);
    } else setQuery((q) => q + k.toLowerCase());
  };

  // Physical keyboard typing while the on-screen keyboard is open.
  useEffect(() => {
    if (!osk) return;
    const h = (e: KeyboardEvent) => {
      if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && e.key !== " ") {
        e.stopPropagation();
        e.preventDefault();
        setQuery((q) => q + e.key.toLowerCase());
      } else if (e.key === "Backspace") {
        e.stopPropagation();
        e.preventDefault();
        setQuery((q) => q.slice(0, -1));
      }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [osk]);

  useActions((a) => {
    if (a === "quick") return false;
    if (osk) {
      const [r, c] = osk;
      const rowKeys = KEYS[r];
      if (a === "left") setOsk([r, Math.max(0, c - 1)]);
      if (a === "right") setOsk([r, Math.min(rowKeys.length - 1, c + 1)]);
      if (a === "up") setOsk([Math.max(0, r - 1), Math.min(c, KEYS[Math.max(0, r - 1)].length - 1)]);
      if (a === "down") setOsk([Math.min(KEYS.length - 1, r + 1), Math.min(c, KEYS[Math.min(KEYS.length - 1, r + 1)].length - 1)]);
      if (["left", "right", "up", "down"].includes(a)) sfx.move();
      if (a === "confirm") typeKey(rowKeys[c]);
      if (a === "square") typeKey("删除");
      if (a === "back") {
        sfx.back();
        setOsk(null);
      }
      return;
    }
    if (zone === "head") {
      if (a === "left") setHead((h) => (sfx.move(), Math.max(0, h - 1)));
      if (a === "right") setHead((h) => (sfx.move(), Math.min(TABS.length + TOOLS.length - 1, h + 1)));
      if (a === "down") {
        sfx.move();
        setZone("grid");
      }
      if (a === "confirm") {
        if (head < TABS.length) {
          sfx.confirm();
          setTab(head);
          setI(0);
          setZone("grid");
        } else runTool(TOOLS[head - TABS.length]);
      }
      if (a === "back") (sfx.back(), nav.go("home"));
      if (a === "l1" || a === "r1") switchTab(a === "l1" ? -1 : 1);
      return;
    }
    const n = list.length;
    if (a === "left") i % cols > 0 ? (sfx.tick("left"), setI(i - 1)) : sfx.edge();
    if (a === "right") i % cols < cols - 1 && i + 1 < n ? (sfx.tick("right"), setI(i + 1)) : sfx.edge();
    if (a === "down") {
      if (i + cols < n) (sfx.tick("down"), setI(i + cols));
      else if (row < rows - 1) (sfx.tick("down"), setI(n - 1));
      else sfx.edge();
    }
    if (a === "up") {
      sfx.tick("up");
      if (i - cols >= 0) setI(i - cols);
      else {
        setHead(tab);
        setZone("head");
      }
    }
    if (a === "l1" || a === "r1") switchTab(a === "l1" ? -1 : 1);
    if (a === "confirm" && focused) (sfx.confirm(), nav.go("home", { game: focused }));
    if (a === "triangle" && focused) (sfx.confirm(), nav.go("trophies", { game: focused }));
    if (a === "square" && focused) {
      sfx.confirm();
      store.toggleFavorite(focused.appid);
      toast.push({ kind: "info", title: focused.favorite ? "已取消收藏" : "已加入收藏", body: focused.name });
    }
    if (a === "options") (sfx.confirm(), setOsk([1, 0]));
    if (a === "back") (sfx.back(), nav.go("home"));
  });

  function switchTab(d: number) {
    sfx.tab();
    setTab((t) => (t + d + TABS.length) % TABS.length);
    setI(0);
  }

  const toolIcon = { filter: SlidersHorizontal, sort: ArrowDownUp, search: Search, aspect: s.coverAspect === "square" ? Square : RectangleVertical };

  return (
    <div className="absolute inset-0" style={s.dynamicColor && focused ? ({ ["--glow" as string]: focused.accent } as React.CSSProperties) : undefined}>
      <Backdrop images={focused ? focused.hero : []} blur={44} dim={0.5} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "color-mix(in srgb, var(--surface) 72%, transparent)" }} />

      {/* Header */}
      <div className="absolute left-[96px] right-[96px] top-[54px] flex items-center justify-between">
        <div className="text-[34px] font-light tracking-wide">游戏库</div>
        <div className="text-[18px] text-white/55">
          {list.length} 款游戏 · {SORTS[sort]}
          {genre ? ` · ${genres[genre]}` : ""}
          {query ? ` · “${query}”` : ""}
          {s.ageLimit ? ` · 已按 ${s.ageLimit}+ 分级过滤` : ""}
        </div>
      </div>
      <div className="absolute left-[96px] right-[96px] top-[132px] flex h-[78px] items-center justify-between border-b border-white/12">
        <div className="flex h-full items-center gap-12">
          {TABS.map((t, k) => (
            <button key={t} onClick={() => (setTab(k), setI(0))} className="relative h-full text-[24px]" style={{ color: tab === k ? "#fff" : "rgba(255,255,255,.55)", fontWeight: tab === k ? 600 : 400 }}>
              {t}
              <span className="absolute -bottom-px left-0 right-0 h-[3px] rounded-full bg-white" style={{ opacity: tab === k ? 1 : 0, transform: tab === k ? "scaleX(1)" : "scaleX(.4)", transition: "all 220ms" }} />
              {zone === "head" && head === k && <span className="focus-ring" style={{ inset: "14px -18px", ["--r" as string]: "12px" }} />}
            </button>
          ))}
        </div>
        <div className="flex items-center gap-4">
          {TOOLS.map((k, n) => {
            const Icon = toolIcon[k];
            const active = (k === "filter" && genre > 0) || (k === "search" && query);
            return (
              <button key={k} onClick={() => runTool(k)} className="relative flex h-[50px] w-[50px] items-center justify-center rounded-full" style={{ background: active ? "#fff" : "rgba(255,255,255,.12)", color: active ? "#000" : "#fff", ["--r" as string]: "999px" }}>
                <Icon size={22} strokeWidth={1.9} />
                {zone === "head" && head === TABS.length + n && <span className="focus-ring pop" style={{ inset: -6 }} />}
              </button>
            );
          })}
        </div>
      </div>
      <Spec style={{ left: 96, top: 214 }}>工具行 78 · 圆按钮 50×50 · 滚动 150ms 缓动 · {cols} 列 · 封面 {Math.round(tileW)}px</Spec>

      {/* Grid */}
      <div className="absolute overflow-hidden" style={{ left: LEFT - 14, right: LEFT - 14, top: GRID_TOP - 14, height: VIEW_H + 14 }}>
        <div className="relative" style={{ transform: `translateY(${-scroll}px)`, transition: "transform 150ms cubic-bezier(.3,.7,.3,1)", padding: 14 }}>
          {list.length === 0 && (
            <div className="flex h-[400px] flex-col items-center justify-center gap-3 text-white/60">
              <Search size={44} />
              <div className="text-[22px]">没有匹配的游戏</div>
              <div className="text-[16px] text-white/40">换个关键词，或清除筛选条件</div>
            </div>
          )}
          <div className="grid" style={{ gridTemplateColumns: `repeat(${cols}, ${tileW}px)`, columnGap: gap, rowGap: gap }}>
            {list.map((g, n) => {
              const f = zone === "grid" && n === i;
              return (
                <div key={g.appid} onMouseEnter={() => (setZone("grid"), setI(n))} onClick={() => nav.go("home", { game: g })} className="cursor-pointer" style={{ height: rowH - gap }}>
                  <div className={`relative ${f ? "pop" : ""}`} style={{ width: tileW, height: tileH, ["--r" as string]: "4px" }}>
                    <div className={`relative h-full w-full overflow-hidden rounded-[4px] bg-white/5 ${f ? "sweep" : ""}`} style={{ boxShadow: "0 8px 24px rgba(0,0,0,.4)" }}>
                      <SmartImg
                        srcs={g.cover}
                        className="h-full w-full object-cover"
                        style={{ objectPosition: s.coverAspect === "square" ? "50% 22%" : "center" }}
                        fallback={<div className="flex h-full w-full items-end p-4 text-[20px] font-semibold" style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}>{g.name}</div>}
                      />
                      {hasPlatinum(g) && (
                        <>
                          <span className="plat-edge" style={{ borderRadius: 4 }} />
                          <span className="absolute left-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/55 backdrop-blur">
                            <TrophyIcon tier="platinum" size={20} glow />
                          </span>
                        </>
                      )}
                      {g.favorite && (
                        <span className="absolute right-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/45 backdrop-blur">
                          <Heart size={15} fill="#fff" />
                        </span>
                      )}
                      {!g.installed && <span className="absolute bottom-0 left-0 right-0 bg-black/55 py-1 text-center text-[13px] text-white/80 backdrop-blur">未安装</span>}
                    </div>
                    {f && <span className={`focus-ring ${hasPlatinum(g) ? "platinum" : ""}`} style={{ inset: -7 }} />}
                  </div>
                  <div className="mt-3 truncate text-[17px]" style={{ opacity: f || s.libTitles ? 1 : 0, color: f ? "#fff" : "rgba(255,255,255,.65)", transition: "opacity 160ms" }}>
                    {g.name}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>

      {/* Focused game strip */}
      {focused && !osk && (
        <div className="absolute bottom-[40px] left-[96px] flex items-center gap-5 text-[17px] text-white/70">
          {focused.achTotal ? (
            <span className="flex items-center gap-2.5">
              <TrophyIcon tier={hasPlatinum(focused) ? "platinum" : "gold"} size={26} />
              <span className={hasPlatinum(focused) ? "metal-text font-semibold" : "text-white"}>{pct(focused)}%</span>
              <span>{focused.earned}/{focused.achTotal}</span>
            </span>
          ) : (
            <span>暂无奖杯数据</span>
          )}
          <span className="text-white/30">|</span>
          <span>已玩 {focused.hours} 小时</span>
          <span className="text-white/30">|</span>
          <span>{focused.genres.join(" / ")}</span>
        </div>
      )}
      {!osk && (
        <HintBar
          items={[
            { g: "cross", label: "打开" },
            { g: "triangle", label: "奖杯" },
            { g: "square", label: "收藏" },
            { g: "options", label: "搜索" },
            { g: "l1", label: "切换标签" },
          ]}
        />
      )}

      {/* On-screen keyboard */}
      <AnimatePresence>
        {osk && (
          <motion.div initial={{ y: 420 }} animate={{ y: 0 }} exit={{ y: 420 }} transition={{ duration: 0.28, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-x-0 bottom-0 z-30 border-t border-white/10 pb-10 pt-7" style={{ background: "rgba(14,17,25,.94)", backdropFilter: "blur(30px)" }}>
            <div className="mx-auto w-[1100px]">
              <div className="mb-6 flex items-center gap-4 border-b-2 border-white/70 pb-3 text-[28px]">
                <Search size={26} className="text-white/60" />
                <span className={query ? "text-white" : "text-white/40"}>{query || "搜索游戏名称"}</span>
                <span className="h-[30px] w-[2px] animate-pulse bg-white" />
              </div>
              <div className="flex flex-col gap-3">
                {KEYS.map((r, ri) => (
                  <div key={ri} className="flex justify-center gap-3">
                    {[...r].map((k, ci) => {
                      const f = osk[0] === ri && osk[1] === ci;
                      const wide = k.length > 1;
                      return (
                        <button key={k} onClick={() => typeKey(k)} className="relative flex h-[62px] items-center justify-center rounded-[10px] text-[22px]" style={{ width: wide ? 200 : 92, background: f ? "#fff" : "rgba(255,255,255,.1)", color: f ? "#000" : "#fff", transform: f ? "scale(1.06)" : "none", transition: "transform 120ms, background 120ms" }}>
                          {k === "删除" ? <Delete size={22} /> : k}
                        </button>
                      );
                    })}
                  </div>
                ))}
              </div>
              <div className="mt-6 flex justify-center gap-8 text-[16px] text-white/60">
                <span>□ 删除</span>
                <span>○ 关闭</span>
                <span>中文名称可用实体键盘输入</span>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
