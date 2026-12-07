import { AlertTriangle, ChevronRight } from "lucide-react";
import { TrophyIcon } from "./TrophyIcon";
import { SOURCE_NAME } from "../screens/HomeInfo";
import type {
  AccountView,
  GameView,
  TrophyDisplayTier,
  TrophySetView,
} from "../lib/bridge";

const TIERS: TrophyDisplayTier[] = ["platinum", "gold", "silver", "bronze"];

export type TrophyCardModel =
  | { status: "loading" }
  | {
      status: "ok";
      earned: number;
      total: number;
      pct: number;
      plat: boolean;
      tiers: Record<TrophyDisplayTier, number>;
    }
  | { status: "unsynced"; providerName: string }
  | { status: "error"; reason: string }
  | { status: "none" }
  | { status: "local" };

/**
 * Derives the honest trophy card state strictly from real backend DTOs
 * (GameView + TrophySetView + AccountView) without inventing tiers or fake stats.
 */
export function deriveTrophyCardModel(
  game: GameView,
  trophySet: TrophySetView | null | undefined,
  accounts: AccountView[],
  loading: boolean,
  error: string | null,
): TrophyCardModel {
  if (game.source === "local") return { status: "local" };

  if (trophySet && trophySet.available && trophySet.items.length > 0) {
    const items = trophySet.items;
    const total = items.length;
    const earned = items.filter((t) => t.unlocked).length;
    const plat = Boolean(trophySet.platinum || (total > 0 && earned === total));
    const pct = total > 0 ? Math.min(100, Math.round((earned / total) * 100)) : 0;
    const tiers: Record<TrophyDisplayTier, number> = {
      platinum: plat ? 1 : 0,
      gold: items.filter((t) => t.unlocked && t.tier === "gold").length,
      silver: items.filter((t) => t.unlocked && t.tier === "silver").length,
      bronze: items.filter((t) => t.unlocked && t.tier === "bronze").length,
    };
    return { status: "ok", earned, total, pct, plat, tiers };
  }

  if (loading && !trophySet) {
    if (game.trophyProgress && game.trophyProgress.total > 0) {
      const { unlocked, total } = game.trophyProgress;
      const pct = Math.min(100, Math.round((unlocked / total) * 100));
      return {
        status: "ok",
        earned: unlocked,
        total,
        pct,
        plat: game.platinum,
        tiers: { platinum: game.platinum ? 1 : 0, gold: 0, silver: 0, bronze: 0 },
      };
    }
    return { status: "loading" };
  }

  const acc = accounts.find((a) => a.provider === game.source);
  const connected = acc?.status === "connected";

  if (error) {
    return { status: "error", reason: error };
  }

  if (trophySet && !trophySet.available) {
    if (!connected) {
      return { status: "unsynced", providerName: SOURCE_NAME[game.source] };
    }
    return {
      status: "error",
      reason: trophySet.unavailableReason?.trim() || `${SOURCE_NAME[game.source]} 暂未返回奖杯数据`,
    };
  }

  if (trophySet && trophySet.available && trophySet.items.length === 0) {
    return { status: "none" };
  }

  if (game.trophyProgress && game.trophyProgress.total > 0) {
    const { unlocked, total } = game.trophyProgress;
    const pct = Math.min(100, Math.round((unlocked / total) * 100));
    return {
      status: "ok",
      earned: unlocked,
      total,
      pct,
      plat: game.platinum,
      tiers: { platinum: game.platinum ? 1 : 0, gold: 0, silver: 0, bronze: 0 },
    };
  }

  if (!connected) {
    return { status: "unsynced", providerName: SOURCE_NAME[game.source] };
  }

  return { status: "none" };
}

export function isTrophyCardFocusable(model: TrophyCardModel): boolean {
  return model.status === "ok" || model.status === "unsynced" || model.status === "error";
}

