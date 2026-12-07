import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Cable,
  ExternalLink,
  Globe,
  Link2,
  Lock,
  RefreshCw,
  Shield,
  Sparkles,
  Wifi,
  WifiHigh,
  WifiLow,
  WifiOff,
  WifiZero,
} from "lucide-react";
import { Keyboard } from "./Keyboard";
import { OptionValue } from "./Options";
import {
  api,
  onInvalidatedDomain,
  type AppProxyMode,
  type NetworkStatusView,
  type WifiNetworkView,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { useSettings } from "../lib/settings";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";

export const APP_PROXY_MODE_LABEL: Record<AppProxyMode, string> = {
  system: "跟随系统",
  custom: "自定义端口",
  direct: "直连",
};

export const APP_PROXY_MODES: AppProxyMode[] = ["system", "custom", "direct"];
export const APP_PROXY_PLACEHOLDER = "7890 或 127.0.0.1:7890 或 socks5://127.0.0.1:7890";
export const APP_PROXY_SUGGESTIONS = ["7890", "7897", "10808", "10809", "socks5://127.0.0.1:7890"];

export function sortWifiNetworks(networks: WifiNetworkView[]): WifiNetworkView[] {
  return [...networks].sort((a, b) => {
    if (a.connected !== b.connected) return a.connected ? -1 : 1;
    if (a.saved !== b.saved) return a.saved ? -1 : 1;
    if (b.signalPercent !== a.signalPercent) return b.signalPercent - a.signalPercent;
    return a.ssid.localeCompare(b.ssid);
  });
}

export function formatConnectionSummary(
  net: NetworkStatusView | null,
  fallbackOnline: boolean,
): { title: string; subtitle: string; kind: NetworkStatusView["connectionKind"] } {
  if (!net) {
    return {
      title: fallbackOnline ? "网络已连接" : "离线",
      subtitle: fallbackOnline ? "正在读取网络状态…" : "当前未连接到网络",
      kind: fallbackOnline ? "other" : "offline",
    };
  }
  const adapterSuffix = net.activeAdapter ? `网卡：${net.activeAdapter}` : "";
  if (net.connectionKind === "ethernet") {
    return {
      title: "有线以太网",
      subtitle: adapterSuffix || "有线连接正常",
      kind: "ethernet",
    };
  }
  if (net.connectionKind === "wifi") {
    const activeNet = net.wifiNetworks.find((w) => w.connected || w.ssid === net.activeWifiSsid);
    const sig = activeNet ? ` · 信号 ${activeNet.signalPercent}%` : "";
    return {
      title: net.activeWifiSsid ? `Wi-Fi · ${net.activeWifiSsid}` : "Wi-Fi 已连接",
      subtitle: `${adapterSuffix ? `${adapterSuffix}${sig}` : sig.replace(/^ · /, "") || "无线连接正常"}`,
      kind: "wifi",
    };
  }
  if (net.connectionKind === "offline" || !net.online) {
    return {
      title: "离线",
      subtitle: net.wifiAvailable ? "可从下方列表连接 Wi-Fi" : "未检测到可用网络连接",
      kind: "offline",
    };
  }
  return {
    title: "已连接网络",
    subtitle: adapterSuffix || "在线服务可用",
    kind: "other",
  };
}

function WifiSignalIcon({ pct, size = 18 }: { pct: number; size?: number }) {
  if (pct >= 75) return <Wifi size={size} />;
  if (pct >= 45) return <WifiHigh size={size} />;
  if (pct >= 20) return <WifiLow size={size} />;
  return <WifiZero size={size} />;
}

type SheetRow =
  | { kind: "scan"; key: string }
  | { kind: "app_proxy_mode"; key: string }
  | { kind: "app_proxy_quick_apply"; key: string; server: string }
  | { kind: "app_proxy_url"; key: string }
  | { kind: "proxy"; key: string }
  | { kind: "wifi"; key: string; wifi: WifiNetworkView }
  | { kind: "os_network"; key: string };

type SheetKbMode =
  | { kind: "wifiPw"; ssid: string }
  | { kind: "appProxy" };

export interface NetworkSheetProps {
  status: NetworkStatusView | null;
  fallbackOnline: boolean;
  onStatusChange: (next: NetworkStatusView) => void;
  onClose: () => void;
  placement?: "control-center" | "center";
}

export function NetworkSheet({
  status,
  fallbackOnline,
  onStatusChange,
  onClose,
  placement = "control-center",
}: NetworkSheetProps) {
  const { s } = useSettings();
  const [idx, setIdx] = useState(0);
  const [scanning, setScanning] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [kbMode, setKbMode] = useState<SheetKbMode | null>(null);
  const [kbDraft, setKbDraft] = useState("");
  const listRef = useRef<HTMLDivElement>(null);
  const kbOpen = kbMode !== null;

  const refreshStatus = useCallback(async () => {
    const res = await api.networkGetStatus({ silent: true }).catch(() => null);
    if (res) onStatusChange(res.data);
  }, [onStatusChange]);

  useEffect(() => {
    void refreshStatus();
    return onInvalidatedDomain("network", () => void refreshStatus());
  }, [refreshStatus]);

  const sortedWifi = useMemo(
    () => (status?.wifiAvailable ? sortWifiNetworks(status.wifiNetworks) : []),
    [status?.wifiAvailable, status?.wifiNetworks],
  );

  const detectedProxyServer = status?.proxy.server?.trim() || "";
  const showQuickApplyProxy =
    s.appProxyMode === "system" && !status?.proxy.enabled && Boolean(detectedProxyServer);

  const rows = useMemo<SheetRow[]>(() => {
    const list: SheetRow[] = [
      { kind: "scan", key: "scan" },
      { kind: "app_proxy_mode", key: "app_proxy_mode" },
      ...(showQuickApplyProxy
        ? [
            {
              kind: "app_proxy_quick_apply" as const,
              key: "app_proxy_quick_apply",
              server: detectedProxyServer,
            },
          ]
        : []),
      { kind: "app_proxy_url", key: "app_proxy_url" },
      { kind: "proxy", key: "proxy" },
      ...sortedWifi.map((wifi) => ({ kind: "wifi" as const, key: `wifi:${wifi.ssid}`, wifi })),
      { kind: "os_network", key: "os_network" },
    ];
    return list;
  }, [sortedWifi, showQuickApplyProxy, detectedProxyServer]);

  useEffect(() => {
    setIdx((cur) => Math.min(cur, Math.max(0, rows.length - 1)));
  }, [rows.length]);

  useScrollFocused(listRef, idx, { active: !kbOpen, margin: 20 });

  const handleScan = useCallback(async () => {
    if (scanning) return;
    setScanning(true);
    try {
      const res = await api.networkScanWifi();
      onStatusChange(res.data);
      toast.push({
        kind: "info",
        title: "Wi-Fi 列表已刷新",
        body: res.data.wifiAvailable ? `发现 ${res.data.wifiNetworks.length} 个无线网络` : "当前设备无可用 Wi-Fi 网卡",
      });
    } catch {
      // Error surfaced by bridge toast
    } finally {
      setScanning(false);
    }
  }, [scanning, onStatusChange]);

  const handleCycleAppProxyMode = useCallback(
    async (delta: 1 | -1 = 1) => {
      if (busyKey) return;
      const curIdx = Math.max(0, APP_PROXY_MODES.indexOf(s.appProxyMode));
      const next = APP_PROXY_MODES[(curIdx + delta + APP_PROXY_MODES.length) % APP_PROXY_MODES.length];
      setBusyKey("app_proxy_mode");
      sfx.move(delta < 0 ? "left" : "right");
      try {
        await api.settingsUpdate({ appProxyMode: next });
        toast.push({
          kind: "info",
          title: `软件代理模式：${APP_PROXY_MODE_LABEL[next]}`,
          body:
            next === "custom"
              ? s.appProxyUrl
                ? `当前代理：${s.appProxyUrl}（立即生效）`
                : "尚未填写端口，点击下方「设置软件代理端口」输入（如 7890）"
              : next === "direct"
                ? "软件直连网络，不使用代理（立即生效）"
                : "跟随 Windows 系统代理（立即生效）",
        });
      } catch {
        // Error surfaced by bridge toast
      } finally {
        setBusyKey(null);
      }
    },
    [busyKey, s.appProxyMode, s.appProxyUrl],
  );

  const handleQuickApplyDetectedProxy = useCallback(
    async (server: string) => {
      if (busyKey) return;
      setBusyKey("app_proxy_quick_apply");
      sfx.confirm();
      try {
        await api.settingsUpdate({ appProxyMode: "custom", appProxyUrl: server });
        toast.push({
          kind: "info",
          title: `软件已切换为独立代理 ${server}（立即生效）`,
          body: "无需开启 Windows 全局系统代理，仅本软件流量走该代理",
        });
      } catch {
        // Error surfaced by bridge toast
      } finally {
        setBusyKey(null);
      }
    },
    [busyKey],
  );

  const handleToggleProxy = useCallback(async () => {
    if (busyKey) return;
    const curEnabled = Boolean(status?.proxy.enabled);
    const server = status?.proxy.server ?? null;
    setBusyKey("proxy");
    sfx.toggle(!curEnabled);
    try {
      const res = await api.networkSetProxy(!curEnabled, server);
      onStatusChange(res.data);
      toast.push({
        kind: "info",
        title: res.data.proxy.enabled ? "系统代理已开启" : "系统代理已关闭",
        body: res.data.proxy.server ?? undefined,
      });
    } catch {
      // Error surfaced by bridge toast
    } finally {
      setBusyKey(null);
    }
  }, [busyKey, status?.proxy.enabled, status?.proxy.server, onStatusChange]);

  const handleWifiAction = useCallback(
    async (wifi: WifiNetworkView) => {
      if (busyKey) return;
      if (wifi.connected) {
        setBusyKey(`wifi:${wifi.ssid}`);
        sfx.confirm();
        try {
          const res = await api.networkDisconnectWifi();
          onStatusChange(res.data);
          toast.push({ kind: "info", title: "已断开 Wi-Fi", body: wifi.ssid });
        } catch {
          // Error surfaced by bridge toast
        } finally {
          setBusyKey(null);
        }
        return;
      }
      if (wifi.saved || !wifi.secured) {
        setBusyKey(`wifi:${wifi.ssid}`);
        sfx.confirm();
        try {
          const res = await api.networkConnectWifi(wifi.ssid, null);
          onStatusChange(res.data);
          toast.push({ kind: "info", title: "已连接 Wi-Fi", body: wifi.ssid });
        } catch {
          // Error surfaced by bridge toast
        } finally {
          setBusyKey(null);
        }
        return;
      }
      // Unsaved secured Wi-Fi: open secure OSK for password entry.
      sfx.open();
      setKbDraft("");
      setKbMode({ kind: "wifiPw", ssid: wifi.ssid });
    },
    [busyKey, onStatusChange],
  );

  const handleKbDone = useCallback(
    async (raw: string) => {
      const mode = kbMode;
      setKbMode(null);
      setKbDraft("");
      if (!mode) return;
      if (mode.kind === "wifiPw") {
        if (!raw) return;
        setBusyKey(`wifi:${mode.ssid}`);
        try {
          const res = await api.networkConnectWifi(mode.ssid, raw);
          onStatusChange(res.data);
          toast.push({ kind: "info", title: "已连接 Wi-Fi", body: mode.ssid });
        } catch {
          // Bridge error toast never receives the password.
        } finally {
          setBusyKey(null);
        }
        return;
      }
      const trimmed = raw.trim();
      setBusyKey("app_proxy_url");
      try {
        if (trimmed) {
          await api.settingsUpdate({ appProxyMode: "custom", appProxyUrl: trimmed });
          const shown = /^\d+$/.test(trimmed) ? `http://127.0.0.1:${trimmed}` : trimmed;
          toast.push({
            kind: "info",
            title: "软件代理端口已生效",
            body: `已切为自定义端口 · ${shown}`,
          });
        } else {
          await api.settingsUpdate({ appProxyMode: "system", appProxyUrl: null });
          toast.push({
            kind: "info",
            title: "已清除软件代理端口",
            body: "已切回跟随系统代理（立即生效）",
          });
        }
      } catch {
        // Error surfaced by bridge toast
      } finally {
        setBusyKey(null);
      }
    },
    [kbMode, onStatusChange],
  );

  const activateRow = useCallback(
    (row: SheetRow) => {
      if (row.kind === "scan") {
        sfx.confirm();
        void handleScan();
      } else if (row.kind === "app_proxy_mode") {
        void handleCycleAppProxyMode(1);
      } else if (row.kind === "app_proxy_quick_apply") {
        void handleQuickApplyDetectedProxy(row.server);
      } else if (row.kind === "app_proxy_url") {
        if (busyKey) return;
        sfx.open();
        setKbDraft(s.appProxyUrl ?? "");
        setKbMode({ kind: "appProxy" });
      } else if (row.kind === "proxy") {
        void handleToggleProxy();
      } else if (row.kind === "wifi") {
        void handleWifiAction(row.wifi);
      } else if (row.kind === "os_network") {
        sfx.confirm();
        void api.systemOpenOsSettings("network").catch(() => {});
      }
    },
    [
      busyKey,
      s.appProxyUrl,
      handleScan,
      handleCycleAppProxyMode,
      handleQuickApplyDetectedProxy,
      handleToggleProxy,
      handleWifiAction,
    ],
  );

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (a === "up") idx > 0 ? (sfx.move("up"), setIdx(idx - 1)) : sfx.edge();
      if (a === "down") idx < rows.length - 1 ? (sfx.move("down"), setIdx(idx + 1)) : sfx.edge();
      if (a === "confirm" && rows[idx]) activateRow(rows[idx]);
      if ((a === "left" || a === "right") && rows[idx]?.kind === "app_proxy_mode") {
        void handleCycleAppProxyMode(a === "left" ? -1 : 1);
      }
      if ((a === "left" || a === "right") && rows[idx]?.kind === "proxy") {
        void handleToggleProxy();
      }
      if (a === "square") {
        sfx.confirm();
        void handleScan();
      }
      if (a === "back") {
        sfx.back();
        onClose();
      }
    },
    !kbOpen,
  );

  const summary = formatConnectionSummary(status, fallbackOnline);
  const proxyEnabled = Boolean(status?.proxy.enabled);
  const proxyServer = status?.proxy.server ?? null;

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.16 }}
      className="absolute inset-0 z-[72]"
    >
      <div
        className={`absolute inset-0 ${placement === "center" ? "bg-black/55" : "bg-transparent"}`}
        onClick={() => {
          if (!kbOpen) {
            sfx.back();
            onClose();
          }
        }}
      />

      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.97 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={{ opacity: 0, y: 10, scale: 0.97 }}
        transition={{ duration: 0.18 }}
        className={
          placement === "control-center"
            ? "blur-surface absolute bottom-[132px] right-[360px] flex max-h-[600px] w-[600px] flex-col rounded-[22px] border border-white/12 p-4 text-left shadow-2xl"
            : "blur-surface absolute left-1/2 top-1/2 flex max-h-[700px] w-[660px] -translate-x-1/2 -translate-y-1/2 flex-col rounded-[24px] border border-white/12 p-5 text-left shadow-2xl"
        }
        style={{ background: "rgba(24,28,40,.98)" }}
      >
        {/* Status Header */}
        <div className="flex items-center justify-between gap-4 border-b border-white/10 px-3 pb-3.5 pt-1">
          <div className="flex min-w-0 items-center gap-3.5">
            <span
              className="flex h-[42px] w-[42px] flex-none items-center justify-center rounded-full"
              style={{
                background:
                  summary.kind === "offline"
                    ? "rgba(251,191,36,.16)"
                    : "color-mix(in srgb, var(--glow) 22%, rgba(255,255,255,.08))",
              }}
            >
              {summary.kind === "ethernet" ? (
                <Cable size={21} className="text-emerald-300" />
              ) : summary.kind === "wifi" ? (
                <Wifi size={21} className="text-emerald-300" />
              ) : summary.kind === "offline" ? (
                <WifiOff size={21} className="text-amber-300" />
              ) : (
                <Globe size={21} className="text-emerald-300" />
              )}
            </span>
            <div className="min-w-0">
              <div className="truncate text-[19px] font-medium text-white">{summary.title}</div>
              <div className="truncate text-[13px] text-white/55">{summary.subtitle}</div>
            </div>
          </div>
          <span className="flex-none text-[13px] text-white/45">□ 刷新 · ○ 返回</span>
        </div>

        {/* Scrollable Interactive Rows (padded so focus-ring is never clipped) */}
        <div ref={listRef} className="scrollbar-none mt-2 flex-1 overflow-y-auto px-2 py-2">
          <div className="flex flex-col gap-1.5">
            {rows.map((row, rowIdx) => {
              const focused = rowIdx === idx && !kbOpen;
              const isBusy = busyKey === row.key;

              if (row.kind === "scan") {
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between rounded-[14px] px-4 py-3"
                    style={{
                      background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.04)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="flex items-center gap-3 text-[17px]">
                      <RefreshCw
                        size={18}
                        className={scanning ? "animate-spin text-[color:var(--glow)]" : "text-white/75"}
                      />
                      <span>{scanning ? "正在扫描 Wi-Fi 列表…" : "刷新 Wi-Fi 列表"}</span>
                    </div>
                    <span className="text-[14px] text-white/50">
                      {status?.wifiAvailable ? `${sortedWifi.length} 个网络` : "无 Wi-Fi 网卡"}
                    </span>
                  </div>
                );
              }

              if (row.kind === "app_proxy_mode") {
                const modeLabel = APP_PROXY_MODE_LABEL[s.appProxyMode] ?? "跟随系统";
                const sub = isBusy
                  ? "正在切换软件代理模式…"
                  : s.appProxyMode === "custom"
                    ? s.appProxyUrl
                      ? `当前端口：${s.appProxyUrl}（立即生效）`
                      : "已选自定义端口，点击下方填写端口号（如 7890）"
                    : s.appProxyMode === "direct"
                      ? "Steam 扫码 / 成就 / 插件直连网络，不走代理"
                      : "Steam 扫码 / 成就 / 插件跟随 Windows 系统代理";
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between gap-4 rounded-[14px] px-4 py-3"
                    style={{
                      background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.04)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2.5 text-[17px]">
                        <Globe
                          size={18}
                          className={s.appProxyMode === "custom" ? "text-[color:var(--glow)]" : "text-white/70"}
                        />
                        <span>软件代理模式</span>
                      </div>
                      <div className="mt-0.5 truncate text-[13px] text-white/50">{sub}</div>
                    </div>
                    <span
                      className="flex-none rounded-full px-3 py-1 text-[13px] font-medium"
                      style={{
                        background: focused
                          ? "#fff"
                          : s.appProxyMode === "custom"
                            ? "color-mix(in srgb, var(--glow) 22%, rgba(255,255,255,.08))"
                            : "rgba(255,255,255,.1)",
                        color: focused ? "#0b0d12" : "#fff",
                      }}
                    >
                      {modeLabel}
                    </span>
                  </div>
                );
              }

              if (row.kind === "app_proxy_quick_apply") {
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between gap-3 rounded-[14px] px-4 py-3"
                    style={{
                      background: focused
                        ? "rgba(255,255,255,.16)"
                        : "color-mix(in srgb, var(--glow) 16%, rgba(255,255,255,.05))",
                      boxShadow: focused
                        ? undefined
                        : "inset 0 0 0 1px color-mix(in srgb, var(--glow) 40%, transparent)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2.5 text-[17px] font-medium text-white">
                        <Sparkles size={18} className="flex-none text-[color:var(--glow)]" />
                        <span className="truncate">一键使用检测到的代理（{row.server}）</span>
                      </div>
                      <div className="mt-0.5 truncate text-[13px] text-white/65">
                        {isBusy
                          ? "正在应用软件独立代理…"
                          : "检测到本机代理地址（Windows 系统代理当前关闭），点击仅对本软件启用"}
                      </div>
                    </div>
                    <span
                      className="flex-none rounded-full px-3 py-1 text-[13px] font-medium"
                      style={{
                        background: focused
                          ? "#fff"
                          : "color-mix(in srgb, var(--glow) 28%, rgba(255,255,255,.12))",
                        color: focused ? "#0b0d12" : "#fff",
                      }}
                    >
                      一键套用
                    </span>
                  </div>
                );
              }

              if (row.kind === "app_proxy_url") {
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between gap-3 rounded-[14px] px-4 py-3"
                    style={{
                      background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.04)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2.5 text-[17px]">
                        <Link2 size={18} className="text-[color:var(--glow)]" />
                        <span>设置软件代理端口</span>
                      </div>
                      <div className="mt-0.5 truncate text-[13px] text-white/50">
                        {isBusy
                          ? "正在保存代理端口…"
                          : s.appProxyUrl
                            ? `当前：${s.appProxyUrl}（输入端口号如 7890 即刻生效）`
                            : "直接输入本地端口号（如 7890）立即启用自定义代理"}
                      </div>
                    </div>
                    <span
                      className="max-w-[200px] flex-none truncate rounded-full px-3 py-1 text-[13px]"
                      style={{
                        background: focused ? "#fff" : "rgba(255,255,255,.1)",
                        color: focused ? "#0b0d12" : "rgba(255,255,255,.78)",
                      }}
                    >
                      {s.appProxyUrl ?? "按 ✕ 设置"}
                    </span>
                  </div>
                );
              }

              if (row.kind === "proxy") {
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between gap-4 rounded-[14px] px-4 py-3"
                    style={{
                      background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.04)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2.5 text-[17px]">
                        <Shield size={18} className={proxyEnabled ? "text-[color:var(--glow)]" : "text-white/65"} />
                        <span>Windows 系统代理</span>
                      </div>
                      <div className="mt-0.5 truncate text-[13px] text-white/50">
                        {isBusy
                          ? "正在切换系统代理…"
                          : proxyServer
                            ? `地址：${proxyServer}`
                            : "当前用户级系统代理开关，免管理员提权"}
                      </div>
                    </div>
                    <OptionValue spec={{ type: "toggle" }} value={proxyEnabled} dir={1} focused={focused} />
                  </div>
                );
              }

              if (row.kind === "wifi") {
                const w = row.wifi;
                const actionHint = isBusy
                  ? "处理中…"
                  : w.connected
                    ? "按 ✕ 断开"
                    : w.saved || !w.secured
                      ? "按 ✕ 连接"
                      : "按 ✕ 输密码";
                return (
                  <div
                    key={row.key}
                    data-focus-item={focused ? "true" : undefined}
                    onMouseEnter={() => setIdx(rowIdx)}
                    onClick={() => {
                      setIdx(rowIdx);
                      activateRow(row);
                    }}
                    className="relative flex cursor-pointer items-center justify-between gap-3 rounded-[14px] px-4 py-3"
                    style={{
                      background: focused
                        ? "rgba(255,255,255,.14)"
                        : w.connected
                          ? "rgba(52,211,153,.10)"
                          : "rgba(255,255,255,.04)",
                    }}
                  >
                    {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                    <div className="flex min-w-0 flex-1 items-center gap-3">
                      <span className={w.connected ? "text-emerald-300" : "text-white/75"}>
                        <WifiSignalIcon pct={w.signalPercent} size={19} />
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-[17px] font-medium">{w.ssid}</span>
                          {w.secured && <Lock size={14} className="flex-none text-white/50" />}
                          {w.connected && (
                            <span className="flex-none rounded-full bg-emerald-400/20 px-2 py-0.5 text-[12px] font-medium text-emerald-300">
                              已连接
                            </span>
                          )}
                          {!w.connected && w.saved && (
                            <span className="flex-none rounded-full bg-white/12 px-2 py-0.5 text-[12px] text-white/75">
                              已保存
                            </span>
                          )}
                        </div>
                        <div className="mt-0.5 text-[13px] text-white/45">
                          信号 {w.signalPercent}%{w.secured ? " · 加密" : " · 开放"}
                        </div>
                      </div>
                    </div>
                    <span
                      className="flex-none rounded-full px-3 py-1 text-[13px]"
                      style={{
                        background: focused ? "#fff" : "rgba(255,255,255,.1)",
                        color: focused ? "#0b0d12" : "rgba(255,255,255,.7)",
                      }}
                    >
                      {actionHint}
                    </span>
                  </div>
                );
              }

              return (
                <div
                  key={row.key}
                  data-focus-item={focused ? "true" : undefined}
                  onMouseEnter={() => setIdx(rowIdx)}
                  onClick={() => {
                    setIdx(rowIdx);
                    activateRow(row);
                  }}
                  className="relative mt-1 flex cursor-pointer items-center justify-between rounded-[14px] px-4 py-3"
                  style={{
                    background: focused ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.04)",
                  }}
                >
                  {focused && <span className="focus-ring" style={{ inset: -2, borderRadius: 15 }} />}
                  <div className="flex items-center gap-3 text-[16px] text-white/85">
                    <ExternalLink size={17} className="text-[color:var(--glow)]" />
                    <span>打开 Windows 高级网络设置</span>
                  </div>
                  <span className="text-[13px] text-white/45">以太网 / VPN</span>
                </div>
              );
            })}

            {status && !status.wifiAvailable && (
              <div className="px-4 py-2 text-[13px] text-white/45">
                未检测到可用 Wi-Fi 适配器；可使用上方代理开关或打开 Windows 高级网络设置。
              </div>
            )}
            {status?.wifiAvailable && sortedWifi.length === 0 && (
              <div className="px-4 py-2 text-[13px] text-white/45">
                暂未发现周围 Wi-Fi，可按 □ 或点击「刷新 Wi-Fi 列表」重新扫描。
              </div>
            )}
          </div>
        </div>
      </motion.div>

      <AnimatePresence>
        {kbMode !== null && (
          <Keyboard
            key={kbMode.kind === "wifiPw" ? "net-wifi-pw-kb" : "net-app-proxy-kb"}
            title={
              kbMode.kind === "wifiPw"
                ? `输入 Wi-Fi 密码 · ${kbMode.ssid}`
                : "设置软件代理端口 / 地址（留空清除并跟随系统）"
            }
            value={kbDraft}
            onChange={setKbDraft}
            onDone={(val) => void handleKbDone(val)}
            onClose={() => {
              setKbMode(null);
              setKbDraft("");
            }}
            secure={kbMode.kind === "wifiPw"}
            placeholder={
              kbMode.kind === "wifiPw"
                ? "输入无线网络密码（不回显、不记录）"
                : APP_PROXY_PLACEHOLDER
            }
            suggestions={kbMode.kind === "appProxy" ? APP_PROXY_SUGGESTIONS : undefined}
          />
        )}
      </AnimatePresence>
    </motion.div>
  );
}
