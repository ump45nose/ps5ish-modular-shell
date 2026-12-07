import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, Check, ChevronRight, Gamepad2, MonitorX, Power, RefreshCw, SlidersHorizontal } from "lucide-react";
import { SmartImg } from "./SmartImg";
import { Dialog } from "./Dialog";
import { Glyph } from "./Glyph";
import {
  api,
  type GameView as GameDto,
  type SessionView,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { SOURCE_NAME } from "../screens/HomeInfo";
import type { Nav } from "../App";

const LAUNCHER_NAME: Partial<Record<GameDto["source"], string>> = {
  epic: "Epic Games 启动器",
  xbox: "Xbox 应用",
};

export interface GameViewProps {
  session: SessionView;
  game: GameDto | null;
  nav: Nav;
  onRetry: (game: GameDto) => void;
  onDismissFailure: () => void;
}

/** Running-game & launch-transition layer driven by authoritative backend SessionView. */
export function GameView({ session, game, nav, onRetry, onDismissFailure }: GameViewProps) {
  const launcher = game ? LAUNCHER_NAME[game.source] ?? null : null;
  const [step, setStep] = useState(0);
  const [hint, setHint] = useState(true);
  const [focusing, setFocusing] = useState(false);

  useEffect(() => {
    if (session.lifecycle === "launcher_transition") {
      setStep(0);
      const t1 = window.setTimeout(() => setStep(1), 1100);
      const t2 = window.setTimeout(() => setStep(2), 2600);
      return () => {
        window.clearTimeout(t1);
        window.clearTimeout(t2);
      };
    }
    if (session.lifecycle === "running") {
      setHint(true);
      const t = window.setTimeout(() => setHint(false), 4000);
      return () => window.clearTimeout(t);
    }
  }, [session.lifecycle, session.sessionId]);

  const focusGame = async () => {
    if (focusing) return;
    setFocusing(true);
    try {
      const res = await api.sessionFocusGame();
      if (res.data.status === "focused") {
        await api.presentationSetMode("game_foreground").catch(() => {});
      }
    } catch {
      // Normalized error surfaced by bridge toast
    } finally {
      setFocusing(false);
    }
  };

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (session.lifecycle === "running" && a === "confirm" && (session.focusRequired || session.canFocus)) {
        sfx.confirm();
        void focusGame();
      }
    },
    session.lifecycle !== "failed",
  );

  const title = game?.title ?? session.gameId ?? "游戏";
  const heroSrcs = [game?.media.hero, game?.media.cover];
  const coverSrcs = [game?.media.cover, game?.media.hero];

  return (
    <div className="absolute inset-0 z-40 bg-black">
      {session.lifecycle === "running" ? (
        <>
          <SmartImg
            srcs={heroSrcs}
            className="absolute inset-0 h-full w-full object-cover opacity-35 blur-[8px]"
            fallback={<div className="absolute inset-0 bg-[#05070d]" />}
          />
          <div className="absolute inset-0 bg-gradient-to-t from-black/80 via-black/40 to-black/55" />

          <AnimatePresence>
            {hint && !session.focusRequired && (
              <motion.div
                initial={{ opacity: 0, y: -10 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0 }}
                className="blur-surface absolute left-1/2 top-[36px] flex -translate-x-1/2 items-center gap-3 rounded-full bg-black/65 px-5 py-2.5 text-[16px] backdrop-blur"
              >
                <span className="rounded-md border border-white/70 px-1.5 text-[13px] font-semibold">主页</span>
                打开控制中心 · 回到主页或关闭游戏
              </motion.div>
            )}
          </AnimatePresence>

          {!session.focusRequired && (
            <div className="absolute inset-0 flex flex-col items-center justify-center px-12 text-center">
              <SmartImg
                srcs={coverSrcs}
                className="h-[190px] w-[190px] rounded-[26px] object-cover shadow-2xl"
                style={{ objectPosition: "50% 22%" }}
                fallback={
                  <div className="flex h-[190px] w-[190px] items-center justify-center rounded-[26px] border border-white/10 bg-white/[.06] text-white/60">
                    <Gamepad2 size={56} strokeWidth={1.5} />
                  </div>
                }
              />
              <div className="mt-7 text-[30px] font-medium">{title}</div>
              <div className="mt-2 flex items-center gap-2.5 text-[18px] text-emerald-300/90">
                <span className="h-2.5 w-2.5 rounded-full bg-emerald-400" />
                正在运行
              </div>
              {session.canFocus && (
                <button
                  onClick={() => {
                    sfx.confirm();
                    void focusGame();
                  }}
                  disabled={focusing}
                  className="mt-8 flex items-center gap-3 rounded-full bg-white px-8 py-3.5 text-[19px] font-semibold text-[#0b0d12] transition-opacity disabled:opacity-60"
                >
                  <Glyph kind="cross" size={22} />
                  {focusing ? "正在切回游戏…" : "切回游戏画面"}
                </button>
              )}
            </div>
          )}

          <AnimatePresence>
            {session.focusRequired && (
              <motion.div
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                className="blur-surface absolute inset-0 flex items-center justify-center bg-black/55 backdrop-blur-sm"
              >
                <div className="flex w-[660px] items-center gap-6 rounded-[24px] border border-white/10 bg-[#141822]/95 p-8 shadow-2xl">
                  <MonitorX size={52} className="flex-none text-amber-300" />
                  <div className="min-w-0 flex-1">
                    <div className="text-[24px] font-semibold">游戏窗口不在前台</div>
                    <div className="mt-1.5 text-[17px] text-white/60">
                      《{title}》可能被其他程序弹窗遮挡，手柄输入已暂停发送给游戏。
                    </div>
                    <button
                      onClick={() => {
                        sfx.confirm();
                        void focusGame();
                      }}
                      disabled={focusing}
                      className="mt-5 inline-flex items-center gap-2.5 rounded-full bg-white px-6 py-2.5 text-[17px] font-semibold text-[#0b0d12] transition-opacity disabled:opacity-60"
                    >
                      <Glyph kind="cross" size={22} />
                      {focusing ? "正在切回…" : "切回游戏"}
                    </button>
                  </div>
                </div>
              </motion.div>
            )}
          </AnimatePresence>
        </>
      ) : (
        <>
          <motion.div
            className="absolute inset-0"
            initial={{ opacity: 0.55, scale: 1.05 }}
            animate={{ opacity: 0.32, scale: 1 }}
            transition={{ duration: 2 }}
          >
            <SmartImg
              srcs={heroSrcs}
              className="h-full w-full object-cover blur-[6px]"
              fallback={<div className="h-full w-full bg-[#070a12]" />}
            />
          </motion.div>
          <div className="absolute inset-0 flex flex-col items-center justify-center">
            <motion.div
              initial={{ scale: 0.65, opacity: 0 }}
              animate={{ scale: 1, opacity: 1 }}
              transition={{ duration: 0.55, ease: [0.2, 0.7, 0.2, 1] }}
            >
              <SmartImg
                srcs={coverSrcs}
                className="h-[220px] w-[220px] rounded-[30px] object-cover shadow-2xl"
                style={{ objectPosition: "50% 22%" }}
                fallback={
                  <div className="flex h-[220px] w-[220px] items-center justify-center rounded-[30px] border border-white/15 bg-white/[.08] px-4 text-center text-[22px] font-semibold text-white/85 shadow-2xl">
                    {title}
                  </div>
                }
              />
            </motion.div>
            <div className="mt-10 text-[30px] font-medium">{title}</div>

            {session.lifecycle === "launching" && (
              <div className="mt-5 flex items-center gap-3 text-[19px] text-white/65">
                <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />
                正在启动{game ? ` · ${SOURCE_NAME[game.source]}` : ""}
              </div>
            )}

            {session.lifecycle === "launcher_transition" && (
              <div className="mt-8 w-[520px] space-y-3">
                {[`启动 ${launcher ?? "游戏启动器"}`, "等待启动器就绪", "启动游戏"].map((label, idx) => (
                  <div
                    key={label}
                    className="flex items-center gap-4 rounded-[14px] px-5 py-3.5 text-[18px]"
                    style={{
                      background: idx === step ? "rgba(255,255,255,.12)" : "rgba(255,255,255,.04)",
                      color: idx <= step ? "#fff" : "rgba(255,255,255,.4)",
                    }}
                  >
                    {idx < step ? (
                      <Check size={20} className="text-emerald-300" />
                    ) : idx === step ? (
                      <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />
                    ) : (
                      <span className="h-4 w-4 rounded-full border-2 border-white/20" />
                    )}
                    {label}
                  </div>
                ))}
                <div className="pt-2 text-center text-[15px] text-white/45">
                  启动器窗口会被暂时遮挡，游戏开始后自动隐藏
                </div>
              </div>
            )}
          </div>
        </>
      )}

      <AnimatePresence>
        {session.lifecycle === "failed" && (
          <Dialog
            key="failed"
            icon={<AlertTriangle size={38} className="text-amber-200" />}
            title={`《${title}》没能启动`}
            body={
              <>
                {session.error?.message || `${game ? SOURCE_NAME[game.source] : "平台"} 没有回应，请确认客户端已打开并登录后重试。`}
                <br />
                你可以再试一次，或在游戏配置中检查启动参数与显示设置。
              </>
            }
            buttons={[
              ...(game
                ? [
                    {
                      label: "再试一次",
                      tone: "primary" as const,
                      icon: <RefreshCw size={21} />,
                      run: () => onRetry(game),
                    },
                    {
                      label: "游戏配置",
                      icon: <SlidersHorizontal size={21} />,
                      run: () => {
                        onDismissFailure();
                        nav.go("game_config", { gameId: game.id });
                      },
                    },
                  ]
                : []),
              {
                label: "返回",
                run: () => {
                  onDismissFailure();
                  nav.go("home");
                },
              },
            ]}
            onCancel={() => {
              onDismissFailure();
              nav.go("home");
            }}
          />
        )}
      </AnimatePresence>
    </div>
  );
}

