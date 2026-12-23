import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowDownUp,
  Check,
  ChevronLeft,
  GalleryHorizontal,
  LayoutList,
  Lock,
  RefreshCw,
  Settings,
  Sparkles,
} from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { PlatformIcon, type PlatformIconSource } from "../components/PlatformIcon";
import { RunningChip, StatusCluster } from "../components/RunningChip";
import { SmartImg } from "../components/SmartImg";
import { RarityIcon, TrophyIcon, TIER_NAME, rarityLabel } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import {
  api,
  isTauriRuntime,
  normalizeIpcError,
  onInvalidatedDomain,
  onTrophiesUnlocked,
  useAppSnapshot,
  type AccountProvider,
  type AccountView,
  type GameView,
  type TrophyDisplayTier,
  type TrophySetView,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { celebrate, toast } from "../lib/toast";
import type { Nav } from "../App";

const FILTERS = ["全部", "已获得", "未获得"] as const;
const SORTS = ["默认", "稀有度", "获得时间"] as const;
const TIERS: TrophyDisplayTier[] = ["platinum", "gold", "silver", "bronze"];

const PLATFORM_LABEL: Record<PlatformIconSource, string> = {
  steam: "Steam",
  psn: "PlayStation · 仅奖杯柜",
  xbox: "Xbox Live",
  epic: "Epic Games",
  local: "本地游戏",
};

const PROVIDER_NAME: Record<AccountProvider, string> = {
  steam: "Steam",
  psn: "PlayStation (PSN)",
  xbox: "Xbox Live",
  epic: "Epic Games",
};

function inferPlatform(
  dataPlatform: AccountProvider | undefined,
  gameSource: GameView["source"] | undefined,
  gameId: string | undefined,
): PlatformIconSource {
  if (dataPlatform) return dataPlatform;
  if (gameSource) return gameSource;
  const prefix = gameId?.split(":")[0];
  if (prefix === "psn" || prefix === "xbox" || prefix === "epic" || prefix === "steam" || prefix === "local") {
    return prefix;
  }
  return "steam";
}

interface DisplayTrophy {
  id: string;
  name: string;
  description: string;
  tier: TrophyDisplayTier;
  hidden: boolean;
  unlocked: boolean;
  unlockedAt: string | null;
  globalPercent: number | null;
  icon: string | null;
}

const fmtDate = (iso: string | null, withTime = false) => {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, withTime ? 16 : 10);
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  return withTime ? `${date} ${pad(d.getHours())}:${pad(d.getMinutes())}` : date;
};
const fmtPct = (p: number | null) =>
  p === null || Number.isNaN(p) ? "—" : p < 10 ? `${p.toFixed(1)}%` : `${Math.round(p)}%`;

/**
 * Opus 5.5 Trophy List screen backed by real backend TrophySetView & tier mapping
 * (gold <= 5%, silver <= 20%, bronze > 20%, platinum derived on 100% completion).
 */
