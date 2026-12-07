import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  BatteryCharging,
  BatteryFull,
  BatteryLow,
  BatteryMedium,
  Bell,
  Camera,
  Download,
  Gamepad2,
  Gauge,
  Home,
  LayoutGrid,
  Moon,
  NotebookPen,
  Power,
  Vibrate,
  Volume2,
  Wifi,
  WifiOff,
} from "lucide-react";
import { SmartImg } from "./SmartImg";
import { TrophyIcon } from "./TrophyIcon";
import { Dialog, Menu } from "./Dialog";
import { OptionValue, stepOption, type OptionSpec } from "./Options";
import { Keyboard } from "./Keyboard";
import { NetworkSheet } from "./NetworkSheet";
import {
  api,
  formatBattery,
  onInvalidatedDomain,
  TRANSPORT_LABEL,
  useAppSnapshot,
  type AudioDevicesView,
  type ControllerBattery,
  type ControllerDevice,
  type NavigationTarget,
  type NetworkStatusView,
  type PerfLevel,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import { SOURCE_NAME, trophyPct } from "../screens/HomeInfo";

const ICONS = [
  { k: "home", label: "主页", icon: Home },
  { k: "library", label: "游戏库", icon: LayoutGrid },
  { k: "capture", label: "截图", icon: Camera },
  { k: "notices", label: "通知", icon: Bell },
  { k: "downloads", label: "下载", icon: Download },
  { k: "pad", label: "手柄", icon: Gamepad2 },
  { k: "audio", label: "音频", icon: Volume2 },
  { k: "perf", label: "性能", icon: Gauge },
  { k: "network", label: "网络", icon: Wifi },
  { k: "night", label: "夜间", icon: Moon },
  { k: "power", label: "电源", icon: Power },
] as const;

type IconKey = (typeof ICONS)[number]["k"];
type CardKey = "game" | "notices" | "downloads" | "trophies" | "notes";
const CARDS: CardKey[] = ["game", "notices", "downloads", "trophies", "notes"];

function BatteryIcon({ b }: { b: ControllerBattery }) {
  if (b.kind === "level" && b.level === "wired") return <BatteryCharging size={18} />;
  const { pct } = formatBattery(b);
  if (pct !== null && pct <= 25) return <BatteryLow size={18} className="text-amber-300" />;
  if (pct !== null && pct >= 80) return <BatteryFull size={18} />;
  return <BatteryMedium size={18} />;
}

function formatSessionClock(startedAt: string | null): string {
  if (!startedAt) return "00:00";
  const t = new Date(startedAt).getTime();
  if (Number.isNaN(t)) return "00:00";
  const sec = Math.max(0, Math.floor((Date.now() - t) / 1000));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export interface ControlCenterProps {
  onClose: (skipModeReset?: boolean) => void;
  onPower: () => void;
  disabled?: boolean;
}

/** Overlay Control Center: session management, real-time notes, 1P-4P controllers, audio quick panel. */
export function ControlCenter({ onClose, onPower, disabled = false }: ControlCenterProps) {
  const snapshot = useAppSnapshot();
  const { s, set } = useSettings();
  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";

  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const sessionGame = session.gameId ? gamesById.get(session.gameId) ?? null : null;
  const fallbackGame = useMemo(() => {
    if (sessionGame) return sessionGame;
    const sorted = [...snapshot.games].sort((a, b) =>
      (b.lastPlayedAt ?? "").localeCompare(a.lastPlayedAt ?? ""),
    );
    return sorted[0] ?? null;
  }, [sessionGame, snapshot.games]);

  const game = sessionGame ?? fallbackGame;
  const canUseNotes = Boolean(sessionActive && session.sessionId && sessionGame);

  const [zone, setZone] = useState<"cards" | "icons">(sessionActive ? "cards" : "icons");
  const [c, setC] = useState(0);
  const [ic, setIc] = useState(0);
  const [pop, setPop] = useState<null | "pad" | "audio" | "perf" | "network">(null);
  const [pr, setPr] = useState(0);
  const [dir, setDir] = useState(1);
  const [menu, setMenu] = useState(false);
  const [dialog, setDialog] = useState<null | "close" | "force">(null);
  const [forceWaitMs, setForceWaitMs] = useState(2000);
  const [forceKey, setForceKey] = useState(0);
  const [noteText, setNoteText] = useState("");
  const [noteDraft, setNoteDraft] = useState("");
  const [kbOpen, setKbOpen] = useState(false);
  const [audio, setAudio] = useState<AudioDevicesView | null>(null);
  const [audioSwitchFailed, setAudioSwitchFailed] = useState(false);
  const audioLoadSeqRef = useRef(0);
  const audioSwitchRef = useRef({ seq: 0, pendingId: null as string | null });
  const [netStatus, setNetStatus] = useState<NetworkStatusView | null>(null);
  const [rumblingId, setRumblingId] = useState<string | null>(null);
  const [capturing, setCapturing] = useState(false);
  const [flash, setFlash] = useState(0);
  const [, tick] = useState(0);

  useEffect(() => {
    const id = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(id);
  }, []);

  // Load real-time notes only when an active game session is running (overlay ACL requires matching session).
  const loadNote = useCallback(async () => {
    if (!canUseNotes || !sessionGame) {
      setNoteText("");
      return;
    }
    try {
      const res = await api.notesGet(sessionGame.id);
      setNoteText(res.data ?? "");
    } catch {
      // Surface only on explicit save; ignore transient read failure
    }
  }, [canUseNotes, sessionGame]);

  useEffect(() => {
    if (!canUseNotes) setKbOpen(false);
  }, [canUseNotes]);

  useEffect(() => {
    void loadNote();
    return onInvalidatedDomain("notes", () => void loadNote());
  }, [loadNote]);

  // Load real audio devices for header & quick audio popover.
  const loadAudio = useCallback(async () => {
    const seq = ++audioLoadSeqRef.current;
    try {
      const res = await api.audioListDevices();
      if (seq === audioLoadSeqRef.current) setAudio(res.data);
    } catch {
      // Handled by bridge
    }
  }, []);

  useEffect(() => {
    void loadAudio();
    return onInvalidatedDomain("audio", () => void loadAudio());
  }, [loadAudio]);

  const loadNetwork = useCallback(async () => {
    const res = await api.networkGetStatus({ silent: true }).catch(() => null);
    if (res) setNetStatus(res.data);
  }, []);

  useEffect(() => {
    void loadNetwork();
    return onInvalidatedDomain("network", () => void loadNetwork());
  }, [loadNetwork]);

  const connectedPads = useMemo(
    () =>
      snapshot.controllers
        .filter((ctrl) => ctrl.connected)
        .sort((a, b) => a.playerSlot - b.playerSlot),
    [snapshot.controllers],
  );
  const primaryPad = connectedPads[0] ?? null;

  const activeDownload =
    snapshot.downloads.find((d) => d.status === "downloading") ?? snapshot.downloads[0] ?? null;
  const activeDownloadGame = activeDownload ? gamesById.get(activeDownload.gameId) ?? null : null;

  const activeAudioDevices = useMemo(() => {
    if (!audio?.devices.length) return [];
    const available = audio.devices.filter((d) => d.available);
    return available.length > 0 ? available : audio.devices;
  }, [audio]);

  const currentAudioDevice = useMemo(() => {
    if (!audio) return null;
    return (
      (audio.outputDeviceId ? audio.devices.find((d) => d.deviceId === audio.outputDeviceId) : undefined) ??
      activeAudioDevices.find((d) => d.isDefault) ??
      activeAudioDevices[0] ??
      null
    );
  }, [audio, activeAudioDevices]);

  const navigateMain = async (target: NavigationTarget) => {
    try {
      await api.navigationOpenScreen(target);
      onClose(true);
    } catch {
      // Normalized error toast shown by bridge
    }
  };

  const focusBackToGame = async () => {
    setMenu(false);
    try {
      await api.sessionFocusGame();
      await api.presentationSetMode("game_foreground");
      onClose(true);
    } catch {
      // Error surfaced by bridge
    }
  };

  const requestForceClose = async () => {
    setMenu(false);
    if (!session.sessionId) return;
    try {
      const res = await api.sessionCloseGame(session.sessionId, true);
      if (res.data.status === "force_wait") {
        const notBeforeMs = new Date(res.data.notBefore).getTime();
        const remain = Number.isNaN(notBeforeMs) ? 2000 : Math.max(0, notBeforeMs - Date.now());
        setForceWaitMs(remain);
        setForceKey((k) => k + 1);
        setDialog("force");
        return;
      }
      setDialog(null);
      await api.presentationSetMode("lobby");
      onClose(true);
      if (sessionGame) {
        toast.push({
          kind: "info",
          title: "已强制关闭游戏",
          body: sessionGame.title,
        });
      }
    } catch {
      // Error surfaced by bridge
    }
  };

  const doCloseGame = async (force: boolean) => {
    if (!session.sessionId) return;
    try {
      const res = await api.sessionCloseGame(session.sessionId, force);
      if (res.data.status === "force_wait") {
        const notBeforeMs = new Date(res.data.notBefore).getTime();
        const remain = Number.isNaN(notBeforeMs) ? 1500 : Math.max(500, notBeforeMs - Date.now());
        setForceWaitMs(remain);
        setForceKey((k) => k + 1);
        toast.push({ kind: "info", title: "请稍候再次确认强制关闭" });
        return;
      }
      setDialog(null);
      await api.presentationSetMode("lobby");
      onClose(true);
      if (game) {
        toast.push({
          kind: "info",
          title: force ? "已强制关闭游戏" : "已请求关闭游戏",
          body: game.title,
        });
      }
    } catch {
      // Error surfaced by bridge
    }
  };

  const openPlatformOverlay = async () => {
    setMenu(false);
    const kind = game?.source === "steam" ? "steam" : "game_bar";
    try {
      await api.sessionOpenPlatformOverlay(kind);
      await api.presentationSetMode("game_foreground");
      onClose(true);
    } catch {
      // Error surfaced by bridge
    }
  };

  const testRumble = async (ctrl: ControllerDevice) => {
    setRumblingId(ctrl.deviceId);
    sfx.confirm();
    try {
      await api.gamepadTestRumble(ctrl.deviceId, 0.75);
      toast.push({ kind: "info", title: `已触发 ${ctrl.playerSlot}P 震动测试`, body: ctrl.name });
    } catch {
      // Error surfaced by bridge
    } finally {
      window.setTimeout(() => setRumblingId((id) => (id === ctrl.deviceId ? null : id)), 600);
    }
  };

  // Build audio popover rows dynamically from real audio devices.
  const audioScalarPct = useMemo(() => {
    if (audio && audio.scalar !== null) return Math.round(audio.scalar * 100);
    return s.volume;
  }, [audio, s.volume]);

  const audioRows = useMemo(() => {
    const devOpts =
      activeAudioDevices.length > 0
        ? activeAudioDevices.map((d) => ({ v: d.deviceId, label: d.name }))
        : [{ v: "", label: "默认输出设备" }];
    const rows: {
      id: "output" | "volume" | "mono" | "os_sound";
      label: string;
      spec: OptionSpec;
      value: unknown;
    }[] = [
      {
        id: "output",
        label: "输出设备",
        spec: { type: "choice", options: devOpts },
        value: currentAudioDevice?.deviceId ?? devOpts[0].v,
      },
      {
        id: "volume",
        label: "音量",
        spec: { type: "slider", min: 0, max: 100, step: 5, unit: "%" },
        value: audioScalarPct,
      },
      {
        id: "mono",
        label: "单声道音频",
        spec: { type: "toggle" },
        value: s.monoAudio,
      },
    ];
    if ((audio && !audio.outputSwitchable) || audioSwitchFailed) {
      rows.push({
        id: "os_sound",
        label: "打开 Windows 声音设置",
        spec: { type: "action" },
        value: null,
      });
    }
    return rows;
  }, [audio, activeAudioDevices, currentAudioDevice, audioScalarPct, audioSwitchFailed, s.monoAudio]);

  useEffect(() => {
    if (pop === "audio") setPr((prev) => Math.min(prev, Math.max(0, audioRows.length - 1)));
  }, [pop, audioRows.length]);

  const applyAudioRow = async (row: (typeof audioRows)[number], d: number) => {
    if (row.id === "os_sound") {
      sfx.confirm();
      void api.systemOpenOsSettings("sound").catch(() => {});
      return;
    }
    const next = stepOption(row.spec, row.value, d);
    if (next === undefined) return;
    if (row.id === "output") {
      if (audio && !audio.outputSwitchable) {
        toast.push({
          kind: "info",
          title: "当前设备不支持切换输出",
          body: audio.unavailableReason ?? "请在 Windows 声音设置中更改",
        });
        return;
      }
      const id = String(next);
      if (!id || id === currentAudioDevice?.deviceId || id === audioSwitchRef.current.pendingId) return;
      const picked = audio?.devices.find((item) => item.deviceId === id);
      const seq = ++audioSwitchRef.current.seq;
      audioSwitchRef.current.pendingId = id;
      try {
        await api.audioSetOutput(id);
        if (seq !== audioSwitchRef.current.seq) return;
        setAudioSwitchFailed(false);
        setAudio((prev) =>
          prev
            ? { ...prev, outputDeviceId: id, devices: prev.devices.map((item) => ({ ...item, isDefault: item.deviceId === id })) }
            : prev,
        );
        await loadAudio();
        if (seq === audioSwitchRef.current.seq) {
          toast.push({ kind: "info", title: "已切换音频输出", body: picked?.name ?? undefined });
        }
      } catch {
        if (seq === audioSwitchRef.current.seq) setAudioSwitchFailed(true);
      } finally {
        if (audioSwitchRef.current.pendingId === id) audioSwitchRef.current.pendingId = null;
      }
      return;
    }
    if (row.id === "volume") {
      const pct = Number(next);
      const scalar = Math.max(0, Math.min(1, pct / 100));
      setAudio((prev) => (prev ? { ...prev, scalar } : prev));
      await Promise.allSettled([api.audioSetVolume(scalar, s.monoAudio), set("volume", pct)]);
      return;
    }
    if (row.id === "mono") {
      const mono = Boolean(next);
      const scalar = Math.max(0, Math.min(1, audioScalarPct / 100));
      await Promise.allSettled([api.audioSetVolume(scalar, mono), set("monoAudio", mono)]);
    }
  };

  // Pad popover rows: 1 row per connected controller (rumble test) + vibration toggle.
  const padRowCount = connectedPads.length + 1;
  const perfSpec: OptionSpec = useMemo(
    () => ({
      type: "choice",
      options: [
        { v: "off", label: "关闭" },
        { v: "fps", label: "仅帧率" },
        { v: "standard", label: "标准" },
        { v: "detail", label: "详细" },
      ],
    }),
    [],
  );

  const takeScreenshot = async () => {
    if (capturing) return;
    setPop(null);
    setMenu(false);
    setCapturing(true);
    // Let the drawer hide for one paint frame before invoking backend capture mask.
    await new Promise<void>((resolve) => window.requestAnimationFrame(() => resolve()));
    try {
      await api.capturesTakeScreenshot();
      setCapturing(false);
      setFlash((n) => n + 1);
      sfx.confirm();
    } catch {
      setCapturing(false);
    }
  };

  const runIcon = (k: IconKey) => {
    if (k === "capture") {
      void takeScreenshot();
      return;
    }
    if (k === "perf") {
      sfx.open();
      setPop("perf");
      setPr(0);
      return;
    }
    if (k === "pad") {
      sfx.open();
      setPop("pad");
      setPr(0);
      return;
    }
    if (k === "audio") {
      sfx.open();
      void loadAudio();
      setPop("audio");
      setPr(0);
      return;
    }
    if (k === "home") {
      sfx.confirm();
      void navigateMain({ screen: "home" });
      return;
    }
    if (k === "library") {
      sfx.confirm();
      void navigateMain({ screen: "library" });
      return;
    }
    if (k === "notices") {
      sfx.confirm();
      void navigateMain({ screen: "notifications" });
      return;
    }
    if (k === "downloads") {
      sfx.confirm();
      void navigateMain({ screen: "downloads" });
      return;
    }
    if (k === "network") {
      sfx.open();
      void loadNetwork();
      setPop("network");
      setPr(0);
      return;
    }
    if (k === "night") {
      sfx.toggle(!s.night);
      void set("night", !s.night);
      return;
    }
    if (k === "power") {
      sfx.open();
      onPower();
    }
  };

  const runCard = (k: CardKey) => {
    sfx.confirm();
    if (k === "game") {
      if (sessionActive && sessionGame) {
        setMenu(true);
      } else {
        void navigateMain({ screen: "home", gameId: game?.id });
      }
      return;
    }
    if (k === "notices") {
      void navigateMain({ screen: "notifications" });
      return;
    }
    if (k === "downloads") {
      void navigateMain({ screen: "downloads" });
      return;
    }
    if (k === "trophies") {
      void navigateMain({ screen: "trophies", gameId: game?.id });
      return;
    }
    if (k === "notes") {
      if (!canUseNotes || !sessionGame) {
        toast.push({ kind: "info", title: "启动游戏后可在此记录实时笔记" });
        return;
      }
      setNoteDraft(noteText);
      setKbOpen(true);
    }
  };

  useActions(
    (a) => {
      if (a === "quick" || (a === "back" && !pop)) {
        sfx.back();
        onClose();
        return;
      }
      if (pop === "audio") {
        const row = audioRows[pr];
        if (a === "up") pr > 0 ? (sfx.move("up"), setPr(pr - 1)) : sfx.edge();
        if (a === "down") pr < audioRows.length - 1 ? (sfx.move("down"), setPr(pr + 1)) : sfx.edge();
        if ((a === "confirm" || ((a === "left" || a === "right") && row?.spec.type !== "action")) && row) {
          const d = a === "left" ? -1 : 1;
          setDir(d);
          void applyAudioRow(row, d);
        }
        if (a === "back") {
          sfx.back();
          setPop(null);
        }
        return;
      }
      if (pop === "perf") {
        if (a === "left" || a === "right" || a === "confirm") {
          const d = a === "left" ? -1 : 1;
          setDir(d);
          const next = stepOption(perfSpec, s.perfOverlay, d);
          if (next !== undefined) void api.perfSetLevel(next as PerfLevel).catch(() => {});
        }
        if (a === "back") {
          sfx.back();
          setPop(null);
        }
        return;
      }
      if (pop === "pad") {
        if (a === "up") pr > 0 ? (sfx.move("up"), setPr(pr - 1)) : sfx.edge();
        if (a === "down") pr < padRowCount - 1 ? (sfx.move("down"), setPr(pr + 1)) : sfx.edge();
        if (a === "confirm" || a === "left" || a === "right") {
          if (pr < connectedPads.length) {
            if (a === "confirm") void testRumble(connectedPads[pr]);
          } else {
            sfx.toggle(!s.vibration);
            void set("vibration", !s.vibration);
          }
        }
        if (a === "back") {
          sfx.back();
          setPop(null);
        }
        return;
      }
      if (zone === "cards") {
        if (a === "left") c > 0 ? (sfx.move("left"), setC(c - 1)) : sfx.edge();
        if (a === "right") c < CARDS.length - 1 ? (sfx.move("right"), setC(c + 1)) : sfx.edge();
        if (a === "down") {
          sfx.move("down");
          setZone("icons");
        }
        if (a === "confirm") runCard(CARDS[c]);
        if (a === "power") {
          sfx.open();
          onPower();
        }
        return;
      }
      if (a === "left") ic > 0 ? (sfx.move("left"), setIc(ic - 1)) : sfx.edge();
      if (a === "right") ic < ICONS.length - 1 ? (sfx.move("right"), setIc(ic + 1)) : sfx.edge();
      if (a === "up") {
        sfx.move("up");
        setZone("cards");
      }
      if (a === "confirm") runIcon(ICONS[ic].k);
      if (a === "power") {
        sfx.open();
        onPower();
      }
    },
    !menu && !dialog && !kbOpen && !disabled && !capturing && pop !== "network",
  );

  const renderCard = (k: CardKey, w: number, children: ReactNode) => {
    const f = zone === "cards" && CARDS[c] === k && !pop && !disabled;
    return (
      <div
        key={k}
        onClick={() => {
          setZone("cards");
          setC(CARDS.indexOf(k));
          runCard(k);
        }}
        className={`relative h-[232px] flex-none cursor-pointer rounded-[20px] border border-white/10 p-5 ${f ? "pop" : ""}`}
        style={{
          width: w,
          background: f ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.06)",
          ["--r" as string]: "20px",
        }}
      >
        {children}
        {f && <span className="focus-ring" style={{ inset: -7 }} />}
      </div>
    );
  };

  const cardLabel = (icon: ReactNode, t: string, extra?: ReactNode) => (
    <div className="flex items-center gap-2 text-[15px] text-white/60">
      {icon}
      {t}
      {extra}
    </div>
  );

  const dlPct =
    activeDownload &&
    activeDownload.totalBytes &&
    activeDownload.totalBytes > 0 &&
    activeDownload.downloadedBytes !== null
      ? Math.max(0, Math.min(100, Math.round((activeDownload.downloadedBytes / activeDownload.totalBytes) * 100)))
      : null;

  const dlSpeedMb =
    activeDownload?.bytesPerSecond !== null && activeDownload?.bytesPerSecond !== undefined
      ? (activeDownload.bytesPerSecond / (1024 * 1024)).toFixed(1)
      : null;

  return (
    <motion.div
      className="absolute inset-0 z-[65]"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.2 }}
    >
      <AnimatePresence>
        {flash > 0 && (
          <motion.div
            key={flash}
            className="pointer-events-none absolute inset-0 z-[95] bg-white"
            initial={{ opacity: 0.85 }}
            animate={{ opacity: 0 }}
            transition={{ duration: 0.45 }}
          />
        )}
      </AnimatePresence>
      <motion.div
        className="absolute inset-0"
        animate={{ opacity: capturing ? 0 : 1 }}
        transition={{ duration: capturing ? 0.05 : 0.2 }}
      >
      <div className="absolute inset-0 bg-black/45" onClick={() => onClose()} />
      <motion.div
        initial={{ y: 540 }}
        animate={{ y: 0 }}
        exit={{ y: 540 }}
        transition={{ duration: 0.3, ease: [0.2, 0.7, 0.2, 1] }}
        className="blur-surface absolute inset-x-0 bottom-0 h-[520px] border-t border-white/10 px-[96px] pt-7"
        style={{ background: "rgba(14,17,25,.94)", backdropFilter: "blur(28px)" }}
      >
        {/* Header */}
        <div className="flex items-center justify-between">
          <div className="text-[24px] font-medium">控制中心</div>
          <div className="flex items-center gap-6 text-[16px] text-white/65">
            {primaryPad ? (
              <span className="flex items-center gap-2">
                <BatteryIcon b={primaryPad.battery} />
                {primaryPad.playerSlot}P {primaryPad.name} · {formatBattery(primaryPad.battery).text}
                {connectedPads.length > 1 ? ` (+${connectedPads.length - 1})` : ""}
              </span>
            ) : (
              <span className="flex items-center gap-2 text-white/45">
                <Gamepad2 size={18} /> 未连接手柄
              </span>
            )}
            <span className="max-w-[260px] truncate">
              {currentAudioDevice ? `${currentAudioDevice.name} · ${audioScalarPct}%` : `音量 ${audioScalarPct}%`}
            </span>
            <span className="flex max-w-[220px] items-center gap-1.5">
              {snapshot.online ? <Wifi size={18} className="flex-none" /> : <WifiOff size={18} className="flex-none text-amber-300" />}
              <span className="truncate">
                {netStatus?.connectionKind === "wifi" && netStatus.activeWifiSsid
                  ? netStatus.activeWifiSsid
                  : netStatus?.connectionKind === "ethernet"
                    ? "有线"
                    : snapshot.online
                      ? "在线"
                      : "离线"}
              </span>
            </span>
            <span className="tabular text-white/90">
              {new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })}
            </span>
          </div>
        </div>

        {/* Cards Row */}
        <div className="mt-5 flex gap-5">
          {renderCard(
            "game",
            450,
            sessionActive && sessionGame ? (
              <div className="flex h-full gap-5">
                <SmartImg
                  srcs={[sessionGame.media.cover, sessionGame.media.hero]}
                  className="h-full w-[124px] flex-none rounded-[12px] object-cover"
                  fallback={
                    <div className="flex h-full w-[124px] flex-none items-center justify-center rounded-[12px] bg-white/10 px-2 text-center text-[15px] font-medium">
                      {sessionGame.title}
                    </div>
                  }
                />
                <div className="flex min-w-0 flex-1 flex-col">
                  {cardLabel(
                    <span className="h-2 w-2 rounded-full bg-emerald-400" />,
                    session.lifecycle === "running"
                      ? "正在游玩"
                      : session.lifecycle === "launcher_transition"
                        ? "启动器过渡中"
                        : "正在启动",
                  )}
                  <div className="mt-2 line-clamp-2 text-[21px] font-medium leading-snug">
                    {sessionGame.title}
                  </div>
                  <div className="tabular mt-auto text-[28px] font-light">
                    {formatSessionClock(session.startedAt)}
                  </div>
                  <div className="text-[14px] text-white/45">✕ 返回 / 关闭 / 平台覆盖层</div>
                </div>
              </div>
            ) : (
              <div className="flex h-full gap-5">
                {game ? (
                  <SmartImg
                    srcs={[game.media.cover, game.media.hero]}
                    className="h-full w-[124px] flex-none rounded-[12px] object-cover opacity-80"
                    fallback={
                      <div className="flex h-full w-[124px] flex-none items-center justify-center rounded-[12px] bg-white/10 px-2 text-center text-[15px]">
                        {game.title}
                      </div>
                    }
                  />
                ) : (
                  <div className="flex h-full w-[124px] flex-none items-center justify-center rounded-[12px] bg-white/[.06] text-white/35">
                    <Gamepad2 size={36} />
                  </div>
                )}
                <div className="flex min-w-0 flex-1 flex-col">
                  {cardLabel(<span className="h-2 w-2 rounded-full bg-white/40" />, "没有运行中的游戏")}
                  <div className="mt-2 line-clamp-2 text-[21px] font-medium leading-snug">
                    {game ? game.title : "前往主页选择游戏"}
                  </div>
                  <div className="mt-auto text-[15px] text-white/55">✕ 返回主页启动游戏</div>
                </div>
              </div>
            ),
          )}

          {renderCard(
            "notices",
            310,
            <div className="flex h-full flex-col">
              {cardLabel(
                <Bell size={16} />,
                "通知",
                snapshot.unreadNoticeCount > 0 ? (
                  <span className="ml-1 rounded-full bg-[color:var(--glow)] px-2 text-[12px] font-semibold text-black">
                    {snapshot.unreadNoticeCount}
                  </span>
                ) : null,
              )}
              <div className="mt-4 text-[20px] font-medium">
                {snapshot.unreadNoticeCount > 0 ? `${snapshot.unreadNoticeCount} 条未读消息` : "暂无未读通知"}
              </div>
              <div className="mt-1.5 text-[15px] text-white/50">
                {snapshot.online ? "成就、下载与系统提示会在此汇总" : "离线期间的通知将在联网后同步"}
              </div>
              <div className="mt-auto text-[14px] text-white/45">✕ 打开通知中心</div>
            </div>,
          )}

          {renderCard(
            "downloads",
            310,
            <div className="flex h-full flex-col">
              {cardLabel(<Download size={16} />, "下载")}
              {activeDownload ? (
                <>
                  <div className="mt-3 line-clamp-2 text-[19px] leading-snug">
                    {activeDownloadGame?.title ?? activeDownload.gameId}
                  </div>
                  <div className="text-[14px] text-white/50">
                    {activeDownload.kind === "update" ? "更新" : "安装"}
                    {activeDownloadGame ? ` · ${SOURCE_NAME[activeDownloadGame.source]}` : ""}
                  </div>
                  <div className="mt-auto h-[5px] overflow-hidden rounded-full bg-white/12">
                    <div className="h-full rounded-full bg-white" style={{ width: `${dlPct ?? 0}%` }} />
                  </div>
                  <div className="tabular mt-2 text-[14px] text-white/55">
                    {activeDownload.status === "paused"
                      ? "已暂停"
                      : `${dlPct ?? 0}%${dlSpeedMb ? ` · ${dlSpeedMb} MB/s` : ""}`}
                  </div>
                </>
              ) : (
                <>
                  <div className="mt-4 text-[18px] text-white/55">没有进行中的下载</div>
                  <div className="mt-auto text-[14px] text-white/45">✕ 打开下载与存储</div>
                </>
              )}
            </div>,
          )}

          {renderCard(
            "trophies",
            270,
            <div className="flex h-full flex-col">
              {cardLabel(<TrophyIcon tier="gold" size={18} />, "奖杯")}
              <div className="tabular mt-3 text-[40px] font-semibold leading-none">
                {game?.trophyProgress && game.trophyProgress.total > 0 ? `${trophyPct(game)}%` : "—"}
              </div>
              <div className="mt-1 text-[14px] text-white/50">
                {game?.trophyProgress && game.trophyProgress.total > 0
                  ? `${game.trophyProgress.unlocked}/${game.trophyProgress.total}`
                  : "暂无奖杯数据"}
              </div>
              <div className="mt-auto h-[5px] overflow-hidden rounded-full bg-white/12">
                <div
                  className="h-full rounded-full"
                  style={{ width: `${game ? trophyPct(game) : 0}%`, background: "var(--glow)" }}
                />
              </div>
            </div>,
          )}

          {renderCard(
            "notes",
            308,
            <div className="flex h-full flex-col">
              {cardLabel(<NotebookPen size={16} />, "实时笔记")}
              <p className="mt-3 line-clamp-4 whitespace-pre-wrap text-[15px] leading-relaxed text-white/80">
                {canUseNotes
                  ? noteText.trim() || "按 ✕ 为当前游戏记录备忘、攻略要点或按键提示…"
                  : "启动游戏后可在此记录实时笔记"}
              </p>
              <div className="mt-auto text-[14px] text-white/45">
                {canUseNotes ? "✕ 使用拼音键盘编辑" : "运行游戏后可用"}
              </div>
            </div>,
          )}
        </div>

        {/* Bottom Icon Row */}
        <div className="mt-8 flex justify-center gap-7">
          {ICONS.map((it, idx) => {
            const f = zone === "icons" && ic === idx && !disabled;
            const Icon = it.k === "network" && !snapshot.online ? WifiOff : it.icon;
            const active =
              (it.k === "night" && s.night) ||
              (it.k === "perf" && s.perfOverlay !== "off") ||
              (it.k === "pad" && connectedPads.length > 0) ||
              (it.k === "network" && snapshot.online);
            return (
              <div key={it.k} className="relative flex w-[82px] flex-col items-center gap-2.5">
                <button
                  onClick={() => {
                    setZone("icons");
                    setIc(idx);
                    runIcon(it.k);
                  }}
                  className="flex flex-col items-center gap-2.5"
                >
                  <motion.span
                    animate={{ scale: f ? 1.08 : 1 }}
                    className="relative flex h-[68px] w-[68px] items-center justify-center rounded-full"
                    style={{
                      background: f
                        ? "#fff"
                        : active
                          ? "color-mix(in srgb, var(--glow) 32%, rgba(255,255,255,.1))"
                          : "rgba(255,255,255,.1)",
                      color: f ? "#000" : "#fff",
                    }}
                  >
                    <Icon size={27} strokeWidth={1.8} />
                    {it.k === "notices" && snapshot.unreadNoticeCount > 0 && (
                      <span className="absolute right-1.5 top-1.5 h-3 w-3 rounded-full bg-[color:var(--glow)]" />
                    )}
                    {it.k === "downloads" && activeDownload?.status === "downloading" && (
                      <span className="absolute right-1.5 top-1.5 h-3 w-3 rounded-full bg-emerald-400" />
                    )}
                    {it.k === "pad" && connectedPads.length > 0 && (
                      <span className="tabular absolute -right-1 -top-1 flex h-[22px] min-w-[22px] items-center justify-center rounded-full bg-white px-1 text-[12px] font-bold text-[#0b0d12]">
                        {connectedPads.length}
                      </span>
                    )}
                  </motion.span>
                  <span className="text-[14px]" style={{ color: f ? "#fff" : "rgba(255,255,255,.52)" }}>
                    {it.label}
                  </span>
                </button>

                {/* 1P-4P Multi-Controller Status & Rumble Popover */}
                <AnimatePresence>
                  {pop === "pad" && it.k === "pad" && (
                    <motion.div
                      initial={{ opacity: 0, y: 10, scale: 0.97 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: 8 }}
                      transition={{ duration: 0.18 }}
                      className="blur-surface absolute bottom-[112px] left-[-180px] z-20 w-[560px] rounded-[20px] border border-white/10 p-4 text-left shadow-2xl"
                      style={{ background: "rgba(24,28,40,.98)" }}
                    >
                      <div className="flex items-center justify-between px-3 pb-3 pt-1">
                        <span className="text-[16px] font-medium text-white/85">手柄状态（1P–4P）</span>
                        <span className="text-[13px] text-white/45">
                          已连接 {connectedPads.length} / 4 · 按 ✕ 测试震动
                        </span>
                      </div>

                      {connectedPads.length === 0 ? (
                        <div className="mx-2 mb-3 rounded-[14px] bg-white/[.05] px-4 py-5 text-center text-[16px] text-white/50">
                          暂未检测到已连接的手柄，支持 USB / 蓝牙 / XInput 即插即用
                        </div>
                      ) : (
                        <div className="space-y-2 pb-2">
                          {connectedPads.map((ctrl, rowIdx) => {
                            const bat = formatBattery(ctrl.battery);
                            const focused = pr === rowIdx;
                            const isRumbling = rumblingId === ctrl.deviceId;
                            return (
                              <div
                                key={ctrl.deviceId}
                                onClick={() => {
                                  setPr(rowIdx);
                                  void testRumble(ctrl);
                                }}
                                className="relative flex cursor-pointer items-center gap-4 rounded-[14px] px-4 py-3.5"
                                style={{
                                  background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.05)",
                                }}
                              >
                                <span className="flex h-[38px] w-[44px] flex-none items-center justify-center rounded-[10px] bg-white/12 text-[15px] font-bold">
                                  {ctrl.playerSlot}P
                                </span>
                                <div className="min-w-0 flex-1">
                                  <div className="truncate text-[17px] font-medium">{ctrl.name}</div>
                                  <div className="mt-0.5 flex items-center gap-2 text-[13px] text-white/55">
                                    <span>{TRANSPORT_LABEL[ctrl.transport]}</span>
                                    <span>·</span>
                                    <span>{bat.text}</span>
                                    {ctrl.transportDiagnostic && (
                                      <span className="truncate text-amber-300/90">
                                        · {ctrl.transportDiagnostic}
                                      </span>
                                    )}
                                  </div>
                                  {bat.pct !== null && (
                                    <div className="mt-2 h-[5px] overflow-hidden rounded-full bg-white/12">
                                      <div
                                        className="h-full rounded-full"
                                        style={{
                                          width: `${bat.pct}%`,
                                          background: bat.pct <= 20 ? "#fbbf24" : "#34d399",
                                        }}
                                      />
                                    </div>
                                  )}
                                </div>
                                <span
                                  className="flex flex-none items-center gap-1.5 rounded-full px-3 py-1.5 text-[14px] font-medium"
                                  style={{
                                    background: isRumbling
                                      ? "var(--glow)"
                                      : focused
                                        ? "#fff"
                                        : "rgba(255,255,255,.12)",
                                    color: isRumbling || focused ? "#0b0d12" : "#fff",
                                  }}
                                >
                                  <Vibrate size={15} />
                                  {isRumbling ? "震动中" : "测试震动"}
                                </span>
                              </div>
                            );
                          })}
                        </div>
                      )}

                      {/* Global Vibration Toggle Row */}
                      <div
                        onClick={() => {
                          setPr(connectedPads.length);
                          sfx.toggle(!s.vibration);
                          void set("vibration", !s.vibration);
                        }}
                        className="relative mt-1 flex cursor-pointer items-center justify-between rounded-[12px] px-4 py-3"
                        style={{
                          background:
                            pr === connectedPads.length ? "rgba(255,255,255,.14)" : "transparent",
                        }}
                      >
                        <span className="text-[17px]">手柄振动</span>
                        <OptionValue
                          spec={{ type: "toggle" }}
                          value={s.vibration}
                          dir={dir}
                          focused={pr === connectedPads.length}
                        />
                      </div>
                    </motion.div>
                  )}

                  {/* Audio Quick Panel Popover */}
                  {pop === "audio" && it.k === "audio" && (
                    <motion.div
                      initial={{ opacity: 0, y: 10, scale: 0.97 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: 8 }}
                      transition={{ duration: 0.18 }}
                      className="blur-surface absolute bottom-[112px] left-[-180px] z-20 w-[560px] rounded-[20px] border border-white/10 p-4 text-left shadow-2xl"
                      style={{ background: "rgba(24,28,40,.98)" }}
                    >
                      <div className="flex items-center justify-between px-3 pb-2 pt-1">
                        <span className="text-[16px] font-medium text-white/85">音频快调</span>
                        {audio?.outputSwitchable && (
                          <span className="rounded-full border border-emerald-400/35 bg-emerald-400/15 px-2.5 py-0.5 text-[12px] text-emerald-200">
                            原生直切
                          </span>
                        )}
                      </div>
                      {audioRows.map((row, rowIdx) => (
                        <div
                          key={row.id}
                          onClick={() => {
                            setPr(rowIdx);
                            setDir(1);
                            void applyAudioRow(row, 1);
                          }}
                          className="relative flex cursor-pointer items-center justify-between rounded-[12px] px-4 py-3"
                        >
                          {rowIdx === pr && (
                            <motion.span
                              layoutId="cc-audio-pop"
                              className="absolute inset-0 rounded-[12px] bg-white/12"
                              transition={{ type: "spring", stiffness: 520, damping: 40 }}
                            />
                          )}
                          <span className="relative text-[18px]">{row.label}</span>
                          <span className="relative">
                            <OptionValue
                              spec={row.spec}
                              value={row.value}
                              dir={dir}
                              focused={rowIdx === pr}
                            />
                          </span>
                        </div>
                      ))}
                      {audio?.unavailableReason && (
                        <div className="px-4 pt-2 text-[13px] text-amber-300/80">
                          {audio.unavailableReason}
                        </div>
                      )}
                    </motion.div>
                  )}
                  {/* Perf Overlay Quick Popover */}
                  {pop === "perf" && it.k === "perf" && (
                    <motion.div
                      initial={{ opacity: 0, y: 10, scale: 0.97 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: 8 }}
                      transition={{ duration: 0.18 }}
                      className="blur-surface absolute bottom-[112px] left-[-180px] z-20 w-[460px] rounded-[20px] border border-white/10 p-4 text-left shadow-2xl"
                      style={{ background: "rgba(24,28,40,.98)" }}
                    >
                      <div className="px-3 pb-2 pt-1 text-[16px] font-medium text-white/85">性能叠加层</div>
                      <div
                        onClick={() => {
                          setDir(1);
                          const next = stepOption(perfSpec, s.perfOverlay, 1);
                          if (next !== undefined) void api.perfSetLevel(next as PerfLevel).catch(() => {});
                        }}
                        className="relative flex cursor-pointer items-center justify-between rounded-[12px] bg-white/12 px-4 py-3"
                      >
                        <span className="text-[18px]">显示档位</span>
                        <OptionValue spec={perfSpec} value={s.perfOverlay} dir={dir} focused />
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            );
          })}
        </div>
      </motion.div>

      {/* Current Game Sub-Menu */}
      <AnimatePresence>
        {menu && sessionActive && sessionGame && (
          <Menu
            key="game-menu"
            title="当前游戏"
            style={{ left: 96, bottom: 300 }}
            onClose={() => setMenu(false)}
            items={[
              {
                label: "返回游戏",
                run: () => void focusBackToGame(),
              },
              ...(session.canClose
                ? [
                    {
                      label: "关闭游戏",
                      run: () => {
                        setMenu(false);
                        setDialog("close");
                      },
                    },
                  ]
                : []),
              ...(session.canForceClose
                ? [
                    {
                      label: "强制关闭",
                      hint: "无响应时",
                      danger: true,
                      run: () => void requestForceClose(),
                    },
                  ]
                : []),
              sessionGame.source === "steam"
                ? {
                    label: "打开 Steam 覆盖层",
                    hint: "Shift+Tab",
                    run: () => void openPlatformOverlay(),
                  }
                : {
                    label: "打开 Xbox Game Bar",
                    hint: "Win+G",
                    run: () => void openPlatformOverlay(),
                  },
              {
                label: "游戏配置",
                run: () => {
                  setMenu(false);
                  void navigateMain({ screen: "game_config", gameId: sessionGame.id });
                },
              },
            ]}
          />
        )}
      </AnimatePresence>

      {/* Close / Force-Close Confirmation Dialogs */}
      <AnimatePresence>
        {dialog === "close" && sessionGame && (
          <Dialog
            key="close"
            title={`关闭《${sessionGame.title}》？`}
            body="未保存的进度可能会丢失。"
            buttons={[
              { label: "关闭游戏", tone: "danger", run: () => void doCloseGame(false) },
              { label: "取消", run: () => setDialog(null) },
            ]}
            initial={1}
            onCancel={() => setDialog(null)}
          />
        )}
        {dialog === "force" && sessionGame && (
          <Dialog
            key={`force-${forceKey}`}
            title={`强制关闭《${sessionGame.title}》？`}
            body="仅在游戏无响应时使用。会立即结束进程，未保存的进度会丢失。"
            buttons={[
              {
                label: "强制关闭",
                tone: "danger",
                delay: forceWaitMs,
                run: () => void doCloseGame(true),
              },
              { label: "取消", run: () => setDialog(null) },
            ]}
            initial={1}
            onCancel={() => setDialog(null)}
          />
        )}
      </AnimatePresence>

      {/* Network Quick Switch Sheet */}
      <AnimatePresence>
        {pop === "network" && (
          <NetworkSheet
            key="cc-network-sheet"
            status={netStatus}
            fallbackOnline={snapshot.online}
            onStatusChange={setNetStatus}
            onClose={() => setPop(null)}
            placement="control-center"
          />
        )}
      </AnimatePresence>

      {/* Offline Pinyin Keyboard for Real-Time Game Notes */}
      <AnimatePresence>
        {kbOpen && canUseNotes && sessionGame && (
          <Keyboard
            key="cc-note-kb"
            title={`笔记 · ${sessionGame.title}`}
            value={noteDraft}
            onChange={setNoteDraft}
            onDone={(val) => {
              setKbOpen(false);
              setNoteText(val);
              void api
                .notesSave(sessionGame.id, val)
                .then(() => {
                  toast.push({ kind: "info", title: "笔记已保存", body: sessionGame.title });
                })
                .catch(() => {});
            }}
            onClose={() => setKbOpen(false)}
            placeholder="输入游戏备忘或攻略笔记…"
            zh
          />
        )}
      </AnimatePresence>
      </motion.div>
    </motion.div>
  );
}
