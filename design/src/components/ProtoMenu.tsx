import { useState } from "react";
import { Layers, X } from "lucide-react";
import { useSettings } from "../lib/settings";

export type JumpGroup = { name: string; items: { label: string; run: () => void }[] };

/** Artboard switcher and key reference, kept outside the TV canvas. */
export function ProtoMenu({ groups }: { groups: JumpGroup[] }) {
  const { s, set } = useSettings();
  const [open, setOpen] = useState(false);
  return (
    <div className="fixed left-3 top-3 z-[100] text-[13px]" style={{ fontFamily: "Inter, 'Noto Sans SC', sans-serif" }}>
      {!open ? (
        <button onClick={() => setOpen(true)} className="flex items-center gap-2 rounded-full border border-white/15 bg-black/60 px-3.5 py-2 text-white/80 backdrop-blur hover:bg-black/80">
          <Layers size={15} /> 画板 · 键位
        </button>
      ) : (
        <div className="max-h-[calc(100vh-24px)] w-[280px] overflow-y-auto rounded-2xl border border-white/15 bg-[#0d1017]/95 p-3 text-white/85 shadow-2xl backdrop-blur">
          <div className="mb-1 flex items-center justify-between px-1">
            <span className="font-semibold">画板</span>
            <button onClick={() => setOpen(false)} className="rounded p-1 hover:bg-white/10"><X size={15} /></button>
          </div>
          {groups.map((g) => (
            <div key={g.name} className="mt-2">
              <div className="px-2 pb-1 text-[11px] uppercase tracking-wider text-white/40">{g.name}</div>
              {g.items.map((j) => (
                <button key={j.label} onClick={j.run} className="block w-full rounded-lg px-2 py-1.5 text-left hover:bg-white/10">{j.label}</button>
              ))}
            </div>
          ))}
          <div className="my-2 h-px bg-white/10" />
          {([["specs", "规格标注"], ["sound", "声音"], ["trailerAutoplay", "自动预告"]] as const).map(([k, label]) => (
            <label key={k} className="flex cursor-pointer items-center justify-between rounded-lg px-2 py-1.5 hover:bg-white/10">
              {label}
              <input type="checkbox" checked={!!s[k]} onChange={(e) => set(k, e.target.checked)} />
            </label>
          ))}
          <div className="my-2 h-px bg-white/10" />
          <div className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 px-2 text-white/60">
            <span className="text-white/90">方向键 / WASD</span><span>移动</span>
            <span className="text-white/90">Enter / 空格</span><span>✕ 确认</span>
            <span className="text-white/90">Esc / Backspace</span><span>○ 返回</span>
            <span className="text-white/90">X</span><span>□</span>
            <span className="text-white/90">T</span><span>△</span>
            <span className="text-white/90">O / F10</span><span>≡ 选项</span>
            <span className="text-white/90">Q</span><span>主页键 · 控制中心</span>
            <span className="text-white/90">P</span><span>电源菜单</span>
            <span className="text-white/90">[ ]</span><span>L1 / R1</span>
            <span className="text-white/90">手柄</span><span>标准映射直接可用</span>
          </div>
        </div>
      )}
    </div>
  );
}
