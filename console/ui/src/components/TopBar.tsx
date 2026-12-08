import { useEffect, useRef, useState, type ReactNode } from "react";
import { LayoutGroup, motion, type Transition } from "motion/react";
import {
  Bell,
  Download,
  Gamepad2,
  Moon,
  Power,
  RefreshCw,
  Search,
  Settings2,
  User,
  Wifi,
  WifiOff,
} from "lucide-react";
import { api, useAppSnapshot, useSyncStatus, useUserProfile } from "../lib/bridge";
import { nightActive, useMotion, useSettings } from "../lib/settings";
import { SmartImg } from "./SmartImg";

export const TOP_ITEMS = [
  "games",
  "media",
  "network",
  "search",
  "downloads",
  "notifications",
  "controllers",
  "settings",
  "profile",
  "power",
] as const;

export type TopItem = (typeof TOP_ITEMS)[number];

export interface TopBarProps {
  focus: TopItem | null;
  activeSection?: "games" | "media";
  visible?: boolean;
  recoveryPendingCount?: number;
  onPick?: (item: TopItem) => void;
  confirmPulse?: number;
}

function Clock() {
  const [t, setT] = useState(() => new Date());
  useEffect(() => {
    const id = window.setInterval(() => setT(new Date()), 15_000);
    return () => window.clearInterval(id);
  }, []);
  return (
    <span className="tabular text-[22px] font-light text-white/90">
      {t.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })}
    </span>
  );
}

