import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Pause, Play, WifiOff, HardDrive, Trash2, RefreshCw } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { SmartImg } from "../components/SmartImg";
import { Dialog } from "../components/Dialog";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { system, useSystem } from "../lib/system";
import { toast } from "../lib/toast";
import { GAMES, SOURCE_NAME, type Game } from "../data/games";
import type { Nav } from "../App";

const TABS = ["下载", "更新", "存储"] as const;

/** 下载与存储: queue progress, available updates, and per-drive space with uninstall. */
export function Downloads({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const [tab, setTab] = useState(0);
  const [i, setI] = useState(0);
  const [confirm, setConfirm] = useState<Game | null>(null);
  const installs = sys.downloads.filter((d) => d.kind === "install" || d === sys.downloads[0]);
  const updates = sys.downloads.filter((d) => d.kind === "update");
  const installed = GAMES.filter((g) => g.installed && !system.isUninstalled(g.appid)).concat(sys.local).sort((a, b) => b.sizeGB - a.sizeGB);
  const len = tab === 0 ? installs.length : tab === 1 ? updates.length : installed.length;
  const used = installed.reduce((a, g) => a + g.sizeGB, 0);

  useActions((a) => {
    if (a === "quick") return false;
    if (a === "l1" || a === "r1") {
      sfx.tab();
      setTab((t) => (t + (a === "l1" ? 2 : 1)) % 3);
      setI(0);
      return;
    }
    if (a === "up") i > 0 ? (sfx.tick("up"), setI(i - 1)) : sfx.edge();
    if (a === "down") i < len - 1 ? (sfx.tick("down"), setI(i + 1)) : sfx.edge();
    if (a === "confirm") {
      if (tab === 0 && installs[i]) (sfx.toggle(installs[i].paused), system.togglePause(installs[i].appid));
      if (tab === 1 && updates[i]) (sfx.confirm(), system.startUpdate(updates[i].appid), toast.push({ kind: "info", title: "已移到队列最前", body: updates[i].name }));
      if (tab === 2 && installed[i]) (sfx.open(), setConfirm(installed[i]));
    }
    if (a === "back") (sfx.back(), nav.back());
  }, !confirm);

  const eta = (gb: number, done: number, speed: number) => {
    const s = speed ? (gb * (1 - done) * 1024) / speed : 0;
    return s > 3600 ? `${Math.floor(s / 3600)} 小时 ${Math.round((s % 3600) / 60)} 分` : `${Math.max(1, Math.round(s / 60))} 分钟`;
  };

  return (
    <div className="absolute inset-0" style={{ background: "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)" }}>
      <div className="absolute left-[96px] top-[56px] text-[34px] font-light">下载与存储</div>
      <div className="absolute left-[96px] right-[96px] top-[128px] flex h-[64px] items-end gap-12 border-b border-white/12">
        {TABS.map((t, k) => (
          <button key={t} onClick={() => (setTab(k), setI(0))} className="relative pb-4 text-[23px]" style={{ color: tab === k ? "#fff" : "rgba(255,255,255,.55)", fontWeight: tab === k ? 600 : 400 }}>
            {t}
            {k === 1 && updates.length > 0 && <span className="ml-2 rounded-full bg-[color:var(--glow)] px-2 text-[13px] font-semibold text-black">{updates.length}</span>}
            {tab === k && <motion.span layoutId="dl-tab" className="absolute -bottom-px left-0 right-0 h-[3px] rounded-full bg-white" />}
          </button>
        ))}
        {!sys.online && <span className="mb-4 ml-auto flex items-center gap-2 rounded-full bg-amber-300/15 px-4 py-1.5 text-[16px] text-amber-200"><WifiOff size={17} /> 网络不可用 · 下载已暂停</span>}
      </div>

      <AnimatePresence mode="wait">
        <motion.div key={tab} initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }} className="absolute bottom-[110px] left-[96px] right-[96px] top-[230px]">
          {tab === 0 && (
            installs.length === 0 ? (
              <div className="flex h-full items-center justify-center text-[20px] text-white/50">没有进行中的下载</div>
            ) : (
              <div className="space-y-4">
                {installs.map((d, k) => {
                  const f = k === i;
                  const active = d === sys.downloads[0];
                  return (
                    <div key={d.appid} className={`relative flex items-center gap-6 rounded-[20px] px-6 ${f ? "pop" : ""}`} style={{ height: active ? 200 : 110, background: f ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)", ["--r" as string]: "20px" }}>
                      <SmartImg srcs={[d.cover]} className="rounded-[12px] object-cover" style={{ width: active ? 140 : 70, height: active ? 140 : 70, objectPosition: "50% 22%" }} />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-3">
                          <span className="truncate text-[22px] font-medium">{d.name}</span>
                          <span className="rounded-full bg-white/10 px-3 py-0.5 text-[14px] text-white/70">{d.source}</span>
                          {d.kind === "update" && <span className="text-[15px] text-white/55">更新 {d.version}</span>}
                        </div>
                        {active ? (
                          <>
                            <div className="mt-4 h-[8px] overflow-hidden rounded-full bg-white/12">
                              <motion.div className="h-full rounded-full" style={{ background: d.paused ? "rgba(255,255,255,.5)" : "var(--glow)" }} animate={{ width: `${d.done * 100}%` }} transition={{ duration: 0.8 }} />
                            </div>
                            <div className="tabular mt-3 flex gap-8 text-[17px] text-white/70">
                              <span className="text-white">{Math.round(d.done * 100)}%</span>
                              <span>{(d.totalGB * d.done).toFixed(1)} / {d.totalGB} GB</span>
                              <span>{d.paused || !sys.online ? "已暂停" : `${d.speed.toFixed(1)} MB/s`}</span>
                              {!d.paused && sys.online && <span>剩余约 {eta(d.totalGB, d.done, d.speed)}</span>}
                            </div>
                          </>
                        ) : (
                          <div className="mt-1 text-[16px] text-white/50">排队中 · {d.totalGB} GB</div>
                        )}
                      </div>
                      {active && (
                        <span className="flex h-[60px] w-[60px] items-center justify-center rounded-full" style={{ background: f ? "#fff" : "rgba(255,255,255,.14)", color: f ? "#000" : "#fff" }}>
                          {d.paused ? <Play size={26} fill="currentColor" /> : <Pause size={26} fill="currentColor" />}
                        </span>
                      )}
                      {f && <span className="focus-ring" style={{ inset: -6 }} />}
                    </div>
                  );
                })}
                <div className="px-2 text-[15px] text-white/45">游戏运行时下载自动降速；睡眠模式下继续下载。</div>
              </div>
            )
          )}
          {tab === 1 && (
            <div className="space-y-3">
              {updates.map((d, k) => (
                <div key={d.appid} className={`relative flex h-[96px] items-center gap-5 rounded-[18px] px-5 ${k === i ? "pop" : ""}`} style={{ background: k === i ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)", ["--r" as string]: "18px" }}>
                  <SmartImg srcs={[d.cover]} className="h-[64px] w-[64px] rounded-[12px] object-cover" style={{ objectPosition: "50% 22%" }} />
                  <div className="flex-1">
                    <div className="text-[20px]">{d.name}</div>
                    <div className="text-[15px] text-white/55">版本 {d.version} · {d.totalGB} GB · {d.source}</div>
                  </div>
                  {d === sys.downloads[0] ? <span className="tabular text-[16px]">{Math.round(d.done * 100)}%</span> : <span className="flex items-center gap-2 rounded-full bg-white px-5 py-2 text-[16px] font-medium text-black"><RefreshCw size={16} /> 立即更新</span>}
                  {k === i && <span className="focus-ring" style={{ inset: -5 }} />}
                </div>
              ))}
              <div className="px-2 pt-2 text-[15px] text-white/45">其余 {GAMES.length - updates.length} 款游戏已是最新 · 自动更新在空闲和睡眠时进行</div>
            </div>
          )}
          {tab === 2 && (
            <div className="grid h-full grid-cols-[560px_1fr] gap-10">
              <div className="space-y-5">
                {[
                  { name: "C: 系统盘 · NVMe 1 TB", total: 1000, parts: [["系统", 180, "#6b7280"], ["游戏", 260, "var(--glow)"], ["截图与录像", 14, "#f59e0b"]] },
                  { name: "D: 游戏盘 · NVMe 2 TB", total: 2000, parts: [["游戏", Math.round(used), "var(--glow)"], ["其他", 120, "#6b7280"]] },
                ].map((d) => {
                  const u = d.parts.reduce((a, p) => a + (p[1] as number), 0);
                  return (
                    <div key={d.name} className="rounded-[20px] bg-white/[.05] p-6">
                      <div className="flex items-center justify-between text-[19px]"><span className="flex items-center gap-3"><HardDrive size={20} />{d.name}</span><span className="tabular text-white/60">可用 {d.total - u} GB</span></div>
                      <div className="mt-4 flex h-[12px] overflow-hidden rounded-full bg-white/10">
                        {d.parts.map(([k, v, c]) => <span key={String(k)} style={{ width: `${((v as number) / d.total) * 100}%`, background: c as string }} />)}
                      </div>
                      <div className="mt-3 flex gap-6 text-[15px] text-white/60">
                        {d.parts.map(([k, v, c]) => <span key={String(k)} className="flex items-center gap-2"><span className="h-2.5 w-2.5 rounded-full" style={{ background: c as string }} />{k} {v} GB</span>)}
                      </div>
                    </div>
                  );
                })}
              </div>
              <div className="relative overflow-hidden">
                <div className="space-y-2.5 p-[8px]" style={{ transform: `translateY(${-Math.max(0, i * 82 - 400)}px)`, transition: "transform 200ms" }}>
                  {installed.map((g, k) => (
                    <div key={g.appid} className="relative flex h-[72px] items-center gap-4 rounded-[14px] px-4" style={{ background: k === i ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)" }}>
                      <SmartImg srcs={g.cover} className="h-[50px] w-[50px] rounded-[10px] object-cover" style={{ objectPosition: "50% 22%" }} />
                      <span className="flex-1 truncate text-[18px]">{g.name}</span>
                      <span className="text-[14px] text-white/45">{SOURCE_NAME[g.source]}</span>
                      <span className="tabular w-[90px] text-right text-[17px]">{g.sizeGB} GB</span>
                      {k === i && <span className="flex items-center gap-1.5 rounded-full bg-[#ff5a5f]/20 px-3 py-1 text-[14px] text-[#ff9a9d]"><Trash2 size={14} /> 卸载</span>}
                      {k === i && <span className="focus-ring" style={{ inset: -4 }} />}
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}
        </motion.div>
      </AnimatePresence>
      <HintBar items={[{ g: "l1", label: "切换" }, { g: "cross", label: tab === 0 ? "暂停 / 继续" : tab === 1 ? "立即更新" : "卸载" }, { g: "circle", label: "返回" }]} />
      <AnimatePresence>
        {confirm && (
          <Dialog key="un" title={`卸载《${confirm.name}》？`} body={`将释放 ${confirm.sizeGB} GB。存档、截图与奖杯记录会保留；云存档由平台管理。`} buttons={[{ label: "卸载", tone: "danger", run: () => (system.uninstall(confirm.appid), toast.push({ kind: "info", title: "已卸载", body: `${confirm.name} · 释放 ${confirm.sizeGB} GB` }), setConfirm(null)) }, { label: "取消", run: () => setConfirm(null) }]} initial={1} onCancel={() => setConfirm(null)} />
        )}
      </AnimatePresence>
    </div>
  );
}
