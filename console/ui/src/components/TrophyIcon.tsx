import type { TrophyDisplayTier } from "../lib/bridge";
import trophyPlatinum from "../assets/ps5/trophy-platinum.png";
import trophyGold from "../assets/ps5/trophy-gold.png";
import trophySilver from "../assets/ps5/trophy-silver.png";
import trophyBronze from "../assets/ps5/trophy-bronze.png";
import trophyHidden from "../assets/ps5/trophy-hidden.png";
import level1 from "../assets/ps5/level-1.png";
import level2 from "../assets/ps5/level-2.webp";
import level3 from "../assets/ps5/level-3.png";
import level4 from "../assets/ps5/level-4.png";
import level5 from "../assets/ps5/level-5.png";
import level6 from "../assets/ps5/level-6.png";
import level7 from "../assets/ps5/level-7.png";
import level8 from "../assets/ps5/level-8.png";
import level9 from "../assets/ps5/level-9.png";
import level10 from "../assets/ps5/level-10.png";
import rarityCommon from "../assets/ps5/rarity-common.svg";
import rarityRare from "../assets/ps5/rarity-rare.svg";
import rarityVeryRare from "../assets/ps5/rarity-very-rare.svg";
import rarityUltraRare from "../assets/ps5/rarity-ultra-rare.svg";

const TROPHY_SRC: Record<TrophyDisplayTier, string> = {
  platinum: trophyPlatinum,
  gold: trophyGold,
  silver: trophySilver,
  bronze: trophyBronze,
};

const TROPHY_GLOW: Record<TrophyDisplayTier, string> = {
  platinum: "rgba(105, 195, 255, 0.88)",
  gold: "rgba(255, 196, 72, 0.68)",
  silver: "rgba(205, 222, 245, 0.58)",
  bronze: "rgba(226, 136, 84, 0.58)",
};

/**
 * Official PS5 3D Trophy Icon (Platinum / Gold / Silver / Bronze / Hidden).
 */
export function TrophyIcon({
  tier,
  size = 40,
  dim = false,
  glow = false,
  hidden = false,
  className = "",
}: {
  tier: TrophyDisplayTier;
  size?: number;
  dim?: boolean;
  glow?: boolean;
  hidden?: boolean;
  className?: string;
}) {
  const src = hidden ? trophyHidden : TROPHY_SRC[tier];
  const filters: string[] = [];
  if (dim && !hidden) {
    filters.push("grayscale(0.55) brightness(0.62)");
  }
  if (hidden) {
    filters.push("drop-shadow(0 0 6px rgba(255,255,255,0.2))");
  } else if (glow && !dim) {
    const r = Math.max(4, Math.round(size / 6));
    const shadowY = Math.max(2, Math.round(size / 22));
    const shadowBlur = Math.max(4, Math.round(size / 10));
    filters.push(`drop-shadow(0 0 ${r}px ${TROPHY_GLOW[tier]})`);
    filters.push(`drop-shadow(0 ${shadowY}px ${shadowBlur}px rgba(0,0,0,0.52))`);
  }

  return (
    <img
      src={src}
      alt={hidden ? "隐藏奖杯" : TIER_NAME[tier]}
      width={size}
      height={size}
      draggable={false}
      decoding="async"
      className={`flex-none select-none object-contain ${className}`}
      style={{
        width: size,
        height: size,
        opacity: dim ? (hidden ? 0.82 : 0.42) : 1,
        filter: filters.length > 0 ? filters.join(" ") : undefined,
      }}
    />
  );
}

/**
 * Minimal PS5 monochrome white trophy silhouette for aggregate unlocked trophy counts.
 */
export function UnlockedTrophyIcon({ size = 36, glow = false }: { size?: number; glow?: boolean }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      aria-label="已解锁奖杯"
      className="flex-none overflow-visible"
      style={{
        filter: glow ? `drop-shadow(0 0 ${Math.max(5, Math.round(size / 4))}px rgba(205,230,255,0.58))` : undefined,
      }}
    >
      <path
        fill="#ffffff"
        d="M20 10h24v3h8.5c1.4 0 2.5 1.1 2.5 2.5 0 9.6-4.7 16.9-12.5 20.1-1.9 3.6-4.5 6.3-7.5 7.4v10.2c2.8 1.5 5.6 3.5 7.2 5.8H21.8c1.6-2.3 4.4-4.3 7.2-5.8V43c-3-1.1-5.6-3.8-7.5-7.4C13.7 32.4 9 25.1 9 15.5 9 14.1 10.1 13 11.5 13H20v-3zm-6.5 7c.3 6.2 2.9 11 7.2 13.7-.5-2.9-.7-6.1-.7-9.7v-4h-6.5zm37 0H44v4c0 3.6-.2 6.8-.7 9.7 4.3-2.7 6.9-7.5 7.2-13.7z"
      />
    </svg>
  );
}

export function trophyLevelTier(level: number): TrophyDisplayTier {
  if (level >= 999) return "platinum";
  if (level >= 600) return "gold";
  if (level >= 300) return "silver";
  return "bronze";
}

function levelBadgeSrc(level: number): string {
  if (level >= 999) return level10;
  if (level >= 800) return level9;
  if (level >= 700) return level8;
  if (level >= 600) return level7;
  if (level >= 500) return level6;
  if (level >= 400) return level5;
  if (level >= 300) return level4;
  if (level >= 200) return level3;
  if (level >= 100) return level2;
  return level1;
}

/**
 * Official 10-stage PS5 Trophy Level Emblem (Bronze 1-299, Silver 300-599, Gold 600-998, Platinum 999).
 */
export function TrophyLevelBadge({
  level,
  size = 48,
  glow = false,
  className = "",
}: {
  level: number;
  size?: number;
  glow?: boolean;
  className?: string;
}) {
  const tier = trophyLevelTier(level);
  return (
    <img
      src={levelBadgeSrc(level)}
      alt={`奖杯等级 ${level}`}
      width={size}
      height={size}
      draggable={false}
      decoding="async"
      className={`flex-none select-none object-contain ${className}`}
      style={{
        width: size,
        height: size,
        filter: glow
          ? `drop-shadow(0 0 ${Math.max(4, Math.round(size / 5))}px ${TROPHY_GLOW[tier]}) drop-shadow(0 4px 10px rgba(0,0,0,0.48))`
          : "drop-shadow(0 3px 8px rgba(0,0,0,0.42))",
      }}
    />
  );
}

/**
 * Official PS5 4-tier Rarity Pyramid Icon (Common / Rare / Very Rare / Ultra Rare).
 */
export function RarityIcon({
  percent,
  size = 16,
  className = "",
}: {
  percent: number | null | undefined;
  size?: number;
  className?: string;
}) {
  const r = percent ?? 100;
  const src = r < 5 ? rarityUltraRare : r < 15 ? rarityVeryRare : r < 40 ? rarityRare : rarityCommon;
  return (
    <img
      src={src}
      alt={rarityLabel(r)}
      width={size}
      height={size}
      draggable={false}
      decoding="async"
      className={`flex-none select-none object-contain ${className}`}
      style={{ width: size, height: size }}
    />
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
