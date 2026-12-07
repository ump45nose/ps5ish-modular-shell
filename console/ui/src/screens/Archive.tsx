import { useEffect, useMemo, useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TIER_NAME } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { api, isTauriRuntime, useAppSnapshot, type ArchiveView, type GameView, type TrophyDisplayTier, type TrophyView } from "../lib/bridge";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { formatLastPlayed, formatPlaytime, trophyPct } from "./HomeInfo";
import type { Nav } from "../App";

const L = 96, CW = 1920 - L * 2, CH = 280;

interface TimelineItem {
  apiName: string;
  unlockedAt: string;
  name: string;
  tier: TrophyDisplayTier;
  icon: string | null;
}

const fmtMonth = (ym: string, idx: number) => {
  const [y, m] = ym.split("-");
  const n = Number(m);
  return !n ? ym : idx === 0 || n === 1 ? `${y.slice(2)}/${n}月` : `${n}月`;
};
const fmtHrs = (s: number) => (s <= 0 ? "0 小时" : s < 360 ? `${Math.max(1, Math.round(s / 60))} 分钟` : `${(s / 3600).toFixed(1)} 小时`);
const fmtDate = (iso: string | null) => {
  if (!iso) return "暂无记录";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso.slice(0, 10) : `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** 沉浸档案: 12-month real playtime curve, trophy timeline, and 24-hour distribution with honest empty states. */
export function Archive({ gameId, nav }: { gameId?: string; nav: Nav }) {
  const snapshot = useAppSnapshot();
  const game = useMemo<GameView | undefined>(() => (gameId ? snapshot.games.find((g) => g.id === gameId) : snapshot.games[0]), [snapshot.games, gameId]);

  const [archive, setArchive] = useState<ArchiveView | null>(null);
  const [trophyMap, setTrophyMap] = useState<Map<string, TrophyView>>(new Map());
  const [loading, setLoading] = useState(true);
  const [m, setM] = useState(11);

  useEffect(() => {
    if (!game) return setLoading(false);
    let active = true;
    setLoading(true);
    setArchive(null);
    setTrophyMap(new Map());
    void api.trophiesGetArchive(game.id)
      .then((res) => active && (setArchive(res.data), setM(Math.max(0, res.data.months.length - 1))))
      .catch(() => {})
      .finally(() => active && setLoading(false));
    if (isTauriRuntime() && game.source === "steam") {
      void api.trophiesGetGame(game.id, { silent: true })
        .then((res) => active && res.data.available && setTrophyMap(new Map(res.data.items.map((x) => [x.apiName, x]))))
        .catch(() => {});
    }
    return () => { active = false; };
  }, [game?.id, game?.source]);

  const months = archive?.months ?? [];
  const focusedIdx = months.length ? Math.min(m, months.length - 1) : 0;

  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (a === "left" && months.length) focusedIdx > 0 ? (sfx.move("left"), setM(focusedIdx - 1)) : sfx.edge();
    if (a === "right" && months.length) focusedIdx < months.length - 1 ? (sfx.move("right"), setM(focusedIdx + 1)) : sfx.edge();
    if (a === "triangle" && game) (sfx.open(), nav.go("trophies", { gameId: game.id }));
    if (a === "back") (sfx.back(), nav.back());
  });

  const byMonth = useMemo<TimelineItem[][]>(() => {
    const buckets: TimelineItem[][] = months.map(() => []);
    if (!archive || !months.length) return buckets;
    const idxMap = new Map(months.map((mb, i) => [mb.month, i]));
    archive.timeline.forEach((ev) => {
      const i = idxMap.get(ev.unlockedAt.slice(0, 7));
      if (i === undefined) return;
      const meta = trophyMap.get(ev.apiName);
      buckets[i].push({ apiName: ev.apiName, unlockedAt: ev.unlockedAt, name: meta?.name ?? ev.apiName, tier: meta?.tier ?? "bronze", icon: meta?.icon ?? null });
    });
    return buckets;
  }, [archive, months, trophyMap]);

  if (!game) {
    return (
      <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 text-center">
        <div className="text-[30px] font-medium">未找到对应的游戏</div>
        <HintBar items={[{ g: "circle", label: "返回" }]} />
      </div>
    );
  }

  const recorded = months.filter((x) => x.seconds !== null);
  const hasHistory = recorded.some((x) => (x.seconds ?? 0) > 0);
  const total12m = recorded.reduce((s, x) => s + (x.seconds ?? 0), 0);
  const maxHrs = Math.max(...months.map((x) => (x.seconds !== null ? x.seconds / 3600 : 0)), 1);
  const step = months.length > 1 ? CW / (months.length - 1) : CW;
  const pts = months.map((x, i) => [i * step, CH - ((x.seconds ?? 0) / 3600 / maxHrs) * (CH - 30)] as const);
  const line = pts.reduce((d, [x, y], i) => (!i ? `M${x},${y}` : `${d} C${(pts[i - 1][0] + x) / 2},${pts[i - 1][1]} ${(pts[i - 1][0] + x) / 2},${y} ${x},${y}`), "");
  const area = pts.length ? `${line} L${CW},${CH} L0,${CH} Z` : "";

  const firstMonth = months.findIndex((x) => (x.seconds ?? 0) > 0);
  const firstGold = byMonth.findIndex((l) => l.some((t) => t.tier === "gold"));
  const lastUnlock = byMonth.reduce((acc, l, idx) => (l.length ? idx : acc), -1);
  const milestones = [
    ...(firstMonth >= 0 ? [{ i: firstMonth, label: "首次记录" }] : []),
    ...(firstGold >= 0 ? [{ i: firstGold, label: "首个金杯" }] : []),
    ...(game.platinum && lastUnlock >= 0 ? [{ i: lastUnlock, label: "白金达成" }] : []),
  ];

  const hourly = archive?.hourlySeconds ?? Array.from({ length: 24 }, () => 0);
  const hourMax = Math.max(...hourly, 0);
  const peak = hourMax > 0 ? hourly.indexOf(hourMax) : -1;
  const focusedMonth = months[focusedIdx];
  const focusedPt = pts[focusedIdx];
  const focusedTrophies = byMonth[focusedIdx] ?? [];
  const inWindowCount = byMonth.reduce((s, l) => s + l.length, 0);

  const stat = (label: string, value: ReactNode, sub?: string) => (
    <div>
      <div className="text-[15px] text-white/55">{label}</div>
      <div className="tabular mt-1 text-[36px] font-semibold leading-none">{value}</div>
      {sub && <div className="mt-1.5 text-[14px] text-white/45">{sub}</div>}
    </div>
  );

  return (
    <div className="absolute inset-0">
      <Backdrop images={[game.media.hero, game.media.cover]} blur={30} dim={0.55} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "linear-gradient(180deg, color-mix(in srgb, var(--surface) 40%, transparent), color-mix(in srgb, var(--surface) 85%, transparent) 55%)" }} />

      <div className="absolute left-[96px] top-[56px] flex items-end gap-8">
        <SmartImg srcs={[game.media.logo]} className="max-h-[110px] max-w-[440px] object-contain object-left-bottom" fallback={<div className="text-[52px] font-semibold">{game.title}</div>} />
        <div className="pb-2">
          <div className="text-[18px] text-white/60">沉浸档案</div>
          <div className="text-[22px]">{game.title}</div>
        </div>
      </div>

      {loading ? (
        <div className="absolute inset-x-0 top-[440px] flex flex-col items-center gap-4 text-center">
          <span className="h-8 w-8 animate-spin rounded-full border-2 border-white/25 border-t-white" />
          <div className="text-[20px] text-white/60">正在加载沉浸档案…</div>
        </div>
      ) : (
        <>
          <div className="absolute left-[96px] right-[96px] top-[200px] flex justify-between">
            {stat("总游玩时长", formatPlaytime(Math.max(archive?.totalPlaytimeSeconds ?? 0, game.playtimeSeconds)), archive?.totalPlaytimeSeconds ? `主机记录 ${formatPlaytime(archive.totalPlaytimeSeconds)}` : "暂无主机本地时长记录")}
            {stat("记录起点", <span className="text-[30px]">{fmtDate(archive?.historyStart ?? null)}</span>, `上次游玩 ${formatLastPlayed(game.lastPlayedAt)}`)}
            {stat("近 12 个月", recorded.length ? fmtHrs(total12m) : "暂无数据", recorded.length ? `${recorded.length} 个月有记录` : "尚未统计月度记录")}
            {stat("奖杯完成度", <span className={game.platinum ? "metal-text" : ""}>{trophyPct(game)}%</span>, game.trophyProgress ? `${game.trophyProgress.unlocked}/${game.trophyProgress.total}` : "暂无奖杯数据")}
            {stat("奖杯时间线", `${archive?.timeline.length ?? 0} 个`, inWindowCount ? `近 12 个月解锁 ${inWindowCount} 个` : "近 12 个月无解锁记录")}
          </div>

          {/* Playtime curve */}
          <div className="absolute left-[96px] top-[340px]" style={{ width: CW, height: CH }}>
            <svg width={CW} height={CH} className="overflow-visible">
              <defs><linearGradient id="arch-fill" x1="0" y1="0" x2="0" y2="1"><stop offset="0" style={{ stopColor: "var(--glow)", stopOpacity: 0.5 }} /><stop offset="1" style={{ stopColor: "var(--glow)", stopOpacity: 0 }} /></linearGradient></defs>
              {[0.25, 0.5, 0.75, 1].map((f) => <line key={f} x1={0} x2={CW} y1={CH * f} y2={CH * f} stroke="rgba(255,255,255,.07)" />)}
              {hasHistory && area && (
                <>
                  <motion.path d={area} fill="url(#arch-fill)" initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.8 }} />
                  <motion.path d={line} fill="none" style={{ stroke: "var(--glow)" }} strokeWidth={3} initial={{ pathLength: 0 }} animate={{ pathLength: 1 }} transition={{ duration: 1.2, ease: [0.2, 0.7, 0.2, 1] }} />
                </>
              )}
              {pts.map(([x, y], i) => (
                months[i].seconds === null
                  ? <circle key={months[i].month} cx={x} cy={CH} r={4} fill="#0b1120" stroke="rgba(255,255,255,.28)" strokeWidth={1.5} />
                  : <circle key={months[i].month} cx={x} cy={y} r={3.5} fill="var(--glow)" opacity={0.75} />
              ))}
              {focusedPt && (
                <>
                  <line x1={focusedPt[0]} x2={focusedPt[0]} y1={0} y2={CH} stroke="rgba(255,255,255,.5)" strokeDasharray="4 5" style={{ transition: "all 200ms" }} />
                  <circle cx={focusedPt[0]} cy={focusedMonth?.seconds === null ? CH : focusedPt[1]} r={8} fill={focusedMonth?.seconds === null ? "#0b1120" : "#fff"} strokeWidth={4} style={{ stroke: "var(--glow)", transition: "all 200ms" }} />
                </>
              )}
            </svg>
            {!hasHistory && (
              <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
                <div className="blur-surface rounded-full border border-white/10 bg-black/45 px-6 py-2.5 text-[16px] text-white/60">暂无近 12 个月本地游玩时长记录，通过本主机启动游戏后将自动统计</div>
              </div>
            )}
            {focusedMonth && focusedPt && (
              <div className="blur-surface absolute -top-2 rounded-[12px] border border-white/10 px-4 py-2.5 text-[16px] shadow-xl" style={{ left: Math.min(CW - 300, Math.max(0, focusedPt[0] - 150)), width: 300, background: "rgba(14,17,25,.85)", transition: "left 200ms" }}>
                <div className="font-medium">{focusedMonth.month} · {focusedMonth.seconds === null ? "无历史记录" : fmtHrs(focusedMonth.seconds)}</div>
                <div className="text-white/60">{focusedTrophies.length ? `获得 ${focusedTrophies.length} 个奖杯` : "本月无奖杯解锁"}</div>
              </div>
            )}
          </div>

          <div className="absolute left-[96px] top-[630px] flex" style={{ width: CW + step }}>
            {months.map((x, i) => (
              <button key={x.month} onClick={() => (sfx.move(), setM(i))} className="text-[15px]" style={{ width: step, marginLeft: i === 0 ? -step / 2 : 0, textAlign: "center", color: i === focusedIdx ? "#fff" : "rgba(255,255,255,.45)", fontWeight: i === focusedIdx ? 600 : 400 }}>
                {fmtMonth(x.month, i)}
              </button>
            ))}
          </div>

          {/* Trophy timeline */}
          <div className="absolute left-[96px] top-[680px]" style={{ width: CW, height: 190 }}>
            <div className="absolute left-0 right-0 top-[96px] h-[2px] bg-white/15" />
            {milestones.map((ms) => (
              <div key={ms.label} className="absolute top-[106px] -translate-x-1/2 text-center" style={{ left: ms.i * step }}>
                <div className="mx-auto h-3 w-3 rotate-45" style={{ background: ms.label === "白金达成" ? "linear-gradient(135deg,#fff,#8fb2e6)" : "var(--glow)" }} />
                <div className={`mt-2 whitespace-nowrap text-[14px] ${ms.label === "白金达成" ? "metal-text font-semibold" : "text-white/70"}`}>{ms.label}</div>
              </div>
            ))}
            {byMonth.map((list, i) => (
              <div key={months[i]?.month ?? i} className="absolute bottom-[100px] flex -translate-x-1/2 flex-col-reverse items-center gap-1.5" style={{ left: i * step }}>
                {list.slice(0, 3).map((t, k) => (
                  <motion.div key={t.apiName} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.3 + i * 0.04 + k * 0.04 }}>
                    <SmartImg srcs={[t.icon]} className="h-[26px] w-[26px] rounded-[6px] object-cover" style={{ outline: i === focusedIdx ? "2px solid #fff" : "none" }} fallback={<TrophyIcon tier={t.tier} size={26} glow={t.tier === "platinum"} />} />
                  </motion.div>
                ))}
                {list.length > 3 && <span className="text-[12px] text-white/60">+{list.length - 3}</span>}
              </div>
            ))}
          </div>

          {/* Focused month detail + 24h distribution */}
          <div className="absolute bottom-[110px] left-[96px] flex gap-4">
            {focusedTrophies.slice(0, 4).map((t) => (
              <div key={t.apiName} className="flex w-[300px] items-center gap-3 rounded-[14px] bg-white/[.06] p-3">
                <SmartImg srcs={[t.icon]} className="h-[44px] w-[44px] flex-none rounded-[8px] object-cover" fallback={<TrophyIcon tier={t.tier} size={44} />} />
                <div className="min-w-0">
                  <div className="truncate text-[16px]">{t.name}</div>
                  <div className="text-[13px] text-white/50">{TIER_NAME[t.tier]} · {t.unlockedAt.slice(5, 10)}</div>
                </div>
              </div>
            ))}
            {!focusedTrophies.length && focusedMonth && <div className="py-4 text-[16px] text-white/45">{focusedMonth.month} 没有获得奖杯</div>}
          </div>

          <div className="absolute bottom-[110px] right-[96px] w-[420px]">
            <div className="mb-2 flex justify-between text-[14px] text-white/55"><span>游玩时段（24 小时）</span><span>{peak >= 0 ? `常在 ${peak}:00 前后` : "暂无游玩时段记录"}</span></div>
            <div className="flex h-[48px] items-end gap-[3px]">
              {hourly.map((v, h) => (
                <span key={h} className="flex-1 rounded-t-[2px]" style={{ height: hourMax > 0 ? `${Math.max(4, (v / hourMax) * 100)}%` : "4%", minHeight: 2, background: hourMax > 0 && h === peak ? "var(--glow)" : hourMax > 0 ? "rgba(255,255,255,.25)" : "rgba(255,255,255,.1)" }} />
              ))}
            </div>
            <div className="mt-1 flex justify-between text-[12px] text-white/35"><span>0</span><span>6</span><span>12</span><span>18</span><span>24</span></div>
          </div>
        </>
      )}
      <HintBar items={[{ g: "dpad", label: "按月浏览" }, { g: "triangle", label: "奖杯" }, { g: "circle", label: "返回" }]} />
    </div>
  );
}
