import { useEffect, useState } from "react";
import { resolveMediaUrl, type GameView } from "./bridge";

const SAMPLE_SIZE = 24;
const HUE_BINS = 18;
const colorCache = new Map<string, string | null>();
const inflight = new Map<string, Promise<string | null>>();

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === rn) h = (gn - bn) / d + (gn < bn ? 6 : 0);
  else if (max === gn) h = (bn - rn) / d + 2;
  else h = (rn - gn) / d + 4;
  return [h * 60, s, l];
}

function hslToHex(h: number, s: number, l: number): string {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hh = ((h % 360) + 360) % 360 / 60;
  const x = c * (1 - Math.abs((hh % 2) - 1));
  let r = 0;
  let g = 0;
  let b = 0;
  if (hh < 1) [r, g, b] = [c, x, 0];
  else if (hh < 2) [r, g, b] = [x, c, 0];
  else if (hh < 3) [r, g, b] = [0, c, x];
  else if (hh < 4) [r, g, b] = [0, x, c];
  else if (hh < 5) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  const m = l - c / 2;
  const toHex = (v: number) =>
    Math.round(Math.max(0, Math.min(255, (v + m) * 255)))
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}

function sampleImageColor(url: string): Promise<string | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.decoding = "async";

    const cleanup = () => {
      img.onload = null;
      img.onerror = null;
    };

    img.onload = () => {
      cleanup();
      try {
        const canvas = document.createElement("canvas");
        canvas.width = SAMPLE_SIZE;
        canvas.height = SAMPLE_SIZE;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) {
          resolve(null);
          return;
        }
        ctx.drawImage(img, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
        const { data } = ctx.getImageData(0, 0, SAMPLE_SIZE, SAMPLE_SIZE);

        const bins = Array.from({ length: HUE_BINS }, () => ({
          weight: 0,
          sinH: 0,
          cosH: 0,
          sSum: 0,
          lSum: 0,
        }));

        for (let i = 0; i < data.length; i += 4) {
          if (data[i + 3] < 128) continue;
          const [h, s, l] = rgbToHsl(data[i], data[i + 1], data[i + 2]);
          if (l < 0.08 || l > 0.94 || s < 0.14) continue;
          const midWeight = Math.max(0.15, 1 - Math.abs(l - 0.52) * 1.15);
          const weight = (0.25 + s * 1.6) * midWeight;
          const binIdx = Math.floor((((h % 360) + 360) % 360) / (360 / HUE_BINS)) % HUE_BINS;
          const rad = (h * Math.PI) / 180;
          const bin = bins[binIdx];
          bin.weight += weight;
          bin.sinH += Math.sin(rad) * weight;
          bin.cosH += Math.cos(rad) * weight;
          bin.sSum += s * weight;
          bin.lSum += l * weight;
        }

        let best = bins[0];
        for (let i = 1; i < bins.length; i++) {
          if (bins[i].weight > best.weight) best = bins[i];
        }

        if (best.weight <= 0) {
          resolve(null);
          return;
        }

        const avgH = (Math.atan2(best.sinH, best.cosH) * 180) / Math.PI;
        const avgS = best.sSum / best.weight;
        const avgL = best.lSum / best.weight;

        // Lift into a soft, luminous PS5-style glow color on dark surfaces.
        const glowS = Math.max(0.45, Math.min(0.85, avgS * 1.08));
        const glowL = Math.max(0.66, Math.min(0.78, avgL * 0.35 + 0.54));
        resolve(hslToHex(avgH, glowS, glowL));
      } catch {
        resolve(null);
      }
    };

    img.onerror = () => {
      cleanup();
      resolve(null);
    };

    img.src = url;
  });
}

async function resolveGameGlow(gameId: string, urls: string[]): Promise<string | null> {
  if (colorCache.has(gameId)) return colorCache.get(gameId) ?? null;
  const pending = inflight.get(gameId);
  if (pending) return pending;

  const task = (async () => {
    for (const url of urls) {
      const hex = await sampleImageColor(url);
      if (hex) {
        colorCache.set(gameId, hex);
        return hex;
      }
    }
    colorCache.set(gameId, null);
    return null;
  })();

  inflight.set(gameId, task);
  try {
    return await task;
  } finally {
    inflight.delete(gameId);
  }
}

/**
 * Extracts and caches a soft dominant glow color for the currently selected game.
 * Returns undefined when dynamicColor is disabled or extraction falls back to the theme preset's --glow.
 */
export function useGameGlow(game: GameView | undefined, enabled: boolean): string | undefined {
  const gameId = game?.id;
  const cover = game?.media.cover ?? null;
  const hero = game?.media.hero ?? null;

  const [glow, setGlow] = useState<string | undefined>(() => {
    if (!enabled || !gameId) return undefined;
    return colorCache.get(gameId) ?? undefined;
  });

  useEffect(() => {
    if (!enabled || !gameId) {
      setGlow(undefined);
      return;
    }

    if (colorCache.has(gameId)) {
      setGlow(colorCache.get(gameId) ?? undefined);
      return;
    }

    const urls = [resolveMediaUrl(cover), resolveMediaUrl(hero)].filter((u): u is string => Boolean(u));
    if (urls.length === 0) {
      setGlow(undefined);
      return;
    }

    let cancelled = false;
    setGlow(undefined);

    void resolveGameGlow(gameId, urls).then((hex) => {
      if (!cancelled) setGlow(hex ?? undefined);
    });

    return () => {
      cancelled = true;
    };
  }, [enabled, gameId, cover, hero]);

  return glow;
}
