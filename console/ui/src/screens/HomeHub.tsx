import type { ReactNode } from "react";
import { AnimatePresence, motion, type Transition } from "motion/react";
import { Image as ImageIcon, Play } from "lucide-react";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import { getGameTracks } from "../lib/bgm";
import type {
  ArchiveView,
  CaptureView,
  DlcItemView,
  GameDlcView,
  GameNewsView,
  GameView,
  TrophyDisplayTier,
  TrophySetView,
} from "../lib/bridge";
import { useMotion } from "../lib/settings";
import { SOURCE_NAME, trophyPct } from "./HomeInfo";

export const HUB = ["trophies", "trailer", "news", "dlc", "screens", "music", "archive", "assets"] as const;
export type HubKind = (typeof HUB)[number];

export const HUB_W: Record<HubKind, number> = {
  trophies: 520,
  trailer: 560,
  news: 520,
  dlc: 360,
  screens: 440,
  music: 420,
  archive: 420,
  assets: 420,
};

export interface HubCardProps {
  kind: HubKind;
  game: GameView;
  x: number;
  w: number;
  focused: boolean;
  musicOn: boolean;
  activeTrackIndex?: number;
  trophySet?: TrophySetView | null;
  archive?: ArchiveView | null;
  captures?: CaptureView[] | null;
  news?: GameNewsView | null;
  newsLoading?: boolean;
  newsError?: string | null;
  dlc?: GameDlcView | null;
  dlcLoading?: boolean;
  dlcError?: string | null;
  onClick: () => void;
}

function parseDlcReleaseMs(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const direct = Date.parse(trimmed);
  if (!Number.isNaN(direct)) return direct;
  const cnMatch = trimmed.match(/(\d{4})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*日/);
  if (cnMatch) {
    return Date.UTC(Number(cnMatch[1]), Number(cnMatch[2]) - 1, Number(cnMatch[3]));
  }
  return null;
}

function selectRecentDlc(items: DlcItemView[]): DlcItemView[] {
  return items
    .map((item, idx) => ({ item, idx, ts: parseDlcReleaseMs(item.releaseDate) }))
    .sort((a, b) => {
      if (a.ts !== null && b.ts !== null && b.ts !== a.ts) return b.ts - a.ts;
      if (a.ts !== null && b.ts === null) return -1;
      if (a.ts === null && b.ts !== null) return 1;
      return a.idx - b.idx;
    })
    .slice(0, 3)
    .map((x) => x.item);
}

