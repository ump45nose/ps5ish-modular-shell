import type { CSSProperties, ReactNode } from "react";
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
import { TrophyIcon } from "../components/TrophyIcon";
import { PlatformIcon } from "../components/PlatformIcon";
import { Eq } from "../components/Eq";
import { Spec } from "../components/Spec";
import { NoteStrip } from "../components/NoteStrip";
import type { GameSource, GameView } from "../lib/bridge";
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
        <AnimatePresence>
          {focused && (
            <motion.span
              key="action-ring"
              layoutId="home-action-ring"
              className="focus-ring"
              initial={{ opacity: 0, scale: reduced ? 1 : 0.94 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: reduced ? 1 : 0.96 }}
              transition={ringSpring}
              style={{ borderRadius: 999 }}
            />
          )}
        </AnimatePresence>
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
            {plat && (
              <span
                className="relative ml-2 flex h-[48px] items-center gap-2.5 overflow-hidden rounded-full px-5"
                style={{ background: "linear-gradient(120deg, rgba(150,185,240,.22), rgba(255,255,255,.08))" }}
              >
                <span className="plat-edge" />
                <TrophyIcon tier="platinum" size={26} glow />
                <span className="metal-text text-[18px] font-semibold">白金达成</span>
              </span>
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
            <span className="inline-flex items-center gap-2">
              <span>{game.installed ? "已安装" : "未安装"} ·</span>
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
                  <AnimatePresence>
                    {props.focusedAction === "trophies" && (
                      <motion.span
                        key="action-ring"
                        layoutId="home-action-ring"
                        className={`focus-ring ${plat ? "platinum" : ""}`}
                        initial={{ opacity: 0, scale: reduced ? 1 : 0.96 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: reduced ? 1 : 0.97 }}
                        transition={ringSpring}
                        style={{ borderRadius: 28 }}
                      />
                    )}
                  </AnimatePresence>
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

export function CabinetPreview({ games }: { games: GameView[] }) {
  const platGames = games.filter((g) => g.platinum);
  const totalUnlocked = games.reduce((sum, g) => sum + (g.trophyProgress?.unlocked ?? 0), 0);
  const totalPossible = games.reduce((sum, g) => sum + (g.trophyProgress?.total ?? 0), 0);
  const withTrophies = games
    .filter((g) => g.trophyProgress && g.trophyProgress.total > 0)
    .sort((a, b) => trophyPct(b) - trophyPct(a))
    .slice(0, 6);

  return (
    <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.28 }}>
      <div className="absolute left-[96px] top-[480px] flex items-end gap-12">
        <div>
          <div className="text-[20px] text-white/60">奖杯柜</div>
          <div className="mt-1 flex items-end gap-4">
            <span className="metal-text tabular text-[92px] font-semibold leading-none">{platGames.length}</span>
            <span className="pb-3 text-[22px] text-white/70">白金达成</span>
          </div>
        </div>
        <div className="flex gap-10 pb-4">
          <div className="flex items-center gap-3">
            <TrophyIcon tier="gold" size={44} />
            <div>
              <div className="tabular text-[32px] font-semibold leading-none">{totalUnlocked}</div>
              <div className="mt-1 text-[14px] text-white/55">已解锁奖杯</div>
            </div>
          </div>
          <div className="flex items-center gap-3">
            <TrophyIcon tier="silver" size={44} />
            <div>
              <div className="tabular text-[32px] font-semibold leading-none">{totalPossible}</div>
              <div className="mt-1 text-[14px] text-white/55">总计奖杯</div>
            </div>
          </div>
        </div>
      </div>

      <div className="absolute left-[96px] top-[700px]">
        <div className="mb-4 text-[20px] font-medium">奖杯进度领先</div>
        <div className="flex gap-5">
          {withTrophies.map((g) => (
            <div
              key={g.id}
              className="blur-surface relative flex w-[270px] items-center gap-4 rounded-[18px] p-4"
              style={{
                background: g.platinum
                  ? "linear-gradient(120deg, rgba(150,185,240,.22), rgba(255,255,255,.06))"
                  : "rgba(10,12,18,.45)",
              }}
            >
              {g.platinum && <span className="plat-edge" style={{ borderRadius: 18 }} />}
              <SmartImg
                srcs={[g.media.cover]}
                className="h-[64px] w-[64px] flex-none rounded-[12px] object-cover"
                fallback={
                  <span className="flex h-[64px] w-[64px] flex-none items-center justify-center rounded-[12px] bg-white/10">
                    <TrophyIcon tier={g.platinum ? "platinum" : "gold"} size={36} glow={g.platinum} />
                  </span>
                }
              />
              <div className="min-w-0">
                <div className={`truncate text-[17px] font-medium ${g.platinum ? "metal-text" : ""}`}>{g.title}</div>
                <div className="mt-1 tabular text-[14px] text-white/60">
                  {trophyPct(g)}% · {g.trophyProgress?.unlocked}/{g.trophyProgress?.total}
                </div>
              </div>
            </div>
          ))}
          {withTrophies.length === 0 && (
            <div className="text-[17px] text-white/50">同步 Steam 成就后将在此展示奖杯展柜</div>
          )}
        </div>
      </div>
    </motion.div>
  );
}

export function LibraryPreview({ games }: { games: GameView[] }) {
  return (
    <motion.div
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.28 }}
      className="absolute left-[96px] top-[520px]"
    >
      <div className="text-[64px] font-semibold leading-none">游戏库</div>
      <div className="mt-4 text-[20px] text-white/65">
        {games.length} 款游戏 · 已安装 {games.filter((g) => g.installed).length} · 收藏{" "}
        {games.filter((g) => g.favorite).length} · 白金 {games.filter((g) => g.platinum).length}
      </div>
      <div className="mt-8 flex gap-3">
        {games.slice(0, 9).map((g) => (
          <div key={g.id} className="h-[150px] w-[100px] overflow-hidden rounded-[8px] shadow-xl">
            <SmartImg
              srcs={[g.media.cover]}
              alt={g.title}
              className="h-full w-full scale-[1.03] object-cover object-[50%_18%]"
              fallback={
                <div
                  className="flex h-full w-full items-end p-2 text-[12px] font-semibold leading-tight"
                  style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}
                >
                  {g.title}
                </div>
              }
            />
          </div>
        ))}
      </div>
    </motion.div>
  );
}
