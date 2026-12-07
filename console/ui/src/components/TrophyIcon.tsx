import { useId } from "react";
import type { TrophyDisplayTier } from "../lib/bridge";

const STOPS: Record<TrophyDisplayTier, [string, string, string]> = {
  platinum: ["#ffffff", "#bcd2f3", "#6f93cc"],
  gold: ["#fff1bf", "#e2b04a", "#9a6418"],
  silver: ["#ffffff", "#c9d0d9", "#7d8794"],
  bronze: ["#ffd3ad", "#c57c4b", "#7a3f22"],
};

/** Original flat-vector trophy cup; tier colours follow the console theme. */
export function TrophyIcon({
  tier,
  size = 40,
  dim = false,
  glow = false,
}: {
  tier: TrophyDisplayTier;
  size?: number;
  dim?: boolean;
  glow?: boolean;
}) {
  const id = useId().replace(/:/g, "");
  const [a, b, c] = STOPS[tier];
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 48 48"
      className="flex-none"
      style={{
        opacity: dim ? 0.35 : 1,
        filter: glow
          ? `drop-shadow(0 0 ${size / 5}px ${tier === "platinum" ? "rgba(160,200,255,.8)" : "rgba(255,220,140,.6)"})`
          : undefined,
      }}
    >
      <defs>
        <linearGradient id={`g${id}`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor={a} />
          <stop offset="0.5" stopColor={b} />
          <stop offset="1" stopColor={c} />
        </linearGradient>
      </defs>
      <g fill={`url(#g${id})`}>
        <path d="M15 7.5h18v9.5c0 5.6-4 10-9 10s-9-4.4-9-10V7.5Z" />
        <rect x="22" y="26" width="4" height="6.5" />
        <path d="M17 32.5h14l1.6 5H15.4l1.6-5Z" />
        <rect x="13" y="38.5" width="22" height="3.5" rx="1" />
      </g>
      <g fill="none" stroke={`url(#g${id})`} strokeWidth="2.6" strokeLinecap="round">
        <path d="M15 10.5H9.8c0 5.4 2.4 9 6.2 10" />
        <path d="M33 10.5h5.2c0 5.4-2.4 9-6.2 10" />
      </g>
      <path
        d="M18.5 9.5h3c-.3 5 .3 10.4 2.4 14.6-3.6-1.4-5.6-7.6-5.4-14.6Z"
        fill="#fff"
        opacity={0.38}
      />
    </svg>
  );
}

export const TIER_NAME: Record<TrophyDisplayTier, string> = {
  platinum: "白金奖杯",
  gold: "金奖杯",
  silver: "银奖杯",
  bronze: "铜奖杯",
};

export function rarityLabel(r: number) {
  return r < 5 ? "极为稀有" : r < 15 ? "非常稀有" : r < 40 ? "稀有" : "普通";
}
