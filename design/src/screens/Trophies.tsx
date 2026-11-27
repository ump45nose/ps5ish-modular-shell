import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Lock, LayoutList, GalleryHorizontal, ArrowDownUp } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TIER_NAME, rarityLabel } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { store } from "../lib/store";
import { toast, celebrate } from "../lib/toast";
import { system } from "../lib/system";
import { pct, hasPlatinum, type Game, type Trophy } from "../data/games";
import type { Nav } from "../App";

const FILTERS = ["全部", "已获得", "未获得"] as const;
const SORTS = ["默认", "稀有度", "获得时间"] as const;
const TIERS = ["platinum", "gold", "silver", "bronze"] as const;

export function Trophies({ game, nav }: { game: Game; nav: Nav }) {
  const { s, set } = useSettings();
  const [filter, setFilter] = useState(0);
  const [sort, setSort] = useState(0);
  const [zone, setZone] = useState<"head" | "list">("list");
  const [head, setHead] = useState(0);
  const [i, setI] = useState(0);
  const horizontal = s.trophyLayout === "horizontal";

  const list = useMemo(() => {
    let l = game.trophies.filter((t) => (filter === 1 ? t.earned : filter === 2 ? !t.earned : true));
    if (sort === 1) l = [...l].sort((a, b) => a.rarity - b.rarity);
    if (sort === 2) l = [...l].sort((a, b) => Number(b.earned) - Number(a.earned) || (b.date ?? "").localeCompare(a.date ?? ""));
    return l;
  }, [game.trophies, filter, sort]);
  const t = list[Math.min(i, list.length - 1)];
  const plat = hasPlatinum(game);
  const p = pct(game);

  const unlock = (tr: Trophy) => {
    if (tr.earned || tr.tier === "platinum") {
      toast.push({ kind: "info", title: tr.earned ? "该奖杯已获得" : "白金奖杯需获得全部奖杯", body: "演示：对未获得的普通奖杯按 □" });
      return;
    }
    store.unlock(tr.id);
    sfx.trophy();
    const title = tr.hidden ? "最后的誓言" : tr.name;
    if (s.notifyTrophy) toast.push({ kind: "trophy", title, body: `${TIER_NAME[tr.tier]} · ${game.name}`, tier: tr.tier, icon: tr.icon });
    system.notify({ kind: "trophy", title, body: `${game.name} · ${TIER_NAME[tr.tier]}`, tier: tr.tier, appid: game.appid });
    const platinum = game.trophies.find((x) => x.tier === "platinum");
    const remaining = game.achTotal - game.earned - 1;
    if (platinum && !platinum.earned && remaining <= 0) {
      window.setTimeout(() => {
        store.unlock(platinum.id);
        system.notify({ kind: "trophy", title: "白金奖杯", body: `${game.name} · 已获得全部奖杯`, tier: "platinum", appid: game.appid });
        if (s.platinumCelebrate) celebrate.show({ game: { ...game, earned: game.achTotal }, date: "刚刚" });
        else {
          sfx.platinum();
          toast.push({ kind: "platinum", title: platinum.name, body: `你已获得《${game.name}》的全部奖杯`, tier: "platinum", image: game.cover[0] });
        }
      }, 1900);
    }
  };

  useActions((a) => {
    if (a === "quick") return false;
    if (zone === "head") {
      if (a === "left") setHead((h) => (sfx.move(), Math.max(0, h - 1)));
      if (a === "right") setHead((h) => (sfx.move(), Math.min(4, h + 1)));
      if (a === "down") (sfx.move(), setZone("list"));
      if (a === "confirm") {
        sfx.confirm();
        if (head <= 2) {
          setFilter(head);
          setI(0);
        }
        if (head === 3) setSort((x) => (x + 1) % SORTS.length);
        if (head === 4) set("trophyLayout", horizontal ? "vertical" : "horizontal");
      }
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    const prev = horizontal ? "left" : "up";
    const next = horizontal ? "right" : "down";
    if (a === next) i < list.length - 1 ? (sfx.tick(next), setI(i + 1)) : sfx.edge();
    if (a === prev) {
      sfx.tick(prev);
      if (i > 0) setI(i - 1);
      else {
        setHead(filter);
        setZone("head");
      }
    }
    if (a === "up" && horizontal) (sfx.move(), setHead(filter), setZone("head"));
    if (a === "l1" || a === "r1") {
      sfx.move();
      setFilter((f) => (f + (a === "l1" ? 2 : 1)) % 3);
      setI(0);
    }
    if (a === "square" && t) unlock(t);
    if (a === "back") (sfx.back(), nav.back());
  });

  const chip = (label: React.ReactNode, k: number, active: boolean, onClick: () => void) => (
    <button key={k} onClick={onClick} className="relative flex h-[46px] items-center gap-2 rounded-full px-5 text-[18px]" style={{ background: active ? "#fff" : "rgba(255,255,255,.1)", color: active ? "#000" : "#fff", ["--r" as string]: "999px" }}>
      {label}
      {zone === "head" && head === k && <span className="focus-ring pop" style={{ inset: -6 }} />}
    </button>
  );

  const rowH = 106;
  const listTop = 330;
  const viewH = 1080 - listTop - 120;
  const scrollY = Math.max(0, Math.min(list.length * (rowH + 10) - viewH, i * (rowH + 10) - viewH / 2 + rowH));
  const cardW = 290;
  const scrollX = Math.max(0, i * (cardW + 22) - 640);

  return (
    <div className="absolute inset-0" style={s.dynamicColor ? ({ ["--glow" as string]: game.accent } as React.CSSProperties) : undefined}>
      <Backdrop images={game.hero} blur={38} dim={0.45} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "linear-gradient(180deg, color-mix(in srgb, var(--surface) 55%, transparent), color-mix(in srgb, var(--surface) 88%, transparent) 40%)" }} />

      {/* Header */}
      <div className="absolute left-[96px] top-[60px] flex items-center gap-8">
        <SmartImg srcs={game.cover} className="h-[132px] w-[132px] rounded-[18px] object-cover shadow-2xl" style={{ objectPosition: "50% 22%" }} fallback={<div className="h-[132px] w-[132px] rounded-[18px] bg-white/10" />} />
        <div>
          <div className="text-[18px] text-white/60">奖杯</div>
          <div className="mt-1 max-w-[760px] truncate text-[42px] font-semibold leading-tight">{game.name}</div>
          {game.achTotal > 0 && (
            <div className="mt-3 flex items-center gap-5">
              <span className={`tabular text-[30px] font-semibold ${plat ? "metal-text" : ""}`}>{p}%</span>
              <span className="h-[6px] w-[420px] overflow-hidden rounded-full bg-white/15">
                <span className="block h-full rounded-full" style={{ width: `${p}%`, background: plat ? "linear-gradient(90deg,#8fb2e6,#fff,#a9c4ef)" : "#fff", transition: "width 600ms ease" }} />
              </span>
              <span className="tabular text-[20px] text-white/70">{game.earned}/{game.achTotal}</span>
            </div>
          )}
        </div>
      </div>
      {game.achTotal > 0 && (
        <div className="absolute right-[96px] top-[78px] flex gap-10">
          {TIERS.map((tier) => (
            <div key={tier} className="flex items-center gap-3.5">
              <TrophyIcon tier={tier} size={50} dim={!game.tiers[tier].earned} glow={tier === "platinum" && plat} />
              <div>
                <div className={`tabular text-[28px] font-semibold leading-none ${tier === "platinum" && plat ? "metal-text" : ""}`}>
                  {game.tiers[tier].earned}
                  <span className="text-[18px] font-normal text-white/50">/{game.tiers[tier].total}</span>
                </div>
                <div className="mt-1.5 text-[14px] text-white/55">{TIER_NAME[tier].replace("奖杯", "")}</div>
              </div>
            </div>
          ))}
        </div>
      )}

      {game.achTotal === 0 ? (
        <div className="absolute inset-x-0 top-[300px] flex flex-col items-center gap-5 text-center">
          <TrophyIcon tier="silver" size={120} dim />
          <div className="text-[30px] font-medium">该游戏暂未提供奖杯数据</div>
          <div className="max-w-[640px] text-[18px] leading-relaxed text-white/55">该游戏没有平台成就。成就数据每次稳定停留后同步，不会写回平台状态。</div>
          <HintBar items={[{ g: "circle", label: "返回" }]} />
        </div>
      ) : (
        <>
          {/* Tools */}
          <div className="absolute left-[96px] right-[96px] top-[248px] flex items-center gap-3">
            {FILTERS.map((f, k) => chip(f, k, filter === k, () => (setFilter(k), setI(0))))}
            <span className="mx-3 h-7 w-px bg-white/20" />
            {chip(<><ArrowDownUp size={18} /> 排序：{SORTS[sort]}</>, 3, false, () => setSort((x) => (x + 1) % 3))}
            {chip(horizontal ? <><GalleryHorizontal size={18} /> 横向卡片</> : <><LayoutList size={18} /> 纵向列表</>, 4, false, () => set("trophyLayout", horizontal ? "vertical" : "horizontal"))}
            <span className="ml-auto text-[16px] text-white/45">隐藏且未获得的奖杯不显示名称与描述</span>
          </div>

          {!horizontal ? (
            <>
              <div className="absolute overflow-hidden" style={{ left: 82, top: listTop - 14, width: 1090, height: viewH + 14 }}>
                <div style={{ transform: `translateY(${-scrollY}px)`, transition: "transform 200ms cubic-bezier(.3,.7,.3,1)", padding: 14 }} className="flex flex-col gap-[10px]">
                  {list.map((tr, n) => (
                    <TrophyRow key={tr.id} t={tr} focused={zone === "list" && n === i} h={rowH} onClick={() => (setZone("list"), setI(n))} />
                  ))}
                </div>
              </div>
              {t && <Detail t={t} game={game} className="absolute right-[96px] top-[330px] h-[630px] w-[600px]" />}
            </>
          ) : (
            <>
              <div className="absolute left-0 right-0 overflow-hidden" style={{ top: listTop - 14, height: 440 }}>
                <div className="flex gap-[22px]" style={{ paddingLeft: 96, paddingTop: 14, transform: `translateX(${-scrollX}px)`, transition: "transform 220ms cubic-bezier(.3,.7,.3,1)" }}>
                  {list.map((tr, n) => (
                    <TrophyCard key={tr.id} t={tr} w={cardW} focused={zone === "list" && n === i} onClick={() => (setZone("list"), setI(n))} />
                  ))}
                </div>
              </div>
              {t && <Detail t={t} game={game} compact className="absolute left-[96px] right-[96px] top-[790px] h-[180px]" />}
            </>
          )}
          <Spec style={{ left: 96, top: 300 }}>行高 106 · 图标 76 · 白金：蓝白金属渐变 4.5s 循环 + 柔光 · 详情区独立滚动</Spec>
          <HintBar items={[{ g: "dpad", label: "浏览" }, { g: "l1", label: "筛选" }, { g: "square", label: "模拟解锁（演示）" }, { g: "circle", label: "返回" }]} />
        </>
      )}
    </div>
  );
}

