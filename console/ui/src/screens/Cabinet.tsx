import { useCallback, useEffect, useId, useMemo, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Settings } from "lucide-react";
import { PlatformIcon } from "../components/PlatformIcon";
import { PlatinumVitrineParticles } from "../components/PlatinumParticles";
import { SmartImg } from "../components/SmartImg";
import { RarityIcon, TrophyIcon, TrophyLevelBadge, TIER_NAME, rarityLabel, trophyLevelTier } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { api, isTauriRuntime, onInvalidatedDomain, onTrophiesUnlocked, useAppSnapshot, type AccountProvider, type AccountView, type CabinetGame, type CabinetView, type GameView, type TrophyDisplayTier } from "../lib/bridge";
import { useActions } from "../lib/input";
import { useTabIndicator } from "../lib/useTabIndicator";
import { useSettings } from "../lib/settings";
import { sfx } from "../lib/sound";
import { celebrate } from "../lib/toast";
import type { Nav } from "../App";

type PlatformFilter = "all" | AccountProvider;

const TABS = ["展柜", "全部游戏", "最近获得", "最稀有"] as const;
const TIERS: TrophyDisplayTier[] = ["platinum", "gold", "silver", "bronze"];
const SHELF_SLOTS = 5;

const PLATFORM_FILTERS: { id: PlatformFilter; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "steam", label: "Steam" },
  { id: "psn", label: "PSN" },
  { id: "xbox", label: "Xbox" },
  { id: "epic", label: "Epic" },
];

const PLATFORM_TAG_LABEL: Record<AccountProvider, string> = {
  steam: "Steam",
  psn: "PlayStation · 仅奖杯柜",
  xbox: "Xbox Live",
  epic: "Epic Games",
};

const PROVIDER_DISPLAY_NAME: Record<AccountProvider, string> = {
  steam: "Steam",
  psn: "PlayStation (PSN)",
  xbox: "Xbox Live",
  epic: "Epic Games",
};

function resolvePlatform(platform: AccountProvider | undefined, gameId: string): AccountProvider {
  if (platform) return platform;
  const prefix = gameId.split(":")[0];
  if (prefix === "psn" || prefix === "xbox" || prefix === "epic" || prefix === "steam") {
    return prefix;
  }
  return "steam";
}

const gamePct = (g: Pick<CabinetGame, "unlocked" | "total">) => (g.total > 0 ? Math.min(100, Math.round((g.unlocked / g.total) * 100)) : 0);
const fmtPct = (p: number | null) => (p === null || Number.isNaN(p) ? "—" : p < 10 ? `${p.toFixed(1)}%` : `${Math.round(p)}%`);

