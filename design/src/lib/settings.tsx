import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { sound } from "./sound";

export type Preset = "ps5" | "midnight" | "ember";
export type Motion = "soft" | "brisk" | "reduced";

export interface Settings {
  preset: Preset;
  motion: Motion;
  focusSweep: boolean;
  particles: boolean;
  trailerAutoplay: boolean;
  trailerDelay: number;
  immersiveUi: boolean;
  trailerAudio: boolean;
  sound: boolean;
  volume: number;
  trophySummary: boolean;
  trophyLayout: "vertical" | "horizontal";
  showHidden: boolean;
  libCols: number;
  coverAspect: "square" | "portrait";
  libTitles: boolean;
  homeCount: number;
  homeSort: "recent" | "name";
  specs: boolean;
  homeBg: "trailer" | "slideshow" | "static";
  slideInterval: number;
  dynamicColor: boolean;
  platinumCelebrate: boolean;
  homeInfo: boolean;
  night: boolean;
  nightWindow: "off" | "22-7" | "23-8";
  dailyLimit: number;
  ageLimit: number;
  displayRes: "native" | "1440" | "1080";
  refresh: number;
  hdr: boolean;
  vrr: boolean;
  safeArea: number;
  audioOut: "tv" | "soundbar" | "headset";
  vibration: boolean;
  triggers: boolean;
  notifyTrophy: boolean;
  notifyDownload: boolean;
  notifyBattery: boolean;
  notifyLimit: boolean;
  notifyUpdate: boolean;
  dnd: boolean;
  textSize: "normal" | "large" | "xlarge";
  highContrast: boolean;
  screenReader: boolean;
  monoAudio: boolean;
  powerDefault: "sleep" | "off";
  autoSleep: number;
  perfOverlay: "off" | "fps" | "standard" | "detail";
  virtualMouseSpeed: number;
}

export const DEFAULTS: Settings = {
  preset: "ps5",
  motion: "soft",
  focusSweep: true,
  particles: true,
  trailerAutoplay: true,
  trailerDelay: 2.5,
  immersiveUi: true,
  trailerAudio: true,
  sound: true,
  volume: 70,
  trophySummary: true,
  trophyLayout: "vertical",
  showHidden: false,
  libCols: 6,
  coverAspect: "square",
  libTitles: false,
  homeCount: 12,
  homeSort: "recent",
  specs: false,
  homeBg: "trailer",
  slideInterval: 8,
  dynamicColor: true,
  platinumCelebrate: true,
  homeInfo: true,
  night: false,
  nightWindow: "off",
  dailyLimit: 0,
  ageLimit: 0,
  displayRes: "native",
  refresh: 120,
  hdr: true,
  vrr: true,
  safeArea: 100,
  audioOut: "soundbar",
  vibration: true,
  triggers: true,
  notifyTrophy: true,
  notifyDownload: true,
  notifyBattery: true,
  notifyLimit: true,
  notifyUpdate: false,
  dnd: false,
  textSize: "normal",
  highContrast: false,
  screenReader: false,
  monoAudio: false,
  powerDefault: "sleep",
  autoSleep: 60,
  perfOverlay: "off",
  virtualMouseSpeed: 6,
};

export const AUDIO_OUT: Record<Settings["audioOut"], string> = { tv: "电视扬声器 · HDMI", soundbar: "回音壁 · HDMI eARC", headset: "耳机 · 手柄 3.5mm" };

export const PRESETS: Record<Preset, { name: string; surface: string; accent: string; glow: string; note: string }> = {
  ps5: { name: "PS5 原色", surface: "#05070d", accent: "#ffffff", glow: "#9fc7ff", note: "白色焦点 · 冷黑底" },
  midnight: { name: "Midnight", surface: "#101B32", accent: "#A2DDFF", glow: "#A2DDFF", note: "砚蓝底 · 冰蓝焦点" },
  ember: { name: "Ember", surface: "#302025", accent: "#FFD098", glow: "#FFB46B", note: "暮红底 · 琥珀焦点" },
};

export const MOTION: Record<Motion, { name: string; focus: number; slide: number; bg: number; video: number }> = {
  soft: { name: "柔和", focus: 160, slide: 260, bg: 650, video: 400 },
  brisk: { name: "轻快", focus: 70, slide: 140, bg: 300, video: 150 },
  reduced: { name: "减少动效", focus: 0, slide: 0, bg: 0, video: 0 },
};

type Ctx = { s: Settings; set: <K extends keyof Settings>(k: K, v: Settings[K]) => void };
const SettingsContext = createContext<Ctx>(null!);

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [s, setS] = useState<Settings>(() => {
    try {
      return { ...DEFAULTS, ...JSON.parse(localStorage.getItem("ms-settings") || "{}") };
    } catch {
      return DEFAULTS;
    }
  });
  useEffect(() => {
    localStorage.setItem("ms-settings", JSON.stringify(s));
    const p = PRESETS[s.preset];
    const m = MOTION[s.motion];
    const root = document.documentElement.style;
    root.setProperty("--surface", p.surface);
    root.setProperty("--accent", p.accent);
    root.setProperty("--glow", p.glow);
    root.setProperty("--focus-ms", `${m.focus}ms`);
    root.setProperty("--slide-ms", `${m.slide}ms`);
    root.setProperty("--bg-ms", `${m.bg}ms`);
    document.documentElement.classList.toggle("reduced", s.motion === "reduced");
    document.documentElement.classList.toggle("no-sweep", !s.focusSweep);
    document.documentElement.classList.toggle("hc", s.highContrast);
    sound.setEnabled(s.sound);
    // Night mode caps the master volume at 30%.
    sound.setVolume((nightActive(s) ? Math.min(s.volume, 30) : s.volume) / 100);
  }, [s]);
  const set: Ctx["set"] = (k, v) => setS((prev) => ({ ...prev, [k]: v }));
  return <SettingsContext.Provider value={{ s, set }}>{children}</SettingsContext.Provider>;
}

export const useSettings = () => useContext(SettingsContext);

/** Night mode is on when toggled, or automatically inside the configured window. */
export function nightActive(s: Settings, d = new Date()) {
  if (s.night) return true;
  if (s.nightWindow === "off") return false;
  const [from, to] = s.nightWindow.split("-").map(Number);
  const h = d.getHours();
  return h >= from || h < to;
}

export const PLAYED_TODAY = 46; // minutes, prototype value
export const useMotion = () => MOTION[useSettings().s.motion];
