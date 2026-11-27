import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Plus, ShieldCheck } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { system, useSystem } from "../lib/system";
import { profile, GAMES } from "../data/games";
import type { Nav } from "../App";

/** 谁在玩？ — shown after boot and from 切换用户. */
export function UserSelect({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const users = sys.users;
  const [i, setI] = useState(Math.max(0, users.findIndex((u) => u.id === sys.user)));
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const count = users.length + 1;
  const level = useMemo(() => profile(GAMES).level, []);
  const motes = useMemo(() => Array.from({ length: 30 }, (_, k) => ({ x: (k * 41.3) % 100, d: 9 + (k % 6) * 1.5, delay: -(k * 1.7) % 12 })), []);

  const pick = () => {
    if (i === users.length) return (sfx.open(), setNaming(true));
    sfx.confirm();
    system.setUser(users[i].id);
    nav.go("home");
  };
  useActions((a) => {
    if (a === "left") i > 0 ? (sfx.move("left"), setI(i - 1)) : sfx.edge();
    if (a === "right") i < count - 1 ? (sfx.move("right"), setI(i + 1)) : sfx.edge();
    if (a === "confirm") pick();
  }, !naming);

  return (
    <div className="absolute inset-0 overflow-hidden" style={{ background: "radial-gradient(80% 70% at 50% 40%, color-mix(in srgb, var(--glow) 20%, #0b1222), #03050a 75%)" }}>
      {motes.map((m, k) => (
        <span key={k} className="absolute h-[2px] w-[2px] rounded-full bg-white/70" style={{ left: `${m.x}%`, bottom: -10, boxShadow: "0 0 8px #cfe0ff", animation: `rise ${m.d}s linear ${m.delay}s infinite` }} />
      ))}
      <motion.div initial={{ opacity: 0, y: -12 }} animate={{ opacity: 1, y: 0 }} className="absolute inset-x-0 top-[200px] text-center text-[44px] font-light tracking-wide">谁在玩？</motion.div>
      <div className="absolute inset-x-0 top-[360px] flex items-start justify-center gap-16">
        {[...users, null].map((u, k) => {
          const f = k === i;
          return (
            <motion.div key={u?.id ?? "add"} onClick={() => (setI(k), k === i && pick())} initial={{ opacity: 0, y: 30 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.1 + k * 0.07 }} className="flex w-[240px] cursor-pointer flex-col items-center">
              <motion.div animate={{ scale: f ? 1.12 : 1 }} transition={{ type: "spring", stiffness: 380, damping: 26 }} className="relative h-[200px] w-[200px]" style={{ ["--r" as string]: "999px" }}>
                <div className="flex h-full w-full items-center justify-center rounded-full text-[76px] font-semibold shadow-2xl" style={{ background: u ? u.color : "rgba(255,255,255,.08)", border: u ? "none" : "2px dashed rgba(255,255,255,.3)" }}>
                  {u ? u.name.slice(0, 1) : <Plus size={64} strokeWidth={1.4} />}
                </div>
                {u?.child && <span className="absolute bottom-2 right-2 flex h-[48px] w-[48px] items-center justify-center rounded-full bg-black/70 backdrop-blur"><ShieldCheck size={24} /></span>}
                {f && <span className="focus-ring pop" style={{ inset: -10 }} />}
              </motion.div>
              <div className="mt-8 text-[26px]" style={{ fontWeight: f ? 600 : 400, color: f ? "#fff" : "rgba(255,255,255,.65)" }}>{u ? u.name : "添加用户"}</div>
              <div className="mt-1.5 h-[22px] text-[16px] text-white/50">
                {u ? (u.id === "guest" ? "不保存进度与偏好" : u.child ? "家长控制 · 每日 1 小时 · 12+" : `奖杯等级 ${level} · ${u.last}`) : "最多 8 位用户"}
              </div>
            </motion.div>
          );
        })}
      </div>
      <div className="absolute inset-x-0 bottom-[150px] text-center text-[17px] text-white/45">每位用户拥有独立的奖杯展示、笔记、首页顺序与家长限制；游戏本体与下载共享</div>
      <HintBar items={[{ g: "dpad", label: "选择" }, { g: "cross", label: "进入" }]} />
      <AnimatePresence>
        {naming && (
          <Keyboard
            title="新用户名称"
            value={name}
            onChange={setName}
            placeholder="输入名称"
            zh
            onClose={() => setNaming(false)}
            onDone={(v) => {
              setNaming(false);
              if (!v.trim()) return;
              system.addUser(v.trim());
              nav.go("home");
            }}
          />
        )}
      </AnimatePresence>
    </div>
  );
}
