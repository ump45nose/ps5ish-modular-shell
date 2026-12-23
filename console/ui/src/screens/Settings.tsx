import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronLeft,
  Film,
  Image as ImageIcon,
  Info,
  Play,
  RefreshCw,
} from "lucide-react";
import sofaludEmblemUrl from "../assets/boot/sofalud-emblem.webp";
import { Backdrop } from "../components/Backdrop";
import { Ps5BootTransition } from "../components/BootParticles";
import { HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import {
  APP_PROXY_MODE_LABEL,
  APP_PROXY_PLACEHOLDER,
  APP_PROXY_SUGGESTIONS,
  formatConnectionSummary,
  NetworkSheet,
  sortWifiNetworks,
} from "../components/NetworkSheet";
import { stepOption, type OptionSpec } from "../components/Options";
import { PlatformIcon } from "../components/PlatformIcon";
import { RecoveryCard, useSystemRecovery } from "../components/RecoveryCard";
import { RunningChip, StatusCluster } from "../components/RunningChip";
import { SettingRow, type RowKind, type RowRuntimeState } from "../components/SettingRow";
import { Boot } from "./Boot";
import {
  api,
  formatBattery,
  normalizeIpcError,
  onInvalidatedDomain,
  onSyncProgress,
  resolveMediaUrl,
  TRANSPORT_LABEL,
  useAppSnapshot,
  useSyncStatus,
  type AccountProvider,
  type AccountView,
  type AppProxyMode,
  type AudioDevicesView,
  type BootMode,
  type DisplayCapabilities,
  type DisplayModeSpec,
  type NetworkStatusView,
  type PerfLevel,
  type PluginView,
  type SettingsView,
  type SteamLocalAccountView,
  type SyncStatusView,
  type SyncTaskStatus,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { MOTION, PRESETS, useSettings } from "../lib/settings";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

interface SettingItem {
  k: string;
  group?: string;
  label: ReactNode;
  desc?: string;
  kind?: RowKind;
  state?: RowRuntimeState;
  errorText?: string | null;
  leading?: ReactNode;
  spec?: OptionSpec;
  value?: unknown;
  readonlyText?: string;
  valueText?: string;
  highlight?: boolean;
  onChange?: (next: unknown) => void;
  onActivate?: () => void;
}

interface CatDef {
  id: string;
  name: string;
  rows: SettingItem[];
  footNote?: string;
}

type KbTarget =
  | { kind: "pluginApiKey"; pluginId: string; pluginName: string }
  | { kind: "pluginBinaryPath"; pluginId: string; pluginName: string; isMediaLauncher?: boolean }
  | { kind: "pluginServiceUrl"; pluginId: string; pluginName: string }
  | { kind: "appProxyUrl" }
  | { kind: "psnNpsso" };

const PROVIDER_META: Record<
  AccountProvider,
  { name: string; syncedUnit: string; loginDesc: string; disconnectDesc: string }
> = {
  steam: {
    name: "Steam",
    syncedUnit: "款游戏",
    loginDesc: "支持手机扫码登录，同步已购游戏与完整奖杯",
    disconnectDesc: "擦除本机加密会话，保留本机已安装游戏识别",
  },
  psn: {
    name: "PlayStation (PSN)",
    syncedUnit: "款奖杯记录",
    loginDesc: "同步 PSN 白金/金/银/铜奖杯（仅进奖杯柜）",
    disconnectDesc: "擦除 PlayStation 加密会话并断开云端同步",
  },
  xbox: {
    name: "Xbox Live",
    syncedUnit: "款游玩记录",
    loginDesc: "同步 Xbox 游玩历史与成就",
    disconnectDesc: "擦除 Xbox Live 加密会话，保留本机已安装游戏识别",
  },
  epic: {
    name: "Epic Games",
    syncedUnit: "款游戏",
    loginDesc: "同步云端已购游戏与成就，与本机游戏自动合并",
    disconnectDesc: "擦除 Epic Games 加密会话，保留本机已安装游戏识别",
  },
};

const CAT_ALIASES: Record<string, string> = {
  preset: "preset",
  boot: "boot",
  startup: "boot",
  display: "display",
  sound: "display",
  pad: "pad",
  accounts: "accounts",
  library: "accounts",
  plugins: "plugins",
  net: "net",
  notify: "notify",
  night: "notify",
  home: "preset",
  immersive: "preset",
  motion: "preset",
  trophy: "preset",
  a11y: "a11y",
  system: "system",
};

function fmtSyncTime(iso: string | null): string {
  if (!iso) return "尚未同步";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 16);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const fmtMode = (m: DisplayModeSpec) =>
  `${m.width} × ${m.height} · ${m.refreshDenominator > 0 ? Math.round(m.refreshNumerator / m.refreshDenominator) : 60} Hz`;

/**
 * Opus 5.5 Settings screen:
 * Unified SettingRow language covering editable / read-only (readable on white focus) / external / disabled / nav
 * plus inline applying and apply-failed states. Preserves every existing real backend setting & IPC call.
 */
export function Settings({ nav, initialCat }: { nav: Nav; initialCat?: string }) {
  const snapshot = useAppSnapshot();
  const storeSyncStatus = useSyncStatus();
  const [syncStatus, setSyncStatus] = useState<SyncStatusView>(storeSyncStatus);
  const { s, set } = useSettings();
  const {
    recovery,
    loading: recoveryLoading,
    loadError: recoveryLoadError,
    retrying: recoveryRetrying,
    retryError: recoveryError,
    refresh: refreshRecovery,
    retry: retryRecovery,
  } = useSystemRecovery();

  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const runningGame = sessionActive && session.gameId ? gamesById.get(session.gameId) ?? null : null;

  const [cat, setCat] = useState(0);
  const [pane, setPane] = useState<"cats" | "rows">("rows");
  const [r, setR] = useState(0);
  const [dir, setDir] = useState(1);

  const [displayCaps, setDisplayCaps] = useState<DisplayCapabilities | null>(null);
  const [displayLoadError, setDisplayLoadError] = useState<string | null>(null);
  const [selectedDisplayId, setSelectedDisplayId] = useState("");
  const [modeApplyState, setModeApplyState] = useState<RowRuntimeState>("idle");
  const [modeApplyErr, setModeApplyErr] = useState<string | null>(null);
  const [hdrApplyState, setHdrApplyState] = useState<RowRuntimeState>("idle");
  const [hdrApplyErr, setHdrApplyErr] = useState<string | null>(null);

  const [audio, setAudio] = useState<AudioDevicesView | null>(null);
  const [audioLoadError, setAudioLoadError] = useState<string | null>(null);
  const [audioApplyState, setAudioApplyState] = useState<RowRuntimeState>("idle");
  const [audioApplyErr, setAudioApplyErr] = useState<string | null>(null);
  const audioLoadSeqRef = useRef(0);
  const audioSwitchRef = useRef({ seq: 0, pendingId: null as string | null });

  const [steamAccounts, setSteamAccounts] = useState<SteamLocalAccountView[]>([]);
  const [accounts, setAccounts] = useState<AccountView[]>([]);
  const [plugins, setPlugins] = useState<PluginView[]>([]);
  const [netStatus, setNetStatus] = useState<NetworkStatusView | null>(null);
  const [netSheetOpen, setNetSheetOpen] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [syncingProvider, setSyncingProvider] = useState<AccountProvider | null>(null);
  const [syncingMedia, setSyncingMedia] = useState(false);
  const [rediscoveringPluginId, setRediscoveringPluginId] = useState<string | null>(null);
  const [kbTarget, setKbTarget] = useState<KbTarget | null>(null);
  const [kbDraft, setKbDraft] = useState("");
  const [bootModeState, setBootModeState] = useState<RowRuntimeState>("idle");
  const [bootModeErr, setBootModeErr] = useState<string | null>(null);
  const [bootImportKind, setBootImportKind] = useState<null | "video" | "image">(null);
  const [bootImportErr, setBootImportErr] = useState<{ kind: "video" | "image"; message: string } | null>(null);
  const [bootResetState, setBootResetState] = useState<RowRuntimeState>("idle");
  const [bootResetErr, setBootResetErr] = useState<string | null>(null);
  const [bootPreviewOpen, setBootPreviewOpen] = useState(false);
  const [bootPreviewTransition, setBootPreviewTransition] = useState(false);
  const rowsRef = useRef<HTMLDivElement>(null);
  const appliedInitialCatRef = useRef<string | undefined>(undefined);

  const switchBootMode = useCallback(async (mode: BootMode) => {
    setBootModeState("saving");
    setBootModeErr(null);
    setBootImportErr(null);
    setBootResetErr(null);
    try {
      await api.settingsUpdate({ bootMode: mode }, { silent: true });
      setBootModeState("idle");
      sfx.toggle(true);
    } catch (err) {
      setBootModeState("failed");
      setBootModeErr(normalizeIpcError(err).message || "无法切换启动画面模式，已保留上次有效配置");
      sfx.edge();
    }
  }, []);

  const importBootMedia = useCallback(async (kind: "video" | "image") => {
    if (bootImportKind !== null) return;
    setBootImportKind(kind);
    setBootImportErr(null);
    setBootModeErr(null);
    setBootResetErr(null);
    try {
      const res = await api.bootMediaImport(kind, { silent: true });
      if (res.data) {
        sfx.toggle(true);
        toast.push({
          kind: "info",
          title: kind === "video" ? "已导入启动视频" : "已导入启动图片",
          body: res.data.mediaName ?? "已保存在本机",
        });
      }
    } catch (err) {
      setBootImportErr({
        kind,
        message: normalizeIpcError(err).message || "导入失败，已保留上次有效配置",
      });
      sfx.edge();
    } finally {
      setBootImportKind(null);
    }
  }, [bootImportKind]);

  const resetBootMedia = useCallback(async () => {
    if (bootResetState === "saving") return;
    setBootResetState("saving");
    setBootResetErr(null);
    setBootImportErr(null);
    setBootModeErr(null);
    try {
      await api.bootMediaReset({ silent: true });
      setBootResetState("idle");
      sfx.toggle(true);
      toast.push({ kind: "info", title: "已恢复默认启动画面", body: "SOFALUD 内置启动动画" });
    } catch (err) {
      setBootResetState("failed");
      setBootResetErr(normalizeIpcError(err).message || "恢复默认失败，请重试");
      sfx.edge();
    }
  }, [bootResetState]);

  const loadDisplay = useCallback(async () => {
    try {
      const res = await api.displayListCapabilities({ silent: true });
      setDisplayCaps(res.data);
      setDisplayLoadError(null);
      setSelectedDisplayId((prev) => prev || res.data.displays[0]?.id || "");
    } catch (err) {
      const norm = normalizeIpcError(err);
      if (norm.code !== "unsupported") {
        setDisplayLoadError(norm.message || "无法读取显示器能力");
      }
    }
  }, []);

  const loadAudio = useCallback(async () => {
    const seq = ++audioLoadSeqRef.current;
    try {
      const res = await api.audioListDevices({ silent: true });
      if (seq === audioLoadSeqRef.current) {
        setAudio(res.data);
        setAudioLoadError(null);
      }
    } catch (err) {
      const norm = normalizeIpcError(err);
      if (seq === audioLoadSeqRef.current && norm.code !== "unsupported") {
        setAudioLoadError(norm.message || "无法读取音频输出设备");
      }
    }
  }, []);

  const loadSteamAccounts = useCallback(async () => {
    const res = await api.steamListLocalAccounts({ silent: true }).catch(() => null);
    if (res) setSteamAccounts(res.data);
  }, []);

  const loadAccounts = useCallback(async () => {
    const res = await api.accountsList({ silent: true }).catch(() => null);
    if (res) setAccounts(res.data);
  }, []);

  const loadPlugins = useCallback(async () => {
    const res = await api.pluginsList({ silent: true }).catch(() => null);
    if (res) setPlugins(res.data);
  }, []);

  const loadNetwork = useCallback(async () => {
    const res = await api.networkGetStatus({ silent: true }).catch(() => null);
    if (res) setNetStatus(res.data);
  }, []);

  useEffect(() => setSyncStatus(storeSyncStatus), [storeSyncStatus]);
  useEffect(() => {
    void api.syncGetStatus({ silent: true }).then((res) => setSyncStatus(res.data)).catch(() => {});
    return onSyncProgress((next) => setSyncStatus(next));
  }, []);

  useEffect(() => {
    void loadDisplay();
    void loadAudio();
    void loadSteamAccounts();
    void loadAccounts();
    void loadPlugins();
    void loadNetwork();
    const u1 = onInvalidatedDomain("display", () => void loadDisplay());
    const u2 = onInvalidatedDomain("audio", () => void loadAudio());
    const u3 = onInvalidatedDomain("network", () => void loadNetwork());
    const u4 = onInvalidatedDomain("accounts", () => void loadAccounts());
    const u5 = onInvalidatedDomain("plugins", () => void loadPlugins());
    return () => {
      u1();
      u2();
      u3();
      u4();
      u5();
    };
  }, [loadDisplay, loadAudio, loadSteamAccounts, loadAccounts, loadPlugins, loadNetwork]);

  const connectedPads = useMemo(
    () => snapshot.controllers.filter((c) => c.connected).sort((a, b) => a.playerSlot - b.playerSlot),
    [snapshot.controllers],
  );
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

  const audioName = currentAudioDevice?.name ?? "默认输出设备";
  const activeDisplay = useMemo(
    () => displayCaps?.displays.find((d) => d.id === selectedDisplayId) ?? displayCaps?.displays[0] ?? null,
    [displayCaps, selectedDisplayId],
  );
  const activeDisplayState = useMemo(
    () => (activeDisplay ? displayCaps?.current.find((c) => c.displayId === activeDisplay.id) ?? null : null),
    [displayCaps, activeDisplay],
  );
  const caps = displayCaps?.capabilities;
  const hdrWritable = caps?.hdrWritable ?? false;
  const vrrWritable = caps?.vrrWritable ?? false;
  const steamAcc = useMemo(() => accounts.find((a) => a.provider === "steam") ?? null, [accounts]);
  const activeSteamAccount = useMemo(() => {
    const preferredId = steamAcc?.accountId ?? s.steamId64;
    return (
      (preferredId ? steamAccounts.find((a) => a.steamId64 === preferredId) : null) ??
      steamAccounts.find((a) => a.mostRecent) ??
      steamAccounts[0] ??
      null
    );
  }, [steamAccounts, steamAcc?.accountId, s.steamId64]);

  const cats = useMemo<CatDef[]>(() => {
    const pToggle = (
      k: keyof SettingsView,
      label: string,
      desc?: string,
      group?: string,
      disabledReason?: string,
    ): SettingItem => ({
      k: String(k),
      group,
      label,
      desc: disabledReason ?? desc,
      kind: disabledReason ? "dis" : "edit",
      spec: { type: "toggle" },
      value: Boolean(s[k]),
      onChange: disabledReason ? undefined : (v) => void set(k as never, Boolean(v) as never),
    });

    const pChoice = (
      k: keyof SettingsView,
      label: string,
      options: { v: unknown; label: string }[],
      desc?: string,
      group?: string,
      asSegment = false,
    ): SettingItem => ({
      k: String(k),
      group,
      label,
      desc,
      kind: "edit",
      spec: { type: asSegment ? "segment" : "choice", options },
      value: s[k],
      onChange: (v) => void set(k as never, v as never),
    });

    const pSlider = (
      k: keyof SettingsView,
      label: string,
      min: number,
      max: number,
      step: number,
      unit?: string,
      desc?: string,
      group?: string,
    ): SettingItem => ({
      k: String(k),
      group,
      label,
      desc,
      kind: "edit",
      spec: { type: "slider", min, max, step, unit },
      value: Number(s[k]),
      onChange: (v) => void set(k as never, Number(v) as never),
    });

    const applyDisplayMode = async (modeId: string) => {
      if (!activeDisplay || modeApplyState === "saving") return;
      setModeApplyState("saving");
      setModeApplyErr(null);
      try {
        const res = await api.displayApply({ displayId: activeDisplay.id, modeId }, { silent: true });
        setDisplayCaps((prev) =>
          prev
            ? {
                ...prev,
                current: prev.current.map((c) => (c.displayId === activeDisplay.id ? res.data.current : c)),
              }
            : prev,
        );
        setModeApplyState("idle");
        toast.push({ kind: "info", title: "显示模式已切换", body: activeDisplay.name });
      } catch (err) {
        const msg = normalizeIpcError(err).message || "显示设备未能接受该模式，已保持原模式";
        setModeApplyState("failed");
        setModeApplyErr(`没切换成功 · ${msg} · 按 ✕ 再试一次`);
      }
    };

    const applyDisplayHdr = async (hdr: boolean) => {
      if (!activeDisplay || !hdrWritable || hdrApplyState === "saving") return;
      setHdrApplyState("saving");
      setHdrApplyErr(null);
      try {
        const res = await api.displayApply({ displayId: activeDisplay.id, hdr }, { silent: true });
        setDisplayCaps((prev) =>
          prev
            ? {
                ...prev,
                current: prev.current.map((c) => (c.displayId === activeDisplay.id ? res.data.current : c)),
              }
            : prev,
        );
        setHdrApplyState("idle");
      } catch (err) {
        const msg = normalizeIpcError(err).message || "HDR 切换失败，已保持原状态";
        setHdrApplyState("failed");
        setHdrApplyErr(`没切换成功 · ${msg} · 按 ✕ 再试一次`);
      }
    };

    // 1. Display & Audio
    const displayRows: SettingItem[] = [];
    if (displayCaps && displayCaps.displays.length > 1) {
      displayRows.push({
        k: "displaySelect",
        group: "显示",
        label: "显示器",
        kind: "edit",
        spec: { type: "choice", options: displayCaps.displays.map((d) => ({ v: d.id, label: d.name })) },
        value: activeDisplay?.id ?? "",
        onChange: (v) => {
          setSelectedDisplayId(String(v));
          setModeApplyState("idle");
          setModeApplyErr(null);
        },
      });
    }
    if (activeDisplay && activeDisplay.modes.length > 0) {
      displayRows.push({
        k: "displayMode",
        group: displayRows.length === 0 ? "显示" : undefined,
        label: "分辨率与刷新率",
        desc: `当前显示器：${activeDisplay.name} · 单款游戏可在「游戏配置」里另外设置`,
        kind: "edit",
        state: modeApplyState,
        errorText: modeApplyErr,
        spec: { type: "choice", options: activeDisplay.modes.map((m) => ({ v: m.id, label: fmtMode(m) })) },
        value: activeDisplayState?.modeId ?? activeDisplay.modes[0].id,
        onChange: (v) => void applyDisplayMode(String(v)),
      });
    } else {
      displayRows.push({
        k: "displayMode_ro",
        group: displayRows.length === 0 ? "显示" : undefined,
        label: "分辨率与刷新率",
        desc: displayLoadError ? `显示器读取失败：${displayLoadError} · 按 ✕ 重试` : "未检测到可切换显示模式",
        kind: displayLoadError ? "nav" : "ro",
        state: displayLoadError ? "failed" : "idle",
        errorText: displayLoadError ? `无法读取显示器能力 · ${displayLoadError}` : null,
        spec: displayLoadError ? { type: "action" } : undefined,
        valueText: displayLoadError ? "重试读取" : undefined,
        readonlyText: "只读",
        onActivate: displayLoadError ? () => void loadDisplay() : undefined,
      });
    }
    displayRows.push({
      k: "hdr",
      label: "HDR",
      desc: hdrWritable
        ? "单款游戏可在「游戏配置」中单独覆盖"
        : caps?.reasons.hdr_writable ?? caps?.reasons.hdr ?? "由 Windows 控制，这里只显示状态",
      kind: hdrWritable ? "edit" : "ro",
      state: hdrApplyState,
      errorText: hdrApplyErr,
      spec: { type: "toggle" },
      value: Boolean(activeDisplayState?.hdrEnabled),
      readonlyText: activeDisplayState?.hdrEnabled
        ? "已开启"
        : caps?.hdrSupported
          ? "已关闭"
          : "不支持",
      onChange: (v) => void applyDisplayHdr(Boolean(v)),
    });
    displayRows.push({
      k: "vrr",
      label: "可变刷新率 (VRR)",
      desc: caps?.reasons.vrr_writable ?? "由 Windows 图形设置管理",
      kind: vrrWritable ? "edit" : "ro",
      readonlyText: "系统管理",
    });
    displayRows.push(pSlider("safeArea", "显示区域", 90, 100, 1, "%", "让画面贴合电视边缘"));
    displayRows.push({
      k: "os_display",
      label: "Windows 显示设置",
      desc: "HDR、缩放和多显示器在这里更改",
      kind: "ext",
      valueText: "打开",
      onActivate: () => void api.systemOpenOsSettings("display").catch(() => {}),
    });

    const audioOpts =
      activeAudioDevices.length > 0
        ? activeAudioDevices.map((d) => ({ v: d.deviceId, label: d.name }))
        : [{ v: "", label: "默认输出设备" }];
    displayRows.push({
      k: "audioOut",
      group: "声音",
      label: "输出设备",
      desc: audioLoadError
        ? `音频设备读取失败：${audioLoadError} · 按 ✕ 重试`
        : audio?.outputSwitchable
          ? `当前默认：${audioName}`
          : audio?.unavailableReason ?? "当前系统不支持应用内切换默认输出，请在 Windows 声音设置更改",
      kind: audioLoadError ? "nav" : audio && !audio.outputSwitchable ? "ro" : "edit",
      state: audioLoadError ? "failed" : audioApplyState,
      errorText: audioLoadError ? `无法读取音频设备 · ${audioLoadError}` : audioApplyErr,
      spec: audioLoadError ? { type: "action" } : { type: "choice", options: audioOpts },
      value: currentAudioDevice?.deviceId ?? audioOpts[0].v,
      valueText: audioLoadError ? "重试读取" : undefined,
      readonlyText: audioName,
      onActivate: audioLoadError ? () => void loadAudio() : undefined,
      onChange: (v) => {
        const id = String(v);
        if (!id || id === currentAudioDevice?.deviceId || id === audioSwitchRef.current.pendingId) return;
        const picked = audio?.devices.find((d) => d.deviceId === id);
        const seq = ++audioSwitchRef.current.seq;
        audioSwitchRef.current.pendingId = id;
        setAudioApplyState("saving");
        setAudioApplyErr(null);
        void api
          .audioSetOutput(id, { silent: true })
          .then(async () => {
            if (seq !== audioSwitchRef.current.seq) return;
            setAudioApplyState("idle");
            setAudio((p) =>
              p
                ? {
                    ...p,
                    outputDeviceId: id,
                    devices: p.devices.map((item) => ({ ...item, isDefault: item.deviceId === id })),
                  }
                : p,
            );
            await loadAudio();
            if (seq === audioSwitchRef.current.seq) {
              toast.push({ kind: "info", title: "已切换音频输出", body: picked?.name ?? undefined });
            }
          })
          .catch((err) => {
            if (seq === audioSwitchRef.current.seq) {
              setAudioApplyState("failed");
              setAudioApplyErr(`没切换成功 · ${normalizeIpcError(err).message || "音频设备不可用"} · 按 ✕ 再试一次`);
            }
          })
          .finally(() => {
            if (audioSwitchRef.current.pendingId === id) audioSwitchRef.current.pendingId = null;
          });
      },
    });
    displayRows.push({
      k: "volume",
      label: "音量",
      desc: "同时同步系统主音量与界面音量",
      kind: "edit",
      spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" },
      value: s.volume,
      onChange: (v) => {
        const pct = Number(v);
        void Promise.allSettled([
          api.audioSetVolume(Math.max(0, Math.min(1, pct / 100)), s.monoAudio, { silent: true }),
          set("volume", pct),
        ]);
      },
    });
    displayRows.push(pToggle("sound", "界面音效与背景主题曲", "关闭后静音界面交互音与游戏主题曲"));
    displayRows.push({
      k: "perfOverlay",
      label: "全局性能叠加层",
      desc: "悬浮于游戏画面左上角，不抢占焦点",
      kind: "edit",
      spec: {
        type: "segment",
        options: [
          { v: "off", label: "关闭" },
          { v: "fps", label: "仅帧率" },
          { v: "standard", label: "标准" },
          { v: "detail", label: "详细" },
        ],
      },
      value: s.perfOverlay,
      onChange: (v) => void api.perfSetLevel(v as PerfLevel).catch(() => {}),
    });
    displayRows.push({
      k: "os_sound",
      label: "Windows 声音设置",
      desc: "高级音频设备与空间音效在这里更改",
      kind: "ext",
      valueText: "打开",
      onActivate: () => void api.systemOpenOsSettings("sound").catch(() => {}),
    });

    // 2. Controller
    const padRows: SettingItem[] = [
      ...(connectedPads.length > 0
        ? connectedPads.map((ctrl, idx) => ({
            k: `pad_${ctrl.deviceId}`,
            group: idx === 0 ? "已连接" : undefined,
            label: `${ctrl.playerSlot}P · ${ctrl.name}`,
            desc: `${TRANSPORT_LABEL[ctrl.transport]} · ${formatBattery(ctrl.battery).text}`,
            kind: "nav" as const,
            spec: { type: "action" as const },
            valueText: "测试震动",
            onActivate: () => {
              void api
                .gamepadTestRumble(ctrl.deviceId, 0.75)
                .then(() => toast.push({ kind: "info", title: `已触发 ${ctrl.playerSlot}P 震动`, body: ctrl.name }))
                .catch(() => {});
            },
          }))
        : [
            {
              k: "pad_none",
              group: "已连接",
              label: "暂未检测到手柄",
              desc: "可通过 USB 或蓝牙连接，当前支持键鼠导航",
              kind: "ro" as const,
              readonlyText: "未连接",
            },
          ]),
      pToggle("vibration", "手柄振动", "应用于外壳交互与震动反馈", "外壳操作"),
      pToggle("enableSdlGamepad", "启用 SDL 多手柄支持", "支持 DualSense / Xbox / Switch Pro，重启生效"),
      {
        k: "os_bt",
        label: "Windows 蓝牙与设备",
        desc: "配对新的蓝牙手柄",
        kind: "ext",
        valueText: "打开",
        onActivate: () => void api.systemOpenOsSettings("bluetooth").catch(() => {}),
      },
    ];

    // 3. Library & Platforms (Accounts + Scanning + Layout)
    const accountSyncBusy = syncingProvider !== null || syncStatus.account.running;
    const platformRows: SettingItem[] = (["steam", "psn", "xbox", "epic"] as const).flatMap(
      (provider, pIdx): SettingItem[] => {
        const acc = accounts.find((a) => a.provider === provider) ?? null;
        const meta = PROVIDER_META[provider];
        const connected = acc?.status === "connected";
        const isBusy = syncingProvider === provider;
        const countInLib = snapshot.games.filter((g) => g.source === provider).length;

        if (connected && acc) {
          const idLabel = acc.displayName?.trim() || acc.accountId || meta.name;
          const summary = `${idLabel} · 已同步 ${acc.syncedGamesCount} ${meta.syncedUnit} · ${fmtSyncTime(acc.lastSyncedAt)}`;
          return [
            {
              k: `${provider}_sync`,
              group: pIdx === 0 ? "平台账号" : undefined,
              leading: <PlatformIcon source={provider} size={26} />,
              label: meta.name,
              desc: acc.detail ? `${summary} · ⚠ ${acc.detail}` : summary,
              kind: "nav",
              state: isBusy ? "saving" : "idle",
              spec: { type: "action" },
              valueText: "立即同步",
              onActivate: () => {
                if (accountSyncBusy) return;
                setSyncingProvider(provider);
                void api
                  .accountsSync(provider)
                  .then(() => {
                    toast.push({ kind: "info", title: `已开始同步 ${meta.name}`, body: idLabel });
                    void loadAccounts();
                  })
                  .catch(() => {})
                  .finally(() => setSyncingProvider((prev) => (prev === provider ? null : prev)));
              },
            },
            {
              k: `${provider}_disconnect`,
              label: `退出 ${meta.name} 登录`,
              desc: meta.disconnectDesc,
              kind: "nav",
              spec: { type: "action" },
              valueText: "退出登录",
              onActivate: () => {
                void api
                  .accountsDisconnect(provider)
                  .then(() => {
                    toast.push({ kind: "info", title: `已退出 ${meta.name} 登录` });
                    void loadAccounts();
                  })
                  .catch(() => {});
              },
            },
          ];
        }

        const rows: SettingItem[] = [
          {
            k: `${provider}_login`,
            group: pIdx === 0 ? "平台账号" : undefined,
            leading: <PlatformIcon source={provider} size={26} />,
            label: meta.name,
            desc: acc?.detail ? `诊断：${acc.detail} · ${meta.loginDesc}` : meta.loginDesc,
            kind: "nav",
            spec: { type: "action" },
            valueText: countInLib > 0 ? `本机 ${countInLib} 款 · 登录` : "登录",
            onActivate: () => {
              void api
                .accountsBeginLogin(provider)
                .then(() => toast.push({ kind: "info", title: `已打开 ${meta.name} 登录窗口` }))
                .catch(() => {});
            },
          },
        ];
        if (provider === "psn") {
          rows.push(
            {
              k: "psn_npsso_login",
              label: "浏览器 NPSSO 令牌登录（推荐）",
              desc: "若内置窗口提示「无法连接到服务器」，先在普通浏览器登录 playstation.com，再复制 ca.account.sony.com/api/v1/ssocookie 内容粘贴",
              kind: "nav",
              spec: { type: "action" },
              valueText: "粘贴令牌",
              onActivate: () => {
                setKbDraft("");
                setKbTarget({ kind: "psnNpsso" });
              },
            },
            {
              k: "psn_open_ssocookie",
              label: "在系统浏览器打开 PSN 令牌页",
              desc: "请先在系统浏览器完成 playstation.com 登录，再打开此页复制返回的 JSON 或 64 位 npsso 令牌",
              kind: "ext",
              valueText: "打开网页",
              onActivate: () => void api.systemOpenExternalUrl("psn_ssocookie").catch(() => {}),
            },
          );
        }
        return rows;
      },
    );

    const localGameCount = snapshot.games.filter((g) => g.source === "local").length;
    platformRows.push({
      k: "local_add",
      leading: <PlatformIcon source="local" size={26} />,
      label: "本地游戏",
      desc: "扫描文件夹添加绿色版或独立游戏",
      kind: "nav",
      spec: { type: "action" },
      valueText: `${localGameCount} 款 · 添加`,
      onActivate: () => nav.go("addlocal"),
    });
    platformRows.push({
      k: "avatar_import",
      group: "用户资料",
      label: steamAcc?.hasCustomAvatar ? "更换自定义头像" : "设置自定义头像",
      desc: "支持 PNG / JPG / WEBP，默认使用 Steam 头像",
      kind: "nav",
      spec: { type: "action" },
      valueText: "选择图片",
      onActivate: () => {
        void api
          .accountsImportAvatar()
          .then((res) => {
            if (res.data) {
              toast.push({ kind: "info", title: "用户头像已更新" });
              void loadAccounts();
            }
          })
          .catch(() => {});
      },
    });
    if (steamAcc?.hasCustomAvatar) {
      platformRows.push({
        k: "avatar_reset",
        label: "恢复默认 Steam 头像",
        kind: "nav",
        spec: { type: "action" },
        valueText: "恢复",
        onActivate: () => {
          void api
            .accountsResetAvatar()
            .then(() => {
              toast.push({ kind: "info", title: "已恢复默认 Steam 头像" });
              void loadAccounts();
            })
            .catch(() => {});
        },
      });
    }
    if (steamAccounts.length > 1) {
      platformRows.push({
        k: "steamLocal",
        label: "本机 Steam 离线账号（兜底）",
        desc: "未登录云端时使用的本机 Steam 账号",
        kind: "edit",
        spec: {
          type: "choice",
          options: steamAccounts.map((a) => ({ v: a.steamId64, label: `${a.personaName} (${a.steamId64})` })),
        },
        value: activeSteamAccount?.steamId64 ?? steamAccounts[0].steamId64,
        onChange: (v) => {
          void api
            .settingsUpdate({ steamId64: String(v) })
            .then(() => api.libraryRefresh())
            .catch(() => {});
        },
      });
    }

    platformRows.push(
      {
        k: "scanNow",
        group: "整理与扫描",
        label: "重新扫描游戏库",
        desc: "刷新 Steam / Epic / Xbox 安装状态与媒体素材",
        kind: "nav",
        state: scanning ? "saving" : "idle",
        spec: { type: "action" },
        valueText: "扫描",
        onActivate: () => {
          if (scanning) return;
          setScanning(true);
          void api
            .libraryRefresh()
            .then((res) => {
              const ok = res.data.platforms.filter((p) => p.completeness === "complete").length;
              toast.push({ kind: "info", title: "游戏库扫描完成", body: `完成 ${ok}/${res.data.platforms.length} 个平台源刷新` });
            })
            .catch(() => {})
            .finally(() => setScanning(false));
        },
      },
      pSlider("libCols", "游戏库列数", 5, 7, 1, " 列", "大字/特大字模式会自动减少列数保证标题完整"),
      pChoice(
        "coverAspect",
        "封面比例",
        [
          { v: "portrait", label: "竖版 2:3" },
          { v: "square", label: "方形 1:1" },
        ],
        undefined,
        undefined,
        true,
      ),
      pToggle("libTitles", "始终显示库标题", "关闭时仅聚焦的游戏显示两行标题"),
      pToggle("showHidden", "显示已隐藏游戏"),
      pToggle("scanSteam", "扫描 Steam 游戏"),
      pToggle("autoStartSteam", "后台静默启动 Steam", "用于同步库与成就，不抢占全屏焦点"),
      pToggle("scanEpic", "扫描 Epic 游戏"),
      pToggle("scanXbox", "扫描 Xbox / PC Game Pass"),
      pToggle("autoSyncOwnedSteam", "同步未安装的已拥有 Steam 游戏"),
    );

    // 4. Media & Plugins
    const mediaRunning = syncingMedia || syncStatus.media.running;
    const pluginRows: SettingItem[] = [
      {
        k: "plugins_sync_all",
        group: "高清素材同步",
        label: "拉取已安装游戏高清素材 / 预告 / BGM",
        desc: "按当前已启用插件仅为本机已安装游戏补齐 4K 壁纸、预告片与主题曲",
        kind: "nav",
        state: mediaRunning ? "saving" : "idle",
        spec: { type: "action" },
        valueText: "开始同步",
        onActivate: () => {
          if (mediaRunning) return;
          setSyncingMedia(true);
          void api
            .pluginsRunMediaSync(null)
            .then(() => toast.push({ kind: "info", title: "已开始为已安装游戏拉取高清素材" }))
            .catch(() => {})
            .finally(() => setSyncingMedia(false));
        },
      },
      ...plugins.flatMap((p, pIdx): SettingItem[] => {
        const statusDesc = p.available ? "已就绪" : p.availabilityReason ?? "未就绪";
        const errSuffix = p.lastError ? ` · 最近错误：${p.lastError}` : "";
        const items: SettingItem[] = [
          {
            k: `plugin_toggle_${p.id}`,
            group: pIdx === 0 ? "已加载插件" : undefined,
            label: `${p.name}（v${p.version}）`,
            desc: `${p.description} · ${statusDesc}${errSuffix}`,
            kind: "edit",
            spec: { type: "toggle" },
            value: p.enabled,
            onChange: (v) => {
              const enabled = Boolean(v);
              void api
                .pluginsSetEnabled(p.id, enabled)
                .then((res) => {
                  setPlugins((prev) => prev.map((x) => (x.id === p.id ? res.data : x)));
                  toast.push({ kind: "info", title: `${p.name}已${enabled ? "启用" : "停用"}` });
                })
                .catch(() => {});
            },
          },
        ];
        if (p.id === "steamgriddb" || p.requiresApiKey) {
          items.push({
            k: `plugin_apikey_${p.id}`,
            label: p.hasApiKey ? `更新 ${p.name} API Key` : `配置 ${p.name} API Key`,
            desc: p.hasApiKey
              ? `已配置 · ${p.apiKeyMask ?? "****"}`
              : "配置后可拉取 4K 无字壁纸与透明 Logo",
            kind: "nav",
            spec: { type: "action" },
            valueText: p.hasApiKey ? p.apiKeyMask ?? "已配置" : "填写",
            onActivate: () => {
              setKbDraft("");
              setKbTarget({ kind: "pluginApiKey", pluginId: p.id, pluginName: p.name });
            },
          });
          if (p.id === "steamgriddb" && !p.hasApiKey) {
            items.push({
              k: "plugin_open_sgdb",
              label: "前往 SteamGridDB 获取免费 API Key",
              kind: "ext",
              valueText: "打开网页",
              onActivate: () => void api.systemOpenExternalUrl("steamgriddb_api").catch(() => {}),
            });
          }
          if (p.hasApiKey) {
            items.push({
              k: `plugin_apikey_clear_${p.id}`,
              label: `清除 ${p.name} API Key`,
              kind: "nav",
              spec: { type: "action" },
              valueText: "清除",
              onActivate: () => {
                void api
                  .pluginsUpdateConfig(p.id, { apiKey: null })
                  .then((res) => {
                    setPlugins((prev) => prev.map((x) => (x.id === p.id ? res.data : x)));
                    toast.push({ kind: "info", title: `已清除 ${p.name} API Key` });
                  })
                  .catch(() => {});
              },
            });
          }
        }
        if (p.id === "ytdlp-trailer" || p.id === "theme-bgm") {
          items.push({
            k: `plugin_bin_${p.id}`,
            label: `${p.name} · 自定义 yt-dlp 路径`,
            desc: p.binaryPath ? `自定义路径：${p.binaryPath}` : "留空时自动使用内置 yt-dlp",
            kind: "nav",
            spec: { type: "action" },
            valueText: p.binaryPath ? "修改" : "内置",
            onActivate: () => {
              setKbDraft(p.binaryPath ?? "");
              setKbTarget({ kind: "pluginBinaryPath", pluginId: p.id, pluginName: p.name });
            },
          });
        }
        if (p.capabilities.includes("media_launcher")) {
          const isRediscovering = rediscoveringPluginId === p.id;
          items.push(
            {
              k: `plugin_media_bin_${p.id}`,
              label: `${p.name} · 程序位置`,
              desc: p.binaryPath
                ? `自定义路径：${p.binaryPath}`
                : p.resolvedBinaryPath
                  ? `已自动发现：${p.resolvedBinaryPath}`
                  : "未检测到程序，可手动指定 EmbyView.exe 路径或重新查找",
              kind: "nav",
              spec: { type: "action" },
              valueText: p.binaryPath ? "自定义" : p.resolvedBinaryPath ? "自动发现" : "指定位置",
              onActivate: () => {
                setKbDraft(p.binaryPath ?? p.resolvedBinaryPath ?? "");
                setKbTarget({
                  kind: "pluginBinaryPath",
                  pluginId: p.id,
                  pluginName: p.name,
                  isMediaLauncher: true,
                });
              },
            },
            {
              k: `plugin_media_rediscover_${p.id}`,
              label: `重新查找 ${p.name}`,
              desc: "依次检测自定义路径、本机默认安装目录与 Windows 注册表",
              kind: "nav",
              state: isRediscovering ? "saving" : "idle",
              spec: { type: "action" },
              valueText: isRediscovering ? "查找中…" : "重新查找",
              onActivate: () => {
                if (isRediscovering) return;
                setRediscoveringPluginId(p.id);
                void api
                  .mediaPluginRediscover(p.id)
                  .then((res) => {
                    setPlugins((prev) => prev.map((x) => (x.id === p.id ? res.data : x)));
                    toast.push({
                      kind: "info",
                      title: res.data.available ? `已找到 ${p.name}` : `未找到 ${p.name}`,
                      body: res.data.resolvedBinaryPath ?? res.data.availabilityReason ?? undefined,
                    });
                  })
                  .catch(() => {})
                  .finally(() =>
                    setRediscoveringPluginId((prev) => (prev === p.id ? null : prev)),
                  );
              },
            },
          );
        }
        if (p.capabilities.includes("media_web")) {
          items.push({
            k: `plugin_media_url_${p.id}`,
            label: `${p.name} · 网页地址`,
            desc: p.serviceUrl
              ? "需以 http:// 或 https:// 开头，留空清除"
              : "配置家庭 Emby 网页端地址（如 http://192.168.1.10:8096）",
            kind: "nav",
            spec: { type: "action" },
            valueText: p.serviceUrl || "未配置",
            onActivate: () => {
              setKbDraft(p.serviceUrl ?? "");
              setKbTarget({ kind: "pluginServiceUrl", pluginId: p.id, pluginName: p.name });
            },
          });
        }
        return items;
      }),
    ];

    // 5. Network & Storage
    const netSummary = formatConnectionSummary(netStatus, snapshot.online);
    const sortedWifi = netStatus?.wifiAvailable ? sortWifiNetworks(netStatus.wifiNetworks) : [];
    const detectedProxy = netStatus?.proxy.server?.trim() || "";
    const showQuickProxy = s.appProxyMode === "system" && !netStatus?.proxy.enabled && Boolean(detectedProxy);
    const netRows: SettingItem[] = [
      {
        k: "wifi_switch",
        group: "网络",
        label: "连接",
        desc: netStatus?.wifiAvailable
          ? `${netSummary.subtitle} · 周围发现 ${sortedWifi.length} 个网络`
          : netSummary.subtitle,
        kind: "nav",
        spec: { type: "action" },
        valueText: netSummary.title,
        onActivate: () => {
          void loadNetwork();
          setNetSheetOpen(true);
        },
      },
      {
        k: "app_proxy_mode",
        label: "软件代理",
        desc: "只影响本外壳获取封面、公告、成就与登录",
        kind: "edit",
        spec: {
          type: "segment",
          options: [
            { v: "system", label: "跟随系统" },
            { v: "custom", label: "自定义" },
            { v: "direct", label: "直连" },
          ],
        },
        value: s.appProxyMode,
        onChange: (v) => {
          const mode = v as AppProxyMode;
          void set("appProxyMode", mode).then(() => {
            toast.push({ kind: "info", title: `软件代理：${APP_PROXY_MODE_LABEL[mode]}` });
          });
        },
      },
      ...(showQuickProxy
        ? [
            {
              k: "app_proxy_quick",
              label: `一键使用检测到的代理（${detectedProxy}）`,
              desc: "仅本软件流量走该代理，不影响其他程序",
              kind: "nav" as const,
              highlight: true,
              spec: { type: "action" as const },
              valueText: "一键套用",
              onActivate: () => {
                void api
                  .settingsUpdate({ appProxyMode: "custom", appProxyUrl: detectedProxy })
                  .then(() => toast.push({ kind: "info", title: `已启用软件代理 ${detectedProxy}` }))
                  .catch(() => {});
              },
            },
          ]
        : []),
      {
        k: "app_proxy_url",
        label: "软件代理端口 / 地址",
        desc: "输入本地端口（如 7890），留空清除",
        kind: "nav",
        spec: { type: "action" },
        valueText: s.appProxyUrl || "未设置",
        onActivate: () => {
          setKbDraft(s.appProxyUrl ?? "");
          setKbTarget({ kind: "appProxyUrl" });
        },
      },
      {
        k: "net_proxy",
        label: "Windows 系统代理",
        desc: netStatus?.proxy.server ? `系统代理地址：${netStatus.proxy.server}` : "用户级系统代理开关",
        kind: "edit",
        spec: { type: "toggle" },
        value: Boolean(netStatus?.proxy.enabled),
        onChange: (v) => {
          void api
            .networkSetProxy(Boolean(v), netStatus?.proxy.server ?? null)
            .then((res) => setNetStatus(res.data))
            .catch(() => {});
        },
      },
      {
        k: "os_net",
        label: "Windows 网络设置",
        kind: "ext",
        valueText: "打开",
        onActivate: () => void api.systemOpenOsSettings("network").catch(() => {}),
      },
      {
        k: "storage",
        group: "存储",
        label: "下载与存储管理",
        desc: "查看下载队列、各磁盘空间占用与安全卸载",
        kind: "nav",
        spec: { type: "action" },
        valueText: "打开",
        onActivate: () => nav.go("downloads"),
      },
    ];

    // 6. Notifications & Night
    const notifyRows: SettingItem[] = [
      pToggle("dnd", "游戏中免打扰", "开启后运行游戏时仅记录通知，不打断画面", "通知"),
      pToggle(
        "notifyTrophy",
        "奖杯弹出提醒",
        "解锁奖杯时右上角弹出提示",
        undefined,
        s.dnd ? "先关闭「游戏中免打扰」后生效" : undefined,
      ),
      pToggle("notifyDownload", "下载完成与截图提醒"),
      pToggle("notifyBattery", "手柄低电量提醒"),
      pToggle("notifyUpdate", "游戏更新提醒"),
      pToggle("night", "夜间护眼滤镜", "暖色降亮，音量上限 30%，预告静音", "夜间护眼"),
      pChoice(
        "nightWindow",
        "自动夜间时段",
        [
          { v: "off", label: "关闭" },
          { v: "22-7", label: "22:00 – 07:00" },
          { v: "23-8", label: "23:00 – 08:00" },
        ],
      ),
    ];

    // 7. Theme, Motion & Home
    const presetRows: SettingItem[] = [
      pChoice(
        "preset",
        "主机配色",
        Object.entries(PRESETS).map(([v, p]) => ({ v, label: p.name })),
        "切换配色不改变游戏库与存档进度",
        "外观与动效",
        true,
      ),
      pToggle("dynamicColor", "动态主题色", "按游戏封面主色点亮光晕"),
      pChoice(
        "motion",
        "焦点动效",
        Object.entries(MOTION).map(([v, m]) => ({ v, label: m.name })),
        undefined,
        undefined,
        true,
      ),
      pToggle("focusSweep", "焦点光带"),
      pChoice(
        "homeBg",
        "主页背景",
        [
          { v: "trailer", label: "预告优先" },
          { v: "slideshow", label: "壁纸轮播" },
          { v: "static", label: "静态截图" },
        ],
        undefined,
        "主页与奖杯",
        true,
      ),
      pToggle("homeInfo", "游戏信息栏", "简介、类型、评分、手柄与中文支持、开发商与发行日期"),
      pChoice(
        "homeCount",
        "首页最近游戏上限",
        [5, 9, 12, 16].map((v) => ({ v, label: `${v} 款` })),
      ),
      pChoice(
        "homeSort",
        "首页排序",
        [
          { v: "recent", label: "最近游玩" },
          { v: "name", label: "名称" },
        ],
        undefined,
        undefined,
        true,
      ),
      pChoice(
        "coverAspect",
        "游戏库封面比例",
        [
          { v: "square", label: "方形" },
          { v: "portrait", label: "竖版 2:3" },
        ],
        "游戏库也可通过工具栏快捷切换",
        "游戏库外观",
        true,
      ),
      pToggle("libTitles", "游戏库常驻显示标题", "关闭后仅聚焦项显示标题"),
      pToggle("trailerAutoplay", "自动播放预告", undefined, "沉浸与奖杯"),
      pToggle("immersiveUi", "预告沉浸模式", "预告播放 5 秒无操作后隐藏界面"),
      pToggle("platinumCelebrate", "白金全屏庆祝"),
      {
        k: "try_plat",
        label: "预览白金庆祝",
        desc: "使用库内已白金的真实游戏触发预览",
        kind: snapshot.games.some((g) => g.platinum) ? "nav" : "dis",
        spec: { type: "action" },
        valueText: snapshot.games.some((g) => g.platinum) ? "预览" : "暂无白金游戏",
        onActivate: () => {
          const target = snapshot.games.find((g) => g.platinum);
          if (!target) return;
          void api.trophiesPreviewPlatinum(target.id).catch(() => {});
        },
      },
    ];

    // 7b. Boot & Startup Experience
    const bootModeOptions: { v: BootMode; label: string }[] = [
      { v: "builtin", label: "内置启动画面" },
      ...(s.bootMediaKind === "video" || s.bootMode === "video"
        ? [{ v: "video" as BootMode, label: "自定义视频" }]
        : []),
      ...(s.bootMediaKind === "image" || s.bootMode === "image"
        ? [{ v: "image" as BootMode, label: "自定义图片" }]
        : []),
    ];
    const hasCustomBootFile = Boolean(s.bootMediaName || s.bootMediaUrl || s.bootMode !== "builtin");
    const bootRows: SettingItem[] = [
      {
        k: "bootMode",
        group: "启动体验",
        label: "启动画面模式",
        desc:
          s.bootMediaMissing
            ? "自定义启动素材文件缺失或不可用，启动时将自动回退内置画面"
            : "选择 SOFALUD 启动画面，或导入自己的视频和图片",
        kind: "edit",
        state: bootModeState,
        errorText: bootModeErr,
        spec: { type: "choice", options: bootModeOptions },
        value: s.bootMode,
        onChange: (v) => void switchBootMode(v as BootMode),
      },
      {
        k: "bootImportVideo",
        label: "导入本地启动视频",
        desc: "支持 MP4 / WebM，最大 100 MB；视频发声期间不叠加启动声与背景音乐",
        kind: "nav",
        state:
          bootImportKind === "video"
            ? "saving"
            : bootImportErr?.kind === "video"
              ? "failed"
              : "idle",
        errorText: bootImportErr?.kind === "video" ? bootImportErr.message : null,
        spec: { type: "action" },
        valueText: bootImportKind === "video" ? "导入中…" : "选择视频",
        onActivate: () => void importBootMedia("video"),
      },
      {
        k: "bootImportImage",
        label: "导入本地启动图片",
        desc: "支持 PNG / JPG / WebP，最大 24 MB；移动或删除源文件后仍可正常启动",
        kind: "nav",
        state:
          bootImportKind === "image"
            ? "saving"
            : bootImportErr?.kind === "image"
              ? "failed"
              : "idle",
        errorText: bootImportErr?.kind === "image" ? bootImportErr.message : null,
        spec: { type: "action" },
        valueText: bootImportKind === "image" ? "导入中…" : "选择图片",
        onActivate: () => void importBootMedia("image"),
      },
      {
        k: "bootMediaCurrent",
        label: "当前启动素材",
        desc: s.bootMediaMissing
          ? "已保存的素材无法读取，请重新导入或恢复默认"
          : s.bootMediaName
            ? `已保存在本机 · ${s.bootMediaKind === "video" ? "本地视频" : "本地图片"}`
            : "使用 SOFALUD 启动画面与音效",
        kind: "ro",
        readonlyText: s.bootMediaMissing
          ? "素材缺失"
          : s.bootMediaName || "SOFALUD 内置",
      },
      {
        k: "bootPreview",
        group: "预览与外观",
        label: "全屏预览启动画面",
        desc: "使用当前音量与动效设置预览，按任意键返回",
        kind: "nav",
        spec: { type: "action" },
        valueText: "立即预览",
        onActivate: () => setBootPreviewOpen(true),
      },
      pToggle("particles", "启屏光尘粒子", "应用于内置启动画面及进入主界面的粒子转场；减少动效时自动关闭"),
      {
        k: "bootReset",
        label: "恢复默认启动画面",
        desc: hasCustomBootFile ? "切回 SOFALUD 启动画面并移除已导入的素材" : "当前已是默认内置启动画面",
        kind: hasCustomBootFile ? "nav" : "dis",
        state: bootResetState,
        errorText: bootResetErr,
        spec: { type: "action" },
        valueText: bootResetState === "saving" ? "恢复中…" : "恢复默认",
        onActivate: () => void resetBootMedia(),
      },
    ];

    // 8. Accessibility
    const a11yRows: SettingItem[] = [
      pChoice(
        "textSize",
        "文字大小",
        [
          { v: "normal", label: "标准" },
          { v: "large", label: "大" },
          { v: "xlarge", label: "特大" },
        ],
        "放大文字并自动减少游戏库列数，避免裁切",
        "阅读与对比",
        true,
      ),
      pToggle("highContrast", "高对比度", "加粗焦点黄环，提亮次要文字"),
      {
        k: "monoAudio",
        label: "单声道音频",
        desc: "将左右声道合并输出",
        kind: "edit",
        spec: { type: "toggle" },
        value: s.monoAudio,
        onChange: (v) => {
          const mono = Boolean(v);
          void api
            .audioSetVolume(Math.max(0, Math.min(1, s.volume / 100)), mono, { silent: true })
            .catch(() => {})
            .finally(() => void set("monoAudio", mono));
        },
      },
      {
        k: "reducedMotion",
        label: "减少动态效果",
        desc: "关闭过渡缩放与光带扫光动画",
        kind: "edit",
        spec: { type: "toggle" },
        value: s.motion === "reduced",
        onChange: (v) => void set("motion", Boolean(v) ? "reduced" : "soft"),
      },
    ];

    // 9. System
    const systemRows: SettingItem[] = [
      ...(recovery?.status === "pending" || recoveryLoadError
        ? [
            {
              k: "systemRecovery",
              group: "系统覆盖恢复",
              label: recovery?.status === "pending" ? "立即重试恢复系统设置" : "重新读取系统恢复状态",
              desc:
                recovery?.status === "pending"
                  ? recovery.nextStep ?? "上次游戏结束后仍有未恢复的显示或覆盖项"
                  : recoveryLoadError ?? "无法读取系统恢复状态",
              kind: "nav" as const,
              state: (recoveryRetrying || recoveryLoading
                ? "saving"
                : recoveryError || recoveryLoadError
                  ? "failed"
                  : "idle") as RowRuntimeState,
              errorText: recoveryError ?? recoveryLoadError,
              spec: { type: "action" as const },
              valueText: recovery?.status === "pending" ? "立即恢复" : "重试读取",
              highlight: true,
              onActivate: () => {
                if (recovery?.status === "pending") void retryRecovery();
                else void refreshRecovery();
              },
            },
          ]
        : []),
      pChoice(
        "powerDefault",
        "电源菜单默认项",
        [
          { v: "sleep", label: "睡眠" },
          { v: "off", label: "关机" },
        ],
        undefined,
        "电源与启动",
        true,
      ),
      pChoice(
        "autoSleep",
        "闲置自动睡眠",
        [0, 30, 60, 120].map((v) => ({
          v,
          label: v ? (v >= 60 ? `${v / 60} 小时` : `${v} 分钟`) : "从不",
        })),
        "运行游戏或下载期间不会触发自动睡眠",
      ),
      {
        k: "setup",
        label: "重新运行首次设置向导",
        desc: "重新确认手柄、电视画面与游戏库",
        kind: "nav",
        spec: { type: "action" },
        valueText: "进入向导",
        onActivate: () => nav.go("setup"),
      },
      {
        k: "win_update",
        label: "Windows 更新",
        kind: "ext",
        valueText: "打开",
        onActivate: () => void api.systemOpenOsSettings("windows_update").catch(() => {}),
      },
      {
        k: "version",
        group: "关于",
        label: "版本",
        kind: "ro",
        readonlyText: "SOFALUD · Modular Shell Console",
      },
    ];

    return [
      { id: "preset", name: "主题预设", rows: presetRows },
      { id: "boot", name: "启动画面", rows: bootRows },
      { id: "display", name: "显示与音频", rows: displayRows },
      {
        id: "pad",
        name: "手柄",
        rows: padRows,
        footNote: "这些设置只用于本外壳的菜单操作，不会改动游戏内的按键。",
      },
      { id: "accounts", name: "游戏库与平台", rows: platformRows },
      { id: "plugins", name: "媒体与插件", rows: pluginRows },
      { id: "net", name: "网络与存储", rows: netRows },
      { id: "notify", name: "通知与夜间", rows: notifyRows },
      { id: "a11y", name: "无障碍", rows: a11yRows },
      { id: "system", name: "系统", rows: systemRows },
    ];
  }, [
    s,
    set,
    nav,
    displayCaps,
    displayLoadError,
    loadDisplay,
    activeDisplay,
    activeDisplayState,
    caps,
    hdrWritable,
    vrrWritable,
    modeApplyState,
    modeApplyErr,
    hdrApplyState,
    hdrApplyErr,
    audio,
    audioLoadError,
    activeAudioDevices,
    currentAudioDevice,
    audioName,
    audioApplyState,
    audioApplyErr,
    loadAudio,
    recovery,
    recoveryLoading,
    recoveryLoadError,
    recoveryRetrying,
    recoveryError,
    refreshRecovery,
    retryRecovery,
    connectedPads,
    scanning,
    syncingProvider,
    syncingMedia,
    rediscoveringPluginId,
    syncStatus,
    snapshot.games,
    snapshot.online,
    steamAccounts,
    steamAcc,
    activeSteamAccount,
    accounts,
    plugins,
    netStatus,
    loadNetwork,
    loadAccounts,
    bootModeState,
    bootModeErr,
    bootImportKind,
    bootImportErr,
    bootResetState,
    bootResetErr,
    switchBootMode,
    importBootMedia,
    resetBootMedia,
  ]);

  useEffect(() => {
    if (!initialCat || appliedInitialCatRef.current === initialCat) return;
    const mappedId = CAT_ALIASES[initialCat] ?? initialCat;
    const targetIdx = cats.findIndex((c) => c.id === mappedId);
    if (targetIdx >= 0) {
      appliedInitialCatRef.current = initialCat;
      setCat(targetIdx);
      setPane("rows");
      setR(0);
    }
  }, [initialCat, cats]);

  const currentCat = cats[cat] ?? cats[0];
  const rows = currentCat.rows;
  useEffect(() => {
    setR((prev) => Math.min(prev, Math.max(0, rows.length - 1)));
  }, [rows.length]);

  useScrollFocused(rowsRef, r, {
    active: pane === "rows" && kbTarget === null && !netSheetOpen && !bootPreviewOpen,
    margin: 24,
    resetKey: currentCat.id,
  });

  const stepRow = (row: SettingItem, d: number) => {
    if (row.state === "saving") return;
    if (row.kind === "ro" || row.kind === "dis") {
      sfx.edge();
      toast.push({ kind: "info", title: row.kind === "ro" ? "该项为只读" : "当前项已禁用", body: row.desc });
      return;
    }
    setDir(d);
    if (row.kind === "ext" || row.spec?.type === "action" || !row.spec) {
      sfx.confirm();
      row.onActivate?.();
      return;
    }
    const next = stepOption(row.spec, row.value, d);
    if (next !== undefined) row.onChange?.(next);
  };

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (pane === "cats") {
        if (a === "up") cat > 0 ? (sfx.move("up"), setCat(cat - 1)) : sfx.edge();
        if (a === "down") cat < cats.length - 1 ? (sfx.move("down"), setCat(cat + 1)) : sfx.edge();
        if (a === "right" || a === "confirm") (sfx.open(), setPane("rows"), setR(0));
        if (a === "back") (sfx.back(), nav.back());
        return;
      }
      const row = rows[r];
      if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
      if (a === "down") r < rows.length - 1 ? (sfx.move("down"), setR(r + 1)) : sfx.edge();
      if (
        a === "left" &&
        (!row || row.spec?.type === "toggle" || row.spec?.type === "action" || !row.spec || row.kind === "ro" || row.kind === "ext" || row.kind === "dis")
      ) {
        sfx.back();
        setPane("cats");
        return;
      }
      if (a === "left" && row) stepRow(row, -1);
      if (a === "right" && row && row.spec && row.spec.type !== "action") stepRow(row, 1);
      if (a === "confirm" && row) {
        if (row.state === "failed" && row.spec?.type === "choice") {
          // Retry applying the current/failed option cleanly
          row.onChange?.(row.value);
        } else {
          stepRow(row, 1);
        }
      }
      if (a === "back") (sfx.back(), setPane("cats"));
    },
    kbTarget === null && !netSheetOpen && !bootPreviewOpen,
  );

  const handleKbDone = async (val: string) => {
    const target = kbTarget;
    setKbTarget(null);
    if (!target) return;
    const trimmed = val.trim();
    if (target.kind === "pluginApiKey") {
      if (!trimmed) return;
      try {
        const res = await api.pluginsUpdateConfig(target.pluginId, { apiKey: trimmed });
        setPlugins((prev) => prev.map((x) => (x.id === target.pluginId ? res.data : x)));
        toast.push({ kind: "info", title: `${target.pluginName} API Key 已保存` });
      } catch {
        // bridge toast
      }
    } else if (target.kind === "pluginBinaryPath") {
      try {
        const res = await api.pluginsUpdateConfig(target.pluginId, { binaryPath: trimmed || null });
        setPlugins((prev) => prev.map((x) => (x.id === target.pluginId ? res.data : x)));
        toast.push({
          kind: "info",
          title: target.isMediaLauncher
            ? trimmed
              ? `${target.pluginName} 程序位置已更新`
              : `已恢复自动查找 ${target.pluginName}`
            : trimmed
              ? "自定义路径已更新"
              : "已恢复内置 yt-dlp",
        });
      } catch {
        // bridge toast
      }
    } else if (target.kind === "pluginServiceUrl") {
      try {
        const res = await api.pluginsUpdateConfig(target.pluginId, { serviceUrl: trimmed || null });
        setPlugins((prev) => prev.map((x) => (x.id === target.pluginId ? res.data : x)));
        toast.push({
          kind: "info",
          title: trimmed ? `${target.pluginName} 网页地址已保存` : `已清除 ${target.pluginName} 网页地址`,
          body: trimmed || undefined,
        });
      } catch {
        // bridge toast
      }
    } else if (target.kind === "appProxyUrl") {
      try {
        if (trimmed) {
          await api.settingsUpdate({ appProxyMode: "custom", appProxyUrl: trimmed });
          toast.push({ kind: "info", title: "软件代理已生效", body: trimmed });
        } else {
          await api.settingsUpdate({ appProxyMode: "system", appProxyUrl: null });
          toast.push({ kind: "info", title: "已清除软件代理端口" });
        }
      } catch {
        // bridge toast
      }
    } else if (target.kind === "psnNpsso") {
      if (!trimmed) return;
      try {
        await api.accountsSubmitPsnNpsso(trimmed);
        toast.push({ kind: "info", title: "PlayStation (PSN) 已连接", body: "正在同步奖杯数据" });
        void loadAccounts();
      } catch {
        // bridge toast
      }
    }
  };

  const showPreview = currentCat.id === "preset" || currentCat.id === "boot";
  const reduced = s.motion === "reduced";
  const catSpring = reduced
    ? { duration: 0 }
    : { type: "spring" as const, stiffness: 420, damping: 32 };

  return (
    <div className="absolute inset-0 overflow-hidden bg-[var(--surface)]">
      <Backdrop
        images={[]}
        vignette="none"
        tint="radial-gradient(100% 80% at 80% 0%, color-mix(in srgb, var(--glow) 18%, #0b0f19), var(--surface) 65%)"
      />

      {/* Top Header */}
      <div className="absolute left-[96px] right-[96px] top-[46px] z-20 flex h-[68px] items-center gap-5">
        <button
          onClick={() => (sfx.back(), nav.back())}
          className="flex h-[52px] items-center gap-2 rounded-full pl-3 pr-5 text-[22px] text-white/80 hover:bg-white/10"
        >
          <ChevronLeft size={24} />
          <span>主页</span>
        </button>
        <h1 className="m-0 text-[34px] font-light text-white">设置</h1>
        <div className="flex-1" />
        {runningGame && <RunningChip game={runningGame} />}
        <StatusCluster />
      </div>

      {/* Left Category Navigation: text-only categories matching approved design */}
      <nav className="absolute left-[96px] top-[142px] z-10 flex w-[340px] flex-col gap-1">
        {cats.map((c, idx) => {
          const isSel = idx === cat;
          const isFx = pane === "cats" && idx === cat;
          return (
            <button
              key={c.id}
              data-settings-cat={c.id}
              onMouseEnter={() => (setCat(idx), setPane("cats"))}
              onClick={() => (setCat(idx), setPane("rows"), setR(0))}
              className="relative flex h-[58px] items-center justify-between rounded-[14px] px-6 text-left text-[20px] transition-colors"
              style={{
                color: isSel ? "#ffffff" : "rgba(255,255,255,0.58)",
              }}
            >
              {isSel && (
                <motion.span
                  layoutId="set-cat"
                  transition={catSpring}
                  className="absolute inset-0 rounded-[14px]"
                  style={{ background: isFx ? "rgba(255,255,255,.17)" : "rgba(255,255,255,.07)" }}
                />
              )}
              {isFx && (
                <motion.span
                  layoutId="set-cat-ring"
                  transition={catSpring}
                  className="focus-ring"
                  style={{ inset: -3, borderRadius: 17 }}
                />
              )}
              <span className="relative flex-1 truncate">{c.name}</span>
              {c.id === "system" && (recovery?.status === "pending" || Boolean(recoveryLoadError)) && (
                <span className="relative h-2.5 w-2.5 rounded-full bg-[#ffd84d]" />
              )}
            </button>
          );
        })}
      </nav>

      {/* Middle Settings Body */}
      <div
        ref={rowsRef}
        className="scrollbar-none absolute bottom-[112px] left-[476px] top-[142px] overflow-y-auto rounded-[24px] border border-white/8 p-4"
        style={{
          right: showPreview ? 548 : 96,
          background: "rgba(255,255,255,.035)",
        }}
      >
        {currentCat.id === "accounts" && <SyncStatusBanner title="账号与云端库同步" task={syncStatus.account} />}
        {currentCat.id === "plugins" && <SyncStatusBanner title="媒体与插件同步" task={syncStatus.media} />}
        {currentCat.id === "system" && ((recovery && recovery.status !== "clear") || recoveryLoadError) && (
          <div className="mb-6 px-2">
            <RecoveryCard
              recovery={recovery}
              loadError={recoveryLoadError}
              loading={recoveryLoading}
              retrying={recoveryRetrying}
              retryError={recoveryError}
              onRetry={() => void retryRecovery()}
              onReload={() => void refreshRecovery()}
            />
          </div>
        )}

        <div className="flex flex-col gap-1.5">
          {rows.map((rw, idx) => (
            <div key={rw.k} data-setting-row={rw.k}>
              {rw.group && (
                <div
                  className={`px-6 pb-2.5 text-[17px] tracking-wide text-[color:var(--faint)] ${
                    idx === 0 ? "pt-1" : "pt-6"
                  }`}
                >
                  {rw.group}
                </div>
              )}
              <SettingRow
                label={rw.label}
                desc={rw.desc}
                leading={rw.leading}
                kind={rw.kind}
                state={rw.state}
                errorText={rw.errorText}
                spec={rw.spec}
                value={rw.value}
                dir={dir}
                readonlyText={rw.readonlyText}
                valueText={rw.valueText}
                highlight={rw.highlight}
                focused={pane === "rows" && idx === r}
                onMouseEnter={() => (setPane("rows"), setR(idx))}
                onClick={() => (setPane("rows"), setR(idx), stepRow(rw, 1))}
              />
            </div>
          ))}
        </div>

        {currentCat.footNote && (
          <div className="mt-6 flex items-start gap-3 px-6 text-[17px] leading-relaxed text-[color:var(--faint)]">
            <Info size={19} className="mt-0.5 flex-none" />
            <span>{currentCat.footNote}</span>
          </div>
        )}
      </div>

      {/* Right Live Preview Panel for Theme Presets & Boot Experience */}
      {showPreview && (
        <div
          className="absolute bottom-[112px] right-[96px] top-[142px] w-[424px] overflow-hidden rounded-[24px] border border-white/8"
          style={{ background: "rgba(0,0,0,.28)" }}
        >
          <div className="px-6 pt-5 text-[15px] tracking-wide text-white/45">实时预览</div>
          <div className="absolute inset-x-0 bottom-0 top-[46px] p-6">
            {currentCat.id === "preset" ? (
              <div className="flex h-full flex-col gap-4">
                {Object.entries(PRESETS).map(([k, p]) => (
                  <div
                    key={k}
                    className="relative flex flex-1 items-center gap-4 rounded-[16px] p-4"
                    style={{ background: `linear-gradient(150deg, ${p.surface}, #000)` }}
                  >
                    {s.preset === k && (
                      <motion.span
                        layoutId="pv-preset"
                        transition={catSpring}
                        className="absolute -inset-[4px] rounded-[20px] border-[3px]"
                        style={{ borderColor: p.accent, boxShadow: `0 0 20px ${p.glow}66` }}
                      />
                    )}
                    <div className="flex gap-2">
                      {[0, 1, 2].map((i) => (
                        <span
                          key={i}
                          className="h-[46px] w-[46px] rounded-[10px]"
                          style={{
                            background: i === 0 ? p.accent : "rgba(255,255,255,.12)",
                            transform: i === 0 ? "scale(1.06)" : "none",
                          }}
                        />
                      ))}
                    </div>
                    <div>
                      <div className="text-[18px] font-medium">{p.name}</div>
                      <div className="text-[13px] text-white/55">{p.note}</div>
                    </div>
                  </div>
                ))}
                <div className="text-[13px] text-white/50">
                  {s.dynamicColor ? "动态主题色已开启" : "动态主题色已关闭"}
                </div>
              </div>
            ) : (
              <BootSettingsPreview s={s} onPreview={() => setBootPreviewOpen(true)} />
            )}
          </div>
        </div>
      )}

      <HintBar
        items={
          pane === "cats"
            ? [
                { g: "cross", label: "进入" },
                { g: "circle", label: "返回主页" },
              ]
            : [
                { g: "dpad", label: "调整" },
                { g: "cross", label: "选择" },
                { g: "circle", label: "返回分类" },
              ]
        }
      />

      {bootPreviewTransition && (
        <Ps5BootTransition
          reduced={s.motion === "reduced"}
          onDone={() => setBootPreviewTransition(false)}
        />
      )}

      {bootPreviewOpen && (
        <Boot
          initState={{ status: "ready", error: null }}
          previewMode
          onRevealStart={() => {
            if (s.particles && s.motion !== "reduced") {
              setBootPreviewTransition(true);
            }
          }}
          onDone={() => setBootPreviewOpen(false)}
        />
      )}

      <AnimatePresence>
        {netSheetOpen && (
          <NetworkSheet
            key="settings-network-sheet"
            status={netStatus}
            fallbackOnline={snapshot.online}
            onStatusChange={setNetStatus}
            onClose={() => setNetSheetOpen(false)}
            placement="center"
          />
        )}
      </AnimatePresence>

      <AnimatePresence>
        {kbTarget && (
          <Keyboard
            title={
              kbTarget.kind === "pluginApiKey"
                ? `输入 ${kbTarget.pluginName} API Key（仅安全写入）`
                : kbTarget.kind === "appProxyUrl"
                  ? "设置软件代理端口 / 地址（留空清除）"
                  : kbTarget.kind === "psnNpsso"
                    ? "粘贴 PlayStation NPSSO 令牌（或 ssocookie 页面整段 JSON）"
                    : kbTarget.kind === "pluginServiceUrl"
                      ? `配置 ${kbTarget.pluginName} 网页地址（留空清除）`
                      : kbTarget.isMediaLauncher
                        ? `配置 ${kbTarget.pluginName} 程序位置（留空自动查找）`
                        : `配置 ${kbTarget.pluginName} 的 yt-dlp 路径`
            }
            value={kbDraft}
            onChange={setKbDraft}
            onDone={(val) => void handleKbDone(val)}
            onClose={() => setKbTarget(null)}
            secure={kbTarget.kind === "pluginApiKey" || kbTarget.kind === "psnNpsso"}
            placeholder={
              kbTarget.kind === "pluginApiKey"
                ? "输入后安全保存，不显示明文"
                : kbTarget.kind === "appProxyUrl"
                  ? APP_PROXY_PLACEHOLDER
                  : kbTarget.kind === "psnNpsso"
                    ? "支持粘贴 {\"npsso\":\"...\"} 或 64 位 npsso 令牌"
                    : kbTarget.kind === "pluginServiceUrl"
                      ? "例如 http://192.168.1.10:8096"
                      : kbTarget.isMediaLauncher
                        ? "例如 C:\\Users\\Sofa\\AppData\\Local\\Programs\\EmbyView\\EmbyView.exe"
                        : "例如 C:\\Tools\\yt-dlp.exe"
            }
            suggestions={kbTarget.kind === "appProxyUrl" ? APP_PROXY_SUGGESTIONS : undefined}
          />
        )}
      </AnimatePresence>
    </div>
  );
}

