import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Check, Gamepad2, Monitor, Volume2, Wifi, Layers, FolderSearch, User, Palette, Sparkles, Globe } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import { OptionValue, stepOption, type OptionSpec } from "../components/Options";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { AUDIO_OUT, PRESETS, useSettings, type Settings } from "../lib/settings";
import { system } from "../lib/system";
import type { Nav } from "../App";

const STEPS = [
  { id: "welcome", name: "欢迎", icon: Globe },
  { id: "pad", name: "手柄", icon: Gamepad2 },
  { id: "display", name: "显示", icon: Monitor },
  { id: "audio", name: "音频", icon: Volume2 },
  { id: "network", name: "网络", icon: Wifi },
  { id: "platforms", name: "游戏平台", icon: Layers },
  { id: "scan", name: "扫描游戏", icon: FolderSearch },
  { id: "user", name: "创建用户", icon: User },
  { id: "theme", name: "主题", icon: Palette },
  { id: "done", name: "完成", icon: Sparkles },
] as const;

type Row = { k: keyof Settings | "lang" | "steam" | "epic" | "xbox"; label: string; spec: OptionSpec };
const ROWS: Partial<Record<(typeof STEPS)[number]["id"], Row[]>> = {
  welcome: [{ k: "lang", label: "语言", spec: { type: "choice", options: [{ v: "zh", label: "简体中文" }, { v: "en", label: "English" }] } }],
  display: [
    { k: "displayRes", label: "分辨率", spec: { type: "choice", options: [{ v: "native", label: "3840×2160" }, { v: "1440", label: "2560×1440" }, { v: "1080", label: "1920×1080" }] } },
    { k: "refresh", label: "刷新率", spec: { type: "choice", options: [{ v: 120, label: "120 Hz" }, { v: 60, label: "60 Hz" }] } },
    { k: "hdr", label: "HDR", spec: { type: "toggle" } },
    { k: "vrr", label: "可变刷新率 (VRR)", spec: { type: "toggle" } },
    { k: "safeArea", label: "显示区域", spec: { type: "slider", min: 90, max: 100, step: 1, unit: "%" } },
  ],
  audio: [
    { k: "audioOut", label: "输出设备", spec: { type: "choice", options: Object.entries(AUDIO_OUT).map(([v, label]) => ({ v, label: label.split(" · ")[0] })) } },
    { k: "volume", label: "音量", spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" } },
  ],
  platforms: [
    { k: "steam", label: "Steam · 已登录", spec: { type: "toggle" } },
    { k: "epic", label: "Epic Games · 已安装启动器", spec: { type: "toggle" } },
    { k: "xbox", label: "Xbox 应用 · 已安装", spec: { type: "toggle" } },
  ],
  theme: [{ k: "preset", label: "配色", spec: { type: "choice", options: Object.entries(PRESETS).map(([v, p]) => ({ v, label: p.name })) } }],
};

/** First-run wizard: everything needed so the user never has to visit the Windows desktop. */
export function Setup({ nav }: { nav: Nav }) {
  const { s, set } = useSettings();
  const [step, setStep] = useState(0);
  const [r, setR] = useState(0);
  const [dir, setDir] = useState(1);
  const [local, setLocal] = useState<Record<string, unknown>>({ lang: "zh", steam: true, epic: true, xbox: true });
  const [padOk, setPadOk] = useState(false);
  const [scan, setScan] = useState(0);
  const [name, setName] = useState("玩家一号");
  const [kb, setKb] = useState(false);
  const id = STEPS[step].id;
  const rows = ROWS[id] ?? [];
  const total = rows.length + 1; // + primary button

  useEffect(() => {
    setR(0);
    if (id === "pad") {
      setPadOk(false);
      const t = setTimeout(() => (setPadOk(true), sfx.toggle(true)), 1400);
      return () => clearTimeout(t);
    }
    if (id === "scan") {
      setScan(0);
      const t = setInterval(() => setScan((x) => Math.min(1, x + 0.04)), 80);
      return () => clearInterval(t);
    }
  }, [id]);

  const val = (row: Row) => (row.k in local ? local[row.k] : s[row.k as keyof Settings]);
  const setVal = (row: Row, v: unknown) => (row.k in local ? setLocal({ ...local, [row.k]: v }) : set(row.k as keyof Settings, v as never));
  const next = () => {
    if (id === "done") {
      sfx.boot();
      system.finishSetup();
      return nav.go("users");
    }
    if (id === "user") system.get().users[0].name = name || "玩家一号";
    sfx.open();
    setStep(step + 1);
  };

  useActions((a) => {
    if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
    if (a === "down") r < total - 1 ? (sfx.move("down"), setR(r + 1)) : sfx.edge();
    const row = rows[r];
    if ((a === "left" || a === "right") && row) {
      const d = a === "left" ? -1 : 1;
      setDir(d);
      const v = stepOption(row.spec, val(row), d);
      if (v !== undefined) setVal(row, v);
    }
    if (a === "confirm") {
      if (row) {
        const v = stepOption(row.spec, val(row), 1);
        if (v !== undefined) setVal(row, v);
      } else next();
    }
    if (a === "triangle" && id === "user") (sfx.open(), setKb(true));
    if (a === "square" && id === "audio") sfx.confirm();
    if (a === "back") step > 0 ? (sfx.back(), setStep(step - 1)) : sfx.edge();
  }, !kb);

  const Icon = STEPS[step].icon;
  return (
    <div className="absolute inset-0 overflow-hidden" style={{ background: "radial-gradient(90% 80% at 75% 10%, color-mix(in srgb, var(--glow) 18%, #0b1222), #04060c 70%)" }}>
      <div className="absolute inset-x-0 top-0 h-[4px] bg-white/10">
        <motion.div className="h-full" style={{ background: "var(--glow)" }} animate={{ width: `${((step + 1) / STEPS.length) * 100}%` }} transition={{ duration: 0.4 }} />
      </div>
      {/* Step rail */}
      <div className="absolute left-[96px] top-[110px] w-[340px]">
        <div className="mb-8 text-[18px] tracking-[0.3em] text-white/45">首次设置</div>
        {STEPS.map((st, k) => (
          <div key={st.id} className="relative mb-1 flex items-center gap-4 rounded-[12px] px-4 py-3 text-[19px]" style={{ color: k === step ? "#fff" : k < step ? "rgba(255,255,255,.7)" : "rgba(255,255,255,.35)" }}>
            {k === step && <motion.span layoutId="setup-step" className="absolute inset-0 rounded-[12px] bg-white/10" />}
            <span className="relative flex h-[28px] w-[28px] items-center justify-center rounded-full border" style={{ borderColor: k <= step ? "var(--glow)" : "rgba(255,255,255,.25)", background: k < step ? "var(--glow)" : "transparent", color: k < step ? "#000" : undefined }}>
              {k < step ? <Check size={16} /> : <span className="text-[13px]">{k + 1}</span>}
            </span>
            <span className="relative">{st.name}</span>
          </div>
        ))}
      </div>

      <AnimatePresence mode="wait">
        <motion.div key={id} initial={{ opacity: 0, x: 40 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -30 }} transition={{ duration: 0.3, ease: [0.2, 0.7, 0.2, 1] }} className="absolute bottom-[130px] left-[540px] right-[96px] top-[110px]">
          <div className="flex items-center gap-4 text-[18px] text-white/55"><Icon size={24} /> 第 {step + 1} 步，共 {STEPS.length} 步</div>
          <div className="mt-3 text-[50px] font-semibold leading-tight">
            {{ welcome: "欢迎使用 Modular Shell", pad: "连接手柄", display: "显示设置", audio: "声音输出", network: "网络", platforms: "连接游戏平台", scan: "查找你的游戏", user: "创建你的用户", theme: "选择主题", done: "一切就绪" }[id]}
          </div>
          <div className="mt-3 max-w-[900px] text-[20px] leading-relaxed text-white/60">
            {{
              welcome: "这台电脑将作为游戏主机使用：开机直接进入，用手柄完成游戏、设置与关机。",
              pad: "按下手柄上的任意按钮。蓝牙配对请长按手柄上的配对键。",
              display: "已检测到电视的最佳模式。用“显示区域”让四个角的标记刚好贴住屏幕边缘。",
              audio: "选择声音从哪里播放。按 □ 播放测试音。",
              network: "用于下载、更新和同步成就。Wi-Fi 密码设置会打开系统界面。",
              platforms: "选择要纳入游戏库的平台。Epic 和 Xbox 游戏启动时会短暂显示启动器过渡画面。",
              scan: "正在扫描平台库和常用游戏目录。之后也可以在游戏库中手动添加本地游戏。",
              user: "名称和头像用于奖杯展示和多人存档区分。按 △ 修改名称。",
              theme: "随时可以在设置中更换。",
              done: "以后开机会直接进入用户选择与主页。按主页键可随时打开控制中心。",
            }[id]}
          </div>

          <div className="mt-10 grid grid-cols-[1fr_520px] gap-10">
            <div>
              {rows.map((row, k) => {
                const f = r === k;
                return (
                  <div key={String(row.k)} className="relative flex items-center justify-between rounded-[14px] px-6 py-4">
                    {f && <motion.span layoutId="setup-row" className="absolute inset-0 rounded-[14px] bg-white/[.12]" transition={{ type: "spring", stiffness: 520, damping: 40 }} />}
                    {f && <span className="focus-ring" style={{ inset: -2, borderRadius: 14 }} />}
                    <span className="relative text-[21px]">{row.label}</span>
                    <span className="relative"><OptionValue spec={row.spec} value={val(row)} dir={dir} focused={f} /></span>
                  </div>
                );
              })}
              {id === "user" && (
                <div className="flex items-center gap-6 rounded-[18px] bg-white/[.05] p-6">
                  <div className="flex h-[110px] w-[110px] items-center justify-center rounded-full text-[44px] font-semibold" style={{ background: "linear-gradient(135deg,#5b8def,#9b6bff)" }}>{(name || "玩")[0]}</div>
                  <div>
                    <div className="text-[30px]">{name || "未命名"}</div>
                    <div className="mt-1 text-[16px] text-white/50">△ 用屏幕键盘修改名称</div>
                  </div>
                </div>
              )}
              <button onClick={next} className="relative mt-6 h-[64px] rounded-full px-12 text-[22px] font-semibold" style={{ background: r === total - 1 ? "#fff" : "rgba(255,255,255,.16)", color: r === total - 1 ? "#0b0d12" : "#fff", ["--r" as string]: "999px" }}>
                {id === "done" ? "进入主页" : id === "pad" && !padOk ? "等待手柄…" : "继续"}
                {r === total - 1 && <span className="focus-ring pop" />}
              </button>
            </div>
            <div className="relative h-[400px] overflow-hidden rounded-[24px] border border-white/10 bg-black/30">
              <StepVisual id={id} s={s} padOk={padOk} scan={scan} local={local} />
            </div>
          </div>
        </motion.div>
      </AnimatePresence>
      <HintBar items={[{ g: "dpad", label: "调整" }, { g: "cross", label: "确认" }, { g: "circle", label: "上一步" }]} />
      <AnimatePresence>{kb && <Keyboard title="用户名称" value={name} onChange={setName} zh onDone={() => setKb(false)} onClose={() => setKb(false)} />}</AnimatePresence>
    </div>
  );
}

function StepVisual({ id, s, padOk, scan, local }: { id: string; s: Settings; padOk: boolean; scan: number; local: Record<string, unknown> }) {
  if (id === "pad")
    return (
      <div className="flex h-full flex-col items-center justify-center gap-6">
        <motion.div animate={{ scale: padOk ? 1 : [1, 1.04, 1] }} transition={{ repeat: padOk ? 0 : Infinity, duration: 1.4 }}>
          <Gamepad2 size={150} strokeWidth={1} style={{ color: padOk ? "var(--glow)" : "rgba(255,255,255,.6)" }} />
        </motion.div>
        <div className="text-[20px]">{padOk ? "DualSense 已连接 · 蓝牙 · 电量 80%" : "正在等待手柄…"}</div>
      </div>
    );
  if (id === "display") {
    const inset = (100 - s.safeArea) * 2.2;
    return (
      <div className="relative h-full" style={{ background: s.hdr ? "linear-gradient(135deg,#1a2a5a,#5a1a4a 50%,#c8702a)" : "linear-gradient(135deg,#1d2638,#3a2c3a 50%,#6a5040)" }}>
        {[["left", "top"], ["right", "top"], ["left", "bottom"], ["right", "bottom"]].map(([x, y]) => (
          <span key={x + y} className="absolute h-[36px] w-[36px] border-white" style={{ [x]: inset + 14, [y]: inset + 14, borderLeftWidth: x === "left" ? 4 : 0, borderRightWidth: x === "right" ? 4 : 0, borderTopWidth: y === "top" ? 4 : 0, borderBottomWidth: y === "bottom" ? 4 : 0, transition: "all 140ms" }} />
        ))}
        <div className="absolute inset-0 flex flex-col items-center justify-center text-center">
          <div className="text-[22px] font-medium">LG OLED · HDMI 2.1</div>
          <div className="mt-2 text-[17px] text-white/70">{{ native: "3840×2160", "1440": "2560×1440", "1080": "1920×1080" }[s.displayRes]} · {s.refresh} Hz · {s.hdr ? "HDR" : "SDR"} · {s.vrr ? "VRR" : "固定刷新"}</div>
        </div>
      </div>
    );
  }
  if (id === "audio")
    return (
      <div className="flex h-full flex-col items-center justify-center gap-6">
        <div className="flex h-[120px] items-center gap-[6px]">
          {Array.from({ length: 24 }, (_, i) => <motion.span key={i} className="w-[6px] rounded-full" style={{ background: "var(--glow)" }} animate={{ height: [8, 20 + Math.abs(Math.sin(i)) * 90 * (s.volume / 100), 8] }} transition={{ duration: 1.2, repeat: Infinity, delay: i * 0.05 }} />)}
        </div>
        <div className="text-[19px]">{AUDIO_OUT[s.audioOut]}</div>
      </div>
    );
  if (id === "network")
    return (
      <div className="flex h-full flex-col justify-center gap-4 p-10 text-[19px]">
        <div className="flex items-center gap-4"><Wifi size={30} className="text-emerald-300" /> 有线网络 · 已连接</div>
        <div className="text-white/60">下载 940 Mbps · 延迟 12 ms</div>
        <div className="mt-4 rounded-[14px] bg-white/[.06] p-4 text-[16px] text-white/60">Wi-Fi 与代理设置将打开系统界面，完成后自动返回。</div>
      </div>
    );
  if (id === "platforms")
    return (
      <div className="flex h-full flex-col justify-center gap-4 p-10">
        {(["steam", "epic", "xbox"] as const).map((k) => (
          <div key={k} className="flex items-center justify-between rounded-[14px] bg-white/[.06] px-6 py-4 text-[19px]" style={{ opacity: local[k] ? 1 : 0.4 }}>
            <span>{{ steam: "Steam", epic: "Epic Games", xbox: "Xbox" }[k]}</span>
            <span className="text-white/55">{{ steam: "16 款", epic: "2 款", xbox: "1 款" }[k]}</span>
          </div>
        ))}
      </div>
    );
  if (id === "scan")
    return (
      <div className="flex h-full flex-col justify-center gap-4 p-10 text-[17px]">
        {["Steam 库 · C:\\Program Files (x86)\\Steam", "Epic 库 · D:\\Epic Games", "D:\\Games", "E:\\绿色版"].map((p, i) => (
          <div key={p} className="flex items-center gap-3" style={{ opacity: scan > i * 0.25 ? 1 : 0.35 }}>
            {scan > (i + 1) * 0.25 - 0.01 ? <Check size={18} className="text-emerald-300" /> : <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />}
            <span className="truncate">{p}</span>
          </div>
        ))}
        <div className="mt-4 h-[6px] overflow-hidden rounded-full bg-white/12"><div className="h-full rounded-full" style={{ width: `${scan * 100}%`, background: "var(--glow)" }} /></div>
        <div className="text-white/65">{scan >= 1 ? "找到 16 款平台游戏、4 款本地游戏" : "扫描中…"}</div>
      </div>
    );
  if (id === "theme") {
    const p = PRESETS[s.preset];
    return (
      <div className="flex h-full items-center justify-center" style={{ background: `linear-gradient(150deg, ${p.surface}, #000)` }}>
        <div className="flex gap-3">
          {[0, 1, 2, 3].map((i) => <span key={i} className="rounded-[14px]" style={{ width: i === 0 ? 110 : 76, height: i === 0 ? 110 : 76, background: i === 0 ? p.accent : "rgba(255,255,255,.12)", boxShadow: i === 0 ? `0 0 30px ${p.glow}` : "none" }} />)}
        </div>
      </div>
    );
  }
  return (
    <div className="flex h-full flex-col items-center justify-center gap-5">
      <motion.div animate={{ rotate: [0, 8, -8, 0] }} transition={{ duration: 3, repeat: Infinity }}><Sparkles size={110} strokeWidth={1} style={{ color: "var(--glow)" }} /></motion.div>
      <div className="text-[20px] text-white/70">{id === "welcome" ? "PC · 主机模式" : id === "user" ? "多人共用，各自独立" : "开机即进入"}</div>
    </div>
  );
}
