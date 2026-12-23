import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronLeft, ExternalLink, HardDrive, Pause, Play, RefreshCw, ShieldAlert, Trash2, WifiOff } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { PlatformIcon } from "../components/PlatformIcon";
import { RunningChip, StatusCluster } from "../components/RunningChip";
import { SmartImg } from "../components/SmartImg";
import { Dialog } from "../components/Dialog";
import {
  api,
  onDownloadsProgress,
  onInvalidatedDomain,
  useAppSnapshot,
  type DownloadActionKind,
  type DownloadControl,
  type DownloadsSnapshot,
  type DownloadView,
  type GameView,
  type StorageDrive,
  type StorageSummary,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { useTabIndicator } from "../lib/useTabIndicator";
import { useSettings } from "../lib/settings";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import { formatBytes, SOURCE_NAME } from "./HomeInfo";
import type { Nav } from "../App";

const TABS = ["下载", "更新", "存储"] as const;

const STATUS_LABEL: Record<DownloadView["status"], string> = {
  downloading: "下载中",
  queued: "排队中",
  paused: "已暂停",
  complete: "已完成",
  unknown: "同步中",
};

const PLATFORM_LABEL = {
  steam: "Steam",
  epic: "Epic Games",
  xbox: "Xbox",
  library: "游戏库",
} as const;

function fmtGb(bytes: number | null): string {
  if (bytes === null || bytes < 0) return "—";
  if (bytes === 0) return "0 MB";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 100) return `${Math.round(gb)} GB`;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  return `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MB`;
}

const stripUncPrefix = (s: string) => s.replace(/^\\\\\?\\/, "");
const normalizeDriveKey = (id: string) => stripUncPrefix(id).replace(/\\+$/, "").toUpperCase();

function fmtSpeed(bps: number | null): string | null {
  if (!bps || bps <= 0) return null;
  const mbps = bps / (1024 * 1024);
  return mbps >= 1 ? `${mbps.toFixed(1)} MB/s` : `${Math.round(bps / 1024)} KB/s`;
}

function fmtEta(sec: number | null): string | null {
  if (!sec || sec <= 0) return null;
  if (sec > 3600) return `${Math.floor(sec / 3600)} 小时 ${Math.round((sec % 3600) / 60)} 分`;
  return `${Math.max(1, Math.round(sec / 60))} 分钟`;
}

interface StorageRow {
  game: GameView;
  driveId: string | null;
  sizeBytes: number | null;
  sizeSource: "manifest" | "measured" | "unknown";
  unavailableReason: string | null;
}

