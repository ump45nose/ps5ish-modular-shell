import { useEffect, useRef, useState } from "react";
import { onPerfSample, type PerfLevel, type PerfSample } from "../lib/bridge";

const MAX_HIST = 48;

const finiteNum = (v: number | null | undefined): number | null =>
  v != null && Number.isFinite(v) ? v : null;

const fmtMetric = (v: number | null | undefined, fmt: (n: number) => string): string => {
  const n = finiteNum(v);
  return n != null ? fmt(n) : "—";
};

function fmtPair(used: number | null, total: number | null, unit: string): string {
  if (used == null && total == null) return "—";
  if (used != null && total != null) return `${used.toFixed(1)} / ${total.toFixed(1)} ${unit}`;
  if (used != null) return `${used.toFixed(1)} ${unit}`;
  return `— / ${total!.toFixed(1)} ${unit}`;
}

function fmtFan(rpm?: number | null, pct?: number | null): string {
  const r = finiteNum(rpm);
  if (r != null) return `${Math.round(r).toLocaleString("en-US")} RPM`;
  const p = finiteNum(pct);
  if (p != null) return `${Math.round(p)}%`;
  return "—";
}

/** Pass-through performance overlay mounted in the overlay window. Never steals focus. */
export function PerfOverlay({
  level,
  sessionActive = false,
}: {
  level: PerfLevel;
  sessionActive?: boolean;
}) {
  const [sample, setSample] = useState<PerfSample | null>(null);
  const [hist, setHist] = useState<number[]>([]);
  const prevLevelRef = useRef<PerfLevel>(level);

  useEffect(() => {
    return onPerfSample((ev) => {
      setSample(ev);
      const ft = finiteNum(ev.frameTimeMs);
      if (ft != null && ft > 0) {
        setHist((prev) => [...prev.slice(-(MAX_HIST - 1)), ft]);
      } else if (ev.fps == null) {
        setHist([]);
      }
    });
  }, []);

  useEffect(() => {
    const turnedOff = prevLevelRef.current !== "off" && level === "off";
    prevLevelRef.current = level;
    if (turnedOff || (level === "off" && !sessionActive)) {
      setSample(null);
      setHist([]);
    }
  }, [level, sessionActive]);

  const effectiveLevel: PerfLevel =
    level !== "off" ? level : sample && sample.level !== "off" ? sample.level : "off";
  if (effectiveLevel === "off") return null;

  const fpsVal = finiteNum(sample?.fps);
  const fps = fpsVal != null ? Math.round(fpsVal) : null;
  const backendLow = finiteNum(sample?.fps1Low);
  const maxFt = hist.length > 0 ? Math.max(...hist) : null;
  const lowFps =
    backendLow != null ? Math.round(backendLow) : maxFt && maxFt > 0 ? Math.round(1000 / maxFt) : null;
  const fpsColor =
    fps == null ? "#94a3b8" : fps >= 100 ? "#7ee787" : fps >= 60 ? "#ffd866" : "#ff7b72";

  const row = (k: string, v: string, warn = false) => (
    <div className="flex justify-between gap-6">
      <span className="text-white/55">{k}</span>
      <span className={warn ? "text-amber-300" : ""}>{v}</span>
    </div>
  );

  const sparkPoints =
    fps != null && hist.length > 1
      ? hist
          .map((ft, idx) => {
            const x = (idx / (MAX_HIST - 1)) * 48;
            const y = 20 - Math.min(20, Math.max(1, ft * 0.8));
            return `${x.toFixed(1)},${y.toFixed(1)}`;
          })
          .join(" ")
      : "";

  return (
    <div
      className="tabular pointer-events-none absolute left-[28px] top-[28px] z-30 select-none rounded-[12px] border border-white/10 px-4 py-3 font-mono text-[15px] leading-[1.6]"
      style={{
        background: "rgba(0,0,0,.66)",
        backdropFilter: "blur(10px)",
        minWidth: effectiveLevel === "fps" ? 132 : 276,
        maxWidth: 340,
      }}
    >
      <div className="flex items-baseline gap-2">
        <span className="text-[26px] font-semibold leading-none" style={{ color: fpsColor }}>
          {fps ?? "—"}
        </span>
        <span className="text-white/60">FPS</span>
        {effectiveLevel !== "fps" && fps != null && lowFps != null && (
          <span className="ml-auto text-[13px] text-white/48">1% {lowFps}</span>
        )}
      </div>

      {fps == null && (
        <div className="mt-1 text-[12px] leading-snug text-amber-300/85">
          {sample?.fpsUnavailableReason || "等待前台游戏画面帧事件（不统计外壳自身帧率）"}
        </div>
      )}

      {effectiveLevel !== "fps" && (
        <>
          {sparkPoints && (
            <svg width="100%" height="34" viewBox="0 0 48 20" preserveAspectRatio="none" className="my-1.5">
              <polyline fill="none" stroke="#7ee787" strokeWidth="0.9" points={sparkPoints} />
            </svg>
          )}
          <div className="mt-1 space-y-0.5">
            {row("帧时间", fmtMetric(sample?.frameTimeMs, (n) => `${n.toFixed(1)} ms`))}
            {row("CPU", fmtMetric(sample?.cpuPercent, (n) => `${Math.round(n)}%`))}
            {row("GPU", fmtMetric(sample?.gpuPercent, (n) => `${Math.round(n)}%`))}
            {row("显存", fmtPair(sample?.vramUsedGb ?? null, sample?.vramTotalGb ?? null, "GB"))}
          </div>
        </>
      )}

      {effectiveLevel === "detail" && (
        <div className="mt-1 space-y-0.5 border-t border-white/10 pt-1">
          {row("GPU 温度", fmtMetric(sample?.gpuTempC, (n) => `${Math.round(n)}°C`), (sample?.gpuTempC ?? 0) >= 82)}
          {row("GPU 功耗", fmtMetric(sample?.gpuPowerW, (n) => `${Math.round(n)} W`))}
          {row("GPU 风扇", fmtFan(sample?.gpuFanRpm, sample?.gpuFanPercent))}
          {row("内存", fmtPair(sample?.ramUsedGb ?? null, sample?.ramTotalGb ?? null, "GB"))}
          {row("输出", sample?.displayMode || "—")}
        </div>
      )}
    </div>
  );
}
