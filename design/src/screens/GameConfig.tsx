import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Backdrop } from "../components/Backdrop";
import { HintBar } from "../components/Glyph";
import { SmartImg } from "../components/SmartImg";
import { Keyboard } from "../components/Keyboard";
import { OptionValue, stepOption, type OptionSpec } from "../components/Options";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Game } from "../data/games";
import type { Nav } from "../App";

type Row = { k: string; label: string; desc?: string; spec: OptionSpec };
const SECTIONS: { name: string; rows: Row[] }[] = [
  {
    name: "显示",
    rows: [
      { k: "res", label: "分辨率", spec: { type: "choice", options: [{ v: "sys", label: "跟随系统" }, { v: "4k", label: "3840×2160" }, { v: "1440", label: "2560×1440" }, { v: "1080", label: "1920×1080" }] } },
      { k: "hdr", label: "HDR", spec: { type: "choice", options: [{ v: "sys", label: "跟随系统" }, { v: "on", label: "开启" }, { v: "off", label: "关闭" }] } },
      { k: "hz", label: "刷新率", spec: { type: "choice", options: [{ v: "sys", label: "跟随系统" }, { v: 120, label: "120 Hz" }, { v: 60, label: "60 Hz" }] } },
      { k: "cap", label: "帧率上限", desc: "限制帧率可降低风扇噪音与功耗", spec: { type: "choice", options: [{ v: 0, label: "不限制" }, { v: 120, label: "120" }, { v: 90, label: "90" }, { v: 60, label: "60" }, { v: 30, label: "30" }] } },
      { k: "vrr", label: "可变刷新率", spec: { type: "choice", options: [{ v: "sys", label: "跟随系统" }, { v: "on", label: "开启" }, { v: "off", label: "关闭" }] } },
    ],
  },
  {
    name: "手柄",
    rows: [
      { k: "layout", label: "按键布局", desc: "键鼠游戏可映射为键盘与鼠标操作", spec: { type: "choice", options: [{ v: "default", label: "默认" }, { v: "kbm", label: "映射到键鼠" }, { v: "custom", label: "自定义" }] } },
      { k: "swap", label: "交换 ✕ / ○", spec: { type: "toggle" } },
      { k: "rumble", label: "振动强度", spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" } },
      { k: "dead", label: "摇杆死区", spec: { type: "slider", min: 0, max: 30, step: 2, unit: "%" } },
    ],
  },
  {
    name: "启动",
    rows: [
      { k: "args", label: "启动参数", desc: "例如 -dx12 -skipintro", spec: { type: "action" } },
      { k: "admin", label: "以管理员身份运行", spec: { type: "toggle" } },
      { k: "pauseDl", label: "启动时暂停下载", spec: { type: "toggle" } },
      { k: "compat", label: "兼容模式", desc: "旧游戏启动失败时尝试", spec: { type: "toggle" } },
    ],
  },
  {
    name: "性能叠加层",
    rows: [{ k: "perf", label: "此游戏默认", spec: { type: "choice", options: [{ v: "global", label: "跟随全局" }, { v: "off", label: "关闭" }, { v: "fps", label: "仅帧率" }, { v: "standard", label: "标准" }, { v: "detail", label: "详细" }] } }],
  },
];

const MAP_DEFAULT: Record<string, string> = { "✕": "确认 / 跳跃", "○": "返回 / 闪避", "□": "轻攻击", "△": "重攻击", L1: "格挡", R1: "技能", 左摇杆: "移动", 右摇杆: "镜头" };
const MAP_KBM: Record<string, string> = { "✕": "鼠标左键", "○": "Esc", "□": "鼠标右键", "△": "空格", L1: "Q", R1: "E", 左摇杆: "鼠标移动", 右摇杆: "滚轮 / 地图平移" };

/** 按游戏配置: applied automatically every time this game launches. */
export function GameConfig({ game, nav }: { game: Game; nav: Nav }) {
  const [sec, setSec] = useState(0);
  const [zone, setZone] = useState<"secs" | "rows">("rows");
  const [r, setR] = useState(0);
  const [dir, setDir] = useState(1);
  const [kb, setKb] = useState(false);
  const [auto, setAuto] = useState(true);
  const [v, setV] = useState<Record<string, unknown>>({ res: "sys", hdr: "sys", hz: "sys", cap: game.needsKbm ? 60 : 0, vrr: "sys", layout: game.needsKbm ? "kbm" : "default", swap: false, rumble: 80, dead: 8, args: "", admin: false, pauseDl: true, compat: false, perf: "global" });
  const rows = SECTIONS[sec].rows;

  useActions((a) => {
    if (a === "quick") return false;
    if (a === "triangle") return (sfx.toggle(!auto), setAuto(!auto));
    if (zone === "secs") {
      if (a === "up") sec > 0 ? (sfx.move("up"), setSec(sec - 1)) : sfx.edge();
      if (a === "down") sec < SECTIONS.length - 1 ? (sfx.move("down"), setSec(sec + 1)) : sfx.edge();
      if (a === "right" || a === "confirm") (sfx.open(), setZone("rows"), setR(0));
      if (a === "back") (sfx.back(), toast.push({ kind: "info", title: "游戏配置已保存", body: `${game.name} · ${auto ? "启动时自动套用" : "未启用自动套用"}` }), nav.back());
      return;
    }
    if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
    if (a === "down") r < rows.length - 1 ? (sfx.move("down"), setR(r + 1)) : sfx.edge();
    const row = rows[r];
    if (a === "left" && (row.spec.type === "toggle" || row.spec.type === "action")) return (sfx.back(), setZone("secs"));
    if (a === "left" || a === "right" || a === "confirm") {
      if (row.spec.type === "action") return (sfx.open(), setKb(true));
      const d = a === "left" ? -1 : 1;
      setDir(d);
      const nv = stepOption(row.spec, v[row.k], d);
      if (nv !== undefined) setV({ ...v, [row.k]: nv });
    }
    if (a === "back") (sfx.back(), setZone("secs"));
  }, !kb);

  const map = v.layout === "kbm" ? MAP_KBM : MAP_DEFAULT;
  const summary = `${{ sys: "跟随系统", "4k": "3840×2160", "1440": "2560×1440", "1080": "1920×1080" }[v.res as string]} · ${v.hz === "sys" ? "跟随刷新率" : `${v.hz} Hz`} · HDR ${{ sys: "跟随系统", on: "开", off: "关" }[v.hdr as string]} · ${v.cap ? `锁 ${v.cap} 帧` : "不限帧"}`;

  return (
    <div className="absolute inset-0" style={{ ["--glow" as string]: game.accent } as React.CSSProperties}>
      <Backdrop images={game.hero} blur={40} dim={0.6} vignette="none" kenBurns={false} />
      <div className="absolute inset-0" style={{ background: "color-mix(in srgb, var(--surface) 70%, transparent)" }} />
      <div className="absolute left-[96px] right-[96px] top-[56px] flex items-center gap-6">
        <SmartImg srcs={game.cover} className="h-[96px] w-[96px] rounded-[16px] object-cover" style={{ objectPosition: "50% 22%" }} />
        <div className="flex-1">
          <div className="text-[18px] text-white/55">游戏配置</div>
          <div className="text-[34px] font-semibold">{game.name}</div>
        </div>
        <div className="flex items-center gap-4 rounded-full bg-white/[.07] py-2 pl-6 pr-3 text-[18px]">
          启动时自动套用
          <OptionValue spec={{ type: "toggle" }} value={auto} dir={1} focused={false} />
          <span className="text-[14px] text-white/45">△</span>
        </div>
      </div>

      <div className="absolute left-[96px] top-[200px] w-[300px]">
        {SECTIONS.map((x, k) => (
          <div key={x.name} onClick={() => (setSec(k), setZone("rows"), setR(0))} className="relative mb-1.5 cursor-pointer rounded-[14px] px-6 py-4 text-[21px]" style={{ color: k === sec ? "#fff" : "rgba(255,255,255,.58)" }}>
            {k === sec && <motion.span layoutId="gc-sec" className="absolute inset-0 rounded-[14px]" style={{ background: zone === "secs" ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.07)" }} />}
            {zone === "secs" && k === sec && <span className="focus-ring" style={{ inset: -3, borderRadius: 17 }} />}
            <span className="relative">{x.name}</span>
          </div>
        ))}
      </div>

      <div className="absolute bottom-[120px] left-[440px] top-[200px] w-[780px]">
        <AnimatePresence mode="wait">
          <motion.div key={sec} initial="h" animate="s" exit={{ opacity: 0 }} variants={{ s: { transition: { staggerChildren: 0.035 } } }}>
            {rows.map((row, k) => {
              const f = zone === "rows" && k === r;
              return (
                <motion.div key={row.k} variants={{ h: { opacity: 0, x: 24 }, s: { opacity: 1, x: 0 } }} className="relative flex items-center justify-between rounded-[14px] px-7 py-[18px]">
                  {f && <motion.span layoutId="gc-row" className="absolute inset-0 rounded-[14px] bg-white/[.12]" transition={{ type: "spring", stiffness: 520, damping: 40 }} />}
                  {f && <span className="focus-ring" style={{ inset: -2, borderRadius: 14 }} />}
                  <div className="relative">
                    <div className="text-[21px]">{row.label}</div>
                    {row.desc && <div className="mt-1 text-[15px] text-white/50">{row.desc}</div>}
                    {row.k === "args" && <div className="mt-1 font-mono text-[15px] text-white/70">{(v.args as string) || "（无）"}</div>}
                  </div>
                  <span className="relative"><OptionValue spec={row.spec} value={v[row.k]} dir={dir} focused={f} /></span>
                </motion.div>
              );
            })}
          </motion.div>
        </AnimatePresence>
      </div>

      <div className="absolute bottom-[120px] right-[96px] top-[200px] w-[560px] rounded-[24px] border border-white/10 bg-black/30 p-6">
        {sec === 1 ? (
          <>
            <div className="text-[16px] text-white/55">{v.layout === "kbm" ? "映射到键盘与鼠标" : "默认布局"}{game.needsKbm ? " · 此游戏需要键鼠" : ""}</div>
            <ControllerDiagram map={map} swap={!!v.swap} />
          </>
        ) : (
          <div className="flex h-full flex-col">
            <div className="text-[16px] text-white/55">启动时将套用</div>
            <div className="mt-3 text-[24px] leading-snug">{summary}</div>
            <div className="mt-6 space-y-3 text-[17px] text-white/70">
              <div>性能叠加层：{{ global: "跟随全局", off: "关闭", fps: "仅帧率", standard: "标准", detail: "详细" }[v.perf as string]}</div>
              <div>启动参数：<span className="font-mono">{(v.args as string) || "无"}</span></div>
              <div>{v.pauseDl ? "启动时暂停后台下载" : "下载继续进行"}</div>
            </div>
            <div className="mt-auto rounded-[16px] bg-white/[.05] p-4 text-[15px] leading-relaxed text-white/55">退出游戏后恢复系统设置。配置随用户保存，家人的配置互不影响。</div>
          </div>
        )}
      </div>
      <HintBar items={[{ g: "dpad", label: "调整" }, { g: "triangle", label: "自动套用" }, { g: "circle", label: "保存并返回" }]} />
      <AnimatePresence>{kb && <Keyboard title="启动参数" value={v.args as string} onChange={(x) => setV({ ...v, args: x })} placeholder="-dx12 -skipintro" onDone={() => setKb(false)} onClose={() => setKb(false)} />}</AnimatePresence>
    </div>
  );
}

/** Original, simplified controller outline with labelled mappings. */
function ControllerDiagram({ map, swap }: { map: Record<string, string>; swap: boolean }) {
  const m = { ...map };
  if (swap) [m["✕"], m["○"]] = [m["○"], m["✕"]];
  const left: [string, number][] = [["L1", 70], ["左摇杆", 205], ["方向键", 150]];
  const right: [string, number][] = [["R1", 70], ["△", 120], ["○", 160], ["✕", 200], ["□", 240], ["右摇杆", 290]];
  return (
    <div className="relative mt-4 h-[460px]">
      <svg viewBox="0 0 300 200" className="absolute left-1/2 top-[110px] w-[300px] -translate-x-1/2">
        <path d="M60 40 Q150 20 240 40 Q285 50 292 120 Q298 175 262 182 Q238 186 218 150 L196 120 L104 120 L82 150 Q62 186 38 182 Q2 175 8 120 Q15 50 60 40Z" fill="rgba(255,255,255,.07)" stroke="rgba(255,255,255,.6)" strokeWidth="2" />
        <circle cx="105" cy="105" r="17" fill="none" stroke="#fff" strokeWidth="2" />
        <circle cx="195" cy="105" r="17" fill="none" stroke="#fff" strokeWidth="2" />
        <path d="M70 68 h10 v-10 h8 v10 h10 v8 h-10 v10 h-8 v-10 h-10z" fill="rgba(255,255,255,.8)" />
        {[[232, 58], [248, 74], [232, 90], [216, 74]].map(([x, y], i) => <circle key={i} cx={x} cy={y} r="7" fill="none" stroke="#fff" strokeWidth="1.8" />)}
        <rect x="52" y="30" width="34" height="8" rx="4" fill="rgba(255,255,255,.5)" />
        <rect x="214" y="30" width="34" height="8" rx="4" fill="rgba(255,255,255,.5)" />
      </svg>
      {left.map(([k, y]) => (
        <div key={k} className="absolute left-0 w-[150px] text-left" style={{ top: y }}>
          <div className="text-[14px] text-white/45">{k}</div>
          <div className="text-[17px]">{m[k] ?? (k === "方向键" ? "菜单导航" : "")}</div>
        </div>
      ))}
      {right.map(([k, y]) => (
        <div key={k} className="absolute right-0 w-[150px] text-right" style={{ top: y }}>
          <div className="text-[14px] text-white/45">{k}</div>
          <motion.div key={m[k]} initial={{ opacity: 0, x: 8 }} animate={{ opacity: 1, x: 0 }} className="text-[17px]">{m[k]}</motion.div>
        </div>
      ))}
    </div>
  );
}