/** 下载与存储: Steam live download/update queue, real drive breakdown, game size ranking & safe uninstall. */
export function Downloads({ nav }: { nav: Nav }) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const reduced = s.motion === "reduced";
  const [tab, setTab] = useState(0);
  const [i, setI] = useState(0);
  const [dlSnap, setDlSnap] = useState<DownloadsSnapshot | null>(null);
  const [storage, setStorage] = useState<StorageSummary | null>(null);
  const [loadingDl, setLoadingDl] = useState(true);
  const [loadingStorage, setLoadingStorage] = useState(true);
  const [confirm, setConfirm] = useState<StorageRow | null>(null);
  const [busyUninstall, setBusyUninstall] = useState(false);

  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const sessionActive =
    snapshot.session.lifecycle === "launching" ||
    snapshot.session.lifecycle === "launcher_transition" ||
    snapshot.session.lifecycle === "running";
  const runningGameId = sessionActive ? snapshot.session.gameId : null;

  const lastDlRevRef = useRef(-1);

  const loadDownloads = useCallback(async (silent = true) => {
    try {
      const res = await api.downloadsGetSnapshot({ silent });
      lastDlRevRef.current = Math.max(lastDlRevRef.current, res.rev);
      setDlSnap(res.data);
    } catch {
      // Handled by bridge when non-silent
    } finally {
      setLoadingDl(false);
    }
  }, []);

  const loadStorage = useCallback(async (silent = true, retry = true) => {
    try {
      const res = await api.storageGetSummary({ silent });
      setStorage(res.data);
    } catch (err) {
      const code = typeof err === "object" && err !== null && "code" in err ? (err as { code?: string }).code : undefined;
      if (retry && code === "stale_session") {
        void loadStorage(silent, false);
        return;
      }
    } finally {
      setLoadingStorage(false);
    }
  }, []);

  useEffect(() => {
    void loadDownloads(true);
    void loadStorage(true);
  }, [loadDownloads, loadStorage]);

  useEffect(
    () =>
      onDownloadsProgress((ev) => {
        if (ev.rev <= lastDlRevRef.current) return;
        lastDlRevRef.current = ev.rev;
        void loadDownloads(true);
      }),
    [loadDownloads],
  );
  useEffect(() => onInvalidatedDomain("storage", () => void loadStorage(true)), [loadStorage]);

  const items = dlSnap?.items ?? snapshot.downloads;
  const installs = useMemo(() => {
    const active = items.find((d) => d.status === "downloading");
    return items.filter((d) => d.kind === "install" || (active && d.gameId === active.gameId));
  }, [items]);
  const updates = useMemo(() => items.filter((d) => d.kind === "update"), [items]);
  const tabIndicator = useTabIndicator(tab, `${s.textSize}-${installs.length}-${updates.length}`);

  const controlMap = useMemo(() => {
    const map = new Map<DownloadActionKind, DownloadControl>();
    for (const c of dlSnap?.controls ?? []) map.set(c.kind, c);
    return map;
  }, [dlSnap?.controls]);

  const drives = useMemo<StorageDrive[]>(() => {
    const map = new Map<string, StorageDrive>();
    for (const d of storage?.drives ?? []) {
      const key = normalizeDriveKey(d.id);
      const label = stripUncPrefix(d.label);
      const prev = map.get(key);
      if (!prev) {
        map.set(key, { ...d, id: key, label });
      } else {
        const gamesBytes =
          prev.gamesBytes !== null || d.gamesBytes !== null
            ? (prev.gamesBytes ?? 0) + (d.gamesBytes ?? 0)
            : null;
        const totalBytes = prev.totalBytes ?? d.totalBytes;
        const freeBytes = prev.freeBytes ?? d.freeBytes;
        map.set(key, {
          ...prev,
          label: prev.label.length >= label.length ? prev.label : label,
          totalBytes,
          freeBytes,
          gamesBytes,
          otherBytes:
            totalBytes !== null && freeBytes !== null
              ? Math.max(0, totalBytes - freeBytes - (gamesBytes ?? 0))
              : prev.otherBytes ?? d.otherBytes,
          unavailableReason: prev.unavailableReason && d.unavailableReason ? prev.unavailableReason : null,
        });
      }
    }
    return Array.from(map.values());
  }, [storage?.drives]);

  const storageRows = useMemo<StorageRow[]>(() => {
    const byId = new Map((storage?.games ?? []).map((g) => [g.gameId, g]));
    const rows: StorageRow[] = [];
    for (const game of snapshot.games) {
      if (!game.installed) continue;
      const sg = byId.get(game.id);
      rows.push({
        game,
        driveId: sg?.driveId ? stripUncPrefix(sg.driveId) : null,
        sizeBytes: sg?.sizeBytes ?? game.sizeBytes,
        sizeSource: sg?.sizeSource ?? (game.sizeBytes ? "manifest" : "unknown"),
        unavailableReason: sg?.unavailableReason ?? null,
      });
    }
    return rows.sort((a, b) => (b.sizeBytes ?? -1) - (a.sizeBytes ?? -1) || a.game.title.localeCompare(b.game.title, "zh"));
  }, [storage?.games, snapshot.games]);

  const len = tab === 0 ? installs.length : tab === 1 ? updates.length : storageRows.length;
  const clampedIdx = len > 0 ? Math.min(i, len - 1) : 0;
  useEffect(() => {
    if (i !== clampedIdx) setI(clampedIdx);
  }, [i, clampedIdx]);

  const runDownloadAction = useCallback(
    async (d: DownloadView, preferred: DownloadActionKind) => {
      const cap = controlMap.get(preferred);
      const kind: DownloadActionKind = cap?.available ? preferred : "open_platform";
      sfx.confirm();
      try {
        const res = await api.downloadsControl({ kind, gameId: d.gameId });
        const target = PLATFORM_LABEL[res.data.target];
        toast.push({
          kind: "info",
          title: kind === "open_platform" ? `已打开 ${target} 下载管理` : "已发送下载指令",
          body: cap && !cap.available ? `请在 ${target} 客户端中控制暂停或排序` : gamesById.get(d.gameId)?.title ?? d.gameId,
        });
      } catch {
        // Error surfaced by bridge
      }
    },
    [controlMap, gamesById],
  );

  const requestUninstall = useCallback(
    (row: StorageRow) => {
      if (runningGameId && row.game.id === runningGameId) {
        sfx.edge();
        toast.push({
          kind: "error",
          title: "无法卸载运行中的游戏",
          body: `《${row.game.title}》正在运行或启动中，请先关闭游戏后再卸载`,
        });
        return;
      }
      sfx.open();
      setConfirm(row);
    },
    [runningGameId],
  );

  const executeUninstall = useCallback(
    async (row: StorageRow) => {
      if (busyUninstall) return;
      if (runningGameId && row.game.id === runningGameId) {
        setConfirm(null);
        toast.push({
          kind: "error",
          title: "无法卸载运行中的游戏",
          body: `《${row.game.title}》正在运行中，请先关闭后再试`,
        });
        return;
      }
      setBusyUninstall(true);
      try {
        const res = await api.storageUninstall(row.game.id);
        setConfirm(null);
        if (res.data.status === "completed") {
          toast.push({
            kind: "info",
            title: `已从游戏库移除《${row.game.title}》`,
            body: "已为你打开安装目录，如需释放磁盘空间可手动删除目录",
          });
        } else {
          toast.push({
            kind: "info",
            title: `已打开 ${PLATFORM_LABEL[res.data.target]} 卸载界面`,
            body: `请在 ${PLATFORM_LABEL[res.data.target]} 中确认卸载《${row.game.title}》`,
          });
        }
        void loadStorage(true);
      } catch {
        setConfirm(null);
      } finally {
        setBusyUninstall(false);
      }
    },
    [busyUninstall, runningGameId, loadStorage],
  );

  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (a === "l1" || a === "r1") {
      sfx.tab();
      setTab((t) => (t + (a === "l1" ? 2 : 1)) % 3);
      setI(0);
      return;
    }
    if (a === "triangle") {
      sfx.confirm();
      if (tab === 2) void loadStorage(false);
      else void loadDownloads(false);
      toast.push({ kind: "info", title: tab === 2 ? "正在刷新存储占用…" : "正在刷新下载队列…" });
      return;
    }
    if (a === "square" && tab === 2) {
      sfx.open();
      void api.systemOpenOsSettings("storage").catch(() => {});
      return;
    }
    if (a === "up") clampedIdx > 0 ? (sfx.tick("up"), setI(clampedIdx - 1)) : sfx.edge();
    if (a === "down") clampedIdx < len - 1 ? (sfx.tick("down"), setI(clampedIdx + 1)) : sfx.edge();
    if (a === "confirm") {
      if (tab === 0 && installs[clampedIdx]) {
        const d = installs[clampedIdx];
        void runDownloadAction(d, d.status === "paused" ? "resume" : "pause");
      } else if (tab === 1 && updates[clampedIdx]) {
        void runDownloadAction(updates[clampedIdx], "prioritize");
      } else if (tab === 2 && storageRows[clampedIdx]) {
        requestUninstall(storageRows[clampedIdx]);
      } else {
        sfx.edge();
      }
    }
    if (a === "back") (sfx.back(), nav.back());
  }, !confirm);

  const canDirectControl = controlMap.get("pause")?.available || controlMap.get("resume")?.available;
  const confirmBody = confirm
    ? confirm.game.source === "local"
      ? "将从主机外壳移除该本地游戏条目并打开其安装目录，不会自动删除你的磁盘文件。"
      : `预计释放 ${formatBytes(confirm.sizeBytes) ?? "未知大小"}。确认后将调用 ${SOURCE_NAME[confirm.game.source]} 客户端完成卸载；存档、截图与奖杯记录会保留。`
    : "";

  return (
    <div
      className="absolute inset-0"
      style={{ background: "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)" }}
    >
      <div className="absolute left-[104px] right-[104px] top-[46px] flex h-[70px] items-center gap-5">
        <button
          onClick={() => (sfx.back(), nav.back())}
          className="flex h-[58px] items-center gap-2 rounded-full pl-4 pr-6 text-[24px] text-white/88 hover:bg-white/10"
        >
          <ChevronLeft size={26} />
          <span>返回</span>
        </button>
        <div className="text-[40px] font-light">下载与存储</div>
        <div className="flex-1" />
        <div className="flex items-center gap-3 text-[17px] text-white/80">
          {tab === 2 && (
            <button
              onClick={() => void api.systemOpenOsSettings("storage").catch(() => {})}
              className="ms-btn h-[48px] px-5 text-[17px]"
            >
              <ExternalLink size={16} /> □ 系统存储设置
            </button>
          )}
          <button
            onClick={() => {
              sfx.confirm();
              if (tab === 2) void loadStorage(false);
              else void loadDownloads(false);
            }}
            className="ms-btn h-[48px] px-5 text-[17px]"
          >
            <RefreshCw size={16} /> △ 刷新
          </button>
        </div>
        {runningGameId && gamesById.get(runningGameId) && (
          <RunningChip game={gamesById.get(runningGameId)!} />
        )}
        <StatusCluster />
      </div>

      <div
        ref={tabIndicator.containerRef}
        className="absolute left-[96px] right-[96px] top-[128px] flex h-[64px] items-end gap-12 border-b border-white/12"
      >
        {TABS.map((t, k) => (
          <button
            key={t}
            ref={tabIndicator.setItemRef(k)}
            onClick={() => {
              sfx.tab();
              setTab(k);
              setI(0);
            }}
            className="relative cursor-pointer pb-4 text-[23px]"
            style={{
              color: tab === k ? "#fff" : "rgba(255,255,255,.55)",
              fontWeight: tab === k ? 600 : 400,
              transition: "color 200ms ease",
            }}
          >
            {t}
            {k === 0 && installs.length > 0 && (
              <span className="ml-2 rounded-full bg-white/15 px-2 text-[13px] font-semibold text-white">{installs.length}</span>
            )}
            {k === 1 && updates.length > 0 && (
              <span className="ml-2 rounded-full bg-[color:var(--glow)] px-2 text-[13px] font-semibold text-black">{updates.length}</span>
            )}
          </button>
        ))}
        {tabIndicator.rect.ready && (
          <motion.span
            className="pointer-events-none absolute -bottom-px left-0 h-[3px] rounded-full bg-white"
            initial={false}
            animate={{ x: tabIndicator.rect.x, width: tabIndicator.rect.w }}
            transition={reduced ? { duration: 0 } : { type: "spring", stiffness: 420, damping: 34, mass: 0.85 }}
            style={{ boxShadow: "0 0 12px rgba(255,255,255,.45)" }}
          />
        )}
        {!snapshot.online && (
          <span className="mb-4 ml-auto flex items-center gap-2 rounded-full bg-amber-300/15 px-4 py-1.5 text-[16px] text-amber-200">
            <WifiOff size={17} /> 网络不可用 · 下载已暂停
          </span>
        )}
      </div>

      <AnimatePresence mode="wait">
        <motion.div
          key={tab}
          initial={{ opacity: 0, y: 12 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.2 }}
          className="absolute bottom-[110px] left-[96px] right-[96px] top-[230px]"
        >
          {tab === 0 && (
            loadingDl && installs.length === 0 ? (
              <div className="flex h-full items-center justify-center gap-3 text-[20px] text-white/50">
                <span className="h-5 w-5 animate-spin rounded-full border-2 border-white/25 border-t-white" />
                正在读取 Steam 下载队列…
              </div>
            ) : installs.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center gap-4 text-[20px] text-white/50">
                <div>没有进行中的下载</div>
                <button
                  onClick={() => void api.downloadsControl({ kind: "open_platform" }).catch(() => {})}
                  className="flex items-center gap-2 rounded-full bg-white/10 px-6 py-2.5 text-[16px] text-white/80 hover:bg-white/15"
                >
                  <ExternalLink size={16} /> 打开 Steam 下载页面
                </button>
              </div>
            ) : (
              <div className="space-y-4">
                {installs.map((d, k) => {
                  const focused = k === clampedIdx;
                  const active = k === 0;
                  const game = gamesById.get(d.gameId);
                  const pct =
                    d.totalBytes && d.totalBytes > 0 && d.downloadedBytes !== null
                      ? Math.max(0, Math.min(1, d.downloadedBytes / d.totalBytes))
                      : null;
                  const speedText = fmtSpeed(d.bytesPerSecond);
                  const etaText = fmtEta(d.etaSeconds);
                  return (
                    <div
                      key={d.gameId}
                      onMouseEnter={() => setI(k)}
                      onClick={() => void runDownloadAction(d, d.status === "paused" ? "resume" : "pause")}
                      className={`relative flex cursor-pointer items-center gap-6 rounded-[20px] px-6 ${focused ? "pop" : ""}`}
                      style={{
                        height: active ? 200 : 110,
                        background: focused ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)",
                        ["--r" as string]: "20px",
                      }}
                    >
                      <SmartImg
                        srcs={[game?.media.cover]}
                        className="rounded-[12px] bg-white/8 object-cover"
                        style={{ width: active ? 140 : 70, height: active ? 140 : 70, objectPosition: "50% 22%" }}
                        fallback={
                          <span
                            className="flex items-center justify-center rounded-[12px] bg-white/8 text-white/40"
                            style={{ width: active ? 140 : 70, height: active ? 140 : 70 }}
                          >
                            <HardDrive size={active ? 36 : 24} />
                          </span>
                        }
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-3">
                          <span className="truncate text-[22px] font-medium">{game?.title ?? d.gameId}</span>
                          <span className="inline-flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-0.5 text-[14px] text-white/75">
                            <PlatformIcon source={game?.source ?? "steam"} size={14} />
                            <span>{game ? SOURCE_NAME[game.source] : "Steam"}</span>
                          </span>
                          {d.kind === "update" && <span className="text-[15px] text-white/55">更新</span>}
                        </div>
                        {active ? (
                          <>
                            <div className="mt-4 h-[8px] overflow-hidden rounded-full bg-white/12">
                              <motion.div
                                className="h-full rounded-full"
                                style={{ background: d.status === "paused" ? "rgba(255,255,255,.5)" : "var(--glow)" }}
                                animate={{ width: `${(pct ?? 0) * 100}%` }}
                                transition={{ duration: 0.6 }}
                              />
                            </div>
                            <div className="tabular mt-3 flex flex-wrap gap-8 text-[17px] text-white/70">
                              <span className="text-white">{pct !== null ? `${Math.round(pct * 100)}%` : STATUS_LABEL[d.status]}</span>
                              <span>
                                {fmtGb(d.downloadedBytes)} / {fmtGb(d.totalBytes)}
                              </span>
                              <span>{!snapshot.online ? "已暂停" : speedText ?? STATUS_LABEL[d.status]}</span>
                              {snapshot.online && etaText && <span>剩余约 {etaText}</span>}
                            </div>
                          </>
                        ) : (
                          <div className="mt-1 text-[16px] text-white/50">
                            {STATUS_LABEL[d.status]} · {fmtGb(d.totalBytes)}
                          </div>
                        )}
                      </div>
                      <span
                        className="flex h-[56px] items-center justify-center gap-2 rounded-full px-5 text-[15px] font-medium"
                        style={{
                          background: focused ? "#fff" : "rgba(255,255,255,.14)",
                          color: focused ? "#000" : "#fff",
                        }}
                      >
                        {canDirectControl ? (
                          d.status === "paused" ? <Play size={22} fill="currentColor" /> : <Pause size={22} fill="currentColor" />
                        ) : (
                          <>
                            <ExternalLink size={17} /> 在平台中管理
                          </>
                        )}
                      </span>
                      {focused && <span className="focus-ring" style={{ inset: -6 }} />}
                    </div>
                  );
                })}
                <div className="px-2 text-[15px] text-white/45">
                  {canDirectControl
                    ? "游戏运行时下载自动降速；睡眠模式下继续下载。"
                    : "实时进度来自 Steam 本地清单监控；暂停、恢复与排序需在对应平台客户端中操作。"}
                </div>
              </div>
            )
          )}

          {tab === 1 && (
            updates.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center gap-2 text-[20px] text-white/50">
                <div>全部 {snapshot.games.filter((g) => g.installed).length} 款已安装游戏暂无待处理更新</div>
                <div className="text-[15px] text-white/40">按 △ 可重新扫描 Steam 更新清单</div>
              </div>
            ) : (
              <div className="space-y-3">
                {updates.map((d, k) => {
                  const focused = k === clampedIdx;
                  const game = gamesById.get(d.gameId);
                  const pct =
                    d.totalBytes && d.totalBytes > 0 && d.downloadedBytes !== null
                      ? Math.round((d.downloadedBytes / d.totalBytes) * 100)
                      : null;
                  return (
                    <div
                      key={d.gameId}
                      onMouseEnter={() => setI(k)}
                      onClick={() => void runDownloadAction(d, "prioritize")}
                      className={`relative flex h-[96px] cursor-pointer items-center gap-5 rounded-[18px] px-5 ${focused ? "pop" : ""}`}
                      style={{
                        background: focused ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)",
                        ["--r" as string]: "18px",
                      }}
                    >
                      <SmartImg
                        srcs={[game?.media.cover]}
                        className="h-[64px] w-[64px] rounded-[12px] bg-white/8 object-cover"
                        style={{ objectPosition: "50% 22%" }}
                        fallback={
                          <span className="flex h-[64px] w-[64px] items-center justify-center rounded-[12px] bg-white/8 text-white/40">
                            <RefreshCw size={22} />
                          </span>
                        }
                      />
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-[20px]">{game?.title ?? d.gameId}</div>
                        <div className="text-[15px] text-white/55">
                          {STATUS_LABEL[d.status]} · {fmtGb(d.totalBytes)} · {game ? SOURCE_NAME[game.source] : "Steam"}
                        </div>
                      </div>
                      {pct !== null ? (
                        <span className="tabular text-[16px] text-white/85">{pct}%</span>
                      ) : (
                        <span className="flex items-center gap-2 rounded-full bg-white px-5 py-2 text-[16px] font-medium text-black">
                          <ExternalLink size={16} /> 平台管理
                        </span>
                      )}
                      {focused && <span className="focus-ring" style={{ inset: -5 }} />}
                    </div>
                  );
                })}
              </div>
            )
          )}

          {tab === 2 && (
            <div className="grid h-full grid-cols-[560px_1fr] gap-10">
              <div className="space-y-5 overflow-y-auto pr-1">
                {loadingStorage && !storage ? (
                  <div className="flex h-[200px] items-center justify-center gap-3 rounded-[20px] bg-white/[.04] text-[18px] text-white/50">
                    <span className="h-5 w-5 animate-spin rounded-full border-2 border-white/25 border-t-white" />
                    正在统计本机磁盘与游戏占用…
                  </div>
                ) : drives.length === 0 ? (
                  <div className="rounded-[20px] bg-white/[.05] p-6 text-[17px] text-white/55">
                    未检测到可用磁盘卷信息，请按 △ 重试。
                  </div>
                ) : (
                  drives.map((d) => <DriveCard key={d.id} drive={d} />)
                )}
              </div>

              <div className="relative -m-[4px] overflow-hidden">
                {storageRows.length === 0 ? (
                  <div className="flex h-full items-center justify-center text-[19px] text-white/50">
                    暂无已安装游戏
                  </div>
                ) : (
                  <div
                    className="space-y-2.5 p-[12px]"
                    style={{ transform: `translateY(${-Math.max(0, clampedIdx * 82 - 400)}px)`, transition: "transform 200ms" }}
                  >
                    {storageRows.map((row, k) => {
                      const focused = k === clampedIdx;
                      const isRunning = runningGameId === row.game.id;
                      return (
                        <div
                          key={row.game.id}
                          onMouseEnter={() => setI(k)}
                          onClick={() => requestUninstall(row)}
                          className="relative flex h-[72px] cursor-pointer items-center gap-4 rounded-[14px] px-4"
                          style={{ background: focused ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)" }}
                        >
                          <SmartImg
                            srcs={[row.game.media.cover]}
                            className="h-[50px] w-[50px] rounded-[10px] bg-white/8 object-cover"
                            style={{ objectPosition: "50% 22%" }}
                            fallback={
                              <span className="flex h-[50px] w-[50px] items-center justify-center rounded-[10px] bg-white/8 text-white/40">
                                <HardDrive size={20} />
                              </span>
                            }
                          />
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-[18px]">{row.game.title}</div>
                            <div className="flex items-center gap-2 text-[13px] text-white/45">
                              <span>{SOURCE_NAME[row.game.source]}</span>
                              {row.driveId && <span>· {row.driveId}</span>}
                              {row.unavailableReason && <span>· {row.unavailableReason}</span>}
                            </div>
                          </div>
                          <span className="tabular w-[96px] text-right text-[17px]">
                            {formatBytes(row.sizeBytes) ?? "未知"}
                          </span>
                          {isRunning ? (
                            <span className="flex items-center gap-1.5 rounded-full bg-amber-300/15 px-3 py-1 text-[13px] text-amber-200">
                              <ShieldAlert size={14} /> 运行中
                            </span>
                          ) : (
                            focused && (
                              <span className="flex items-center gap-1.5 rounded-full bg-[#ff5a5f]/20 px-3 py-1 text-[14px] text-[#ff9a9d]">
                                <Trash2 size={14} /> {row.game.source === "local" ? "移除" : "卸载"}
                              </span>
                            )
                          )}
                          {focused && <span className="focus-ring" style={{ inset: -4 }} />}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          )}
        </motion.div>
      </AnimatePresence>

      <HintBar
        items={[
          { g: "l1", label: "切换" },
          {
            g: "cross",
            label: tab === 0 ? (canDirectControl ? "暂停 / 继续" : "平台管理") : tab === 1 ? "平台管理" : "卸载 / 移除",
          },
          { g: "triangle", label: "刷新" },
          ...(tab === 2 ? [{ g: "square" as const, label: "系统存储" }] : []),
          { g: "circle", label: "返回" },
        ]}
      />

      <AnimatePresence>
        {confirm && (
          <Dialog
            key="uninstall-confirm"
            title={confirm.game.source === "local" ? `移除本地游戏《${confirm.game.title}》？` : `卸载《${confirm.game.title}》？`}
            body={confirmBody}
            buttons={[
              {
                label: confirm.game.source === "local" ? "移除条目并打开目录" : `前往 ${SOURCE_NAME[confirm.game.source]} 卸载`,
                tone: "danger",
                delay: 2000,
                run: () => void executeUninstall(confirm),
              },
              { label: "取消", run: () => setConfirm(null) },
            ]}
            initial={1}
            onCancel={() => setConfirm(null)}
          />
        )}
      </AnimatePresence>
    </div>
  );
}

function DriveCard({ drive }: { drive: StorageDrive }) {
  const total = drive.totalBytes ?? 0;
  const games = drive.gamesBytes ?? 0;
  const other =
    drive.otherBytes ??
    (drive.totalBytes !== null && drive.freeBytes !== null ? Math.max(0, drive.totalBytes - drive.freeBytes - games) : 0);
  const parts: [string, number, string][] = [
    ["游戏", games, "var(--glow)"],
    ["系统与其他", other, "#6b7280"],
  ];

  return (
    <div className="rounded-[20px] bg-white/[.05] p-6">
      <div className="flex items-center justify-between text-[19px]">
        <span className="flex items-center gap-3">
          <HardDrive size={20} />
          <span>{drive.label}</span>
          {total > 0 && <span className="text-[15px] text-white/45">共 {fmtGb(total)}</span>}
        </span>
        <span className="tabular text-white/65">
          {drive.freeBytes !== null ? `可用 ${fmtGb(drive.freeBytes)}` : "容量未知"}
        </span>
      </div>
      {drive.unavailableReason ? (
        <div className="mt-3 text-[15px] text-amber-200/80">{drive.unavailableReason}</div>
      ) : (
        <>
          <div className="mt-4 flex h-[12px] overflow-hidden rounded-full bg-white/10">
            {total > 0 &&
              parts.map(([label, bytes, color]) =>
                bytes > 0 ? (
                  <span
                    key={label}
                    style={{ width: `${Math.min(100, (bytes / total) * 100)}%`, background: color }}
                  />
                ) : null,
              )}
          </div>
          <div className="mt-3 flex flex-wrap gap-6 text-[15px] text-white/60">
            {parts.map(([label, bytes, color]) => (
              <span key={label} className="flex items-center gap-2">
                <span className="h-2.5 w-2.5 rounded-full" style={{ background: color }} />
                {label} {fmtGb(bytes)}
              </span>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
