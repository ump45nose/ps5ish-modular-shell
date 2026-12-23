import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { AnimatePresence, LayoutGroup, motion, type Transition } from "motion/react";
import {
  Download,
  Gamepad2,
  Image as ImageIcon,
  Languages,
  NotebookPen,
  Play,
  Rocket,
  SlidersHorizontal,
  Users,
  X,
} from "lucide-react";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TrophyLevelBadge, UnlockedTrophyIcon, trophyLevelTier } from "../components/TrophyIcon";
import { InstallStatusIcon, PlatformIcon } from "../components/PlatformIcon";
import { Eq } from "../components/Eq";
import { Spec } from "../components/Spec";
import { NoteStrip } from "../components/NoteStrip";
import { api, type CabinetView, type GameSource, type GameView, type TrophyDisplayTier } from "../lib/bridge";
import { useMotion } from "../lib/settings";

export type Stage = "image" | "music" | "loading" | "trailer";

export const SOURCE_NAME: Record<GameSource, string> = {
  steam: "Steam",
  epic: "Epic Games",
  xbox: "Xbox",
  local: "本地游戏",
};

export function trophyPct(game: GameView): number {
  const tp = game.trophyProgress;
  if (!tp || tp.total <= 0) return 0;
  return Math.min(100, Math.round((tp.unlocked / tp.total) * 100));
}

export function formatPlaytime(seconds: number): string {
  if (seconds <= 0) return "0 小时";
  const hours = seconds / 3600;
  if (hours < 1) return `${Math.max(1, Math.round(seconds / 60))} 分钟`;
  return hours >= 10 ? `${Math.round(hours)} 小时` : `${hours.toFixed(1)} 小时`;
}

export function formatLastPlayed(iso: string | null): string {
  if (!iso) return "尚未游玩";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10);
  const diffDays = Math.floor((Date.now() - d.getTime()) / 86_400_000);
  if (diffDays <= 0) return "今天";
  if (diffDays === 1) return "昨天";
  if (diffDays < 7) return `${diffDays} 天前`;
  return d.toISOString().slice(0, 10);
}

export function formatBytes(bytes: number | null): string | null {
  if (!bytes || bytes <= 0) return null;
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  return `${Math.round(bytes / (1024 * 1024))} MB`;
}

export function formatSessionDuration(startedAt: string | null): string | null {
  if (!startedAt) return null;
  const t = new Date(startedAt).getTime();
  if (Number.isNaN(t)) return null;
  const mins = Math.max(0, Math.floor((Date.now() - t) / 60_000));
  if (mins < 60) return `${mins} 分钟`;
  return `${Math.floor(mins / 60)} 小时 ${mins % 60} 分`;
}

export interface GameInfoProps {
  game: GameView;
  note: string;
  stage: Stage;
  progress: number;
  musicOn: boolean;
  trackTitle?: string | null;
  slide?: { i: number; n: number } | null;
  focusedAction: string | null;
  showSummary: boolean;
  showInfo: boolean;
  inHub: boolean;
  running: string | null;
  onAct: (k: string) => void;
}

const ICON_ACTION_LABEL: Record<string, string> = {
  config: "游戏配置",
  notes: "笔记",
};