function SyncStatusBanner({ title, task }: { title: string; task: SyncTaskStatus }) {
  const hasActivity =
    task.running || task.total > 0 || task.succeeded > 0 || task.failed > 0 || Boolean(task.lastError);
  if (!hasActivity) return null;
  const pct =
    task.total > 0 ? Math.min(100, Math.round((task.current / task.total) * 100)) : task.running ? 35 : 0;

  return (
    <div
      className={`mb-5 rounded-[20px] border px-6 py-4 ${
        task.lastError
          ? "border-rose-400/35 bg-rose-500/12"
          : "border-white/12 bg-white/[.06]"
      }`}
    >
      <div className="flex items-center justify-between gap-3 text-[19px]">
        <div className="flex items-center gap-2.5 font-medium text-white">
          {task.running ? (
            <RefreshCw size={18} className="animate-spin text-[color:var(--glow)]" />
          ) : task.lastError ? (
            <AlertTriangle size={18} className="text-rose-300" />
          ) : (
            <CheckCircle2 size={18} className="text-emerald-300" />
          )}
          <span>{title}</span>
        </div>
        <span className="tabular text-[17px] text-[color:var(--dim)]">
          {task.running
            ? task.total > 0
              ? `${task.current} / ${task.total}`
              : "进行中"
            : fmtSyncTime(task.updatedAt)}
        </span>
      </div>
      {task.running && (
        <div className="mt-3 h-[5px] overflow-hidden rounded-full bg-white/15">
          <div className="h-full rounded-full bg-white transition-[width] duration-300" style={{ width: `${pct}%` }} />
        </div>
      )}
      {task.lastError && <div className="mt-2 text-[16px] text-rose-200">{task.lastError}</div>}
    </div>
  );
}

