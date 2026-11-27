import { useEffect, useMemo, useState } from "react";
import { motion } from "motion/react";
import { Delete, ArrowBigUp, ChevronLeft, ChevronRight, Languages } from "lucide-react";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { Glyph } from "./Glyph";

// Tiny pinyin table: enough to demonstrate candidate selection in the design.
const PINYIN: Record<string, string[]> = {
  you: ["游", "有", "又", "友"], xi: ["戏", "西", "喜", "系"], zhan: ["战", "站", "展"], shen: ["神", "深", "身"],
  wu: ["悟", "无", "武", "物"], kong: ["空", "孔"], hei: ["黑"], hua: ["话", "花", "华"], jian: ["剑", "见", "间"],
  xing: ["星", "行", "性"], ming: ["明", "名", "命"], de: ["的", "得", "地"], wo: ["我", "握"], jia: ["家", "加"],
  ren: ["人", "忍", "任"], lang: ["浪", "狼"], qi: ["起", "骑", "奇"], bai: ["白", "百"], jin: ["金", "进"], he: ["和", "合", "河"],
  zhou: ["周", "州"], mo: ["末", "魔", "模"], tong: ["通", "同"], guan: ["关", "冠"], dong: ["动", "东"], zuo: ["作", "左"],
};
const LETTERS = ["1234567890", "qwertyuiop", "asdfghjkl'", "⇧zxcvbnm,."];
const SYMBOLS = ["1234567890", "!@#$%^&*()", "-_=+[]{};:", "⇧/\\|<>?~·…"];
const BOTTOM = ["lang", "sym", "space", "left", "right", "del", "done"] as const;

