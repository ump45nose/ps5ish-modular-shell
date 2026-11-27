import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Search, SlidersHorizontal, ArrowDownUp, Square, RectangleVertical, Heart, Plus, Layers, EyeOff, FolderPlus } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { TrophyIcon } from "../components/TrophyIcon";
import { Keyboard } from "../components/Keyboard";
import { Menu } from "../components/Dialog";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { pct, hasPlatinum, GAMES, SOURCE_NAME, type Game, type Source } from "../data/games";
import { store } from "../lib/store";
import { system, useSystem } from "../lib/system";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

const TABS = ["你的游戏", "已安装", "收藏", "合集"] as const;
const TOOLS = ["source", "filter", "sort", "search", "add", "aspect"] as const;
const SORTS = ["最近游玩", "最近添加", "名称", "游玩时长", "奖杯进度"] as const;
const SOURCES: (Source | null)[] = [null, "steam", "local", "epic", "xbox"];
const LEFT = 96;
const WIDTH = 1920 - LEFT * 2;
const GRID_TOP = 262;
const VIEW_H = 1080 - GRID_TOP - 120;

type ColCard = { id: number; name: string; appids: number[]; hidden?: boolean };

export function Library({ games, nav, initial }: { games: Game[]; nav: Nav; initial?: { search?: boolean; focus?: number } }) {
  const { s, set } = useSettings();
  const sys = useSystem();
  const [tab, setTab] = useState(0);
  const [zone, setZone] = useState<"head" | "grid">("grid");
  const [head, setHead] = useState(0);
  const [i, setI] = useState(0);
  const [sort, setSort] = useState(0);
  const [genre, setGenre] = useState(0);
  const [src, setSrc] = useState(0);
  const [query, setQuery] = useState("");
  const [osk, setOsk] = useState(!!initial?.search);
  const [openCol, setOpenCol] = useState<ColCard | null>(null);
  const [menu, setMenu] = useState<null | "game" | "collect">(null);
  const [naming, setNaming] = useState<null | { forApp?: number }>(null);
  const [colName, setColName] = useState("");

  const hiddenGames = useMemo(() => GAMES.filter((g) => sys.hidden.has(g.appid)), [sys.hidden, sys.v]);
  const collections: ColCard[] = [...sys.collections, ...(hiddenGames.length ? [{ id: -1, name: "已隐藏", appids: hiddenGames.map((g) => g.appid), hidden: true }] : [])];
  const showCollections = tab === 3 && !openCol;

  const genres = useMemo(() => ["全部类型", ...Array.from(new Set(games.flatMap((g) => g.genres))).slice(0, 5)], [games]);
  const list = useMemo(() => {
    let l = openCol?.hidden ? hiddenGames : games;
    if (openCol) l = l.filter((g) => openCol.appids.includes(g.appid));
    else l = l.filter((g) => (tab === 1 ? g.installed : tab === 2 ? g.favorite : true));
    if (SOURCES[src]) l = l.filter((g) => g.source === SOURCES[src]);
    if (genre) l = l.filter((g) => g.genres.includes(genres[genre]));
    if (query) l = l.filter((g) => g.name.toLowerCase().includes(query.toLowerCase()));
    const by = [
      (a: Game, b: Game) => a.lastPlayedRank - b.lastPlayedRank,
      (a: Game, b: Game) => (b.source === "local" ? 1 : 0) - (a.source === "local" ? 1 : 0) || b.appid - a.appid,
      (a: Game, b: Game) => a.name.localeCompare(b.name, "zh"),
      (a: Game, b: Game) => b.hours - a.hours,
      (a: Game, b: Game) => pct(b) - pct(a),
    ][sort];
    return [...l].sort(by);
  }, [games, tab, genre, src, query, sort, genres, openCol, hiddenGames]);
  const count = showCollections ? collections.length + 1 : list.length;

  useEffect(() => {
    if (initial?.focus) {
      const n = list.findIndex((g) => g.appid === initial.focus);
      if (n >= 0) setI(n);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => setI((n) => Math.min(n, Math.max(0, count - 1))), [count]);

  const cols = showCollections ? 4 : s.libCols;
  const gap = cols >= 8 ? 20 : 26;
  const tileW = (WIDTH - (cols - 1) * gap) / cols;
  const tileH = showCollections ? tileW * 0.62 : s.coverAspect === "square" ? tileW : tileW * 1.5;
  const rowH = tileH + gap + (showCollections ? 54 : s.libTitles ? 44 : 30);
  const row = Math.floor(i / cols);
  const rows = Math.ceil(count / cols);
  const maxScroll = Math.max(0, rows * rowH - VIEW_H + 20);
  const scroll = Math.min(maxScroll, row <= 0 ? 0 : (row - 0.35) * rowH);
  const focused = showCollections ? undefined : list[i];

  const runTool = (k: (typeof TOOLS)[number]) => {
    sfx.confirm();
    if (k === "source") (setSrc((x) => (x + 1) % SOURCES.length), setI(0));
    if (k === "filter") (setGenre((g) => (g + 1) % genres.length), setI(0));
    if (k === "sort") setSort((x) => (x + 1) % SORTS.length);
    if (k === "search") setOsk(true);
    if (k === "add") nav.go("addlocal");
    if (k === "aspect") set("coverAspect", s.coverAspect === "square" ? "portrait" : "square");
  };

  function switchTab(d: number) {
    sfx.tab();
    setOpenCol(null);
    setTab((t) => (t + d + TABS.length) % TABS.length);
    setI(0);
  }

  useActions((a) => {
    if (a === "quick") return false;
    if (zone === "head") {
      if (a === "left") head > 0 ? (sfx.move("left"), setHead(head - 1)) : sfx.edge();
      if (a === "right") head < TABS.length + TOOLS.length - 1 ? (sfx.move("right"), setHead(head + 1)) : sfx.edge();
      if (a === "down") (sfx.move("down"), setZone("grid"));
      if (a === "confirm") {
        if (head < TABS.length) (sfx.tab(), setTab(head), setOpenCol(null), setI(0), setZone("grid"));
        else runTool(TOOLS[head - TABS.length]);
      }
      if (a === "back") (sfx.back(), nav.go("home"));
      if (a === "l1" || a === "r1") switchTab(a === "l1" ? -1 : 1);
      return;
    }
    const n = count;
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
      else (setHead(openCol ? 3 : tab), setZone("head"));
    }
    if (a === "l1" || a === "r1") switchTab(a === "l1" ? -1 : 1);
    if (showCollections) {
      if (a === "confirm") {
        sfx.open();
        if (i === collections.length) setNaming({});
        else (setOpenCol(collections[i]), setI(0));
      }
      if (a === "back") (sfx.back(), nav.go("home"));
      return;
    }
    if (a === "confirm" && focused) (sfx.confirm(), nav.go("home", { game: focused }));
    if (a === "triangle" && focused) (sfx.open(), nav.go("trophies", { game: focused }));
    if (a === "square" && focused) {
      sfx.confirm();
      store.toggleFavorite(focused.appid);
      toast.push({ kind: "info", title: focused.favorite ? "已取消收藏" : "已加入收藏", body: focused.name });
    }
    if (a === "options" && focused) (sfx.open(), setMenu("game"));
    if (a === "back") {
      sfx.back();
      if (openCol) (setOpenCol(null), setI(0));
      else nav.go("home");
    }
  }, !osk && !menu && !naming);

  const toolIcon = { source: Layers, filter: SlidersHorizontal, sort: ArrowDownUp, search: Search, add: Plus, aspect: s.coverAspect === "square" ? Square : RectangleVertical };
  const toolActive = (k: (typeof TOOLS)[number]) => (k === "filter" && genre > 0) || (k === "search" && !!query) || (k === "source" && src > 0);

  return (
    <div className="absolute inset-0" style={s.dynamicColor && focused ? ({ ["--glow" as string]: focused.accent } as React.CSSProperties) : undefined}>
      <Backdrop images={focused ? focused.hero : []} blur={44} dim={0.5} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "color-mix(in srgb, var(--surface) 72%, transparent)" }} />

      <div className="absolute left-[96px] right-[96px] top-[54px] flex items-center justify-between">
        <div className="text-[34px] font-light tracking-wide">{openCol ? <>合集 · <span className="font-normal">{openCol.name}</span></> : "游戏库"}</div>
        <div className="text-[18px] text-white/55">
          {showCollections ? `${collections.length} 个合集` : `${list.length} 款游戏 · ${SORTS[sort]}`}
          {SOURCES[src] ? ` · ${SOURCE_NAME[SOURCES[src]!]}` : ""}
          {genre ? ` · ${genres[genre]}` : ""}
          {query ? ` · “${query}”` : ""}
          {s.ageLimit ? ` · 已按 ${s.ageLimit}+ 分级过滤` : ""}
        </div>
      </div>
      <div className="absolute left-[96px] right-[96px] top-[132px] flex h-[78px] items-center justify-between border-b border-white/12">
        <div className="flex h-full items-center gap-12">
          {TABS.map((t, k) => (
            <button key={t} onClick={() => (setTab(k), setOpenCol(null), setI(0))} className="relative h-full text-[24px]" style={{ color: tab === k ? "#fff" : "rgba(255,255,255,.55)", fontWeight: tab === k ? 600 : 400 }}>
              {t}
              {tab === k && <motion.span layoutId="lib-tab" className="absolute -bottom-px left-0 right-0 h-[3px] rounded-full bg-white" transition={{ type: "spring", stiffness: 500, damping: 40 }} />}
              {zone === "head" && head === k && <span className="focus-ring" style={{ inset: "14px -18px", ["--r" as string]: "12px" }} />}
            </button>
          ))}
        </div>
        <div className="flex items-center gap-4">
          {TOOLS.map((k, n) => {
            const Icon = toolIcon[k];
            const active = toolActive(k);
            const f = zone === "head" && head === TABS.length + n;
            return (
              <button key={k} onClick={() => runTool(k)} className="relative flex h-[50px] items-center justify-center gap-2 rounded-full" style={{ width: k === "source" && src ? "auto" : 50, padding: k === "source" && src ? "0 18px" : 0, background: active ? "#fff" : "rgba(255,255,255,.12)", color: active ? "#000" : "#fff", ["--r" as string]: "999px" }}>
                <Icon size={22} strokeWidth={1.9} />
                {k === "source" && src > 0 && <span className="text-[16px] font-medium">{SOURCE_NAME[SOURCES[src]!]}</span>}
                {f && <span className="focus-ring pop" style={{ inset: -6 }} />}
                <AnimatePresence>
                  {f && (
                    <motion.span initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} className="absolute top-[62px] whitespace-nowrap rounded-full bg-black/70 px-3 py-1 text-[14px] text-white">
                      {{ source: "来源", filter: "类型", sort: `排序：${SORTS[sort]}`, search: "搜索", add: "添加本地游戏", aspect: "封面比例" }[k]}
                    </motion.span>
                  )}
                </AnimatePresence>
              </button>
            );
          })}
        </div>
      </div>
      <Spec style={{ left: 96, top: 214 }}>工具行 78 · 圆按钮 50×50 · 滚动 150ms 缓动 · {cols} 列 · 封面 {Math.round(tileW)}px</Spec>

      <div className="absolute overflow-hidden" style={{ left: LEFT - 14, right: LEFT - 14, top: GRID_TOP - 14, height: VIEW_H + 14 }}>
        <AnimatePresence mode="wait">
          <motion.div key={`${tab}-${openCol?.id ?? ""}`} initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.18 }}>
            <div className="relative" style={{ transform: `translateY(${-scroll}px)`, transition: "transform 150ms cubic-bezier(.3,.7,.3,1)", padding: 14 }}>
              {showCollections ? (
                <div className="grid" style={{ gridTemplateColumns: `repeat(${cols}, ${tileW}px)`, columnGap: gap, rowGap: gap }}>
                  {[...collections, null].map((c, n) => {
                    const f = zone === "grid" && n === i;
                    const covers = c ? c.appids.map((id) => GAMES.find((g) => g.appid === id)).filter(Boolean).slice(0, 4) as Game[] : [];
                    return (
                      <div key={c?.id ?? "new"} onClick={() => (setI(n), c ? setOpenCol(c) : setNaming({}))} className="cursor-pointer">
                        <div className={`relative ${f ? "pop" : ""}`} style={{ height: tileH, ["--r" as string]: "16px" }}>
                          <div className={`relative grid h-full w-full grid-cols-4 gap-1 overflow-hidden rounded-[16px] ${f ? "sweep" : ""}`} style={{ background: "rgba(255,255,255,.06)" }}>
                            {c ? covers.map((g) => <SmartImg key={g.appid} srcs={g.cover} className="h-full w-full object-cover" style={{ opacity: c.hidden ? 0.4 : 1 }} />) : (
                              <div className="col-span-4 flex items-center justify-center gap-3 text-[20px] text-white/70"><FolderPlus size={30} /> 新建合集</div>
                            )}
                            {c?.hidden && <span className="absolute inset-0 flex items-center justify-center"><EyeOff size={40} className="text-white/70" /></span>}
                          </div>
                          {f && <span className="focus-ring" style={{ inset: -7 }} />}
                        </div>
                        {c && <div className="mt-3 flex items-baseline justify-between"><span className="text-[19px]">{c.name}</span><span className="text-[15px] text-white/50">{c.appids.length} 款</span></div>}
                      </div>
                    );
                  })}
                </div>
              ) : (
                <>
                  {list.length === 0 && (
                    <div className="flex h-[400px] flex-col items-center justify-center gap-3 text-white/60">
                      <Search size={44} />
                      <div className="text-[22px]">{openCol ? "这个合集还没有游戏" : "没有匹配的游戏"}</div>
                      <div className="text-[16px] text-white/40">{openCol ? "在游戏上按 ≡ → 加入合集" : "换个关键词，或清除筛选条件"}</div>
                    </div>
                  )}
                  <div className="grid" style={{ gridTemplateColumns: `repeat(${cols}, ${tileW}px)`, columnGap: gap, rowGap: gap }}>
                    {list.map((g, n) => {
                      const f = zone === "grid" && n === i;
                      return (
                        <div key={g.appid} onMouseEnter={() => (setZone("grid"), setI(n))} onClick={() => nav.go("home", { game: g })} className="cursor-pointer" style={{ height: rowH - gap }}>
                          <div className={`relative ${f ? "pop" : ""}`} style={{ width: tileW, height: tileH, ["--r" as string]: "4px" }}>
                            <div className={`relative h-full w-full overflow-hidden rounded-[4px] bg-white/5 ${f ? `sweep ${hasPlatinum(g) ? "sweep-plat" : ""}` : ""}`} style={{ boxShadow: "0 8px 24px rgba(0,0,0,.4)", opacity: openCol?.hidden ? 0.5 : 1 }}>
                              <SmartImg
                                srcs={g.cover}
                                className="h-full w-full object-cover"
                                style={{ objectPosition: s.coverAspect === "square" ? "50% 22%" : "center" }}
                                fallback={<div className="flex h-full w-full items-end p-4 text-[20px] font-semibold" style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}>{g.name}</div>}
                              />
                              {hasPlatinum(g) && (
                                <>
                                  <span className="plat-edge" style={{ borderRadius: 4 }} />
                                  <span className="absolute left-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/55 backdrop-blur"><TrophyIcon tier="platinum" size={20} glow /></span>
                                </>
                              )}
                              {g.favorite && <span className="absolute right-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/45 backdrop-blur"><Heart size={15} fill="#fff" /></span>}
                              {g.source !== "steam" && <span className="absolute bottom-2.5 left-2.5 rounded-full bg-black/60 px-2.5 py-0.5 text-[12px] font-medium backdrop-blur">{SOURCE_NAME[g.source]}</span>}
                              {!g.installed && <span className="absolute bottom-0 left-0 right-0 bg-black/55 py-1 text-center text-[13px] text-white/80 backdrop-blur">未安装</span>}
                            </div>
                            {f && <span className={`focus-ring ${hasPlatinum(g) ? "platinum" : ""}`} style={{ inset: -7 }} />}
                          </div>
                          <div className="mt-3 truncate text-[17px]" style={{ opacity: f || s.libTitles ? 1 : 0, color: f ? "#fff" : "rgba(255,255,255,.65)", transition: "opacity 160ms" }}>{g.name}</div>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}
            </div>
          </motion.div>
        </AnimatePresence>
      </div>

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
          <span>{SOURCE_NAME[focused.source]}</span>
          <span className="text-white/30">|</span>
          <span>已玩 {focused.hours} 小时</span>
        </div>
      )}
      {!osk && (
        <HintBar
          items={
            showCollections
              ? [{ g: "cross", label: "打开" }, { g: "l1", label: "切换标签" }, { g: "circle", label: "返回" }]
              : [{ g: "cross", label: "打开" }, { g: "triangle", label: "奖杯" }, { g: "square", label: "收藏" }, { g: "options", label: "整理" }, { g: "l1", label: "切换标签" }]
          }
        />
      )}

      <AnimatePresence>
        {menu === "game" && focused && (
          <Menu
            key="gm"
            title={focused.name}
            style={{ right: 96, bottom: 120 }}
            onClose={() => setMenu(null)}
            items={[
              { label: "加入合集…", run: () => setMenu("collect") },
              { label: focused.favorite ? "取消收藏" : "加入收藏", run: () => (store.toggleFavorite(focused.appid), setMenu(null)) },
              { label: sys.hidden.has(focused.appid) ? "取消隐藏" : "隐藏游戏", hint: "从首页与游戏库移除", run: () => (system.toggleHidden(focused.appid), setMenu(null), toast.push({ kind: "info", title: sys.hidden.has(focused.appid) ? "已取消隐藏" : "已隐藏", body: `${focused.name} · 合集 → 已隐藏 中可恢复` })) },
              { label: "游戏配置", run: () => (setMenu(null), nav.go("config", { game: focused })) },
              { label: "查看奖杯", run: () => (setMenu(null), nav.go("trophies", { game: focused })) },
              { label: "沉浸档案", run: () => (setMenu(null), nav.go("archive", { game: focused })) },
            ]}
          />
        )}
        {menu === "collect" && focused && (
          <Menu
            key="cm"
            title="加入合集"
            style={{ right: 96, bottom: 120 }}
            onClose={() => setMenu("game")}
            items={[
              ...sys.collections.map((c) => ({ label: c.name, hint: c.appids.includes(focused.appid) ? "已加入 ✓" : `${c.appids.length} 款`, run: () => (system.addToCollection(c.id, focused.appid), sfx.toggle(!c.appids.includes(focused.appid))) })),
              { label: "新建合集…", run: () => (setMenu(null), setNaming({ forApp: focused.appid })) },
            ]}
          />
        )}
      </AnimatePresence>
      <AnimatePresence>
        {osk && (
          <Keyboard key="search" title="搜索游戏" value={query} onChange={(v) => (setQuery(v), setI(0))} placeholder="输入游戏名称" suggestions={games.map((g) => g.name)} onDone={() => (setOsk(false), setZone("grid"))} onClose={() => setOsk(false)} />
        )}
        {naming && (
          <Keyboard key="name" title="合集名称" value={colName} onChange={setColName} placeholder="例如：周末通关" zh onClose={() => setNaming(null)} onDone={(v) => {
            const name = v.trim() || "新合集";
            system.newCollection(name, naming.forApp);
            toast.push({ kind: "info", title: "已新建合集", body: naming.forApp ? `${name} · 已加入 1 款游戏` : name });
            setNaming(null);
            setColName("");
          }} />
        )}
      </AnimatePresence>
    </div>
  );
}
