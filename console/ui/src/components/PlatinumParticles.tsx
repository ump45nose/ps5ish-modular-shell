import { useMemo } from "react";

interface MoteSpec {
  x: number;
  startY: number;
  rise: number;
  drift: number;
  size: number;
  dur: number;
  delay: number;
  tone: "cyan" | "white" | "sapphire";
  peak: number;
}

interface GlintSpec {
  x: number;
  y: number;
  size: number;
  dur: number;
  delay: number;
}

const MOTE_BG: Record<MoteSpec["tone"], string> = {
  white: "radial-gradient(circle, rgba(255,255,255,1) 0%, rgba(220,242,255,0.72) 38%, rgba(120,196,255,0) 75%)",
  cyan: "radial-gradient(circle, rgba(240,252,255,1) 0%, rgba(132,226,255,0.78) 40%, rgba(56,162,255,0) 76%)",
  sapphire: "radial-gradient(circle, rgba(220,242,255,0.96) 0%, rgba(96,178,255,0.62) 42%, rgba(42,112,235,0) 76%)",
};

/**
 * Silky volumetric optical stardust & feathered lens glints for Platinum vitrines,
 * celebration hero trophies, and the Home Cabinet tile — aligned with BootParticles.
 */
export function PlatinumVitrineParticles({
  density = "vitrine",
  reduced = false,
}: {
  density?: "tile" | "vitrine" | "hero";
  reduced?: boolean;
}) {
  const { motes, glints } = useMemo(() => {
    const count = density === "hero" ? 16 : density === "vitrine" ? 11 : 6;
    const tones: MoteSpec["tone"][] = ["cyan", "white", "sapphire", "cyan", "white"];
    const nextMotes: MoteSpec[] = Array.from({ length: count }, (_, i) => {
      const frac = (i + 0.5) / count;
      const spread = density === "tile" ? 64 : 76;
      const x = 50 + (frac - 0.5) * spread + Math.sin(i * 2.7) * 7;
      const startY = density === "hero" ? 76 + (i % 4) * 5 : 74 + (i % 3) * 6;
      const rise = density === "hero" ? 180 + (i % 5) * 32 : density === "vitrine" ? 128 + (i % 4) * 24 : 72 + (i % 3) * 16;
      const drift = (i % 2 === 0 ? 1 : -1) * (6 + (i % 4) * 4);
      const size = density === "hero" ? 5 + (i % 4) * 2.2 : density === "vitrine" ? 4 + (i % 3) * 1.8 : 3.5 + (i % 3) * 1.2;
      const dur = 3.2 + (i % 5) * 0.72;
      const delay = -((i * 0.83) % dur);
      return {
        x,
        startY,
        rise,
        drift,
        size,
        dur,
        delay,
        tone: tones[i % tones.length],
        peak: i % 3 === 0 ? 0.92 : 0.68,
      };
    });

    const nextGlints: GlintSpec[] =
      density === "hero"
        ? [
            { x: 24, y: 24, size: 32, dur: 3.4, delay: 0.1 },
            { x: 77, y: 18, size: 28, dur: 3.9, delay: 1.2 },
            { x: 72, y: 60, size: 22, dur: 3.1, delay: 2.1 },
          ]
        : density === "vitrine"
          ? [
              { x: 27, y: 26, size: 22, dur: 3.2, delay: 0.2 },
              { x: 74, y: 20, size: 18, dur: 3.8, delay: 1.4 },
            ]
          : [{ x: 72, y: 24, size: 16, dur: 3.4, delay: 0.5 }];

    return { motes: nextMotes, glints: nextGlints };
  }, [density]);

  if (reduced) return null;

  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden">
      {motes.map((m, idx) => (
        <span
          key={`m-${idx}`}
          className="plat-mote absolute rounded-full"
          style={{
            left: `${m.x}%`,
            top: `${m.startY}%`,
            width: m.size * 2.4,
            height: m.size * 2.4,
            marginLeft: -m.size * 1.2,
            marginTop: -m.size * 1.2,
            background: MOTE_BG[m.tone],
            ["--rise" as string]: `${-m.rise}px`,
            ["--drift" as string]: `${m.drift}px`,
            ["--peak" as string]: String(m.peak),
            animationDuration: `${m.dur}s`,
            animationDelay: `${m.delay}s`,
          }}
        />
      ))}

      {glints.map((g, idx) => (
        <span
          key={`g-${idx}`}
          className="plat-glint absolute"
          style={{
            left: `${g.x}%`,
            top: `${g.y}%`,
            width: g.size,
            height: g.size,
            marginLeft: -g.size / 2,
            marginTop: -g.size / 2,
            animationDuration: `${g.dur}s`,
            animationDelay: `${g.delay}s`,
          }}
        />
      ))}
    </div>
  );
}

/**
 * Full-screen atmospheric platinum dust for Home when hovering platinum games or Cabinet.
 * Depth-layered glacial cyan + ice-white bokeh & micro-stardust aligned with BootParticles.
 */
export function PlatinumAmbientDust({ reduced = false }: { reduced?: boolean }) {
  const motes = useMemo(
    () =>
      Array.from({ length: 30 }, (_, i) => {
        const isBokeh = i % 6 === 0;
        const tone: MoteSpec["tone"] = i % 3 === 0 ? "cyan" : i % 3 === 1 ? "white" : "sapphire";
        return {
          x: 4 + ((i * 37.3) % 92),
          dur: isBokeh ? 13 + (i % 4) * 2.4 : 8.5 + (i % 6) * 1.6,
          delay: -((i * 1.73) % 14),
          size: isBokeh ? 16 + (i % 3) * 8 : 4 + (i % 4) * 1.8,
          drift: (i % 2 === 0 ? 1 : -1) * (18 + (i % 4) * 10),
          peak: isBokeh ? 0.24 : 0.64,
          tone,
        };
      }),
    [],
  );

  if (reduced) return null;

  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden">
      {motes.map((m, i) => (
        <span
          key={i}
          className="plat-ambient-mote absolute rounded-full"
          style={{
            left: `${m.x}%`,
            bottom: -24,
            width: m.size,
            height: m.size,
            background: MOTE_BG[m.tone],
            ["--drift" as string]: `${m.drift}px`,
            ["--peak" as string]: String(m.peak),
            animationDuration: `${m.dur}s`,
            animationDelay: `${m.delay}s`,
          }}
        />
      ))}
    </div>
  );
}
