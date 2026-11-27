import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Moon, Power as PowerIcon, RotateCcw, Users, MonitorCog } from "lucide-react";
import { Dialog, Menu } from "./Dialog";
import { useActions } from "../lib/input";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { system, useSystem } from "../lib/system";
import type { Nav } from "../App";

/** Small power window (PS5 style): sleep is first and default. */
export function PowerMenu({ nav, onClose }: { nav: Nav; onClose: () => void }) {
  const { s } = useSettings();
  const sys = useSystem();
  const [confirm, setConfirm] = useState<null | "off" | "restarting" | "desktop">(null);
  const running = sys.session?.game;
  const go = (p: "off" | "restarting") => {
    if (running && !confirm) return setConfirm(p);
    onClose();
    system.close();
    system.power(p);
  };
  const items = [
    { label: "进入睡眠模式", hint: s.powerDefault === "sleep" ? "默认" : undefined, icon: Moon, run: () => (onClose(), system.power("sleeping")) },
    { label: "关闭电源", hint: s.powerDefault === "off" ? "默认" : undefined, icon: PowerIcon, run: () => go("off") },
    { label: "重新启动", icon: RotateCcw, run: () => go("restarting") },
    { label: "切换用户", icon: Users, run: () => (onClose(), nav.go("users")) },
    { label: "维护：退出到 Windows 桌面", icon: MonitorCog, run: () => setConfirm("desktop") },
  ];
  const order = s.powerDefault === "off" ? [items[1], items[0], ...items.slice(2)] : items;
  return (
    <>
      <div className="absolute inset-0 z-[71] bg-black/30" onClick={onClose} />
      {!confirm && (
        <Menu
          title="电源"
          style={{ right: 96, bottom: 150, width: 440, zIndex: 72 }}
          onClose={onClose}
          items={order.map((it) => ({ label: it.label, hint: it.hint, run: it.run }))}
        />
      )}
      <AnimatePresence>
        {(confirm === "off" || confirm === "restarting") && running && (
          <Dialog key="run" title={`《${running.name}》仍在运行`} body={confirm === "off" ? "关闭电源会结束游戏，未保存的进度可能会丢失。建议改为睡眠，下次可直接继续。" : "重新启动会结束游戏，未保存的进度可能会丢失。"} buttons={[{ label: "改为进入睡眠", tone: "primary", run: () => (onClose(), system.power("sleeping")) }, { label: confirm === "off" ? "仍然关闭电源" : "仍然重新启动", tone: "danger", run: () => go(confirm) }, { label: "取消", run: () => setConfirm(null) }]} onCancel={() => setConfirm(null)} />
        )}
        {confirm === "desktop" && (
          <Dialog key="desk" title="退出到 Windows 桌面？" body="仅用于维护和排查问题。运行中的游戏和下载会继续；下次开机仍会直接进入本界面。" buttons={[{ label: "退出到桌面", tone: "danger", delay: 3000, run: () => (onClose(), system.power("desktop")) }, { label: "取消", run: () => setConfirm(null) }]} initial={1} onCancel={() => setConfirm(null)} />
        )}
      </AnimatePresence>
    </>
  );
}

/** Full-screen power states: sleep / shutdown / restart / maintenance desktop. */
export function PowerOverlay({ nav }: { nav: Nav }) {
  const sys = useSystem();
  const p = sys.power;
  const [stage, setStage] = useState<"enter" | "idle" | "wake">("enter");
  useEffect(() => {
    setStage("enter");
    if (p === "on") return;
    const t = setTimeout(() => {
      if (p === "restarting") {
        system.power("on");
        nav.go("boot");
      } else setStage("idle");
    }, p === "desktop" ? 400 : 1600);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p]);
  useActions(() => {
    if (stage !== "idle") return;
    if (p === "sleeping") {
      setStage("wake");
      window.setTimeout(() => {
        system.power("on");
        sfx.confirm();
      }, 900);
    } else if (p === "off") {
      system.power("on");
      nav.go("boot");
    } else if (p === "desktop") {
      system.power("on");
      sfx.confirm();
    }
  }, p !== "on");
  if (p === "on") return null;
  return (
    <motion.div className="absolute inset-0 z-[95] overflow-hidden" initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.6 }}>
      {p === "desktop" ? (
        <div className="absolute inset-0" style={{ background: "radial-gradient(120% 100% at 30% 20%, #1e3a6e, #0a1630 60%, #050b18)" }}>
          <div className="absolute left-8 top-8 flex w-[92px] flex-col items-center gap-2 text-center text-[13px]">
            <span className="flex h-[56px] w-[56px] items-center justify-center rounded-[12px] bg-white/15">◈</span>返回 Modular Shell
          </div>
          <div className="absolute inset-x-0 bottom-0 h-[48px] bg-black/50 backdrop-blur" />
          <div className="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-[18px] bg-black/50 px-8 py-6 text-center backdrop-blur">
            <div className="text-[22px]">已退出到 Windows 桌面（维护模式）</div>
            <div className="mt-2 text-[16px] text-white/60">原型：按任意键返回 · 正式版可用桌面快捷方式或手柄主页键返回</div>
          </div>
        </div>
      ) : (
        <div className="absolute inset-0 bg-black">
          <AnimatePresence mode="wait">
            {stage === "enter" && (
              <motion.div key="e" exit={{ opacity: 0 }} className="absolute inset-0 flex flex-col items-center justify-center gap-6">
                <span className="h-[6px] w-[120px] rounded-full" style={{ background: p === "sleeping" ? "#ff9a3c" : "#fff", boxShadow: p === "sleeping" ? "0 0 24px #ff9a3c" : "0 0 18px #fff", animation: "rec 1.4s infinite" }} />
                <div className="text-[24px] font-light text-white/80">{p === "sleeping" ? "正在进入睡眠模式…" : p === "off" ? "正在关闭电源…" : "正在重新启动…"}</div>
                {p === "sleeping" && <div className="text-[16px] text-white/45">下载会在睡眠中继续 · 游戏进程保持挂起</div>}
              </motion.div>
            )}
            {stage === "idle" && (
              <motion.div key="i" initial={{ opacity: 0 }} animate={{ opacity: [0, 1, 1, 0] }} transition={{ duration: 5, times: [0, 0.15, 0.7, 1] }} className="absolute inset-x-0 bottom-[90px] text-center text-[17px] text-white/40">
                {p === "sleeping" ? "按手柄主页键唤醒" : "已关机 · 原型：按任意键开机"}
              </motion.div>
            )}
            {stage === "wake" && (
              <motion.div key="w" initial={{ opacity: 0, scale: 0.95 }} animate={{ opacity: 1, scale: 1 }} className="absolute inset-0 flex items-center justify-center text-[36px] font-light tracking-[0.4em]">
                MODULAR SHELL
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      )}
    </motion.div>
  );
}
