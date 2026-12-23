import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowDown,
  ArrowUp,
  Blocks,
  CaseSensitive,
  Compass,
  EyeOff,
  Flag,
  FlaskConical,
  FolderPlus,
  Gamepad2,
  Heart,
  History,
  Layers,
  Plus,
  RectangleVertical,
  Search,
  Shapes,
  Sparkles,
  Square,
  Swords,
  Timer,
  Trophy,
  WandSparkles,
} from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { TrophyIcon } from "../components/TrophyIcon";
import { PlatformIcon } from "../components/PlatformIcon";
import { RunningChip } from "../components/RunningChip";
import { Keyboard } from "../components/Keyboard";
import { Dialog, Menu } from "../components/Dialog";
import { api, useAppSnapshot, type CollectionView, type GameSource, type GameView } from "../lib/bridge";
import { useGameGlow } from "../lib/color";
import { getLibraryViewState, setLibraryViewState, type SortDirection } from "../lib/libraryState";
import { useTabIndicator } from "../lib/useTabIndicator";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import { formatPlaytime, SOURCE_NAME, trophyPct } from "./HomeInfo";
import type { Nav } from "../App";

export interface LibraryProps {
  nav: Nav;
  initial?: {
    search?: boolean;
    gameId?: string;
    focus?: number;
  };
}

const TABS = ["你的游戏", "已安装", "收藏", "合集"] as const;
const TOOLS = ["source", "filter", "sort", "search", "add", "aspect"] as const;
// Only real backend-backed sort keys (no fabricated "recently added" timestamp).
const SORTS = ["最近游玩", "名称", "游玩时长", "奖杯进度"] as const;
const SORT_ICONS = [History, CaseSensitive, Timer, Trophy];
const SOURCES: (GameSource | "all")[] = ["all", "steam", "local", "epic", "xbox"];

const GENRE_ICONS: Record<string, typeof Layers> = {
  全部类型: Shapes,
  动作: Swords,
  冒险: Compass,
  角色扮演: WandSparkles,
  策略: Flag,
  模拟: Blocks,
  模拟经营: Blocks,
  独立: Sparkles,
  抢先体验: FlaskConical,
  本地: Gamepad2,
  开放世界: Compass,
  科幻: Sparkles,
  肉鸽: Swords,
  魂类: Swords,
  剧情: Compass,
  格斗: Swords,
  竞速: Flag,
  射击: Swords,
  生存恐怖: FlaskConical,
  回合制: Flag,
  平台跳跃: Gamepad2,
};

const LEFT = 96;
const WIDTH = 1920 - LEFT * 2;
const GRID_TOP = 262;
const VIEW_H = 1080 - GRID_TOP - 120;

interface ColCard {
  id: string;
  name: string;
  gameIds: string[];
  hidden?: boolean;
  collection?: CollectionView;
}

