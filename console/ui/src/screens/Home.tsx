import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { AnimatePresence, motion, type Transition } from "motion/react";
import { Bell, FolderPlus, LayoutGrid, Play, RefreshCw } from "lucide-react";
import { Backdrop, type VideoState } from "../components/Backdrop";
import { TopBar, TOP_ITEMS, type TopItem } from "../components/TopBar";
import { SmartImg } from "../components/SmartImg";
import { LibraryPosterWall } from "../components/LibraryPosterWall";
import { PlatinumAmbientDust, PlatinumVitrineParticles } from "../components/PlatinumParticles";
import { TrophyIcon } from "../components/TrophyIcon";
import { InstallStatusIcon, PlatformIcon } from "../components/PlatformIcon";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { Dialog, Menu } from "../components/Dialog";
import { NetworkSheet } from "../components/NetworkSheet";
import { NewsReader } from "../components/NewsReader";
import { DlcSheet } from "../components/DlcSheet";
import { NotesSheet } from "../components/NotesSheet";
import { RecoveryCard, useSystemRecovery } from "../components/RecoveryCard";
import {
  api,
  normalizeIpcError,
  onDlcImagesReady,
  onInvalidatedDomain,
  onNewsImagesReady,
  useAppSnapshot,
  type ArchiveView,
  type CaptureView,
  type GameDlcView,
  type GameNewsView,
  type GameView,
  type NetworkStatusView,
  type NoticeView,
  type TrophySetView,
} from "../lib/bridge";
import { bgm, getGameTracks, useBgmState } from "../lib/bgm";
import { useGameGlow } from "../lib/color";
import { dispatch, useActions, useAnyInput, type Action } from "../lib/input";
import { sfx, sound } from "../lib/sound";
import { nightActive, useMotion, useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import { HUB, HUB_W, HubCard, type HubKind } from "./HomeHub";
import {
  CabinetPreview,
  formatSessionDuration,
  GameInfo,
  LibraryPreview,
  type Stage,
} from "./HomeInfo";
import type { Nav } from "../App";

export interface HomeProps {
  nav: Nav;
  sel?: number;
  setSel?: (n: number) => void;
  previewGameId?: string;
  onBackToLibrary?: () => void;
  onActiveGameChange?: (gameId: string | null) => void;
  onPower?: () => void;
  bootActive?: boolean;
  bootRevealed?: boolean;
}

const ANCHOR = 96;
const TOP = 150;
const SMALL = 116;
const BIG = 174; // 1.5x selected tile
const GAP = 18;
const HUB_GAP = 26;
const HUB_SHIFT = 560;
const HUB_VIEW_W = 1920 - ANCHOR * 2;
const HUB_PEEK = 110;

const HUB_X: number[] = [];
let hubAcc = 0;
for (const k of HUB) {
  HUB_X.push(hubAcc);
  hubAcc += HUB_W[k] + HUB_GAP;
}
const HUB_TOTAL_W = Math.max(0, hubAcc - HUB_GAP);
const HUB_MAX_SCROLL = Math.max(0, HUB_TOTAL_W - HUB_VIEW_W);

function computeHubScroll(prevScroll: number, targetIndex: number): number {
  const cardLeft = HUB_X[targetIndex] ?? 0;
  const cardRight = cardLeft + HUB_W[HUB[targetIndex]];
  const leftMargin = targetIndex > 0 ? HUB_PEEK : 0;
  const rightMargin = targetIndex < HUB.length - 1 ? HUB_PEEK : 0;
  const minScroll = Math.max(0, cardRight + rightMargin - HUB_VIEW_W);
  const maxScroll = Math.min(HUB_MAX_SCROLL, Math.max(0, cardLeft - leftMargin));
  if (prevScroll < minScroll) return Math.min(HUB_MAX_SCROLL, minScroll);
  if (prevScroll > maxScroll) return Math.max(0, maxScroll);
  return prevScroll;
}

type Zone = "top" | "rail" | "actions" | "hub";
type Tile = GameView | "library" | "cabinet";

export function Home({
  nav,
  sel: controlledSel,
  setSel: setControlledSel,
  previewGameId,
  onBackToLibrary,
  onActiveGameChange,
  onPower,
  bootActive = false,
  bootRevealed = true,
}: HomeProps) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const [innerSel, setInnerSel] = useState(0);
  const sel = controlledSel ?? innerSel;
  const setSel = setControlledSel ?? setInnerSel;

  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const runningId = sessionActive ? session.gameId : null;

  const hiddenSet = useMemo(() => new Set(snapshot.hiddenIds), [snapshot.hiddenIds]);
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const runningGame = runningId ? gamesById.get(runningId) ?? null : null;
  const previewGame = previewGameId ? gamesById.get(previewGameId) ?? null : null;

  const visibleGames = useMemo(
    () => snapshot.games.filter((g) => s.showHidden || !hiddenSet.has(g.id) || g.id === runningId),
    [snapshot.games, hiddenSet, s.showHidden, runningId],
  );

  // Running game always sits first; a game opened from Library appears without mutating recent-play order.
  const rail = useMemo<Tile[]>(() => {
    const sorted = [...visibleGames].sort((a, b) => {
      if (s.homeSort === "name") return a.title.localeCompare(b.title, "zh");
      const ta = a.lastPlayedAt ? Date.parse(a.lastPlayedAt) : 0;
      const tb = b.lastPlayedAt ? Date.parse(b.lastPlayedAt) : 0;
      if (tb !== ta) return tb - ta;
      return b.playtimeSeconds - a.playtimeSeconds;
    });
    const run = runningId ? sorted.find((g) => g.id === runningId) ?? runningGame ?? undefined : undefined;
    const preview =
      previewGame && previewGame.id !== runningId
        ? sorted.find((g) => g.id === previewGame.id) ?? previewGame
        : undefined;
    const rest = sorted.filter((g) => g.id !== runningId && g.id !== preview?.id);
    const limit = Math.max(1, s.homeCount);
    const head = [...(run ? [run] : []), ...(preview ? [preview] : [])];
    return [...head, ...rest.slice(0, Math.max(0, limit - head.length)), "library", "cabinet"];
  }, [visibleGames, s.homeCount, s.homeSort, runningId, runningGame, previewGame]);

  useEffect(() => {
    if (!previewGameId) return;
    const found = rail.findIndex((t) => typeof t === "object" && t.id === previewGameId);
    if (found >= 0) setSel(found);
  }, [previewGameId, rail, setSel]);

  const count = rail.length;
  const idx = Math.min(sel, Math.max(0, count - 1));
  const tile = rail[idx];
  const game: GameView | undefined = typeof tile === "object" ? tile : undefined;
  const plat = Boolean(game?.platinum);
  const isRunning = Boolean(game && game.id === runningId);

  const bgmState = useBgmState();
  const musicOn = !bgmState.muted;
  const {
    recovery,
    loading: recoveryLoading,
    loadError: recoveryLoadError,
    retrying: recoveryRetrying,
    retryError: recoveryError,
    refresh: refreshRecovery,
    retry: retryRecovery,
  } = useSystemRecovery();
  const hasRecoveryAlert = recovery?.status === "pending" || Boolean(recoveryLoadError);
  const recoveryPendingCount = hasRecoveryAlert ? 1 : 0;

  const [zone, setZone] = useState<Zone>("rail");
  const [topIdx, setTopIdx] = useState(0);
  const [topPulse, setTopPulse] = useState(0);
  const [act, setAct] = useState(0);
  const [emptyAct, setEmptyAct] = useState(0);
  const [hub, setHub] = useState(0);
  const [hubScroll, setHubScroll] = useState(0);
  const [stage, setStage] = useState<Stage>("image");
  const [wantVideo, setWantVideo] = useState(false);
  const [progress, setProgress] = useState(0);
  const [slide, setSlide] = useState(0);
  const [immersive, setImmersive] = useState(false);
  const [theater, setTheater] = useState(false);
  const [popKey, setPopKey] = useState(0);
  const [lastInput, setLastInput] = useState(0);

  // Overlays
  const [menuOpen, setMenuOpen] = useState(false);
  const [notesOpen, setNotesOpen] = useState(false);
  const [notifOpen, setNotifOpen] = useState(false);
  const [notifFocus, setNotifFocus] = useState(0);
  const [closing, setClosing] = useState(false);
  const [netSheetOpen, setNetSheetOpen] = useState(false);
  const [netStatus, setNetStatus] = useState<NetworkStatusView | null>(null);
  const [newsOpen, setNewsOpen] = useState(false);
  const [dlcOpen, setDlcOpen] = useState(false);
  const [gallery, setGallery] = useState<number | null>(null);

  // Per-game cached real data (strictly keyed by game.id)
  const [notesCache, setNotesCache] = useState<Record<string, string>>({});
  const [trophyCache, setTrophyCache] = useState<Record<string, TrophySetView>>({});
  const [archiveCache, setArchiveCache] = useState<Record<string, ArchiveView>>({});
  const [capturesCache, setCapturesCache] = useState<Record<string, CaptureView[]>>({});
  const [newsCache, setNewsCache] = useState<Record<string, GameNewsView>>({});
  const [newsLoading, setNewsLoading] = useState<Record<string, boolean>>({});
  const [newsError, setNewsError] = useState<Record<string, string | null>>({});
  const [dlcCache, setDlcCache] = useState<Record<string, GameDlcView>>({});
  const [dlcLoading, setDlcLoading] = useState<Record<string, boolean>>({});
  const [dlcError, setDlcError] = useState<Record<string, string | null>>({});
  const [recentNotices, setRecentNotices] = useState<NoticeView[]>([]);
  const newsInFlightRef = useRef<Set<string>>(new Set());
  const dlcInFlightRef = useRef<Set<string>>(new Set());

  const m = useMotion();
  const reduced = m.focus === 0;
  const emptyLibrary = visibleGames.length === 0 && tile === "library";
  const inHub = zone === "hub";
  const hideUi = immersive || theater;

  // Authentic PS5 Boot-to-Home staggered tile rail & hero bloom staging (clears once settled).
  const [bootStaging, setBootStaging] = useState(() => !bootRevealed);
  useEffect(() => {
    if (!bootRevealed) {
      setBootStaging(true);
      return;
    }
    if (!bootStaging) return;
    if (reduced) {
      setBootStaging(false);
      return;
    }
    const timer = window.setTimeout(() => setBootStaging(false), 1320);
    return () => window.clearTimeout(timer);
  }, [bootRevealed, bootStaging, reduced]);
  const stageEntrance = bootStaging && !reduced;

  useEffect(() => {
    onActiveGameChange?.(game?.id ?? null);
  }, [game?.id, onActiveGameChange]);

  useEffect(() => {
    setHub(0);
    setHubScroll(0);
  }, [game?.id]);

  const setHubFocus = useCallback((next: number) => {
    const clamped = Math.max(0, Math.min(HUB.length - 1, next));
    setHub(clamped);
    setHubScroll((prev) => computeHubScroll(prev, clamped));
  }, []);

  // Actions row: Play (or Resume + Close) + icon-only Config + icon-only Notes + Trophy card (if available)
  const actions = useMemo(() => {
    if (!game) return [] as string[];
    const base = isRunning ? ["resume", "close"] : ["play"];
    return [
      ...base,
      "config",
      "notes",
      ...(game.trophyProgress && game.trophyProgress.total > 0 && s.trophySummary ? ["trophies"] : []),
    ];
  }, [game, isRunning, s.trophySummary]);

  useEffect(() => {
    setAct((a) => Math.min(a, Math.max(0, actions.length - 1)));
  }, [actions.length]);

  useEffect(() => {
    if (!game && (zone === "actions" || zone === "hub")) {
      setZone("rail");
    }
  }, [game, zone]);

  // Load viewed game's real notes
  useEffect(() => {
    if (!game) return;
    const gid = game.id;
    let active = true;
    const loadNote = () => {
      void api
        .notesGet(gid, { silent: true })
        .then((res) => {
          if (active) setNotesCache((prev) => ({ ...prev, [gid]: res.data ?? "" }));
        })
        .catch(() => {});
    };
    loadNote();
    const unsub = onInvalidatedDomain("notes", loadNote);
    return () => {
      active = false;
      unsub();
    };
  }, [game?.id]);

  // Load recent notices when opening the quick Notifications/Recovery popover
  useEffect(() => {
    if (!notifOpen) return;
    void api
      .notificationsList({ silent: true })
      .then((res) => setRecentNotices(res.data.slice(0, 3)))
      .catch(() => {});
  }, [notifOpen]);

  // Background image hydration listeners for News & DLC
  useEffect(() => {
    const u1 = onNewsImagesReady((gid) => {
      void api
        .gamesGetNews(gid, false, { silent: true })
        .then((r) => setNewsCache((prev) => ({ ...prev, [gid]: r.data })))
        .catch(() => {});
    });
    const u2 = onDlcImagesReady((gid) => {
      void api
        .gamesGetDlc(gid, false, { silent: true })
        .then((r) => setDlcCache((prev) => ({ ...prev, [gid]: r.data })))
        .catch(() => {});
    });
    return () => {
      u1();
      u2();
    };
  }, []);

  const ensureNewsLoaded = useCallback(
    (gameId: string, force = false) => {
      if (!force && (newsCache[gameId] || newsInFlightRef.current.has(gameId))) return;
      newsInFlightRef.current.add(gameId);
      setNewsLoading((prev) => ({ ...prev, [gameId]: true }));
      setNewsError((prev) => ({ ...prev, [gameId]: null }));
      void api
        .gamesGetNews(gameId, force, { silent: true })
        .then((res) => {
          setNewsCache((prev) => ({ ...prev, [gameId]: res.data }));
          setNewsError((prev) => ({ ...prev, [gameId]: null }));
        })
        .catch((err) => {
          setNewsError((prev) => ({
            ...prev,
            [gameId]: normalizeIpcError(err).message || "无法连接公告接口",
          }));
        })
        .finally(() => {
          newsInFlightRef.current.delete(gameId);
          setNewsLoading((prev) => ({ ...prev, [gameId]: false }));
        });
    },
    [newsCache],
  );

  const ensureDlcLoaded = useCallback(
    (gameId: string, force = false) => {
      if (!force && (dlcCache[gameId] || dlcInFlightRef.current.has(gameId))) return;
      dlcInFlightRef.current.add(gameId);
      setDlcLoading((prev) => ({ ...prev, [gameId]: true }));
      setDlcError((prev) => ({ ...prev, [gameId]: null }));
      void api
        .gamesGetDlc(gameId, force, { silent: true })
        .then((res) => {
          setDlcCache((prev) => ({ ...prev, [gameId]: res.data }));
          setDlcError((prev) => ({ ...prev, [gameId]: null }));
        })
        .catch((err) => {
          setDlcError((prev) => ({
            ...prev,
            [gameId]: normalizeIpcError(err).message || "无法连接商店接口",
          }));
        })
        .finally(() => {
          dlcInFlightRef.current.delete(gameId);
          setDlcLoading((prev) => ({ ...prev, [gameId]: false }));
        });
    },
    [dlcCache],
  );

  // Lazily hydrate Hub data when entering actions or hub zone
  useEffect(() => {
    if (!game || (zone !== "hub" && zone !== "actions")) return;
    const gid = game.id;
    if (game.source !== "local" && !trophyCache[gid]) {
      void api
        .trophiesGetGame(gid, { silent: true })
        .then((res) => setTrophyCache((prev) => ({ ...prev, [gid]: res.data })))
        .catch(() => {});
    }
    if (!archiveCache[gid]) {
      void api
        .trophiesGetArchive(gid, { silent: true })
        .then((res) => setArchiveCache((prev) => ({ ...prev, [gid]: res.data })))
        .catch(() => {});
    }
    if (!capturesCache[gid]) {
      void api
        .capturesList(gid, { silent: true })
        .then((res) => setCapturesCache((prev) => ({ ...prev, [gid]: res.data })))
        .catch(() => {});
    }
    if (game.source === "steam") {
      ensureNewsLoaded(gid);
      ensureDlcLoaded(gid);
    }
  }, [game?.id, game?.source, zone, trophyCache, archiveCache, capturesCache, ensureNewsLoaded, ensureDlcLoaded]);

  // Wallpaper slideshow list
  const slideWallpapers = useMemo(() => {
    if (!game) return [];
    const out: string[] = [];
    const seen = new Set<string>();
    for (const u of [game.media.hero, ...(game.media.wallpapers ?? [])]) {
      if (u && !seen.has(u)) {
        seen.add(u);
        out.push(u);
      }
    }
    return out;
  }, [game?.id, game?.media.hero, game?.media.wallpapers]);

  const galleryImages = useMemo(() => {
    if (!game) return [];
    const out: string[] = [];
    const seen = new Set<string>();
    for (const c of capturesCache[game.id] ?? []) {
      const u = c.image || c.thumbnail;
      if (u && !seen.has(u)) {
        seen.add(u);
        out.push(u);
      }
    }
    for (const wp of game.media.wallpapers ?? []) {
      if (wp && !seen.has(wp)) {
        seen.add(wp);
        out.push(wp);
      }
    }
    return out;
  }, [game?.id, game?.media.wallpapers, capturesCache]);

  const slideshow = s.homeBg === "slideshow" && slideWallpapers.length > 1;
  const trailerAudible = s.sound && s.trailerAudio && !nightActive(s) && sound.ready;

  // Selection pipeline: background now -> music at 200ms -> trailer after dwell (paused while Boot is active)
  useEffect(() => {
    setStage("image");
    setWantVideo(false);
    setImmersive(false);
    setTheater(false);
    setProgress(0);
    setSlide(0);
    bgm.setTrailerDucked(false);

    if (!game || isRunning || bootActive) return;

    const t1 = window.setTimeout(() => {
      setStage("music");
    }, 200);
    const auto = s.homeBg === "trailer" && s.trailerAutoplay && Boolean(game.media.trailer);
    const t2 = auto ? window.setTimeout(() => setWantVideo(true), s.trailerDelay * 1000) : 0;
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      bgm.setTrailerDucked(false);
    };
  }, [game?.id, game?.media.trailer, s.trailerAutoplay, s.trailerDelay, s.homeBg, isRunning, bootActive]);

  useEffect(() => {
    return () => {
      bgm.setTrailerDucked(false);
    };
  }, []);

  useEffect(() => {
    if (!slideshow || wantVideo || bootActive) return;
    const t = window.setInterval(() => setSlide((n) => (n + 1) % slideWallpapers.length), s.slideInterval * 1000);
    return () => window.clearInterval(t);
  }, [slideshow, wantVideo, slideWallpapers.length, s.slideInterval, game?.id, bootActive]);

  const onVideo = (v: VideoState) => {
    if (v === "loading") setStage("loading");
    if (v === "playing") {
      setStage("trailer");
      if (trailerAudible) bgm.setTrailerDucked(true);
    }
    if (v === "ended" || v === "error") {
      setWantVideo(false);
      setTheater(false);
      setStage("music");
      bgm.setTrailerDucked(false);
    }
  };

  useAnyInput(() => setLastInput(performance.now()));
  useEffect(() => {
    if (bootActive) return;
    const idle = stage === "trailer" ? 5000 : slideshow && stage === "music" ? 12000 : 0;
    if (
      !idle ||
      !s.immersiveUi ||
      inHub ||
      theater ||
      menuOpen ||
      gallery !== null ||
      notesOpen ||
      notifOpen ||
      netSheetOpen ||
      newsOpen ||
      dlcOpen ||
      closing
    ) {
      return;
    }
    const t = window.setTimeout(() => setImmersive(true), idle);
    return () => window.clearTimeout(t);
  }, [
    bootActive,
    stage,
    slideshow,
    lastInput,
    s.immersiveUi,
    inHub,
    theater,
    menuOpen,
    gallery,
    notesOpen,
    notifOpen,
    netSheetOpen,
    newsOpen,
    dlcOpen,
    closing,
  ]);

  const move = (n: number, dir: "left" | "right") => {
    const next = Math.max(0, Math.min(count - 1, n));
    if (next === idx) return sfx.edge();
    sfx.move(dir);
    setSel(next);
    setPopKey((k) => k + 1);
  };

  const launch = () => {
    if (!game) return;
    sfx.confirm();
    nav.launch(game);
  };

  const openTile = () => {
    if (game) return launch();
    sfx.open();
    nav.go(tile === "library" ? "library" : "cabinet");
  };

  const playTrailer = () => {
    if (!game?.media.trailer) {
      toast.push({ kind: "info", title: "暂无官方预告", body: "可在设置 → 媒体插件同步预告片素材" });
      return;
    }
    setWantVideo(false);
    window.setTimeout(() => setWantVideo(true), 30);
  };

  const pickTop = (item: TopItem) => {
    sfx.confirm();
    setTopPulse((p) => p + 1);
    if (item === "games") {
      setZone("rail");
      return;
    }
    if (item === "media") {
      nav.go("media");
      return;
    }
    if (item === "network") {
      setNetSheetOpen(true);
      void api
        .networkGetStatus({ silent: true })
        .then((res) => setNetStatus(res.data))
        .catch(() => {});
    } else if (item === "search") {
      nav.go("library", { search: true });
    } else if (item === "downloads") {
      nav.go("downloads");
    } else if (item === "notifications") {
      setNotifFocus(0);
      setNotifOpen(true);
    } else if (item === "controllers") {
      nav.quick();
    } else if (item === "settings") {
      nav.go("settings");
    } else if (item === "profile") {
      nav.go("settings", { cat: "accounts" });
    } else if (item === "power") {
      onPower?.();
    }
  };

  const runAction = (k: string) => {
    if (!game) return;
    if (k === "play" || k === "resume") launch();
    if (k === "close") {
      sfx.open();
      setClosing(true);
    }
    if (k === "config") {
      sfx.open();
      nav.go("game_config", { gameId: game.id });
    }
    if (k === "notes") {
      sfx.open();
      setImmersive(false);
      setNotesOpen(true);
    }
    if (k === "trophies") {
      sfx.open();
      nav.go("trophies", { gameId: game.id });
    }
  };

  const hubRun = (k: HubKind) => {
    if (!game) return;
    if (k === "trophies") {
      sfx.open();
      nav.go("trophies", { gameId: game.id });
    }
    if (k === "archive") {
      sfx.open();
      nav.go("archive", { gameId: game.id });
    }
    if (k === "trailer") {
      sfx.confirm();
      if (game.media.trailer) {
        setTheater(true);
        playTrailer();
      } else {
        toast.push({ kind: "info", title: "暂无官方预告", body: "可在媒体素材中同步官方预告片" });
      }
    }
    if (k === "screens") {
      sfx.open();
      if (galleryImages.length > 0) setGallery(0);
      else nav.go("captures", { gameId: game.id });
    }
    if (k === "music") {
      const nextPlaying = bgm.toggleMuted();
      sfx.toggle(nextPlaying);
    }
    if (k === "assets") {
      sfx.confirm();
      void api.pluginsRunMediaSync(game.id).then(() => {
        toast.push({ kind: "info", title: "已开始同步游戏素材", body: `${game.title} · 背景 / 封面 / 标志 / 媒体` });
      });
    }
    if (k === "news") {
      sfx.open();
      ensureNewsLoaded(game.id);
      setNewsOpen(true);
    }
    if (k === "dlc") {
      sfx.open();
      ensureDlcLoaded(game.id);
      setDlcOpen(true);
    }
  };

  const moreMenuItems = useMemo(() => {
    if (!game) return [];
    const isHidden = hiddenSet.has(game.id);
    return [
      { label: "查看奖杯", run: () => (setMenuOpen(false), nav.go("trophies", { gameId: game.id })) },
      { label: "沉浸档案", run: () => (setMenuOpen(false), nav.go("archive", { gameId: game.id })) },
      { label: "游戏配置", run: () => (setMenuOpen(false), nav.go("game_config", { gameId: game.id })) },
      { label: "游戏笔记", run: () => (setMenuOpen(false), setNotesOpen(true)) },
      {
        label: game.favorite ? "取消收藏" : "加入收藏",
        run: () => {
          setMenuOpen(false);
          void api.libraryToggleFavorite(game.id).then(() => {
            toast.push({ kind: "info", title: game.favorite ? "已取消收藏" : "已加入收藏", body: game.title });
          });
        },
      },
      {
        label: isHidden ? "取消隐藏" : "隐藏游戏",
        run: () => {
          setMenuOpen(false);
          void api.librarySetHidden(game.id, !isHidden).then(() => {
            toast.push({ kind: "info", title: isHidden ? "已取消隐藏" : "已隐藏游戏", body: game.title });
          });
        },
      },
      { label: "在游戏库中显示", run: () => (setMenuOpen(false), nav.go("library", { gameId: game.id })) },
      {
        label: "重新获取素材",
        run: () => {
          setMenuOpen(false);
          void api.pluginsRunMediaSync(game.id).then(() => {
            toast.push({ kind: "info", title: "已开始同步素材", body: game.title });
          });
        },
      },
    ];
  }, [game, hiddenSet, nav]);

  const anyModalOpen =
    menuOpen || notesOpen || notifOpen || netSheetOpen || newsOpen || dlcOpen || closing || gallery !== null;

  // Quick Notifications / Recovery popover actions
  useActions(
    (a) => {
      if (a === "back") {
        sfx.back();
        setNotifOpen(false);
        return;
      }
      const total = (hasRecoveryAlert ? 1 : 0) + 1;
      if (a === "up") notifFocus > 0 ? (sfx.move("up"), setNotifFocus(notifFocus - 1)) : sfx.edge();
      if (a === "down") notifFocus < total - 1 ? (sfx.move("down"), setNotifFocus(notifFocus + 1)) : sfx.edge();
      if (a === "confirm") {
        sfx.confirm();
        if (hasRecoveryAlert && notifFocus === 0) {
          if (recoveryLoadError) void refreshRecovery();
          else void retryRecovery();
        } else {
          setNotifOpen(false);
          nav.go("notifications");
        }
      }
    },
    notifOpen && !bootActive,
  );

  // Fullscreen gallery navigation
  useActions(
    (a) => {
      if (gallery === null) return;
      if (a === "left") gallery > 0 ? (sfx.move("left"), setGallery(gallery - 1)) : sfx.edge();
      if (a === "right")
        gallery < galleryImages.length - 1 ? (sfx.move("right"), setGallery(gallery + 1)) : sfx.edge();
      if (a === "back" || a === "confirm") {
        sfx.back();
        setGallery(null);
      }
    },
    gallery !== null && !bootActive,
  );

  // Main Home input handler
  useActions(
    (a: Action) => {
      if (a === "quick" || a === "power") return false;
      if (immersive) {
        setImmersive(false);
        return;
      }
      if (theater) {
        if (a === "back") {
          sfx.back();
          setTheater(false);
        }
        return;
      }
      if (a === "options" && game) {
        sfx.open();
        setMenuOpen(true);
        return;
      }
      if (emptyLibrary && zone !== "top") {
        if (a === "up") {
          sfx.move("up");
          setZone("top");
          return;
        }
        if (a === "left") emptyAct > 0 ? (sfx.move("left"), setEmptyAct(emptyAct - 1)) : sfx.edge();
        if (a === "right") emptyAct < 1 ? (sfx.move("right"), setEmptyAct(emptyAct + 1)) : sfx.edge();
        if (a === "confirm") {
          sfx.confirm();
          if (emptyAct === 0) void api.libraryRefresh();
          else nav.go("addlocal");
        }
        return;
      }
      if (zone === "top") {
        if (a === "left") topIdx > 0 ? (sfx.move("left"), setTopIdx(topIdx - 1)) : sfx.edge();
        if (a === "right") topIdx < TOP_ITEMS.length - 1 ? (sfx.move("right"), setTopIdx(topIdx + 1)) : sfx.edge();
        if (a === "r1") {
          sfx.move("right");
          nav.go("media");
          return;
        }
        if (a === "l1") {
          sfx.edge();
          return;
        }
        if (a === "down" || a === "back") {
          sfx.move("down");
          setZone("rail");
        }
        if (a === "confirm") pickTop(TOP_ITEMS[topIdx]);
        return;
      }
      if (zone === "rail") {
        if (a === "left") move(idx - 1, "left");
        if (a === "right") move(idx + 1, "right");
        if (a === "l1") sfx.edge();
        if (a === "r1") {
          sfx.move("right");
          nav.go("media");
          return;
        }
        if (a === "up") {
          sfx.move("up");
          setZone("top");
        }
        if (a === "down") {
          if (game) {
            sfx.move("down");
            setAct(0);
            setZone("actions");
          } else {
            sfx.edge();
          }
        }
        if (a === "confirm") openTile();
        if (a === "triangle") {
          sfx.open();
          if (game) nav.go("trophies", { gameId: game.id });
          else nav.go("cabinet");
        }
        if (a === "back") {
          if (onBackToLibrary) {
            sfx.back();
            onBackToLibrary();
          } else if (idx !== 0) {
            move(0, "left");
          }
        }
        return;
      }
      if (zone === "actions") {
        if (a === "left") act > 0 ? (sfx.move("left"), setAct(act - 1)) : sfx.edge();
        if (a === "right") act < actions.length - 1 ? (sfx.move("right"), setAct(act + 1)) : sfx.edge();
        if (a === "up" || a === "back") {
          a === "back" ? sfx.back() : sfx.move("up");
          setZone("rail");
        }
        if (a === "down") {
          sfx.open();
          setZone("hub");
        }
        if (a === "confirm") runAction(actions[act]);
        return;
      }
      if (zone === "hub") {
        if (a === "left") hub > 0 ? (sfx.move("left"), setHubFocus(hub - 1)) : sfx.edge();
        if (a === "right") hub < HUB.length - 1 ? (sfx.move("right"), setHubFocus(hub + 1)) : sfx.edge();
        if (a === "up" || a === "back") {
          sfx.back();
          setZone("actions");
        }
        if (a === "confirm") hubRun(HUB[hub]);
      }
    },
    !anyModalOpen && !bootActive,
  );

  const tileX = (i: number) => ANCHOR + (i - idx) * (SMALL + GAP) + (i > idx ? BIG - SMALL : 0);

  const bgImages = game
    ? slideshow && !wantVideo && slideWallpapers.length > 0
      ? [slideWallpapers[slide % slideWallpapers.length], game.media.hero, game.media.cover]
      : [game.media.hero, game.media.cover]
    : [];

  const extractedGlow = useGameGlow(game, s.dynamicColor && Boolean(game));
  const accent = s.dynamicColor && game ? extractedGlow : undefined;
  const tint =
    tile === "cabinet"
      ? "radial-gradient(90% 80% at 70% 15%, #2c4270 0%, #0d1424 50%, #04060c 100%)"
      : "radial-gradient(110% 90% at 30% 10%, #22304f 0%, #0a0e18 55%, #05070d 100%)";

  const activeTracks = game ? getGameTracks(game) : [];
  const activeTrackIndex = game ? bgm.getTrackIndex(game.id) : 0;
  const activeTrackTitle = activeTracks[activeTrackIndex]?.title ?? null;

  const railSpring: Transition = reduced
    ? { duration: 0 }
    : m.focus <= 80
      ? { type: "spring", stiffness: 520, damping: 36, mass: 0.75 }
      : { type: "spring", stiffness: 360, damping: 30, mass: 0.85 };

  return (
    <div
      className="absolute inset-0 bg-[#0b0e16]"
      style={accent ? ({ ["--glow" as string]: accent } as CSSProperties) : undefined}
    >
      <div
        className="absolute inset-0"
        style={
          stageEntrance
            ? {
                opacity: bootRevealed ? 1 : 0.44,
                transform: bootRevealed ? "scale(1)" : "scale(1.045)",
                filter: bootRevealed ? "brightness(1)" : "brightness(0.72)",
                transition:
                  "opacity 860ms cubic-bezier(0.22, 0.8, 0.24, 1) 40ms, transform 940ms cubic-bezier(0.22, 0.8, 0.24, 1) 40ms, filter 860ms ease 40ms",
              }
            : undefined
        }
      >
        <Backdrop
          images={bgImages}
          video={game?.media.trailer ?? null}
          playVideo={wantVideo && Boolean(game) && !bootActive}
          muted={!trailerAudible}
          onVideo={onVideo}
          onProgress={setProgress}
          blur={inHub ? 26 : 0}
          dim={inHub ? 0.42 : gallery !== null ? 0.6 : 0}
          vignette={theater ? "none" : "home"}
          tint={tint}
        />
      </div>

      {/* Plan A dense tilted game-cover poster wall exclusively when focusing the Library tile */}
      <AnimatePresence>
        {tile === "library" && !hideUi && (
          <LibraryPosterWall key="home-library-wall" games={visibleGames} reduced={reduced} />
        )}
      </AnimatePresence>

      {/* Dynamic per-game color wash */}
      {accent && !hideUi && (
        <div
          className="pointer-events-none absolute inset-0"
          style={{
            background:
              "radial-gradient(80% 60% at 10% 100%, color-mix(in srgb, var(--glow) 22%, transparent), transparent 70%)",
            opacity: stageEntrance && !bootRevealed ? 0 : 1,
            transition: "background 600ms, opacity 680ms ease 180ms",
          }}
        />
      )}
      {(plat || tile === "cabinet") && !hideUi && s.particles && <PlatinumAmbientDust reduced={reduced} />}

      <div
        style={
          stageEntrance
            ? {
                opacity: bootRevealed ? 1 : 0,
                transform: bootRevealed ? "translateY(0)" : "translateY(-10px)",
                transition:
                  "opacity 480ms cubic-bezier(0.2, 0.8, 0.2, 1) 180ms, transform 480ms cubic-bezier(0.2, 0.8, 0.2, 1) 180ms",
              }
            : undefined
        }
      >
        <TopBar
          focus={zone === "top" ? TOP_ITEMS[topIdx] : null}
          activeSection="games"
          visible={!hideUi && !inHub}
          recoveryPendingCount={recoveryPendingCount}
          onPick={pickTop}
          confirmPulse={topPulse}
        />
      </div>

      {/* Main vertical viewport (slides up smoothly into Game Hub) */}
      <div
        className="absolute inset-0"
        style={{
          transform: inHub ? `translateY(-${HUB_SHIFT}px)` : "none",
          transition: reduced ? "none" : "transform 520ms cubic-bezier(.2,.7,.2,1)",
          opacity: hideUi ? 0 : 1,
        }}
      >
        {/* Original PS5 horizontal rail */}
        <div style={{ opacity: inHub ? 0 : 1, transition: "opacity 300ms ease" }}>
          {rail.map((t, i) => {
            const selected = i === idx;
            const size = selected ? BIG : SMALL;
            const g = typeof t === "object" ? t : null;
            const tp = g ? g.platinum : t === "cabinet";
            const visibleTile = i >= idx && i <= idx + 12;
            return (
              <div
                key={g?.id ?? (t as string)}
                onMouseEnter={() => {
                  if (zone === "rail" && i !== idx) move(i, i > idx ? "right" : "left");
                }}
                onClick={() => {
                  setZone("rail");
                  if (selected) openTile();
                  else move(i, i > idx ? "right" : "left");
                }}
                className="absolute cursor-pointer"
                style={{
                  left: 0,
                  top: TOP,
                  width: size,
                  height: size,
                  transform: `translateX(${tileX(i)}px)`,
                  opacity: visibleTile ? 1 : 0,
                  pointerEvents: visibleTile ? "auto" : "none",
                  transition:
                    "transform var(--slide-ms) cubic-bezier(.25,.8,.25,1), width var(--slide-ms) cubic-bezier(.25,.8,.25,1), height var(--slide-ms) cubic-bezier(.25,.8,.25,1), opacity var(--slide-ms) ease",
                  ["--r" as string]: selected ? "22px" : "18px",
                }}
              >
                <div
                  className="relative h-full w-full"
                  style={
                    stageEntrance
                      ? {
                          opacity: bootRevealed ? 1 : 0,
                          transform: bootRevealed
                            ? "translate3d(0, 0, 0) scale(1)"
                            : "translate3d(38px, -10px, 0) scale(0.68)",
                          transition:
                            "opacity 440ms cubic-bezier(0.16, 0.88, 0.24, 1), transform 520ms cubic-bezier(0.16, 0.88, 0.24, 1)",
                          transitionDelay: `${95 + Math.min(Math.max(0, i - idx), 11) * 38}ms`,
                        }
                      : undefined
                  }
                >
                {selected && accent && <span className="game-halo" />}
                <div
                  key={selected ? popKey : undefined}
                  className={`relative h-full w-full ${selected && zone === "rail" ? "pop" : ""}`}
                >
                  <div
                    className={`relative h-full w-full overflow-hidden ${selected ? `sweep ${tp ? "sweep-plat" : ""}` : ""}`}
                    style={{ borderRadius: selected ? 22 : 18, boxShadow: "0 10px 30px rgba(0,0,0,.45)" }}
                  >
                    {g ? (
                      <SmartImg
                        srcs={[g.media.cover, g.media.hero]}
                        alt={g.title}
                        className="h-full w-full object-cover object-[50%_20%]"
                        fallback={<FallbackCover g={g} />}
                      />
                    ) : t === "library" ? (
                      <div
                        className="blur-surface flex h-full w-full items-center justify-center"
                        style={{
                          background: "linear-gradient(145deg, rgba(255,255,255,.22), rgba(255,255,255,.06))",
                        }}
                      >
                        <LayoutGrid size={selected ? 56 : 40} strokeWidth={1.5} />
                      </div>
                    ) : (
                      <div
                        className="relative flex h-full w-full items-center justify-center overflow-hidden"
                        style={{
                          background:
                            "radial-gradient(82% 72% at 50% 34%, #325596 0%, #162442 58%, #0b1224 100%)",
                        }}
                      >
                        {/* Overhead soft sapphire studio bloom */}
                        <motion.div
                          className="pointer-events-none absolute inset-0"
                          animate={
                            selected && !reduced
                              ? { opacity: [0.55, 0.95, 0.55], scale: [0.96, 1.06, 0.96] }
                              : { opacity: selected ? 0.8 : 0.35, scale: 1 }
                          }
                          transition={{ duration: 3.8, repeat: Infinity, ease: "easeInOut" }}
                          style={{
                            background:
                              "radial-gradient(58% 58% at 50% 40%, rgba(118,208,255,.36) 0%, rgba(68,142,245,.12) 52%, transparent 78%)",
                          }}
                        />
                        {selected && s.particles && (
                          <PlatinumVitrineParticles density="tile" reduced={reduced} />
                        )}
                        <motion.div
                          className="relative z-10 will-change-transform"
                          animate={selected && !reduced ? { y: [0, -4.5, 0] } : { y: 0 }}
                          transition={{ duration: 3.6, repeat: Infinity, ease: "easeInOut" }}
                        >
                          <TrophyIcon tier="platinum" size={selected ? 96 : 64} glow />
                        </motion.div>
                        {/* Subtle pedestal reflection floor arc */}
                        <span
                          className="pointer-events-none absolute bottom-[12%] h-[14px] w-[58%] rounded-[50%] transition-opacity duration-300"
                          style={{
                            opacity: selected ? 0.82 : 0.38,
                            background:
                              "radial-gradient(ellipse at 50% 50%, rgba(168,224,255,.68), rgba(88,162,245,.18) 56%, transparent 78%)",
                            filter: "blur(1.5px)",
                          }}
                        />
                      </div>
                    )}
                    {g && g.id === runningId && (
                      <span
                        className="blur-surface absolute inset-x-0 bottom-0 flex items-center justify-center gap-1.5 bg-black/60 py-1 font-medium"
                        style={{ fontSize: selected ? 14 : 11 }}
                      >
                        <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                        运行中
                      </span>
                    )}
                    {tp && g && g.id !== runningId && (
                      <span
                        className="blur-surface absolute bottom-1.5 right-1.5 flex items-center justify-center rounded-full bg-black/55"
                        style={{ width: selected ? 38 : 28, height: selected ? 38 : 28 }}
                      >
                        <TrophyIcon tier="platinum" size={selected ? 26 : 19} glow />
                      </span>
                    )}
                  </div>
                  {selected && zone === "rail" && <span className={`focus-ring ${tp ? "platinum" : ""}`} />}
                </div>
                </div>
              </div>
            );
          })}

          {/* Active tile title beside the enlarged tile */}
          <div
            style={
              stageEntrance
                ? {
                    opacity: bootRevealed ? 1 : 0,
                    transform: bootRevealed ? "translateX(0)" : "translateX(14px)",
                    transition:
                      "opacity 460ms cubic-bezier(0.2, 0.8, 0.2, 1) 220ms, transform 460ms cubic-bezier(0.2, 0.8, 0.2, 1) 220ms",
                  }
                : undefined
            }
          >
          <AnimatePresence mode="wait">
            <motion.div
              key={game?.id ?? String(tile)}
              initial={{ opacity: 0, x: reduced ? 0 : -8 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0 }}
              transition={{ duration: reduced ? 0 : 0.18 }}
              className="absolute"
              style={{ left: ANCHOR + BIG + 24, top: TOP + SMALL + 14 }}
            >
              <div className="flex items-center gap-3 text-[26px] font-medium leading-tight text-white drop-shadow">
                {game ? game.title : tile === "library" ? "游戏库" : "奖杯柜"}
                {plat && <TrophyIcon tier="platinum" size={26} glow />}
              </div>
              <div className="mt-1.5 flex items-center gap-2.5 text-[16px] text-white/65">
                {game ? (
                  <>
                    {isRunning ? (
                      <>
                        <span className="inline-flex items-center gap-1.5 text-emerald-300">
                          <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                          运行中
                        </span>
                        <span className="text-white/30">·</span>
                      </>
                    ) : (
                      <InstallStatusIcon installed={game.installed} size={16} className="text-white/75" />
                    )}
                    <PlatformIcon source={game.source} size={17} className="text-white/85" />
                  </>
                ) : tile === "library" ? (
                  `全部 ${visibleGames.length} 款游戏`
                ) : (
                  "全部奖杯与展柜"
                )}
              </div>
            </motion.div>
          </AnimatePresence>
          </div>
          <Spec style={{ left: ANCHOR, top: TOP - 30 }}>
            锚点 x=96 · 选中 174px (1.5×) · 普通 116px · 间距 18
          </Spec>
        </div>

        {/* Main Hero Info / Previews / Empty Library */}
        <div
          className={
            stageEntrance
              ? "pointer-events-none absolute inset-0 [&>*]:pointer-events-auto"
              : "contents"
          }
          style={
            stageEntrance
              ? {
                  opacity: bootRevealed ? 1 : 0,
                  transform: bootRevealed ? "translateY(0)" : "translateY(18px)",
                  transition:
                    "opacity 520ms cubic-bezier(0.2, 0.8, 0.2, 1) 250ms, transform 540ms cubic-bezier(0.2, 0.8, 0.2, 1) 250ms",
                }
              : undefined
          }
        >
        {emptyLibrary ? (
          <div className="absolute left-[96px] top-[460px] max-w-[780px]">
            <div className="text-[52px] font-light leading-tight text-white">尚未扫描到游戏</div>
            <p className="mt-4 text-[20px] leading-relaxed text-white/65">
              连接 Steam / Epic / Xbox 账号或扫描本机目录，即可建立你的主机游戏库。
            </p>
            <div className="mt-8 flex items-center gap-5">
              <button
                onMouseEnter={() => setEmptyAct(0)}
                onClick={() => void api.libraryRefresh()}
                className="relative flex h-[64px] items-center gap-3 rounded-full bg-white px-8 text-[21px] font-semibold text-[#0b0d12]"
                style={{ ["--r" as string]: "999px" }}
              >
                <RefreshCw size={20} />
                重新扫描游戏库
                {zone !== "top" && emptyAct === 0 && <span className="focus-ring" />}
              </button>
              <button
                onMouseEnter={() => setEmptyAct(1)}
                onClick={() => nav.go("addlocal")}
                className="blur-surface relative flex h-[64px] items-center gap-3 rounded-full bg-white/16 px-8 text-[21px] text-white"
                style={{ ["--r" as string]: "999px" }}
              >
                <FolderPlus size={20} />
                添加本地游戏
                {zone !== "top" && emptyAct === 1 && <span className="focus-ring" />}
              </button>
            </div>
          </div>
        ) : game ? (
          <GameInfo
            game={game}
            note={notesCache[game.id] ?? ""}
            stage={stage}
            progress={progress}
            musicOn={musicOn}
            trackTitle={activeTrackTitle}
            slide={
              slideshow && !wantVideo && slideWallpapers.length > 1
                ? { i: slide % slideWallpapers.length, n: slideWallpapers.length }
                : null
            }
            focusedAction={zone === "actions" ? actions[act] : null}
            showSummary={s.trophySummary}
            showInfo={s.homeInfo}
            inHub={inHub}
            running={isRunning ? formatSessionDuration(session.startedAt) : null}
            onAct={(k) => {
              const i = actions.indexOf(k);
              if (i >= 0) setAct(i);
              setZone("actions");
              runAction(k);
            }}
          />
        ) : tile === "cabinet" ? (
          <CabinetPreview games={visibleGames} />
        ) : (
          <LibraryPreview games={visibleGames} />
        )}
        </div>

        {/* Game Hub row below the fold */}
        {game && (
          <div
            className="absolute"
            style={{
              left: ANCHOR,
              top: 960,
              right: 0,
              opacity: inHub ? 1 : zone === "actions" ? 0.9 : 0,
              transition: "opacity 400ms ease",
            }}
          >
            <div className="mb-5 flex items-center gap-3 text-[20px] text-white/75">
              <span className="font-medium text-white">游戏主页</span>
              <span className="text-white/40">·</span>
              <span>奖杯、预告与更多内容</span>
            </div>
            <motion.div
              data-hub-strip
              className="relative h-[340px]"
              animate={{ x: -hubScroll }}
              transition={railSpring}
            >
              {HUB.map((k, i) => (
                <HubCard
                  key={k}
                  kind={k}
                  game={game}
                  x={HUB_X[i]}
                  w={HUB_W[k]}
                  focused={inHub && hub === i}
                  musicOn={musicOn && !bootActive && !isRunning}
                  activeTrackIndex={activeTrackIndex}
                  trophySet={trophyCache[game.id]}
                  archive={archiveCache[game.id]}
                  captures={capturesCache[game.id]}
                  news={newsCache[game.id]}
                  newsLoading={Boolean(newsLoading[game.id])}
                  newsError={newsError[game.id]}
                  dlc={dlcCache[game.id]}
                  dlcLoading={Boolean(dlcLoading[game.id])}
                  dlcError={dlcError[game.id]}
                  onClick={() => {
                    setZone("hub");
                    setHubFocus(i);
                    hubRun(k);
                  }}
                />
              ))}
              <motion.span
                data-hub-focus-ring
                className="focus-ring"
                initial={false}
                animate={{
                  x: HUB_X[hub] - 8,
                  y: inHub && !reduced ? -12 : -8,
                  width: HUB_W[HUB[hub]] + 16,
                  height: 340 + 16,
                  opacity: inHub ? 1 : 0,
                }}
                transition={railSpring}
                style={{
                  left: 0,
                  top: 0,
                  right: "auto",
                  bottom: "auto",
                  zIndex: 4,
                  borderRadius: 30,
                }}
              />
            </motion.div>
          </div>
        )}
      </div>

      {/* Immersive / theater HUD */}
      <AnimatePresence>
        {hideUi && game && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.55 }}
            className="pointer-events-none absolute inset-0"
          >
            <div
              className="absolute inset-x-0 bottom-0 h-[260px]"
              style={{ background: "linear-gradient(0deg, rgba(0,0,0,.7), transparent)" }}
            />
            <div className="absolute bottom-[78px] left-[96px] flex items-end gap-6">
              <SmartImg
                srcs={[game.media.logo]}
                className="max-h-[96px] max-w-[340px] object-contain object-left-bottom drop-shadow-2xl"
                fallback={<div className="text-[40px] font-semibold">{game.title}</div>}
              />
            </div>
            {stage === "trailer" && (
              <div className="absolute bottom-[56px] left-[96px] right-[96px] h-[3px] overflow-hidden rounded-full bg-white/20">
                <div
                  className="h-full"
                  style={{ width: `${progress * 100}%`, background: "var(--glow)", transition: "width 250ms linear" }}
                />
              </div>
            )}
            <div className="absolute bottom-[78px] right-[96px] text-right text-[17px] text-white/75">
              {stage === "trailer" ? (
                <div className="mb-1 flex items-center justify-end gap-2 text-white">
                  <Play size={16} fill="#fff" /> {game.title}
                </div>
              ) : (
                <div className="mb-1 text-white">
                  壁纸 {(slide % Math.max(1, slideWallpapers.length)) + 1}/{Math.max(1, slideWallpapers.length)}
                  {activeTrackTitle ? ` · ${activeTrackTitle}` : ""}
                </div>
              )}
              {theater ? "○ 返回" : "按任意键返回"}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Options menu */}
      <AnimatePresence>
        {menuOpen && game && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setMenuOpen(false)} />
            <Menu
              key="home-more-menu"
              title={game.title}
              style={{ left: 470, bottom: 260 }}
              width={380}
              onClose={() => setMenuOpen(false)}
              items={moreMenuItems}
            />
          </>
        )}
      </AnimatePresence>

      {/* Quick Notifications + System Recovery popover */}
      <AnimatePresence>
        {notifOpen && (
          <>
            <div className="absolute inset-0 z-[68]" onClick={() => setNotifOpen(false)} />
            <motion.div
              initial={{ opacity: 0, y: -12, scale: 0.98 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: -10, scale: 0.98 }}
              transition={{ duration: 0.18 }}
              className="blur-surface absolute right-[78px] top-[116px] z-[69] w-[580px] rounded-[24px] border border-white/12 p-6 shadow-[0_32px_90px_rgba(0,0,0,.62)]"
              style={{ background: "rgba(18,20,28,.95)" }}
            >
              <div className="mb-4 flex items-center justify-between">
                <div className="flex items-center gap-2.5 text-[22px] font-medium text-white">
                  <Bell size={22} />
                  通知与系统状态
                </div>
                <span className="text-[15px] text-white/50">
                  {snapshot.unreadNoticeCount > 0 ? `${snapshot.unreadNoticeCount} 条未读` : "暂无未读"}
                </span>
              </div>

              {hasRecoveryAlert && (
                <div className="mb-4">
                  <RecoveryCard
                    compact
                    recovery={recovery}
                    loadError={recoveryLoadError}
                    loading={recoveryLoading}
                    retrying={recoveryRetrying}
                    retryError={recoveryError}
                    focusedAction={notifFocus === 0 ? "retry" : null}
                    onRetry={() => void retryRecovery()}
                    onReload={() => void refreshRecovery()}
                  />
                </div>
              )}

              {recentNotices.length > 0 ? (
                <div className="mb-4 space-y-2.5">
                  {recentNotices.map((n) => (
                    <div
                      key={n.id}
                      className="rounded-[14px] border border-white/8 bg-white/[.04] px-4 py-3 text-left"
                    >
                      <div className="truncate text-[17px] font-medium text-white/90">{n.title}</div>
                      {n.body && <div className="mt-0.5 line-clamp-2 text-[14px] text-white/55">{n.body}</div>}
                    </div>
                  ))}
                </div>
              ) : (
                !hasRecoveryAlert && (
                  <div className="mb-4 rounded-[14px] bg-white/[.04] px-5 py-6 text-center text-[17px] text-white/55">
                    当前没有新的系统通知
                  </div>
                )
              )}

              <button
                onMouseEnter={() => setNotifFocus(hasRecoveryAlert ? 1 : 0)}
                onClick={() => {
                  setNotifOpen(false);
                  nav.go("notifications");
                }}
                className={`ms-btn h-[52px] w-full text-[18px] ${
                  notifFocus === (hasRecoveryAlert ? 1 : 0) ? "is-focus" : ""
                }`}
              >
                打开全部通知
              </button>
            </motion.div>
          </>
        )}
      </AnimatePresence>

      {/* Fullscreen screenshot gallery */}
      <AnimatePresence>
        {gallery !== null && galleryImages[gallery] && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="absolute inset-0 z-30 flex flex-col items-center justify-center bg-black/75 backdrop-blur-md"
          >
            <AnimatePresence mode="wait">
              <motion.div
                key={gallery}
                initial={{ opacity: 0, scale: 0.97 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.25 }}
                className="flex max-h-[820px] max-w-[1560px] items-center justify-center"
              >
                <SmartImg
                  srcs={[galleryImages[gallery]]}
                  className="max-h-[820px] max-w-[1560px] rounded-[18px] object-contain shadow-2xl"
                />
              </motion.div>
            </AnimatePresence>
            <div className="mt-8 flex gap-3">
              {galleryImages.map((_, i) => (
                <span
                  key={i}
                  className="h-1.5 rounded-full bg-white"
                  style={{ width: i === gallery ? 36 : 10, opacity: i === gallery ? 1 : 0.4, transition: "all 200ms" }}
                />
              ))}
            </div>
            <HintBar items={[{ g: "dpad", label: "切换" }, { g: "circle", label: "关闭" }]} />
          </motion.div>
        )}
      </AnimatePresence>

      {/* Close running game dialog */}
      <AnimatePresence>
        {closing && game && session.sessionId && (
          <Dialog
            key="close-game"
            title={`关闭《${game.title}》？`}
            body="未保存的游戏进度可能会丢失。"
            initial={1}
            onCancel={() => setClosing(false)}
            buttons={[
              {
                label: "关闭游戏",
                tone: "danger",
                delay: 1500,
                run: () => {
                  const sid = session.sessionId!;
                  setClosing(false);
                  void api.sessionCloseGame(sid, false);
                },
              },
              { label: "取消", run: () => setClosing(false) },
            ]}
          />
        )}
      </AnimatePresence>

      {/* Fullscreen dual-column Notes Editor bound strictly to viewed game A */}
      <AnimatePresence>
        {notesOpen && game && (
          <NotesSheet
            key={game.id}
            game={game}
            backgroundGame={runningGame && !isRunning ? runningGame.title : undefined}
            onSaved={(raw) => setNotesCache((prev) => ({ ...prev, [game.id]: raw }))}
            onClose={() => setNotesOpen(false)}
          />
        )}
      </AnimatePresence>

      {/* Network quick-switch sheet */}
      <AnimatePresence>
        {netSheetOpen && (
          <NetworkSheet
            key="home-network-sheet"
            status={netStatus}
            fallbackOnline={snapshot.online}
            onStatusChange={setNetStatus}
            onClose={() => setNetSheetOpen(false)}
            placement="center"
          />
        )}
      </AnimatePresence>

      {/* News reader modal */}
      <AnimatePresence>
        {newsOpen && game && (
          <NewsReader
            key={`news-${game.id}`}
            game={game}
            news={newsCache[game.id] ?? null}
            loading={Boolean(newsLoading[game.id])}
            refreshing={Boolean(newsLoading[game.id] && newsCache[game.id])}
            error={newsError[game.id] ?? null}
            onRefresh={() => ensureNewsLoaded(game.id, true)}
            onClose={() => setNewsOpen(false)}
          />
        )}
      </AnimatePresence>

      {/* DLC browser modal */}
      <AnimatePresence>
        {dlcOpen && game && (
          <DlcSheet
            key={`dlc-${game.id}`}
            game={game}
            dlc={dlcCache[game.id] ?? null}
            loading={Boolean(dlcLoading[game.id])}
            refreshing={Boolean(dlcLoading[game.id] && dlcCache[game.id])}
            error={dlcError[game.id] ?? null}
            onRefresh={() => ensureDlcLoaded(game.id, true)}
            onClose={() => setDlcOpen(false)}
          />
        )}
      </AnimatePresence>

      {/* Bottom-right HintBar */}
      {!hideUi && !anyModalOpen && !bootActive && (
        <HintBar
          items={
            zone === "hub"
              ? [
                  { g: "cross", label: "打开" },
                  { g: "circle", label: "返回" },
                ]
              : game
                ? [
                    ...(onBackToLibrary ? [{ g: "circle" as const, label: "返回游戏库" }] : []),
                    { g: "cross", label: game.installed ? "开始" : "安装" },
                    { g: "triangle", label: "奖杯" },
                    { g: "options", label: "更多" },
                    { g: "dpad", label: "向下 · 游戏主页" },
                  ]
                : [{ g: "cross", label: "打开" }]
          }
          className={inHub ? "" : "opacity-80"}
        />
      )}
    </div>
  );
}

function FallbackCover({ g }: { g: GameView }) {
  return (
    <div
      className="flex h-full w-full items-end p-3 text-[15px] font-semibold leading-tight"
      style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}
    >
      {g.title}
    </div>
  );
}
