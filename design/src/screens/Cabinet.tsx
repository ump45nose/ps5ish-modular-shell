import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TIER_NAME, rarityLabel } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { celebrate } from "../lib/toast";
import { pct, hasPlatinum, profile, recentTrophies, type Game } from "../data/games";
import type { Nav } from "../App";

const TABS = ["展柜", "全部游戏", "最近获得", "最稀有"] as const;
const SHELF_SLOTS = 5;

/** 奖杯柜: trophy level, a lit platinum showcase, per-game progress, a cross-game feed and rarest trophies. */
export function Cabinet({ games, nav }: { games: Game[]; nav: Nav }) {
  const [tab, setTab] = useState(0);
  const [zone, setZone] = useState<"tabs" | "content">("content");
  const [row, setRow] = useState(0);
  const [i, setI] = useState(0);
  const pr = profile(games);
  const plats = games.filter(hasPlatinum);
  const near = games.filter((g) => g.achTotal && !hasPlatinum(g) && pct(g) >= 60).sort((a, b) => pct(b) - pct(a)).slice(0, 5);
  const all = useMemo(() => games.filter((g) => g.achTotal).sort((a, b) => pct(b) - pct(a)), [games]);
  const recent = useMemo(() => recentTrophies(games).slice(0, 24), [games]);
  const rare = useMemo(() => recentTrophies(games).filter(({ t }) => t.tier !== "platinum").sort((a, b) => a.t.rarity - b.t.rarity).slice(0, 10), [games]);

  const len = tab === 0 ? (row === 0 ? Math.max(1, plats.length) : near.length) : tab === 1 ? all.length : tab === 2 ? recent.length : rare.length;
  const cols = tab === 3 ? 5 : 1;

  useActions((a) => {
    if (a === "quick") return false;
    if (zone === "tabs") {
      if (a === "left") tab > 0 ? (sfx.tab(), setTab(tab - 1), setI(0), setRow(0)) : sfx.edge();
      if (a === "right") tab < TABS.length - 1 ? (sfx.tab(), setTab(tab + 1), setI(0), setRow(0)) : sfx.edge();
      if (a === "down" || a === "confirm") (sfx.move("down"), setZone("content"));
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (a === "l1" || a === "r1") {
      const n = (tab + (a === "l1" ? TABS.length - 1 : 1)) % TABS.length;
      sfx.tab();
      setTab(n);
      setI(0);
      setRow(0);
      return;
    }
    if (a === "back") return (sfx.back(), nav.back());
    const horizontal = tab === 0 || tab === 3;
    const prev = horizontal ? "left" : "up";
    const next = horizontal ? "right" : "down";
    if (a === prev) i > 0 && (tab !== 3 || i % cols > 0) ? (sfx.move(prev), setI(i - 1)) : sfx.edge();
    if (a === next) i < len - 1 && (tab !== 3 || i % cols < cols - 1) ? (sfx.move(next), setI(i + 1)) : sfx.edge();
    if (a === "up") {
      if (tab === 0 && row === 1) (sfx.move("up"), setRow(0), setI(0));
      else if (tab === 3 && i >= cols) (sfx.move("up"), setI(i - cols));
      else if (horizontal || i === 0) (sfx.move("up"), setZone("tabs"));
    }
    if (a === "down") {
      if (tab === 0 && row === 0 && near.length) (sfx.move("down"), setRow(1), setI(0));
      else if (tab === 3 && i + cols < len) (sfx.move("down"), setI(i + cols));
      else if (horizontal) sfx.edge();
    }
    if (a === "confirm" || a === "triangle") {
      const g = tab === 0 ? (row === 0 ? plats[i] : near[i]) : tab === 1 ? all[i] : tab === 2 ? recent[i]?.g : rare[i]?.g;
      if (!g) return sfx.edge();
      if (tab === 0 && row === 0 && a === "confirm") {
        const d = g.trophies.find((t) => t.tier === "platinum")?.date ?? "";
        celebrate.show({ game: g, date: d, replay: true });
      } else (sfx.open(), nav.go("trophies", { game: g }));
    }
  });

  const f = (n: number, r = 0) => zone === "content" && n === i && (tab !== 0 || r === row);

  return (
    <div className="absolute inset-0 overflow-hidden" style={{ background: "radial-gradient(70% 55% at 50% 0%, #22355e 0%, #0b1120 55%, #04060c 100%)" }}>
      {/* Header: level ring + tier totals */}
      <div className="absolute left-[96px] top-[56px] flex items-center gap-8">
        <LevelRing level={pr.level} progress={pr.next} />
        <div>
          <div className="text-[18px] text-white/60">奖杯柜</div>
          <div className="mt-1 text-[40px] font-semibold leading-tight">奖杯等级 <span className="metal-text">{pr.level}</span></div>
          <div className="mt-1 text-[16px] text-white/55">{pr.points.toLocaleString()} 点 · 距下一级 {Math.round((1 - pr.next) * 600)} 点 · 平均完成度 {pr.avg}%</div>
        </div>
      </div>
      <div className="absolute right-[96px] top-[78px] flex gap-10">
        {(["platinum", "gold", "silver", "bronze"] as const).map((t) => (
          <div key={t} className="flex items-center gap-3.5">
            <TrophyIcon tier={t} size={52} glow={t === "platinum"} />
            <div>
              <div className={`tabular text-[32px] font-semibold leading-none ${t === "platinum" ? "metal-text" : ""}`}>{pr.tiers[t]}</div>
              <div className="mt-1.5 text-[14px] text-white/55">{TIER_NAME[t].replace("奖杯", "")}</div>
            </div>
          </div>
        ))}
      </div>

      <div className="absolute left-[96px] right-[96px] top-[226px] flex h-[64px] items-end gap-12 border-b border-white/12">
        {TABS.map((t, k) => (
          <button key={t} onClick={() => (setTab(k), setI(0), setRow(0))} className="relative pb-4 text-[23px]" style={{ color: tab === k ? "#fff" : "rgba(255,255,255,.55)", fontWeight: tab === k ? 600 : 400 }}>
            {t}
            {tab === k && <motion.span layoutId="cab-tab" className="absolute -bottom-px left-0 right-0 h-[3px] rounded-full bg-white" transition={{ type: "spring", stiffness: 500, damping: 40 }} />}
            {zone === "tabs" && tab === k && <span className="focus-ring" style={{ inset: "-6px -16px 8px", ["--r" as string]: "12px" }} />}
          </button>
        ))}
      </div>

      <AnimatePresence mode="wait">
        <motion.div key={tab} initial={{ opacity: 0, y: 14 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }} transition={{ duration: 0.22 }} className="absolute inset-x-0 top-[320px] bottom-[100px]">
          {tab === 0 && (
            <>
              <div className="px-[96px] text-[20px] font-medium">白金展柜 <span className="ml-2 text-[16px] font-normal text-white/50">{plats.length} 座 · ✕ 重温白金时刻</span></div>
              <div className="relative mt-4 flex gap-8 px-[96px]">
                {Array.from({ length: SHELF_SLOTS }, (_, n) => {
                  const g = plats[n];
                  return g ? <Pedestal key={g.appid} g={g} focused={f(n, 0)} onClick={() => (setRow(0), setI(n), setZone("content"))} /> : <EmptySlot key={n} />;
                })}
                <div className="pointer-events-none absolute bottom-[86px] left-[60px] right-[60px] h-[14px] rounded-full" style={{ background: "linear-gradient(90deg, transparent, rgba(180,205,255,.25), transparent)", filter: "blur(6px)" }} />
              </div>
              <div className="mt-6 px-[96px] text-[20px] font-medium">即将白金</div>
              <div className="mt-4 flex gap-5 px-[96px]">
                {near.map((g, n) => (
                  <div key={g.appid} onClick={() => (setRow(1), setI(n), setZone("content"))} className={`relative flex w-[330px] cursor-pointer items-center gap-4 rounded-[18px] bg-white/[.06] p-4 ${f(n, 1) ? "pop" : ""}`} style={{ ["--r" as string]: "18px" }}>
                    <ProgressRing value={pct(g) / 100}>
                      <SmartImg srcs={g.cover} className="h-[58px] w-[58px] rounded-full object-cover" style={{ objectPosition: "50% 22%" }} />
                    </ProgressRing>
                    <div className="min-w-0">
                      <div className="truncate text-[18px] font-medium">{g.name}</div>
                      <div className="text-[15px] text-white/55">{pct(g)}% · 还差 {g.achTotal - g.earned} 个</div>
                    </div>
                    {f(n, 1) && <span className="focus-ring" style={{ inset: -6 }} />}
                  </div>
                ))}
              </div>
            </>
          )}
          {tab === 1 && (
            <ScrollList index={i} rowH={92}>
              {all.map((g, n) => (
                <div key={g.appid} className={`relative flex h-[82px] flex-none items-center gap-6 rounded-[16px] px-5 ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)", ["--r" as string]: "16px" }}>
                  <SmartImg srcs={g.cover} className="h-[58px] w-[58px] rounded-[10px] object-cover" style={{ objectPosition: "50% 22%" }} />
                  <div className="w-[480px] truncate text-[20px]">{g.name}</div>
                  <div className="h-[6px] flex-1 overflow-hidden rounded-full bg-white/12">
                    <div className="h-full rounded-full" style={{ width: `${pct(g)}%`, background: hasPlatinum(g) ? "linear-gradient(90deg,#8fb2e6,#fff)" : g.accent }} />
                  </div>
                  <div className={`tabular w-[70px] text-right text-[20px] font-semibold ${hasPlatinum(g) ? "metal-text" : ""}`}>{pct(g)}%</div>
                  <div className="flex w-[330px] justify-end gap-5">
                    {(["platinum", "gold", "silver", "bronze"] as const).map((t) => (
                      <span key={t} className="tabular flex items-center gap-1.5 text-[16px] text-white/75"><TrophyIcon tier={t} size={22} dim={!g.tiers[t].earned} />{g.tiers[t].earned}</span>
                    ))}
                  </div>
                  {f(n) && <span className="focus-ring" style={{ inset: -5 }} />}
                </div>
              ))}
            </ScrollList>
          )}
          {tab === 2 && (
            <ScrollList index={i} rowH={92}>
              {recent.map(({ t, g }, n) => {
                const month = t.date?.slice(0, 7);
                const showMonth = n === 0 || recent[n - 1].t.date?.slice(0, 7) !== month;
                return (
                  <div key={t.id} className="flex flex-none items-center gap-6">
                    <div className="w-[110px] text-right text-[16px] text-white/55">{showMonth ? (t.date === "刚刚" ? "刚刚" : month) : ""}</div>
                    <div className="relative flex h-[82px] w-[2px] items-center justify-center bg-white/12">
                      <span className="absolute h-3 w-3 rounded-full" style={{ background: t.tier === "platinum" ? "linear-gradient(135deg,#fff,#8fb2e6)" : "#fff", boxShadow: t.tier === "platinum" ? "0 0 12px #a9c4ef" : "none" }} />
                    </div>
                    <div className={`relative flex h-[82px] flex-1 items-center gap-5 rounded-[16px] px-5 ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)", ["--r" as string]: "16px" }}>
                      <SmartImg srcs={[t.icon]} className="h-[56px] w-[56px] rounded-[10px]" fallback={<span className="flex h-[56px] w-[56px] items-center justify-center rounded-[10px] bg-white/8"><TrophyIcon tier={t.tier} size={40} glow /></span>} />
                      <div className="min-w-0 flex-1">
                        <div className={`truncate text-[20px] ${t.tier === "platinum" ? "metal-text font-semibold" : ""}`}>{t.name}</div>
                        <div className="text-[15px] text-white/55">{g.name}</div>
                      </div>
                      <span className="text-[15px] text-white/50">{TIER_NAME[t.tier]} · {t.rarity}%</span>
                      <TrophyIcon tier={t.tier} size={32} />
                      {f(n) && <span className="focus-ring" style={{ inset: -5 }} />}
                    </div>
                  </div>
                );
              })}
            </ScrollList>
          )}
          {tab === 3 && (
            <div className="grid grid-cols-5 gap-6 px-[96px]">
              {rare.map(({ t, g }, n) => (
                <div key={t.id} className={`relative flex h-[290px] flex-col items-center rounded-[20px] p-5 text-center ${f(n) ? "pop" : ""}`} style={{ background: f(n) ? "rgba(255,255,255,.14)" : "rgba(255,255,255,.05)", ["--r" as string]: "20px" }}>
                  <SmartImg srcs={[t.icon]} className="h-[110px] w-[110px] rounded-[16px]" fallback={<TrophyIcon tier={t.tier} size={110} />} />
                  <div className="mt-4 line-clamp-2 text-[18px] font-medium leading-snug">{t.name}</div>
                  <div className="mt-1 truncate text-[14px] text-white/50">{g.name}</div>
                  <div className="mt-auto flex items-center gap-2 text-[15px]">
                    <TrophyIcon tier={t.tier} size={22} />
                    <span className="font-semibold">{t.rarity}%</span>
                    <span className="text-white/55">{rarityLabel(t.rarity)}</span>
                  </div>
                  {f(n) && <span className="focus-ring" style={{ inset: -6 }} />}
                </div>
              ))}
            </div>
          )}
        </motion.div>
      </AnimatePresence>
      <HintBar items={[{ g: "dpad", label: "浏览" }, { g: "l1", label: "切换分类" }, { g: "cross", label: tab === 0 && row === 0 ? "重温" : "奖杯" }, { g: "circle", label: "返回" }]} />
    </div>
  );
}