export function GameInfo(props: GameInfoProps) {
  const { game, stage } = props;
  const plat = game.platinum;
  const tp = game.trophyProgress;
  const p = trophyPct(game);
  const sizeText = formatBytes(game.sizeBytes);
  const m = useMotion();
  const reduced = m.focus === 0;
  const brisk = !reduced && m.focus <= 80;
  const hasNote = Boolean(props.note.trim()) && !props.inHub;

  const ringSpring: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 600, damping: 36, mass: 0.72 }
      : { type: "spring", stiffness: 390, damping: 30, mass: 0.85 };

  const btnScaleTransition: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 620, damping: 34, mass: 0.68 }
      : { type: "spring", stiffness: 420, damping: 28, mass: 0.8 };

  const btn = (k: string, node: ReactNode, cls: string, style?: CSSProperties) => {
    const focused = props.focusedAction === k;
    const iconLabel = ICON_ACTION_LABEL[k];
    return (
      <motion.button
        key={k}
        aria-label={iconLabel}
        onClick={() => props.onAct(k)}
        animate={{ scale: focused && !reduced ? 1.03 : 1 }}
        whileTap={reduced ? undefined : { scale: 0.97 }}
        transition={btnScaleTransition}
        className={`group relative flex items-center justify-center ${cls}`}
        style={{
          ["--r" as string]: "999px",
          ...style,
          filter: focused ? "brightness(1.08)" : "none",
        }}
      >
        {node}
        {iconLabel && (
          <span
            className={`pointer-events-none absolute -top-10 whitespace-nowrap rounded-full bg-black/65 px-3 py-1 text-[16px] text-white transition-opacity ${
              focused ? "opacity-100" : "opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100"
            }`}
          >
            {iconLabel}
          </span>
        )}
        {focused && (
          <motion.span
            layoutId="home-action-ring"
            className="focus-ring"
            transition={ringSpring}
            style={{ borderRadius: 999 }}
          />
        )}
      </motion.button>
    );
  };

  return (
    <AnimatePresence mode="wait">
      <motion.div
        key={game.id}
        initial={{ opacity: 0, y: reduced ? 0 : 10 }}
        animate={{ opacity: 1, y: 0 }}
        exit={{ opacity: 0 }}
        transition={{ duration: reduced ? 0 : 0.28, ease: "easeOut" }}
      >
        <LayoutGroup id={`home-actions-${game.id}`}>
          {/* Now playing pill: title only, no category prefix */}
          <div
            className="blur-surface absolute left-[96px] top-[516px] flex h-[40px] items-center gap-3 rounded-full px-4 text-[16px]"
            style={{
              background: "rgba(0,0,0,.35)",
              opacity: stage === "image" || props.inHub || props.running ? 0 : 1,
              transition: "opacity 400ms",
            }}
          >
            {stage === "trailer" ? (
              <>
                <Play size={15} fill="#fff" />
                <span className="max-w-[320px] truncate text-white/90">{game.title}</span>
                <span className="h-[3px] w-[90px] overflow-hidden rounded-full bg-white/25">
                  <span className="block h-full" style={{ width: `${props.progress * 100}%`, background: "var(--glow)" }} />
                </span>
              </>
            ) : stage === "loading" ? (
              <>
                <span className="h-3 w-3 animate-spin rounded-full border-2 border-white/30 border-t-white" />
                <span className="text-white/80">正在准备预告…</span>
              </>
            ) : (
              <>
                <Eq playing={props.musicOn} className="text-[color:var(--glow)]" />
                <span className="max-w-[320px] truncate text-white/90">
                  {props.trackTitle || game.title}
                </span>
                {props.slide && props.slide.n > 1 && (
                  <span className="ml-1 flex items-center gap-2 border-l border-white/20 pl-3 text-white/70">
                    <ImageIcon size={15} /> 壁纸 {props.slide.i + 1}/{props.slide.n}
                    <span className="flex gap-1">
                      {Array.from({ length: Math.min(props.slide.n, 8) }, (_, k) => (
                        <span
                          key={k}
                          className="h-1.5 rounded-full bg-white"
                          style={{
                            width: k === props.slide!.i % Math.min(props.slide!.n, 8) ? 14 : 5,
                            opacity: k === props.slide!.i % Math.min(props.slide!.n, 8) ? 1 : 0.4,
                            transition: "all 300ms",
                          }}
                        />
                      ))}
                    </span>
                  </span>
                )}
              </>
            )}
          </div>

          {/* Game Logo with large title fallback */}
          <div className="absolute left-[96px] top-[572px] h-[170px] w-[680px]">
            <SmartImg
              srcs={[game.media.logo]}
              alt={game.title}
              className="absolute bottom-0 left-0 max-h-[170px] max-w-[600px] object-contain object-left-bottom drop-shadow-[0_8px_24px_rgba(0,0,0,.6)]"
              fallback={
                <div className="absolute bottom-0 left-0 line-clamp-2 text-[64px] font-bold leading-[1.04] tracking-tight drop-shadow-xl">
                  {game.title}
                </div>
              }
            />
          </div>

          {/* Primary Action Row: Play + Icon-only Config & Notes */}
          <div className="absolute left-[96px] top-[772px] flex items-center gap-5">
            {props.running ? (
              <>
                {btn(
                  "resume",
                  <span className="flex items-center gap-3">
                    <Play size={22} fill="currentColor" />
                    返回游戏
                  </span>,
                  "h-[68px] w-[300px] rounded-full text-[23px] font-semibold",
                  { background: "#fff", color: "#0b0d12" },
                )}
                {btn(
                  "close",
                  <span className="flex items-center gap-2.5">
                    <X size={22} />
                    关闭游戏
                  </span>,
                  "blur-surface h-[68px] rounded-full px-8 text-[20px]",
                  { background: "rgba(255,255,255,.16)" },
                )}
              </>
            ) : (
              btn(
                "play",
                game.installed ? (
                  <span className="flex items-center gap-3">
                    <Play size={22} fill="currentColor" />
                    开始游戏
                  </span>
                ) : (
                  <span className="flex items-center gap-3">
                    <Download size={22} />
                    {game.canInstall ? "安装" : "查看平台"}
                  </span>
                ),
                "h-[68px] w-[300px] rounded-full text-[23px] font-semibold",
                { background: "#fff", color: "#0b0d12" },
              )
            )}
            {btn(
              "config",
              <SlidersHorizontal size={26} />,
              "blur-surface h-[68px] w-[68px] rounded-full",
              { background: "rgba(255,255,255,.16)" },
            )}
            {btn(
              "notes",
              <NotebookPen size={26} />,
              "blur-surface h-[68px] w-[68px] rounded-full",
              { background: "rgba(255,255,255,.16)" },
            )}
          </div>

          {/* Metadata line with integrated playtime */}
          <div className="absolute left-[96px] top-[862px] flex items-center gap-3 text-[18px] text-white/70">
            {props.running && (
              <>
                <span className="flex items-center gap-2 text-emerald-300">
                  <span className="h-2 w-2 rounded-full bg-emerald-400" />
                  运行中 {props.running}
                </span>
                <span className="text-white/30">·</span>
              </>
            )}
            <span>上次游玩 {formatLastPlayed(game.lastPlayedAt)}</span>
            <span className="text-white/30">·</span>
            <span>已玩 {formatPlaytime(game.playtimeSeconds)}</span>
            <span className="text-white/30">·</span>
            <span className="inline-flex items-center gap-2.5">
              <InstallStatusIcon installed={game.installed} size={17} className="text-white/75" />
              <PlatformIcon source={game.source} size={18} className="text-white/85" />
            </span>
            {sizeText && (
              <>
                <span className="text-white/30">·</span>
                <span>{sizeText}</span>
              </>
            )}
          </div>
          <Spec style={{ left: 96, top: 744 }}>主按钮 300×68 · 圆按钮 68 · 焦点回弹 555ms</Spec>

          {/* Quiet rotating note strip below metadata */}
          {hasNote && <NoteStrip key={game.id} text={props.note} onOpen={() => props.onAct("notes")} />}

          {/* Right-side game info chips & store metadata */}
          {props.showInfo &&
            (() => {
              const companies = Array.from(
                new Set(
                  [...(game.developers ?? []), ...(game.publishers ?? [])]
                    .map((s) => s.trim())
                    .filter(Boolean),
                ),
              );
              const hasMetaRow =
                game.metacritic != null ||
                game.controllerSupport === "full" ||
                game.controllerSupport === "partial" ||
                Boolean(game.zhSupported) ||
                Boolean(game.modes && game.modes.length > 0) ||
                Boolean(game.requiredAge && game.requiredAge > 0);
              return (
                <div
                  className="absolute right-[96px] top-[478px] w-[560px] text-left"
                  style={{ opacity: props.inHub ? 0 : 1, transition: "opacity 300ms" }}
                >
                  {game.genres.length > 0 && (
                    <div className="flex flex-wrap gap-2">
                      {game.genres.slice(0, 5).map((g) => (
                        <span
                          key={g}
                          className="blur-surface rounded-full border border-white/15 bg-black/25 px-3 py-1 text-[15px] text-white/80"
                        >
                          {g}
                        </span>
                      ))}
                    </div>
                  )}
                  {game.description?.trim() && (
                    <p className="mt-4 line-clamp-3 text-[18px] leading-[1.6] text-white/80 drop-shadow">
                      {game.description.trim()}
                    </p>
                  )}
                  {hasMetaRow && (
                    <div className="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2 text-[15px] text-white/70">
                      {game.metacritic != null && (
                        <span className="flex items-center gap-2">
                          <span
                            className="tabular flex h-[28px] w-[34px] items-center justify-center rounded-[6px] text-[15px] font-bold text-black"
                            style={{
                              background:
                                game.metacritic >= 85
                                  ? "#66cc33"
                                  : game.metacritic >= 75
                                    ? "#ffcc33"
                                    : "#ff6a4d",
                            }}
                          >
                            {game.metacritic}
                          </span>
                          Metacritic
                        </span>
                      )}
                      {(game.controllerSupport === "full" || game.controllerSupport === "partial") && (
                        <span className="flex items-center gap-1.5">
                          <Gamepad2 size={17} />
                          {game.controllerSupport === "full" ? "完全支持手柄" : "部分支持手柄"}
                        </span>
                      )}
                      {game.zhSupported && (
                        <span className="flex items-center gap-1.5">
                          <Languages size={17} />
                          {game.zhAudio ? "中文配音" : "简体中文"}
                        </span>
                      )}
                      {game.modes && game.modes.length > 0 && (
                        <span className="flex items-center gap-1.5">
                          <Users size={17} />
                          {game.modes.slice(0, 2).join(" / ")}
                        </span>
                      )}
                      {game.requiredAge != null && game.requiredAge > 0 && (
                        <span className="rounded-[5px] border border-white/40 px-1.5 text-[13px] font-semibold">
                          {game.requiredAge}+
                        </span>
                      )}
                    </div>
                  )}
                  {game.source !== "steam" && (
                    <div className="mt-3 flex flex-wrap gap-2 text-[15px]">
                      <span className="flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1 text-white/80">
                        <Rocket size={15} />
                        {game.source === "epic"
                          ? "通过 Epic Games 启动器启动"
                          : game.source === "xbox"
                            ? "通过 Xbox 应用启动"
                            : "本地游戏 · 手动添加"}
                      </span>
                    </div>
                  )}
                  {(companies.length > 0 || game.releaseDate) && (
                    <div className="mt-3 truncate text-[15px] text-white/50">
                      {companies.slice(0, 2).join(" · ")}
                      {companies.length > 0 && game.releaseDate ? " · " : ""}
                      {game.releaseDate ?? ""}
                    </div>
                  )}
                </div>
              );
            })()}

          {/* Right-side compact Trophy Summary Card */}
          {props.showSummary && (
            <div className="absolute right-[96px] top-[792px]">
              {tp && tp.total > 0 ? (
                <motion.button
                  onClick={() => props.onAct("trophies")}
                  animate={{ scale: props.focusedAction === "trophies" && !reduced ? 1.03 : 1 }}
                  whileTap={reduced ? undefined : { scale: 0.98 }}
                  transition={btnScaleTransition}
                  className="blur-surface relative flex h-[100px] w-[560px] items-center rounded-[20px] px-7"
                  style={{
                    background: plat
                      ? "linear-gradient(120deg, rgba(40,58,95,.55), rgba(10,12,18,.45))"
                      : "rgba(10,12,18,.42)",
                    border: plat ? "none" : "1px solid rgba(255,255,255,.1)",
                    filter: props.focusedAction === "trophies" ? "brightness(1.1)" : "none",
                    ["--r" as string]: "20px",
                  }}
                >
                  {plat && <span className="plat-edge" style={{ borderRadius: 20 }} />}
                  <TrophyIcon tier={plat ? "platinum" : "gold"} size={50} glow={plat} />
                  <div className="mx-6 h-[54px] w-px bg-white/15" />
                  <div className="flex-1 text-left">
                    <div className="text-[15px] text-white/60">完成度</div>
                    <div className={`tabular text-[32px] font-semibold leading-tight ${plat ? "metal-text" : ""}`}>
                      {p}%
                    </div>
                  </div>
                  <div className="flex-1 text-left">
                    <div className="text-[15px] text-white/60">{plat ? "白金" : "已获得"}</div>
                    <div className={`tabular text-[32px] font-semibold leading-tight ${plat ? "metal-text" : ""}`}>
                      {tp.unlocked}
                      <span className="text-[22px] opacity-60">/{tp.total}</span>
                    </div>
                  </div>
                  <div className="absolute bottom-0 left-5 right-5 h-[3px] overflow-hidden rounded-full bg-white/10">
                    <div
                      className="h-full"
                      style={{
                        width: `${p}%`,
                        background: plat ? "linear-gradient(90deg,#8fb2e6,#fff,#a9c4ef)" : "var(--glow)",
                      }}
                    />
                  </div>
                  {props.focusedAction === "trophies" && (
                    <motion.span
                      layoutId="home-action-ring"
                      className={`focus-ring ${plat ? "platinum" : ""}`}
                      transition={ringSpring}
                      style={{ borderRadius: 28 }}
                    />
                  )}
                </motion.button>
              ) : (
                <div
                  className="blur-surface flex h-[100px] w-[560px] items-center gap-4 rounded-[20px] px-7 text-[18px] text-white/60"
                  style={{ background: "rgba(10,12,18,.35)" }}
                >
                  <TrophyIcon tier="silver" size={44} dim />
                  该游戏暂未提供奖杯数据
                </div>
              )}
            </div>
          )}
        </LayoutGroup>
      </motion.div>
    </AnimatePresence>
  );
}

