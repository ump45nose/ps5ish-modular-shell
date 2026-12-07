import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { useSettings } from "../lib/settings";

/** Split persisted plain-text notes into non-empty display lines (ignoring legacy `---` separators). */
export function noteLines(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => Boolean(line) && line !== "---" && !/^\[[^\]]+\]$/.test(line));
}

/** A quiet continuation of the game's metadata, rather than another dashboard card. */
export function NoteStrip({ text, onOpen }: { text: string; onOpen: () => void }) {
  const lines = useMemo(() => noteLines(text), [text]);
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const { s } = useSettings();
  const current = Math.min(index, Math.max(0, lines.length - 1));

  useEffect(() => {
    setIndex(0);
  }, [text]);

  useEffect(() => {
    if (lines.length < 2 || paused) return;
    const timer = window.setInterval(() => setIndex((i) => (i + 1) % lines.length), 6500);
    return () => window.clearInterval(timer);
  }, [lines.length, paused]);

  if (!lines.length) return null;

  return (
    <button
      data-note-strip
      aria-label="编辑笔记摘要"
      onClick={onOpen}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={(e) => setPaused(document.activeElement === e.currentTarget)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => setPaused(e.currentTarget.matches(":hover"))}
      className="absolute left-[96px] top-[908px] flex h-[40px] w-[760px] items-center gap-5 border-l border-white/30 pl-4 text-left text-white/65 transition-colors hover:text-white focus-visible:text-white focus-visible:outline-none"
    >
      <span className="relative h-[30px] min-w-0 flex-1 overflow-hidden">
        <AnimatePresence mode="wait" initial={false}>
          <motion.span
            key={current}
            initial={{ opacity: 0, y: s.motion === "reduced" ? 0 : 5 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: s.motion === "reduced" ? 0 : -5 }}
            transition={{ duration: s.motion === "reduced" ? 0 : 0.45 }}
            className="absolute inset-0 truncate text-[19px] font-light leading-[30px]"
          >
            {lines[current]}
          </motion.span>
        </AnimatePresence>
      </span>
      {lines.length > 1 && (
        <span className="tabular shrink-0 text-[13px] tracking-[.12em] text-white/35">
          {current + 1} / {lines.length}
        </span>
      )}
    </button>
  );
}