function ScrollList({ index, rowH, children }: { index: number; rowH: number; children: React.ReactNode }) {
  const view = 620;
  const y = Math.max(0, index * rowH - view / 2 + rowH);
  return (
    <div className="absolute inset-x-[82px] top-0 overflow-hidden" style={{ height: view + 20 }}>
      <div className="flex flex-col gap-[10px] p-[14px]" style={{ transform: `translateY(${-y}px)`, transition: "transform 200ms cubic-bezier(.3,.7,.3,1)" }}>{children}</div>
    </div>
  );
}

function Pedestal({ g, focused, onClick }: { g: Game; focused: boolean; onClick: () => void }) {
  const date = g.trophies.find((t) => t.tier === "platinum")?.date?.slice(0, 10);
  return (
    <div onClick={onClick} className="relative flex w-[290px] cursor-pointer flex-col items-center" style={{ ["--r" as string]: "24px" }}>
      <motion.div animate={{ y: focused ? -14 : 0, scale: focused ? 1.08 : 1 }} transition={{ type: "spring", stiffness: 260, damping: 18 }} className="relative z-10">
        <div className="absolute -inset-10 rounded-full" style={{ background: "radial-gradient(circle, rgba(170,205,255,.45), transparent 65%)", opacity: focused ? 1 : 0.5, transition: "opacity 300ms" }} />
        <TrophyIcon tier="platinum" size={150} glow />
        {focused && (
          <>
            <span className="twinkle" style={{ left: -6, top: 20 }} />
            <span className="twinkle" style={{ right: -4, top: -6, animationDelay: ".7s" }} />
          </>
        )}
      </motion.div>
      {/* Lit pedestal */}
      <div className="relative -mt-3 h-[34px] w-[220px] rounded-[50%]" style={{ background: "radial-gradient(ellipse at 50% 30%, rgba(220,235,255,.9), rgba(120,150,210,.35) 55%, transparent 72%)" }} />
      <div className="relative -mt-4 h-[70px] w-[200px] overflow-hidden rounded-b-[14px]" style={{ background: "linear-gradient(180deg, #2a3a5e, #111a2e)" }}>
        <SmartImg srcs={g.cover} className="absolute inset-0 h-full w-full object-cover opacity-50 mix-blend-luminosity" style={{ objectPosition: "50% 22%" }} />
        <div className="absolute inset-0 bg-gradient-to-b from-white/10 to-transparent" />
      </div>
      <div className="mt-3 w-full truncate text-center text-[18px] font-medium">{g.name}</div>
      <div className="text-[14px] text-white/50">{date}</div>
      {focused && <span className="focus-ring platinum" style={{ inset: "-14px -10px -10px" }} />}
    </div>
  );
}

