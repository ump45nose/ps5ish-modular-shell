import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import {
  api,
  useAppSnapshot,
  type MotionMode,
  type Preset,
  type SettingsPatch,
  type SettingsView,
} from "./bridge";
import { sound } from "./sound";

export type { Preset, MotionMode as Motion, SettingsView as Settings };

export const PRESETS: Record<
  Preset,
  { name: string; surface: string; accent: string; glow: string; note: string }
> = {
  ps5: { name: "PS5 原色", surface: "#05070d", accent: "#ffffff", glow: "#9fc7ff", note: "白色焦点 · 冷黑底" },
  midnight: { name: "Midnight", surface: "#101B32", accent: "#A2DDFF", glow: "#A2DDFF", note: "砚蓝底 · 冰蓝焦点" },
  ember: { name: "Ember", surface: "#302025", accent: "#FFD098", glow: "#FFB46B", note: "暮红底 · 琥珀焦点" },
};

export const MOTION: Record<
  MotionMode,
  { name: string; focus: number; slide: number; bg: number; video: number }
> = {
  soft: { name: "柔和", focus: 160, slide: 260, bg: 650, video: 400 },
  brisk: { name: "轻快", focus: 70, slide: 140, bg: 300, video: 150 },
  reduced: { name: "减少动效", focus: 0, slide: 0, bg: 0, video: 0 },
};

type Ctx = {
  s: SettingsView;
  set: <K extends keyof SettingsPatch>(k: K, v: SettingsPatch[K]) => Promise<void>;
  patch: (p: SettingsPatch) => Promise<void>;
};

const SettingsContext = createContext<Ctx>(null!);

function useNightState(s: Pick<SettingsView, "night" | "nightWindow">): boolean {
  const [active, setActive] = useState(() => nightActive(s));
  useEffect(() => {
    const sync = () => setActive(nightActive(s));
    sync();
    if (s.night || s.nightWindow === "off") return;
    const id = window.setInterval(sync, 60_000);
    return () => window.clearInterval(id);
  }, [s.night, s.nightWindow]);
  return active;
}

export function SettingsProvider({ children }: { children: ReactNode }) {
  const snapshot = useAppSnapshot();
  const s = snapshot.settings;
  const night = useNightState(s);

  useEffect(() => {
    const p = PRESETS[s.preset] ?? PRESETS.ps5;
    const m = MOTION[s.motion] ?? MOTION.soft;
    const root = document.documentElement.style;
    root.setProperty("--surface", p.surface);
    root.setProperty("--accent", p.accent);
    root.setProperty("--glow", p.glow);
    root.setProperty("--focus-ms", `${m.focus}ms`);
    root.setProperty("--slide-ms", `${m.slide}ms`);
    root.setProperty("--bg-ms", `${m.bg}ms`);

    const cls = document.documentElement.classList;
    cls.toggle("reduced", s.motion === "reduced");
    cls.toggle("no-sweep", !s.focusSweep);
    cls.toggle("hc", s.highContrast);
    cls.toggle("text-large", s.textSize === "large");
    cls.toggle("text-xlarge", s.textSize === "xlarge");

    // Enable 4K 120Hz blur performance cap on high-resolution viewports (>= 2560px physical width).
    const syncBlurCap = () => {
      const physicalW = Math.max(window.screen.width, window.innerWidth) * (window.devicePixelRatio || 1);
      cls.toggle("perf-blur-cap", physicalW >= 2560);
    };
    syncBlurCap();
    window.addEventListener("resize", syncBlurCap);

    sound.setEnabled(s.sound);
    sound.setMono(s.monoAudio);

    return () => window.removeEventListener("resize", syncBlurCap);
  }, [s]);

  useEffect(() => {
    sound.setVolume((night ? Math.min(s.volume, 30) : s.volume) / 100);
  }, [s.volume, night]);

  const patch = useCallback(async (p: SettingsPatch) => {
    await api.settingsUpdate(p);
  }, []);

  const set = useCallback(
    async <K extends keyof SettingsPatch>(k: K, v: SettingsPatch[K]) => {
      await api.settingsUpdate({ [k]: v } as SettingsPatch);
    },
    [],
  );

  return <SettingsContext.Provider value={{ s, set, patch }}>{children}</SettingsContext.Provider>;
}

export const useSettings = () => useContext(SettingsContext);

export function nightActive(s: Pick<SettingsView, "night" | "nightWindow">, d = new Date()) {
  if (s.night) return true;
  if (s.nightWindow === "off") return false;
  const [from, to] = s.nightWindow.split("-").map(Number);
  const h = d.getHours();
  return h >= from || h < to;
}

export const useNightActive = () => useNightState(useSettings().s);

export const useMotion = () => MOTION[useSettings().s.motion] ?? MOTION.soft;
