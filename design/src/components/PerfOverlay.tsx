import { useEffect, useState } from "react";
import type { Settings } from "../lib/settings";

/** In-game performance overlay: FPS only / standard / detailed. Values are simulated. */
export function PerfOverlay({ level }: { level: Settings["perfOverlay"] }) {
  const [t, setT] = useState(0);
  const [hist, setHist] = useState<number[]>(() => Array(48).fill(8.3));
  useEffect(() => {
    if (level === "off") return;
    const i = setInterval(() => {
      setT((x) => x + 1);
      setHist((h) => [...h.slice(1), 7.8 + Math.random() * 1.2 + (Math.random() < 0.05 ? 6 : 0)]);
    }, 250);
    return () => clearInterval(i);
  }, [level]);
  if (level === "off") return null;
  const fps = Math.round(1000 / hist[hist.length - 1]);
  const low = Math.round(1000 / Math.max(...hist));
  const n = (base: number, amp: number) => Math.round(base + Math.sin(t / 3 + base) * amp);
  const row = (k: string, v: string, warn = false) => (
    <div className="flex justify-between gap-6">
      <span className="text-white/55">{k}</span>
      <span className={warn ? "text-amber-300" : ""}>{v}</span>
    </div>
  );
  return (
    <div className="tabular absolute left-[28px] top-[28px] z-30 rounded-[12px] px-4 py-3 font-mono text-[15px] leading-[1.6]" style={{ background: "rgba(0,0,0,.55)", backdropFilter: "blur(8px)", minWidth: level === "fps" ? 0 : 260 }}>
      <div className="flex items-baseline gap-2">
        <span className="text-[26px] font-semibold" style={{ color: fps >= 100 ? "#7ee787" : fps >= 60 ? "#ffd866" : "#ff7b72" }}>{fps}</span>
        <span className="text-white/60">FPS</span>
        {level !== "fps" && <span className="ml-auto text-white/45">1% {low}</span>}
      </div>
      {level !== "fps" && (
        <>
          <svg width="100%" height="34" viewBox="0 0 48 20" preserveAspectRatio="none" className="my-1">
            <polyline fill="none" stroke="#7ee787" strokeWidth="0.8" points={hist.map((v, i) => `${i},${20 - Math.min(20, v * 1.2)}`).join(" ")} />
          </svg>
          {row("帧时间", `${hist[hist.length - 1].toFixed(1)} ms`)}
          {row("CPU", `${n(42, 6)}%`)}
          {row("GPU", `${n(88, 4)}%`)}
          {row("显存", `${(9.6 + Math.sin(t / 9) * 0.2).toFixed(1)} / 16 GB`)}
        </>
      )}
      {level === "detail" && (
        <>
          {row("CPU 温度", `${n(66, 2)}°C`)}
          {row("GPU 温度", `${n(72, 2)}°C`, n(72, 2) > 73)}
          {row("功耗", `${n(286, 8)} W`)}
          {row("内存", "18.4 / 32 GB")}
          {row("输出", "3840×2160 · 120Hz · HDR")}
        </>
      )}
    </div>
  );
}
