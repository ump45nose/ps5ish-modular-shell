import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Monitor, RefreshCw } from "lucide-react";
import {
  api,
  normalizeIpcError,
  onInvalidatedDomain,
  useAppSnapshot,
  type RecoveryView,
} from "../lib/bridge";
import { formatRecoveryField } from "../lib/launchArgs";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";

export function useSystemRecovery() {
  const snapshot = useAppSnapshot();
  const [recovery, setRecovery] = useState<RecoveryView | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [retrying, setRetrying] = useState(false);
  const [retryError, setRetryError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.systemRecoveryGet({ silent: true });
      setRecovery(res.data);
      setLoadError(null);
      if (res.data.status === "clear") setRetryError(null);
    } catch (err) {
      const norm = normalizeIpcError(err);
      if (norm.code !== "unsupported") {
        setLoadError(norm.message || "无法读取系统恢复状态");
      }
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, snapshot.session.lifecycle]);

  useEffect(() => onInvalidatedDomain("display", () => void refresh()), [refresh]);

  const retry = useCallback(async () => {
    if (retrying) return null;
    setRetrying(true);
    setRetryError(null);
    try {
      const res = await api.systemRecoveryRetry({ silent: true });
      setRecovery(res.data);
      setLoadError(null);
      if (res.data.status === "clear") {
        sfx.toggle(true);
        toast.push({ kind: "info", title: "系统设置已恢复", body: "之前的游戏覆盖已还原为原设置" });
      } else {
        sfx.edge();
        setRetryError(res.data.nextStep ?? "仍有未恢复的设置项，请确认显示器连接后重试");
      }
      return res.data;
    } catch (err) {
      sfx.edge();
      const msg = normalizeIpcError(err).message || "恢复重试失败，请稍后再试";
      setRetryError(msg);
      return null;
    } finally {
      setRetrying(false);
    }
  }, [retrying]);

  return { recovery, loading, loadError, retrying, retryError, refresh, retry };
}

export function RecoveryCard({
  recovery,
  loadError = null,
  loading = false,
  retrying,
  retryError,
  onRetry,
  onReload,
  onDismiss,
  compact = false,
  focusedAction = null,
}: {
  recovery: RecoveryView | null;
  loadError?: string | null;
  loading?: boolean;
  retrying: boolean;
  retryError: string | null;
  onRetry: () => void;
  onReload?: () => void;
  onDismiss?: () => void;
  compact?: boolean;
  focusedAction?: "retry" | "dismiss" | null;
}) {
  if (loadError && (!recovery || recovery.status === "clear")) {
    return (
      <div className="rounded-[20px] border border-rose-400/35 bg-rose-500/12 px-6 py-5">
        <div className="flex items-start gap-4">
          <span className="flex h-[48px] w-[48px] flex-none items-center justify-center rounded-full bg-rose-500/20 text-rose-200">
            <AlertTriangle size={24} />
          </span>
          <div className="min-w-0 flex-1">
            <div className={`font-medium text-white ${compact ? "text-[21px]" : "text-[23px]"}`}>
              无法读取系统恢复状态
            </div>
            <p className="mt-1.5 text-[17px] leading-relaxed text-rose-100/85">{loadError}</p>
            {onReload && (
              <div className="mt-4 flex flex-wrap items-center gap-3">
                <button
                  onClick={onReload}
                  disabled={loading}
                  className={`ms-btn ms-btn-primary h-[52px] px-6 text-[18px] ${
                    focusedAction === "retry" ? "is-focus" : ""
                  } ${loading ? "is-disabled" : ""}`}
                >
                  {loading ? (
                    <>
                      <span className="h-4 w-4 animate-spin rounded-full border-2 border-current border-r-transparent" />
                      正在重试…
                    </>
                  ) : (
                    <>
                      <RefreshCw size={18} />
                      重试读取
                    </>
                  )}
                </button>
                {onDismiss && (
                  <button
                    onClick={onDismiss}
                    className={`ms-btn h-[52px] px-6 text-[18px] ${
                      focusedAction === "dismiss" ? "is-focus" : ""
                    }`}
                  >
                    稍后处理
                  </button>
                )}
              </div>
            )}
          </div>
        </div>
      </div>
    );
  }

  if (!recovery || recovery.status === "clear") return null;

  const isPending = recovery.status === "pending";
  const fields = recovery.pendingFields.map(formatRecoveryField);
  const targetSummary = fields.map((f) => `${f.title}（${f.targetText}）`).join("、");

  return (
    <div
      className={`rounded-[20px] border px-6 py-5 ${
        isPending
          ? "border-amber-300/30 bg-white/[.08]"
          : "border-white/12 bg-white/[.05]"
      }`}
    >
      <div className="flex items-start gap-4">
        <span className="flex h-[48px] w-[48px] flex-none items-center justify-center rounded-full bg-white/10 text-amber-200">
          {isPending ? <Monitor size={24} /> : <CheckCircle2 size={24} className="text-emerald-300" />}
        </span>
        <div className="min-w-0 flex-1">
          <div className={`font-medium text-white ${compact ? "text-[21px]" : "text-[23px]"}`}>
            {isPending ? "上次游戏结束后，部分系统设置尚未恢复" : "游戏运行中 · 系统覆盖受保护"}
          </div>
          <p className="mt-1.5 text-[17px] leading-relaxed text-[color:var(--dim)]">
            {targetSummary ? `待还原目标：${targetSummary}。` : ""}
            {recovery.nextStep ? ` ${recovery.nextStep}` : isPending ? " 请确认显示器或设备已连接后重试。" : " 退出当前游戏后将自动恢复原设置。"}
          </p>
          {retryError && (
            <div className="mt-2.5 flex items-start gap-2 rounded-[12px] bg-rose-500/18 px-3.5 py-2 text-[16px] text-rose-200">
              <AlertTriangle size={17} className="mt-0.5 flex-none" />
              <span>{retryError}</span>
            </div>
          )}
          {isPending && (
            <div className="mt-4 flex flex-wrap items-center gap-3">
              <button
                onClick={onRetry}
                disabled={retrying}
                className={`ms-btn ms-btn-primary h-[52px] px-6 text-[18px] ${
                  focusedAction === "retry" ? "is-focus" : ""
                } ${retrying ? "is-disabled" : ""}`}
              >
                {retrying ? (
                  <>
                    <span className="h-4 w-4 animate-spin rounded-full border-2 border-current border-r-transparent" />
                    正在恢复…
                  </>
                ) : (
                  <>
                    <RefreshCw size={18} />
                    立即重试恢复
                  </>
                )}
              </button>
              {onDismiss && (
                <button
                  onClick={onDismiss}
                  className={`ms-btn h-[52px] px-6 text-[18px] ${
                    focusedAction === "dismiss" ? "is-focus" : ""
                  }`}
                >
                  稍后处理
                </button>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