function TrophyArt({ t, size, radius = 12 }: { t: Trophy; size: number; radius?: number }) {
  if (t.hidden && !t.earned)
    return (
      <div className="flex flex-none items-center justify-center bg-white/8" style={{ width: size, height: size, borderRadius: radius }}>
        <Lock size={size * 0.36} className="text-white/45" />
      </div>
    );
  if (t.tier === "platinum" || !t.icon)
    return (
      <div className="flex flex-none items-center justify-center" style={{ width: size, height: size, borderRadius: radius, background: t.tier === "platinum" ? "radial-gradient(circle at 50% 35%, rgba(170,205,255,.35), rgba(255,255,255,.04) 70%)" : "rgba(255,255,255,.06)" }}>
        <TrophyIcon tier={t.tier} size={size * 0.7} dim={!t.earned} glow={t.earned} />
      </div>
    );
  return <img src={t.icon} className="flex-none object-cover" style={{ width: size, height: size, borderRadius: radius, filter: t.earned ? "none" : "grayscale(1) brightness(.55)" }} />;
}

function TrophyRow({ t, focused, h, onClick }: { t: Trophy; focused: boolean; h: number; onClick: () => void }) {
  const platinum = t.tier === "platinum";
  return (
    <div onClick={onClick} className={`relative flex flex-none cursor-pointer items-center gap-6 rounded-[16px] px-5 ${focused ? "pop" : ""}`} style={{ height: h, background: focused ? "rgba(255,255,255,.14)" : platinum ? "linear-gradient(90deg, rgba(160,195,250,.14), rgba(255,255,255,.04))" : "rgba(255,255,255,.05)", ["--r" as string]: "16px" }}>
      <TrophyArt t={t} size={76} />
      <div className="min-w-0 flex-1">
        <div className={`truncate text-[22px] font-medium ${platinum && t.earned ? "metal-text" : t.earned ? "text-white" : "text-white/75"}`}>{t.hidden && !t.earned ? "隐藏奖杯" : t.name}</div>
        <div className="mt-1 text-[16px] text-white/50">
          {TIER_NAME[t.tier]} · {t.rarity}% {rarityLabel(t.rarity)}
        </div>
      </div>
      <div className="text-right text-[15px] text-white/50">{t.earned ? t.date : "未获得"}</div>
      <TrophyIcon tier={t.tier} size={36} dim={!t.earned} />
      {focused && <span className="focus-ring" style={{ inset: -6 }} />}
    </div>
  );
}