export function Library({ nav, initial }: LibraryProps) {
  const snapshot = useAppSnapshot();
  const { s, set } = useSettings();
  const saved = useMemo(() => getLibraryViewState(), []);

  const [tab, setTab] = useState(saved.tab);
  const [tabDirection, setTabDirection] = useState(1);
  const [zone, setZone] = useState<"head" | "grid">(saved.zone);
  const [head, setHead] = useState(saved.head);
  const [i, setI] = useState(saved.focusIndex);
  const [sort, setSort] = useState(Math.min(saved.sort, SORTS.length - 1));
  const [direction, setDirection] = useState<SortDirection>(saved.direction);
  const [plat, setPlat] = useState<GameSource | "all">(saved.plat);
  const [genre, setGenre] = useState(saved.genre);
  const [filterOpen, setFilterOpen] = useState<null | "source" | "filter" | "sort">(null);
  const [query, setQuery] = useState(saved.query);
  const [osk, setOsk] = useState(Boolean(initial?.search));
  const [openColId, setOpenColId] = useState<string | null>(saved.openColId);
  const [openHidden, setOpenHidden] = useState(saved.openHidden);
  const [menu, setMenu] = useState<null | "game" | "collect" | "colActions">(null);
  const [naming, setNaming] = useState<null | { editId?: string; forGameId?: string }>(null);
  const [colName, setColName] = useState("");
  const [deletingCol, setDeletingCol] = useState<CollectionView | null>(null);

  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const runningId = sessionActive ? session.gameId : null;

  const hiddenSet = useMemo(() => new Set(snapshot.hiddenIds), [snapshot.hiddenIds]);
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const runningGame = runningId ? gamesById.get(runningId) ?? null : null;

  const visibleGames = useMemo(
    () => snapshot.games.filter((g) => s.showHidden || !hiddenSet.has(g.id)),
    [snapshot.games, hiddenSet, s.showHidden],
  );
  const hiddenGames = useMemo(
    () => snapshot.games.filter((g) => hiddenSet.has(g.id)),
    [snapshot.games, hiddenSet],
  );

  const collections: ColCard[] = useMemo(
    () => [
      ...snapshot.collections.map((c) => ({ id: c.id, name: c.name, gameIds: c.gameIds, collection: c })),
      ...(hiddenGames.length > 0
        ? [{ id: "__hidden__", name: "已隐藏", gameIds: hiddenGames.map((g) => g.id), hidden: true }]
        : []),
    ],
    [snapshot.collections, hiddenGames],
  );

  const openCol: ColCard | null = useMemo(() => {
    if (openHidden) {
      return { id: "__hidden__", name: "已隐藏", gameIds: hiddenGames.map((g) => g.id), hidden: true };
    }
    if (!openColId) return null;
    const found = snapshot.collections.find((c) => c.id === openColId);
    return found ? { id: found.id, name: found.name, gameIds: found.gameIds, collection: found } : null;
  }, [openHidden, openColId, snapshot.collections, hiddenGames]);

  const showCollections = tab === 3 && !openCol;

  const genres = useMemo(() => {
    const raw = Array.from(new Set(snapshot.games.flatMap((g) => g.genres))).filter(Boolean);
    return ["全部类型", ...raw.slice(0, 8)];
  }, [snapshot.games]);

  const activeGenreLabel = genre && genres.includes(genre) ? genre : "全部类型";

  const list = useMemo(() => {
    let base: GameView[];
    if (openCol?.hidden) {
      base = hiddenGames;
    } else if (openCol) {
      const idSet = new Set(openCol.gameIds);
      base = snapshot.games.filter((g) => idSet.has(g.id));
    } else if (tab === 1) {
      base = visibleGames.filter((g) => g.installed);
    } else if (tab === 2) {
      base = visibleGames.filter((g) => g.favorite);
    } else {
      base = visibleGames;
    }

    if (plat !== "all") base = base.filter((g) => g.source === plat);
    if (activeGenreLabel !== "全部类型") base = base.filter((g) => g.genres.includes(activeGenreLabel));
    if (query.trim()) {
      const q = query.trim().toLowerCase();
      base = base.filter((g) => g.title.toLowerCase().includes(q));
    }

    const by = [
      (a: GameView, b: GameView) => {
        const ta = a.lastPlayedAt ? Date.parse(a.lastPlayedAt) : 0;
        const tb = b.lastPlayedAt ? Date.parse(b.lastPlayedAt) : 0;
        if (ta !== tb) return ta - tb;
        return a.playtimeSeconds - b.playtimeSeconds;
      },
      (a: GameView, b: GameView) => a.title.localeCompare(b.title, "zh"),
      (a: GameView, b: GameView) => a.playtimeSeconds - b.playtimeSeconds,
      (a: GameView, b: GameView) => trophyPct(a) - trophyPct(b),
    ][sort];

    const mult = direction === "asc" ? 1 : -1;
    return [...base].sort((a, b) => (by(a, b) || a.id.localeCompare(b.id)) * mult);
  }, [snapshot.games, visibleGames, hiddenGames, openCol, tab, plat, activeGenreLabel, query, sort, direction]);

  const count = showCollections ? collections.length + 1 : list.length;

  useEffect(() => {
    if (initial?.gameId) {
      const found = list.findIndex((g) => g.id === initial.gameId);
      if (found >= 0) {
        setI(found);
        setZone("grid");
      }
      return;
    }
    if (typeof initial?.focus === "number" && initial.focus >= 0) {
      setI(Math.min(initial.focus, Math.max(0, count - 1)));
      setZone("grid");
      return;
    }
    if (!showCollections && saved.focusedGameId) {
      const found = list.findIndex((g) => g.id === saved.focusedGameId);
      if (found >= 0) setI(found);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    setI((n) => Math.min(n, Math.max(0, count - 1)));
  }, [count]);

  const cols = showCollections ? 4 : Math.max(5, Math.min(8, s.libCols || 6));
  const gap = cols >= 8 ? 20 : 26;
  const tileW = (WIDTH - (cols - 1) * gap) / cols;
  const tileH = showCollections ? tileW * 0.62 : s.coverAspect === "square" ? tileW : tileW * 1.5;
  const captionH = showCollections ? 54 : s.libTitles ? 56 : 36;
  const rowH = tileH + gap + captionH;
  const safeIdx = Math.max(0, Math.min(i, Math.max(0, count - 1)));
  const row = Math.floor(safeIdx / cols);
  const rows = Math.max(1, Math.ceil(count / cols));
  const maxScroll = Math.max(0, rows * rowH - VIEW_H + 20);
  const scroll = Math.min(maxScroll, Math.max(0, row * rowH + tileH + captionH - VIEW_H));
  const focused = showCollections ? undefined : list[safeIdx];
  const focusedCol = showCollections && safeIdx < collections.length ? collections[safeIdx] : null;
  const reduced = s.motion === "reduced";
  const tabIndicator = useTabIndicator(tab, s.textSize, zone === "head" && head < TABS.length ? head : null);

  useEffect(() => {
    setLibraryViewState({
      tab,
      plat,
      genre: activeGenreLabel === "全部类型" ? "" : activeGenreLabel,
      sort,
      direction,
      query,
      openColId: openCol && !openCol.hidden ? openCol.id : null,
      openHidden: Boolean(openCol?.hidden),
      focusIndex: safeIdx,
      focusedGameId: focused?.id ?? null,
      scrollTop: scroll,
      zone,
      head,
    });
  }, [tab, plat, activeGenreLabel, sort, direction, query, openCol, safeIdx, focused?.id, scroll, zone, head]);

  const openGame = (game: GameView, index: number) => {
    setLibraryViewState({
      tab,
      plat,
      genre: activeGenreLabel === "全部类型" ? "" : activeGenreLabel,
      sort,
      direction,
      query,
      openColId: openCol && !openCol.hidden ? openCol.id : null,
      openHidden: Boolean(openCol?.hidden),
      focusIndex: index,
      focusedGameId: game.id,
      scrollTop: scroll,
      zone: "grid",
      head,
    });
    nav.go("home", { gameId: game.id, from: "library" });
  };

  const chooseTab = (next: number, dir = next > tab ? 1 : -1) => {
    if (next === tab && !openCol) return;
    sfx.tab();
    setTabDirection(dir);
    setOpenColId(null);
    setOpenHidden(false);
    setTab(next);
    setI(0);
  };

  const switchTab = (d: number) => chooseTab((tab + d + TABS.length) % TABS.length, d);

  const runTool = (k: (typeof TOOLS)[number]) => {
    sfx.confirm();
    if (k === "source" || k === "filter" || k === "sort") setFilterOpen(k);
    if (k === "search") setOsk(true);
    if (k === "add") nav.go("addlocal");
    if (k === "aspect") void set("coverAspect", s.coverAspect === "square" ? "portrait" : "square");
  };

  const toggleFavorite = (g: GameView) => {
    void api.libraryToggleFavorite(g.id).then(() => {
      toast.push({ kind: "info", title: g.favorite ? "已取消收藏" : "已加入收藏", body: g.title });
    });
  };

  const toggleHidden = (g: GameView) => {
    const nextHidden = !hiddenSet.has(g.id);
    void api.librarySetHidden(g.id, nextHidden).then(() => {
      toast.push({
        kind: "info",
        title: nextHidden ? "已隐藏游戏" : "已取消隐藏",
        body: nextHidden ? `${g.title} · 合集 → 已隐藏 中可恢复` : g.title,
      });
    });
  };

  const toggleInCollection = (col: CollectionView, gameId: string) => {
    const has = col.gameIds.includes(gameId);
    const nextIds = has ? col.gameIds.filter((id) => id !== gameId) : [...col.gameIds, gameId];
    sfx.toggle(!has);
    void api.collectionsAssign(col.id, nextIds).then(() => {
      toast.push({ kind: "info", title: has ? `已从“${col.name}”移出` : `已加入“${col.name}”` });
    });
  };

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (zone === "head") {
        if (a === "left") {
          if (head > 0) {
            const next = head - 1;
            if (head < TABS.length && next < TABS.length) chooseTab(next, -1);
            else sfx.move("left");
            setHead(next);
          } else {
            sfx.edge();
          }
        }
        if (a === "right") {
          if (head < TABS.length + TOOLS.length - 1) {
            const next = head + 1;
            if (head < TABS.length && next < TABS.length) chooseTab(next, 1);
            else sfx.move("right");
            setHead(next);
          } else {
            sfx.edge();
          }
        }
        if (a === "down") (sfx.move("down"), setZone("grid"));
        if (a === "confirm") {
          if (head < TABS.length) {
            chooseTab(head);
            setZone("grid");
          } else {
            runTool(TOOLS[head - TABS.length]);
          }
        }
        if (a === "back") (sfx.back(), nav.go("home"));
        if (a === "l1" || a === "r1") {
          const next = (tab + (a === "l1" ? -1 : 1) + TABS.length) % TABS.length;
          chooseTab(next, a === "l1" ? -1 : 1);
          if (head < TABS.length) setHead(next);
        }
        return;
      }

      const n = count;
      if (a === "left") safeIdx % cols > 0 ? (sfx.tick("left"), setI(safeIdx - 1)) : sfx.edge();
      if (a === "right")
        safeIdx % cols < cols - 1 && safeIdx + 1 < n ? (sfx.tick("right"), setI(safeIdx + 1)) : sfx.edge();
      if (a === "down") {
        if (safeIdx + cols < n) (sfx.tick("down"), setI(safeIdx + cols));
        else if (row < rows - 1) (sfx.tick("down"), setI(n - 1));
        else sfx.edge();
      }
      if (a === "up") {
        sfx.tick("up");
        if (safeIdx - cols >= 0) setI(safeIdx - cols);
        else {
          setHead(openCol ? 3 : tab);
          setZone("head");
        }
      }
      if (a === "l1" || a === "r1") switchTab(a === "l1" ? -1 : 1);

      if (showCollections) {
        if (a === "confirm") {
          sfx.open();
          if (safeIdx === collections.length) {
            setColName("");
            setNaming({});
          } else if (focusedCol) {
            if (focusedCol.hidden) setOpenHidden(true);
            else setOpenColId(focusedCol.id);
            setI(0);
          }
        }
        if (a === "options" && focusedCol && !focusedCol.hidden) {
          sfx.open();
          setMenu("colActions");
        }
        if (a === "back") (sfx.back(), nav.go("home"));
        return;
      }

      if (a === "confirm" && focused) (sfx.confirm(), openGame(focused, safeIdx));
      if (a === "triangle" && focused) (sfx.open(), nav.go("trophies", { gameId: focused.id }));
      if (a === "square" && focused) {
        sfx.confirm();
        toggleFavorite(focused);
      }
      if (a === "options" && focused) (sfx.open(), setMenu("game"));
      if (a === "back") {
        sfx.back();
        if (openCol) {
          setOpenColId(null);
          setOpenHidden(false);
          setI(0);
        } else {
          nav.go("home");
        }
      }
    },
    !osk && !menu && !naming && !filterOpen && !deletingCol,
  );

  const directionLabel = direction === "asc" ? "升序" : "降序";
  const directionHints =
    sort === 0 ? ["旧 → 新", "新 → 旧"] : sort === 1 ? ["A → Z", "Z → A"] : ["低 → 高", "高 → 低"];

  const sortMenu = [
    ...(["asc", "desc"] as const).map((value, n) => ({
      label: n === 0 ? "升序" : "降序",
      icon: n === 0 ? <ArrowUp size={22} /> : <ArrowDown size={22} />,
      hint: `${directionHints[n]}${direction === value ? " ✓" : ""}`,
      run: () => {
        setDirection(value);
        setI(0);
        setFilterOpen(null);
      },
    })),
    ...SORTS.map((label, n) => {
      const Icon = SORT_ICONS[n];
      return {
        label,
        icon: <Icon size={22} strokeWidth={1.7} />,
        separatorBefore: n === 0,
        hint: sort === n ? "✓" : undefined,
        run: () => {
          if (sort !== n) {
            setSort(n);
            setDirection(n === 1 ? "asc" : "desc");
          }
          setI(0);
          setFilterOpen(null);
        },
      };
    }),
  ];

  const toolBaseIcon = {
    source: Layers,
    filter: Shapes,
    sort: History,
    search: Search,
    add: Plus,
    aspect: s.coverAspect === "square" ? Square : RectangleVertical,
  };
  const toolActive = (k: (typeof TOOLS)[number]) =>
    (k === "filter" && activeGenreLabel !== "全部类型") ||
    (k === "search" && Boolean(query.trim())) ||
    (k === "source" && plat !== "all");

  const extractedGlow = useGameGlow(focused, s.dynamicColor && Boolean(focused));

  return (
    <div
      className="absolute inset-0"
      style={
        s.dynamicColor && focused && extractedGlow
          ? ({ ["--glow" as string]: extractedGlow } as React.CSSProperties)
          : undefined
      }
    >
      <Backdrop
        images={focused ? [focused.media.hero, focused.media.cover] : []}
        blur={44}
        dim={0.5}
        vignette="none"
        kenBurns={false}
      />
      <div
        className="absolute inset-0"
        style={{ background: "color-mix(in srgb, var(--surface) 72%, transparent)" }}
      />

      {/* Top header */}
      <div className="absolute left-[96px] right-[96px] top-[54px] flex items-center justify-between">
        <div className="text-[34px] font-light tracking-wide">
          {openCol ? (
            <>
              合集 · <span className="font-normal">{openCol.name}</span>
            </>
          ) : (
            "游戏库"
          )}
        </div>
        <div className="flex items-center gap-4 text-[18px] text-white/55">
          {runningGame && <RunningChip game={runningGame} />}
          <span>
            {showCollections ? `${collections.length} 个合集` : `${list.length} 款游戏`}
            {query ? ` · “${query}”` : ""}
          </span>
        </div>
      </div>

      {/* Tabs + compact icon-only tool bar */}
      <div className="absolute left-[96px] right-[96px] top-[132px] flex h-[78px] items-center justify-between border-b border-white/12">
        <div ref={tabIndicator.containerRef} className="relative flex h-full items-center gap-12">
          {TABS.map((t, k) => (
            <button
              key={t}
              ref={tabIndicator.setItemRef(k)}
              data-lib-tab={k}
              onClick={() => {
                setHead(k);
                chooseTab(k);
              }}
              className="relative h-full cursor-pointer text-[24px]"
              style={{
                color: tab === k ? "#fff" : "rgba(255,255,255,.55)",
                fontWeight: 500,
                transition: "color 220ms ease",
              }}
            >
              {t}
            </button>
          ))}
          {tabIndicator.rect.ready && (
            <motion.span
              data-lib-tab-indicator
              className="pointer-events-none absolute -bottom-px left-0 h-[3px] rounded-full bg-white"
              initial={false}
              animate={{ x: tabIndicator.rect.x, width: tabIndicator.rect.w }}
              transition={
                reduced
                  ? { duration: 0 }
                  : { type: "spring", stiffness: 420, damping: 34, mass: 0.85 }
              }
              style={{ boxShadow: "0 0 12px rgba(255,255,255,.45)" }}
            />
          )}
          {tabIndicator.focusRect.ready && (
            <motion.span
              data-lib-tab-focus
              className="focus-ring"
              initial={false}
              animate={{
                x: tabIndicator.focusRect.x - 18,
                width: tabIndicator.focusRect.w + 36,
              }}
              transition={
                reduced
                  ? { duration: 0 }
                  : { type: "spring", stiffness: 460, damping: 36, mass: 0.8 }
              }
              style={{
                left: 0,
                top: 14,
                bottom: 14,
                right: "auto",
                ["--r" as string]: "12px",
              }}
            />
          )}
        </div>

        <div className="flex items-center gap-4">
          {TOOLS.map((k, n) => {
            const Icon =
              k === "filter"
                ? GENRE_ICONS[activeGenreLabel] ?? Shapes
                : k === "sort"
                  ? SORT_ICONS[sort]
                  : toolBaseIcon[k];
            const active = toolActive(k);
            const f = zone === "head" && head === TABS.length + n;
            const ariaLabel =
              k === "source"
                ? plat !== "all"
                  ? `平台：${SOURCE_NAME[plat]}`
                  : "全部平台"
                : k === "filter"
                  ? `类型：${activeGenreLabel}`
                  : k === "sort"
                    ? `排序：${SORTS[sort]} · ${directionLabel}`
                    : k === "search"
                      ? "搜索"
                      : k === "add"
                        ? "添加本地游戏"
                        : "封面比例";

            return (
              <button
                key={k}
                data-lib-tool={k}
                aria-label={ariaLabel}
                aria-expanded={k === "source" || k === "filter" || k === "sort" ? filterOpen === k : undefined}
                onMouseEnter={() => (setZone("head"), setHead(TABS.length + n))}
                onClick={() => runTool(k)}
                className="relative flex h-[50px] items-center justify-center gap-2 rounded-full border border-white/25"
                style={{
                  width: k === "sort" ? 64 : 50,
                  minWidth: k === "sort" ? 64 : 50,
                  padding: 0,
                  background: active ? "rgba(255,255,255,.14)" : "rgba(0,0,0,.12)",
                  color: active ? "#fff" : "rgba(255,255,255,.85)",
                  ["--r" as string]: "999px",
                }}
              >
                {k === "source" && plat !== "all" ? (
                  <PlatformIcon source={plat} size={24} />
                ) : (
                  <Icon size={20} strokeWidth={1.7} />
                )}
                {k === "sort" &&
                  (direction === "asc" ? (
                    <ArrowUp aria-hidden size={13} strokeWidth={2} />
                  ) : (
                    <ArrowDown aria-hidden size={13} strokeWidth={2} />
                  ))}
                {f && <span className="focus-ring" style={{ inset: -5, borderWidth: 2, boxShadow: "none" }} />}
                <AnimatePresence>
                  {f && !filterOpen && (
                    <motion.span
                      initial={{ opacity: 0, y: -4 }}
                      animate={{ opacity: 1, y: 0 }}
                      exit={{ opacity: 0 }}
                      className="pointer-events-none absolute top-[62px] z-30 whitespace-nowrap rounded-full bg-black/75 px-3 py-1 text-[14px] text-white"
                    >
                      {ariaLabel}
                    </motion.span>
                  )}
                </AnimatePresence>
              </button>
            );
          })}
        </div>
      </div>

      <Spec style={{ left: 96, top: 214 }}>
        工具行 78 · 圆按钮 50×50 · {cols} 列 · 封面 {Math.round(tileW)}px
      </Spec>

      {/* Main grid viewport */}
      <div
        className="absolute overflow-hidden"
        style={{ left: LEFT - 14, right: LEFT - 14, top: GRID_TOP - 14, height: VIEW_H + 14 }}
      >
        <AnimatePresence mode="wait" custom={tabDirection}>
          <motion.div
            key={`${tab}-${openCol?.id ?? ""}-${plat}-${activeGenreLabel}-${query}`}
            custom={tabDirection}
            variants={{
              enter: (d: number) => ({ opacity: 0, x: reduced ? 0 : d * 36 }),
              ready: { opacity: 1, x: 0 },
              leave: (d: number) => ({ opacity: 0, x: reduced ? 0 : -d * 24 }),
            }}
            initial="enter"
            animate="ready"
            exit="leave"
            transition={{ duration: reduced ? 0 : 0.22, ease: [0.22, 0.8, 0.25, 1] }}
          >
            <div
              className="relative"
              style={{
                transform: `translateY(${-scroll}px)`,
                transition: reduced ? "none" : "transform 240ms cubic-bezier(.3,.7,.3,1)",
                padding: 14,
              }}
            >
              {showCollections ? (
                <div
                  className="grid"
                  style={{ gridTemplateColumns: `repeat(${cols}, ${tileW}px)`, columnGap: gap, rowGap: gap }}
                >
                  {[...collections, null].map((c, n) => {
                    const f = zone === "grid" && n === safeIdx;
                    const covers = c
                      ? (c.gameIds.map((id) => gamesById.get(id)).filter(Boolean).slice(0, 4) as GameView[])
                      : [];
                    return (
                      <div
                        key={c?.id ?? "new"}
                        onMouseEnter={() => (setZone("grid"), setI(n))}
                        onClick={() => {
                          setI(n);
                          if (!c) {
                            setColName("");
                            setNaming({});
                          } else if (c.hidden) {
                            setOpenHidden(true);
                            setI(0);
                          } else {
                            setOpenColId(c.id);
                            setI(0);
                          }
                        }}
                        className="cursor-pointer"
                      >
                        <div className={`relative ${f ? "pop" : ""}`} style={{ height: tileH, ["--r" as string]: "16px" }}>
                          <div
                            className={`relative grid h-full w-full grid-cols-4 gap-1 overflow-hidden rounded-[16px] ${f ? "sweep" : ""}`}
                            style={{ background: "rgba(255,255,255,.06)" }}
                          >
                            {c ? (
                              covers.length > 0 ? (
                                covers.map((g) => (
                                  <SmartImg
                                    key={g.id}
                                    srcs={[g.media.cover, g.media.hero]}
                                    className="h-full w-full object-cover"
                                    style={{ opacity: c.hidden ? 0.4 : 1 }}
                                  />
                                ))
                              ) : (
                                <div className="col-span-4 flex items-center justify-center text-[17px] text-white/45">
                                  空合集
                                </div>
                              )
                            ) : (
                              <div className="col-span-4 flex items-center justify-center gap-3 text-[20px] text-white/70">
                                <FolderPlus size={30} /> 新建合集
                              </div>
                            )}
                            {c?.hidden && (
                              <span className="absolute inset-0 flex items-center justify-center">
                                <EyeOff size={40} className="text-white/70" />
                              </span>
                            )}
                          </div>
                          {f && <span className="focus-ring" style={{ inset: -5, borderWidth: 2, borderRadius: 18 }} />}
                        </div>
                        {c && (
                          <div className="mt-3 flex items-baseline justify-between">
                            <span className="truncate text-[19px]">{c.name}</span>
                            <span className="tabular shrink-0 text-[15px] text-white/50">{c.gameIds.length} 款</span>
                          </div>
                        )}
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
                      <div className="text-[16px] text-white/40">
                        {openCol ? "在游戏上按 ≡ → 加入合集" : "换个关键词，或清除筛选条件"}
                      </div>
                    </div>
                  )}
                  <div
                    className="grid"
                    style={{ gridTemplateColumns: `repeat(${cols}, ${tileW}px)`, columnGap: gap, rowGap: gap }}
                  >
                    {list.map((g, n) => {
                      const f = zone === "grid" && n === safeIdx;
                      return (
                        <motion.div
                          layout
                          layoutDependency={`${sort}-${direction}-${s.coverAspect}`}
                          transition={{ layout: { duration: reduced ? 0 : 0.26 } }}
                          key={g.id}
                          data-lib-game={g.id}
                          onMouseEnter={() => (setZone("grid"), setI(n))}
                          onClick={() => openGame(g, n)}
                          className="cursor-pointer"
                          style={{ height: rowH - gap }}
                        >
                          <motion.div
                            animate={{ scale: f && !reduced ? 1.008 : 1, y: f && !reduced ? -3 : 0 }}
                            transition={{ duration: reduced ? 0 : 0.22 }}
                            className="relative"
                            style={{ width: tileW, height: tileH, ["--r" as string]: "4px" }}
                          >
                            <div
                              className={`relative h-full w-full overflow-hidden rounded-[4px] bg-white/5 ${
                                f ? `sweep ${g.platinum ? "sweep-plat" : ""}` : ""
                              }`}
                              style={{
                                boxShadow: "0 8px 24px rgba(0,0,0,.4)",
                                opacity: openCol?.hidden ? 0.5 : 1,
                              }}
                            >
                              <SmartImg
                                srcs={[g.media.cover, g.media.hero]}
                                alt={g.title}
                                className="h-full w-full object-cover"
                                style={{ objectPosition: s.coverAspect === "square" ? "50% 22%" : "center" }}
                                fallback={
                                  <div
                                    className="flex h-full w-full items-end p-4 text-[20px] font-semibold"
                                    style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}
                                  >
                                    {g.title}
                                  </div>
                                }
                              />
                              {g.platinum && (
                                <>
                                  <span className="plat-edge" style={{ borderRadius: 4 }} />
                                  <span className="blur-surface absolute left-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/55">
                                    <TrophyIcon tier="platinum" size={20} glow />
                                  </span>
                                </>
                              )}
                              {g.favorite && (
                                <span className="blur-surface absolute right-2.5 top-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-black/45">
                                  <Heart size={15} fill="#fff" />
                                </span>
                              )}
                              {g.source !== "steam" && (
                                <span className="blur-surface absolute bottom-2.5 left-2.5 rounded-full bg-black/60 px-2.5 py-0.5 text-[12px] font-medium">
                                  {SOURCE_NAME[g.source]}
                                </span>
                              )}
                              {!g.installed && (
                                <span className="blur-surface absolute bottom-0 left-0 right-0 bg-black/55 py-1 text-center text-[13px] text-white/80">
                                  未安装
                                </span>
                              )}
                            </div>
                            {f && (
                              <motion.span
                                data-library-focus
                                layoutId="lib-game-focus"
                                className={`focus-ring ${g.platinum ? "platinum" : ""}`}
                                transition={
                                  reduced ? { duration: 0 } : { type: "spring", stiffness: 460, damping: 36 }
                                }
                                style={{
                                  inset: -5,
                                  borderWidth: 2,
                                  borderRadius: 8,
                                  boxShadow: "0 0 14px rgba(255,255,255,.18)",
                                }}
                              />
                            )}
                          </motion.div>
                          <div
                            className={`mt-3 ${s.libTitles ? "line-clamp-2" : "truncate"} break-words text-[17px]`}
                            style={{
                              width: tileW,
                              lineHeight: "22px",
                              opacity: f || s.libTitles ? 1 : 0,
                              color: f ? "#fff" : "rgba(255,255,255,.65)",
                              transition: "opacity 160ms",
                            }}
                          >
                            {g.title}
                          </div>
                        </motion.div>
                      );
                    })}
                  </div>
                </>
              )}
            </div>
          </motion.div>
        </AnimatePresence>
      </div>

      {/* Bottom-left focused game summary */}
      {focused && !osk && (
        <div className="absolute bottom-[40px] left-[96px] flex items-center gap-5 text-[17px] text-white/70">
          {focused.trophyProgress && focused.trophyProgress.total > 0 ? (
            <span className="flex items-center gap-2.5">
              <TrophyIcon tier={focused.platinum ? "platinum" : "gold"} size={26} />
              <span className={focused.platinum ? "metal-text font-semibold" : "text-white"}>
                {trophyPct(focused)}%
              </span>
              <span className="tabular">
                {focused.trophyProgress.unlocked}/{focused.trophyProgress.total}
              </span>
            </span>
          ) : (
            <span>暂无奖杯数据</span>
          )}
          <span className="text-white/30">|</span>
          <span>{SOURCE_NAME[focused.source]}</span>
          <span className="text-white/30">|</span>
          <span>已玩 {formatPlaytime(focused.playtimeSeconds)}</span>
        </div>
      )}

      {/* Bottom-right HintBar */}
      {!osk && (
        <HintBar
          items={
            showCollections
              ? [
                  { g: "cross", label: "打开" },
                  ...(focusedCol && !focusedCol.hidden ? [{ g: "options" as const, label: "管理" }] : []),
                  { g: "l1", label: "切换标签" },
                  { g: "circle", label: "返回" },
                ]
              : [
                  { g: "cross", label: "打开" },
                  { g: "triangle", label: "奖杯" },
                  { g: "square", label: "收藏" },
                  { g: "options", label: "整理" },
                  { g: "l1", label: "切换标签" },
                ]
          }
        />
      )}

      {/* Menus: platform, genre, sort, game actions, collection actions */}
      <AnimatePresence>
        {filterOpen && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setFilterOpen(null)} />
            <Menu
              title={
                filterOpen === "source"
                  ? "平台"
                  : filterOpen === "filter"
                    ? "类型"
                    : `排序 · ${SORTS[sort]}`
              }
              style={{
                right: filterOpen === "source" ? 440 : filterOpen === "filter" ? 374 : 294,
                top: 224,
              }}
              width={filterOpen === "sort" ? 330 : 280}
              onClose={() => setFilterOpen(null)}
              items={
                filterOpen === "sort"
                  ? sortMenu
                  : filterOpen === "source"
                    ? SOURCES.map((source) => ({
                        label: source === "all" ? "全部平台" : SOURCE_NAME[source],
                        icon: source === "all" ? <Layers size={22} /> : <PlatformIcon source={source} size={22} />,
                        hint: plat === source ? "✓" : undefined,
                        run: () => {
                          setPlat(source);
                          setI(0);
                          setFilterOpen(null);
                        },
                      }))
                    : genres.map((label) => {
                        const Icon = GENRE_ICONS[label] ?? Shapes;
                        return {
                          label,
                          icon: <Icon size={22} strokeWidth={1.7} />,
                          hint: activeGenreLabel === label ? "✓" : undefined,
                          run: () => {
                            setGenre(label === "全部类型" ? "" : label);
                            setI(0);
                            setFilterOpen(null);
                          },
                        };
                      })
              }
            />
          </>
        )}

        {menu === "game" && focused && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setMenu(null)} />
            <Menu
              key="gm"
              title={focused.title}
              style={{ right: 96, bottom: 120 }}
              onClose={() => setMenu(null)}
              items={[
                { label: "加入合集…", run: () => setMenu("collect") },
                {
                  label: focused.favorite ? "取消收藏" : "加入收藏",
                  run: () => (toggleFavorite(focused), setMenu(null)),
                },
                {
                  label: hiddenSet.has(focused.id) ? "取消隐藏" : "隐藏游戏",
                  hint: "合集 → 已隐藏可恢复",
                  run: () => (toggleHidden(focused), setMenu(null)),
                },
                { label: "游戏配置", run: () => (setMenu(null), nav.go("game_config", { gameId: focused.id })) },
                { label: "查看奖杯", run: () => (setMenu(null), nav.go("trophies", { gameId: focused.id })) },
                { label: "沉浸档案", run: () => (setMenu(null), nav.go("archive", { gameId: focused.id })) },
              ]}
            />
          </>
        )}

        {menu === "collect" && focused && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setMenu(null)} />
            <Menu
              key="cm"
              title="加入合集"
              style={{ right: 96, bottom: 120 }}
              onClose={() => setMenu("game")}
              items={[
                ...snapshot.collections.map((c) => ({
                  label: c.name,
                  hint: c.gameIds.includes(focused.id) ? "已加入 ✓" : `${c.gameIds.length} 款`,
                  run: () => toggleInCollection(c, focused.id),
                })),
                {
                  label: "新建合集…",
                  run: () => {
                    setMenu(null);
                    setColName("");
                    setNaming({ forGameId: focused.id });
                  },
                },
              ]}
            />
          </>
        )}

        {menu === "colActions" && focusedCol?.collection && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setMenu(null)} />
            <Menu
              key="col-act"
              title={focusedCol.name}
              style={{ right: 96, bottom: 120 }}
              onClose={() => setMenu(null)}
              items={[
                {
                  label: "重命名合集",
                  run: () => {
                    setMenu(null);
                    setColName(focusedCol.name);
                    setNaming({ editId: focusedCol.id });
                  },
                },
                {
                  label: "删除合集",
                  danger: true,
                  run: () => {
                    setMenu(null);
                    setDeletingCol(focusedCol.collection!);
                  },
                },
              ]}
            />
          </>
        )}
      </AnimatePresence>

      {/* Delete collection dialog */}
      <AnimatePresence>
        {deletingCol && (
          <Dialog
            title={`删除合集“${deletingCol.name}”？`}
            body="仅删除合集分组，不会影响已安装的游戏与存档。"
            initial={1}
            onCancel={() => setDeletingCol(null)}
            buttons={[
              {
                label: "删除合集",
                tone: "danger",
                run: () => {
                  const id = deletingCol.id;
                  const name = deletingCol.name;
                  setDeletingCol(null);
                  void api.collectionsDelete(id).then(() => {
                    toast.push({ kind: "info", title: "已删除合集", body: name });
                  });
                },
              },
              { label: "取消", run: () => setDeletingCol(null) },
            ]}
          />
        )}
      </AnimatePresence>

      {/* OSK for search & collection naming */}
      <AnimatePresence>
        {osk && (
          <Keyboard
            key="search"
            title="搜索游戏"
            value={query}
            onChange={(v) => (setQuery(v), setI(0))}
            placeholder="输入游戏名称"
            suggestions={snapshot.games.map((g) => g.title)}
            onDone={() => (setOsk(false), setZone("grid"))}
            onClose={() => setOsk(false)}
            zh
          />
        )}
        {naming && (
          <Keyboard
            key="name"
            title={naming.editId ? "重命名合集" : "新建合集"}
            value={colName}
            onChange={setColName}
            placeholder="例如：周末通关"
            zh
            onClose={() => setNaming(null)}
            onDone={(v) => {
              const name = v.trim() || "新合集";
              const editId = naming.editId;
              const forGameId = naming.forGameId;
              setNaming(null);
              setColName("");
              void api.collectionsUpsert({ id: editId, name }).then(async (res) => {
                if (forGameId && res.data.id) {
                  await api.collectionsAssign(res.data.id, [...res.data.gameIds, forGameId]);
                }
                toast.push({
                  kind: "info",
                  title: editId ? "已重命名合集" : "已新建合集",
                  body: forGameId ? `${name} · 已加入 1 款游戏` : name,
                });
              });
            }}
          />
        )}
      </AnimatePresence>
    </div>
  );
}
