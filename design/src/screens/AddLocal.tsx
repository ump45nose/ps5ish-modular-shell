import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { FolderSearch, FileCode2, Check, HardDrive, Folder, ChevronRight, Pencil } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import { SmartImg } from "../components/SmartImg";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { system, useSystem } from "../lib/system";
import { toast } from "../lib/toast";
import { LOCAL_CANDIDATES, localGame } from "../data/games";
import type { Nav } from "../App";

type Cand = (typeof LOCAL_CANDIDATES)[number];
const CDN = "https://cdn.cloudflare.steamstatic.com/steam/apps";
// Mock file tree for the manual picker.
const TREE: Record<string, string[]> = {
  "": ["C:", "D:", "E:"],
  "C:": ["Program Files", "Users"],
  "D:": ["Games", "Epic Games"],
  "D:\\Games": ["Hollow Knight", "Celeste"],
  "D:\\Games\\Hollow Knight": ["hollow_knight.exe", "UnityCrashHandler64.exe", "hollow_knight_Data"],
  "D:\\Games\\Celeste": ["Celeste.exe", "Content"],
  "E:": ["绿色版"],
  "E:\\绿色版": ["Stardew Valley", "Terraria"],
  "E:\\绿色版\\Stardew Valley": ["Stardew Valley.exe"],
  "E:\\绿色版\\Terraria": ["Terraria.exe"],
};

