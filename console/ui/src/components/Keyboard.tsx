import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { Delete, ArrowBigUp, ChevronLeft, ChevronRight, Languages, ClipboardPaste, Copy, Trash2 } from "lucide-react";
import { setVirtualKeyboardOpen, useActions } from "../lib/input";
import { lookupPinyin } from "../lib/pinyin";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import { Glyph } from "./Glyph";

const LETTERS = ["1234567890", "qwertyuiop", "asdfghjkl'", "⇧zxcvbnm,."];
const SYMBOLS = ["1234567890", "!@#$%^&*()", "-_=+[]{};:", "⇧/\\|<>?~·…"];
const BOTTOM = ["lang", "sym", "space", "left", "right", "del", "done"] as const;

export interface KeyboardProps {
  title: string;
  value: string;
  onChange: (v: string) => void;
  onDone: (v: string) => void;
  onClose: () => void;
  placeholder?: string;
  suggestions?: string[];
  secure?: boolean;
  zh?: boolean;
}

export function Keyboard({
  title,
  value,
  onChange,
  onDone,
  onClose,
  placeholder = "",
  suggestions = [],
  secure = false,
  zh = false,
}: KeyboardProps) {
  const [pos, setPos] = useState<[number, number]>([2, 0]);
  const [caret, setCaret] = useState(value.length);
  const [shift, setShift] = useState(false);
  const [sym, setSym] = useState(false);
  const [cn, setCn] = useState(zh);
  const [py, setPy] = useState("");
  const [allSelected, setAllSelected] = useState(false);
  const lastPasteAtRef = useRef(0);
  const rows = sym ? SYMBOLS : LETTERS;

  // Notify input layer that virtual keyboard is open so single-key shortcuts are suppressed.
  useEffect(() => {
    setVirtualKeyboardOpen(true);
    return () => setVirtualKeyboardOpen(false);
  }, []);

  const cands = useMemo(() => {
    if (cn && py) return lookupPinyin(py, 7);
    const q = value.trim().toLowerCase();
    if (!q) return [];
    return suggestions.filter((s) => s.toLowerCase().includes(q) && s !== value).slice(0, 6);
  }, [cn, py, suggestions, value]);

  const grid: string[][] = [cands.length ? cands : [], ...rows.map((r) => [...r]), [...BOTTOM]];

  useEffect(() => {
    setCaret((c) => Math.min(c, value.length));
    if (!value) setAllSelected(false);
  }, [value]);

  const insert = useCallback(
    (t: string) => {
      if (allSelected) {
        onChange(t);
        setCaret(t.length);
        setAllSelected(false);
        return;
      }
      const v = value.slice(0, caret) + t + value.slice(caret);
      onChange(v);
      setCaret(caret + t.length);
    },
    [allSelected, caret, onChange, value],
  );

  const del = useCallback(() => {
    if (py) return setPy(py.slice(0, -1));
    if (allSelected) {
      onChange("");
      setCaret(0);
      setAllSelected(false);
      return;
    }
    if (!caret) return sfx.edge();
    onChange(value.slice(0, caret - 1) + value.slice(caret));
    setCaret(caret - 1);
  }, [allSelected, caret, onChange, py, value]);

  const delForward = useCallback(() => {
    if (py) {
      sfx.back();
      setPy("");
      return;
    }
    if (allSelected) {
      sfx.back();
      onChange("");
      setCaret(0);
      setAllSelected(false);
      return;
    }
    if (caret >= value.length) return sfx.edge();
    sfx.back();
    onChange(value.slice(0, caret) + value.slice(caret + 1));
  }, [allSelected, caret, onChange, py, value]);

  const clearAll = useCallback(() => {
    if (!value && !py) return sfx.edge();
    sfx.back();
    setPy("");
    setAllSelected(false);
    setCaret(0);
    onChange("");
  }, [onChange, py, value]);

  const pasteText = useCallback(
    (raw: string) => {
      const now = Date.now();
      if (now - lastPasteAtRef.current < 80) return;
      const cleaned = raw.replace(/[\r\n]+/g, "");
      if (!cleaned) {
        sfx.edge();
        toast.push({ kind: "info", title: "剪贴板为空" });
        return;
      }
      lastPasteAtRef.current = now;
      if (py) setPy("");
      if (allSelected) {
        onChange(cleaned);
        setCaret(cleaned.length);
        setAllSelected(false);
      } else {
        const next = value.slice(0, caret) + cleaned + value.slice(caret);
        onChange(next);
        setCaret(caret + cleaned.length);
      }
      sfx.tick();
    },
    [allSelected, caret, onChange, py, value],
  );

  const pasteFromClipboard = useCallback(async () => {
    try {
      if (!navigator.clipboard?.readText) {
        toast.push({ kind: "error", title: "无法读取剪贴板", body: "当前环境不支持直接读取剪贴板，请尝试右键粘贴" });
        return;
      }
      const text = await navigator.clipboard.readText();
      pasteText(text);
    } catch {
      sfx.edge();
      toast.push({ kind: "error", title: "读取剪贴板失败", body: "请确认已复制文本或授予剪贴板访问权限" });
    }
  }, [pasteText]);

  const writeClipboard = useCallback(async (text: string): Promise<boolean> => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch {
      // Fallback below.
    }
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.focus();
      ta.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(ta);
      return ok;
    } catch {
      return false;
    }
  }, []);

  const copyText = useCallback(async () => {
    if (secure) return;
    const selected = !allSelected ? window.getSelection()?.toString() ?? "" : "";
    const textToCopy = selected || value;
    if (!textToCopy) return sfx.edge();
    const ok = await writeClipboard(textToCopy);
    if (ok) {
      sfx.tick();
      toast.push({ kind: "info", title: "已复制到剪贴板" });
    } else {
      sfx.edge();
      toast.push({ kind: "error", title: "复制失败" });
    }
  }, [allSelected, secure, value, writeClipboard]);

  const cutText = useCallback(async () => {
    if (secure) return;
    if (!value) return sfx.edge();
    const ok = await writeClipboard(value);
    if (ok) {
      toast.push({ kind: "info", title: "已复制到剪贴板" });
    }
    sfx.back();
    setPy("");
    setAllSelected(false);
    setCaret(0);
    onChange("");
  }, [onChange, secure, value, writeClipboard]);

  const type = (k: string) => {
    if (cn && !sym && /^[a-z]$/.test(k)) {
      if (allSelected) {
        onChange("");
        setCaret(0);
        setAllSelected(false);
      }
      return setPy((p) => p + k);
    }
    insert(shift ? k.toUpperCase() : k);
    if (shift) setShift(false);
  };

  const press = (k: string) => {
    if (k === "⇧") return (sfx.toggle(!shift), setShift(!shift));
    if (k === "lang") return (sfx.toggle(!cn), setCn(!cn), setPy(""));
    if (k === "sym") return (sfx.toggle(!sym), setSym(!sym));
    if (k === "space") {
      sfx.tick();
      if (cn && py && cands[0]) {
        insert(cands[0]);
        setPy("");
      } else {
        insert(" ");
      }
      return;
    }
    if (k === "left") {
      setAllSelected(false);
      return caret > 0 ? (sfx.tick("left"), setCaret(caret - 1)) : sfx.edge();
    }
    if (k === "right") {
      setAllSelected(false);
      return caret < value.length ? (sfx.tick("right"), setCaret(caret + 1)) : sfx.edge();
    }
    if (k === "del") return (sfx.back(), del());
    if (k === "done") {
      sfx.confirm();
      const finalVal = cn && py ? value.slice(0, caret) + (cands[0] ?? py) + value.slice(caret) : value;
      if (finalVal !== value) onChange(finalVal);
      onDone(finalVal);
      return;
    }
    sfx.tick();
    if (pos[0] === 0) {
      if (cn && py) {
        insert(k);
        setPy("");
      } else {
        setAllSelected(false);
        onChange(k);
        setCaret(k.length);
      }
      return;
    }
    type(k);
  };

  useActions((a) => {
    const [r, c] = pos;
    const clampC = (row: number, col: number) => Math.min(col, Math.max(0, grid[row].length - 1));
    const firstRow = grid[0].length ? 0 : 1;
    if (a === "left") c > 0 ? (sfx.tick("left"), setPos([r, c - 1])) : sfx.edge();
    if (a === "right") c < grid[r].length - 1 ? (sfx.tick("right"), setPos([r, c + 1])) : sfx.edge();
    if (a === "up") r > firstRow ? (sfx.tick("up"), setPos([r - 1, clampC(r - 1, c)])) : sfx.edge();
    if (a === "down") r < grid.length - 1 ? (sfx.tick("down"), setPos([r + 1, clampC(r + 1, c)])) : sfx.edge();
    if (a === "confirm" && grid[r]?.[c]) press(grid[r][c]);
    if (a === "square") (sfx.back(), del());
    if (a === "triangle") press("space");
    if (a === "l1") press("left");
    if (a === "r1") press("right");
    if (a === "options") press("done");
    if (a === "back") py ? (sfx.back(), setPy("")) : (sfx.back(), onClose());
  });

  // Physical keyboard typing & clipboard shortcuts while OSK is active.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const lower = e.key.toLowerCase();
        if (lower === "v") {
          e.stopPropagation();
          e.preventDefault();
          void pasteFromClipboard();
          return;
        }
        if (lower === "c" && !secure) {
          e.stopPropagation();
          e.preventDefault();
          void copyText();
          return;
        }
        if (lower === "x" && !secure) {
          e.stopPropagation();
          e.preventDefault();
          void cutText();
          return;
        }
        if (lower === "a") {
          e.stopPropagation();
          e.preventDefault();
          if (value.length > 0) {
            setAllSelected(true);
            setCaret(value.length);
            sfx.tick();
          }
          return;
        }
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (cn && py && /^[1-7]$/.test(e.key)) {
        const pick = cands[Number(e.key) - 1];
        if (pick) {
          e.stopPropagation();
          e.preventDefault();
          sfx.tick();
          insert(pick);
          setPy("");
        }
        return;
      }
      if (e.key === " ") {
        e.stopPropagation();
        e.preventDefault();
        press("space");
        return;
      }
      if (e.key.length === 1) {
        e.stopPropagation();
        e.preventDefault();
        type(e.key);
      } else if (e.key === "Backspace") {
        e.stopPropagation();
        e.preventDefault();
        del();
      } else if (e.key === "Delete") {
        e.stopPropagation();
        e.preventDefault();
        delForward();
      }
    };
    const onPaste = (e: ClipboardEvent) => {
      const text = e.clipboardData?.getData("text/plain") ?? e.clipboardData?.getData("text") ?? "";
      if (!text) return;
      e.stopPropagation();
      e.preventDefault();
      pasteText(text);
    };
    window.addEventListener("keydown", h, true);
    window.addEventListener("paste", onPaste, true);
    return () => {
      window.removeEventListener("keydown", h, true);
      window.removeEventListener("paste", onPaste, true);
    };
  });

  useEffect(() => {
    if (pos[0] === 0 && !grid[0].length) setPos([1, Math.min(pos[1], grid[1].length - 1)]);
  }, [grid, pos]);

  const shown = secure ? "•".repeat(value.length) : value;
  const label = (k: string) =>
    k === "lang" ? (
      <span className="flex items-center gap-2">
        <Languages size={20} />
        {cn ? "中" : "英"}
      </span>
    ) : k === "sym" ? (
      sym ? "ABC" : "#+="
    ) : k === "space" ? (
      cn && py ? "选词" : "空格"
    ) : k === "left" ? (
      <ChevronLeft size={22} />
    ) : k === "right" ? (
      <ChevronRight size={22} />
    ) : k === "del" ? (
      <Delete size={22} />
    ) : k === "done" ? (
      "完成"
    ) : k === "⇧" ? (
      <ArrowBigUp size={22} fill={shift ? "currentColor" : "none"} />
    ) : shift && !sym ? (
      k.toUpperCase()
    ) : (
      k
    );

  const width = (k: string) => (k === "space" ? 340 : k === "done" ? 170 : k.length > 1 ? 120 : 92);

  return (
    <motion.div
      initial={{ y: 520 }}
      animate={{ y: 0 }}
      exit={{ y: 520 }}
      transition={{ duration: 0.3, ease: [0.2, 0.7, 0.2, 1] }}
      className="blur-surface absolute inset-x-0 bottom-0 z-[74] border-t border-white/10 pb-8 pt-6"
      style={{ background: "rgba(14,17,25,.96)" }}
    >
      <div className="mx-auto w-[1180px]">
        <div className="mb-2 flex items-center justify-between gap-4 text-[15px] text-white/50">
          <span className="truncate">{title}</span>
          <div className="flex flex-none items-center gap-2">
            <span className="tabular mr-1">{value.length} 字</span>
            <button
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => void pasteFromClipboard()}
              className="flex items-center gap-1.5 rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[13px] text-white/85 transition hover:bg-white/20"
            >
              <ClipboardPaste size={14} />
              粘贴
            </button>
            {!secure && (
              <button
                type="button"
                disabled={!value.length}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => void copyText()}
                className="flex items-center gap-1.5 rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[13px] text-white/85 transition hover:bg-white/20 disabled:cursor-not-allowed disabled:opacity-35"
              >
                <Copy size={14} />
                复制
              </button>
            )}
            <button
              type="button"
              disabled={!value.length && !py.length}
              onMouseDown={(e) => e.preventDefault()}
              onClick={clearAll}
              className="flex items-center gap-1.5 rounded-full border border-white/15 bg-white/10 px-3 py-1 text-[13px] text-white/85 transition hover:bg-white/20 disabled:cursor-not-allowed disabled:opacity-35"
            >
              <Trash2 size={14} />
              清空
            </button>
          </div>
        </div>
        <div
          onClick={() => {
            if (allSelected) setAllSelected(false);
          }}
          className={`relative flex h-[58px] items-center overflow-x-auto border-b-2 border-white/70 text-[30px] ${secure ? "" : "select-text cursor-text"}`}
        >
          {value || py ? (
            <span className="whitespace-pre">
              {allSelected ? (
                <span className="rounded bg-[color:var(--glow)]/35 px-0.5 text-white">{shown}</span>
              ) : (
                <>
                  {shown.slice(0, caret)}
                  {py && (
                    <span className="border-b-2 border-dashed border-[color:var(--glow)] text-[color:var(--glow)]">
                      {py}
                    </span>
                  )}
                  <span className="inline-block h-[32px] w-[2px] translate-y-[5px] animate-pulse bg-white" />
                  {shown.slice(caret)}
                </>
              )}
            </span>
          ) : (
            <>
              <span className="inline-block h-[32px] w-[2px] animate-pulse bg-white" />
              <span className="ml-2 text-white/35">{placeholder}</span>
            </>
          )}
        </div>
        <div className="mt-4 flex h-[50px] items-center gap-3 overflow-hidden">
          {grid[0].map((c, ci) => {
            const f = pos[0] === 0 && pos[1] === ci;
            return (
              <button
                key={`${ci}-${c}`}
                onClick={() => {
                  setPos([0, ci]);
                  if (cn && py) {
                    insert(c);
                    setPy("");
                  } else {
                    onChange(c);
                    setCaret(c.length);
                  }
                  sfx.tick();
                }}
                className="h-[46px] flex-none rounded-full px-5 text-[19px]"
                style={{ background: f ? "#fff" : "rgba(255,255,255,.1)", color: f ? "#000" : "#fff" }}
              >
                {cn && py ? `${ci + 1} ${c}` : c}
              </button>
            );
          })}
          {!grid[0].length && (
            <span className="text-[15px] text-white/35">
              {cn ? "离线中文拼音：键入拼音后选择候选词" : "输入时显示建议"}
            </span>
          )}
        </div>
        <div className="mt-3 flex flex-col gap-3">
          {grid.slice(1).map((r, ri) => (
            <div key={ri} className="flex justify-center gap-3">
              {r.map((k, ci) => {
                const f = pos[0] === ri + 1 && pos[1] === ci;
                const special = k.length > 1 || k === "⇧";
                return (
                  <motion.button
                    key={`${ri}-${k}`}
                    onMouseEnter={() => setPos([ri + 1, ci])}
                    onClick={() => press(k)}
                    animate={{ scale: f ? 1.07 : 1 }}
                    transition={{ type: "spring", stiffness: 600, damping: 30 }}
                    className="flex h-[60px] items-center justify-center rounded-[12px] text-[22px]"
                    style={{
                      width: width(k),
                      background: f
                        ? "#fff"
                        : k === "done"
                          ? "var(--glow)"
                          : special
                            ? "rgba(255,255,255,.16)"
                            : "rgba(255,255,255,.09)",
                      color: f || k === "done" ? "#0b0d12" : "#fff",
                      boxShadow: f ? "0 0 24px color-mix(in srgb, var(--glow) 50%, transparent)" : "none",
                    }}
                  >
                    {label(k)}
                  </motion.button>
                );
              })}
            </div>
          ))}
        </div>
        <div className="mt-5 flex justify-center gap-7 text-[15px] text-white/55">
          <span className="flex items-center gap-2">
            <Glyph kind="square" size={22} />
            删除
          </span>
          <span className="flex items-center gap-2">
            <Glyph kind="triangle" size={22} />
            空格 / 选词
          </span>
          <span className="flex items-center gap-2">
            <Glyph kind="l1" size={22} />
            <Glyph kind="r1" size={22} />
            移动光标
          </span>
          <span className="flex items-center gap-2">
            <Glyph kind="options" size={22} />
            完成
          </span>
          <span className="flex items-center gap-2">
            <Glyph kind="circle" size={22} />
            关闭
          </span>
          <span className="flex items-center text-white/45">
            支持 Ctrl+V 粘贴 / Ctrl+C 复制
          </span>
        </div>
      </div>
    </motion.div>
  );
}
