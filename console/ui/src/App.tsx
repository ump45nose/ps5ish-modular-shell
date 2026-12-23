import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Gamepad2 } from "lucide-react";
import { Stage } from "./components/Stage";
import { Toasts } from "./components/Toasts";
import { GameSwapDialog, GameView } from "./components/GameView";
import { ControlCenter } from "./components/ControlCenter";
import { PowerMenu, PowerOverlay } from "./components/Power";
import { PlatinumCelebration } from "./components/PlatinumCelebration";
import { Ps5BootTransition } from "./components/BootParticles";
import { PerfOverlay } from "./components/PerfOverlay";
import { Boot } from "./screens/Boot";
import { Setup } from "./screens/Setup";
import { Home } from "./screens/Home";
import { Media } from "./screens/Media";
import { Library } from "./screens/Library";
import { AddLocal } from "./screens/AddLocal";
import { Trophies } from "./screens/Trophies";
import { Cabinet } from "./screens/Cabinet";
import { Archive } from "./screens/Archive";
import { Notifications } from "./screens/Notifications";
import { Downloads } from "./screens/Downloads";
import { Settings } from "./screens/Settings";
import { GameConfig } from "./screens/GameConfig";
import { Captures } from "./screens/Captures";
import {
  api,
  getPreviewParams,
  getSnapshot,
  onInputReset,
  onNavigationRequested,
  onSyncProgress,
  onTrophiesUnlocked,
  retryBridgeInit,
  useAppSnapshot,
  useBridgeInitState,
  useBridgeReady,
  useMediaLaunchState,
  useWindowKind,
  type GameView as GameDto,
  type NavigationTarget,
  type PowerKind,
  type SessionLifecycle,
  type SyncStatusView,
} from "./lib/bridge";
import { bgm } from "./lib/bgm";
import { useActions } from "./lib/input";
import { sfx } from "./lib/sound";
import { useNightActive, useSettings } from "./lib/settings";
import { celebrate, toast, useCelebration } from "./lib/toast";

export type Screen =
  | "setup"
  | "home"
  | "media"
  | "library"
  | "addlocal"
  | "trophies"
  | "cabinet"
  | "archive"
  | "downloads"
  | "notifications"
  | "settings"
  | "captures"
  | "game_config";

export interface NavOpts {
  gameId?: string;
  from?: "home" | "library";
  search?: boolean;
  focus?: number;
  cat?: string;
}

export interface Nav {
  go: (screen: Screen, opts?: NavOpts) => void;
  back: () => void;
  launch: (game: GameDto) => void;
  quick: () => void;
}

interface HistoryEntry {
  screen: Screen;
  opts: NavOpts;
}

function usePlatinumCelebrationListener() {
  useEffect(() => {
    return onTrophiesUnlocked((ev) => {
      if (!ev.platinum) return;
      const snap = getSnapshot();
      const isPreview = ev.apiNames.length === 0;
      if (!isPreview && !snap.settings.platinumCelebrate) return;
      const found = snap.games.find((g) => g.id === ev.gameId);
      const fallbackGame: GameDto | null =
        !found && ev.title
          ? {
              id: ev.gameId,
              source: ev.platform === "epic" || ev.platform === "xbox" ? ev.platform : "steam",
              title: ev.title,
              genres: [],
              installed: false,
              canStart: false,
              canInstall: false,
              favorite: false,
              playtimeSeconds: 0,
              lastPlayedAt: null,
              sizeBytes: null,
              platinum: true,
              trophyProgress: ev.totalTrophies
                ? { unlocked: ev.totalTrophies, total: ev.totalTrophies }
                : null,
              media: {
                cover: ev.cover ?? null,
                hero: ev.cover ?? null,
                logo: null,
                trailer: null,
                theme: null,
                wallpapers: [],
              },
            }
          : null;
      const game = found ?? fallbackGame;
      if (!game) return;
      celebrate.show({
        game,
        date: ev.platinumAt || (isPreview ? "白金重温" : "刚刚"),
        replay: isPreview,
        totalTrophies: ev.totalTrophies ?? game.trophyProgress?.total,
        tierCounts: ev.tierCounts,
      });
    });
  }, []);
}