/** 添加本地游戏: scan folders or pick an executable, then confirm matched art and name. */
export function AddLocal({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const [step, setStep] = useState<"method" | "scan" | "browse" | "match">("method");
  const [i, setI] = useState(0);
  const [scan, setScan] = useState(0);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [path, setPath] = useState("");
  const [queue, setQueue] = useState<Cand[]>([]);
  const [names, setNames] = useState<Record<number, string>>({});
  const [art, setArt] = useState<Record<number, number>>({});
  const [kb, setKb] = useState<number | null>(null);
  const added = new Set(sys.local.map((g) => g.appid));
  const cands = LOCAL_CANDIDATES.filter((c) => !added.has(c.id));

  useEffect(() => {
    if (step !== "scan") return;
    setScan(0);
    setPicked(new Set(cands.filter((c) => c.match > 0.8).map((c) => c.id)));
    const t = setInterval(() => setScan((x) => Math.min(1, x + 0.05)), 70);
    return () => clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step]);

  const entries = TREE[path] ?? [];
  const finish = () => {
    queue.forEach((c) => system.addLocal(localGame(art[c.id] ?? c.id, names[c.id] ?? c.name, c.accent)));
    sfx.confirm();
    toast.push({ kind: "info", title: `已添加 ${queue.length} 款本地游戏`, body: "可在游戏库 → 来源 → 本地 中找到" });
    nav.go("library");
  };

  useActions((a) => {
    if (a === "quick") return false;
    const n = step === "method" ? 2 : step === "scan" ? cands.length + 1 : step === "browse" ? entries.length : queue.length + 1;
    if (a === "up" || (step === "method" && a === "left")) i > 0 ? (sfx.tick("up"), setI(i - 1)) : sfx.edge();
    if (a === "down" || (step === "method" && a === "right")) i < n - 1 ? (sfx.tick("down"), setI(i + 1)) : sfx.edge();
    if (a === "back") {
      sfx.back();
      if (step === "method") return nav.back();
      if (step === "browse" && path) return (setPath(path.includes("\\") ? path.slice(0, path.lastIndexOf("\\")) : ""), setI(0));
      setStep("method");
      setI(0);
      return;
    }
    if (step === "match" && i < queue.length) {
      const c = queue[i];
      const opts = [c.id, ...LOCAL_CANDIDATES.filter((x) => x.id !== c.id).map((x) => x.id)].slice(0, 3);
      if (a === "left" || a === "right") {
        const cur = opts.indexOf(art[c.id] ?? c.id);
        const nx = (cur + (a === "left" ? opts.length - 1 : 1)) % opts.length;
        sfx.move(a);
        setArt({ ...art, [c.id]: opts[nx] });
      }
      if (a === "triangle") (sfx.open(), setKb(c.id));
    }
    if (a !== "confirm") return;
    if (step === "method") return (sfx.open(), setStep(i === 0 ? "scan" : "browse"), setI(0), setPath(""));
    if (step === "scan") {
      if (i < cands.length) {
        const id = cands[i].id;
        const next = new Set(picked);
        next.has(id) ? next.delete(id) : next.add(id);
        sfx.toggle(!picked.has(id));
        return setPicked(next);
      }
      if (!picked.size) return sfx.edge();
      sfx.open();
      setQueue(cands.filter((c) => picked.has(c.id)));
      setStep("match");
      return setI(0);
    }
    if (step === "browse") {
      const e = entries[i];
      if (!e) return;
      if (e.endsWith(".exe")) {
        const full = `${path}\\${e}`;
        const c = LOCAL_CANDIDATES.find((x) => x.path.endsWith(full.replace(/^.*?\\/, ""))) ?? LOCAL_CANDIDATES.find((x) => full.includes(x.name));
        if (!c) return (sfx.edge(), toast.push({ kind: "info", title: "这不是游戏主程序", body: "请选择游戏的启动文件" }));
        sfx.open();
        setQueue([c]);
        setStep("match");
        return setI(0);
      }
      sfx.open();
      setPath(path ? `${path}\\${e}` : e);
      return setI(0);
    }
    if (step === "match" && i === queue.length) finish();
  }, kb === null);

  const card = (k: number, icon: React.ReactNode, title: string, body: string) => (
    <div key={k} onClick={() => (setI(k), setStep(k === 0 ? "scan" : "browse"))} className={`relative h-[300px] w-[520px] cursor-pointer rounded-[24px] p-9 ${i === k ? "pop" : ""}`} style={{ background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)", ["--r" as string]: "24px" }}>
      {icon}
      <div className="mt-8 text-[28px] font-semibold">{title}</div>
      <div className="mt-2 text-[18px] leading-relaxed text-white/60">{body}</div>
      {i === k && <span className="focus-ring" style={{ inset: -7 }} />}
    </div>
  );

  return (
    <div className="absolute inset-0" style={{ background: "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)" }}>
      <div className="absolute left-[96px] top-[56px]">
        <div className="text-[18px] text-white/50">游戏库</div>
        <div className="text-[38px] font-light">添加本地游戏</div>
      </div>
      <AnimatePresence mode="wait">
        <motion.div key={step} initial={{ opacity: 0, x: 30 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -20 }} transition={{ duration: 0.25 }} className="absolute bottom-[110px] left-[96px] right-[96px] top-[190px]">
          {step === "method" && (
            <div className="flex gap-8">
              {card(0, <FolderSearch size={56} strokeWidth={1.4} />, "扫描文件夹", "自动查找常用目录和指定磁盘里的游戏主程序，并匹配封面、背景与名称。")}
              {card(1, <FileCode2 size={56} strokeWidth={1.4} />, "手动选择", "用手柄浏览磁盘，选择游戏的 .exe 启动文件。适合绿色版和独立安装的游戏。")}
            </div>
          )}
          {step === "scan" && (
            <div className="grid grid-cols-[1fr_420px] gap-10">
              <div className="space-y-3">
                <div className="mb-2 flex items-center gap-4 text-[18px] text-white/65">
                  {scan < 1 ? <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" /> : <Check size={20} className="text-emerald-300" />}
                  {scan < 1 ? "正在扫描 D:\\Games、E:\\绿色版…" : `找到 ${cands.length} 款可添加的游戏`}
                  <span className="h-[5px] w-[260px] overflow-hidden rounded-full bg-white/12"><span className="block h-full" style={{ width: `${scan * 100}%`, background: "var(--glow)" }} /></span>
                </div>
                {cands.map((c, k) => (
                  <motion.div key={c.id} initial={{ opacity: 0, y: 10 }} animate={{ opacity: scan > (k + 1) / (cands.length + 1) ? 1 : 0, y: 0 }} className="relative flex h-[96px] items-center gap-5 rounded-[18px] px-5" style={{ background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.05)" }}>
                    <span className="flex h-[30px] w-[30px] flex-none items-center justify-center rounded-[8px] border-2" style={{ borderColor: picked.has(c.id) ? "var(--glow)" : "rgba(255,255,255,.3)", background: picked.has(c.id) ? "var(--glow)" : "transparent" }}>{picked.has(c.id) && <Check size={18} className="text-black" />}</span>
                    <SmartImg srcs={[`${CDN}/${c.id}/library_600x900.jpg`]} className="h-[70px] w-[50px] rounded-[6px] object-cover" />
                    <div className="min-w-0 flex-1">
                      <div className="text-[20px]">{c.name}</div>
                      <div className="truncate font-mono text-[14px] text-white/45">{c.path}</div>
                    </div>
                    <span className="text-[15px]" style={{ color: c.match > 0.8 ? "#7ee787" : "#ffd866" }}>匹配度 {Math.round(c.match * 100)}%</span>
                    {i === k && <span className="focus-ring" style={{ inset: -5 }} />}
                  </motion.div>
                ))}
                <button className="relative mt-4 h-[60px] rounded-full px-10 text-[20px] font-semibold" style={{ background: i === cands.length ? "#fff" : "rgba(255,255,255,.15)", color: i === cands.length ? "#000" : "#fff", ["--r" as string]: "999px" }}>
                  继续 · 已选 {picked.size} 款
                  {i === cands.length && <span className="focus-ring pop" />}
                </button>
              </div>
              <div className="rounded-[22px] bg-white/[.04] p-6 text-[16px] leading-relaxed text-white/60">
                <div className="mb-3 text-[18px] text-white/85">扫描规则</div>
                <p>只识别游戏主程序；崩溃处理器、安装器与卸载程序会被排除。</p>
                <p className="mt-3">匹配度低于 80% 的结果默认不勾选，可在下一步更换素材和名称。</p>
                <p className="mt-3">已在 Steam、Epic、Xbox 库中的游戏不会重复添加。</p>
              </div>
            </div>
          )}
          {step === "browse" && (
            <div>
              <div className="mb-5 flex items-center gap-2 font-mono text-[18px] text-white/70">
                <HardDrive size={18} /> {path || "此电脑"}
              </div>
              <div className="space-y-2">
                {entries.map((e, k) => (
                  <div key={e} className="relative flex h-[68px] items-center gap-4 rounded-[14px] px-5 text-[19px]" style={{ background: i === k ? "rgba(255,255,255,.13)" : "rgba(255,255,255,.04)" }}>
                    {e.endsWith(".exe") ? <FileCode2 size={22} className="text-[color:var(--glow)]" /> : e.endsWith(":") ? <HardDrive size={22} /> : <Folder size={22} className="text-white/60" />}
                    <span className="flex-1">{e}</span>
                    {!e.endsWith(".exe") && <ChevronRight size={20} className="text-white/40" />}
                    {i === k && <span className="focus-ring" style={{ inset: -4 }} />}
                  </div>
                ))}
              </div>
            </div>
          )}
          {step === "match" && (
            <div className="space-y-4">
              <div className="text-[18px] text-white/60">确认素材与名称 · ← → 更换封面 · △ 重命名</div>
              {queue.map((c, k) => {
                const opts = [c.id, ...LOCAL_CANDIDATES.filter((x) => x.id !== c.id).map((x) => x.id)].slice(0, 3);
                const chosen = art[c.id] ?? c.id;
                return (
                  <div key={c.id} className="relative flex items-center gap-8 rounded-[20px] px-6 py-5" style={{ background: i === k ? "rgba(255,255,255,.12)" : "rgba(255,255,255,.04)" }}>
                    <div className="flex gap-3">
                      {opts.map((o) => (
                        <div key={o} className="relative">
                          <SmartImg srcs={[`${CDN}/${o}/library_600x900.jpg`]} className="h-[150px] w-[100px] rounded-[8px] object-cover transition-all" style={{ opacity: o === chosen ? 1 : 0.35, outline: o === chosen ? "3px solid #fff" : "none", outlineOffset: 3 }} />
                        </div>
                      ))}
                    </div>
                    <div className="flex-1">
                      <div className="flex items-center gap-3 text-[26px] font-medium">{names[c.id] ?? c.name}<Pencil size={18} className="text-white/40" /></div>
                      <div className="mt-1 font-mono text-[14px] text-white/45">{c.path}</div>
                      <div className="mt-3 text-[15px] text-white/55">{chosen === c.id ? "使用匹配到的商店素材" : "已改用其他素材"} · 背景与 Logo 一并更换</div>
                    </div>
                    {i === k && <span className="focus-ring" style={{ inset: -5 }} />}
                  </div>
                );
              })}
              <button className="relative h-[60px] rounded-full px-10 text-[20px] font-semibold" style={{ background: i === queue.length ? "#fff" : "rgba(255,255,255,.15)", color: i === queue.length ? "#000" : "#fff", ["--r" as string]: "999px" }}>
                添加到游戏库
                {i === queue.length && <span className="focus-ring pop" />}
              </button>
            </div>
          )}
        </motion.div>
      </AnimatePresence>
      <HintBar items={[{ g: "dpad", label: "选择" }, { g: "cross", label: "确认" }, { g: "circle", label: "上一步" }]} />
      <AnimatePresence>
        {kb !== null && (
          <Keyboard title="游戏名称" value={names[kb] ?? queue.find((c) => c.id === kb)?.name ?? ""} onChange={(v) => setNames({ ...names, [kb]: v })} zh onDone={() => setKb(null)} onClose={() => setKb(null)} />
        )}
      </AnimatePresence>
    </div>
  );
}