/** 奖杯柜: real trophy level (15/30/90/300 & 600/lvl), cross-platform filter, platinum showcase, all games, recent feed & rarest. */
export function Cabinet({ nav }: { nav: Nav }) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const reduced = s.motion === "reduced";
  const [cabinet, setCabinet] = useState<CabinetView | null>(null);
  const [accounts, setAccounts] = useState<AccountView[]>([]);
  const [loading, setLoading] = useState(true);
  const [tab, setTab] = useState(0);
  const [platformFilter, setPlatformFilter] = useState<PlatformFilter>("all");
  const [filterFocus, setFilterFocus] = useState(0);
  const [zone, setZone] = useState<"tabs" | "filters" | "content">("content");
  const [row, setRow] = useState(0);
  const [i, setI] = useState(0);
  const tabIndicator = useTabIndicator(tab, s.textSize);

  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const cabinetTitlesById = useMemo(
    () =>
      new Map(
        (cabinet?.games ?? [])
          .filter((g): g is CabinetGame & { title: string } => Boolean(g.title))
          .map((g) => [g.gameId, g.title]),
      ),
    [cabinet?.games],
  );
  const resolveGameTitle = useCallback(
    (gameId: string, fallbackTitle?: string | null) =>
      gamesById.get(gameId)?.title || fallbackTitle || cabinetTitlesById.get(gameId) || gameId,
    [gamesById, cabinetTitlesById],
  );

  const load = useCallback(async () => {
    try {
      const res = await api.trophiesGetCabinet();
      setCabinet(res.data);
    } catch {
      // Normalized error surfaced by bridge toast
    } finally {
      setLoading(false);
    }
  }, []);

  const loadAccounts = useCallback(async () => {
    const res = await api.accountsList({ silent: true }).catch(() => null);
    if (res) setAccounts(res.data);
  }, []);

  useEffect(() => {
    void load();
    void loadAccounts();
  }, [load, loadAccounts]);

  useEffect(() => {
    const u1 = onTrophiesUnlocked(() => { void load(); });
    const u2 = onInvalidatedDomain("trophies", () => { void load(); });
    const u3 = onInvalidatedDomain("accounts", () => { void loadAccounts(); void load(); });
    return () => { u1(); u2(); u3(); };
  }, [load, loadAccounts]);

  const applyPlatformFilter = useCallback((next: PlatformFilter) => {
    setPlatformFilter(next);
    const nextIdx = PLATFORM_FILTERS.findIndex((f) => f.id === next);
    if (nextIdx >= 0) setFilterFocus(nextIdx);
    setI(0);
    setRow(0);
  }, []);

  const cyclePlatformFilter = useCallback(() => {
    sfx.tab();
    const curIdx = PLATFORM_FILTERS.findIndex((f) => f.id === platformFilter);
    const next = PLATFORM_FILTERS[(curIdx + 1) % PLATFORM_FILTERS.length].id;
    applyPlatformFilter(next);
  }, [platformFilter, applyPlatformFilter]);

  const filteredGamesRaw = useMemo(
    () =>
      (cabinet?.games ?? []).filter(
        (g) => platformFilter === "all" || resolvePlatform(g.platform, g.gameId) === platformFilter,
      ),
    [cabinet?.games, platformFilter],
  );

  const all = useMemo(
    () =>
      filteredGamesRaw
        .filter((g) => g.total > 0)
        .sort((a, b) => gamePct(b) - gamePct(a) || b.unlocked - a.unlocked),
    [filteredGamesRaw],
  );

  const { counts, points, level, levelProgress } = useMemo(() => {
    if (platformFilter === "all" && cabinet) {
      return {
        counts: cabinet.counts,
        points: cabinet.points,
        level: cabinet.level,
        levelProgress: cabinet.levelProgress,
      };
    }
    const nextCounts = filteredGamesRaw.reduce(
      (acc, g) => ({
        platinum: acc.platinum + (g.platinum ? 1 : 0),
        gold: acc.gold + (g.gold ?? 0),
        silver: acc.silver + (g.silver ?? 0),
        bronze: acc.bronze + (g.bronze ?? 0),
      }),
      { platinum: 0, gold: 0, silver: 0, bronze: 0 },
    );
    const nextPoints =
      nextCounts.platinum * 300 +
      nextCounts.gold * 90 +
      nextCounts.silver * 30 +
      nextCounts.bronze * 15;
    return {
      counts: nextCounts,
      points: nextPoints,
      level: Math.floor(nextPoints / 600) + 1,
      levelProgress: (nextPoints % 600) / 600,
    };
  }, [platformFilter, cabinet, filteredGamesRaw]);

  const avgPct = useMemo(() => (all.length ? Math.round(all.reduce((s, g) => s + gamePct(g), 0) / all.length) : 0), [all]);
  const plats = useMemo(() => all.filter((g) => g.platinum).sort((a, b) => (b.platinumAt ?? "").localeCompare(a.platinumAt ?? "")), [all]);
  const near = useMemo(() => all.filter((g) => !g.platinum && gamePct(g) >= 60).sort((a, b) => gamePct(b) - gamePct(a)).slice(0, 5), [all]);
  const recent = useMemo(
    () =>
      (cabinet?.recent ?? [])
        .filter((e) => platformFilter === "all" || resolvePlatform(e.platform, e.gameId) === platformFilter)
        .slice(0, 30),
    [cabinet?.recent, platformFilter],
  );
  const rare = useMemo(
    () =>
      (cabinet?.rarest ?? [])
        .filter((e) => platformFilter === "all" || resolvePlatform(e.platform, e.gameId) === platformFilter)
        .slice(0, 10),
    [cabinet?.rarest, platformFilter],
  );

  const selectedPlatformConnected = useMemo(() => {
    if (platformFilter === "all") return true;
    return accounts.some((a) => a.provider === platformFilter && a.status === "connected");
  }, [accounts, platformFilter]);

  const openAccountsSettings = useCallback(() => {
    sfx.confirm();
    nav.go("settings", { cat: "accounts" });
  }, [nav]);

  const emptyMeta = useMemo(() => {
    if (platformFilter !== "all") {
      const name = PROVIDER_DISPLAY_NAME[platformFilter];
      if (!selectedPlatformConnected) {
        return {
          title: `尚未绑定 ${name} 账号`,
          desc: `前往「设置 → 账号绑定」登录 ${name} 后，即可在此汇总该平台奖杯与成就进度。`,
        };
      }
      return {
        title: `暂无 ${name} 奖杯记录`,
        desc: `可前往「设置 → 账号绑定」点击立即同步，或先游玩带成就的游戏后再刷新。`,
      };
    }
    return {
      title: "暂无已同步的奖杯记录",
      desc: "前往「设置 → 账号绑定」登录 Steam / PSN / Xbox / Epic 后，将自动汇总跨平台奖杯。",
    };
  }, [platformFilter, selectedPlatformConnected]);

  const len = tab === 0 ? (row === 0 ? Math.max(1, plats.length) : near.length) : tab === 1 ? all.length : tab === 2 ? recent.length : rare.length;
  const cols = tab === 3 ? 5 : 1;
  const isCurrentTabEmpty =
    (tab === 0 && all.length === 0) ||
    (tab === 1 && all.length === 0) ||
    (tab === 2 && recent.length === 0) ||
    (tab === 3 && rare.length === 0);
  const showEmptyAccountsAction = isCurrentTabEmpty && (platformFilter !== "all" || all.length === 0);

  const replayPlatinum = useCallback((cg: CabinetGame) => {
    sfx.confirm();
    if (isTauriRuntime()) void api.trophiesPreviewPlatinum(cg.gameId).catch(() => {});
    else {
      const pf = resolvePlatform(cg.platform, cg.gameId);
      const fallbackGame: GameView = {
        id: cg.gameId,
        source: pf === "epic" || pf === "xbox" ? pf : "steam",
        title: resolveGameTitle(cg.gameId, cg.title),
        genres: [],
        installed: false,
        canStart: false,
        canInstall: false,
        favorite: false,
        playtimeSeconds: 0,
        lastPlayedAt: null,
        sizeBytes: null,
        platinum: true,
        trophyProgress: { unlocked: cg.unlocked, total: cg.total },
        media: {
          cover: cg.cover ?? null,
          hero: cg.cover ?? null,
          logo: null,
          trailer: null,
          theme: null,
          wallpapers: [],
        },
      };
      const game = gamesById.get(cg.gameId) ?? fallbackGame;
      const hasTiers = (cg.gold ?? 0) + (cg.silver ?? 0) + (cg.bronze ?? 0) > 0;
      celebrate.show({
        game,
        date: cg.platinumAt?.slice(0, 10) || "白金达成",
        replay: true,
        totalTrophies: cg.total,
        tierCounts: hasTiers
          ? { gold: cg.gold ?? 0, silver: cg.silver ?? 0, bronze: cg.bronze ?? 0 }
          : undefined,
      });
    }
  }, [gamesById, resolveGameTitle]);

  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (a === "square") return cyclePlatformFilter();
    if (zone === "tabs") {
      if (a === "left") tab > 0 ? (sfx.tab(), setTab(tab - 1), setI(0), setRow(0)) : sfx.edge();
      if (a === "right") {
        if (tab < TABS.length - 1) {
          sfx.tab();
          setTab(tab + 1);
          setI(0);
          setRow(0);
        } else {
          sfx.move("right");
          setFilterFocus(Math.max(0, PLATFORM_FILTERS.findIndex((f) => f.id === platformFilter)));
          setZone("filters");
        }
      }
      if (a === "down" || a === "confirm") (sfx.move("down"), setZone("content"));
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (zone === "filters") {
      if (a === "left") {
        if (filterFocus > 0) {
          sfx.move("left");
          setFilterFocus(filterFocus - 1);
        } else {
          sfx.move("left");
          setTab(TABS.length - 1);
          setZone("tabs");
        }
      }
      if (a === "right") {
        filterFocus < PLATFORM_FILTERS.length - 1
          ? (sfx.move("right"), setFilterFocus(filterFocus + 1))
          : sfx.edge();
      }
      if (a === "confirm") {
        sfx.tab();
        applyPlatformFilter(PLATFORM_FILTERS[filterFocus].id);
      }
      if (a === "down") (sfx.move("down"), setZone("content"));
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (a === "l1" || a === "r1") return (sfx.tab(), setTab((tab + (a === "l1" ? TABS.length - 1 : 1)) % TABS.length), setI(0), setRow(0));
    if (a === "back") return (sfx.back(), nav.back());
    if (isCurrentTabEmpty) {
      if (a === "up") return (sfx.move("up"), setZone("tabs"));
      if (a === "confirm" && showEmptyAccountsAction) return openAccountsSettings();
      return;
    }
    const horizontal = tab === 0 || tab === 3;
    const prev = horizontal ? "left" : "up", next = horizontal ? "right" : "down";
    if (a === prev) i > 0 && (tab !== 3 || i % cols > 0) ? (sfx.move(prev), setI(i - 1)) : sfx.edge();
    if (a === next) i < len - 1 && (tab !== 3 || i % cols < cols - 1) ? (sfx.move(next), setI(i + 1)) : sfx.edge();
    if (a === "up") {
      if (tab === 0 && row === 1) (sfx.move("up"), setRow(0), setI(0));
      else if (tab === 3 && i >= cols) (sfx.move("up"), setI(i - cols));
      else if (horizontal || i === 0) (sfx.move("up"), setZone("tabs"));
    }
    if (a === "down") {
      if (tab === 0 && row === 0 && near.length) (sfx.move("down"), setRow(1), setI(0));
      else if (tab === 3 && i + cols < len) (sfx.move("down"), setI(i + cols));
      else if (horizontal) sfx.edge();
    }
    if (a === "confirm" || a === "triangle") {
      if (tab === 0 && row === 0) {
        const cg = plats[i];
        if (!cg) return sfx.edge();
        return a === "confirm" ? replayPlatinum(cg) : (sfx.open(), nav.go("trophies", { gameId: cg.gameId }));
      }
      const targetId = tab === 0 ? near[i]?.gameId : tab === 1 ? all[i]?.gameId : tab === 2 ? recent[i]?.gameId : rare[i]?.gameId;
      if (!targetId) return sfx.edge();
      if (tab === 2 && recent[i]) sfx.trophy(recent[i].trophy.tier);
      else if (tab === 3 && rare[i]) sfx.trophy(rare[i].trophy.tier);
      else sfx.open();
      nav.go("trophies", { gameId: targetId });
    }
  });

  const f = (n: number, r = 0) => zone === "content" && n === i && (tab !== 0 || r === row);
  const shelfStart = tab === 0 && row === 0 && plats.length > SHELF_SLOTS ? Math.max(0, Math.min(plats.length - SHELF_SLOTS, i - 2)) : 0;
  const scopeLabel =
    platformFilter === "all"
      ? "奖杯柜 · 全部平台"
      : `奖杯柜 · ${PLATFORM_FILTERS.find((pf) => pf.id === platformFilter)?.label ?? "全部"}`;
  const crossHintLabel =
    zone === "filters"
      ? "选择平台"
      : isCurrentTabEmpty
        ? (showEmptyAccountsAction ? "前往账号绑定" : null)
        : tab === 0 && row === 0
          ? "重温白金"
          : "查看奖杯";

  return (
    <div className="absolute inset-0 overflow-hidden" style={{ background: "radial-gradient(70% 55% at 50% 0%, #22355e 0%, #0b1120 55%, #04060c 100%)" }}>
      <div className="absolute left-[96px] top-[56px] flex items-center gap-8">
        <LevelRing level={level} progress={levelProgress} />
        <div>
          <div className="flex items-center gap-2 text-[18px] text-white/60">
            {platformFilter !== "all" && <PlatformIcon source={platformFilter} size={17} className="text-white/80" />}
            <span>{scopeLabel}</span>
          </div>
          <div className="mt-1 text-[40px] font-semibold leading-tight">奖杯等级 <span className="metal-text tabular">{level}</span></div>
          <div className="tabular mt-1 text-[16px] text-white/55">{points.toLocaleString()} 点 · 距下一级 {600 - (points % 600)} 点 · 平均完成度 {avgPct}%</div>
        </div>
      </div>

      {/* Right 4-Tier Counters: concise Icon + Number (clickable to audition tier SFX) */}
      <div className="blur-surface absolute right-[96px] top-[76px] flex items-center gap-9 rounded-[24px] border border-white/10 bg-white/[.04] px-8 py-4 shadow-[0_14px_38px_rgba(0,0,0,.35)]">
        {TIERS.map((t) => (
          <button
            key={t}
            type="button"
            title={TIER_NAME[t]}
            onClick={() => sfx.trophy(t)}
            className="flex cursor-pointer items-center gap-3 rounded-xl px-1 py-0.5 transition-transform hover:scale-105 active:scale-95 focus:outline-none"
          >
            <TrophyIcon
              tier={t}
              size={48}
              glow={t === "platinum" ? counts.platinum > 0 : t === "gold" && counts.gold > 0}
            />
            <span
              className={`tabular text-[34px] font-semibold leading-none ${
                t === "platinum" && counts.platinum > 0 ? "metal-text" : "text-white"
              }`}
            >
              {counts[t]}
            </span>
          </button>
        ))}
      </div>

      {/* Unified Horizontal-Underline Tab Bar + Platform Filters */}
      <div className="absolute left-[96px] right-[96px] top-[224px] flex h-[64px] items-end justify-between gap-6 border-b border-white/12">
        <div ref={tabIndicator.containerRef} className="relative flex items-end gap-12">
          {TABS.map((t, k) => {
            const active = tab === k;
            const focusedTab = zone === "tabs" && active;
            return (
              <button
                key={t}
                type="button"
                ref={tabIndicator.setItemRef(k)}
                onClick={() => (sfx.tab(), setTab(k), setZone("content"), setI(0), setRow(0))}
                className="relative cursor-pointer pb-4 text-[23px] outline-none focus:outline-none focus-visible:outline-none"
                style={{
                  color: active ? "#fff" : "rgba(255,255,255,.55)",
                  fontWeight: active ? 600 : 400,
                  textShadow: focusedTab ? "0 0 16px rgba(190,220,255,.7)" : undefined,
                  transition: "color 200ms ease, text-shadow 200ms ease",
                }}
              >
                {t}
              </button>
            );
          })}
          {tabIndicator.rect.ready && (
            <motion.span
              data-cab-tab-indicator
              className="pointer-events-none absolute -bottom-px left-0 h-[3px] rounded-full bg-white"
              initial={false}
              animate={{
                x: tabIndicator.rect.x,
                width: tabIndicator.rect.w,
                scaleY: zone === "tabs" ? 1.35 : 1,
              }}
              transition={reduced ? { duration: 0 } : { type: "spring", stiffness: 420, damping: 34, mass: 0.85 }}
              style={{
                boxShadow:
                  zone === "tabs"
                    ? "0 0 18px rgba(255,255,255,.95), 0 0 6px #ffffff"
                    : "0 0 12px rgba(255,255,255,.45)",
              }}
            />
          )}
        </div>

        <div className="flex items-center gap-2 pb-3" role="group" aria-label="平台筛选">
          {PLATFORM_FILTERS.map((pf, idx) => {
            const active = platformFilter === pf.id;
            const focusedPill = zone === "filters" && filterFocus === idx;
            return (
              <button
                key={pf.id}
                type="button"
                onClick={() => (sfx.tab(), applyPlatformFilter(pf.id))}
                className={`relative inline-flex cursor-pointer items-center gap-2 rounded-full border px-4 py-1.5 text-[15px] outline-none transition-colors focus:outline-none ${
                  active
                    ? "border-white bg-white font-semibold text-[#060912]"
                    : "border-white/12 bg-white/[.06] font-medium text-white/70 hover:bg-white/12 hover:text-white"
                }`}
                style={{ ["--r" as string]: "999px" }}
              >
                {pf.id !== "all" && <PlatformIcon source={pf.id} size={15} />}
                <span>{pf.label}</span>
                {focusedPill && <span className="focus-ring" style={{ inset: -5 }} />}
              </button>
            );
          })}
        </div>
      </div>

      {loading ? (
        <div className="absolute inset-x-0 top-[460px] flex flex-col items-center gap-4 text-center">
          <span className="h-8 w-8 animate-spin rounded-full border-2 border-white/25 border-t-white" />
          <div className="text-[20px] text-white/60">正在汇总奖杯柜…</div>
        </div>
      ) : (
        <AnimatePresence mode="wait">
          <motion.div key={`${tab}-${platformFilter}`} initial={{ opacity: 0, y: 14 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }} transition={{ duration: 0.22 }} className="absolute inset-x-0 bottom-[86px] top-[308px]">
            {tab === 0 && (
              all.length === 0 ? (
                <EmptyTab
                  title={emptyMeta.title}
                  desc={emptyMeta.desc}
                  focused={zone === "content"}
                  onOpenAccounts={showEmptyAccountsAction ? openAccountsSettings : undefined}
                />
              ) : (
                <>
                  <div className="flex items-center justify-between px-[96px]">
                    <div className="flex items-center gap-3 text-[20px] font-medium">
                      <span className="h-[18px] w-[3px] rounded-full bg-gradient-to-b from-white to-[#7ea9ec]" />
                      <span>白金展柜</span>
                      <span className="tabular rounded-full bg-white/[.08] px-2.5 py-0.5 text-[14px] font-medium text-white/75">
                        {plats.length}
                      </span>
                    </div>
                    {plats.length > 0 && (
                      <span className="text-[15px] text-white/48">
                        ✕ 重温白金时刻 · △ 查看奖杯详情
                        {plats.length > SHELF_SLOTS ? ` · ${i + 1}/${plats.length}` : ""}
                      </span>
                    )}
                  </div>

                  {/* Illuminated Museum Collector Showcase Row */}
                  <div className="relative mt-4 px-[96px]">
                    <div className="grid grid-cols-5 gap-6">
                      {Array.from({ length: SHELF_SLOTS }, (_, slotIdx) => {
                        const realIdx = shelfStart + slotIdx;
                        const cg = plats[realIdx];
                        return cg ? (
                          <Pedestal
                            key={cg.gameId}
                            cg={cg}
                            game={gamesById.get(cg.gameId)}
                            title={resolveGameTitle(cg.gameId, cg.title)}
                            focused={f(realIdx, 0)}
                            particles={s.particles}
                            reduced={reduced}
                            onClick={() => (setRow(0), setI(realIdx), setZone("content"), replayPlatinum(cg))}
                          />
                        ) : (
                          <EmptySlot key={slotIdx} />
                        );
                      })}
                    </div>
                    {/* Subtle luminous floor reflection bar under display cases */}
                    <div
                      className="pointer-events-none mx-auto mt-3 h-[2px] w-[88%] rounded-full"
                      style={{
                        background:
                          "linear-gradient(90deg, transparent, rgba(165,205,255,.35) 28%, rgba(255,255,255,.5) 50%, rgba(165,205,255,.35) 72%, transparent)",
                        boxShadow: "0 0 18px rgba(140,190,255,.35)",
                      }}
                    />
                  </div>

                  <div className="mt-5 flex items-center gap-3 px-[96px] text-[19px] font-medium text-white/90">
                    <span className="h-[16px] w-[3px] rounded-full bg-white/45" />
                    <span>即将白金</span>
                  </div>
                  <div className="mt-3.5 flex gap-5 px-[96px]">
                    {near.length ? near.map((cg, n) => {
                      const game = gamesById.get(cg.gameId), p = gamePct(cg);
                      const pf = resolvePlatform(cg.platform, cg.gameId);
                      return (
                        <div key={cg.gameId} onClick={() => (setRow(1), setI(n), setZone("content"), sfx.open(), nav.go("trophies", { gameId: cg.gameId }))} className={`blur-surface relative flex w-[330px] cursor-pointer items-center gap-4 rounded-[18px] border border-white/10 bg-white/[.05] p-3.5 transition-colors hover:bg-white/[.08] ${f(n, 1) ? "pop" : ""}`} style={{ ["--r" as string]: "18px" }}>
                          <ProgressRing value={p / 100}>
                            <SmartImg srcs={[game?.media.cover, game?.media.hero, cg.cover]} className="h-[54px] w-[54px] rounded-full object-cover" style={{ objectPosition: "50% 22%" }} fallback={<span className="flex h-[54px] w-[54px] items-center justify-center rounded-full bg-white/10"><TrophyIcon tier="gold" size={28} /></span>} />
                          </ProgressRing>
                          <div className="min-w-0">
                            <div className="truncate text-[17px] font-medium">{resolveGameTitle(cg.gameId, cg.title)}</div>
                            <div className="mt-0.5 flex items-center gap-1.5 text-[13px] text-white/50">
                              <PlatformIcon source={pf} size={13} />
                              <span className="truncate">{PLATFORM_TAG_LABEL[pf]}</span>
                            </div>
                            <div className="mt-0.5 text-[14px] text-white/62">{p}% · 还差 {Math.max(0, cg.total - cg.unlocked)} 个</div>
                          </div>
                          {f(n, 1) && <span className="focus-ring" style={{ inset: -6 }} />}
                        </div>
                      );
                    }) : (
                      <div className="py-4 text-[16px] text-white/45">当前筛选范围内暂无进度达到 60% 且未白金的游戏。</div>
                    )}
                  </div>
                </>
              )
            )}

            {tab === 1 && (all.length === 0 ? (
              <EmptyTab
                title={emptyMeta.title}
                desc={emptyMeta.desc}
                focused={zone === "content"}
                onOpenAccounts={showEmptyAccountsAction ? openAccountsSettings : undefined}
              />
            ) : (
              <ScrollList index={i} rowH={92}>
                {all.map((cg, n) => {
                  const game = gamesById.get(cg.gameId), p = gamePct(cg);
                  const pf = resolvePlatform(cg.platform, cg.gameId);
                  return (
                    <div key={cg.gameId} onClick={() => (setI(n), setZone("content"), sfx.open(), nav.go("trophies", { gameId: cg.gameId }))} className={`relative flex h-[82px] flex-none cursor-pointer items-center gap-6 rounded-[16px] px-5 ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)", ["--r" as string]: "16px" }}>
                      <SmartImg srcs={[game?.media.cover, game?.media.hero, cg.cover]} className="h-[58px] w-[58px] rounded-[10px] object-cover" style={{ objectPosition: "50% 22%" }} fallback={<span className="flex h-[58px] w-[58px] items-center justify-center rounded-[10px] bg-white/10"><TrophyIcon tier={cg.platinum ? "platinum" : "gold"} size={32} glow={cg.platinum} /></span>} />
                      <div className="w-[480px] min-w-0">
                        <div className="truncate text-[20px] font-medium">{resolveGameTitle(cg.gameId, cg.title)}</div>
                        <div className="mt-0.5 inline-flex items-center gap-1.5 text-[13.5px] text-white/52">
                          <PlatformIcon source={pf} size={13.5} />
                          <span>{PLATFORM_TAG_LABEL[pf]}</span>
                        </div>
                      </div>
                      <div className="h-[6px] flex-1 overflow-hidden rounded-full bg-white/12"><div className="h-full rounded-full" style={{ width: `${p}%`, background: cg.platinum ? "linear-gradient(90deg,#8fb2e6,#fff)" : "var(--glow)" }} /></div>
                      <div className={`tabular w-[70px] text-right text-[20px] font-semibold ${cg.platinum ? "metal-text" : ""}`}>{p}%</div>
                      <div className="flex w-[220px] items-center justify-end gap-4">
                        <span className="tabular text-[16px] text-white/75">{cg.unlocked}/{cg.total}</span>
                        <TrophyIcon tier={cg.platinum ? "platinum" : "gold"} size={28} dim={!cg.platinum && cg.unlocked === 0} glow={cg.platinum} />
                      </div>
                      {f(n) && <span className="focus-ring" style={{ inset: -5 }} />}
                    </div>
                  );
                })}
              </ScrollList>
            ))}

            {tab === 2 && (recent.length === 0 ? (
              <EmptyTab
                title={platformFilter === "all" ? "暂无带解锁时间的奖杯记录" : emptyMeta.title}
                desc={platformFilter === "all" ? "解锁带时间戳的奖杯后将按时间轴汇总于此。" : emptyMeta.desc}
                focused={zone === "content"}
                onOpenAccounts={showEmptyAccountsAction ? openAccountsSettings : undefined}
              />
            ) : (
              <ScrollList index={i} rowH={92}>
                {recent.map((entry, n) => {
                  const t = entry.trophy;
                  const pf = resolvePlatform(entry.platform, entry.gameId);
                  const month = t.unlockedAt?.slice(0, 7) ?? "";
                  const showMonth = n === 0 || (recent[n - 1].trophy.unlockedAt?.slice(0, 7) ?? "") !== month;
                  return (
                    <div key={`${entry.gameId}:${t.apiName}`} onClick={() => (setI(n), setZone("content"), sfx.trophy(t.tier), nav.go("trophies", { gameId: entry.gameId }))} className="flex flex-none cursor-pointer items-center gap-6">
                      <div className="w-[110px] text-right text-[16px] text-white/55">{showMonth ? month : ""}</div>
                      <div className="relative flex h-[82px] w-[2px] items-center justify-center bg-white/12"><span className="absolute h-3 w-3 rounded-full bg-white" /></div>
                      <div className={`relative flex h-[82px] flex-1 items-center gap-5 rounded-[16px] px-5 ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)", ["--r" as string]: "16px" }}>
                        <SmartImg srcs={[t.icon]} className="h-[56px] w-[56px] rounded-[10px] object-cover" fallback={<span className="flex h-[56px] w-[56px] items-center justify-center rounded-[10px] bg-white/8"><TrophyIcon tier={t.tier} size={40} /></span>} />
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-[20px]">{t.name}</div>
                          <div className="mt-0.5 flex items-center gap-1.5 text-[15px] text-white/55">
                            <PlatformIcon source={pf} size={14} className="text-white/65" />
                            <span className="truncate">{resolveGameTitle(entry.gameId, entry.gameTitle)}</span>
                            <span className="text-white/30">·</span>
                            <span className="flex-none">{PLATFORM_TAG_LABEL[pf]}</span>
                            <span className="text-white/30">·</span>
                            <span className="flex-none">{t.unlockedAt?.slice(0, 10)}</span>
                          </div>
                        </div>
                        <span className="text-[15px] text-white/50">{TIER_NAME[t.tier]}{t.globalPercent !== null ? ` · ${fmtPct(t.globalPercent)}` : ""}</span>
                        <TrophyIcon tier={t.tier} size={32} />
                        {f(n) && <span className="focus-ring" style={{ inset: -5 }} />}
                      </div>
                    </div>
                  );
                })}
              </ScrollList>
            ))}

            {tab === 3 && (rare.length === 0 ? (
              <EmptyTab
                title={platformFilter === "all" ? "暂无带全球稀有度数据的已解锁奖杯" : emptyMeta.title}
                desc={platformFilter === "all" ? "同步带有全球稀有度统计的平台奖杯后，将按稀有度排序展示。" : emptyMeta.desc}
                focused={zone === "content"}
                onOpenAccounts={showEmptyAccountsAction ? openAccountsSettings : undefined}
              />
            ) : (
              <div className="grid grid-cols-5 gap-6 px-[96px]">
                {rare.map((entry, n) => {
                  const t = entry.trophy;
                  const pf = resolvePlatform(entry.platform, entry.gameId);
                  return (
                    <div key={`${entry.gameId}:${t.apiName}`} onClick={() => (setI(n), setZone("content"), sfx.trophy(t.tier), nav.go("trophies", { gameId: entry.gameId }))} className={`relative flex h-[290px] cursor-pointer flex-col items-center rounded-[20px] p-5 text-center ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.05)", ["--r" as string]: "20px" }}>
                      <SmartImg srcs={[t.icon]} className="h-[110px] w-[110px] rounded-[16px] object-cover" fallback={<TrophyIcon tier={t.tier} size={110} />} />
                      <div className="mt-4 line-clamp-2 text-[18px] font-medium leading-snug">{t.name}</div>
                      <div className="mt-1 flex max-w-full items-center justify-center gap-1.5 text-[14px] text-white/50">
                        <PlatformIcon source={pf} size={13} />
                        <span className="truncate">{resolveGameTitle(entry.gameId, entry.gameTitle)}</span>
                      </div>
                      <div className="mt-auto flex items-center gap-2 text-[15px]">
                        <TrophyIcon tier={t.tier} size={22} />
                        <RarityIcon percent={t.globalPercent} size={15} />
                        <span className="tabular font-semibold">{fmtPct(t.globalPercent)}</span>
                        <span className="text-white/55">{rarityLabel(t.globalPercent ?? 100)}</span>
                      </div>
                      {f(n) && <span className="focus-ring" style={{ inset: -6 }} />}
                    </div>
                  );
                })}
              </div>
            ))}
          </motion.div>
        </AnimatePresence>
      )}
      <HintBar
        items={[
          { g: "dpad", label: "浏览" },
          { g: "l1", label: "切换分类" },
          { g: "square", label: "切换平台" },
          ...(crossHintLabel ? [{ g: "cross" as const, label: crossHintLabel }] : []),
          ...(tab === 0 && row === 0 && plats.length > 0 ? [{ g: "triangle" as const, label: "奖杯详情" }] : []),
          { g: "circle", label: "返回" },
        ]}
      />
    </div>
  );
}

const EmptyTab = ({
  title,
  desc,
  focused = false,
  onOpenAccounts,
}: {
  title: string;
  desc?: string;
  focused?: boolean;
  onOpenAccounts?: () => void;
}) => (
  <div className="flex h-full flex-col items-center justify-center gap-4 px-8 text-center">
    <TrophyIcon tier="silver" size={88} dim />
    <div className="text-[24px] font-medium text-white/80">{title}</div>
    {desc && <div className="max-w-[660px] text-[17px] leading-relaxed text-white/50">{desc}</div>}
    {onOpenAccounts && (
      <button
        onClick={onOpenAccounts}
        className="relative mt-2 inline-flex cursor-pointer items-center gap-2 rounded-full bg-white px-6 py-2.5 text-[17px] font-semibold text-[#070a12]"
        style={{ ["--r" as string]: "999px" }}
      >
        <Settings size={17} /> 前往设置 → 账号绑定
        {focused && <span className="focus-ring pop" />}
      </button>
    )}
  </div>
);

function ScrollList({ index, rowH, children }: { index: number; rowH: number; children: ReactNode }) {
  const view = 620, y = Math.max(0, index * rowH - view / 2 + rowH);
  return (
    <div className="absolute inset-x-[82px] top-0 overflow-hidden" style={{ height: view + 20 }}>
      <div className="flex flex-col gap-[10px] p-[14px]" style={{ transform: `translateY(${-y}px)`, transition: "transform 200ms cubic-bezier(.3,.7,.3,1)" }}>{children}</div>
    </div>
  );
}

function SculptedPedestalDisc({ active = false, width = 210 }: { active?: boolean; width?: number }) {
  const uid = useId().replace(/:/g, "");
  const h = Math.round(width * 0.35);
  return (
    <svg width={width} height={h} viewBox="0 0 130 46" className="pointer-events-none block overflow-visible">
      <defs>
        <radialGradient id={`pd-${uid}`} cx="50%" cy="38%" r="56%">
          <stop offset="0%" stopColor={active ? "#eaf6ff" : "#bad6fa"} stopOpacity={active ? 0.88 : 0.48} />
          <stop offset="56%" stopColor={active ? "#4e8de8" : "#35568d"} stopOpacity={active ? 0.42 : 0.24} />
          <stop offset="100%" stopColor="#0b1324" stopOpacity="0.1" />
        </radialGradient>
        <linearGradient id={`pm-${uid}`} x1="0" y1="0" x2="1" y2="0">
          <stop offset="0%" stopColor="#1c2c4c" stopOpacity="0.35" />
          <stop offset="50%" stopColor={active ? "#cfe8ff" : "#89aadb"} stopOpacity={active ? 0.85 : 0.5} />
          <stop offset="100%" stopColor="#1c2c4c" stopOpacity="0.35" />
        </linearGradient>
      </defs>
      <path
        d="M18 22 C18 35 40 43 65 43 C90 43 112 35 112 22 L106 18 C106 28 88 35 65 35 C42 35 24 28 24 18 Z"
        fill={`url(#pm-${uid})`}
      />
      <ellipse
        cx="65"
        cy="18"
        rx="50"
        ry="12"
        fill={`url(#pd-${uid})`}
        stroke={active ? "rgba(222,240,255,0.85)" : "rgba(175,208,255,0.34)"}
        strokeWidth={active ? 1.35 : 0.9}
      />
      <ellipse
        cx="65"
        cy="17.5"
        rx="37"
        ry="8"
        fill="none"
        stroke={active ? "rgba(255,255,255,0.62)" : "rgba(200,225,255,0.24)"}
        strokeWidth="0.85"
        strokeDasharray="3 3"
      />
    </svg>
  );
}

function Pedestal({
  cg,
  game,
  title,
  focused,
  particles,
  reduced,
  onClick,
}: {
  cg: CabinetGame;
  game?: GameView;
  title: string;
  focused: boolean;
  particles: boolean;
  reduced: boolean;
  onClick: () => void;
}) {
  const pf = resolvePlatform(cg.platform, cg.gameId);
  return (
    <motion.div
      onClick={onClick}
      animate={{ y: focused ? -6 : 0 }}
      transition={{ type: "spring", stiffness: 320, damping: 24 }}
      className="relative flex h-[358px] cursor-pointer flex-col"
      style={{ ["--r" as string]: "24px" }}
    >
      {/* Plan 4B: PS5 Museum Glass Vitrine Display Case */}
      <div
        className={`blur-surface relative flex flex-1 flex-col overflow-hidden rounded-[24px] border transition-[border-color,box-shadow] duration-300 ${
          focused ? "sweep sweep-plat border-transparent" : "border-white/12"
        }`}
        style={{
          background: focused
            ? "linear-gradient(180deg, rgba(44,68,118,.54) 0%, rgba(16,24,44,.8) 56%, rgba(8,12,22,.94) 100%)"
            : "linear-gradient(180deg, rgba(24,36,64,.44) 0%, rgba(12,17,30,.76) 56%, rgba(7,10,18,.9) 100%)",
          boxShadow: focused
            ? "0 24px 54px rgba(0,0,0,.64), 0 0 38px rgba(135,196,255,.32)"
            : "0 14px 36px rgba(0,0,0,.44), inset 0 1px 0 rgba(255,255,255,.08)",
        }}
      >
        {/* Atmospheric softly-blurred game artwork aura */}
        <SmartImg
          srcs={[game?.media.hero, game?.media.cover, cg.cover]}
          className="pointer-events-none absolute inset-0 h-full w-full scale-125 object-cover blur-[18px] transition-opacity duration-300"
          style={{ opacity: focused ? 0.34 : 0.18 }}
          fallback={null}
        />
        <div
          className="pointer-events-none absolute inset-0"
          style={{
            background:
              "linear-gradient(180deg, rgba(9,14,26,.22) 0%, rgba(7,11,22,.56) 54%, rgba(6,9,16,.95) 100%)",
          }}
        />

        {/* Overhead volumetric museum spotlight beam */}
        <div
          className="pointer-events-none absolute inset-x-0 top-0 h-[236px] transition-opacity duration-300"
          style={{
            opacity: focused ? 1 : 0.52,
            background:
              "radial-gradient(66% 88% at 50% 0%, rgba(165,218,255,.36) 0%, rgba(100,165,245,.12) 48%, transparent 78%)",
          }}
        />
        {/* Crisp top vitrine light strip */}
        <div
          className="pointer-events-none absolute left-1/2 top-0 h-[2.5px] -translate-x-1/2 rounded-full transition-all duration-300"
          style={{
            width: focused ? "70%" : "42%",
            background: "linear-gradient(90deg, transparent, rgba(225,242,255,.96), transparent)",
            boxShadow: focused ? "0 0 16px rgba(175,218,255,.95)" : "none",
          }}
        />

        {/* Trophy & Sculpted 3D Pedestal Chamber */}
        <div className="relative z-10 flex flex-1 flex-col items-center justify-end pb-3 pt-4">
          {focused && particles && <PlatinumVitrineParticles density="vitrine" reduced={reduced} />}
          <motion.div
            animate={{ y: focused ? -8 : 0, scale: focused ? 1.07 : 1 }}
            transition={{ type: "spring", stiffness: 260, damping: 18 }}
            className="relative z-20 -mb-5"
          >
            <div
              className="pointer-events-none absolute -inset-10 rounded-full transition-opacity duration-300"
              style={{
                background: "radial-gradient(circle, rgba(110,196,255,.52), transparent 64%)",
                opacity: focused ? 1 : 0.45,
              }}
            />
            <TrophyIcon tier="platinum" size={142} glow />
          </motion.div>

          <SculptedPedestalDisc active={focused} width={212} />
        </div>

        {/* Engraved Collector's Nameplate with Clean Framed Cover Medallion */}
        <div
          className="relative z-10 flex items-center gap-3.5 border-t border-white/10 px-4 py-3.5"
          style={{
            background: "linear-gradient(180deg, rgba(14,20,36,.8), rgba(8,12,22,.95))",
          }}
        >
          <div className="h-[46px] w-[46px] flex-none overflow-hidden rounded-[10px] border border-white/18 bg-white/8 shadow-[0_6px_16px_rgba(0,0,0,.5)]">
            <SmartImg
              srcs={[game?.media.cover, game?.media.hero, cg.cover]}
              className="h-full w-full object-cover"
              style={{ objectPosition: "50% 20%" }}
              fallback={
                <span className="flex h-full w-full items-center justify-center">
                  <TrophyIcon tier="platinum" size={26} glow />
                </span>
              }
            />
          </div>
          <div className="min-w-0 flex-1 text-left">
            <div className={`truncate text-[16.5px] font-semibold leading-snug ${focused ? "metal-text" : "text-white"}`}>
              {title}
            </div>
            <div className="mt-1 flex items-center gap-1.5 text-[12.5px] text-white/55">
              <PlatformIcon source={pf} size={12.5} className="flex-none text-white/75" />
              <span className="truncate">{cg.platinumAt?.slice(0, 10) || "白金达成"}</span>
            </div>
          </div>
        </div>

        {focused && <span className="plat-edge" style={{ borderRadius: 24 }} />}
      </div>

      {focused && <span className="focus-ring platinum" style={{ inset: -6 }} />}
    </motion.div>
  );
}

const EmptySlot = () => (
  <div className="flex h-[358px] flex-col overflow-hidden rounded-[24px] border border-dashed border-white/12 bg-white/[.025]">
    <div className="flex flex-1 flex-col items-center justify-end pb-4">
      <div className="-mb-4 opacity-40">
        <TrophyIcon tier="platinum" size={116} dim />
      </div>
      <div className="opacity-45">
        <SculptedPedestalDisc active={false} width={186} />
      </div>
    </div>
    <div className="flex h-[74px] items-center justify-center border-t border-white/8 bg-white/[.015] text-[14px] tracking-wide text-white/35">
      下一座白金
    </div>
  </div>
);

function ProgressRing({ value, children }: { value: number; children: ReactNode }) {
  const r = 31, c = 2 * Math.PI * r;
  return (
    <div className="relative flex h-[70px] w-[70px] flex-none items-center justify-center">
      <svg width={70} height={70} className="absolute inset-0 -rotate-90">
        <circle cx={35} cy={35} r={r} fill="none" stroke="rgba(255,255,255,.12)" strokeWidth={3.8} />
        <circle cx={35} cy={35} r={r} fill="none" stroke="#cfe0ff" strokeWidth={3.8} strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - value)} />
      </svg>
      {children}
    </div>
  );
}

function LevelRing({ level, progress }: { level: number; progress: number }) {
  const r = 62, c = 2 * Math.PI * r;
  const tier = trophyLevelTier(level);
  const strokeColors =
    tier === "platinum"
      ? ["#ffffff", "#74c2ff"]
      : tier === "gold"
        ? ["#fff4c4", "#e5a92f"]
        : tier === "silver"
          ? ["#ffffff", "#8fb3e8"]
          : ["#ffd8b8", "#c97a4b"];
  return (
    <div className="relative flex h-[140px] w-[140px] items-center justify-center">
      <svg width={140} height={140} className="absolute inset-0 -rotate-90">
        <defs>
          <linearGradient id="lvl" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor={strokeColors[0]} />
            <stop offset="100%" stopColor={strokeColors[1]} />
          </linearGradient>
        </defs>
        <circle cx={70} cy={70} r={r} fill="rgba(255,255,255,.04)" stroke="rgba(255,255,255,.12)" strokeWidth={5.5} />
        <motion.circle
          cx={70}
          cy={70}
          r={r}
          fill="none"
          stroke="url(#lvl)"
          strokeWidth={5.5}
          strokeLinecap="round"
          strokeDasharray={c}
          initial={{ strokeDashoffset: c }}
          animate={{ strokeDashoffset: c * (1 - Math.max(0, Math.min(1, progress))) }}
          transition={{ duration: 1.2, ease: [0.2, 0.7, 0.2, 1] }}
        />
      </svg>
      <TrophyLevelBadge level={level} size={82} glow />
    </div>
  );
}
