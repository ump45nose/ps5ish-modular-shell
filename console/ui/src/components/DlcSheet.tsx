import { useEffect, useMemo, useRef, useState } from "react";
import { motion, type Transition } from "motion/react";
import { AlertTriangle, Check, ExternalLink, Puzzle, RefreshCw, WifiOff } from "lucide-react";
import { HintBar } from "./Glyph";
import { SmartImg } from "./SmartImg";
import { api, type DlcItemView, type GameDlcView, type GameView } from "../lib/bridge";
import { useActions, type Action } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { useMotion } from "../lib/settings";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";

export interface DlcSheetProps {
  game: GameView;
  dlc: GameDlcView | null;
  loading: boolean;
  refreshing: boolean;
  error?: string | null;
  onRefresh: () => void;
  onClose: () => void;
}

type DlcFilter = "all" | "owned" | "unowned";
const FILTERS: readonly DlcFilter[] = ["all", "owned", "unowned"];
const COLS = 2;

function formatCachedAgo(iso: string | null | undefined): string {
  if (!iso) return "";
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return iso.slice(0, 10);
  const diffMin = Math.max(0, Math.floor((Date.now() - ms) / 60_000));
  if (diffMin < 1) return "刚刚";
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr} 小时前`;
  const diffDay = Math.floor(diffHr / 24);
  return `${diffDay} 天前`;
}

export function DlcSheet({
  game,
  dlc,
  loading,
  refreshing,
  error,
  onRefresh,
  onClose,
}: DlcSheetProps) {
  const m = useMotion();
  const reduced = m.focus === 0;
  const [filter, setFilter] = useState<DlcFilter>("all");
  const [focusIdx, setFocusIdx] = useState(0);
  const gridRef = useRef<HTMLDivElement>(null);

  const allItems = dlc?.items ?? [];
  const ownedCount = dlc?.ownedCount ?? allItems.filter((i) => i.owned).length;
  const totalCount = dlc?.totalCount ?? allItems.length;
  const unownedCount = Math.max(0, totalCount - ownedCount);
  const isStale = dlc?.source === "cache_stale";
  const isUnsupported = dlc?.source === "unsupported" || game.source !== "steam";

  const filtered = useMemo<DlcItemView[]>(() => {
    if (filter === "owned") return allItems.filter((item) => item.owned);
    if (filter === "unowned") return allItems.filter((item) => !item.owned);
    return allItems;
  }, [allItems, filter]);

  const safeIdx = filtered.length > 0 ? Math.min(focusIdx, filtered.length - 1) : 0;
  const focusedItem = filtered[safeIdx] ?? null;

  useEffect(() => {
    setFocusIdx(0);
  }, [filter, game.id]);

  useScrollFocused(gridRef, safeIdx, {
    active: filtered.length > 0,
    margin: 24,
    resetKey: `${game.id}:${filter}`,
  });

  const openInSteam = (item: DlcItemView) => {
    sfx.confirm();
    void api
      .gamesOpenSteamStore(item.appId)
      .then(() => {
        toast.push({
          kind: "info",
          title: "已在 Steam 中打开",
          body: item.name,
        });
      })
      .catch(() => {});
  };

  useActions((a: Action) => {
    if (a === "quick" || a === "power") return false;
    if (a === "back") {
      sfx.back();
      onClose();
      return;
    }
    if (a === "square") {
      if (isUnsupported) return;
      if (refreshing || loading) {
        sfx.edge();
      } else {
        sfx.confirm();
        onRefresh();
      }
      return;
    }
    if (a === "l1" || a === "r1") {
      if (isUnsupported) return;
      const cur = FILTERS.indexOf(filter);
      const next = cur + (a === "r1" ? 1 : -1);
      if (next < 0 || next >= FILTERS.length) {
        sfx.edge();
      } else {
        sfx.move(a === "r1" ? "right" : "left");
        setFilter(FILTERS[next]);
      }
      return;
    }
    if (filtered.length === 0) return;

    if (a === "left") {
      if (safeIdx % COLS > 0) {
        sfx.move("left");
        setFocusIdx(safeIdx - 1);
      } else {
        sfx.edge();
      }
    } else if (a === "right") {
      if (safeIdx % COLS < COLS - 1 && safeIdx + 1 < filtered.length) {
        sfx.move("right");
        setFocusIdx(safeIdx + 1);
      } else {
        sfx.edge();
      }
    } else if (a === "up") {
      if (safeIdx - COLS >= 0) {
        sfx.move("up");
        setFocusIdx(safeIdx - COLS);
      } else {
        sfx.edge();
      }
    } else if (a === "down") {
      if (safeIdx + COLS < filtered.length) {
        sfx.move("down");
        setFocusIdx(safeIdx + COLS);
      } else if (safeIdx < filtered.length - 1 && Math.floor(safeIdx / COLS) < Math.floor((filtered.length - 1) / COLS)) {
        sfx.move("down");
        setFocusIdx(filtered.length - 1);
      } else {
        sfx.edge();
      }
    } else if (a === "confirm" && focusedItem) {
      openInSteam(focusedItem);
    }
  });

  const fade: Transition = reduced ? { duration: 0 } : { duration: 0.2, ease: "easeOut" };

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={fade}
      className="blur-surface absolute inset-0 z-[55] flex flex-col px-[80px] pb-[94px] pt-[54px]"
      style={{ background: "rgba(5, 7, 13, 0.88)" }}
    >
      {/* Top Bar */}
      <div className="flex flex-none items-center justify-between gap-6 border-b border-white/10 pb-5">
        <div className="flex min-w-0 items-center gap-3.5">
          <Puzzle size={24} strokeWidth={1.75} className="flex-none text-white/80" />
          <span className="truncate text-[24px] font-semibold tracking-tight text-white">
            {game.title} · DLC 与追加内容
          </span>
          {isStale ? (
            <span className="flex-none rounded-full border border-amber-400/35 bg-amber-500/15 px-3.5 py-1 text-[14px] font-medium text-amber-300">
              离线缓存
            </span>
          ) : dlc && !isUnsupported ? (
            <span className="tabular flex-none rounded-full border border-white/15 bg-white/[.08] px-3.5 py-1 text-[14px] font-medium text-white/80">
              已拥有 {ownedCount} / 共 {totalCount}
            </span>
          ) : null}
        </div>
        <div className="tabular flex flex-none items-center gap-3 text-[15px] text-white/50">
          {refreshing ? (
            <span className="flex items-center gap-2 text-white/80">
              <RefreshCw size={16} className={reduced ? "" : "animate-spin"} />
              正在刷新追加内容…
            </span>
          ) : dlc?.cachedAt && !isUnsupported ? (
            <span>更新于 {formatCachedAgo(dlc.cachedAt)}</span>
          ) : null}
        </div>
      </div>

      {/* Offline Banner */}
      {isStale && (
        <div className="mt-4 flex flex-none items-center gap-3 rounded-[14px] border border-amber-400/25 bg-amber-500/10 px-5 py-3 text-[15px] leading-snug text-amber-200">
          <WifiOff size={18} strokeWidth={1.75} className="flex-none text-amber-300" />
          <span>当前无法连接 Steam 商店接口，正在显示本地缓存的追加内容列表。联网后按 □ 刷新。</span>
        </div>
      )}

      {/* Filter Tabs */}
      {!isUnsupported && dlc && totalCount > 0 && (
        <div className="mt-5 flex flex-none items-center gap-3">
          {(
            [
              { id: "all", label: "全部", count: totalCount },
              { id: "owned", label: "已拥有", count: ownedCount },
              { id: "unowned", label: "未拥有", count: unownedCount },
            ] as const
          ).map((tab) => {
            const active = filter === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => {
                  sfx.move("right");
                  setFilter(tab.id);
                }}
                className={`tabular cursor-pointer rounded-full border px-5 py-2 text-[15px] font-medium transition-colors ${
                  active
                    ? "border-white/35 bg-white text-[#0b0d12]"
                    : "border-white/12 bg-white/[.05] text-white/70 hover:bg-white/[.1]"
                }`}
              >
                {tab.label} · {tab.count}
              </button>
            );
          })}
          <span className="ml-auto text-[14px] text-white/40">
            按 L1 / R1 切换筛选 · 选中项目按 ✕ 在 Steam 中查看或购买
          </span>
        </div>
      )}

      {/* Body */}
      <div className="mt-5 min-h-0 flex-1">
        {loading && !dlc ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[72px] w-[72px] items-center justify-center rounded-[20px] border border-white/12 bg-white/[.05] text-white/75">
              <RefreshCw size={30} strokeWidth={1.6} className={reduced ? "" : "animate-spin"} />
            </div>
            <div className="text-[22px] font-medium text-white">正在加载追加内容…</div>
            <div className="text-[16px] text-white/50">正在同步 Steam DLC 目录与本机已安装清单</div>
          </div>
        ) : error && !dlc ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[76px] w-[76px] items-center justify-center rounded-[22px] border border-amber-400/25 bg-amber-500/10 text-amber-300">
              <AlertTriangle size={34} strokeWidth={1.55} />
            </div>
            <div className="text-[24px] font-medium text-white">追加内容加载失败</div>
            <div className="max-w-[600px] text-[17px] leading-relaxed text-white/55">
              {error}。请检查网络连接或代理设置后按 □ 重试。
            </div>
          </div>
        ) : isUnsupported ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[76px] w-[76px] items-center justify-center rounded-[22px] border border-white/12 bg-white/[.05] text-white/50">
              <Puzzle size={36} strokeWidth={1.45} />
            </div>
            <div className="text-[24px] font-medium text-white">暂不支持拉取 DLC 列表</div>
            <div className="max-w-[600px] text-[17px] leading-relaxed text-white/50">
              目前仅 Steam 游戏支持拉取官方追加内容目录与本机已拥有状态。
            </div>
          </div>
        ) : filtered.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[76px] w-[76px] items-center justify-center rounded-[22px] border border-white/12 bg-white/[.05] text-white/50">
              <Puzzle size={36} strokeWidth={1.45} />
            </div>
            <div className="text-[24px] font-medium text-white">
              {totalCount === 0
                ? "该游戏暂无追加内容"
                : filter === "owned"
                  ? "本机暂未检测到已安装的 DLC"
                  : "所有追加内容均已拥有"}
            </div>
            <div className="max-w-[600px] text-[17px] leading-relaxed text-white/50">
              {totalCount === 0
                ? "Steam 商店未列出该游戏的 DLC，你可以按 □ 重新检查。"
                : filter === "owned"
                  ? "已拥有状态根据本机 Steam 游戏清单实时识别；未安装的游戏可按 L1/R1 查看全部 DLC。"
                  : "当前筛选条件下没有未拥有的追加内容。"}
            </div>
          </div>
        ) : (
          <div
            ref={gridRef}
            className="scrollbar-none grid h-full min-h-0 auto-rows-max grid-cols-2 gap-4 overflow-y-auto px-3 py-3"
          >
            {filtered.map((item, i) => {
              const selected = i === safeIdx;
              return (
                <button
                  key={item.appId}
                  type="button"
                  data-focus-item={selected ? "true" : undefined}
                  onMouseEnter={() => setFocusIdx(i)}
                  onClick={() => openInSteam(item)}
                  className={`relative flex cursor-pointer items-stretch gap-4 rounded-[16px] border p-3.5 text-left transition-colors ${
                    selected
                      ? "border-white/35 bg-white/[.12]"
                      : "border-white/[.08] bg-white/[.04] hover:bg-white/[.07]"
                  }`}
                  style={{ ["--r" as string]: "16px" }}
                >
                  <div className="aspect-[460/215] w-[228px] flex-none overflow-hidden rounded-[10px] bg-white/[.06]">
                    <SmartImg
                      srcs={[item.headerImage]}
                      alt={item.name}
                      className="h-full w-full object-cover"
                      fallback={
                        <div className="flex h-full w-full items-center justify-center bg-white/[.04] text-white/30">
                          <Puzzle size={28} strokeWidth={1.4} />
                        </div>
                      }
                    />
                  </div>
                  <div className="flex min-w-0 flex-1 flex-col py-0.5">
                    <div className="line-clamp-2 text-[18px] font-medium leading-snug text-white">
                      {item.name}
                    </div>
                    <div className="tabular mt-1.5 text-[14px] text-white/45">
                      {item.releaseDate ? `发行于 ${item.releaseDate}` : `AppID ${item.appId}`}
                    </div>
                    <div className="mt-auto flex items-center justify-between gap-2 pt-3">
                      <div className="flex flex-wrap items-center gap-2">
                        {item.owned ? (
                          <span className="inline-flex items-center gap-1 rounded-full border border-emerald-400/35 bg-emerald-500/15 px-3 py-0.5 text-[13px] font-medium text-emerald-300">
                            <Check size={13} strokeWidth={2.4} />
                            已拥有
                          </span>
                        ) : item.isFree ? (
                          <span className="inline-flex items-center rounded-full border border-white/20 bg-white/[.09] px-3 py-0.5 text-[13px] font-medium text-white/85">
                            免费
                          </span>
                        ) : (
                          <>
                            {item.priceText && (
                              <span className="tabular inline-flex items-center rounded-full border border-white/18 bg-white/[.08] px-3 py-0.5 text-[13px] font-medium text-white/90">
                                {item.priceText}
                              </span>
                            )}
                            {item.discountPercent > 0 && (
                              <span className="tabular inline-flex items-center rounded-full border border-emerald-400/35 bg-emerald-500/20 px-2.5 py-0.5 text-[13px] font-semibold text-emerald-300">
                                -{item.discountPercent}%
                              </span>
                            )}
                          </>
                        )}
                      </div>
                      {selected && (
                        <span className="inline-flex flex-none items-center gap-1 text-[13px] text-white/65">
                          <ExternalLink size={13} strokeWidth={1.75} />
                          Steam
                        </span>
                      )}
                    </div>
                  </div>
                  {selected && (
                    <span
                      className="focus-ring"
                      style={{ inset: -4, borderRadius: 20 }}
                    />
                  )}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <HintBar
        items={[
          ...(focusedItem ? [{ g: "cross" as const, label: "在 Steam 中查看" }] : []),
          ...(!isUnsupported && totalCount > 0 ? [{ g: "l1" as const, label: "L1/R1 切换筛选" }] : []),
          ...(!isUnsupported ? [{ g: "square" as const, label: "刷新" }] : []),
          { g: "circle", label: "返回" },
        ]}
      />
    </motion.div>
  );
}