/** Compact Game Detail trophy panel matching Opus 5.5's 5 states + loading. */
export function TrophyCard({
  model,
  focused = false,
  onMouseEnter,
  onClick,
}: {
  model: TrophyCardModel;
  focused?: boolean;
  onMouseEnter?: () => void;
  onClick?: () => void;
}) {
  const focusable = isTrophyCardFocusable(model);

  if (model.status === "loading") {
    return (
      <div className="ms-panel flex h-full flex-col overflow-hidden px-7 py-6">
        <div className="flex items-center justify-between">
          <span className="text-[22px] font-medium text-white">奖杯</span>
          <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />
        </div>
        <div className="my-auto text-[19px] text-[color:var(--dim)]">正在读取奖杯进度…</div>
      </div>
    );
  }

  if (model.status === "ok") {
    return (
      <div
        onMouseEnter={onMouseEnter}
        onClick={onClick}
        className={`ms-panel flex h-full cursor-pointer flex-col overflow-hidden px-7 py-6 ${
          focused ? "ms-panel-focus" : ""
        }`}
      >
        <div className="flex items-center justify-between gap-2">
          <span className="text-[22px] font-medium text-white">奖杯</span>
          <span className="flex items-center gap-1.5 text-[18px] text-[color:var(--dim)]">
            {model.plat ? (
              <span className="inline-flex items-center gap-1.5 text-[#d6e4fb]">
                <TrophyIcon tier="platinum" size={20} glow />
                <span>已获得白金</span>
              </span>
            ) : (
              <span>全部奖杯</span>
            )}
            <ChevronRight size={19} className="opacity-75" />
          </span>
        </div>

        <div className="mt-3 flex items-baseline gap-3.5">
          <span className={`tabular text-[52px] font-light leading-none ${model.plat ? "metal-text" : "text-white"}`}>
            {model.pct}%
          </span>
          <span className="tabular text-[20px] text-[color:var(--dim)]">
            {model.earned} / {model.total}
          </span>
        </div>

        <div className="mt-3.5 h-[6px] overflow-hidden rounded-full bg-white/15">
          <div
            className="h-full rounded-full"
            style={{
              width: `${model.pct}%`,
              background: model.plat ? "linear-gradient(90deg, #8fb2e6, #ffffff, #a9c4ef)" : "#ffffff",
            }}
          />
        </div>

        <div className="mt-auto flex items-center justify-between pt-3">
          {TIERS.map((tier) => (
            <span key={tier} className="tabular flex items-center gap-1.5 text-[20px]">
              <TrophyIcon
                tier={tier}
                size={28}
                dim={model.tiers[tier] === 0}
                glow={tier === "platinum" && model.plat}
              />
              <span className="font-medium text-white">{model.tiers[tier]}</span>
            </span>
          ))}
        </div>
      </div>
    );
  }

  const meta =
    model.status === "unsynced"
      ? {
          headRight: "去登录",
          title: "还没同步奖杯",
          sub: `登录 ${model.providerName} 后显示`,
          muted: false,
        }
      : model.status === "error"
        ? {
            headRight: "重试",
            title: "奖杯读取失败",
            sub: model.reason,
            muted: false,
          }
        : model.status === "local"
          ? {
              headRight: "",
              title: "不同步奖杯",
              sub: "本地游戏没有奖杯数据",
              muted: true,
            }
          : {
              headRight: "",
              title: "没有奖杯",
              sub: "这款游戏没有设置成就",
              muted: true,
            };

  return (
    <div
      onMouseEnter={focusable ? onMouseEnter : undefined}
      onClick={focusable ? onClick : undefined}
      className={`ms-panel flex h-full flex-col overflow-hidden px-7 py-6 ${
        focusable ? "cursor-pointer" : "cursor-default"
      } ${focused && focusable ? "ms-panel-focus" : ""}`}
      style={meta.muted ? { background: "rgba(14,16,23,0.34)" } : undefined}
    >
      <div className="flex items-center justify-between gap-2">
        <span className={`text-[22px] font-medium ${meta.muted ? "text-[color:var(--dim)]" : "text-white"}`}>
          奖杯
        </span>
        {meta.headRight && (
          <span className="flex items-center gap-1 text-[18px] text-[color:var(--dim)]">
            <span>{meta.headRight}</span>
            <ChevronRight size={19} className="opacity-75" />
          </span>
        )}
      </div>

      <div className="my-auto flex flex-col items-start gap-2.5">
        {model.status === "error" ? (
          <span className="flex h-[42px] w-[42px] items-center justify-center rounded-full bg-rose-500/20 text-[color:var(--danger-soft)]">
            <AlertTriangle size={22} />
          </span>
        ) : (
          <TrophyIcon tier="silver" size={42} dim />
        )}
        <div className="min-w-0">
          <div className="text-[21px] font-medium text-white">{meta.title}</div>
          <div className="mt-1 line-clamp-2 text-[17px] leading-snug text-[color:var(--dim)]">
            {meta.sub}
          </div>
        </div>
      </div>
    </div>
  );
}
