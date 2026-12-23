import { useMemo } from "react";
import { motion } from "motion/react";
import { SmartImg } from "./SmartImg";
import type { GameView } from "../lib/bridge";

const ROWS = 5;
const COLS = 12;
const MAX_UNIQUE_COVERS = 36;

interface WallTile {
  key: string;
  srcs: string[];
  lit: boolean;
  litDelay: number;
  litDur: number;
}

/**
 * Plan A: Full-bleed tilted seamless dense game cover poster wall for the Home Library tile.
 * - Prioritizes games with real covers (installed / platinum / playtime) so zero blank cards appear.
 * - Odd/even rows gently counter-drift on GPU transform; curated mid-right tiles softly breathe-glow.
 */
export function LibraryPosterWall({
  games,
  reduced = false,
}: {
  games: GameView[];
  reduced?: boolean;
}) {
  const rows = useMemo<WallTile[][]>(() => {
    const seen = new Set<string>();
    const ranked = [...games].sort(
      (a, b) =>
        Number(Boolean(a.media.cover)) === Number(Boolean(b.media.cover))
          ? Number(b.installed) - Number(a.installed) ||
            Number(b.platinum) - Number(a.platinum) ||
            b.playtimeSeconds - a.playtimeSeconds
          : Number(Boolean(b.media.cover)) - Number(Boolean(a.media.cover)),
    );

    const pool: string[] = [];
    for (const g of ranked) {
      const url = g.media.cover || g.media.hero;
      if (!url || seen.has(url)) continue;
      seen.add(url);
      pool.push(url);
      if (pool.length >= MAX_UNIQUE_COVERS) break;
    }

    if (pool.length === 0) return [];

    // Stride chosen so horizontally and vertically adjacent slots never repeat when pool >= 4.
    const n = pool.length;
    const stride = n > 7 ? 5 : n > 3 ? 3 : 1;
    const rowShift = n > 5 ? 4 : n > 2 ? 2 : 1;

    return Array.from({ length: ROWS }, (_, r) =>
      Array.from({ length: COLS }, (_, c) => {
        const primaryIdx = (r * rowShift + c * stride) % n;
        const backupIdx = (primaryIdx + 1) % n;
        const backup2Idx = (primaryIdx + 2) % n;
        const srcs =
          n >= 3
            ? [pool[primaryIdx], pool[backupIdx], pool[backup2Idx]]
            : n === 2
              ? [pool[primaryIdx], pool[backupIdx]]
              : [pool[primaryIdx]];

        // Curated asynchronous breathing highlights mostly across the visible center-right band.
        const slot = r * COLS + c;
        const lit = c >= 4 && c <= 10 && (slot * 7 + r * 3) % 11 === 0;
        const litDelay = ((slot * 1.9 + r * 1.3) % 9.5);
        const litDur = 8.4 + (slot % 4) * 1.15;

        return {
          key: `w-${r}-${c}`,
          srcs,
          lit,
          litDelay,
          litDur,
        };
      }),
    );
  }, [games]);

  if (rows.length === 0) return null;

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: reduced ? 0.12 : 0.48, ease: [0.2, 0.72, 0.25, 1] }}
      className="pointer-events-none absolute inset-0 overflow-hidden bg-[#04070f]"
      data-library-poster-wall
    >
      {/* Tilted dense seamless poster matrix */}
      <div
        className="absolute flex flex-col justify-center gap-[8px]"
        style={{
          inset: "-22% -14% -22% 4%",
          transform: "rotate(-7.5deg) scale(1.06)",
          transformOrigin: "center center",
        }}
      >
        {rows.map((rowTiles, rIdx) => {
          const even = rIdx % 2 === 1;
          const dur = 44 + (rIdx % 3) * 7;
          const delay = -(rIdx * 9.5);
          return (
            <div
              key={rIdx}
              className={`grid grid-cols-12 gap-[8px] will-change-transform ${
                reduced ? "" : even ? "wall-row-drift-rev" : "wall-row-drift"
              }`}
              style={{
                animationDuration: reduced ? undefined : `${dur}s`,
                animationDelay: reduced ? undefined : `${delay}s`,
                transform: reduced && even ? "translateX(-42px)" : undefined,
              }}
            >
              {rowTiles.map((tile) => (
                <div
                  key={tile.key}
                  className={`relative aspect-[2/3] overflow-hidden rounded-[6px] bg-[#0c1324] ${
                    tile.lit && !reduced ? "wall-tile-lit" : ""
                  }`}
                  style={
                    tile.lit && !reduced
                      ? {
                          ["--lit-delay" as string]: `${tile.litDelay.toFixed(2)}s`,
                          ["--lit-dur" as string]: `${tile.litDur.toFixed(2)}s`,
                        }
                      : undefined
                  }
                >
                  <SmartImg
                    srcs={tile.srcs}
                    className="h-full w-full object-cover object-[50%_20%] brightness-[0.86] saturate-[1.08]"
                    fallback={
                      <div
                        className="h-full w-full"
                        style={{
                          background: "linear-gradient(150deg, #1b2844, #0a1020)",
                        }}
                      />
                    }
                  />
                  {tile.lit && !reduced && (
                    <span
                      className="wall-tile-glow pointer-events-none absolute inset-0 rounded-[6px]"
                      style={{
                        ["--lit-delay" as string]: `${tile.litDelay.toFixed(2)}s`,
                        ["--lit-dur" as string]: `${tile.litDur.toFixed(2)}s`,
                      }}
                    />
                  )}
                </div>
              ))}
            </div>
          );
        })}
      </div>

      {/* Cinema readability scrim: obsidian-sapphire vignette preserving sharp foreground legibility */}
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          background: [
            "linear-gradient(96deg, rgba(4,7,15,0.98) 0%, rgba(5,9,19,0.92) 27%, rgba(6,10,22,0.56) 52%, rgba(6,11,24,0.20) 80%, rgba(4,7,15,0.46) 100%)",
            "linear-gradient(180deg, rgba(4,7,15,0.74) 0%, transparent 26%, transparent 66%, rgba(4,7,15,0.94) 100%)",
            "radial-gradient(62% 68% at 76% 42%, rgba(92,168,255,0.14), transparent 72%)",
          ].join(", "),
        }}
      />
    </motion.div>
  );
}