/** Original PS5-style full-width top bar: Games / Media tabs on the left; status & system actions on the right. */
export function TopBar({
  focus,
  activeSection = "games",
  visible = true,
  recoveryPendingCount = 0,
  onPick,
  confirmPulse,
}: TopBarProps) {
  const snapshot = useAppSnapshot();
  const syncStatus = useSyncStatus();
  const userProfile = useUserProfile();
  const { s } = useSettings();
  const m = useMotion();
  const reduced = m.focus === 0;
  const brisk = !reduced && m.focus <= 80;

  useEffect(() => {
    void api.syncGetStatus({ silent: true }).catch(() => {});
  }, []);

  const activeSync = syncStatus.media.running
    ? { label: "媒体同步", task: syncStatus.media }
    : syncStatus.account.running
      ? { label: "账号同步", task: syncStatus.account }
      : null;
  const syncCapsuleText = activeSync
    ? activeSync.task.total > 0
      ? `同步中 ${activeSync.task.current}/${activeSync.task.total}`
      : activeSync.task.phase?.trim() || `${activeSync.label}中…`
    : null;

  const focusSpring: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 620, damping: 36, mass: 0.7 }
      : { type: "spring", stiffness: 380, damping: 30, mass: 0.85 };

  const itemScaleTransition: Transition = reduced
    ? { duration: 0 }
    : brisk
      ? { type: "spring", stiffness: 640, damping: 34, mass: 0.65 }
      : { type: "spring", stiffness: 420, damping: 28, mass: 0.8 };

  const [pressedId, setPressedId] = useState<TopItem | null>(null);
  const pulseTimerRef = useRef<number | null>(null);

  const triggerPulse = (id: TopItem) => {
    if (reduced) return;
    if (pulseTimerRef.current !== null) window.clearTimeout(pulseTimerRef.current);
    setPressedId(id);
    pulseTimerRef.current = window.setTimeout(() => {
      setPressedId(null);
      pulseTimerRef.current = null;
    }, brisk ? 90 : 130);
  };

  useEffect(() => {
    if (!confirmPulse || !focus) return;
    triggerPulse(focus);
  }, [confirmPulse]);

  useEffect(() => {
    return () => {
      if (pulseTimerRef.current !== null) window.clearTimeout(pulseTimerRef.current);
    };
  }, []);

  const night = nightActive(s);
  const badgeCount = snapshot.unreadNoticeCount + recoveryPendingCount;
  const connectedPads = snapshot.controllers.filter((c) => c.connected).length;
  const activeDl = snapshot.downloads.find((d) => d.status === "downloading");
  const dlProgress =
    activeDl && activeDl.totalBytes && activeDl.totalBytes > 0 && activeDl.downloadedBytes !== null
      ? Math.max(0, Math.min(1, activeDl.downloadedBytes / activeDl.totalBytes))
      : null;

  const handlePick = (id: TopItem) => {
    triggerPulse(id);
    onPick?.(id);
  };

  const icon = (id: TopItem, node: ReactNode, title: string) => {
    const isFocused = focus === id;
    const isPressed = pressedId === id;
    return (
      <motion.button
        key={id}
        title={title}
        aria-label={title}
        onClick={() => handlePick(id)}
        animate={{ scale: isPressed ? 0.92 : isFocused ? 1.07 : 1 }}
        whileTap={reduced ? undefined : { scale: 0.92 }}
        transition={itemScaleTransition}
        className="relative flex h-[52px] w-[52px] items-center justify-center rounded-full text-white/90 hover:bg-white/10"
      >
        {isFocused && (
          <>
            <motion.span layoutId="topbar-focus-pill" transition={focusSpring} className="topbar-focus-pill" />
            <motion.span
              layoutId="topbar-focus-ring"
              transition={focusSpring}
              className="focus-ring"
              style={{ ["--r" as string]: "999px", inset: -4 }}
            />
          </>
        )}
        <span className="relative z-10 flex items-center justify-center">{node}</span>
      </motion.button>
    );
  };

  const sectionTab = (id: "games" | "media", label: string) => {
    const isActive = activeSection === id;
    const isFocused = focus === id;
    return (
      <motion.button
        key={id}
        data-top-tab={id}
        aria-current={isActive ? "page" : undefined}
        onClick={() => handlePick(id)}
        animate={{ scale: pressedId === id ? 0.94 : isFocused ? 1.04 : 1 }}
        transition={itemScaleTransition}
        className={`relative flex h-[52px] items-center rounded-full px-5 text-[24px] outline-none transition-colors ${
          isActive || isFocused ? "font-semibold text-white" : "font-normal text-white/60 hover:text-white/85"
        }`}
      >
        {isFocused && (
          <>
            <motion.span layoutId="topbar-focus-pill" transition={focusSpring} className="topbar-focus-pill" />
            <motion.span
              layoutId="topbar-focus-ring"
              transition={focusSpring}
              className="focus-ring"
              style={{ ["--r" as string]: "999px", inset: -2, borderRadius: 999 }}
            />
          </>
        )}
        <span className="relative z-10">{label}</span>
        {isActive && !isFocused && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute bottom-1 left-5 right-5 h-[3px] rounded-full bg-white"
          />
        )}
      </motion.button>
    );
  };

  return (
    <LayoutGroup id="ps5-topbar">
      <div
        className="absolute left-0 right-0 top-0 z-20 flex h-[110px] items-center justify-between px-[78px]"
        style={{
          opacity: visible ? 1 : 0,
          transform: visible ? "none" : "translateY(-20px)",
          transition: "opacity 500ms ease, transform 500ms ease",
        }}
      >
        {/* Left section: Games / Media */}
        <div className="flex items-center gap-2">
          {sectionTab("games", "游戏")}
          {sectionTab("media", "媒体")}
        </div>

        {/* Right utility actions & clock */}
        <div className="flex items-center gap-3.5">
          {activeSync && syncCapsuleText && (
            <span className="blur-surface mr-1 flex max-w-[230px] items-center gap-2 rounded-full border border-white/15 bg-white/10 px-3.5 py-2 text-[15px] text-white/90">
              <RefreshCw size={15} className="flex-none animate-spin text-[color:var(--glow)]" />
              <span className="tabular truncate">{syncCapsuleText}</span>
            </span>
          )}
          {!snapshot.online && (
            <span className="blur-surface mr-1 flex items-center gap-2 rounded-full bg-white/10 px-4 py-2 text-[16px] text-white/85">
              <WifiOff size={16} /> 离线
            </span>
          )}
          {night && (
            <span className="blur-surface mr-1 flex items-center gap-2 rounded-full bg-amber-200/15 px-4 py-2 text-[16px] text-amber-100/90">
              <Moon size={16} /> 夜间
            </span>
          )}

          {icon(
            "network",
            <span className="relative flex items-center justify-center">
              {snapshot.online ? (
                <Wifi size={23} strokeWidth={1.8} />
              ) : (
                <>
                  <WifiOff size={23} strokeWidth={1.8} className="text-rose-400" />
                  <span className="absolute -right-1.5 -top-1.5 h-[9px] w-[9px] rounded-full bg-rose-500 ring-2 ring-[#0b0f1a]" />
                </>
              )}
            </span>,
            snapshot.online ? "网络状态 · 已连接" : "网络状态 · 离线",
          )}
          {icon("search", <Search size={25} strokeWidth={1.8} />, "搜索游戏")}
          {icon(
            "downloads",
            <span className="relative flex items-center justify-center">
              {dlProgress !== null && snapshot.online && (
                <svg width="44" height="44" className="absolute -rotate-90">
                  <circle cx="22" cy="22" r="19" fill="none" stroke="rgba(255,255,255,.15)" strokeWidth="2.5" />
                  <circle
                    cx="22"
                    cy="22"
                    r="19"
                    fill="none"
                    stroke="var(--glow)"
                    strokeWidth="2.5"
                    strokeLinecap="round"
                    strokeDasharray={119.4}
                    strokeDashoffset={119.4 * (1 - dlProgress)}
                  />
                </svg>
              )}
              <Download size={22} strokeWidth={1.8} />
            </span>,
            "下载与存储",
          )}
          {icon(
            "notifications",
            <span className="relative">
              <Bell size={24} strokeWidth={1.8} />
              {badgeCount > 0 && (
                <span
                  className="tabular absolute -right-2.5 -top-2 flex h-[20px] min-w-[20px] items-center justify-center rounded-full px-1 text-[12px] font-bold text-black"
                  style={{ background: recoveryPendingCount > 0 ? "#ffd84d" : "var(--glow)" }}
                >
                  {badgeCount > 99 ? "99+" : badgeCount}
                </span>
              )}
            </span>,
            recoveryPendingCount > 0 ? "通知 · 有待恢复的系统设置" : "通知",
          )}
          {icon(
            "controllers",
            <span className="relative">
              <Gamepad2 size={24} strokeWidth={1.8} className={connectedPads ? "text-white/90" : "text-white/40"} />
              {connectedPads > 0 && (
                <span className="absolute -bottom-1.5 -right-2 rounded-full bg-emerald-400/90 px-1.5 text-[11px] font-bold leading-[16px] text-black">
                  {connectedPads}P
                </span>
              )}
            </span>,
            "控制中心与手柄",
          )}
          {icon("settings", <Settings2 size={25} strokeWidth={1.8} />, "设置")}
          {icon(
            "profile",
            <SmartImg
              key={userProfile.avatar ?? "topbar-avatar-fallback"}
              srcs={[userProfile.avatar]}
              alt={userProfile.displayName}
              className="h-[42px] w-[42px] rounded-full object-cover ring-2 ring-white/25"
              fallback={
                <span className="flex h-[42px] w-[42px] items-center justify-center rounded-full bg-white/15 text-[17px] font-semibold text-white ring-2 ring-white/20">
                  {userProfile.displayName ? userProfile.displayName.slice(0, 1).toUpperCase() : <User size={20} />}
                </span>
              }
            />,
            `${userProfile.displayName || "用户"} · 账号绑定`,
          )}
          {icon("power", <Power size={24} strokeWidth={1.8} />, "电源")}

          <span className="ml-3">
            <Clock />
          </span>
        </div>
      </div>
    </LayoutGroup>
  );
}
