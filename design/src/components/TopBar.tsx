import { Search, Settings2, Bell, Moon, Hourglass, Download, WifiOff } from "lucide-react";
import { activeUser, useSystem } from "../lib/system";
import { useEffect, useState } from "react";
import { nightActive, PLAYED_TODAY, useSettings } from "../lib/settings";

export const TOP_ITEMS = ["games", "media", "search", "downloads", "notifications", "settings", "profile"] as const;
export type TopItem = (typeof TOP_ITEMS)[number];

function Clock() {
  const [t, setT] = useState(() => new Date());
  useEffect(() => {
    const i = setInterval(() => setT(new Date()), 15000);
    return () => clearInterval(i);
  }, []);
  return <span className="tabular text-[22px] font-light text-white/90">{t.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })}</span>;
}

/** PS5-style top bar: content switch on the left, system actions on the right. */
export function TopBar({ section, focus, visible = true, onPick }: { section: "games" | "media"; focus: TopItem | null; visible?: boolean; onPick?: (i: TopItem) => void }) {
  const sys = useSystem();
  const user = activeUser();
  const unread = sys.notices.filter((n) => !n.read).length;
  const dl = sys.downloads[0];
  const tab = (id: "games" | "media", label: string) => (
    <button
      onClick={() => onPick?.(id)}
      className="relative rounded-full px-5 py-2 text-[24px] transition-colors"
      style={{ color: section === id ? "#fff" : "rgba(255,255,255,.55)", fontWeight: section === id ? 600 : 400 }}
    >
      {label}
      {focus === id && <span className="focus-ring" style={{ ["--r" as string]: "999px", inset: -2 }} />}
    </button>
  );
  const icon = (id: TopItem, node: React.ReactNode) => (
    <button onClick={() => onPick?.(id)} className="relative flex h-[52px] w-[52px] items-center justify-center rounded-full text-white/90 hover:bg-white/10">
      {node}
      {focus === id && <span className="focus-ring" style={{ ["--r" as string]: "999px", inset: -4 }} />}
    </button>
  );
  return (
    <div
      className="absolute left-0 right-0 top-0 z-20 flex h-[110px] items-center justify-between px-[78px]"
      style={{ opacity: visible ? 1 : 0, transform: visible ? "none" : "translateY(-20px)", transition: "opacity 500ms ease, transform 500ms ease" }}
    >
      <div className="flex items-center gap-2">
        {tab("games", "游戏")}
        {tab("media", "影视")}
      </div>
      <div className="flex items-center gap-4">
        <StatusChips />
        {icon("search", <Search size={26} strokeWidth={1.8} />)}
        {icon(
          "downloads",
          <span className="relative flex items-center justify-center">
            {dl && !dl.paused && sys.online && (
              <svg width="44" height="44" className="absolute -rotate-90">
                <circle cx="22" cy="22" r="19" fill="none" stroke="rgba(255,255,255,.15)" strokeWidth="2.5" />
                <circle cx="22" cy="22" r="19" fill="none" stroke="var(--glow)" strokeWidth="2.5" strokeLinecap="round" strokeDasharray={119.4} strokeDashoffset={119.4 * (1 - dl.done)} />
              </svg>
            )}
            <Download size={22} strokeWidth={1.8} />
          </span>,
        )}
        {icon(
          "notifications",
          <span className="relative">
            <Bell size={24} strokeWidth={1.8} />
            {unread > 0 && <span className="absolute -right-2.5 -top-2 flex h-[20px] min-w-[20px] items-center justify-center rounded-full px-1 text-[12px] font-bold text-black" style={{ background: "var(--glow)" }}>{unread}</span>}
          </span>,
        )}
        {icon("settings", <Settings2 size={26} strokeWidth={1.8} />)}
        {icon(
          "profile",
          <span className="flex h-[44px] w-[44px] items-center justify-center rounded-full text-[18px] font-semibold" style={{ background: user.color }}>
            {user.name.slice(0, 1)}
          </span>,
        )}
        <span className="ml-3"><Clock /></span>
      </div>
    </div>
  );
}

function StatusChips() {
  const { s } = useSettings();
  const sys = useSystem();
  const night = nightActive(s);
  const limit = activeUser().child ? 60 : s.dailyLimit;
  return (
    <>
      {!sys.online && (
        <span className="mr-2 flex items-center gap-2 rounded-full bg-white/10 px-4 py-2 text-[16px] text-white/85 backdrop-blur">
          <WifiOff size={17} /> 离线
        </span>
      )}
      {limit > 0 && (
        <span className="mr-2 flex items-center gap-2 rounded-full bg-white/10 px-4 py-2 text-[16px] text-white/85 backdrop-blur">
          <Hourglass size={17} /> 今日剩余 {limit - PLAYED_TODAY} 分钟
        </span>
      )}
      {night && (
        <span className="mr-2 flex items-center gap-2 rounded-full bg-amber-200/15 px-4 py-2 text-[16px] text-amber-100/90 backdrop-blur">
          <Moon size={17} /> 夜间
        </span>
      )}
    </>
  );
}
