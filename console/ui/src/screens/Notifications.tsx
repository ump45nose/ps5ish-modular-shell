import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { BatteryLow, Bell, Camera, ChevronLeft, Download, Info, Settings2 } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { RecoveryCard, useSystemRecovery } from "../components/RecoveryCard";
import { RunningChip, StatusCluster } from "../components/RunningChip";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import {
  api,
  normalizeIpcError,
  onNotificationsPushed,
  useAppSnapshot,
  type GameView,
  type NoticeKind,
  type NoticeView,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

interface FilterSpec {
  label: string;
  match: (n: NoticeView) => boolean;
}

const FILTERS: FilterSpec[] = [
  { label: "全部", match: () => true },
  { label: "奖杯", match: (n) => n.kind === "trophy" },
  { label: "下载与更新", match: (n) => n.kind === "download" },
  { label: "截图与信息", match: (n) => n.target?.screen === "captures" || n.kind === "info" },
  { label: "系统", match: (n) => n.kind === "system" || n.kind === "battery" },
];

const ICON: Record<NoticeKind, ReactNode> = {
  trophy: null,
  download: <Download size={24} />,
  battery: <BatteryLow size={24} className="text-amber-300" />,
  system: <Settings2 size={24} />,
  info: <Info size={24} />,
};

function actionLabel(n: NoticeView): string | null {
  if (n.target) {
    if (n.target.screen === "trophies") return "查看奖杯";
    if (n.target.screen === "downloads") return "查看下载";
    if (n.target.screen === "captures") return "打开相册";
    if (n.target.screen === "settings") return "打开设置";
    if (n.target.screen === "home") return n.kind === "download" ? "前往游戏" : "查看游戏";
  }
  if (n.kind === "battery") return "系统设置";
  return n.readAt === null ? "标为已读" : null;
}

function dayGroup(iso: string): "今天" | "昨天" | "更早" {
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return "更早";
  const now = new Date();
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  if (ts >= todayStart) return "今天";
  if (ts >= todayStart - 86_400_000) return "昨天";
  return "更早";
}

function formatTime(iso: string, group: "今天" | "昨天" | "更早"): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (v: number) => String(v).padStart(2, "0");
  if (group === "更早") return `${pad(d.getMonth() + 1)}/${pad(d.getDate())}`;
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 通知中心: real notification queue with filtering, day grouping, read state, jump targets & DND status. */
export function Notifications({ nav }: { nav: Nav }) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const {
    recovery,
    loading: recoveryLoading,
    loadError: recoveryLoadError,
    retrying: recoveryRetrying,
    retryError: recoveryError,
    refresh: refreshRecovery,
    retry: retryRecovery,
  } = useSystemRecovery();
  const [notices, setNotices] = useState<NoticeView[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [zone, setZone] = useState<"filters" | "list">("list");
  const [f, setF] = useState(0);
  const [i, setI] = useState(0);

  const gamesById = useMemo(() => new Map<string, GameView>(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const sessionActive =
    snapshot.session.lifecycle === "launching" ||
    snapshot.session.lifecycle === "launcher_transition" ||
    snapshot.session.lifecycle === "running";
  const runningGame =
    sessionActive && snapshot.session.gameId ? gamesById.get(snapshot.session.gameId) ?? null : null;

  const load = useCallback(async () => {
    setLoadError(null);
    try {
      const res = await api.notificationsList({ silent: true });
      setNotices(res.data);
    } catch (err) {
      const norm = normalizeIpcError(err);
      if (norm.code !== "unsupported") {
        setLoadError(norm.message || "无法读取通知列表");
      }
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    return onNotificationsPushed((ev) => {
      setNotices((prev) => {
        const next = [ev.notice, ...prev.filter((x) => x.id !== ev.notice.id)];
        return next.sort((a, b) => Date.parse(b.occurredAt) - Date.parse(a.occurredAt));
      });
    });
  }, []);

  const list = useMemo(() => notices.filter(FILTERS[f].match), [notices, f]);
  const clampedIdx = list.length > 0 ? Math.min(i, list.length - 1) : 0;
  const cur = list[clampedIdx];
  const unread = notices.filter((n) => n.readAt === null).length;
  const readCount = notices.length - unread;

  useEffect(() => {
    if (i !== clampedIdx) setI(clampedIdx);
  }, [i, clampedIdx]);

  const markRead = useCallback(async (id?: string) => {
    const nowIso = new Date().toISOString();
    setNotices((prev) =>
      prev.map((n) => (id === undefined || n.id === id ? { ...n, readAt: n.readAt ?? nowIso } : n)),
    );
    try {
      await api.notificationsMarkRead(id);
    } catch {
      void load();
    }
  }, [load]);

  const clearRead = useCallback(async () => {
    if (readCount === 0) {
      sfx.edge();
      toast.push({ kind: "info", title: "没有可清除的已读通知" });
      return;
    }
    sfx.back();
    setNotices((prev) => prev.filter((n) => n.readAt === null));
    setI(0);
    try {
      await api.notificationsClearRead();
      toast.push({ kind: "info", title: "已清除已读通知" });
    } catch {
      void load();
    }
  }, [readCount, load]);

  const markAllRead = useCallback(async () => {
    if (unread === 0) {
      sfx.edge();
      toast.push({ kind: "info", title: "通知已全部为已读" });
      return;
    }
    sfx.confirm();
    await markRead(undefined);
    toast.push({ kind: "info", title: "已全部标为已读" });
  }, [unread, markRead]);

  const activateNotice = useCallback(
    (n: NoticeView) => {
      sfx.confirm();
      if (n.readAt === null) void markRead(n.id);
      if (n.target) {
        const { screen, gameId } = n.target;
        if (screen === "trophies") return nav.go("trophies", { gameId });
        if (screen === "downloads") return nav.go("downloads");
        if (screen === "captures") return nav.go("captures");
        if (screen === "settings") return nav.go("settings");
        if (screen === "home") return nav.go("home", { gameId });
      }
      if (n.kind === "battery") return nav.go("settings");
    },
    [markRead, nav],
  );

  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (a === "triangle") return void markAllRead();
    if (a === "square") return void clearRead();
    if (a === "back") return (sfx.back(), nav.back());
    if (zone === "filters") {
      if (a === "up") f > 0 ? (sfx.move("up"), setF(f - 1), setI(0)) : sfx.edge();
      if (a === "down") f < FILTERS.length - 1 ? (sfx.move("down"), setF(f + 1), setI(0)) : sfx.edge();
      if (a === "right" || a === "confirm") {
        if (list.length > 0) (sfx.move("right"), setZone("list"));
        else sfx.edge();
      }
      return;
    }
    if (a === "up") clampedIdx > 0 ? (sfx.tick("up"), setI(clampedIdx - 1)) : sfx.edge();
    if (a === "down") clampedIdx < list.length - 1 ? (sfx.tick("down"), setI(clampedIdx + 1)) : sfx.edge();
    if (a === "left") (sfx.move("left"), setZone("filters"));
    if (a === "confirm" && cur) {
      if (actionLabel(cur)) activateNotice(cur);
      else sfx.edge();
    }
  });

  let lastDay = "";
  const rowH = 104;
  const scroll = Math.max(0, clampedIdx * rowH - 420);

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
        <div className="flex items-baseline gap-4">
          <span className="text-[40px] font-light">通知</span>
          <span className="text-[19px] text-[color:var(--dim)]">
            {unread > 0 ? `${unread} 条未读` : "全部已读"}
          </span>
        </div>
        <div className="flex-1" />
        <div className="flex items-center gap-3 text-[17px] text-white/80">
          <button
            onClick={() => void markAllRead()}
            className="ms-btn h-[48px] px-5 text-[17px]"
          >
            △ 全部标为已读
          </button>
          <button
            onClick={() => void clearRead()}
            className="ms-btn h-[48px] px-5 text-[17px]"
          >
            □ 清除已读
          </button>
        </div>
        {runningGame && <RunningChip game={runningGame} />}
        <StatusCluster />
      </div>

      <div className="absolute left-[96px] top-[150px] w-[320px]">
        {FILTERS.map((x, k) => {
          const count = notices.filter(x.match).length;
          return (
            <div
              key={x.label}
              onClick={() => {
                sfx.move("down");
                setF(k);
                setI(0);
              }}
              className="relative mb-1.5 flex cursor-pointer items-center justify-between rounded-[14px] px-6 py-4 text-[20px]"
              style={{ color: k === f ? "#fff" : "rgba(255,255,255,.58)" }}
            >
              {k === f && (
                <motion.span
                  layoutId="nf"
                  className="absolute inset-0 rounded-[14px]"
                  style={{ background: zone === "filters" ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.07)" }}
                />
              )}
              {zone === "filters" && k === f && <span className="focus-ring" style={{ inset: -3, borderRadius: 17 }} />}
              <span className="relative">{x.label}</span>
              <span className="relative text-[16px] text-white/45">{count}</span>
            </div>
          );
        })}

        <div className="mt-8 rounded-[18px] bg-white/[.05] p-5 text-[15px] leading-relaxed text-white/60">
          <div className="mb-2 flex items-center justify-between text-[16px] text-white/85">
            <span>弹出提醒规则</span>
            {s.dnd && (
              <span className="rounded-full bg-amber-300/15 px-2.5 py-0.5 text-[13px] text-amber-200">
                {sessionActive ? "免打扰生效中" : "免打扰已开"}
              </span>
            )}
          </div>
          {[
            ["奖杯", s.notifyTrophy],
            ["下载完成", s.notifyDownload],
            ["手柄电量低", s.notifyBattery],
            ["系统与更新", s.notifyUpdate],
          ].map(([label, on]) => (
            <div key={String(label)} className="flex justify-between">
              <span>{label}</span>
              <span style={{ color: on && !(s.dnd && sessionActive) ? "var(--glow)" : undefined }}>
                {s.dnd && sessionActive ? "游戏中静默" : on ? "弹出" : "仅记录"}
              </span>
            </div>
          ))}
          <div className="mt-2.5 text-white/40">
            {s.dnd
              ? "游戏中免打扰已开启，游玩时仅记录不打断"
              : "设置 → 通知 中可调整开关与游戏中免打扰"}
          </div>
        </div>
      </div>

      <div className="absolute bottom-[106px] left-[466px] right-[92px] top-[146px] overflow-hidden">
        {((recovery && recovery.status !== "clear") || recoveryLoadError) && (
          <div className="mb-4 px-[14px]">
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
        {loading ? (
          <div className="flex h-full items-center justify-center gap-3 text-[19px] text-white/50">
            <span className="h-5 w-5 animate-spin rounded-full border-2 border-white/25 border-t-white" />
            正在读取通知…
          </div>
        ) : loadError ? (
          <div className="mx-[14px] mt-4 flex flex-col items-start gap-4 rounded-[20px] border border-rose-400/35 bg-rose-500/12 p-6 text-[18px] text-rose-100">
            <div>通知列表读取失败：{loadError}</div>
            <button onClick={() => void load()} className="ms-btn ms-btn-primary h-[48px] px-6 text-[17px]">
              重试读取
            </button>
          </div>
        ) : list.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-[19px] text-white/50">
            <Bell size={48} strokeWidth={1.5} />
            当前分类没有通知
          </div>
        ) : (
          <div
            style={{ transform: `translateY(${-scroll}px)`, transition: "transform 200ms cubic-bezier(.3,.7,.3,1)" }}
            className="p-[14px]"
          >
            {list.map((n, k) => {
              const group = dayGroup(n.occurredAt);
              const head = group !== lastDay;
              lastDay = group;
              const game = n.target?.gameId ? gamesById.get(n.target.gameId) : undefined;
              const focused = zone === "list" && k === clampedIdx;
              const actText = actionLabel(n);
              const isCapture = n.target?.screen === "captures";
              const isUnread = n.readAt === null;

              return (
                <div key={n.id}>
                  {head && <div className="mb-3 mt-4 px-2 text-[16px] text-white/45 first:mt-0">{group}</div>}
                  <div
                    onMouseEnter={() => {
                      setZone("list");
                      setI(k);
                    }}
                    onClick={() => {
                      setZone("list");
                      setI(k);
                      if (actText) activateNotice(n);
                    }}
                    className={`relative mb-2.5 flex h-[94px] cursor-pointer items-center gap-5 rounded-[18px] px-5 ${focused ? "pop" : ""}`}
                    style={{
                      background: focused ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.045)",
                      ["--r" as string]: "18px",
                    }}
                  >
                    <span className="flex h-[60px] w-[60px] flex-none items-center justify-center overflow-hidden rounded-[14px] bg-white/8">
                      {n.kind === "trophy" ? (
                        <TrophyIcon tier="gold" size={38} />
                      ) : isCapture ? (
                        <Camera size={24} />
                      ) : game && game.media.cover && n.kind !== "battery" && n.kind !== "system" ? (
                        <SmartImg
                          srcs={[game.media.cover]}
                          className="h-full w-full object-cover"
                          fallback={ICON[n.kind]}
                        />
                      ) : (
                        ICON[n.kind]
                      )}
                    </span>

                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[20px] font-medium text-white">{n.title}</div>
                      {n.body && <div className="truncate text-[16px] text-white/55">{n.body}</div>}
                    </div>

                    <AnimatePresence>
                      {focused && actText && (
                        <motion.span
                          initial={{ opacity: 0, x: 10 }}
                          animate={{ opacity: 1, x: 0 }}
                          exit={{ opacity: 0 }}
                          className="flex-none rounded-full bg-white px-5 py-2 text-[16px] font-medium text-black"
                        >
                          ✕ {actText}
                        </motion.span>
                      )}
                    </AnimatePresence>

                    <span className="tabular w-[64px] flex-none text-right text-[15px] text-white/45">
                      {formatTime(n.occurredAt, group)}
                    </span>
                    <span
                      className="h-2.5 w-2.5 flex-none rounded-full"
                      style={{ background: isUnread ? "var(--glow)" : "transparent" }}
                    />
                    {focused && <span className="focus-ring" style={{ inset: -5 }} />}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <HintBar
        items={[
          { g: "dpad", label: "浏览" },
          { g: "cross", label: "执行" },
          { g: "triangle", label: "全部已读" },
          { g: "square", label: "清除已读" },
          { g: "circle", label: "返回" },
        ]}
      />
    </div>
  );
}