export function Keyboard({ title, value, onChange, onDone, onClose, placeholder = "", suggestions = [], secure = false, zh = false }: {
  title: string;
  value: string;
  onChange: (v: string) => void;
  onDone: (v: string) => void;
  onClose: () => void;
  placeholder?: string;
  suggestions?: string[];
  secure?: boolean;
  zh?: boolean;
}) {
  const [pos, setPos] = useState<[number, number]>([2, 0]);
  const [caret, setCaret] = useState(value.length);
  const [shift, setShift] = useState(false);
  const [sym, setSym] = useState(false);
  const [cn, setCn] = useState(zh);
  const [py, setPy] = useState("");
  const rows = sym ? SYMBOLS : LETTERS;
  const cands = useMemo(() => {
    if (cn && py) return (PINYIN[py] ?? Object.entries(PINYIN).find(([k]) => k.startsWith(py))?.[1] ?? []).slice(0, 6);
    return suggestions.filter((s) => value && s.toLowerCase().includes(value.toLowerCase()) && s !== value).slice(0, 6);
  }, [cn, py, suggestions, value]);
  const grid: string[][] = [cands.length ? cands : [], ...rows.map((r) => [...r]), [...BOTTOM]];

  useEffect(() => setCaret((c) => Math.min(c, value.length)), [value]);

  const insert = (t: string) => {
    const v = value.slice(0, caret) + t + value.slice(caret);
    onChange(v);
    setCaret(caret + t.length);
  };
  const del = () => {
    if (py) return setPy(py.slice(0, -1));
    if (!caret) return sfx.edge();
    onChange(value.slice(0, caret - 1) + value.slice(caret));
    setCaret(caret - 1);
  };
  const type = (k: string) => {
    if (cn && !sym && /^[a-z]$/.test(k)) return setPy((p) => p + k);
    insert(shift ? k.toUpperCase() : k);
    if (shift) setShift(false);
  };
  const press = (k: string) => {
    if (k === "⇧") return (sfx.toggle(!shift), setShift(!shift));
    if (k === "lang") return (sfx.toggle(!cn), setCn(!cn), setPy(""));
    if (k === "sym") return (sfx.toggle(!sym), setSym(!sym));
    if (k === "space") return (sfx.tick(), cn && py && cands[0] ? (insert(cands[0]), setPy("")) : insert(" "));
    if (k === "left") return caret > 0 ? (sfx.tick("left"), setCaret(caret - 1)) : sfx.edge();
    if (k === "right") return caret < value.length ? (sfx.tick("right"), setCaret(caret + 1)) : sfx.edge();
    if (k === "del") return (sfx.back(), del());
    if (k === "done") return (sfx.confirm(), onDone(value));
    sfx.tick();
    if (pos[0] === 0) {
      if (cn && py) (insert(k), setPy(""));
      else (onChange(k), setCaret(k.length));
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
    if (a === "confirm") press(grid[r][c]);
    if (a === "square") (sfx.back(), del());
    if (a === "triangle") press("space");
    if (a === "l1") press("left");
    if (a === "r1") press("right");
    if (a === "options") press("done");
    if (a === "back") py ? (sfx.back(), setPy("")) : (sfx.back(), onClose());
  });

  // Physical keyboard typing.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey) return;
      if (e.key.length === 1 && e.key !== " ") {
        e.stopPropagation();
        e.preventDefault();
        type(e.key.toLowerCase());
      } else if (e.key === "Backspace") {
        e.stopPropagation();
        e.preventDefault();
        del();
      }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  });

  useEffect(() => {
    if (pos[0] === 0 && !grid[0].length) setPos([1, pos[1]]);
  }, [grid, pos]);

  const shown = secure ? "•".repeat(value.length) : value;
  const label = (k: string) =>
    k === "lang" ? <span className="flex items-center gap-2"><Languages size={20} />{cn ? "中" : "英"}</span>
    : k === "sym" ? (sym ? "ABC" : "#+=")
    : k === "space" ? (cn && py ? "选词" : "空格")
    : k === "left" ? <ChevronLeft size={22} />
    : k === "right" ? <ChevronRight size={22} />
    : k === "del" ? <Delete size={22} />
    : k === "done" ? "完成"
    : k === "⇧" ? <ArrowBigUp size={22} fill={shift ? "currentColor" : "none"} />
    : shift && !sym ? k.toUpperCase() : k;
  const width = (k: string) => (k === "space" ? 340 : k === "done" ? 170 : k.length > 1 ? 120 : 92);

  return (
    <motion.div initial={{ y: 520 }} animate={{ y: 0 }} exit={{ y: 520 }} transition={{ duration: 0.3, ease: [0.2, 0.7, 0.2, 1] }} className="absolute inset-x-0 bottom-0 z-[74] border-t border-white/10 pb-8 pt-6" style={{ background: "rgba(14,17,25,.96)", backdropFilter: "blur(30px)" }}>
      <div className="mx-auto w-[1180px]">
        <div className="mb-2 flex items-center justify-between text-[15px] text-white/50">
          <span>{title}</span>
          <span className="tabular">{value.length} 字</span>
        </div>
        <div className="relative flex h-[58px] items-center border-b-2 border-white/70 text-[30px]">
          {value || py ? (
            <span className="whitespace-pre">
              {shown.slice(0, caret)}
              {py && <span className="border-b-2 border-dashed border-[color:var(--glow)] text-[color:var(--glow)]">{py}</span>}
              <span className="inline-block h-[32px] w-[2px] translate-y-[5px] animate-pulse bg-white" />
              {shown.slice(caret)}
            </span>
          ) : (
            <>
              <span className="inline-block h-[32px] w-[2px] animate-pulse bg-white" />
              <span className="ml-2 text-white/35">{placeholder}</span>
            </>
          )}
        </div>
        <div className="mt-4 flex h-[50px] items-center gap-3">
          {grid[0].map((c, ci) => {
            const f = pos[0] === 0 && pos[1] === ci;
            return (
              <button key={c} onClick={() => press(c)} className="h-[46px] rounded-full px-5 text-[19px]" style={{ background: f ? "#fff" : "rgba(255,255,255,.1)", color: f ? "#000" : "#fff" }}>
                {cn && py ? `${ci + 1} ${c}` : c}
              </button>
            );
          })}
          {!grid[0].length && <span className="text-[15px] text-white/35">{cn ? "中文输入：键入拼音后选择候选字" : "输入时显示建议"}</span>}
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
                    onClick={() => press(k)}
                    animate={{ scale: f ? 1.07 : 1 }}
                    transition={{ type: "spring", stiffness: 600, damping: 30 }}
                    className="flex h-[60px] items-center justify-center rounded-[12px] text-[22px]"
                    style={{ width: width(k), background: f ? "#fff" : k === "done" ? "var(--glow)" : special ? "rgba(255,255,255,.16)" : "rgba(255,255,255,.09)", color: f || k === "done" ? "#0b0d12" : "#fff", boxShadow: f ? "0 0 24px color-mix(in srgb, var(--glow) 50%, transparent)" : "none" }}
                  >
                    {label(k)}
                  </motion.button>
                );
              })}
            </div>
          ))}
        </div>
        <div className="mt-5 flex justify-center gap-7 text-[15px] text-white/55">
          <span className="flex items-center gap-2"><Glyph kind="square" size={22} />删除</span>
          <span className="flex items-center gap-2"><Glyph kind="triangle" size={22} />空格 / 选词</span>
          <span className="flex items-center gap-2"><Glyph kind="l1" size={22} /><Glyph kind="r1" size={22} />移动光标</span>
          <span className="flex items-center gap-2"><Glyph kind="options" size={22} />完成</span>
          <span className="flex items-center gap-2"><Glyph kind="circle" size={22} />关闭</span>
        </div>
      </div>
    </motion.div>
  );
}