export function HubCard({
  kind,
  game,
  x,
  w,
  focused,
  musicOn,
  activeTrackIndex = 0,
  trophySet,
  archive,
  captures,
  news,
  newsLoading = false,
  newsError = null,
  dlc,
  dlcLoading = false,
  dlcError = null,
  onClick,
}: HubCardProps) {
  const m = useMotion();
  const reduced = m.focus === 0;
  const brisk = !reduced && m.focus <= 80;

  const ringSpring: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 580, damping: 36, mass: 0.72 }
      : { type: "spring", stiffness: 360, damping: 29, mass: 0.88 };

  const liftTransition: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 560, damping: 34, mass: 0.7 }
      : { type: "spring", stiffness: 360, damping: 28, mass: 0.85 };

  const base =
    "blur-surface absolute top-0 h-[340px] cursor-pointer rounded-[22px] border transition-[border-color,box-shadow]";
  const head = (icon: ReactNode, label: string) => (
    <div className="flex items-center gap-2.5 text-[18px] font-medium text-white/80">
      {icon}
      {label}
    </div>
  );
  const caption = (title: string, subtitle: string) => (
    <div className="absolute bottom-7 left-7 right-7">
      <div title={title} className="line-clamp-2 text-[26px] font-light leading-tight tracking-wide">
        {title}
      </div>
      <div className="mt-2 truncate text-[15px] text-white/55">{subtitle}</div>
    </div>
  );

  let body: ReactNode = null;
  const tp = game.trophyProgress;
  const pct = trophyPct(game);

  if (kind === "trophies") {
    const items = trophySet?.items ?? [];
    const tierCounts: Record<TrophyDisplayTier, number> = {
      platinum: game.platinum || trophySet?.platinum ? 1 : 0,
      gold: items.filter((t) => t.unlocked && t.tier === "gold").length,
      silver: items.filter((t) => t.unlocked && t.tier === "silver").length,
      bronze: items.filter((t) => t.unlocked && t.tier === "bronze").length,
    };
    const recentUnlocked = items
      .filter((t) => t.unlocked)
      .sort((a, b) => (b.unlockedAt ?? "").localeCompare(a.unlockedAt ?? ""))
      .slice(0, 5);
    const hasTotal = (tp && tp.total > 0) || items.length > 0;
    const unlockedCount = tp ? tp.unlocked : items.filter((t) => t.unlocked).length;
    const totalCount = tp ? tp.total : items.length;
    const computedPct = totalCount > 0 ? Math.min(100, Math.round((unlockedCount / totalCount) * 100)) : pct;

    body = hasTotal ? (
      <div className="flex h-full flex-col p-7">
        {head(<TrophyIcon tier={game.platinum ? "platinum" : "gold"} size={22} />, "奖杯")}
        <div className="mt-5 flex items-end gap-4">
          <span className={`tabular text-[60px] font-semibold leading-none ${game.platinum ? "metal-text" : ""}`}>
            {computedPct}%
          </span>
          <span className="pb-2 text-[18px] text-white/60">
            {unlockedCount}/{totalCount}
          </span>
        </div>
        <div className="mt-4 h-[5px] overflow-hidden rounded-full bg-white/12">
          <div
            className="h-full rounded-full"
            style={{
              width: `${computedPct}%`,
              background: game.platinum ? "linear-gradient(90deg,#8fb2e6,#fff)" : "var(--glow)",
            }}
          />
        </div>
        <div className="mt-6 flex gap-6">
          {(["platinum", "gold", "silver", "bronze"] as const).map((tier) => (
            <span key={tier} className="tabular flex items-center gap-2 text-[19px]">
              <TrophyIcon tier={tier} size={28} dim={!tierCounts[tier]} />
              {trophySet ? tierCounts[tier] : tier === "platinum" ? tierCounts.platinum : "—"}
            </span>
          ))}
        </div>
        <div className="mt-auto flex items-center gap-2.5">
          {recentUnlocked.length > 0 ? (
            recentUnlocked.map((t) => (
              <div
                key={t.apiName}
                className="h-[46px] w-[46px] flex-none overflow-hidden rounded-[10px] bg-white/8"
                title={t.name}
              >
                <SmartImg
                  srcs={[t.icon]}
                  alt={t.name}
                  className="h-full w-full object-cover"
                  fallback={
                    <span className="flex h-full w-full items-center justify-center">
                      <TrophyIcon tier={t.tier} size={32} />
                    </span>
                  }
                />
              </div>
            ))
          ) : (
            <span className="text-[14px] text-white/45">
              {game.platinum ? "已达成白金奖杯 · 按 ✕ 查看全部奖杯" : "按 ✕ 打开奖杯详情与未解锁列表"}
            </span>
          )}
        </div>
      </div>
    ) : (
      <div className="flex h-full flex-col items-center justify-center gap-4 p-8 text-center text-white/60">
        <TrophyIcon tier="silver" size={64} dim />
        <div className="text-[20px]">暂无奖杯数据</div>
        <div className="text-[15px] text-white/40">{SOURCE_NAME[game.source]} · 暂未同步成就</div>
      </div>
    );
  }

  if (kind === "trailer") {
    body = game.media.trailer ? (
      <>
        <SmartImg
          srcs={[game.media.hero, ...(game.media.wallpapers ?? []), game.media.cover]}
          className="absolute inset-0 h-full w-full object-cover"
          fallback={<div className="h-full w-full bg-white/[.04]" />}
        />
        <div
          className="absolute inset-0"
          style={{ background: "linear-gradient(0deg, rgba(0,0,0,.85), rgba(0,0,0,.05) 60%)" }}
        />
        <div className="blur-surface absolute left-1/2 top-[42%] flex h-[78px] w-[78px] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-white/20">
          <Play size={32} fill="#fff" />
        </div>
        <div className="absolute bottom-6 left-7 right-7">
          <div className="text-[15px] text-white/65">官方预告</div>
          <div className="mt-1 truncate text-[22px] font-medium">{game.title}</div>
        </div>
      </>
    ) : (
      <div className="flex h-full flex-col items-center justify-center gap-3 p-8 text-center text-white/50">
        <Play size={44} strokeWidth={1.3} />
        <div className="text-[19px]">暂无官方预告</div>
      </div>
    );
  }

  if (kind === "news") {
    const latest = news?.items?.[0] ?? null;
    const newsCount = news?.items?.length ?? 0;
    const isStale = news?.source === "cache_stale";
    const dateStr = latest?.publishedAt ? latest.publishedAt.slice(0, 10) : "官方公告";
    const headline = newsLoading && !news
      ? "正在加载官方公告…"
      : latest
        ? latest.title
        : newsError && !news
          ? "官方公告加载失败"
          : "暂时没有新消息";
    const sub = newsCount > 0
      ? isStale
        ? `离线缓存 · 共 ${newsCount} 条公告`
        : `共 ${newsCount} 条公告`
      : newsError && !news
        ? `${newsError} · 按 ✕ 重试`
        : game.source === "steam"
          ? "新消息会显示在这里"
          : `${SOURCE_NAME[game.source]} 暂不提供官方公告`;

    body = (
      <>
        <SmartImg srcs={[game.media.hero, game.media.cover]} className="absolute inset-0 h-full w-full object-cover opacity-20" />
        <div className="absolute inset-0 bg-gradient-to-t from-black/50 to-transparent" />
        <div className="absolute left-7 right-7 top-7">
          <div className="tabular text-[14px] text-white/45">{dateStr}</div>
          <div className="mt-5 line-clamp-3 text-[26px] font-light leading-relaxed">{headline}</div>
        </div>
        {caption("更新与新闻", sub)}
      </>
    );
  }

  if (kind === "dlc") {
    const total = dlc ? dlc.totalCount : (game.dlcCount ?? 0);
    const items = dlc?.items?.length ? selectRecentDlc(dlc.items) : [];
    const subtitle = dlcLoading && !dlc && game.source === "steam"
      ? "正在加载…"
      : total > 0
        ? "最近发布"
        : "暂无追加内容";

    body = (
      <>
        <SmartImg srcs={[game.media.hero, game.media.cover]} className="absolute inset-0 h-full w-full object-cover opacity-15" />
        <div className="absolute inset-0 bg-gradient-to-t from-black/65 to-transparent" />
        <div className="absolute left-7 right-7 top-6 flex items-center gap-5">
          <div className="tabular text-[64px] font-light leading-none">{total.toString().padStart(2, "0")}</div>
          <div>
            <div className="text-[24px] font-light">追加内容</div>
            <div className="mt-1 text-[13px] text-white/45">{subtitle}</div>
          </div>
        </div>
        <div data-dlc-list className="absolute left-7 right-7 top-[112px] space-y-3">
          {items.map((item) => (
            <div key={item.appId} className="flex h-[46px] items-center gap-3.5">
              <SmartImg
                srcs={[item.headerImage]}
                alt={item.name}
                className="h-[46px] w-[76px] shrink-0 rounded-[6px] border border-white/10 bg-black/20 object-cover"
                fallback={
                  <div className="flex h-[46px] w-[76px] shrink-0 items-center justify-center rounded-[6px] border border-white/10 bg-white/[.08] text-[12px] text-white/50">
                    DLC
                  </div>
                }
              />
              <span title={item.name} className="line-clamp-2 text-[18px] font-light leading-snug">
                {item.name}
              </span>
            </div>
          ))}
          {items.length === 0 && (
            <div className="text-[16px] leading-relaxed text-white/50">
              {dlcLoading && game.source === "steam"
                ? "正在同步官方追加内容…"
                : dlcError
                  ? `加载失败 · 按 ✕ 打开重试`
                  : total > 0
                    ? "在平台查看追加内容"
                    : game.source === "steam"
                      ? "该游戏暂未发布追加内容"
                      : `${SOURCE_NAME[game.source]} 暂不支持拉取 DLC`}
            </div>
          )}
        </div>
        {total > 0 && (
          <div className="absolute bottom-6 left-7 text-[14px] text-white/50">
            查看全部 {total} 项 <span className="ml-2">→</span>
          </div>
        )}
      </>
    );
  }

  if (kind === "screens") {
    const merged: string[] = [];
    const seen = new Set<string>();
    for (const c of captures ?? []) {
      const u = c.image || c.thumbnail;
      if (u && !seen.has(u)) {
        seen.add(u);
        merged.push(u);
      }
    }
    for (const wp of game.media.wallpapers ?? []) {
      if (wp && !seen.has(wp)) {
        seen.add(wp);
        merged.push(wp);
      }
    }

    body = (
      <>
        <SmartImg
          srcs={[merged[0], game.media.hero, game.media.cover]}
          className="absolute inset-0 h-full w-full object-cover"
          fallback={
            <div className="flex h-full w-full items-center justify-center bg-white/[.04]">
              <ImageIcon size={42} className="text-white/30" />
            </div>
          }
        />
        <div className="absolute inset-0 bg-gradient-to-t from-black/90 via-black/15 to-transparent" />
        <div className="blur-surface absolute right-6 top-6 rounded-full bg-black/35 px-3 py-1 text-[14px]">
          {merged.length} 张
        </div>
        {caption("画面集", merged.length > 0 ? "查看游戏截图" : "上传或同步壁纸")}
      </>
    );
  }

  if (kind === "music") {
    const realTracks = getGameTracks(game);
    const activeTrack =
      realTracks.length > 0
        ? realTracks[activeTrackIndex % realTracks.length]
        : { title: `${game.title} · 环境主题音`, url: null, source: "主机环境主题音" };

    body = (
      <>
        {/* Vinyl record tucked behind the cover; stays mounted so pausing preserves exact angle */}
        <div
          data-record
          aria-label={musicOn ? "原声播放中" : "原声已暂停"}
          className="record-disc absolute left-[152px] top-[32px] h-[176px] w-[176px] rounded-full border border-white/15"
          style={{
            animationPlayState: musicOn ? "running" : "paused",
            background:
              "repeating-radial-gradient(circle, #111419 0px, #111419 3px, #2b2e34 4px, #111419 5px)",
            boxShadow: "0 10px 24px #0009",
          }}
        >
          <div
            className="absolute inset-0 rounded-full"
            style={{
              background:
                "conic-gradient(from 20deg,transparent 0deg,#fff2 45deg,transparent 85deg,transparent 180deg,#fff1 225deg,transparent 265deg)",
            }}
          />
          <div className="absolute inset-[59px] overflow-hidden rounded-full">
            <SmartImg
              srcs={[game.media.cover, game.media.hero]}
              className="h-full w-full object-cover"
              fallback={<div className="h-full w-full bg-white/15" />}
            />
          </div>
          <span className="absolute left-1/2 top-1/2 h-2 w-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-black ring-2 ring-white/20" />
        </div>
        <SmartImg
          srcs={[game.media.cover, game.media.hero]}
          alt={game.title}
          className="absolute left-[56px] top-7 h-[184px] w-[184px] rounded-[4px] object-cover shadow-[8px_10px_24px_rgba(0,0,0,.65)]"
          fallback={
            <div
              className="absolute left-[56px] top-7 flex h-[184px] w-[184px] items-end rounded-[4px] p-4 text-[18px] font-semibold shadow-[8px_10px_24px_rgba(0,0,0,.65)]"
              style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}
            >
              {game.title}
            </div>
          }
        />
        {caption(activeTrack.title, "游戏原声")}
      </>
    );
  }

  if (kind === "archive") {
    const totalSec = archive?.totalPlaytimeSeconds ?? game.playtimeSeconds;
    const totalHours = totalSec / 3600;
    const bigNum =
      totalSec <= 0
        ? "0"
        : totalHours < 1
          ? String(Math.max(1, Math.round(totalSec / 60)))
          : totalHours >= 10
            ? String(Math.round(totalHours))
            : totalHours.toFixed(1);
    const unit = totalSec > 0 && totalHours < 1 ? "分钟" : "小时";

    const rawMonths = archive?.months ?? [];
    const last12 = rawMonths.slice(-12);
    const paddedMonths =
      last12.length >= 12
        ? last12
        : [
            ...Array.from({ length: 12 - last12.length }, (_, k) => ({
              month: `pad-${k}`,
              seconds: 0 as number | null,
            })),
            ...last12,
          ];
    const maxSec = Math.max(...paddedMonths.map((item) => item.seconds ?? 0), 1);
    const archiveSub = archive?.historyStart
      ? `记录始于 ${archive.historyStart.slice(0, 10)} · 过去 12 个月`
      : "过去 12 个月";

    body = (
      <>
        <div className="absolute left-7 top-6 flex items-baseline gap-3">
          <span className="tabular text-[60px] font-light leading-none">{bigNum}</span>
          <span className="text-[17px] text-white/50">{unit}</span>
        </div>
        <div className="absolute left-7 right-7 top-[114px] flex h-[94px] items-end gap-2">
          {paddedMonths.map((item, idx) => {
            const sec = item.seconds ?? 0;
            const pctH = sec > 0 ? Math.max(8, (sec / maxSec) * 100) : 0;
            const isLast = idx === paddedMonths.length - 1;
            return (
              <span
                key={`${item.month}-${idx}`}
                className="flex-1 rounded-t-[2px]"
                style={{
                  height: `${pctH}%`,
                  minHeight: 3,
                  background: isLast ? "rgba(255,255,255,.8)" : "rgba(255,255,255,.2)",
                }}
              />
            );
          })}
        </div>
        {caption("游玩记录", archiveSub)}
      </>
    );
  }

  if (kind === "assets") {
    body = (
      <>
        <div className="absolute left-7 right-7 top-7 h-[176px] overflow-hidden rounded-[8px] border border-white/10">
          <SmartImg
            srcs={[game.media.hero, game.media.cover]}
            className="h-full w-full object-cover opacity-50"
            fallback={<div className="h-full w-full bg-white/[.06]" />}
          />
          <div className="absolute inset-0 bg-black/20" />
          {game.media.logo ? (
            <SmartImg
              srcs={[game.media.logo]}
              alt={game.title}
              className="absolute inset-[24px] h-[128px] w-[calc(100%-48px)] object-contain"
            />
          ) : (
            <div className="absolute inset-[24px] flex items-center justify-center text-center text-[24px] font-semibold text-white/85">
              {game.title}
            </div>
          )}
        </div>
        {caption("游戏素材", "背景、标志与媒体")}
      </>
    );
  }

  return (
    <motion.div
      data-hub-card={kind}
      onClick={onClick}
      animate={{ y: focused && !reduced ? -4 : 0 }}
      whileTap={reduced ? undefined : { scale: 0.985 }}
      transition={liftTransition}
      className={base}
      style={{
        left: x,
        width: w,
        zIndex: focused ? 2 : 1,
        background: "rgba(16,19,28,.62)",
        borderColor: focused ? "rgba(255,255,255,.28)" : "rgba(255,255,255,.1)",
        boxShadow: focused
          ? "0 18px 42px rgba(0,0,0,.55), 0 0 28px color-mix(in srgb, var(--glow) 22%, transparent)"
          : "0 8px 24px rgba(0,0,0,.32)",
        ["--r" as string]: "22px",
        overflow: "visible",
      }}
    >
      <div className="absolute inset-0 overflow-hidden rounded-[22px]">{body}</div>
      <AnimatePresence>
        {focused && (
          <motion.span
            key="hub-ring"
            layoutId="home-hub-ring"
            className="focus-ring"
            initial={{ opacity: 0, scale: reduced ? 1 : 0.96 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: reduced ? 1 : 0.97 }}
            transition={ringSpring}
            style={{ borderRadius: 30 }}
          />
        )}
      </AnimatePresence>
    </motion.div>
  );
}
