import { Fragment, useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { motion } from "motion/react";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";

export type DialogButton = {
  label: string;
  run: () => void;
  tone?: "primary" | "danger" | "default";
  delay?: number;
  icon?: ReactNode;
};

/**
 * Console-style modal matching Opus 5.5 component language:
 * White fill denotes primary action; red denotes danger (with optional safety countdown);
 * Focus is always an independent outer ring so action priority never shifts with focus.
 */
export function Dialog({
  title,
  body,
  icon,
  art,
  buttons,
  onCancel,
  initial = 0,
  wide = false,
  layout = "row",
}: {
  title: string;
  body?: ReactNode;
  icon?: ReactNode;
  art?: ReactNode;
  buttons: DialogButton[];
  onCancel: () => void;
  initial?: number;
  wide?: boolean;
  layout?: "row" | "column";
}) {
  const [i, setI] = useState(Math.max(0, Math.min(initial, buttons.length - 1)));
  const [t0] = useState(() => Date.now());
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    if (!buttons.some((b) => b.delay)) return;
    const t = window.setInterval(() => setNow(Date.now()), 200);
    return () => window.clearInterval(t);
  }, [buttons]);

  const left = (b: DialogButton) => Math.max(0, Math.ceil(((b.delay ?? 0) - (now - t0)) / 1000));

  useActions((a) => {
    if (a === "up" || a === "left") i > 0 ? (sfx.move(a), setI(i - 1)) : sfx.edge();
    if (a === "down" || a === "right") i < buttons.length - 1 ? (sfx.move(a), setI(i + 1)) : sfx.edge();
    if (a === "confirm") {
      const b = buttons[i];
      if (!b || left(b) > 0) return sfx.edge();
      sfx.confirm();
      b.run();
    }
    if (a === "back") {
      sfx.back();
      onCancel();
    }
  });

  return (
    <motion.div
      className="absolute inset-0 z-[75] flex items-center justify-center"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.18 }}
    >
      <div className="blur-surface absolute inset-0 bg-[#030408]/68 backdrop-blur-sm" onClick={onCancel} />
      <motion.div
        initial={{ scale: 0.96, y: 14 }}
        animate={{ scale: 1, y: 0 }}
        exit={{ scale: 0.97, opacity: 0 }}
        transition={{ type: "spring", stiffness: 420, damping: 32 }}
        className="blur-surface relative rounded-[32px] border border-white/10 px-[56px] pb-[48px] pt-[52px] text-center shadow-[0_40px_120px_rgba(0,0,0,.62)]"
        style={{ width: wide ? 960 : 800, background: "rgba(20,22,30,.94)" }}
      >
        {art && <div className="mb-8 flex items-center justify-center">{art}</div>}
        {icon && (
          <div className="mx-auto mb-6 flex h-[80px] w-[80px] items-center justify-center rounded-full bg-white/10">
            {icon}
          </div>
        )}
        <div className="text-[36px] font-normal leading-snug text-white">{title}</div>
        {body && (
          <div className="mx-auto mt-4 max-w-[660px] text-[22px] leading-relaxed text-[color:var(--dim)]">
            {body}
          </div>
        )}
        <div
          className={`mt-10 flex ${
            layout === "column"
              ? "mx-auto max-w-[560px] flex-col gap-3.5"
              : "flex-wrap items-center justify-center gap-4"
          }`}
        >
          {buttons.map((b, n) => {
            const f = n === i;
            const wait = left(b);
            const toneCls =
              b.tone === "primary"
                ? "ms-btn-primary"
                : b.tone === "danger"
                  ? "ms-btn-danger"
                  : "";
            return (
              <button
                key={b.label}
                onMouseEnter={() => setI(n)}
                onClick={() => wait === 0 && (sfx.confirm(), b.run())}
                className={`ms-btn h-[68px] px-8 text-[21px] ${toneCls} ${f ? "is-focus" : ""} ${
                  wait > 0 ? "is-wait" : ""
                } ${layout === "column" ? "w-full justify-between" : "min-w-[168px]"}`}
              >
                <span className="inline-flex items-center gap-2.5">
                  {b.icon}
                  <span>{b.label}</span>
                </span>
                {wait > 0 && (
                  <span className="tabular text-[17px] font-normal opacity-80">{wait} 秒后可用</span>
                )}
              </button>
            );
          })}
        </div>
      </motion.div>
    </motion.div>
  );
}

/** Small anchored option list (options menu / sub-menus). */
export function Menu({
  items,
  onClose,
  style,
  title,
  width = 400,
}: {
  items: {
    label: string;
    run: () => void;
    hint?: string;
    danger?: boolean;
    icon?: ReactNode;
    checked?: boolean;
    separatorBefore?: boolean;
  }[];
  onClose: () => void;
  style?: CSSProperties;
  title?: string;
  width?: number;
}) {
  const [i, setI] = useState(0);
  useActions((a) => {
    if (a === "up") i > 0 ? (sfx.move("up"), setI(i - 1)) : sfx.edge();
    if (a === "down") i < items.length - 1 ? (sfx.move("down"), setI(i + 1)) : sfx.edge();
    if (a === "confirm" && items[i]) {
      sfx.confirm();
      items[i].run();
    }
    if (a === "back" || a === "options") {
      sfx.back();
      onClose();
    }
  });
  return (
    <motion.div
      initial={{ opacity: 0, y: 12, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: 10 }}
      transition={{ duration: 0.18 }}
      className="blur-surface absolute z-[72] overflow-hidden rounded-[18px] border border-white/10 py-2 shadow-2xl"
      style={{ width, background: "rgba(22,26,36,.95)", ...style }}
    >
      {title && <div className="px-6 pb-2 pt-2 text-[15px] text-white/45">{title}</div>}
      {items.map((m, n) => {
        const focused = n === i;
        return (
          <Fragment key={m.label}>
            {m.separatorBefore && <div className="mx-6 my-2 h-px bg-white/15" />}
            <button
              onMouseEnter={() => setI(n)}
              onClick={() => (sfx.confirm(), m.run())}
              className="relative mx-2 flex w-[calc(100%-16px)] cursor-pointer items-center justify-between rounded-[12px] px-5 py-3.5 text-left text-[19px]"
              style={{ color: m.danger ? "#ff8a8d" : "#ffffff" }}
            >
              {focused && (
                <motion.span
                  layoutId={`menu-${title ?? "m"}`}
                  className="absolute inset-0 rounded-[12px] bg-white/15"
                  transition={{ type: "spring", stiffness: 500, damping: 38 }}
                />
              )}
              <span className="relative flex min-w-0 items-center gap-3">
                {m.icon && <span className="flex-none">{m.icon}</span>}
                <span className="truncate">{m.label}</span>
              </span>
              {m.hint && <span className="relative ml-3 flex-none text-[15px] text-white/55">{m.hint}</span>}
            </button>
          </Fragment>
        );
      })}
    </motion.div>
  );
}