export function Trophies({ gameId, nav }: { gameId?: string; nav: Nav }) {
  const snapshot = useAppSnapshot();
  const { s, set } = useSettings();
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const activeGameId = gameId ?? snapshot.games[0]?.id;
  const game = useMemo<GameView | undefined>(
    () => (activeGameId ? gamesById.get(activeGameId) : undefined),
    [gamesById, activeGameId],
  );

  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const runningGame = sessionActive && session.gameId ? gamesById.get(session.gameId) ?? null : null;
  const bgRunningGame = runningGame && runningGame.id !== activeGameId ? runningGame : null;

  const [data, setData] = useState<TrophySetView | null>(null);
  const [accounts, setAccounts] = useState<AccountView[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [filter, setFilter] = useState(0);
  const [sort, setSort] = useState(0);
  const [zone, setZone] = useState<"head" | "list">("list");
  const [head, setHead] = useState(0);
  const [i, setI] = useState(0);
  const [emptyAct, setEmptyAct] = useState(0);
  const horizontal = s.trophyLayout === "horizontal";

  const activeGameIdRef = useRef<string | undefined>(activeGameId);
  activeGameIdRef.current = activeGameId;

  const load = useCallback(async (id: string, force: boolean, silent = false) => {
    if (!silent) {
      force ? setRefreshing(true) : setLoading(true);
      setErrorMsg(null);
    }
    try {
      const res = force
        ? await api.trophiesRefresh(id)
        : await api.trophiesGetGame(id, { silent: true });
      if (activeGameIdRef.current === id) setData(res.data);
      if (force) {
        toast.push({
          kind: "info",
          title: res.data.stale ? "已读取缓存奖杯数据" : "奖杯数据已更新",
          body: res.data.unavailableReason ?? undefined,
        });
      }
    } catch (err) {
      if (!silent && activeGameIdRef.current === id) {
        setErrorMsg(normalizeIpcError(err).message || "无法加载奖杯数据");
      }
    } finally {
      if (!silent) {
        setLoading(false);
        setRefreshing(false);
      }
    }
  }, []);

  useEffect(() => {
    if (!activeGameId) {
      setData(null);
      setLoading(false);
      return;
    }
    setData(null);
    setI(0);
    setFilter(0);
    setSort(0);
    setZone("list");
    void load(activeGameId, false);
  }, [activeGameId, load]);

  const loadAccounts = useCallback(async () => {
    const res = await api.accountsList({ silent: true }).catch(() => null);
    if (res) setAccounts(res.data);
  }, []);

  useEffect(() => {
    void loadAccounts();
    return onInvalidatedDomain("accounts", () => void loadAccounts());
  }, [loadAccounts]);

  useEffect(() => {
    if (!activeGameId) return;
    const u1 = onTrophiesUnlocked((ev) => {
      if (ev.gameId === activeGameId && ev.apiNames.length > 0) void load(activeGameId, false, true);
    });
    const u2 = onInvalidatedDomain("trophies", () => {
      void load(activeGameId, false, true);
    });
    return () => {
      u1();
      u2();
    };
  }, [activeGameId, load]);

  const platform = useMemo<PlatformIconSource>(
    () => inferPlatform(data?.platform, game?.source, activeGameId),
    [data?.platform, game?.source, activeGameId],
  );
  const displayTitle = game?.title || data?.title || activeGameId || "奖杯";
  const displayCover = game?.media.cover ?? data?.cover ?? null;
  const displayHero = game?.media.hero ?? data?.cover ?? game?.media.cover ?? null;
  const supportsCloudTrophies = platform !== "local";

  const rawItems = data?.items ?? [];
  const totalReal = rawItems.length;
  const earnedReal = useMemo(() => rawItems.filter((x) => x.unlocked).length, [rawItems]);
  const plat = Boolean(data?.platinum || (totalReal > 0 && earnedReal === totalReal));
  const pctValue = totalReal > 0 ? Math.min(100, Math.round((earnedReal / totalReal) * 100)) : 0;

  const tierStats = useMemo(() => {
    const st: Record<TrophyDisplayTier, { earned: number; total: number }> = {
      platinum: { earned: plat ? 1 : 0, total: totalReal > 0 ? 1 : 0 },
      gold: { earned: 0, total: 0 },
      silver: { earned: 0, total: 0 },
      bronze: { earned: 0, total: 0 },
    };
    rawItems.forEach((x) => {
      st[x.tier].total += 1;
      if (x.unlocked) st[x.tier].earned += 1;
    });
    return st;
  }, [rawItems, plat, totalReal]);

  const allItems = useMemo<DisplayTrophy[]>(() => {
    if (!activeGameId || totalReal === 0) return [];
    const latest =
      rawItems
        .map((x) => x.unlockedAt)
        .filter((d): d is string => Boolean(d))
        .sort()
        .pop() ?? null;
    return [
      {
        id: "__platinum__",
        name: "白金奖杯",
        description: `获得《${displayTitle}》的全部奖杯。`,
        tier: "platinum",
        hidden: false,
        unlocked: plat,
        unlockedAt: plat ? latest : null,
        globalPercent: null,
        icon: null,
      },
      ...rawItems.map((x) => ({
        id: x.apiName,
        name: x.name,
        description: x.description,
        tier: x.tier as TrophyDisplayTier,
        hidden: x.hidden,
        unlocked: x.unlocked,
        unlockedAt: x.unlockedAt,
        globalPercent: x.globalPercent,
        icon: x.icon,
      })),
    ];
  }, [activeGameId, displayTitle, rawItems, totalReal, plat]);

  const list = useMemo(() => {
    let l = allItems.filter((x) => (filter === 1 ? x.unlocked : filter === 2 ? !x.unlocked : true));
    if (sort === 1) l = [...l].sort((a, b) => (a.globalPercent ?? 999) - (b.globalPercent ?? 999));
    if (sort === 2) {
      l = [...l].sort(
        (a, b) => Number(b.unlocked) - Number(a.unlocked) || (b.unlockedAt ?? "").localeCompare(a.unlockedAt ?? ""),
      );
    }
    return l;
  }, [allItems, filter, sort]);

  const idx = list.length > 0 ? Math.min(i, list.length - 1) : 0;
  const focused = list[idx];
  const hasList = Boolean(data?.available && totalReal > 0);
  const providerConnected =
    platform !== "local" && accounts.some((a) => a.provider === platform && a.status === "connected");

  const emptyReason = useMemo(() => {
    if (platform === "local") return "本地手动添加的游戏没有云端成就与奖杯数据。";
    if (!providerConnected) {
      return `尚未登录 ${PROVIDER_NAME[platform]} 账号且暂无本地缓存，请前往「设置 › 游戏库与平台」登录后同步。`;
    }
    if (errorMsg) return errorMsg;
    const raw = data?.unavailableReason?.trim();
    if (raw && !/credentials|api\s*key/i.test(raw)) return raw;
    return `这款游戏暂无已同步的 ${PROVIDER_NAME[platform]} 奖杯数据，可以刷新重试。`;
  }, [platform, errorMsg, data?.unavailableReason, providerConnected]);

  const doRefresh = useCallback(() => {
    if (!activeGameId || !supportsCloudTrophies || refreshing) return;
    sfx.confirm();
    void load(activeGameId, true);
  }, [activeGameId, supportsCloudTrophies, refreshing, load]);

  const doPreviewPlat = useCallback(() => {
    if (!activeGameId) return;
    if (!plat) {
      toast.push({ kind: "info", title: "尚未达成白金", body: "解锁全部奖杯后可预览白金庆祝动画" });
      return;
    }
    sfx.confirm();
    if (isTauriRuntime()) {
      void api.trophiesPreviewPlatinum(activeGameId).catch(() => {});
    } else if (game) {
      celebrate.show({
        game,
        date: "白金预览",
        replay: true,
        totalTrophies: totalReal,
        tierCounts: {
          gold: tierStats.gold.total,
          silver: tierStats.silver.total,
          bronze: tierStats.bronze.total,
        },
      });
    }
  }, [activeGameId, game, plat, totalReal, tierStats]);

  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (!activeGameId || !hasList) {
      if (supportsCloudTrophies) {
        if (a === "left") emptyAct > 0 ? (sfx.move("left"), setEmptyAct(0)) : sfx.edge();
        if (a === "right") emptyAct < 1 ? (sfx.move("right"), setEmptyAct(1)) : sfx.edge();
        if (a === "confirm") {
          if (emptyAct === 0) doRefresh();
          else (sfx.open(), nav.go("settings", { cat: "accounts" }));
        }
        if (a === "square") doRefresh();
        if (a === "triangle") (sfx.open(), nav.go("settings", { cat: "accounts" }));
      }
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (zone === "head") {
      const maxHead = plat ? 6 : 5;
      if (a === "left") head > 0 ? (sfx.move("left"), setHead(head - 1)) : sfx.edge();
      if (a === "right") head < maxHead ? (sfx.move("right"), setHead(head + 1)) : sfx.edge();
      if (a === "down") list.length ? (sfx.move("down"), setZone("list")) : sfx.edge();
      if (a === "confirm") {
        if (head <= 2) (sfx.confirm(), setFilter(head), setI(0));
        else if (head === 3) (sfx.confirm(), setSort((x) => (x + 1) % SORTS.length));
        else if (head === 4) (sfx.confirm(), void set("trophyLayout", horizontal ? "vertical" : "horizontal"));
        else if (head === 5) doRefresh();
        else if (head === 6 && plat) doPreviewPlat();
      }
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    const prev = horizontal ? "left" : "up";
    const next = horizontal ? "right" : "down";
    if (a === next) idx < list.length - 1 ? (sfx.tick(next), setI(idx + 1)) : sfx.edge();
    if (a === prev) idx > 0 ? (sfx.tick(prev), setI(idx - 1)) : (sfx.move("up"), setHead(filter), setZone("head"));
    if (a === "up" && horizontal) (sfx.move("up"), setHead(filter), setZone("head"));
    if (a === "confirm" && focused) {
      if (focused.tier === "platinum" && focused.unlocked) doPreviewPlat();
      else if (focused.unlocked) sfx.trophy(focused.tier);
      else sfx.edge();
    }
    if (a === "l1" || a === "r1") (sfx.tab(), setFilter((f) => (f + (a === "l1" ? 2 : 1)) % 3), setI(0));
    if (a === "square") doRefresh();
    if (a === "triangle" && plat) doPreviewPlat();
    if (a === "back") (sfx.back(), nav.back());
  });

  if (!activeGameId) {
    return (
      <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 bg-[#06080d] text-center">
        <TrophyIcon tier="silver" size={110} dim />
        <div className="text-[30px] font-medium">未找到对应的游戏</div>
        <HintBar items={[{ g: "circle", label: "返回" }]} />
      </div>
    );
  }

  const tsScale = s.textSize === "xlarge" ? 1.24 : s.textSize === "large" ? 1.12 : 1;
  const rowH = Math.round(102 * tsScale);
  const gapY = 10;
  const vpH = 540;
  const totalListH = list.length * (rowH + gapY) - gapY;
  const maxScrollY = Math.max(0, totalListH - vpH + 16);
  const scrollY = Math.min(maxScrollY, Math.max(0, idx * (rowH + gapY) - (rowH + gapY) * 1.4));
  const cardW = 290;
  const scrollX = Math.max(0, idx * (cardW + 22) - 640);
  const thumbH = maxScrollY > 0 ? Math.max(70, (vpH / (vpH + maxScrollY)) * vpH) : 0;
  const fadeCls =
    scrollY > 0 && scrollY < maxScrollY
      ? "vp-fade-both"
      : scrollY > 0
        ? "vp-fade-top"
        : scrollY < maxScrollY
          ? "vp-fade-bottom"
          : "";

  const counts = [allItems.length, allItems.filter((x) => x.unlocked).length, allItems.filter((x) => !x.unlocked).length];

  const chip = (label: ReactNode, k: number, active: boolean, onClick: () => void, isTab = false) => {
    const f = zone === "head" && head === k;
    return (
      <button
        key={k}
        onMouseEnter={() => (setZone("head"), setHead(k))}
        onClick={onClick}
        className="flex h-[54px] items-center gap-2 rounded-full px-5 text-[20px] transition-colors"
        style={{
          background: f ? "#ffffff" : active ? "rgba(255,255,255,0.12)" : "transparent",
          color: f ? "#0a0c11" : active ? "#ffffff" : "var(--dim)",
          boxShadow: f
            ? "var(--ring-focus)"
            : isTab
              ? undefined
              : "inset 0 0 0 1.5px rgba(255,255,255,0.2)",
        }}
      >
        {label}
      </button>
    );
  };

  return (
    <div className="absolute inset-0 overflow-hidden bg-[#06080d]">
      <Backdrop images={[displayHero, displayCover]} blur={44} dim={0.46} vignette="none" kenBurns={false} />
      <div
        className="pointer-events-none absolute inset-0"
        style={{ background: "linear-gradient(180deg, rgba(6,8,13,.38), rgba(6,8,13,.8) 55%, rgba(6,8,13,.94))" }}
      />

      {/* Top Bar */}
      <div className="absolute left-[104px] right-[104px] top-[46px] z-20 flex h-[70px] items-center gap-4">
        <button
          onClick={() => (sfx.back(), nav.back())}
          className="flex h-[58px] max-w-[900px] items-center gap-2.5 rounded-full pl-4 pr-6 text-[24px] text-white/88 hover:bg-white/10"
        >
          <ChevronLeft size={26} className="flex-none" />
          <span className="truncate">{displayTitle}</span>
        </button>
        <div className="flex-1" />
        {bgRunningGame && <RunningChip game={bgRunningGame} />}
        <StatusCluster />
      </div>

      {/* Summary Header */}
      <div className="absolute left-[120px] top-[148px] w-[980px]">
        <div className="flex items-center gap-2.5 text-[19px] text-[color:var(--faint)]">
          <PlatformIcon source={platform} size={19} className="text-white/85" />
          <span>{PLATFORM_LABEL[platform]}</span>
          <span>·</span>
          <span>奖杯</span>
          {data?.fetchedAt && (
            <>
              <span>·</span>
              <span>
                {data.source === "live" ? "同步于" : "缓存于"} {fmtDate(data.fetchedAt, true)}
              </span>
            </>
          )}
          {data?.stale && (
            <span className="rounded-full bg-amber-500/20 px-2.5 py-0.5 text-[14px] text-amber-200">
              缓存可能已过期
            </span>
          )}
        </div>

        {totalReal > 0 && (
          <div className="mt-4 flex items-center gap-7">
            <span className={`tabular text-[72px] font-light leading-none ${plat ? "metal-text" : "text-white"}`}>
              {pctValue}%
            </span>
            <div className="h-[8px] w-[420px] overflow-hidden rounded-full bg-white/16">
              <div
                className="h-full rounded-full"
                style={{
                  width: `${pctValue}%`,
                  background: plat ? "linear-gradient(90deg, #8fb2e6, #ffffff, #a9c4ef)" : "#ffffff",
                  transition: "width 500ms ease",
                }}
              />
            </div>
            <span className="tabular text-[23px] text-[color:var(--dim)]">
              {earnedReal} / {totalReal}
            </span>
          </div>
        )}
      </div>

      {/* Right 4-Tier Counters: concise Icon + Count */}
      {totalReal > 0 && (
        <div className="blur-surface absolute right-[104px] top-[174px] flex items-center gap-8 rounded-[22px] border border-white/10 bg-white/[.04] px-7 py-4">
          {TIERS.map((tier) => (
            <button
              key={tier}
              type="button"
              title={TIER_NAME[tier]}
              onClick={() => sfx.trophy(tier)}
              className="flex cursor-pointer items-center gap-3 rounded-xl px-1.5 py-1 transition-transform hover:scale-105 active:scale-95 focus:outline-none"
            >
              <TrophyIcon
                tier={tier}
                size={46}
                dim={tierStats[tier].earned === 0}
                glow={tier === "platinum" ? plat : tierStats[tier].earned > 0 && tier === "gold"}
              />
              <div
                className={`tabular text-[30px] font-semibold leading-none ${
                  tier === "platinum" && plat ? "metal-text" : "text-white"
                }`}
              >
                {tierStats[tier].earned}
                <span className="text-[18px] font-normal text-[color:var(--faint)]">
                  /{tierStats[tier].total}
                </span>
              </div>
            </button>
          ))}
        </div>
      )}

      {/* Body */}
      {loading ? (
        <div className="absolute inset-x-0 top-[360px] flex flex-col items-center gap-4 text-center">
          <span className="h-8 w-8 animate-spin rounded-full border-2 border-white/25 border-t-white" />
          <div className="text-[22px] text-[color:var(--dim)]">正在加载奖杯数据…</div>
        </div>
      ) : !hasList ? (
        <div className="absolute inset-x-0 top-[320px] flex flex-col items-center gap-5 text-center">
          <TrophyIcon tier="silver" size={110} dim />
          <div className="text-[34px] font-normal text-white">
            {platform === "local" ? "本地游戏不同步奖杯" : "暂未读取到该游戏的奖杯数据"}
          </div>
          <div className="max-w-[740px] text-[21px] leading-relaxed text-[color:var(--dim)]">
            {emptyReason}
          </div>
          {supportsCloudTrophies && (
            <div className="mt-3 flex items-center gap-4">
              <button
                onMouseEnter={() => setEmptyAct(0)}
                onClick={doRefresh}
                className={`ms-btn ms-btn-primary h-[64px] px-9 text-[21px] ${
                  emptyAct === 0 ? "is-focus" : ""
                } ${refreshing ? "is-disabled" : ""}`}
              >
                <RefreshCw size={20} className={refreshing ? "animate-spin" : ""} />
                <span>{refreshing ? "正在刷新…" : "刷新奖杯"}</span>
              </button>
              <button
                onMouseEnter={() => setEmptyAct(1)}
                onClick={() => (sfx.open(), nav.go("settings", { cat: "accounts" }))}
                className={`ms-btn h-[64px] px-8 text-[21px] ${emptyAct === 1 ? "is-focus" : ""}`}
              >
                <Settings size={20} />
                <span>{providerConnected ? "前往账号绑定" : `去登录 ${PROVIDER_NAME[platform]}`}</span>
              </button>
            </div>
          )}
          <HintBar
            items={[
              ...(supportsCloudTrophies
                ? [
                    { g: "cross" as const, label: "选择" },
                    { g: "square" as const, label: "刷新奖杯" },
                    { g: "triangle" as const, label: "账号绑定" },
                  ]
                : []),
              { g: "circle", label: "返回" },
            ]}
          />
        </div>
      ) : (
        <>
          {/* Filter & Controls Row */}
          <div className="absolute left-[120px] right-[104px] top-[310px] z-20 flex items-center gap-2.5">
            {FILTERS.map((f, k) =>
              chip(
                <>
                  <span>{f}</span>
                  <span className="tabular text-[17px] opacity-70">{counts[k]}</span>
                </>,
                k,
                filter === k,
                () => (sfx.confirm(), setFilter(k), setI(0)),
                true,
              ),
            )}
            <span className="mx-2 h-7 w-px bg-white/20" />
            {chip(
              <>
                <ArrowDownUp size={18} /> 排序：{SORTS[sort]}
              </>,
              3,
              false,
              () => (sfx.confirm(), setSort((x) => (x + 1) % SORTS.length)),
            )}
            {chip(
              horizontal ? (
                <>
                  <GalleryHorizontal size={18} /> 横向卡片
                </>
              ) : (
                <>
                  <LayoutList size={18} /> 纵向列表
                </>
              ),
              4,
              false,
              () => (sfx.confirm(), void set("trophyLayout", horizontal ? "vertical" : "horizontal")),
            )}
            {chip(
              <>
                <RefreshCw size={18} className={refreshing ? "animate-spin" : ""} />
                {refreshing ? "刷新中…" : "刷新"}
              </>,
              5,
              false,
              doRefresh,
            )}
            {plat &&
              chip(
                <>
                  <Sparkles size={18} /> 白金庆祝
                </>,
                6,
                false,
                doPreviewPlat,
              )}
            <div className="flex-1" />
            <span className="flex items-center gap-2 text-[18px] text-[color:var(--dim)]">
              <Lock size={17} />
              <span>隐藏奖杯获得前不显示名称和说明</span>
            </span>
          </div>

          {list.length === 0 ? (
            <div className="absolute left-[120px] top-[580px] w-[1060px] text-center text-[24px] text-[color:var(--dim)]">
              这个筛选下没有奖杯
            </div>
          ) : !horizontal ? (
            <>
              <div
                className={`absolute left-[106px] top-[396px] h-[568px] w-[1076px] overflow-hidden p-[14px] ${fadeCls}`}
              >
                <div
                  className="flex flex-col gap-[10px]"
                  style={{
                    transform: `translateY(${-scrollY}px)`,
                    transition: "transform 240ms cubic-bezier(.2,.7,.2,1)",
                  }}
                >
                  {list.map((tr, n) => (
                    <TrophyRow
                      key={tr.id}
                      t={tr}
                      focused={zone === "list" && n === idx}
                      h={rowH}
                      onMouseEnter={() => (setZone("list"), setI(n))}
                      onClick={() => {
                        setZone("list");
                        setI(n);
                        if (tr.unlocked) {
                          if (tr.tier === "platinum") doPreviewPlat();
                          else sfx.trophy(tr.tier);
                        } else {
                          sfx.edge();
                        }
                      }}
                    />
                  ))}
                </div>
              </div>

              {thumbH > 0 && (
                <div
                  className="pointer-events-none absolute left-[1188px] top-[412px] w-[4px] rounded-full bg-white/14"
                  style={{ height: vpH }}
                >
                  <span
                    className="block w-full rounded-full bg-white/70"
                    style={{
                      height: thumbH,
                      transform: `translateY(${(scrollY / maxScrollY) * (vpH - thumbH)}px)`,
                      transition: "transform 240ms cubic-bezier(.2,.7,.2,1)",
                    }}
                  />
                </div>
              )}

              {focused && (
                <Detail
                  t={focused}
                  gameTitle={displayTitle}
                  className="absolute left-[1222px] right-[104px] top-[410px] h-[548px]"
                />
              )}
            </>
          ) : (
            <>
              <div className="absolute left-0 right-0 top-[396px] h-[420px] overflow-hidden">
                <div
                  className="flex gap-[22px] pl-[120px] pt-[14px]"
                  style={{
                    transform: `translateX(${-scrollX}px)`,
                    transition: "transform 240ms cubic-bezier(.2,.7,.2,1)",
                  }}
                >
                  {list.map((tr, n) => (
                    <TrophyCardTile
                      key={tr.id}
                      t={tr}
                      w={cardW}
                      focused={zone === "list" && n === idx}
                      onMouseEnter={() => (setZone("list"), setI(n))}
                      onClick={() => {
                        setZone("list");
                        setI(n);
                        if (tr.unlocked) {
                          if (tr.tier === "platinum") doPreviewPlat();
                          else sfx.trophy(tr.tier);
                        } else {
                          sfx.edge();
                        }
                      }}
                    />
                  ))}
                </div>
              </div>
              {focused && (
                <Detail
                  t={focused}
                  gameTitle={displayTitle}
                  compact
                  className="absolute left-[120px] right-[104px] top-[816px] h-[150px]"
                />
              )}
            </>
          )}

          <HintBar
            items={[
              { g: "dpad", label: "浏览" },
              { g: "l1", label: "筛选" },
              { g: "square", label: "刷新奖杯" },
              ...(plat ? [{ g: "triangle" as const, label: "白金庆祝" }] : []),
              { g: "circle", label: "返回" },
            ]}
          />
        </>
      )}
    </div>
  );
}

function TrophyArt({ t, size, radius = 14 }: { t: DisplayTrophy; size: number; radius?: number }) {
  if (t.hidden && !t.unlocked) {
    return (
      <span
        className="flex flex-none items-center justify-center bg-white/[.08]"
        style={{
          width: size,
          height: size,
          borderRadius: radius,
          background: "radial-gradient(circle at 50% 42%, rgba(255,255,255,.14), rgba(255,255,255,.04) 70%)",
        }}
      >
        <TrophyIcon tier={t.tier} size={Math.round(size * 0.68)} hidden />
      </span>
    );
  }
  if (t.tier === "platinum" || !t.icon) {
    return (
      <span
        className="flex flex-none items-center justify-center"
        style={{
          width: size,
          height: size,
          borderRadius: radius,
          background:
            t.tier === "platinum"
              ? "radial-gradient(circle at 50% 38%, rgba(170,205,255,.35), rgba(255,255,255,.04) 70%)"
              : t.unlocked
                ? "rgba(255,255,255,.07)"
                : "rgba(255,255,255,.04)",
        }}
      >
        <TrophyIcon
          tier={t.tier}
          size={Math.round(size * 0.7)}
          dim={!t.unlocked}
          glow={t.unlocked && t.tier === "platinum"}
        />
      </span>
    );
  }
  return (
    <SmartImg
      srcs={[t.icon]}
      className="flex-none object-cover"
      style={{
        width: size,
        height: size,
        borderRadius: radius,
        filter: t.unlocked ? "none" : "grayscale(1) brightness(.55)",
      }}
      fallback={
        <span
          className="flex flex-none items-center justify-center bg-white/[.07]"
          style={{ width: size, height: size, borderRadius: radius }}
        >
          <TrophyIcon tier={t.tier} size={Math.round(size * 0.68)} dim={!t.unlocked} />
        </span>
      }
    />
  );
}

function TrophyRow({
  t,
  focused,
  h,
  onMouseEnter,
  onClick,
}: {
  t: DisplayTrophy;
  focused: boolean;
  h: number;
  onMouseEnter: () => void;
  onClick: () => void;
}) {
  const platinum = t.tier === "platinum";
  const hidden = t.hidden && !t.unlocked;
  return (
    <div
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      className="relative flex flex-none cursor-pointer items-center gap-6 rounded-[18px] px-5 transition-colors"
      style={{
        height: h,
        background: focused
          ? "rgba(255,255,255,.16)"
          : platinum
            ? "linear-gradient(90deg, rgba(160,195,250,.16), rgba(255,255,255,.04))"
            : "rgba(255,255,255,.05)",
        boxShadow: focused ? "var(--ring-focus)" : undefined,
      }}
    >
      <TrophyArt t={t} size={72} />
      <div className="min-w-0 flex-1">
        <div
          className={`truncate text-[23px] font-medium ${
            platinum && t.unlocked ? "metal-text" : t.unlocked ? "text-white" : "text-white/80"
          }`}
        >
          {hidden ? "隐藏奖杯" : t.name}
        </div>
        <div className="mt-1.5 flex items-center gap-2 whitespace-nowrap text-[18px] text-[color:var(--dim)]">
          <TrophyIcon tier={t.tier} size={22} dim={!t.unlocked} />
          <span>{TIER_NAME[t.tier]}</span>
          {t.globalPercent !== null && (
            <>
              <span className="h-1 w-1 rounded-full bg-current opacity-55" />
              <RarityIcon percent={t.globalPercent} size={15} />
              <span>
                {fmtPct(t.globalPercent)} · {rarityLabel(t.globalPercent)}
              </span>
            </>
          )}
        </div>
      </div>
      <div
        className="tabular flex-none text-right text-[18px]"
        style={{ color: t.unlocked ? "var(--dim)" : "var(--faint)" }}
      >
        {t.unlocked ? (t.unlockedAt ? fmtDate(t.unlockedAt) : "已获得") : "未获得"}
      </div>
    </div>
  );
}

function TrophyCardTile({
  t,
  w,
  focused,
  onMouseEnter,
  onClick,
}: {
  t: DisplayTrophy;
  w: number;
  focused: boolean;
  onMouseEnter: () => void;
  onClick: () => void;
}) {
  const hidden = t.hidden && !t.unlocked;
  return (
    <div
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      className="relative flex flex-none cursor-pointer flex-col items-center rounded-[22px] p-6 text-center transition-colors"
      style={{
        width: w,
        height: 386,
        background: focused ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.06)",
        boxShadow: focused ? "var(--ring-focus)" : undefined,
      }}
    >
      <TrophyArt t={t} size={160} radius={20} />
      <div
        className={`mt-5 line-clamp-2 text-[21px] font-medium leading-snug ${
          t.tier === "platinum" && t.unlocked ? "metal-text" : ""
        }`}
      >
        {hidden ? "隐藏奖杯" : t.name}
      </div>
      <div className="mt-auto flex items-center gap-2 text-[16px] text-[color:var(--dim)]">
        <TrophyIcon tier={t.tier} size={22} dim={!t.unlocked} />
        {t.globalPercent !== null ? `${fmtPct(t.globalPercent)} · ` : ""}
        {t.unlocked ? "已获得" : "未获得"}
      </div>
    </div>
  );
}

function Detail({
  t,
  gameTitle,
  className,
  compact = false,
}: {
  t: DisplayTrophy;
  gameTitle: string;
  className: string;
  compact?: boolean;
}) {
  const hidden = t.hidden && !t.unlocked;
  const desc = hidden
    ? "这是一个隐藏奖杯。获得后会显示名称和说明。"
    : t.description || (t.tier === "platinum" ? `获得《${gameTitle}》的全部奖杯。` : "暂无成就描述。");

  return (
    <AnimatePresence mode="wait">
      <motion.aside
        key={t.id}
        initial={{ opacity: 0, y: 6 }}
        animate={{ opacity: 1, y: 0 }}
        exit={{ opacity: 0 }}
        transition={{ duration: 0.16 }}
        className={`ms-panel ${className} overflow-hidden`}
      >
        <div className={`flex h-full ${compact ? "items-center gap-7 px-7" : "flex-col px-9 py-7"}`}>
          <div className={compact ? "" : "flex justify-center"}>
            <div className="relative">
              {t.tier === "platinum" && t.unlocked && (
                <span
                  className="pointer-events-none absolute -inset-8 rounded-full"
                  style={{ background: "radial-gradient(circle, rgba(160,200,255,.36), transparent 66%)" }}
                />
              )}
              <TrophyArt t={t} size={compact ? 110 : 172} radius={24} />
            </div>
          </div>

          <div className={compact ? "min-w-0 flex-1" : "mt-6"}>
            <div className="flex items-center gap-2.5 text-[19px] text-[color:var(--dim)]">
              <TrophyIcon tier={t.tier} size={24} dim={!t.unlocked} />
              <span>{TIER_NAME[t.tier]}</span>
              {t.unlocked && (
                <span className="ml-auto inline-flex items-center gap-1.5 text-[18px] text-white">
                  <Check size={18} />
                  <span>已获得</span>
                </span>
              )}
            </div>
            <h3
              className={`mt-2 line-clamp-2 text-[30px] font-medium leading-snug ${
                t.tier === "platinum" && t.unlocked ? "metal-text" : "text-white"
              }`}
            >
              {hidden ? "隐藏奖杯" : t.name}
            </h3>
            <p className="mt-2.5 line-clamp-3 text-[19px] leading-relaxed text-[color:var(--dim)]">{desc}</p>
          </div>

          <div className={compact ? "w-[400px] flex-none" : "mt-auto pt-4"}>
            {t.globalPercent !== null ? (
              <>
                <div className="flex justify-between text-[18px] text-[color:var(--dim)]">
                  <span>{fmtPct(t.globalPercent)} 的玩家获得</span>
                  <span className="inline-flex items-center gap-2 font-medium text-white">
                    <RarityIcon percent={t.globalPercent} size={16} />
                    <span>{rarityLabel(t.globalPercent)}</span>
                  </span>
                </div>
                <div className="mt-2.5 h-[6px] overflow-hidden rounded-full bg-white/15">
                  <div
                    className="h-full rounded-full bg-white"
                    style={{ width: `${Math.max(2, Math.min(100, t.globalPercent))}%` }}
                  />
                </div>
              </>
            ) : (
              <div className="text-[18px] text-[color:var(--faint)]">
                {t.tier === "platinum" ? "获得全部奖杯后自动授予" : "暂无全球稀有度数据"}
              </div>
            )}
            <div className="mt-3.5 text-[18px] text-[color:var(--dim)]">
              {t.unlocked ? (t.unlockedAt ? `获得时间 · ${fmtDate(t.unlockedAt, true)}` : "已获得") : "还没获得"}
            </div>
          </div>
        </div>
      </motion.aside>
    </AnimatePresence>
  );
}