export interface GameSwapDialogProps {
  currentGame: GameDto | null;
  targetGame: GameDto;
  onFocusCurrent: () => void;
  onCloseAndLaunch: () => void;
  onCancel: () => void;
}

/** Three-way confirmation when launching another game while one is already running (Opus 5.5 dual-cover + 2s danger delay). */
export function GameSwapDialog({
  currentGame,
  targetGame,
  onFocusCurrent,
  onCloseAndLaunch,
  onCancel,
}: GameSwapDialogProps) {
  const curName = currentGame?.title ?? "当前游戏";
  return (
    <Dialog
      key="swap"
      wide
      art={
        <div className="flex items-center justify-center gap-6">
          <SmartImg
            srcs={[currentGame?.media.cover, currentGame?.media.hero]}
            alt={curName}
            className="h-[152px] w-[102px] rounded-[12px] object-cover shadow-2xl"
            style={{ filter: "grayscale(.55) brightness(.6)" }}
            fallback={
              <div className="flex h-[152px] w-[102px] items-end rounded-[12px] bg-white/10 p-2 text-[13px] opacity-60">
                {curName}
              </div>
            }
          />
          <ChevronRight size={34} className="text-[color:var(--faint)]" />
          <SmartImg
            srcs={[targetGame.media.cover, targetGame.media.hero]}
            alt={targetGame.title}
            className="h-[152px] w-[102px] rounded-[12px] object-cover shadow-2xl"
            fallback={
              <div className="flex h-[152px] w-[102px] items-end rounded-[12px] bg-white/12 p-2 text-[13px]">
                {targetGame.title}
              </div>
            }
          />
        </div>
      }
      title={`先关闭《${curName}》吗？`}
      body="一次只能运行一款游戏。关闭前建议先在游戏里存档，没存的进度会丢失。"
      buttons={[
        { label: `回到《${curName}》`, tone: "primary", run: onFocusCurrent },
        {
          label: "关闭并开始",
          tone: "danger",
          delay: 2000,
          icon: <Power size={21} />,
          run: onCloseAndLaunch,
        },
        { label: "取消", run: onCancel },
      ]}
      onCancel={onCancel}
    />
  );
}
