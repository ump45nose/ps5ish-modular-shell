import { AnimatePresence, motion } from "motion/react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { sfx } from "../lib/sound";

export type Opt<V = unknown> = { v: V; label: string };
export type OptionSpec =
  | { type: "toggle" }
  | { type: "choice"; options: Opt[] }
  | { type: "segment"; options: Opt[] }
  | { type: "slider"; min: number; max: number; step: number; unit?: string }
  | { type: "action" };

/** Shared animated value control supporting both dark resting rows and white focused rows. */
export function OptionValue({
  spec,
  value,
  dir,
  focused,
  inverted = false,
}: {
  spec: OptionSpec;
  value: unknown;
  dir: number;
  focused: boolean;
  /** True when rendered inside a white-fill focused row (Opus 5.5 setting/config row). */
  inverted?: boolean;
}) {
  if (spec.type === "action") {
    return (
      <ChevronRight
        size={22}
        style={{ color: inverted ? "rgba(10,12,17,0.55)" : "rgba(255,255,255,0.45)" }}
      />
    );
  }

  if (spec.type === "toggle") {
    const on = !!value;
    const trackBg = inverted
      ? on
        ? "#0a0c11"
        : "rgba(10,12,17,0.18)"
      : on
        ? "rgba(255,255,255,0.92)"
        : "rgba(255,255,255,0.2)";
    const knobBg = inverted ? "#ffffff" : on ? "#0a0c11" : "#ffffff";
    return (
      <motion.span
        animate={{ backgroundColor: trackBg }}
        className="relative flex h-[34px] w-[62px] flex-none items-center rounded-full px-[3px]"
        style={{ justifyContent: on ? "flex-end" : "flex-start" }}
      >
        <motion.span
          layout
          transition={{ type: "spring", stiffness: 700, damping: 32 }}
          className="h-[28px] w-[28px] rounded-full shadow-md"
          style={{ background: knobBg }}
        />
      </motion.span>
    );
  }

  if (spec.type === "segment") {
    return (
      <span
        className="inline-flex items-center gap-1.5 rounded-full p-1"
        style={{ background: inverted ? "rgba(10,12,17,0.08)" : "rgba(255,255,255,0.08)" }}
      >
        {spec.options.map((o) => {
          const on = o.v === value;
          return (
            <span
              key={String(o.v)}
              className="flex h-[38px] items-center justify-center rounded-full px-4 text-[18px] transition-colors"
              style={{
                background: on
                  ? inverted
                    ? "#0a0c11"
                    : "rgba(255,255,255,0.92)"
                  : "transparent",
                color: on
                  ? inverted
                    ? "#ffffff"
                    : "#0a0c11"
                  : inverted
                    ? "rgba(10,12,17,0.62)"
                    : "rgba(255,255,255,0.68)",
                fontWeight: on ? 600 : 400,
              }}
            >
              {o.label}
            </span>
          );
        })}
      </span>
    );
  }

  if (spec.type === "choice") {
    const label = spec.options.find((o) => o.v === value)?.label ?? String(value ?? "");
    const arrowColor = inverted ? "rgba(10,12,17,0.72)" : "rgba(255,255,255,0.85)";
    return (
      <span
        className="flex items-center gap-2.5 text-[21px]"
        style={{ color: inverted ? "rgba(10,12,17,0.78)" : "rgba(255,255,255,0.86)" }}
      >
        <motion.span animate={{ x: focused ? -2 : 0, opacity: focused ? 0.85 : 0 }} style={{ color: arrowColor }}>
          <ChevronLeft size={20} />
        </motion.span>
        <span className="relative flex h-[32px] max-w-[320px] items-center justify-center overflow-hidden">
          <AnimatePresence mode="popLayout" initial={false} custom={dir}>
            <motion.span
              key={String(label)}
              initial={{ x: dir * 28, opacity: 0 }}
              animate={{ x: 0, opacity: 1 }}
              exit={{ x: -dir * 28, opacity: 0 }}
              transition={{ duration: 0.16, ease: [0.2, 0.7, 0.2, 1] }}
              className="tabular truncate whitespace-nowrap px-1"
            >
              {label}
            </motion.span>
          </AnimatePresence>
        </span>
        <motion.span animate={{ x: focused ? 2 : 0, opacity: focused ? 0.85 : 0 }} style={{ color: arrowColor }}>
          <ChevronRight size={20} />
        </motion.span>
      </span>
    );
  }

  const v = value as number;
  const f = Math.max(0, Math.min(1, (v - spec.min) / Math.max(1, spec.max - spec.min)));
  const track = inverted ? "rgba(10,12,17,0.16)" : "rgba(255,255,255,0.2)";
  const fill = inverted ? "#0a0c11" : "#ffffff";
  return (
    <span className="flex items-center gap-4">
      <span className="relative h-[6px] w-[220px] rounded-full" style={{ background: track }}>
        <motion.span
          className="absolute inset-y-0 left-0 rounded-full"
          style={{ background: fill }}
          animate={{ width: `${f * 100}%` }}
          transition={{ duration: 0.14, ease: "easeOut" }}
        />
        <motion.span
          className="absolute top-1/2 h-[20px] w-[20px] -translate-x-1/2 -translate-y-1/2 rounded-full"
          style={{ background: fill }}
          animate={{
            left: `${f * 100}%`,
            scale: focused ? 1.05 : 0.85,
          }}
          transition={{ duration: 0.14, ease: "easeOut" }}
        />
      </span>
      <span
        className="tabular min-w-[70px] text-right text-[20px]"
        style={{ color: inverted ? "rgba(10,12,17,0.78)" : "rgba(255,255,255,0.86)" }}
      >
        {v}
        {spec.unit}
      </span>
    </span>
  );
}

/** Applies a left/right/confirm step to a value and plays the matching sound. */
export function stepOption(spec: OptionSpec, value: unknown, d: number): unknown {
  if (spec.type === "toggle") {
    sfx.toggle(!value);
    return !value;
  }
  if (spec.type === "choice" || spec.type === "segment") {
    if (spec.options.length === 0) return undefined;
    const i = Math.max(0, spec.options.findIndex((o) => o.v === value));
    sfx.move(d < 0 ? "left" : "right");
    return spec.options[(i + d + spec.options.length) % spec.options.length].v;
  }
  if (spec.type === "slider") {
    const cur = value as number;
    const v = Math.max(spec.min, Math.min(spec.max, cur + d * spec.step));
    if (v === cur) {
      sfx.edge();
      return undefined;
    }
    sfx.slider((v - spec.min) / Math.max(1, spec.max - spec.min));
    return v;
  }
  return undefined;
}
