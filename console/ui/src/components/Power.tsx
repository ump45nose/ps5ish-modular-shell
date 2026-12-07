import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Dialog, Menu } from "./Dialog";
import { api, useAppSnapshot, type PowerKind } from "../lib/bridge";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";

interface PendingConfirm {
  kind: PowerKind;
  confirmToken: string;
  waitMs: number;
  runningGameId: string | null;
}

export interface PowerMenuProps {
  onClose: () => void;
  onPowerModeChange?: (mode: PowerKind | null) => void;
}

/** Small PS5-style power window: sleep is default; running-game guard & 3s maintenance desktop exit. */
export function PowerMenu({ onClose, onPowerModeChange }: PowerMenuProps) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const [confirm, setConfirm] = useState<PendingConfirm | null>(null);
  const [busy, setBusy] = useState(false);

  const runningGameId =
    snapshot.session.lifecycle === "launching" ||
    snapshot.session.lifecycle === "launcher_transition" ||
    snapshot.session.lifecycle === "running"
      ? snapshot.session.gameId
      : null;

  const gameTitleById = (id: string | null) =>
    id ? snapshot.games.find((g) => g.id === id)?.title ?? id : null;

  const requestPower = async (kind: PowerKind, confirmToken?: string) => {
    if (busy) return;
    setBusy(true);
    if (kind === "sleep") {
      setConfirm(null);
      onPowerModeChange?.("sleep");
      onClose();
      try {
        await api.powerAction("sleep", confirmToken);
      } catch {
        // Normalized error surfaced by bridge toast
      } finally {
        onPowerModeChange?.(null);
        setBusy(false);
      }
      return;
    }
    try {
      const res = await api.powerAction(kind, confirmToken);
      if (res.data.status === "accepted") {
        setConfirm(null);
        onPowerModeChange?.(kind);
        onClose();
        return;
      }
      const notBeforeMs = new Date(res.data.notBefore).getTime();
      const rawWait = Number.isNaN(notBeforeMs) ? 0 : Math.max(0, notBeforeMs - Date.now());
      const waitMs = kind === "exit_desktop" ? Math.max(3000, rawWait) : rawWait;
      setConfirm({
        kind,
        confirmToken: res.data.confirmToken,
        waitMs,
        runningGameId: res.data.runningGameId ?? runningGameId,
      });
    } catch {
      // Normalized error surfaced by bridge toast
    } finally {
      setBusy(false);
    }
  };

  const baseItems: { kind: PowerKind; label: string; hint?: string }[] = [
    { kind: "sleep", label: "进入睡眠模式", hint: s.powerDefault === "sleep" ? "默认" : undefined },
    { kind: "shutdown", label: "关闭电源", hint: s.powerDefault === "off" ? "默认" : undefined },
    { kind: "restart", label: "重新启动" },
    { kind: "exit_desktop", label: "维护：退出到 Windows 桌面" },
  ];

  const ordered =
    s.powerDefault === "off"
      ? [baseItems[1], baseItems[0], ...baseItems.slice(2)]
      : baseItems;

  const confirmGameName = gameTitleById(confirm?.runningGameId ?? runningGameId);

  return (
    <>
      <div className="absolute inset-0 z-[71] bg-black/35" onClick={onClose} />
      {!confirm && (
        <Menu
          title="电源"
          style={{ right: 96, bottom: 150, width: 440, zIndex: 72 }}
          onClose={onClose}
          items={ordered.map((it) => ({
            label: it.label,
            hint: it.hint,
            run: () => void requestPower(it.kind),
          }))}
        />
      )}

      <AnimatePresence>
        {confirm && (confirm.kind === "shutdown" || confirm.kind === "restart") && (
          <Dialog
            key={`pwr-${confirm.kind}`}
            title={
              confirmGameName
                ? `《${confirmGameName}》仍在运行`
                : confirm.kind === "shutdown"
                  ? "确认关闭电源？"
                  : "确认重新启动？"
            }
            body={
              confirm.kind === "shutdown"
                ? "关闭电源会结束当前运行中的游戏，未保存的进度可能会丢失。建议改为进入睡眠模式。"
                : "重新启动会结束当前运行中的游戏，未保存的进度可能会丢失。"
            }
            buttons={[
              {
                label: "改为进入睡眠",
                tone: "primary",
                run: () => void requestPower("sleep"),
              },
              {
                label: confirm.kind === "shutdown" ? "仍然关闭电源" : "仍然重新启动",
                tone: "danger",
                delay: confirm.waitMs > 0 ? confirm.waitMs : undefined,
                run: () => void requestPower(confirm.kind, confirm.confirmToken),
              },
              {
                label: "取消",
                run: () => setConfirm(null),
              },
            ]}
            onCancel={() => setConfirm(null)}
          />
        )}

        {confirm && confirm.kind === "exit_desktop" && (
          <Dialog
            key="pwr-desktop"
            title="退出到 Windows 桌面？"
            body="仅用于维护与排查问题。为防止误触，请等待 3 秒后再确认退出。"
            buttons={[
              {
                label: "退出到桌面",
                tone: "danger",
                delay: confirm.waitMs,
                run: () => {
                  toast.push({ kind: "info", title: "正在退出到 Windows 桌面" });
                  void requestPower("exit_desktop", confirm.confirmToken);
                },
              },
              {
                label: "取消",
                run: () => setConfirm(null),
              },
            ]}
            initial={1}
            onCancel={() => setConfirm(null)}
          />
        )}
      </AnimatePresence>
    </>
  );
}

export interface PowerOverlayProps {
  mode: PowerKind | null;
}

const POWER_COPY: Record<PowerKind, { title: string; sub: string; color: string }> = {
  sleep: {
    title: "正在进入睡眠模式…",
    sub: "按手柄主页键或电源键可随时唤醒",
    color: "#ff9a3c",
  },
  shutdown: {
    title: "正在关闭电源…",
    sub: "请勿断开主机电源",
    color: "#ffffff",
  },
  restart: {
    title: "正在重新启动…",
    sub: "系统将在重启后自动返回控制台界面",
    color: "#ffffff",
  },
  exit_desktop: {
    title: "正在退出到 Windows 桌面…",
    sub: "维护模式 · 可随时从桌面重新启动 SOFALUD",
    color: "#9fc7ff",
  },
};

/** Full-screen power transition curtain displayed once backend accepts a power action. */
export function PowerOverlay({ mode }: PowerOverlayProps) {
  if (!mode) return null;
  const copy = POWER_COPY[mode];

  return (
    <motion.div
      className="absolute inset-0 z-[95] flex flex-col items-center justify-center gap-6 bg-black"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.45 }}
    >
      <span
        className="h-[6px] w-[120px] rounded-full"
        style={{
          background: copy.color,
          boxShadow: `0 0 22px ${copy.color}`,
          animation: "rec 1.4s infinite",
        }}
      />
      <div className="text-[26px] font-light text-white/90">{copy.title}</div>
      <div className="text-[16px] text-white/45">{copy.sub}</div>
    </motion.div>
  );
}