function EmptySlot() {
  return (
    <div className="flex w-[290px] flex-col items-center">
      <div className="flex h-[150px] w-[150px] items-center justify-center rounded-full border-2 border-dashed border-white/15 text-[15px] text-white/35">下一座</div>
      <div className="mt-3 h-[34px] w-[220px] rounded-[50%]" style={{ background: "radial-gradient(ellipse at 50% 30%, rgba(255,255,255,.12), transparent 70%)" }} />
      <div className="-mt-4 h-[70px] w-[200px] rounded-b-[14px] bg-white/[.04]" />
    </div>
  );
}

function ProgressRing({ value, children }: { value: number; children: React.ReactNode }) {
  const r = 34;
  const c = 2 * Math.PI * r;
  return (
    <div className="relative flex h-[76px] w-[76px] flex-none items-center justify-center">
      <svg width={76} height={76} className="absolute inset-0 -rotate-90">
        <circle cx={38} cy={38} r={r} fill="none" stroke="rgba(255,255,255,.12)" strokeWidth={4} />
        <circle cx={38} cy={38} r={r} fill="none" stroke="#cfe0ff" strokeWidth={4} strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - value)} />
      </svg>
      {children}
    </div>
  );
}

function LevelRing({ level, progress }: { level: number; progress: number }) {
  const r = 62;
  const c = 2 * Math.PI * r;
  return (
    <div className="relative flex h-[140px] w-[140px] items-center justify-center">
      <svg width={140} height={140} className="absolute inset-0 -rotate-90">
        <defs>
          <linearGradient id="lvl" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0" stopColor="#ffffff" />
            <stop offset="1" stopColor="#7f9fd6" />
          </linearGradient>
        </defs>
        <circle cx={70} cy={70} r={r} fill="rgba(255,255,255,.04)" stroke="rgba(255,255,255,.12)" strokeWidth={6} />
        <motion.circle cx={70} cy={70} r={r} fill="none" stroke="url(#lvl)" strokeWidth={6} strokeLinecap="round" strokeDasharray={c} initial={{ strokeDashoffset: c }} animate={{ strokeDashoffset: c * (1 - progress) }} transition={{ duration: 1.2, ease: [0.2, 0.7, 0.2, 1] }} />
      </svg>
      <div className="text-center">
        <TrophyIcon tier="platinum" size={34} glow />
        <div className="metal-text tabular text-[34px] font-semibold leading-none">{level}</div>
      </div>
    </div>
  );
}
