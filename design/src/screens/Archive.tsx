import { useMemo, useState } from "react";
import { motion } from "motion/react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TIER_NAME } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { MONTH_YM, pct, hasPlatinum, type Game, type Trophy } from "../data/games";
import type { Nav } from "../App";

const L = 96;
const CW = 1920 - L * 2;
const CH = 280;

/** 沉浸档案: playtime curve, trophy timeline and play-time-of-day for one game. */
export function Archive({ game, nav }: { game: Game; nav: Nav }) {
  const { s } = useSettings();
  const months = game.months;
  const [m, setM] = useState(() => months.length - 1);
  const max = Math.max(...months.map((x) => x.hours), 1);
  const step = CW / (months.length - 1);
  const pts = months.map((x, i) => [i * step, CH - (x.hours / max) * (CH - 30)] as const);
  const line = pts.reduce((d, [x, y], i) => {
    if (!i) return `M${x},${y}`;
    const [px, py] = pts[i - 1];
    const cx = (px + x) / 2;
    return `${d} C${cx},${py} ${cx},${y} ${x},${y}`;
  }, "");
  const area = `${line} L${CW},${CH} L0,${CH} Z`;

  const byMonth = useMemo(() => {
    const map: Trophy[][] = months.map(() => []);
    game.trophies.forEach((t) => {
      if (!t.earned || !t.date) return;
      const i = t.date === "刚刚" ? months.length - 1 : MONTH_YM.indexOf(t.date.slice(0, 7));
      if (i >= 0) map[i].push(t);
    });
    return map;
  }, [game.trophies, months]);

  const firstMonth = months.findIndex((x) => x.hours > 0);
  const firstGold = byMonth.findIndex((l) => l.some((t) => t.tier === "gold"));
  const platMonth = byMonth.findIndex((l) => l.some((t) => t.tier === "platinum"));
  const milestones = [
    { i: firstMonth, label: "首次游玩" },
    ...(firstGold >= 0 ? [{ i: firstGold, label: "首个金杯" }] : []),
    ...(platMonth >= 0 ? [{ i: platMonth, label: "白金达成" }] : []),
  ];
  const avg = Math.round((game.hours / game.sessions) * 10) / 10;
  const hourMax = Math.max(...game.hoursOfDay);
  const peak = game.hoursOfDay.indexOf(hourMax);

  useActions((a) => {
    if (a === "quick") return false;
    if (a === "left") m > 0 ? (sfx.move("left"), setM(m - 1)) : sfx.edge();
    if (a === "right") m < months.length - 1 ? (sfx.move("right"), setM(m + 1)) : sfx.edge();
    if (a === "triangle") (sfx.open(), nav.go("trophies", { game }));
    if (a === "back") (sfx.back(), nav.back());
  });

  const stat = (label: string, value: React.ReactNode, sub?: string) => (
    <div>
      <div className="text-[15px] text-white/55">{label}</div>
      <div className="tabular mt-1 text-[38px] font-semibold leading-none">{value}</div>
      {sub && <div className="mt-1.5 text-[14px] text-white/45">{sub}</div>}
    </div>
  );

  return (
    <div className="absolute inset-0" style={s.dynamicColor ? ({ ["--glow" as string]: game.accent } as React.CSSProperties) : undefined}>
      <Backdrop images={game.hero} blur={30} dim={0.55} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "linear-gradient(180deg, color-mix(in srgb, var(--surface) 40%, transparent), color-mix(in srgb, var(--surface) 85%, transparent) 55%)" }} />

      <div className="absolute left-[96px] top-[56px] flex items-end gap-8">
        <SmartImg srcs={[game.logo]} className="max-h-[110px] max-w-[440px] object-contain object-left-bottom" fallback={<div className="text-[52px] font-semibold">{game.name}</div>} />
        <div className="pb-2">
          <div className="text-[18px] text-white/60">沉浸档案</div>
          <div className="text-[22px]">{game.name}</div>
        </div>
      </div>
      <div className="absolute left-[96px] right-[96px] top-[200px] flex justify-between">
        {stat("总时长", <>{game.hours}<span className="text-[20px] text-white/55"> 小时</span></>)}
        {stat("会话", game.sessions, `平均 ${avg} 小时 / 次`)}
        {stat("最长一次", <>{game.longest}<span className="text-[20px] text-white/55"> 小时</span></>)}
        {stat("首次游玩", <span className="text-[30px]">{game.firstPlayed}</span>, `上次 ${game.lastPlayed}`)}
        {stat("奖杯完成度", <span className={hasPlatinum(game) ? "metal-text" : ""}>{pct(game)}%</span>, game.achTotal ? `${game.earned}/${game.achTotal}` : "暂无数据")}
      </div>

      {/* Playtime curve */}
      <div className="absolute left-[96px] top-[340px]" style={{ width: CW, height: CH }}>
        <svg width={CW} height={CH} className="overflow-visible">
          <defs>
            <linearGradient id="arch-fill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" style={{ stopColor: "var(--glow)", stopOpacity: 0.5 }} />
              <stop offset="1" style={{ stopColor: "var(--glow)", stopOpacity: 0 }} />
            </linearGradient>
          </defs>
          {[0.25, 0.5, 0.75].map((f) => <line key={f} x1={0} x2={CW} y1={CH * f} y2={CH * f} stroke="rgba(255,255,255,.07)" />)}
          <motion.path d={area} fill="url(#arch-fill)" initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.8 }} />
          <motion.path d={line} fill="none" style={{ stroke: "var(--glow)" }} strokeWidth={3} initial={{ pathLength: 0 }} animate={{ pathLength: 1 }} transition={{ duration: 1.2, ease: [0.2, 0.7, 0.2, 1] }} />
          <line x1={pts[m][0]} x2={pts[m][0]} y1={0} y2={CH} stroke="rgba(255,255,255,.5)" strokeDasharray="4 5" style={{ transition: "all 200ms" }} />
          <circle cx={pts[m][0]} cy={pts[m][1]} r={8} fill="#fff" strokeWidth={4} style={{ stroke: "var(--glow)", transition: "all 200ms" }} />
        </svg>
        <div className="absolute -top-2 rounded-[12px] border border-white/10 px-4 py-2.5 text-[16px] shadow-xl backdrop-blur" style={{ left: Math.min(CW - 280, Math.max(0, pts[m][0] - 140)), width: 280, background: "rgba(14,17,25,.85)", transition: "left 200ms" }}>
          <div className="font-medium">{months[m].label} · {months[m].hours} 小时</div>
          <div className="text-white/60">获得 {byMonth[m].length} 个奖杯{byMonth[m].some((t) => t.tier === "platinum") ? " · 含白金" : ""}</div>
        </div>
      </div>
      <div className="absolute left-[96px] top-[630px] flex" style={{ width: CW + step }}>
        {months.map((x, i) => (
          <span key={x.label} className="text-[15px]" style={{ width: step, marginLeft: i === 0 ? -step / 2 : 0, textAlign: "center", color: i === m ? "#fff" : "rgba(255,255,255,.45)" }}>{x.label}</span>
        ))}
      </div>

      {/* Trophy timeline aligned with the months */}
      <div className="absolute left-[96px] top-[680px]" style={{ width: CW, height: 190 }}>
        <div className="absolute left-0 right-0 top-[96px] h-[2px] bg-white/15" />
        {milestones.map((ms) => (
          <div key={ms.label} className="absolute top-[106px] -translate-x-1/2 text-center" style={{ left: ms.i * step }}>
            <div className="mx-auto h-3 w-3 rotate-45" style={{ background: ms.label === "白金达成" ? "linear-gradient(135deg,#fff,#8fb2e6)" : "var(--glow)" }} />
            <div className={`mt-2 whitespace-nowrap text-[14px] ${ms.label === "白金达成" ? "metal-text font-semibold" : "text-white/70"}`}>{ms.label}</div>
          </div>
        ))}
        {byMonth.map((list, i) => (
          <div key={i} className="absolute bottom-[100px] flex -translate-x-1/2 flex-col-reverse items-center gap-1.5" style={{ left: i * step }}>
            {list.slice(0, 3).map((t, k) => (
              <motion.div key={t.id} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.4 + i * 0.05 + k * 0.04 }}>
                {t.icon ? <img src={t.icon} className="h-[26px] w-[26px] rounded-[6px]" style={{ outline: i === m ? "2px solid #fff" : "none" }} /> : <TrophyIcon tier={t.tier} size={26} glow={t.tier === "platinum"} />}
              </motion.div>
            ))}
            {list.length > 3 && <span className="text-[12px] text-white/60">+{list.length - 3}</span>}
          </div>
        ))}
      </div>

      {/* Focused month detail + time of day */}
      <div className="absolute bottom-[110px] left-[96px] flex gap-4">
        {byMonth[m].slice(0, 4).map((t) => (
          <div key={t.id} className="flex w-[300px] items-center gap-3 rounded-[14px] bg-white/[.06] p-3">
            {t.icon ? <img src={t.icon} className="h-[44px] w-[44px] rounded-[8px]" /> : <TrophyIcon tier={t.tier} size={44} glow />}
            <div className="min-w-0">
              <div className={`truncate text-[16px] ${t.tier === "platinum" ? "metal-text font-semibold" : ""}`}>{t.name}</div>
              <div className="text-[13px] text-white/50">{TIER_NAME[t.tier]} · {t.date?.slice(5, 10)}</div>
            </div>
          </div>
        ))}
        {!byMonth[m].length && <div className="py-4 text-[16px] text-white/45">{months[m].label}没有获得奖杯</div>}
      </div>
      <div className="absolute bottom-[110px] right-[96px] w-[420px]">
        <div className="mb-2 flex justify-between text-[14px] text-white/55"><span>游玩时段</span><span>常在 {peak}:00 前后</span></div>
        <div className="flex h-[48px] items-end gap-[3px]">
          {game.hoursOfDay.map((v, h) => <span key={h} className="flex-1 rounded-t-[2px]" style={{ height: `${(v / hourMax) * 100}%`, minHeight: 2, background: h === peak ? "var(--glow)" : "rgba(255,255,255,.25)" }} />)}
        </div>
        <div className="mt-1 flex justify-between text-[12px] text-white/35"><span>0</span><span>6</span><span>12</span><span>18</span><span>24</span></div>
      </div>
      <HintBar items={[{ g: "dpad", label: "按月浏览" }, { g: "triangle", label: "奖杯" }, { g: "circle", label: "返回" }]} />
    </div>
  );
}