function TrophyCard({ t, w, focused, onClick }: { t: Trophy; w: number; focused: boolean; onClick: () => void }) {
  return (
    <div onClick={onClick} className={`relative flex flex-none cursor-pointer flex-col items-center rounded-[22px] p-6 text-center ${focused ? "pop" : ""}`} style={{ width: w, height: 410, background: focused ? "rgba(255,255,255,.15)" : "rgba(255,255,255,.06)", ["--r" as string]: "22px" }}>
      <TrophyArt t={t} size={170} radius={20} />
      <div className={`mt-6 line-clamp-2 text-[21px] font-medium leading-snug ${t.tier === "platinum" && t.earned ? "metal-text" : ""}`}>{t.hidden && !t.earned ? "隐藏奖杯" : t.name}</div>
      <div className="mt-auto flex items-center gap-2 text-[15px] text-white/55">
        <TrophyIcon tier={t.tier} size={24} dim={!t.earned} />
        {t.rarity}% · {t.earned ? "已获得" : "未获得"}
      </div>
      {focused && <span className="focus-ring" style={{ inset: -6 }} />}
    </div>
  );
}

function Detail({ t, game, className, compact = false }: { t: Trophy; game: Game; className: string; compact?: boolean }) {
  const hidden = t.hidden && !t.earned;
  const desc = hidden
    ? "这是一个隐藏奖杯。继续游玩以了解详细信息。"
    : t.tier === "platinum"
      ? `获得《${game.name}》的全部奖杯。`
      : "成就描述来自平台成就数据（本原型只抓取了 Steam 公开的成就名称与图标）。";
  return (
    <AnimatePresence mode="wait">
      <motion.div key={t.id} initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.16 }} className={`${className} overflow-hidden rounded-[24px] border border-white/10`} style={{ background: "rgba(12,15,22,.55)", backdropFilter: "blur(28px)" }}>
        <div className={`flex h-full ${compact ? "items-center gap-8 px-8" : "flex-col p-9"}`}>
          <div className={compact ? "" : "flex justify-center"}>
            <div className="relative">
              {t.tier === "platinum" && t.earned && <div className="absolute -inset-8 rounded-full" style={{ background: "radial-gradient(circle, rgba(160,200,255,.35), transparent 65%)" }} />}
              <TrophyArt t={t} size={compact ? 130 : 200} radius={24} />
            </div>
          </div>
          <div className={compact ? "flex-1" : "mt-8"}>
            <div className="flex items-center gap-2.5 text-[17px] text-white/65">
              <TrophyIcon tier={t.tier} size={26} dim={!t.earned} />
              {TIER_NAME[t.tier]}
            </div>
            <div className={`mt-2 text-[32px] font-semibold leading-tight ${t.tier === "platinum" && t.earned ? "metal-text" : ""}`}>{hidden ? "隐藏奖杯" : t.name}</div>
            <p className="mt-3 text-[18px] leading-relaxed text-white/65">{desc}</p>
          </div>
          <div className={compact ? "w-[420px]" : "mt-auto"}>
            <div className="flex justify-between text-[17px]">
              <span className="text-white/60">{t.rarity}% 的玩家获得</span>
              <span className="font-medium">{rarityLabel(t.rarity)}</span>
            </div>
            <div className="mt-2.5 h-[6px] overflow-hidden rounded-full bg-white/12">
              <div className="h-full rounded-full bg-white/85" style={{ width: `${Math.max(2, t.rarity)}%` }} />
            </div>
            <div className="mt-5 text-[17px] text-white/60">{t.earned ? `获得时间 · ${t.date}` : "未获得"}</div>
          </div>
        </div>
      </motion.div>
    </AnimatePresence>
  );
}
