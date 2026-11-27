import { AnimatePresence, motion } from "motion/react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { sfx } from "../lib/sound";

export type Opt<V = unknown> = { v: V; label: string };
export type OptionSpec =
  | { type: "toggle" }
  | { type: "choice"; options: Opt[] }
  | { type: "slider"; min: number; max: number; step: number; unit?: string }
  | { type: "action" };

/** Shared animated value control: toggle knob, sliding choice label or slider. */
export function OptionValue({ spec, value, dir, focused }: { spec: OptionSpec; value: unknown; dir: number; focused: boolean }) {
  if (spec.type === "action") return <ChevronRight size={22} className="text-white/40" />;
  if (spec.type === "toggle") {
    const on = !!value;
    return (
      <motion.span animate={{ backgroundColor: on ? "var(--accent)" : "rgba(255,255,255,.2)" }} className="relative flex h-[34px] w-[62px] items-center rounded-full px-[3px]" style={{ justifyContent: on ? "flex-end" : "flex-start" }}>
        <motion.span layout transition={{ type: "spring", stiffness: 700, damping: 32 }} className="h-[28px] w-[28px] rounded-full shadow-md" style={{ background: on ? "#0b0d12" : "#fff" }} />
      </motion.span>
    );
  }
  if (spec.type === "choice") {
    const label = spec.options.find((o) => o.v === value)?.label;
    return (
      <span className="flex items-center gap-3 text-[20px]">
        <motion.span animate={{ x: focused ? -3 : 0, opacity: focused ? 1 : 0.4 }}><ChevronLeft size={20} /></motion.span>
        <span className="relative flex h-[30px] w-[170px] items-center justify-center overflow-hidden">
          <AnimatePresence mode="popLayout" initial={false} custom={dir}>
            <motion.span key={String(label)} initial={{ x: dir * 40, opacity: 0 }} animate={{ x: 0, opacity: 1 }} exit={{ x: -dir * 40, opacity: 0 }} transition={{ duration: 0.2, ease: [0.2, 0.7, 0.2, 1] }} className="absolute whitespace-nowrap">
              {label}
            </motion.span>
          </AnimatePresence>
        </span>
        <motion.span animate={{ x: focused ? 3 : 0, opacity: focused ? 1 : 0.4 }}><ChevronRight size={20} /></motion.span>
      </span>
    );
  }
  const v = value as number;
  const f = (v - spec.min) / (spec.max - spec.min);
  return (
    <span className="flex items-center gap-5">
      <span className="relative h-[6px] w-[240px] rounded-full bg-white/15">
        <motion.span className="absolute inset-y-0 left-0 rounded-full" style={{ background: "var(--accent)" }} animate={{ width: `${f * 100}%` }} transition={{ duration: 0.14, ease: "easeOut" }} />
        <motion.span className="absolute top-1/2 h-[22px] w-[22px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-white" animate={{ left: `${f * 100}%`, scale: focused ? 1 : 0.7, boxShadow: focused ? "0 0 0 6px color-mix(in srgb, var(--glow) 35%, transparent)" : "0 0 0 0 transparent" }} transition={{ duration: 0.14, ease: "easeOut" }} />
      </span>
      <span className="tabular w-[76px] text-right text-[20px]">{v}{spec.unit}</span>
    </span>
  );
}

/** Applies a left/right/confirm step to a value and plays the matching sound. Returns the new value or undefined at a boundary. */
export function stepOption(spec: OptionSpec, value: unknown, d: number): unknown {
  if (spec.type === "toggle") {
    sfx.toggle(!value);
    return !value;
  }
  if (spec.type === "choice") {
    const i = spec.options.findIndex((o) => o.v === value);
    sfx.move(d < 0 ? "left" : "right");
    return spec.options[(i + d + spec.options.length) % spec.options.length].v;
  }
  if (spec.type === "slider") {
    const cur = value as number;
    const v = Math.max(spec.min, Math.min(spec.max, cur + d * spec.step));
    if (v === cur) return sfx.edge(), undefined;
    sfx.slider((v - spec.min) / (spec.max - spec.min));
    return v;
  }
  return undefined;
}