const CABINET_TIERS: TrophyDisplayTier[] = ["platinum", "gold", "silver", "bronze"];

export function CabinetPreview({ games }: { games: GameView[] }) {
  const m = useMotion();
  const reduced = m.focus === 0;
  const [cabinet, setCabinet] = useState<CabinetView | null>(null);

  useEffect(() => {
    let alive = true;
    void api
      .trophiesGetCabinet()
      .then((res) => {
        if (alive) setCabinet(res.data);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const gamesById = new Map(games.map((g) => [g.id, g]));
  const platCount = cabinet ? cabinet.counts.platinum : games.filter((g) => g.platinum).length;
  const totalUnlocked = cabinet
    ? cabinet.games.reduce((sum, g) => sum + g.unlocked, 0)
    : games.reduce((sum, g) => sum + (g.trophyProgress?.unlocked ?? 0), 0);
  const totalPossible = cabinet
    ? cabinet.games.reduce((sum, g) => sum + g.total, 0)
    : games.reduce((sum, g) => sum + (g.trophyProgress?.total ?? 0), 0);
  const overallPct = totalPossible > 0 ? Math.min(100, Math.round((totalUnlocked / totalPossible) * 100)) : 0;

  const leading = (() => {
    const libraryTrophies = games
      .filter((g) => g.trophyProgress && g.trophyProgress.total > 0)
      .map((g) => ({
        id: g.id,
        title: g.title,
        source: g.source,
        cover: g.media.cover,
        hero: g.media.hero,
        platinum: g.platinum,
        unlocked: g.trophyProgress!.unlocked,
        total: g.trophyProgress!.total,
        pct: trophyPct(g),
      }));

    if (cabinet && cabinet.games.length > 0) {
      return cabinet.games
        .filter((cg) => cg.total > 0)
        .map((cg) => {
          const g = gamesById.get(cg.gameId);
          const pct = Math.min(100, Math.round((cg.unlocked / cg.total) * 100));
          const pf = cg.platform ?? (cg.gameId.split(":")[0] as GameSource) ?? "steam";
          return {
            id: cg.gameId,
            title: g?.title || cg.title || cg.gameId,
            source: pf,
            cover: g?.media.cover ?? cg.cover ?? null,
            hero: g?.media.hero ?? g?.media.cover ?? cg.cover ?? null,
            platinum: cg.platinum,
            unlocked: cg.unlocked,
            total: cg.total,
            pct,
          };
        })
        .sort((a, b) => Number(b.platinum) - Number(a.platinum) || b.pct - a.pct || b.unlocked - a.unlocked)
        .slice(0, 5);
    }

    return libraryTrophies
      .sort((a, b) => Number(b.platinum) - Number(a.platinum) || b.pct - a.pct || b.unlocked - a.unlocked)
      .slice(0, 5);
  })();

  const ringR = 40;
  const ringC = 2 * Math.PI * ringR;
  const ringProgress = cabinet ? Math.max(0, Math.min(1, cabinet.levelProgress)) : overallPct / 100;
  const lvlTier = cabinet ? trophyLevelTier(cabinet.level) : "silver";
  const ringStroke =
    lvlTier === "platinum"
      ? ["#ffffff", "#74c2ff"]
      : lvlTier === "gold"
        ? ["#fff4c4", "#e5a92f"]
        : lvlTier === "silver"
          ? ["#ffffff", "#8fb3e8"]
          : ["#ffd8b8", "#c97a4b"];

  return (
    <motion.div
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.32, ease: [0.2, 0.7, 0.2, 1] }}
      className="pointer-events-none absolute inset-0"
    >
      {/* Atmospheric sapphire aurora backdrop wash */}
      <div
        className="absolute left-[40px] right-[40px] top-[320px] h-[300px] rounded-full opacity-80"
        style={{
          background:
            "radial-gradient(52% 90% at 22% 45%, rgba(120,170,255,.22), transparent 72%), radial-gradient(46% 85% at 82% 50%, rgba(150,192,255,.15), transparent 70%)",
          filter: "blur(24px)",
        }}
      />

      {/* Hero Stats Stage (Plan 2A: PS5 Immersive Data Wall) */}
      <div className="absolute left-[96px] right-[96px] top-[372px] flex items-center justify-between gap-10">
        {/* Left: Compact Official PS5 Icon + Number Hero Metrics */}
        <div className="flex items-center gap-12">
          {/* Platinum Hero */}
          <div className="flex items-center gap-5">
            <div className="relative flex items-center justify-center">
              <span
                className="absolute -inset-6 rounded-full"
                style={{
                  background: "radial-gradient(circle, rgba(110,196,255,.42), transparent 68%)",
                }}
              />
              <TrophyIcon tier="platinum" size={94} glow />
            </div>
            <div className="metal-text tabular text-[92px] font-semibold leading-none tracking-tight">
              {platCount}
            </div>
          </div>

          <div className="h-[68px] w-px bg-gradient-to-b from-transparent via-white/22 to-transparent" />

          {/* Unlocked Hero (PS5 Monochrome White Trophy Icon + Number + sleek progress gauge) */}
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-4">
              <UnlockedTrophyIcon size={50} glow />
              <div className="flex items-baseline gap-2.5">
                <span className="tabular text-[54px] font-semibold leading-none text-white">
                  {totalUnlocked.toLocaleString()}
                </span>
                {totalPossible > 0 && (
                  <span className="tabular text-[22px] font-light text-white/42">
                    / {totalPossible.toLocaleString()}
                  </span>
                )}
              </div>
            </div>
            {totalPossible > 0 && (
              <div className="flex items-center gap-3.5 pl-1">
                <div className="h-[5px] w-[230px] overflow-hidden rounded-full bg-white/12">
                  <div
                    className="h-full rounded-full"
                    style={{
                      width: `${overallPct}%`,
                      background: "linear-gradient(90deg, #7ea9ec, #dcebff, #ffffff)",
                      boxShadow: "0 0 12px rgba(170,210,255,.65)",
                    }}
                  />
                </div>
                <span className="tabular text-[16px] font-medium text-white/68">{overallPct}%</span>
              </div>
            )}
          </div>
        </div>

        {/* Right: Frosted Glass PS5 Level Emblem + 4-Tier Icon+Number Capsule */}
        <div
          className="blur-surface relative flex items-center gap-7 rounded-[26px] border border-white/12 px-7 py-4.5"
          style={{
            background: "linear-gradient(135deg, rgba(24,36,64,.62), rgba(10,14,24,.56))",
            boxShadow: "0 18px 46px rgba(0,0,0,.44), inset 0 1px 0 rgba(255,255,255,.14)",
          }}
        >
          {/* Official PS5 Level Emblem + Progress Arc */}
          <div className="flex items-center gap-4">
            <div className="relative flex h-[90px] w-[90px] flex-none items-center justify-center">
              <svg width={90} height={90} className="absolute inset-0 -rotate-90">
                <defs>
                  <linearGradient id="cab-prev-ring" x1="0" y1="0" x2="1" y2="1">
                    <stop offset="0%" stopColor={ringStroke[0]} />
                    <stop offset="100%" stopColor={ringStroke[1]} />
                  </linearGradient>
                </defs>
                <circle cx={45} cy={45} r={ringR} fill="rgba(255,255,255,.04)" stroke="rgba(255,255,255,.12)" strokeWidth={4} />
                <circle
                  cx={45}
                  cy={45}
                  r={ringR}
                  fill="none"
                  stroke="url(#cab-prev-ring)"
                  strokeWidth={4}
                  strokeLinecap="round"
                  strokeDasharray={ringC}
                  strokeDashoffset={ringC * (1 - ringProgress)}
                />
              </svg>
              {cabinet ? (
                <TrophyLevelBadge level={cabinet.level} size={56} glow />
              ) : (
                <TrophyIcon tier="platinum" size={48} glow />
              )}
            </div>
            <div className="flex flex-col">
              <span className="text-[12px] font-medium tracking-[0.18em] text-white/50">
                {cabinet ? "LV" : "完成"}
              </span>
              <span className="metal-text tabular text-[34px] font-semibold leading-none">
                {cabinet ? cabinet.level : `${overallPct}%`}
              </span>
            </div>
          </div>

          {cabinet ? (
            <>
              <div className="h-[52px] w-px bg-white/12" />
              <div className="flex items-center gap-6">
                {CABINET_TIERS.map((tier) => (
                  <div key={tier} className="flex items-center gap-2.5">
                    <TrophyIcon tier={tier} size={36} glow={tier === "platinum" && cabinet.counts.platinum > 0} />
                    <span
                      className={`tabular text-[26px] font-semibold leading-none ${
                        tier === "platinum" && cabinet.counts.platinum > 0 ? "metal-text" : "text-white"
                      }`}
                    >
                      {cabinet.counts[tier]}
                    </span>
                  </div>
                ))}
              </div>
            </>
          ) : (
            <div className="pr-2">
              <div className="text-[14px] text-white/50">白金与奖杯展柜</div>
              <div className="mt-1 tabular text-[22px] font-medium text-white/90">
                {leading.length} 款进度领先
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Leading Games Cinematic Showcase Strip */}
      <div className="absolute left-[96px] right-[96px] top-[576px]">
        <div className="mb-5 flex items-center justify-between">
          <div className="flex items-center gap-3 text-[20px] font-medium text-white/90">
            <span className="h-[18px] w-[3px] rounded-full bg-gradient-to-b from-white to-[#7ea9ec]" />
            <span>奖杯进度领先</span>
          </div>
          <span className="text-[15px] text-white/48">按 ✕ 进入完整奖杯柜</span>
        </div>

        {leading.length > 0 ? (
          <div className="grid grid-cols-5 gap-5">
            {leading.map((item, cardIdx) => {
              const waveDelay = `${(cardIdx * 1.15).toFixed(2)}s`;
              return (
                <motion.div
                  key={item.id}
                  initial={reduced ? false : { opacity: 0, y: 16, scale: 0.98 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  transition={
                    reduced
                      ? { duration: 0 }
                      : { duration: 0.42, delay: 0.06 + cardIdx * 0.055, ease: [0.2, 0.78, 0.24, 1] }
                  }
                  className={`blur-surface relative h-[242px] overflow-hidden rounded-[22px] border p-5 will-change-transform ${
                    item.platinum ? "sweep sweep-plat border-transparent" : "border-white/10"
                  }`}
                  style={{
                    ["--sweep-delay" as string]: waveDelay,
                    background: item.platinum
                      ? "linear-gradient(150deg, rgba(40,68,122,.56), rgba(11,16,30,.8) 70%)"
                      : "linear-gradient(150deg, rgba(24,30,46,.62), rgba(10,12,20,.78) 70%)",
                    boxShadow: item.platinum
                      ? "0 18px 40px rgba(0,0,0,.48), 0 0 28px rgba(115,186,255,.18)"
                      : "0 14px 34px rgba(0,0,0,.42)",
                  }}
                >
                  {/* Soft full-bleed cover art wash */}
                  <SmartImg
                    srcs={[item.hero, item.cover]}
                    className="absolute inset-0 h-full w-full scale-110 object-cover opacity-28 blur-[12px]"
                    fallback={null}
                  />
                  <div
                    className="absolute inset-0"
                    style={{
                      background:
                        "linear-gradient(180deg, rgba(10,14,24,.32) 0%, rgba(8,11,20,.78) 62%, rgba(6,8,15,.94) 100%)",
                    }}
                  />
                  {item.platinum && (
                    <span
                      className="plat-edge"
                      style={{ borderRadius: 22, ["--edge-delay" as string]: waveDelay }}
                    />
                  )}

                  {/* Card content */}
                  <div className="relative z-10 flex h-full flex-col">
                    <div className="flex items-start justify-between gap-3">
                      <div className="h-[74px] w-[74px] flex-none overflow-hidden rounded-[14px] border border-white/15 bg-white/8 shadow-[0_10px_24px_rgba(0,0,0,.55)]">
                        <SmartImg
                          srcs={[item.cover, item.hero]}
                          className="h-full w-full object-cover"
                          style={{ objectPosition: "50% 20%" }}
                          fallback={
                            <span className="flex h-full w-full items-center justify-center">
                              <TrophyIcon tier={item.platinum ? "platinum" : "gold"} size={40} glow={item.platinum} />
                            </span>
                          }
                        />
                      </div>
                      <div className="flex flex-col items-end gap-1.5 pt-0.5">
                        <div className="relative flex items-center justify-center">
                          {item.platinum && !reduced && (
                            <motion.span
                              className="pointer-events-none absolute -inset-3 rounded-full"
                              animate={{ opacity: [0.35, 0.78, 0.35], scale: [0.92, 1.08, 0.92] }}
                              transition={{
                                duration: 3.4,
                                repeat: Infinity,
                                ease: "easeInOut",
                                delay: cardIdx * 0.45,
                              }}
                              style={{
                                background: "radial-gradient(circle, rgba(115,205,255,.45), transparent 68%)",
                              }}
                            />
                          )}
                          <TrophyIcon
                            tier={item.platinum ? "platinum" : "gold"}
                            size={42}
                            glow={item.platinum}
                          />
                        </div>
                        <span className="inline-flex items-center gap-1 rounded-full bg-white/[.08] px-2.5 py-0.5 text-[12px] text-white/70">
                          <PlatformIcon source={item.source} size={12} />
                          <span className="tabular">{item.unlocked}/{item.total}</span>
                        </span>
                      </div>
                    </div>

                    <div className="mt-auto">
                      <div
                        className={`truncate text-[19px] font-semibold leading-snug ${
                          item.platinum ? "metal-text" : "text-white"
                        }`}
                      >
                        {item.title}
                      </div>
                      <div className="mt-3 flex items-center gap-3">
                        <div className="relative h-[5px] flex-1 overflow-hidden rounded-full bg-white/14">
                          <motion.div
                            className="relative h-full overflow-hidden rounded-full"
                            initial={reduced ? { width: `${item.pct}%` } : { width: "0%" }}
                            animate={{ width: `${item.pct}%` }}
                            transition={
                              reduced
                                ? { duration: 0 }
                                : { duration: 0.72, delay: 0.16 + cardIdx * 0.06, ease: [0.2, 0.8, 0.24, 1] }
                            }
                            style={{
                              background: item.platinum
                                ? "linear-gradient(90deg, #74aef5, #dff2ff, #ffffff)"
                                : "var(--glow)",
                              boxShadow: item.platinum ? "0 0 12px rgba(155,212,255,.78)" : undefined,
                            }}
                          >
                            {item.platinum && !reduced && (
                              <span
                                className="plat-bar-glint"
                                style={{ ["--bar-delay" as string]: `${(cardIdx * 0.65).toFixed(2)}s` }}
                              />
                            )}
                          </motion.div>
                        </div>
                        <span
                          className={`tabular text-[19px] font-semibold leading-none ${
                            item.platinum ? "metal-text" : "text-white/90"
                          }`}
                        >
                          {item.pct}%
                        </span>
                      </div>
                    </div>
                  </div>
                </motion.div>
              );
            })}
          </div>
        ) : (
          <div className="blur-surface flex h-[150px] items-center justify-center rounded-[22px] border border-white/10 bg-white/[.04] text-[18px] text-white/55">
            同步平台账号成就后将在此展示奖杯展柜概览
          </div>
        )}
      </div>
    </motion.div>
  );
}

const LIBRARY_SOURCES: GameSource[] = ["steam", "epic", "xbox", "local"];

export function LibraryPreview({ games }: { games: GameView[] }) {
  const m = useMotion();
  const reduced = m.focus === 0;
  const installedCount = games.filter((g) => g.installed).length;
  const favoriteCount = games.filter((g) => g.favorite).length;
  const platCount = games.filter((g) => g.platinum).length;
  const sourceCounts = LIBRARY_SOURCES.map((source) => ({
    source,
    count: games.filter((g) => g.source === source).length,
  })).filter((entry) => entry.count > 0);

  return (
    <motion.div
      initial={reduced ? false : { opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: reduced ? 0 : 0.3, ease: [0.2, 0.72, 0.25, 1] }}
      className="pointer-events-none absolute bottom-[148px] left-[96px] max-w-[920px]"
    >
      <div className="text-[68px] font-semibold leading-none tracking-tight text-white drop-shadow-[0_10px_28px_rgba(0,0,0,.75)]">
        游戏库
      </div>

      {/* Primary compact frosted glass stat capsules */}
      <div className="mt-6 flex flex-wrap items-center gap-3.5">
        <div
          className="blur-surface flex items-center gap-2.5 rounded-full border border-white/14 px-5 py-2.5 shadow-[0_12px_28px_rgba(0,0,0,.45)]"
          style={{ background: "rgba(10,16,30,.68)" }}
        >
          <span className="tabular text-[26px] font-semibold leading-none text-white">{games.length}</span>
          <span className="text-[16px] text-white/68">全部游戏</span>
        </div>

        <div
          className="blur-surface flex items-center gap-2.5 rounded-full border border-white/14 px-5 py-2.5 shadow-[0_12px_28px_rgba(0,0,0,.45)]"
          style={{ background: "rgba(10,16,30,.68)" }}
        >
          <span className="tabular text-[26px] font-semibold leading-none text-white">{installedCount}</span>
          <span className="text-[16px] text-white/68">已安装</span>
        </div>

        {favoriteCount > 0 && (
          <div
            className="blur-surface flex items-center gap-2.5 rounded-full border border-white/14 px-5 py-2.5 shadow-[0_12px_28px_rgba(0,0,0,.45)]"
            style={{ background: "rgba(10,16,30,.68)" }}
          >
            <span className="tabular text-[26px] font-semibold leading-none text-white">{favoriteCount}</span>
            <span className="text-[16px] text-white/68">收藏</span>
          </div>
        )}

        <div
          className="blur-surface flex items-center gap-2.5 rounded-full border border-[#9fd4ff]/35 px-5 py-2.5 shadow-[0_12px_30px_rgba(0,0,0,.48),0_0_20px_rgba(110,190,255,.16)]"
          style={{ background: "linear-gradient(135deg, rgba(24,42,80,.78), rgba(10,16,30,.72))" }}
        >
          <TrophyIcon tier="platinum" size={26} glow={platCount > 0} dim={platCount === 0} />
          <span className={`tabular text-[26px] font-semibold leading-none ${platCount > 0 ? "metal-text" : "text-white/70"}`}>
            {platCount}
          </span>
        </div>
      </div>

      {/* Subtle platform breakdown chips */}
      {sourceCounts.length > 0 && (
        <div className="mt-4 flex flex-wrap items-center gap-2.5">
          {sourceCounts.map(({ source, count }) => (
            <span
              key={source}
              className="blur-surface inline-flex items-center gap-2 rounded-full border border-white/10 bg-black/45 px-3.5 py-1.5 text-[14.5px] text-white/75"
            >
              <PlatformIcon source={source} size={14} className="text-white/85" />
              <span>{SOURCE_NAME[source]}</span>
              <span className="tabular font-semibold text-white">{count}</span>
            </span>
          ))}
        </div>
      )}
    </motion.div>
  );
}
