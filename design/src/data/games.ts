import raw from "./steam.json";

export type Tier = "platinum" | "gold" | "silver" | "bronze";

export interface Trophy {
  id: string;
  name: string;
  icon?: string;
  tier: Tier;
  rarity: number;
  earned: boolean;
  date?: string;
  hidden?: boolean;
}

export interface Movie { name: string; hls: string; thumb: string }

export interface Game {
  appid: number;
  name: string;
  short: string;
  developer: string;
  genres: string[];
  release: string;
  cover: string[];
  hero: string[];
  logo: string | null;
  screens: string[];
  movies: Movie[];
  achTotal: number;
  earned: number;
  tiers: Record<Tier, { earned: number; total: number }>;
  trophies: Trophy[];
  installed: boolean;
  favorite: boolean;
  hours: number;
  lastPlayed: string;
  lastPlayedRank: number;
  theme: { title: string; source: string; tracks: string[] };
  tone: number; // root frequency for the ambient pad
  week: number[];
}

const CDN = "https://cdn.cloudflare.steamstatic.com/steam/apps";

// Library state mirrors the owner's real Playnite notes where they exist (BF6 43/53, Ronin 45/51, CK3 130/…).
const EXTRA: Record<number, Partial<Game> & { earned: number; hours: number; last: string; rank: number; themeTitle: string; source?: string }> = {
  2807960: { earned: 43, hours: 126, last: "今天", rank: 0, themeTitle: "Battlefield 6 · Main Theme", installed: true, favorite: true },
  1340990: { earned: 45, hours: 88, last: "昨天", rank: 1, themeTitle: "Rise of the Ronin · 浪人之路", installed: true, favorite: true },
  3450310: { earned: 0, hours: 41, last: "2 天前", rank: 2, themeTitle: "Europa Universalis V · Main Menu", source: "本地官方原声 · 已安装游戏目录", installed: true },
  2868840: { earned: 0, hours: 12, last: "3 天前", rank: 3, themeTitle: "Slay the Spire 2 · Title", installed: true },
  1158310: { earned: 130, hours: 412, last: "5 天前", rank: 4, themeTitle: "Crusader Kings III · Main Theme", installed: true, favorite: true },
  529340: { earned: 24, hours: 97, last: "1 周前", rank: 5, themeTitle: "Victoria 3 · Main Menu", source: "本地官方原声 · 已安装游戏目录", installed: true },
  2215430: { earned: 76, hours: 64, last: "1 周前", rank: 6, themeTitle: "Ghost of Tsushima · 境井仁", installed: true, favorite: true },
  1245620: { earned: 42, hours: 168, last: "2 周前", rank: 7, themeTitle: "ELDEN RING · Main Theme", installed: true, favorite: true },
  2358720: { earned: 61, hours: 73, last: "3 周前", rank: 8, themeTitle: "黑神话：悟空 · 云宫迅音", installed: true },
  1086940: { earned: 31, hours: 152, last: "1 个月前", rank: 9, themeTitle: "Baldur's Gate 3 · Main Theme", installed: false, favorite: true },
  1593500: { earned: 37, hours: 46, last: "1 个月前", rank: 10, themeTitle: "God of War · Main Theme", installed: false },
  1030300: { earned: 18, hours: 22, last: "1 个月前", rank: 11, themeTitle: "Hollow Knight: Silksong · Title", installed: true },
  3489700: { earned: 30, hours: 38, last: "2 个月前", rank: 12, themeTitle: "Stellar Blade · Eve", installed: false },
  1145350: { earned: 22, hours: 31, last: "2 个月前", rank: 13, themeTitle: "Hades II · No Escape", installed: true },
  1091500: { earned: 50, hours: 119, last: "3 个月前", rank: 14, themeTitle: "Cyberpunk 2077 · Night City", installed: false },
  1174180: { earned: 20, hours: 57, last: "半年前", rank: 15, themeTitle: "Red Dead Redemption 2 · Main Theme", installed: false },
};

const NO_LOGO = new Set([3450310]);
const NO_COVER = new Set([3450310]);

function hash(s: string) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return (h >>> 0) / 4294967295;
}

function tierFor(r: number): Tier {
  return r < 6 ? "gold" : r < 22 ? "silver" : "bronze";
}

