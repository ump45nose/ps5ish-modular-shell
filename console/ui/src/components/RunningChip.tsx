import { useEffect, useState } from "react";
import { BatteryCharging, BatteryFull, BatteryLow, BatteryMedium, Gamepad2 } from "lucide-react";
import { SmartImg } from "./SmartImg";
import { api, formatBattery, useAppSnapshot, type GameView } from "../lib/bridge";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";

/**
 * Compact top-bar pill showing the background running game B when the user is viewing
 * another screen or a different game A. Clicking focuses/returns to game B.
 */
export function RunningChip({
  game,
  focused = false,
  onClick,
}: {
  game: GameView;
  focused?: boolean;
  onClick?: () => void;
}) {
  const handleActivate = () => {
    if (onClick) {
      onClick();
      return;
    }
    sfx.confirm();
    void api
      .sessionFocusGame()
      .then((res) => {
        if (res.data.status === "focused") {
          void api.presentationSetMode("game_foreground").catch(() => {});
        } else {
          toast.push({ kind: "info", title: "请切换到游戏窗口", body: `${game.title} 正在后台运行` });
        }
      })
      .catch(() => {});
  };

  return (
    <button
      onClick={handleActivate}
      className="blur-surface flex h-[60px] max-w-[360px] items-center gap-3 rounded-full border border-white/10 pl-1.5 pr-5 text-left transition-colors"
      style={{
        background: focused ? "#ffffff" : "rgba(12,14,20,0.52)",
        color: focused ? "#0a0c11" : "#ffffff",
        boxShadow: focused ? "var(--ring-focus)" : undefined,
      }}
    >
      <SmartImg
        srcs={[game.media.cover, game.media.hero]}
        alt={game.title}
        className="h-[46px] w-[46px] flex-none rounded-full object-cover"
        fallback={
          <span className="flex h-[46px] w-[46px] flex-none items-center justify-center rounded-full bg-white/12">
            <Gamepad2 size={20} />
          </span>
        }
      />
      <div className="min-w-0 leading-tight">
        <div className="truncate text-[19px] font-medium">{game.title}</div>
        <div
          className="mt-0.5 flex items-center gap-1.5 truncate text-[15px]"
          style={{ color: focused ? "rgba(10,12,17,0.65)" : "var(--dim)" }}
        >
          <span
            className="ms-live-dot"
            style={{
              width: 7,
              height: 7,
              background: focused ? "#0a0c11" : "#6ee7b7",
            }}
          />
          <span>游戏中 · 回到游戏</span>
        </div>
      </div>
    </button>
  );
}

/** Shared TV status cluster: primary controller battery + 24h tabular clock. */
export function StatusCluster() {
  const snapshot = useAppSnapshot();
  const [now, setNow] = useState(() => new Date());

  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), 15_000);
    return () => window.clearInterval(id);
  }, []);

  const primaryPad = snapshot.controllers
    .filter((c) => c.connected)
    .sort((a, b) => a.playerSlot - b.playerSlot)[0];
  const bat = primaryPad ? formatBattery(primaryPad.battery) : null;

  return (
    <div className="flex items-center gap-3 text-white/85">
      {primaryPad && bat && (
        <span
          className="flex items-center gap-1.5 text-[18px] text-[color:var(--dim)]"
          title={`${primaryPad.playerSlot}P ${primaryPad.name} · ${bat.text}`}
        >
          {primaryPad.battery.kind === "level" && primaryPad.battery.level === "wired" ? (
            <BatteryCharging size={22} />
          ) : bat.pct !== null && bat.pct <= 25 ? (
            <BatteryLow size={22} className="text-amber-300" />
          ) : bat.pct !== null && bat.pct >= 80 ? (
            <BatteryFull size={22} />
          ) : (
            <BatteryMedium size={22} />
          )}
        </span>
      )}
      <span className="tabular ml-1 text-[26px] font-light tracking-wide text-white/92">
        {now.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })}
      </span>
    </div>
  );
}
