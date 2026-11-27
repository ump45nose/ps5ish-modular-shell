import { useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { HintBar } from "../components/Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { DEFAULTS, MOTION, PRESETS, useSettings, type Settings as S } from "../lib/settings";
import type { Nav } from "../App";

type Row =
  | { k: keyof S; label: string; desc: string; type: "toggle" }
  | { k: keyof S; label: string; desc: string; type: "choice"; options: { v: S[keyof S]; label: string }[] }
  | { k: keyof S; label: string; desc: string; type: "slider"; min: number; max: number; step: number; unit?: string }
  | { k: "reset" | "boot"; label: string; desc: string; type: "action" };

const CATS: { name: string; rows: Row[] }[] = [
  {
    name: "主题预设",
    rows: [
      { k: "preset", label: "配色与氛围", desc: "共用 layout.ps5ish 布局；切换不改变内容库与进度", type: "choice", options: Object.entries(PRESETS).map(([v, p]) => ({ v: v as S["preset"], label: p.name })) },
    ],
  },
  {
    name: "动效与焦点",
    rows: [
      { k: "motion", label: "动效包", desc: "柔和 260ms / 轻快 140ms；减少动效使用静态回退", type: "choice", options: Object.entries(MOTION).map(([v, m]) => ({ v: v as S["motion"], label: m.name })) },
      { k: "focusSweep", label: "焦点光带", desc: "停留 4.8 秒后 1.2 秒自左向右扫过，7 秒一周期", type: "toggle" },
      { k: "particles", label: "启屏光尘粒子", desc: "自选启屏视频时不叠加粒子", type: "toggle" },
    ],
  },
  {
    name: "沉浸预览",
    rows: [
      { k: "trailerAutoplay", label: "自动播放预告", desc: "背景立即显示 → 200ms 主题曲 → 稳定停留后预告", type: "toggle" },
      { k: "trailerDelay", label: "预告等待", desc: "首帧确认后才淡入，慢速片源不会黑屏", type: "slider", min: 1, max: 6, step: 0.5, unit: " 秒" },
      { k: "immersiveUi", label: "沉浸模式", desc: "预告播放 5 秒无操作后界面退场，任意键恢复", type: "toggle" },
      { k: "trailerAudio", label: "预告原声接管", desc: "预告结束自动恢复当前主题曲", type: "toggle" },
    ],
  },
  {
    name: "声音",
    rows: [
      { k: "sound", label: "界面音效与主题曲", desc: "原创合成短音：移动 85 / 确认 170 / 返回 140 ms", type: "toggle" },
      { k: "volume", label: "音量", desc: "滑块视觉值 140ms 缓动，业务值立即保存到草稿", type: "slider", min: 0, max: 100, step: 10, unit: "%" },
    ],
  },
  {
    name: "首页与奖杯",
    rows: [
      { k: "homeCount", label: "首页数量", desc: "独立于游戏库，退出设置后应用", type: "choice", options: [5, 9, 12, 16].map((v) => ({ v, label: `${v} 款` })) },
      { k: "homeSort", label: "首页排序", desc: "", type: "choice", options: [{ v: "recent", label: "最近游玩" }, { v: "name", label: "名称" }] },
      { k: "trophySummary", label: "首页奖杯摘要", desc: "左奖杯 · 中完成度 · 右已获得，底部细进度线", type: "toggle" },
      { k: "trophyLayout", label: "奖杯页布局", desc: "两种布局独立实现，默认纵向", type: "choice", options: [{ v: "vertical", label: "纵向列表" }, { v: "horizontal", label: "横向卡片" }] },
    ],
  },
  {
    name: "游戏库",
    rows: [
      { k: "libCols", label: "列数", desc: "默认六列紧密封面", type: "slider", min: 5, max: 8, step: 1, unit: " 列" },
      { k: "coverAspect", label: "封面比例", desc: "Steam 竖版封面在方形模式下居上裁切", type: "choice", options: [{ v: "square", label: "方形" }, { v: "portrait", label: "竖版 2:3" }] },
      { k: "libTitles", label: "显示标题", desc: "默认仅焦点项显示标题", type: "toggle" },
    ],
  },
  {
    name: "原型",
    rows: [
      { k: "specs", label: "规格标注", desc: "在界面上显示尺寸与动效时长，供 WPF 实现对照", type: "toggle" },
      { k: "boot", label: "重播启屏", desc: "", type: "action" },
      { k: "reset", label: "恢复默认设置", desc: "", type: "action" },
    ],
  },
];

export function Settings({ nav }: { nav: Nav }) {
  const { s, set } = useSettings();
  const [cat, setCat] = useState(0);
  const [pane, setPane] = useState<"cats" | "rows">("cats");
  const [r, setR] = useState(0);
  const rows = CATS[cat].rows;
  const row = rows[r];

  const change = (row: Row, d: number) => {
    if (row.type === "toggle") set(row.k, !s[row.k] as never);
    if (row.type === "choice") {
      const i = row.options.findIndex((o) => o.v === s[row.k]);
      set(row.k, row.options[(i + d + row.options.length) % row.options.length].v as never);
    }
    if (row.type === "slider") {
      const v = Math.max(row.min, Math.min(row.max, (s[row.k] as number) + d * row.step));
      set(row.k, v as never);
    }
    sfx.move();
  };
  const activate = (row: Row) => {
    if (row.type === "action") {
      sfx.confirm();
      if (row.k === "reset") Object.entries(DEFAULTS).forEach(([k, v]) => set(k as keyof S, v as never));
      if (row.k === "boot") nav.go("boot");
    } else if (row.type === "toggle") change(row, 1);
    else change(row, 1);
  };

  useActions((a) => {
    if (a === "quick") return false;
    if (pane === "cats") {
      if (a === "up") setCat((c) => (sfx.move(), Math.max(0, c - 1)));
      if (a === "down") setCat((c) => (sfx.move(), Math.min(CATS.length - 1, c + 1)));
      if (a === "right" || a === "confirm") (sfx.confirm(), setPane("rows"), setR(0));
      if (a === "back") (sfx.back(), nav.back());
      return;
    }
    if (a === "up") setR((i) => (sfx.move(), Math.max(0, i - 1)));
    if (a === "down") setR((i) => (sfx.move(), Math.min(rows.length - 1, i + 1)));
    if (a === "left") row.type === "toggle" || row.type === "action" ? (sfx.back(), setPane("cats")) : change(row, -1);
    if (a === "right" && row.type !== "action") change(row, 1);
    if (a === "confirm") activate(row);
    if (a === "back") (sfx.back(), setPane("cats"));
  });

  const value = (row: Row) => {
    if (row.type === "action") return null;
    if (row.type === "toggle")
      return (
        <span className="relative h-[34px] w-[62px] rounded-full transition-colors" style={{ background: s[row.k] ? "var(--accent)" : "rgba(255,255,255,.2)" }}>
          <span className="absolute top-[3px] h-[28px] w-[28px] rounded-full bg-white shadow transition-all" style={{ left: s[row.k] ? 31 : 3, background: s[row.k] ? "#0b0d12" : "#fff" }} />
        </span>
      );
    if (row.type === "choice")
      return (
        <span className="flex items-center gap-3 text-[20px]">
          <ChevronLeft size={20} className="text-white/45" />
          <span className="min-w-[120px] text-center">{row.options.find((o) => o.v === s[row.k])?.label}</span>
          <ChevronRight size={20} className="text-white/45" />
        </span>
      );
    const v = s[row.k] as number;
    return (
      <span className="flex items-center gap-5">
        <span className="relative h-[6px] w-[260px] rounded-full bg-white/15">
          <span className="absolute inset-y-0 left-0 rounded-full" style={{ width: `${((v - row.min) / (row.max - row.min)) * 100}%`, background: "var(--accent)", transition: "width 140ms ease" }} />
        </span>
        <span className="tabular w-[80px] text-right text-[20px]">{v}{row.unit}</span>
      </span>
    );
  };

  return (
    <div className="absolute inset-0">
      <Backdrop images={[]} vignette="none" tint="radial-gradient(100% 80% at 80% 0%, color-mix(in srgb, var(--glow) 18%, #0b0f19), var(--surface) 65%)" />
      <div className="absolute left-[96px] top-[60px] text-[34px] font-light">设置</div>
      <div className="absolute left-[96px] top-[150px] w-[440px]">
        {CATS.map((c, i) => (
          <div key={c.name} onClick={() => (setCat(i), setPane("rows"), setR(0))} className="relative mb-2 cursor-pointer rounded-[14px] px-6 py-4 text-[22px]" style={{ background: i === cat ? (pane === "cats" ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.07)") : undefined, color: i === cat ? "#fff" : "rgba(255,255,255,.6)", ["--r" as string]: "14px" }}>
            {c.name}
            {pane === "cats" && i === cat && <span className="focus-ring" style={{ inset: -3, borderRadius: 17 }} />}
          </div>
        ))}
      </div>
      <div className="absolute bottom-[120px] left-[620px] right-[96px] top-[150px] rounded-[24px] border border-white/8 p-4" style={{ background: "rgba(255,255,255,.035)" }}>
        {cat === 0 && (
          <div className="mb-4 grid grid-cols-3 gap-5 p-4">
            {Object.entries(PRESETS).map(([k, p]) => (
              <div key={k} onClick={() => set("preset", k as S["preset"])} className="relative cursor-pointer overflow-hidden rounded-[18px] p-5" style={{ background: `linear-gradient(150deg, ${p.surface}, #000)`, outline: s.preset === k ? `3px solid ${p.accent}` : "1px solid rgba(255,255,255,.12)", outlineOffset: s.preset === k ? 4 : 0 }}>
                <div className="flex gap-2">
                  {[p.surface, p.accent, p.glow].map((c) => <span key={c} className="h-7 w-7 rounded-full border border-white/20" style={{ background: c }} />)}
                </div>
                <div className="mt-8 flex gap-2">
                  {[0, 1, 2, 3].map((i) => <span key={i} className="h-[54px] w-[54px] rounded-[10px]" style={{ background: i === 0 ? p.accent : "rgba(255,255,255,.12)", transform: i === 0 ? "scale(1.12)" : "none", transformOrigin: "left top" }} />)}
                </div>
                <div className="mt-6 text-[20px] font-medium">{p.name}</div>
                <div className="text-[15px] text-white/55">{p.note}</div>
              </div>
            ))}
          </div>
        )}
        {rows.map((rw, i) => {
          const f = pane === "rows" && i === r;
          return (
            <div key={String(rw.k)} onClick={() => (setPane("rows"), setR(i), activate(rw))} className="relative flex cursor-pointer items-center justify-between rounded-[14px] px-7 py-5" style={{ background: f ? "rgba(255,255,255,.12)" : undefined, ["--r" as string]: "3px" }}>
              <div>
                <div className="text-[22px]">{rw.label}</div>
                {rw.desc && <div className="mt-1 text-[16px] text-white/50">{rw.desc}</div>}
              </div>
              {value(rw)}
              {f && <span className="focus-ring" style={{ inset: -2, borderRadius: 14 }} />}
            </div>
          );
        })}
      </div>
      <HintBar items={pane === "cats" ? [{ g: "cross", label: "进入" }, { g: "circle", label: "返回" }] : [{ g: "dpad", label: "调整" }, { g: "cross", label: "切换" }, { g: "circle", label: "分类" }]} />
    </div>
  );
}