function buildTrophies(g: (typeof raw)[number], earned: number, total: number) {
  const ratio = total ? earned / total : 0;
  const list: Trophy[] = g.ach.map((a, i) => {
    const rarity = Math.round((2 + hash(a.name + g.appid) * 76) * 10) / 10;
    return { id: `${g.appid}-${i}`, name: a.name, icon: a.icon, tier: tierFor(rarity), rarity, earned: false };
  });
  // Earn the most common trophies first so the list reads like a real profile.
  const byRarity = [...list].sort((a, b) => b.rarity - a.rarity);
  const earnCount = Math.round(list.length * ratio);
  byRarity.slice(0, earnCount).forEach((t, i) => {
    t.earned = true;
    const d = 3 + ((i * 7) % 24);
    t.date = `2026-08-${String(d).padStart(2, "0")} ${String(19 + (i % 4)).padStart(2, "0")}:${String((i * 13) % 60).padStart(2, "0")}`;
  });
  if (total >= 20) {
    const hiddenCount = Math.min(3, total - earned);
    for (let i = 0; i < hiddenCount; i++) {
      list.push({ id: `${g.appid}-h${i}`, name: "隐藏奖杯", tier: i === 0 ? "gold" : "silver", rarity: 4.1 + i * 3.3, earned: false, hidden: true });
    }
    const all = earned === total;
    list.unshift({ id: `${g.appid}-p`, name: `${g.name} 白金奖杯`, tier: "platinum", rarity: all ? 1.8 : 2.6, earned: all, date: all ? "2026-08-30 23:41" : undefined });
  }
  return list;
}

function tierTotals(appid: number, earned: number, total: number): Game["tiers"] {
  if (appid === 1340990) {
    return { platinum: { earned: 0, total: 1 }, gold: { earned: 6, total: 7 }, silver: { earned: 31, total: 34 }, bronze: { earned: 8, total: 9 } };
  }
  if (!total) return { platinum: { earned: 0, total: 0 }, gold: { earned: 0, total: 0 }, silver: { earned: 0, total: 0 }, bronze: { earned: 0, total: 0 } };
  const p = total >= 20 ? 1 : 0;
  const rest = total - p;
  const gold = Math.round(rest * 0.12);
  const silver = Math.round(rest * 0.28);
  const bronze = rest - gold - silver;
  const r = earned / total;
  const full = earned === total;
  return {
    platinum: { earned: full ? p : 0, total: p },
    gold: { earned: full ? gold : Math.floor(gold * r * 0.85), total: gold },
    silver: { earned: full ? silver : Math.round(silver * r), total: silver },
    bronze: { earned: full ? bronze : Math.min(bronze, Math.round(bronze * r * 1.08)), total: bronze },
  };
}

const TONES = [196, 220, 246.9, 174.6, 207.7, 185, 233.1, 164.8];

export const GAMES: Game[] = raw
  .map((g) => {
    const x = EXTRA[g.appid];
    const total = g.achTotal;
    const earned = Math.min(x.earned, total);
    const cover = NO_COVER.has(g.appid) ? [g.header, g.screens[0]] : [`${CDN}/${g.appid}/library_600x900.jpg`, g.header];
    return {
      appid: g.appid,
      name: g.name.replace("™", ""),
      short: g.short,
      developer: g.developers[0] ?? "",
      genres: g.genres,
      release: g.release,
      cover,
      hero: [`${CDN}/${g.appid}/library_hero.jpg`, g.screens[0]],
      logo: NO_LOGO.has(g.appid) ? null : `${CDN}/${g.appid}/logo.png`,
      screens: g.screens,
      movies: g.movies as Movie[],
      achTotal: total,
      earned,
      tiers: tierTotals(g.appid, earned, total),
      trophies: buildTrophies(g, earned, total),
      installed: x.installed ?? false,
      favorite: x.favorite ?? false,
      hours: x.hours,
      lastPlayed: x.last,
      lastPlayedRank: x.rank,
      theme: {
        title: x.themeTitle,
        source: x.source ?? "官方频道 · 已核验归属",
        tracks: [x.themeTitle, "主菜单 · Ambient", "预告原声 · Trailer Mix"],
      },
      tone: TONES[x.rank % TONES.length],
      week: Array.from({ length: 14 }, (_, i) => Math.round(hash(`${g.appid}w${i}`) * 5 * 10) / 10),
    } satisfies Game;
  })
  .sort((a, b) => a.lastPlayedRank - b.lastPlayedRank);

export const pct = (g: Game) => (g.achTotal ? Math.round((g.earned / g.achTotal) * 100) : 0);
export const hasPlatinum = (g: Game) => g.tiers.platinum.total > 0 && g.tiers.platinum.earned === g.tiers.platinum.total;