function BootSettingsPreview({ s, onPreview }: { s: SettingsView; onPreview: () => void }) {
  const url = resolveMediaUrl(s.bootMediaUrl);
  const modeLabel =
    s.bootMode === "video" ? "自定义视频" : s.bootMode === "image" ? "自定义图片" : "SOFALUD 内置";
  return (
    <div className="flex h-full flex-col gap-5">
      <div
        onClick={onPreview}
        className="relative h-[220px] w-full cursor-pointer overflow-hidden rounded-[16px] border border-white/12 bg-black"
        style={{
          background:
            "radial-gradient(70% 60% at 50% 55%, color-mix(in srgb, var(--glow) 25%, #0a1020), #020308 75%)",
        }}
      >
        {s.bootMode === "image" && url && !s.bootMediaMissing ? (
          <img src={url} alt="启动图片预览" className="h-full w-full object-cover" />
        ) : s.bootMode === "video" && url && !s.bootMediaMissing ? (
          <video src={url} muted playsInline preload="metadata" className="h-full w-full object-cover" />
        ) : (
          <div className="relative flex h-full w-full flex-col items-center justify-center gap-3">
            <div
              className="pointer-events-none absolute inset-0"
              style={{
                background:
                  "radial-gradient(62% 85% at 18% 0%, rgba(238,202,176,.22) 0%, transparent 66%), radial-gradient(48% 36% at 22% 96%, rgba(138,192,210,.18) 0%, transparent 72%)",
              }}
            />
            <img
              src={sofaludEmblemUrl}
              alt="SOFALUD"
              className="relative h-14 w-14 object-contain drop-shadow-[0_8px_18px_rgba(0,0,0,.65)]"
            />
            <div className="relative pl-[0.35em] text-[20px] font-light tracking-[0.35em] text-white">
              SOFALUD
            </div>
          </div>
        )}
        <div className="absolute inset-0 bg-gradient-to-t from-black/75 via-transparent to-transparent" />
        <div className="absolute bottom-3 left-4 right-4 flex items-center justify-between text-[14px] text-white/85">
          <span className="flex items-center gap-1.5">
            {s.bootMode === "video" ? <Film size={15} /> : s.bootMode === "image" ? <ImageIcon size={15} /> : <Play size={14} />}
            {modeLabel}
          </span>
          <span className="rounded-full bg-white/15 px-2.5 py-0.5 text-[12px]">点击全屏预览</span>
        </div>
      </div>

      <div className="space-y-3 rounded-[16px] border border-white/10 bg-white/[.04] p-4 text-[14px] leading-relaxed text-white/70">
        <div className="font-medium text-white/90">支持格式与体积上限</div>
        <div>· 启动视频：MP4 / WebM，最大 100 MB</div>
        <div>· 启动图片：PNG / JPG / WebP，最大 24 MB</div>
        <div className="pt-1 text-white/55">
          导入后会保留一份副本，移动或删除原文件不影响使用。素材无法播放时，会使用 SOFALUD 启动画面。
        </div>
      </div>
    </div>
  );
}
