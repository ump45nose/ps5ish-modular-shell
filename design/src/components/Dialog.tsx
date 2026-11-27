import { useEffect, useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";

export type DialogButton = { label: string; run: () => void; tone?: "primary" | "danger" | "default"; delay?: number };

/**
 * Console-style modal. Focus starts on the safest button; a `delay` keeps a destructive
 * button disabled for a few seconds so it can't be confirmed by an accidental press.
 */
export function Dialog({ title, body, icon, buttons, onCancel, initial = 0, wide = false }: { title: string; body?: ReactNode; icon?: ReactNode; buttons: DialogButton[]; onCancel: () => void; initial?: number; wide?: boolean }) {
  const [i, setI] = useState(initial);
  const [t0] = useState(() => Date.now());
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!buttons.some((b) => b.delay)) return;
    const t = setInterval(() => setNow(Date.now()), 200);
    return () => clearInterval(t);
  }, [buttons]);
  const left = (b: DialogButton) => Math.max(0, Math.ceil(((b.delay ?? 0) - (now - t0)) / 1000));
  useActions((a) => {
    if (a === "up" || a === "left") i > 0 ? (sfx.move(a), setI(i - 1)) : sfx.edge();
    if (a === "down" || a === "right") i < buttons.length - 1 ? (sfx.move(a), setI(i + 1)) : sfx.edge();
    if (a === "confirm") {
      const b = buttons[i];
      if (left(b) > 0) return sfx.edge();
      sfx.confirm();
      b.run();
    }
    if (a === "back") (sfx.back(), onCancel());
  });
  return (
    <motion.div className="absolute inset-0 z-[75] flex items-center justify-center" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.18 }}>
      <div className="absolute inset-0 bg-black/60 backdrop-blur-sm" onClick={onCancel} />
      <motion.div initial={{ scale: 0.94, y: 14 }} animate={{ scale: 1, y: 0 }} exit={{ scale: 0.96, opacity: 0 }} transition={{ type: "spring", stiffness: 420, damping: 32 }} className="relative rounded-[26px] border border-white/10 p-9 shadow-2xl" style={{ width: wide ? 760 : 620, background: "rgba(20,24,34,.96)" }}>
        {icon && <div className="mb-5">{icon}</div>}
        <div className="text-[28px] font-semibold leading-snug">{title}</div>
        {body && <div className="mt-3 text-[18px] leading-relaxed text-white/65">{body}</div>}
        <div className="mt-8 flex flex-col gap-3">
          {buttons.map((b, n) => {
            const f = n === i;
            const wait = left(b);
            const bg = b.tone === "danger" ? (f ? "#ff5a5f" : "rgba(255,90,95,.14)") : b.tone === "primary" ? (f ? "#fff" : "rgba(255,255,255,.14)") : f ? "rgba(255,255,255,.9)" : "rgba(255,255,255,.08)";
            const fg = f && b.tone !== "danger" ? "#0b0d12" : "#fff";
            return (
              <button key={b.label} onMouseEnter={() => setI(n)} onClick={() => wait === 0 && (sfx.confirm(), b.run())} className="relative flex h-[62px] items-center justify-between rounded-[14px] px-6 text-[20px] font-medium transition-colors" style={{ background: bg, color: fg, opacity: wait ? 0.55 : 1 }}>
                {b.label}
                {wait > 0 && <span className="tabular text-[16px] opacity-80">{wait} 秒后可用</span>}
              </button>
            );
          })}
        </div>
      </motion.div>
    </motion.div>
  );
}

/** Small anchored option list (options menu / sub-menus). */
export function Menu({ items, onClose, style, title }: { items: { label: string; run: () => void; hint?: string; danger?: boolean }[]; onClose: () => void; style?: React.CSSProperties; title?: string }) {
  const [i, setI] = useState(0);
  useActions((a) => {
    if (a === "up") i > 0 ? (sfx.move("up"), setI(i - 1)) : sfx.edge();
    if (a === "down") i < items.length - 1 ? (sfx.move("down"), setI(i + 1)) : sfx.edge();
    if (a === "confirm") (sfx.confirm(), items[i].run());
    if (a === "back" || a === "options") (sfx.back(), onClose());
  });
  return (
    <motion.div initial={{ opacity: 0, y: 12, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: 10 }} transition={{ duration: 0.18 }} className="absolute z-[72] w-[400px] overflow-hidden rounded-[18px] border border-white/10 py-2 shadow-2xl" style={{ background: "rgba(22,26,36,.95)", backdropFilter: "blur(30px)", ...style }}>
      {title && <div className="px-6 pb-2 pt-2 text-[15px] text-white/45">{title}</div>}
      {items.map((m, n) => (
        <div key={m.label} onMouseEnter={() => setI(n)} onClick={() => m.run()} className="relative mx-2 flex cursor-pointer items-center justify-between rounded-[12px] px-5 py-3.5 text-[19px]" style={{ color: m.danger ? "#ff8a8d" : undefined }}>
          {n === i && <motion.span layoutId={`menu-${title ?? "m"}`} className="absolute inset-0 rounded-[12px] bg-white/15" transition={{ type: "spring", stiffness: 500, damping: 38 }} />}
          <span className="relative">{m.label}</span>
          {m.hint && <span className="relative text-[15px] text-white/45">{m.hint}</span>}
        </div>
      ))}
    </motion.div>
  );
}