function NightFilter({ active }: { active: boolean }) {
  return (
    <>
      <div
        className="pointer-events-none absolute inset-0 z-[90]"
        style={{
          background: "rgba(40,20,0,.28)",
          mixBlendMode: "multiply",
          opacity: active ? 1 : 0,
          transition: "opacity 800ms ease",
        }}
      />
      <div
        className="pointer-events-none absolute inset-0 z-[90] bg-black"
        style={{ opacity: active ? 0.16 : 0, transition: "opacity 800ms ease" }}
      />
    </>
  );
}

interface SwapConflict {
  sessionId: string;
  currentGameId: string;
  targetGame: GameDto;
}

function MainWindowShell() {
  const snapshot = useAppSnapshot();
  const ready = useBridgeReady();
  const initState = useBridgeInitState();
  const mediaLaunch = useMediaLaunchState();
  const previewParams = useMemo(() => getPreviewParams(), []);
  const { s } = useSettings();

  // Boot stays mounted as a seamless top overlay until ready + intro completes/skips.
  const [bootVisible, setBootVisible] = useState(() => !previewParams.skipBoot);
  const [bootRevealing, setBootRevealing] = useState(() => previewParams.skipBoot);
  const [ps5TransitionActive, setPs5TransitionActive] = useState(false);
  const [route, setRoute] = useState<HistoryEntry>({ screen: "home", opts: {} });
  const initialRouteSyncedRef = useRef(false);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [sel, setSel] = useState(0);
  const [mediaSel, setMediaSel] = useState(0);
  const [homeGameId, setHomeGameId] = useState<string | null>(null);
  const [powerOpen, setPowerOpen] = useState(false);
  const [powerMode, setPowerMode] = useState<PowerKind | null>(null);
  const [swap, setSwap] = useState<SwapConflict | null>(null);
  const [pendingSwapGame, setPendingSwapGame] = useState<GameDto | null>(null);
  const [dismissedFailedId, setDismissedFailedId] = useState<string | null>(null);
  const [padDisconnected, setPadDisconnected] = useState(false);
  const hadConnectedPadRef = useRef(false);
  const celebration = useCelebration();
  const night = useNightActive();
  const prevSyncRef = useRef<{ accountRunning: boolean; mediaRunning: boolean }>({
    accountRunning: false,
    mediaRunning: false,
  });

  // As soon as initial snapshot arrives, choose Setup vs Home underneath Boot so reveal has zero black frame.
  useEffect(() => {
    if (!ready || initialRouteSyncedRef.current) return;
    initialRouteSyncedRef.current = true;
    setSel(0);
    setHistory([]);
    if (previewParams.screen === "media") {
      setRoute({ screen: "media", opts: {} });
    } else if (previewParams.screen === "settings") {
      setRoute({ screen: "settings", opts: { cat: "plugins" } });
    } else {
      setRoute({ screen: snapshot.settings.setupComplete ? "home" : "setup", opts: {} });
    }
  }, [ready, snapshot.settings.setupComplete, previewParams.screen]);

  const screen = route.screen;
  const opts = route.opts;

  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const sessionGame = session.gameId ? gamesById.get(session.gameId) ?? null : null;

  // Detect controller disconnect transition after at least one controller was connected.
  const connectedPadCount = useMemo(
    () => snapshot.controllers.filter((c) => c.connected).length,
    [snapshot.controllers],
  );
  useEffect(() => {
    if (connectedPadCount > 0) {
      hadConnectedPadRef.current = true;
      setPadDisconnected(false);
    } else if (hadConnectedPadRef.current) {
      setPadDisconnected(true);
    }
  }, [connectedPadCount]);

  // Global sync status monitoring & completion summary toasts.
  useEffect(() => {
    if (!ready) return;
    const handleSyncUpdate = (status: SyncStatusView) => {
      const prev = prevSyncRef.current;
      if (prev.accountRunning && !status.account.running) {
        if (status.account.lastError) {
          toast.push({
            kind: "error",
            title:
              status.account.succeeded > 0
                ? `账号同步完成：成功 ${status.account.succeeded} 项，失败 ${status.account.failed} 项`
                : "账号同步失败",
            body: status.account.lastError,
          });
        } else {
          toast.push({
            kind: "info",
            title: "账号同步完成",
            body:
              status.account.total > 0
                ? `成功 ${status.account.succeeded} 项，失败 ${status.account.failed} 项`
                : status.account.phase ?? "云端游戏库与奖杯已更新",
          });
        }
      }
      if (prev.mediaRunning && !status.media.running) {
        if (status.media.failed > 0 && status.media.succeeded === 0 && status.media.lastError) {
          toast.push({
            kind: "error",
            title: "媒体同步失败",
            body: status.media.lastError,
          });
        } else {
          toast.push({
            kind: "info",
            title: `媒体同步完成：成功 ${status.media.succeeded} 项，失败 ${status.media.failed} 项`,
            body: status.media.lastError ?? undefined,
          });
        }
      }
      prevSyncRef.current = {
        accountRunning: status.account.running,
        mediaRunning: status.media.running,
      };
    };

    void api
      .syncGetStatus({ silent: true })
      .then((res) => {
        prevSyncRef.current = {
          accountRunning: res.data.account.running,
          mediaRunning: res.data.media.running,
        };
      })
      .catch(() => {});

    return onSyncProgress(handleSyncUpdate);
  }, [ready]);

  // Shared BGM controller config sync.
  useEffect(() => {
    bgm.setConfig({ enabled: s.sound, volume: s.volume, night });
  }, [s.sound, s.volume, night]);

  const mediaAudioSuspended =
    mediaLaunch.phase === "launching" ||
    mediaLaunch.phase === "running" ||
    mediaLaunch.phase === "unresponsive";

  // Keep game BGM playing across Home, Media, Trophies, Archive, and GameConfig — NEVER while Boot is active!
  const bgmGame = useMemo(() => {
    if (!ready || bootVisible || sessionActive) return null;
    if (screen === "home") {
      const id = homeGameId ?? opts.gameId ?? null;
      return id ? gamesById.get(id) ?? null : null;
    }
    if (screen === "media" || screen === "trophies" || screen === "archive" || screen === "game_config") {
      const id = opts.gameId ?? homeGameId ?? snapshot.games[0]?.id ?? null;
      return id ? gamesById.get(id) ?? null : null;
    }
    return null;
  }, [ready, bootVisible, sessionActive, screen, homeGameId, opts.gameId, gamesById, snapshot.games]);

  useEffect(() => {
    if (screen !== "home") {
      bgm.setTrailerDucked(false);
    }
    if (mediaAudioSuspended) {
      bgm.suspend();
      return;
    }
    if (!bgmGame) {
      bgm.stop();
      return;
    }
    const alreadyPlayingSame = bgm.getSnapshot().gameId === bgmGame.id;
    if (alreadyPlayingSame || screen !== "home") {
      bgm.setGame(bgmGame);
      return;
    }
    const timer = window.setTimeout(() => {
      bgm.setGame(bgmGame);
    }, 220);
    return () => window.clearTimeout(timer);
  }, [bgmGame, screen, mediaAudioSuspended, mediaLaunch.phase]);

  const resumeMediaBgm = useCallback(() => {
    if (screen !== "home") {
      bgm.setTrailerDucked(false);
    }
    if (!mediaAudioSuspended && bgmGame) {
      bgm.setGame(bgmGame);
    }
  }, [screen, mediaAudioSuspended, bgmGame]);

  const prevSessionRef = useRef<{ sessionId: string | null; lifecycle: SessionLifecycle }>({
    sessionId: session.sessionId,
    lifecycle: session.lifecycle,
  });
  const autoForegroundSessionRef = useRef<string | null>(null);

  const isFailedDismissed =
    session.lifecycle === "failed" &&
    dismissedFailedId !== null &&
    dismissedFailedId === (session.sessionId ?? session.gameId ?? "failed");

  const showGameView =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    (session.lifecycle === "failed" && !isFailedDismissed) ||
    (session.lifecycle === "running" &&
      (snapshot.presentationMode === "game_foreground" || session.focusRequired));

  // Clear local power curtain / modals on resume or input reset.
  useEffect(() => {
    return onInputReset(() => {
      setPowerMode(null);
      setPowerOpen(false);
      setPendingSwapGame(null);
    });
  }, []);

  // Automatically switch to game_foreground once when a launching session first enters running.
  useEffect(() => {
    const prev = prevSessionRef.current;
    const sid = session.sessionId;
    const fromLaunch =
      prev.sessionId === sid &&
      (prev.lifecycle === "launching" || prev.lifecycle === "launcher_transition");

    if (
      sid &&
      session.lifecycle === "running" &&
      !session.focusRequired &&
      fromLaunch &&
      autoForegroundSessionRef.current !== sid
    ) {
      autoForegroundSessionRef.current = sid;
      void api.presentationSetMode("game_foreground").catch(() => {});
    }

    if (!sid) {
      autoForegroundSessionRef.current = null;
    }
    prevSessionRef.current = { sessionId: sid, lifecycle: session.lifecycle };
  }, [session.sessionId, session.lifecycle, session.focusRequired]);

  useEffect(() => {
    if (session.lifecycle !== "failed") {
      setDismissedFailedId(null);
    }
  }, [session.lifecycle, session.sessionId]);

  const go = useCallback((next: Screen, nextOpts: NavOpts = {}) => {
    setPowerOpen(false);
    setSwap(null);
    setPendingSwapGame(null);
    setRoute((prev) => {
      const sameTarget =
        prev.screen === next &&
        prev.opts.gameId === nextOpts.gameId &&
        prev.opts.cat === nextOpts.cat;
      if (!sameTarget && prev.screen !== "setup") {
        setHistory((h) => [...h.slice(-12), prev]);
      }
      return { screen: next, opts: nextOpts };
    });
  }, []);

  const back = useCallback(() => {
    setPendingSwapGame(null);
    setHistory((h) => {
      const prev = h[h.length - 1];
      if (!prev || prev.screen === "setup") {
        setRoute({ screen: "home", opts: {} });
        return [];
      }
      setRoute(prev);
      return h.slice(0, -1);
    });
  }, []);

  const launchGame = useCallback(async (game: GameDto) => {
    setPowerOpen(false);
    setPendingSwapGame(null);
    setDismissedFailedId(null);
    try {
      const res = await api.sessionLaunchGame(game.id);
      const data = res.data;
      if (data.status === "already_running") {
        await api.sessionFocusGame();
        await api.presentationSetMode("game_foreground").catch(() => {});
        return;
      }
      if (data.status === "running_conflict") {
        setSwap({
          sessionId: data.sessionId,
          currentGameId: data.gameId,
          targetGame: game,
        });
        return;
      }
      if (data.status === "installation_opened") {
        toast.push({
          kind: "info",
          title: "已打开安装页面",
          body: `${game.title} 尚未安装，请在对应平台完成安装`,
        });
      }
    } catch {
      // Normalized error surfaced by bridge toast
    }
  }, []);

  useEffect(() => {
    if (!pendingSwapGame || session.lifecycle !== "idle") return;
    const target = pendingSwapGame;
    setPendingSwapGame(null);
    void launchGame(target);
  }, [pendingSwapGame, session.lifecycle, launchGame]);

  const openQuick = useCallback(() => {
    sfx.open();
    void api.presentationSetMode("overlay_interactive").catch(() => {});
  }, []);

  const nav: Nav = useMemo(
    () => ({
      go,
      back,
      launch: (game) => void launchGame(game),
      quick: openQuick,
    }),
    [go, back, launchGame, openQuick],
  );

  useEffect(() => {
    return onNavigationRequested((target: NavigationTarget) => {
      go(target.screen, { gameId: target.gameId });
    });
  }, [go]);

  // Global shortcuts in main window: Home -> overlay ControlCenter, P -> PowerMenu.
  // Must return false for unhandled actions so child screens always receive input even when
  // bootVisible transitions false->true/false (parent effects run after child effects).
  useActions(
    (a) => {
      if (bootVisible) return;
      if (screen === "setup" && !showGameView) return false;
      if (a === "quick") {
        openQuick();
        return;
      }
      if (a === "power") {
        sfx.open();
        setPendingSwapGame(null);
        setPowerOpen(true);
        return;
      }
      return false;
    },
    !bootVisible && !powerOpen && !swap && !powerMode,
  );

  const bootRevealStart = useCallback(() => {
    setBootRevealing(true);
    if (s.particles && s.motion !== "reduced") {
      setPs5TransitionActive(true);
    }
  }, [s.particles, s.motion]);

  const bootDone = useCallback(() => {
    setBootRevealing(true);
    setBootVisible(false);
  }, []);

  const dismissFailure = () => {
    setDismissedFailedId(session.sessionId ?? session.gameId ?? "failed");
    if (session.sessionId && session.canClose) {
      void api.sessionCloseGame(session.sessionId, false).catch(() => {});
    }
    void api.presentationSetMode("lobby").catch(() => {});
  };

  const handleSwapFocusCurrent = async () => {
    setSwap(null);
    setPendingSwapGame(null);
    try {
      await api.sessionFocusGame();
      await api.presentationSetMode("game_foreground").catch(() => {});
    } catch {
      // Error surfaced by bridge
    }
  };

  const handleSwapCloseAndLaunch = async () => {
    if (!swap) return;
    const { sessionId, targetGame } = swap;
    setSwap(null);
    if (session.lifecycle === "idle") {
      void launchGame(targetGame);
      return;
    }
    setPendingSwapGame(targetGame);
    toast.push({
      kind: "info",
      title: "正在关闭当前游戏…",
      body: `关闭后将自动启动《${targetGame.title}》`,
    });
    try {
      await api.sessionCloseGame(sessionId, false);
    } catch {
      setPendingSwapGame(null);
    }
  };

  const cameFromLibrary =
    screen === "home" &&
    (opts.from === "library" || history[history.length - 1]?.screen === "library");

  return (
    <Stage>
      {ready && (
        <>
          <AnimatePresence mode="wait">
            {!showGameView && (
              <motion.div
                key={screen + (opts.gameId ? `:${opts.gameId}` : "")}
                className="absolute inset-0"
                initial={bootVisible ? false : { opacity: 0, scale: screen === "home" ? 1.012 : 0.99 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: s.motion === "reduced" ? 0 : 0.2, ease: "easeOut" }}
              >
                {screen === "setup" && <Setup nav={nav} bootActive={bootVisible} />}
                {screen === "home" && (
                  <Home
                    nav={nav}
                    sel={sel}
                    setSel={setSel}
                    previewGameId={opts.gameId}
                    onBackToLibrary={cameFromLibrary ? back : undefined}
                    onActiveGameChange={setHomeGameId}
                    bootActive={bootVisible}
                    bootRevealed={!bootVisible || bootRevealing}
                    onPower={() => {
                      sfx.open();
                      setPowerOpen(true);
                    }}
                  />
                )}
                {screen === "media" && (
                  <Media
                    nav={nav}
                    sel={mediaSel}
                    setSel={setMediaSel}
                    bootActive={bootVisible}
                    onResumeBgm={resumeMediaBgm}
                    onPower={() => {
                      sfx.open();
                      setPowerOpen(true);
                    }}
                  />
                )}
                {screen === "library" && <Library nav={nav} initial={opts} />}
                {screen === "addlocal" && <AddLocal nav={nav} />}
                {screen === "trophies" && <Trophies gameId={opts.gameId} nav={nav} />}
                {screen === "cabinet" && <Cabinet nav={nav} />}
                {screen === "archive" && <Archive gameId={opts.gameId} nav={nav} />}
                {screen === "notifications" && <Notifications nav={nav} />}
                {screen === "downloads" && <Downloads nav={nav} />}
                {screen === "settings" && <Settings nav={nav} initialCat={opts.cat} />}
                {screen === "captures" && <Captures nav={nav} initialGameId={opts.gameId} />}
                {screen === "game_config" && <GameConfig gameId={opts.gameId} nav={nav} />}
              </motion.div>
            )}
          </AnimatePresence>

          <AnimatePresence>
            {showGameView && (
              <motion.div
                key="game-view"
                className="absolute inset-0 z-40"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.35 }}
              >
                <GameView
                  session={session}
                  game={sessionGame}
                  nav={nav}
                  onRetry={(g) => void launchGame(g)}
                  onDismissFailure={dismissFailure}
                />
              </motion.div>
            )}
          </AnimatePresence>

          <AnimatePresence>
            {swap && (
              <GameSwapDialog
                key="swap-dialog"
                currentGame={gamesById.get(swap.currentGameId) ?? sessionGame}
                targetGame={swap.targetGame}
                onFocusCurrent={() => void handleSwapFocusCurrent()}
                onCloseAndLaunch={() => void handleSwapCloseAndLaunch()}
                onCancel={() => {
                  setSwap(null);
                  setPendingSwapGame(null);
                }}
              />
            )}
          </AnimatePresence>

          {powerOpen && (
            <PowerMenu
              onClose={() => setPowerOpen(false)}
              onPowerModeChange={(mode) => setPowerMode(mode)}
            />
          )}

          {/* Non-intrusive controller-disconnected pill */}
          <AnimatePresence>
            {padDisconnected && !bootVisible && (
              <motion.div
                key="pad-disconnected-pill"
                initial={{ opacity: 0, y: -12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -12 }}
                className="blur-surface pointer-events-none absolute right-[104px] top-[124px] z-[58] flex h-[60px] items-center gap-3.5 rounded-full border border-white/12 px-5 text-[18px] shadow-2xl"
                style={{ background: "rgba(18,20,28,.88)" }}
              >
                <span className="flex h-[36px] w-[36px] items-center justify-center rounded-full bg-white/12">
                  <Gamepad2 size={20} />
                </span>
                <span className="font-medium text-white">手柄已断开</span>
                <span className="text-[16px] text-[color:var(--dim)]">重新连接即可继续，现在可以用键盘</span>
              </motion.div>
            )}
          </AnimatePresence>
        </>
      )}

      {/* Direct PS5 Boot-to-Main-Interface Volumetric Spotlight & Golden Bokeh Particle Wave */}
      {ps5TransitionActive && (
        <Ps5BootTransition
          reduced={s.motion === "reduced"}
          onDone={() => setPs5TransitionActive(false)}
        />
      )}

      {/* Seamless Boot & Init Overlay (mounts immediately, reveals pre-mounted Home/Setup with zero black frame) */}
      {bootVisible && (
        <Boot
          initState={initState}
          onRetryInit={() => void retryBridgeInit()}
          onRevealStart={bootRevealStart}
          onDone={bootDone}
        />
      )}

      <AnimatePresence>
        {celebration && <PlatinumCelebration key="main-plat-cel" c={celebration} />}
      </AnimatePresence>
      <Toasts />
      <AnimatePresence>{powerMode && <PowerOverlay key="main-pwr" mode={powerMode} />}</AnimatePresence>
      <NightFilter active={night && snapshot.presentationMode !== "overlay_interactive"} />
    </Stage>
  );
}

