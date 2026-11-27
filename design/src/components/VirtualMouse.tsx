import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { MousePointer2 } from "lucide-react";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { HintBar } from "./Glyph";
import { Keyboard } from "./Keyboard";
import { toast } from "../lib/toast";
import { W, H } from "./Stage";

/**
 * Gamepad-driven virtual mouse for launchers and keyboard/mouse-only screens.
 * Left stick / arrows move with acceleration, ✕ clicks, □ right-clicks, ○ exits.
 */
export function VirtualMouse({ onExit, onLoggedIn, title = "Epic Games 启动器" }: { onExit: () => void; onLoggedIn: () => void; title?: string }) {
  const { s } = useSettings();
  const root = useRef<HTMLDivElement>(null);
  const [p, setP] = useState({ x: W / 2 + 160, y: H / 2 + 60 });
  const [hover, setHover] = useState<string | null>(null);
  const [ripple, setRipple] = useState(0);
  const [kb, setKb] = useState<null | "email" | "password">(null);
  const [email, setEmail] = useState("player@example.com");
  const [pass, setPass] = useState("");
  const [busy, setBusy] = useState(false);
  const pos = useRef(p);
  const held = useRef(new Set<string>());
  const since = useRef(0);

  useEffect(() => {
    const dn = (e: KeyboardEvent) => ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key) && held.current.add(e.key);
    const up = (e: KeyboardEvent) => held.current.delete(e.key);
    window.addEventListener("keydown", dn);
    window.addEventListener("keyup", up);
    let raf = 0;
    const loop = () => {
      let dx = 0;
      let dy = 0;
      if (!kb) {
        const k = held.current;
        if (k.has("ArrowLeft")) dx -= 1;
        if (k.has("ArrowRight")) dx += 1;
        if (k.has("ArrowUp")) dy -= 1;
        if (k.has("ArrowDown")) dy += 1;
        for (const pad of navigator.getGamepads?.() ?? []) {
          if (!pad) continue;
          const [ax = 0, ay = 0] = pad.axes;
          if (Math.hypot(ax, ay) > 0.15) (dx += ax), (dy += ay);
        }
      }
      if (dx || dy) {
        if (!since.current) since.current = performance.now();
        const accel = Math.min(2.6, 1 + (performance.now() - since.current) / 450);
        const v = s.virtualMouseSpeed * 1.5 * accel;
        const next = { x: Math.max(0, Math.min(W, pos.current.x + dx * v)), y: Math.max(0, Math.min(H, pos.current.y + dy * v)) };
        pos.current = next;
        setP(next);
        setHover(hit(next)?.dataset.vm ?? null);
      } else since.current = 0;
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("keydown", dn);
      window.removeEventListener("keyup", up);
    };
  }, [kb, s.virtualMouseSpeed]);

  function hit(pt: { x: number; y: number }) {
    const r = root.current?.getBoundingClientRect();
    if (!r) return null;
    const k = r.width / W;
    const el = document.elementFromPoint(r.left + pt.x * k, r.top + pt.y * k) as HTMLElement | null;
    return el?.closest<HTMLElement>("[data-vm]") ?? null;
  }

  const click = (id: string | null) => {
    setRipple((n) => n + 1);
    if (!id) return sfx.tick();
    sfx.confirm();
    if (id === "email" || id === "password") setKb(id);
    if (id === "later") onExit();
    if (id === "forgot") toast.push({ kind: "info", title: "将在启动器中打开找回密码", body: "原型示意" });
    if (id === "login") {
      setBusy(true);
      window.setTimeout(() => {
        setBusy(false);
        toast.push({ kind: "info", title: "登录成功", body: `${title} · 继续启动游戏` });
        onLoggedIn();
      }, 900);
    }
  };

  useActions((a) => {
    if (a === "confirm") click(hit(pos.current)?.dataset.vm ?? null);
    if (a === "square") (sfx.tick(), toast.push({ kind: "info", title: "右键", body: "已发送鼠标右键" }));
    if (a === "back") (sfx.back(), onExit());
  }, !kb);

  const field = (id: "email" | "password", label: string, value: string) => (
    <div data-vm={id} className="rounded-[8px] border px-4 py-3 text-[17px] transition-colors" style={{ borderColor: hover === id ? "#fff" : "rgba(255,255,255,.2)", background: "rgba(255,255,255,.04)" }}>
      <div className="text-[13px] text-white/45">{label}</div>
      <div className="mt-0.5 h-[24px]">{id === "password" ? "•".repeat(value.length) || <span className="text-white/30">点击输入</span> : value}</div>
    </div>
  );
  const btn = (id: string, label: string, cls: string) => (
    <div data-vm={id} className={`flex items-center justify-center rounded-[8px] transition-all ${cls}`} style={{ outline: hover === id ? "2px solid #fff" : "none", outlineOffset: 2, filter: hover === id ? "brightness(1.15)" : "none" }}>
      {label}
    </div>
  );

  return (
    <div ref={root} className="absolute inset-0 z-[60] cursor-none overflow-hidden bg-black/75">
      {/* Generic launcher window mock (not a brand reproduction) */}
      <div className="absolute left-1/2 top-1/2 h-[680px] w-[1120px] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[10px] border border-white/10 bg-[#121316] shadow-2xl">
        <div className="flex h-[40px] items-center justify-between bg-[#1b1c20] px-4 text-[14px] text-white/70">
          <span className="flex items-center gap-2"><span className="h-4 w-4 rounded-[3px] bg-white/80" />{title}</span>
          <span className="flex gap-4 text-white/40"><span>—</span><span>☐</span><span>✕</span></span>
        </div>
        <div className="flex h-[640px]">
          <div className="w-[220px] space-y-1 bg-[#18191d] p-4 text-[15px] text-white/45">
            {["商城", "库", "好友", "设置"].map((x) => <div key={x} className="rounded px-3 py-2">{x}</div>)}
          </div>
          <div className="flex flex-1 items-center justify-center">
            <div className="w-[420px]">
              <div className="text-[26px] font-semibold">登录以继续</div>
              <div className="mt-1 text-[15px] text-white/50">启动此游戏需要登录启动器账号</div>
              <div className="mt-6 space-y-3">
                {field("email", "邮箱", email)}
                {field("password", "密码", pass)}
              </div>
              {btn("login", busy ? "正在登录…" : "登录", "mt-6 h-[50px] bg-[#0078f2] text-[17px] font-semibold")}
              <div className="mt-4 flex justify-between text-[15px]">
                {btn("forgot", "忘记密码", "px-2 py-1 text-white/60")}
                {btn("later", "稍后再说", "px-2 py-1 text-white/60")}
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Cursor */}
      <div className="pointer-events-none absolute z-10" style={{ left: p.x, top: p.y, transform: "translate(-50%,-50%)" }}>
        <AnimatePresence>
          <motion.span key={ripple} className="absolute left-1/2 top-1/2 h-[44px] w-[44px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white" initial={{ scale: 0.6, opacity: 0.9 }} animate={{ scale: 1.8, opacity: 0 }} transition={{ duration: 0.45 }} />
        </AnimatePresence>
        <motion.span animate={{ width: hover ? 46 : 32, height: hover ? 46 : 32, backgroundColor: hover ? "rgba(255,255,255,.22)" : "rgba(255,255,255,0)" }} transition={{ type: "spring", stiffness: 500, damping: 30 }} className="block rounded-full border-[2.5px] border-white shadow-[0_0_0_1px_rgba(0,0,0,.5),0_0_18px_color-mix(in_srgb,var(--glow)_70%,transparent)]" />
        <span className="absolute left-1/2 top-1/2 h-[6px] w-[6px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-white" />
      </div>
      <div className="absolute left-1/2 top-[40px] flex -translate-x-1/2 items-center gap-2.5 rounded-full bg-white/10 px-5 py-2 text-[16px] backdrop-blur">
        <MousePointer2 size={17} /> 虚拟鼠标 · 速度 {s.virtualMouseSpeed}
      </div>
      {!kb && <HintBar items={[{ g: "dpad", label: "左摇杆 移动" }, { g: "cross", label: "左键" }, { g: "square", label: "右键" }, { g: "circle", label: "退出鼠标模式" }]} />}
      <AnimatePresence>
        {kb && (
          <Keyboard
            title={kb === "email" ? "邮箱" : "密码"}
            value={kb === "email" ? email : pass}
            secure={kb === "password"}
            onChange={kb === "email" ? setEmail : setPass}
            onDone={() => setKb(null)}
            onClose={() => setKb(null)}
          />
        )}
      </AnimatePresence>
    </div>
  );
}
