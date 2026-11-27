import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Check, Keyboard as KbIcon, Hourglass, MonitorX } from "lucide-react";
import { SmartImg } from "./SmartImg";
import { PerfOverlay } from "./PerfOverlay";
import { VirtualMouse } from "./VirtualMouse";
import { Dialog } from "./Dialog";
import { Glyph } from "./Glyph";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { PLAYED_TODAY, useSettings } from "../lib/settings";
import { system, useSystem, type Session } from "../lib/system";
import { SOURCE_NAME } from "../data/games";
import type { Nav } from "../App";

const LAUNCHER_NAME = { epic: "Epic Games 启动器", xbox: "Xbox 应用" } as const;

/** Running-game layer: launch hand-off, launcher transition, failures, and the (mock) game screen. */
export function GameView({ session, nav }: { session: Session; nav: Nav }) {
  const { s } = useSettings();
  const sys = useSystem();
  const g = session.game;
  const launcher = g.source === "epic" || g.source === "xbox" ? LAUNCHER_NAME[g.source] : null;
  const [step, setStep] = useState(0);
  const [hint, setHint] = useState(true);

  useEffect(() => {
    if (session.phase === "launching") {
      const t = setTimeout(() => (sys.failNext === "crash" ? (system.failNext(null), system.phase("failed")) : system.phase("running")), 2200);
      return () => clearTimeout(t);
    }
    if (session.phase === "launcher") {
      setStep(0);
      const t1 = setTimeout(() => setStep(1), 1100);
      const t2 = setTimeout(() => {
        if (sys.failNext === "login") return system.phase("launcher-login");
        setStep(2);
      }, 2400);
      const t3 = setTimeout(() => sys.failNext !== "login" && system.phase(sys.failNext === "crash" ? "failed" : "running"), 3500);
      return () => [t1, t2, t3].forEach(clearTimeout);
    }
    if (session.phase === "running") {
      setHint(true);
      const t = setTimeout(() => setHint(false), 4000);
      return () => clearTimeout(t);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.phase]);

  // Inside the game the shell only listens for focus recovery; everything else belongs to the game.
  useActions((a) => {
    if (a === "quick" || a === "power") return false;
    if (session.focusLost && a === "confirm") (sfx.confirm(), system.focusLost(false));
  });

  const recSecs = session.recording ? Math.floor((Date.now() - session.recording) / 1000) : 0;
  const [, force] = useState(0);
  useEffect(() => {
    if (!session.recording) return;
    const t = setInterval(() => force((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, [session.recording]);

  return (
    <div className="absolute inset-0 z-40 bg-black">
      {session.phase === "running" ? (
        <>
          <SmartImg srcs={[g.screens[1], g.screens[0], g.hero[0]]} className="absolute inset-0 h-full w-full object-cover" />
          <div className="absolute bottom-4 right-6 text-[13px] text-white/30">游戏画面示意</div>
          <PerfOverlay level={s.perfOverlay} />
          {session.recording && (
            <div className="absolute right-[28px] top-[28px] flex items-center gap-2.5 rounded-full bg-black/60 px-4 py-2 text-[16px] backdrop-blur">
              <span className="h-3 w-3 rounded-full bg-red-500" style={{ animation: "rec 1.2s infinite" }} />
              <span className="tabular">REC {Math.floor(recSecs / 60)}:{String(recSecs % 60).padStart(2, "0")}</span>
            </div>
          )}
          <AnimatePresence>
            {hint && !session.focusLost && (
              <motion.div initial={{ opacity: 0, y: -10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} className="absolute left-1/2 top-[36px] flex -translate-x-1/2 items-center gap-3 rounded-full bg-black/60 px-5 py-2.5 text-[16px] backdrop-blur">
                <span className="rounded-md border border-white/70 px-1.5 text-[13px] font-semibold">主页</span> 打开控制中心 · 回到主页或关闭游戏
              </motion.div>
            )}
          </AnimatePresence>
          <AnimatePresence>
            {session.focusLost && (
              <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="absolute inset-0 flex items-center justify-center bg-black/55 backdrop-blur-sm">
                <div className="flex w-[640px] items-center gap-6 rounded-[24px] border border-white/10 bg-[#141822]/95 p-8">
                  <MonitorX size={52} className="flex-none text-amber-300" />
                  <div>
                    <div className="text-[24px] font-semibold">游戏窗口不在前台</div>
                    <div className="mt-1.5 text-[17px] text-white/60">可能被其他程序弹窗遮挡。手柄输入暂停发送给游戏。</div>
                    <div className="mt-4 flex items-center gap-2 text-[17px]"><Glyph kind="cross" size={24} /> 切回游戏</div>
                  </div>
                </div>
              </motion.div>
            )}
          </AnimatePresence>
        </>
      ) : (
        <>
          <motion.div className="absolute inset-0" initial={{ opacity: 0.55, scale: 1.05 }} animate={{ opacity: 0.32, scale: 1 }} transition={{ duration: 2 }}>
            <SmartImg srcs={g.hero} className="h-full w-full object-cover blur-[6px]" />
          </motion.div>
          <div className="absolute inset-0 flex flex-col items-center justify-center">
            <motion.div initial={{ scale: 0.6, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} transition={{ duration: 0.6, ease: [0.2, 0.7, 0.2, 1] }}>
              <SmartImg srcs={g.cover} className="h-[220px] w-[220px] rounded-[30px] object-cover shadow-2xl" style={{ objectPosition: "50% 22%" }} />
            </motion.div>
            <div className="mt-10 text-[30px] font-medium">{g.name}</div>
            {session.phase === "launching" && (
              <div className="mt-5 flex items-center gap-3 text-[19px] text-white/65">
                <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" />
                正在启动 · {SOURCE_NAME[g.source]}
              </div>
            )}
            {session.phase === "launcher" && launcher && (
              <div className="mt-8 w-[520px] space-y-3">
                {[`启动 ${launcher}`, "等待启动器就绪", "启动游戏"].map((label, i) => (
                  <div key={label} className="flex items-center gap-4 rounded-[14px] px-5 py-3.5 text-[18px]" style={{ background: i === step ? "rgba(255,255,255,.12)" : "rgba(255,255,255,.04)", color: i <= step ? "#fff" : "rgba(255,255,255,.4)" }}>
                    {i < step ? <Check size={20} className="text-emerald-300" /> : i === step ? <span className="h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-white" /> : <span className="h-4 w-4 rounded-full border-2 border-white/20" />}
                    {label}
                  </div>
                ))}
                <div className="pt-2 text-center text-[15px] text-white/45">启动器窗口会被暂时遮挡，游戏开始后自动隐藏</div>
              </div>
            )}
            <div className="mt-6 flex flex-col items-center gap-2">
              {g.needsKbm && <div className="flex items-center gap-2 rounded-full bg-white/10 px-4 py-1.5 text-[16px] text-white/80"><KbIcon size={17} /> 此游戏需要键盘和鼠标</div>}
              {s.dailyLimit > 0 && <div className="flex items-center gap-2 rounded-full bg-amber-200/15 px-4 py-1.5 text-[16px] text-amber-100/90"><Hourglass size={16} /> 今日剩余 {s.dailyLimit - PLAYED_TODAY} 分钟 · 到时提醒，不强制结束</div>}
            </div>
          </div>
        </>
      )}

      <AnimatePresence>
        {session.phase === "launcher-login" && (
          <Dialog
            key="login"
            title={`${launcher ?? "启动器"}需要登录`}
            body="启动器会话已过期，游戏无法启动。可以用虚拟鼠标在启动器里完成登录，完成后自动继续。"
            buttons={[
              { label: "使用虚拟鼠标登录", tone: "primary", run: () => system.phase("mouse") },
              { label: "重试", run: () => (system.failNext(null), system.phase("launcher")) },
              { label: "返回主页", run: () => (system.close(), system.failNext(null)) },
            ]}
            onCancel={() => (system.close(), system.failNext(null))}
          />
        )}
        {session.phase === "failed" && (
          <Dialog
            key="failed"
            title="游戏未能启动"
            body={<>《{g.name}》的进程启动后立即退出（错误代码 0xc0000142）。<br />可以重试，或在游戏配置中调整启动参数和兼容选项。</>}
            buttons={[
              { label: "重试", tone: "primary", run: () => system.phase("launching") },
              { label: "打开游戏配置", run: () => (system.close(), nav.go("config", { game: g })) },
              { label: "返回主页", run: () => system.close() },
            ]}
            onCancel={() => system.close()}
          />
        )}
      </AnimatePresence>
      {session.phase === "mouse" && <VirtualMouse title={launcher ?? "启动器"} onExit={() => system.phase("launcher-login")} onLoggedIn={() => (system.failNext(null), system.phase("launcher"))} />}
    </div>
  );
}