function OverlayWindowShell() {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const celebration = useCelebration();
  const night = useNightActive();
  const interactive = snapshot.presentationMode === "overlay_interactive";
  const [powerOpen, setPowerOpen] = useState(false);
  const [powerMode, setPowerMode] = useState<PowerKind | null>(null);

  usePlatinumCelebrationListener();

  const sessionActive =
    snapshot.session.lifecycle === "launching" ||
    snapshot.session.lifecycle === "launcher_transition" ||
    snapshot.session.lifecycle === "running";

  useEffect(() => {
    if (!interactive) setPowerOpen(false);
  }, [interactive]);

  useEffect(() => {
    return onInputReset(() => {
      setPowerOpen(false);
      setPowerMode(null);
    });
  }, []);

  const closeOverlay = useCallback(
    (skipModeReset?: boolean) => {
      setPowerOpen(false);
      if (skipModeReset) return;
      const targetMode = sessionActive ? "game_foreground" : "lobby";
      void api.presentationSetMode(targetMode).catch(() => {});
    },
    [sessionActive],
  );

  return (
    <Stage transparent>
      <AnimatePresence>
        {interactive && (
          <ControlCenter
            key="overlay-cc"
            onClose={closeOverlay}
            onPower={() => setPowerOpen(true)}
            disabled={powerOpen || Boolean(celebration)}
          />
        )}
      </AnimatePresence>

      {interactive && powerOpen && (
        <PowerMenu
          onClose={() => setPowerOpen(false)}
          onPowerModeChange={(mode) => {
            if (mode) setPowerOpen(false);
            setPowerMode(mode);
          }}
        />
      )}

      <PerfOverlay level={s.perfOverlay} sessionActive={sessionActive} />
      <AnimatePresence>
        {celebration && <PlatinumCelebration key="overlay-plat-cel" c={celebration} />}
      </AnimatePresence>
      <Toasts />
      <AnimatePresence>{powerMode && <PowerOverlay key="overlay-pwr" mode={powerMode} />}</AnimatePresence>
      <NightFilter active={night && (snapshot.presentationMode !== "lobby" || interactive)} />
    </Stage>
  );
}

export default function App() {
  const windowKind = useWindowKind();

  useEffect(() => {
    document.documentElement.classList.toggle("overlay-window", windowKind === "overlay");
  }, [windowKind]);

  return windowKind === "overlay" ? <OverlayWindowShell /> : <MainWindowShell />;
}
