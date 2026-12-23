import { useEffect, useRef } from "react";

export interface BootParticlesProps {
  leaving: boolean;
  reduced: boolean;
  videoSync?: boolean;
}

export interface Ps5BootTransitionProps {
  reduced: boolean;
  onDone: () => void;
}

const W = 1920;
const H = 1080;
const CX = W * 0.5;
const CY = H * 0.455;

// Authentic PS5 studio lighting anchors
const SPOT_X = 350;
const SPOT_Y = -62;
const FLOOR_X = 406;
const FLOOR_Y = 1012;

type ParticleTone = "gold" | "champagne" | "ivory" | "teal";
type ParticleTier = "spark" | "grain" | "bokeh";

interface RiverParticle {
  u: number;
  speed: number;
  offY: number;
  depth: number;
  size: number;
  tier: ParticleTier;
  tone: ParticleTone;
  alpha: number;
  twinkleFreq: number;
  twinklePhase: number;
  driftPhase: number;
}

interface TransitionMote {
  kind: "shatter" | "wave" | "river";
  x: number;
  y: number;
  prevX: number;
  prevY: number;
  vx: number;
  vy: number;
  drag: number;
  lift: number;
  curlAmp: number;
  curlFreq: number;
  curlPhase: number;
  size: number;
  tier: ParticleTier;
  tone: ParticleTone;
  alpha: number;
  delay: number;
  life: number;
  twinkleFreq: number;
  twinklePhase: number;
  trail: number;
}

interface DeepTealDisc {
  x: number;
  y: number;
  vx: number;
  vy: number;
  radius: number;
  alpha: number;
  phase: number;
}

function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function clamp01(v: number) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function smoothstep(e0: number, e1: number, x: number) {
  const t = clamp01((x - e0) / (e1 - e0));
  return t * t * (3 - 2 * t);
}

function buildPs5Sprites() {
  const makeRadial = (size: number, stops: [number, string][]) => {
    const c = document.createElement("canvas");
    c.width = size;
    c.height = size;
    const ctx = c.getContext("2d");
    if (!ctx) return c;
    const r = size * 0.5;
    const g = ctx.createRadialGradient(r, r, 0, r, r, r);
    for (const [at, col] of stops) g.addColorStop(at, col);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, size, size);
    return c;
  };

  const makeApertureDisc = (size: number, rgb: string, rimRgb: string) =>
    makeRadial(size, [
      [0.0, `rgba(${rgb}, 0.28)`],
      [0.7, `rgba(${rgb}, 0.30)`],
      [0.86, `rgba(${rimRgb}, 0.36)`],
      [0.94, `rgba(${rgb}, 0.16)`],
      [1.0, `rgba(${rgb}, 0)`],
    ]);

  return {
    spark: {
      gold: makeRadial(36, [
        [0, "rgba(255,255,252,1)"],
        [0.24, "rgba(255,230,152,0.98)"],
        [0.54, "rgba(255,180,68,0.46)"],
        [1, "rgba(220,128,28,0)"],
      ]),
      champagne: makeRadial(36, [
        [0, "rgba(255,255,255,1)"],
        [0.26, "rgba(255,244,214,0.96)"],
        [0.56, "rgba(244,206,148,0.40)"],
        [1, "rgba(198,152,96,0)"],
      ]),
      ivory: makeRadial(36, [
        [0, "rgba(255,255,255,1)"],
        [0.28, "rgba(255,250,238,0.95)"],
        [0.58, "rgba(235,218,190,0.36)"],
        [1, "rgba(180,160,130,0)"],
      ]),
      teal: makeRadial(36, [
        [0, "rgba(248,255,255,1)"],
        [0.26, "rgba(156,232,250,0.92)"],
        [0.58, "rgba(74,182,216,0.38)"],
        [1, "rgba(32,114,148,0)"],
      ]),
    },
    grain: {
      gold: makeRadial(56, [
        [0, "rgba(255,252,238,1)"],
        [0.28, "rgba(255,204,102,0.88)"],
        [0.64, "rgba(236,150,48,0.32)"],
        [1, "rgba(180,98,22,0)"],
      ]),
      champagne: makeRadial(56, [
        [0, "rgba(255,254,248,0.98)"],
        [0.3, "rgba(250,226,180,0.84)"],
        [0.66, "rgba(218,178,124,0.28)"],
        [1, "rgba(168,130,82,0)"],
      ]),
      ivory: makeRadial(56, [
        [0, "rgba(255,255,255,0.98)"],
        [0.3, "rgba(248,238,220,0.80)"],
        [0.66, "rgba(210,194,168,0.24)"],
        [1, "rgba(160,145,122,0)"],
      ]),
      teal: makeRadial(56, [
        [0, "rgba(240,253,255,0.96)"],
        [0.32, "rgba(122,212,232,0.78)"],
        [0.68, "rgba(62,154,182,0.26)"],
        [1, "rgba(30,98,122,0)"],
      ]),
    },
    bokeh: {
      gold: makeApertureDisc(128, "246,182,84", "255,222,146"),
      champagne: makeApertureDisc(128, "250,224,180", "255,244,216"),
      ivory: makeApertureDisc(128, "244,232,210", "255,248,234"),
      teal: makeApertureDisc(128, "86,178,198", "152,226,242"),
    },
    deepTealLens: makeRadial(256, [
      [0.0, "rgba(13, 66, 84, 0.24)"],
      [0.68, "rgba(16, 78, 98, 0.22)"],
      [0.88, "rgba(32, 114, 136, 0.19)"],
      [0.96, "rgba(20, 86, 106, 0.06)"],
      [1.0, "rgba(10, 48, 62, 0)"],
    ]),
  };
}

function evalPs5RiverSpine(u: number, t: number) {
  const x = -90 + u * (W + 220);
  const baseArch = 965 - Math.pow(u, 0.85) * 430;
  const wave1 = Math.sin(u * Math.PI * 2.35 - t * 0.95) * (32 + u * 30);
  const wave2 = Math.cos(u * Math.PI * 4.1 - t * 0.58 + 0.8) * (14 + u * 16);
  const spreadScale = 0.52 + u * 1.24;
  return { x, y: baseArch + wave1 + wave2, spreadScale };
}

function drawPs5StudioLighting(
  ctx: CanvasRenderingContext2D,
  t: number,
  gain: number,
) {
  if (gain <= 0.004) return;

  ctx.save();
  ctx.globalCompositeOperation = "screen";

  // 1) Wide warm alabaster-champagne upper-left spotlight cone
  ctx.save();
  ctx.translate(SPOT_X, SPOT_Y);
  ctx.rotate(0.73);
  ctx.scale(1.65, 0.68);
  const coneR = 1080;
  const cone = ctx.createRadialGradient(0, 0, 12, 0, 0, coneR);
  cone.addColorStop(0, `rgba(255, 230, 208, ${0.36 * gain})`);
  cone.addColorStop(0.24, `rgba(230, 194, 172, ${0.22 * gain})`);
  cone.addColorStop(0.56, `rgba(168, 140, 138, ${0.09 * gain})`);
  cone.addColorStop(1, "rgba(60, 52, 66, 0)");
  ctx.fillStyle = cone;
  ctx.beginPath();
  ctx.arc(0, 0, coneR, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  // 2) Silky feathered radial volumetric god-ray shafts (zero hard polygon edges)
  const shafts = [
    { angle: 0.55, aspect: 0.14, len: 1380, alpha: 0.12, phase: 0.2 },
    { angle: 0.69, aspect: 0.19, len: 1560, alpha: 0.16, phase: 1.4 },
    { angle: 0.83, aspect: 0.16, len: 1480, alpha: 0.13, phase: 2.7 },
    { angle: 0.97, aspect: 0.13, len: 1300, alpha: 0.09, phase: 4.1 },
  ];
  for (const sh of shafts) {
    const breathe = 0.88 + 0.12 * Math.sin(t * 0.75 + sh.phase);
    const a = sh.alpha * breathe * gain;
    ctx.save();
    ctx.translate(SPOT_X, SPOT_Y);
    ctx.rotate(sh.angle);
    ctx.scale(1, sh.aspect);
    const g = ctx.createRadialGradient(sh.len * 0.18, 0, 10, sh.len * 0.28, 0, sh.len * 0.78);
    g.addColorStop(0, `rgba(255, 234, 214, ${a * 1.2})`);
    g.addColorStop(0.36, `rgba(234, 198, 176, ${a * 0.8})`);
    g.addColorStop(0.72, `rgba(176, 150, 148, ${a * 0.28})`);
    g.addColorStop(1, "rgba(90, 80, 92, 0)");
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(sh.len * 0.28, 0, sh.len * 0.78, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }

  // 3) Bottom-left cool silvery-teal floor reflection pool
  ctx.save();
  ctx.translate(FLOOR_X, FLOOR_Y);
  ctx.scale(4.6, 1.0);
  const floorR = 136;
  const floor = ctx.createRadialGradient(0, 0, 4, 0, 0, floorR);
  floor.addColorStop(0, `rgba(168, 212, 228, ${0.26 * gain})`);
  floor.addColorStop(0.45, `rgba(116, 164, 184, ${0.13 * gain})`);
  floor.addColorStop(1, "rgba(42, 72, 88, 0)");
  ctx.fillStyle = floor;
  ctx.beginPath();
  ctx.arc(0, 0, floorR, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  ctx.restore();
}

function pickTone(rand: () => number, tealWeight = 0.12): ParticleTone {
  const r = rand();
  if (r < 0.44) return "gold";
  if (r < 0.74) return "champagne";
  if (r < 1 - tealWeight) return "ivory";
  return "teal";
}

export function BootParticles({ leaving, reduced, videoSync = false }: BootParticlesProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const leavingRef = useRef(leaving);
  leavingRef.current = leaving;

  useEffect(() => {
    if (reduced) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d", { alpha: true });
    if (!ctx) return;

    const rand = mulberry32(0x755b007);
    const sprites = buildPs5Sprites();

    const tealDiscs: DeepTealDisc[] = Array.from({ length: 6 }, (_, i) => ({
      x: W * (0.22 + (i % 3) * 0.28 + (rand() - 0.5) * 0.12),
      y: H * (0.34 + Math.floor(i / 3) * 0.34 + (rand() - 0.5) * 0.14),
      vx: (rand() - 0.5) * 26,
      vy: (rand() - 0.5) * 18,
      radius: 250 + rand() * 210,
      alpha: 0.42 + rand() * 0.34,
      phase: rand() * Math.PI * 2,
    }));

    const count = videoSync ? 150 : 240;
    const river: RiverParticle[] = Array.from({ length: count }, () => {
      const tierRoll = rand();
      const tier: ParticleTier =
        tierRoll < 0.68 ? "spark" : tierRoll < 0.90 ? "grain" : "bokeh";
      const gaussian = (rand() + rand() + rand()) / 3 - 0.5;
      const size =
        tier === "spark"
          ? 2.6 + Math.pow(rand(), 1.6) * 4.0
          : tier === "grain"
            ? 6.5 + rand() * 8.0
            : 18 + Math.pow(rand(), 1.35) * 28;
      return {
        u: rand(),
        speed: (0.045 + rand() * 0.072) * (tier === "bokeh" ? 0.78 : 1),
        offY: gaussian * 260,
        depth: 0.68 + rand() * 0.72,
        size,
        tier,
        tone: pickTone(rand, tier === "bokeh" ? 0.16 : 0.08),
        alpha: tier === "bokeh" ? 0.44 + rand() * 0.38 : 0.62 + rand() * 0.38,
        twinkleFreq: 2.4 + rand() * 5.6,
        twinklePhase: rand() * Math.PI * 2,
        driftPhase: rand() * Math.PI * 2,
      };
    });

    const t0 = performance.now();
    let prev = t0;
    let surge = 0;
    let raf = 0;

    const frame = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.001, (now - prev) / 1000));
      prev = now;
      const elapsed = (now - t0) / 1000;

      if (leavingRef.current) {
        surge = Math.min(1.6, surge + dt * 3.6);
      }

      ctx.clearRect(0, 0, W, H);

      if (!videoSync) {
        const tealGain =
          smoothstep(0.0, 0.35, elapsed) * (1 - smoothstep(0.75, 1.55, elapsed));
        if (tealGain > 0.005) {
          ctx.globalCompositeOperation = "screen";
          for (const d of tealDiscs) {
            d.x += d.vx * dt;
            d.y += d.vy * dt;
            const pulse = 0.85 + 0.15 * Math.sin(elapsed * 1.4 + d.phase);
            const r = d.radius * (0.94 + elapsed * 0.08);
            ctx.globalAlpha = d.alpha * pulse * tealGain;
            ctx.drawImage(sprites.deepTealLens, d.x - r, d.y - r, r * 2, r * 2);
          }
        }

        const studioGain = smoothstep(0.55, 1.45, elapsed) * (1 - surge * 0.35);
        drawPs5StudioLighting(ctx, elapsed, Math.max(0, studioGain));
      }

      const particleGain = videoSync
        ? smoothstep(1.55, 2.25, elapsed)
        : smoothstep(0.32, 0.95, elapsed);

      if (particleGain > 0.005) {
        ctx.globalCompositeOperation = "lighter";
        for (let i = 0; i < river.length; i++) {
          const p = river[i];
          p.u = (p.u + p.speed * dt * (1 + surge * 3.2)) % 1;

          const spine = evalPs5RiverSpine(p.u, elapsed);
          const flutterY = Math.sin(elapsed * 1.5 + p.driftPhase) * 14 * p.depth;
          const flutterX = Math.cos(elapsed * 1.15 + p.driftPhase) * 10;
          const cascadePull = videoSync ? 0 : Math.max(0, 1 - smoothstep(0.35, 1.25, elapsed));
          const sx =
            spine.x +
            flutterX +
            cascadePull * (W * 0.78 - spine.x) * 0.45 +
            surge * 150 * p.depth;
          const sy =
            spine.y +
            p.offY * spine.spreadScale +
            flutterY -
            cascadePull * 320 * (1 - p.u * 0.5) -
            surge * 42 * p.u;

          if (sx < -70 || sx > W + 70 || sy < -70 || sy > H + 70) continue;

          const edgeFade = Math.sin(p.u * Math.PI);
          const tw =
            p.tier === "bokeh"
              ? 0.82 + 0.18 * Math.sin(elapsed * p.twinkleFreq * 0.5 + p.twinklePhase)
              : 0.45 + 0.55 * Math.pow(0.5 + 0.5 * Math.sin(elapsed * p.twinkleFreq + p.twinklePhase), 1.5);

          const alpha = clamp01(p.alpha * edgeFade * tw * particleGain * (videoSync ? 0.85 : 1));
          if (alpha <= 0.008) continue;

          const spr = sprites[p.tier][p.tone];
          const drawSize = p.size * p.depth * (1 + surge * 0.15);
          ctx.globalAlpha = alpha;
          ctx.drawImage(spr, sx - drawSize * 0.5, sy - drawSize * 0.5, drawSize, drawSize);
        }
      }

      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = "source-over";
      raf = requestAnimationFrame(frame);
    };

    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  }, [reduced, videoSync]);

  if (reduced) return null;

  return (
    <canvas
      ref={canvasRef}
      data-boot-particles
      width={W}
      height={H}
      className="pointer-events-none absolute inset-0 h-full w-full"
    />
  );
}

/**
 * Full-screen PS5 Compute-Style Particle Wave, Emblem Shatter & Volumetric Spotlight Transition.
 * Sweeps across the Boot -> Main Interface boundary (`z-[62]`, `2.05s` duration):
 * 1. Luminous diagonal golden-champagne wave crest riding in lockstep with Boot's spatial wipe mask
 *    so Boot literally dissolves into a rushing wave of PS5 golden sparks & bokeh revealing Home.
 * 2. 240-particle Emblem Core Vortex Shatter erupting from the SOFALUD 3D emblem with swirling
 *    curl-turbulence and silky comet velocity streaks.
 * 3. 640-particle 3D PS5 Golden-Champagne & Seafoam-Teal Bokeh Wave sweeping from lower-left across
 *    the emerging Home game cover rail and hero artwork before decelerating into floating stardust.
 */
export function Ps5BootTransition({ reduced, onDone }: Ps5BootTransitionProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;

  useEffect(() => {
    if (reduced) {
      onDoneRef.current();
      return;
    }
    const canvas = canvasRef.current;
    if (!canvas) {
      onDoneRef.current();
      return;
    }
    const ctx = canvas.getContext("2d", { alpha: true });
    if (!ctx) {
      onDoneRef.current();
      return;
    }

    const rand = mulberry32(0x9552026);
    const sprites = buildPs5Sprites();
    const TOTAL_DURATION = 2.05;

    const motes: TransitionMote[] = [];

    // A) 240 Emblem Shatter Vortex Sparks — SOFALUD emblem & orb burst into swirling golden/sapphire light!
    for (let i = 0; i < 240; i++) {
      const angle = rand() * Math.PI * 2;
      const radialBias = Math.pow(rand(), 0.55);
      // Spawn tightly within the 3D emblem + SOFALUD wordmark silhouette
      const isOrb = i < 56;
      const ox = isOrb ? CX + 34 + (rand() - 0.5) * 38 : CX + Math.cos(angle) * radialBias * 145;
      const oy = isOrb ? CY - 58 + (rand() - 0.5) * 38 : CY - 14 + Math.sin(angle) * radialBias * 105;

      // Outward radial burst + clockwise swirl + PS5 rightward wind drift
      const burstSpeed = 340 + rand() * 780;
      const swirlAngle = angle + 0.44 * (rand() > 0.2 ? 1 : -1);
      const vx = Math.cos(swirlAngle) * burstSpeed + 190 + rand() * 220;
      const vy = Math.sin(swirlAngle) * burstSpeed * 0.82 - (30 + rand() * 90);

      const tierRoll = rand();
      const tier: ParticleTier = tierRoll < 0.76 ? "spark" : tierRoll < 0.94 ? "grain" : "bokeh";
      const size =
        tier === "spark"
          ? 3.2 + Math.pow(rand(), 1.4) * 5.2
          : tier === "grain"
            ? 8.5 + rand() * 9.5
            : 20 + rand() * 24;

      motes.push({
        kind: "shatter",
        x: ox,
        y: oy,
        prevX: ox,
        prevY: oy,
        vx,
        vy,
        drag: 1.85 + rand() * 1.25,
        lift: 18 + rand() * 34,
        curlAmp: 36 + rand() * 58,
        curlFreq: 3.0 + rand() * 3.4,
        curlPhase: rand() * Math.PI * 2,
        size,
        tier,
        tone: isOrb ? (rand() < 0.72 ? "teal" : "ivory") : pickTone(rand, 0.14),
        alpha: tier === "bokeh" ? 0.52 + rand() * 0.34 : 0.86 + rand() * 0.14,
        delay: rand() * 0.08,
        life: 0.95 + rand() * 0.85,
        twinkleFreq: 6.0 + rand() * 10.0,
        twinklePhase: rand() * Math.PI * 2,
        trail: tier === "spark" ? 1.0 : tier === "grain" ? 0.55 : 0,
      });
    }

    // B) 360 Diagonal PS5 Wave-Front Curtain Particles — riding the spatial wipe across the screen!
    for (let i = 0; i < 360; i++) {
      // Distributed along the diagonal wave front from lower-left to upper-right
      const bandProgress = rand();
      const perp = (rand() + rand() - 1) * 540;
      const baseX = -140 + bandProgress * (W + 180) + perp * 0.32;
      const baseY = H * 0.94 - bandProgress * (H * 0.72) + perp * 0.85;

      const depth = 0.65 + rand() * 0.8;
      const tierRoll = rand();
      const tier: ParticleTier = tierRoll < 0.70 ? "spark" : tierRoll < 0.91 ? "grain" : "bokeh";
      const size =
        tier === "spark"
          ? 2.8 + Math.pow(rand(), 1.5) * 4.8
          : tier === "grain"
            ? 7.5 + rand() * 9.5
            : 20 + Math.pow(rand(), 1.3) * 28;

      motes.push({
        kind: "wave",
        x: baseX - 140,
        y: baseY + 55,
        prevX: baseX - 140,
        prevY: baseY + 55,
        vx: (460 + rand() * 640) * depth * (tier === "bokeh" ? 0.78 : 1),
        vy: -(110 + rand() * 230) * depth * (tier === "bokeh" ? 0.75 : 1),
        drag: 1.55 + rand() * 1.15,
        lift: 22 + rand() * 36,
        curlAmp: (28 + rand() * 48) * depth,
        curlFreq: 2.6 + rand() * 3.0,
        curlPhase: rand() * Math.PI * 2,
        size,
        tier,
        tone: pickTone(rand, tier === "bokeh" ? 0.20 : 0.10),
        alpha: tier === "bokeh" ? 0.48 + rand() * 0.36 : 0.82 + rand() * 0.18,
        delay: bandProgress * 0.34 + rand() * 0.09,
        life: 0.95 + rand() * 0.82,
        twinkleFreq: 5.5 + rand() * 9.5,
        twinklePhase: rand() * Math.PI * 2,
        trail: tier === "spark" ? 0.85 : tier === "grain" ? 0.45 : 0,
      });
    }

    // C) 280 Signature PS5 Undulating Golden River & Lingering Stardust over Revealed Home Screen
    for (let i = 0; i < 280; i++) {
      const u = rand();
      const spine = evalPs5RiverSpine(u * 0.96, 0);
      const gaussian = (rand() + rand() + rand()) / 3 - 0.5;
      const sx = spine.x - 40 + (rand() - 0.5) * 90;
      const sy = spine.y + gaussian * 280 * spine.spreadScale;
      const depth = 0.68 + rand() * 0.76;
      const tierRoll = rand();
      const tier: ParticleTier = tierRoll < 0.70 ? "spark" : tierRoll < 0.92 ? "grain" : "bokeh";
      const size =
        tier === "spark"
          ? 2.6 + Math.pow(rand(), 1.55) * 4.4
          : tier === "grain"
            ? 7.0 + rand() * 8.5
            : 18 + Math.pow(rand(), 1.35) * 26;

      motes.push({
        kind: "river",
        x: sx,
        y: sy,
        prevX: sx,
        prevY: sy,
        vx: (220 + rand() * 380) * depth * (tier === "bokeh" ? 0.75 : 1),
        vy: -(24 + rand() * 84) * depth,
        drag: 1.05 + rand() * 0.9,
        lift: 14 + rand() * 26,
        curlAmp: (18 + rand() * 32) * depth,
        curlFreq: 2.2 + rand() * 2.4,
        curlPhase: rand() * Math.PI * 2,
        size,
        tier,
        tone: pickTone(rand, tier === "bokeh" ? 0.18 : 0.08),
        alpha: tier === "bokeh" ? 0.44 + rand() * 0.34 : 0.78 + rand() * 0.22,
        delay: 0.06 + rand() * 0.28,
        life: 1.15 + rand() * 0.72,
        twinkleFreq: 4.5 + rand() * 8.5,
        twinklePhase: rand() * Math.PI * 2,
        trail: tier === "spark" ? 0.45 : 0,
      });
    }

    const t0 = performance.now();
    let prev = t0;
    let raf = 0;
    let finished = false;

    const frame = (now: number) => {
      const dt = Math.min(0.05, Math.max(0.001, (now - prev) / 1000));
      prev = now;
      const elapsed = (now - t0) / 1000;

      if (elapsed >= TOTAL_DURATION) {
        if (!finished) {
          finished = true;
          ctx.clearRect(0, 0, W, H);
          onDoneRef.current();
        }
        return;
      }

      ctx.clearRect(0, 0, W, H);

      // 1) PS5 Studio Volumetric Spotlight & Cool Floor Bounce illuminating the emerging Home tiles
      const spotIn = smoothstep(0.0, 0.12, elapsed);
      const spotOut = 1 - smoothstep(0.65, 1.75, elapsed);
      drawPs5StudioLighting(ctx, elapsed + 2.4, spotIn * spotOut * 1.18);

      ctx.globalCompositeOperation = "lighter";

      // 2) Emblem Ignition Flash & Sweeping Golden-Champagne Wave Crest along the wipe boundary
      if (elapsed < 0.95) {
        const p = elapsed / 0.95;
        const flashGain = Math.sin(Math.min(1, p * 1.35) * Math.PI) * Math.pow(1 - p, 1.4);
        if (flashGain > 0.008) {
          // Center emblem shatter bloom
          const coreR = 140 + p * 540;
          const bloom = ctx.createRadialGradient(CX, CY - 10, 0, CX, CY - 10, coreR);
          bloom.addColorStop(0, `rgba(255, 248, 228, ${0.42 * flashGain})`);
          bloom.addColorStop(0.32, `rgba(255, 206, 124, ${0.22 * flashGain})`);
          bloom.addColorStop(0.65, `rgba(116, 208, 246, ${0.09 * flashGain})`);
          bloom.addColorStop(1, "rgba(40, 110, 200, 0)");
          ctx.fillStyle = bloom;
          ctx.fillRect(CX - coreR, CY - 10 - coreR, coreR * 2, coreR * 2);
        }

        // Sweeping diagonal golden wave crest riding across 1920x1080 over 0..0.82s
        const wp = clamp01(elapsed / 0.82);
        const easeW = 1 - Math.pow(1 - wp, 2.2);
        const crestX = -160 + easeW * (W + 420);
        const crestY = H * 0.82 - easeW * (H * 0.56);
        const crestAlpha = Math.sin(wp * Math.PI) * 0.34;
        if (crestAlpha > 0.006) {
          ctx.save();
          ctx.translate(crestX, crestY);
          ctx.rotate(-0.98); // aligned with diagonal wave front normal
          ctx.scale(0.42, 1.55);
          const cr = 760;
          const cg = ctx.createRadialGradient(0, 0, 10, 0, 0, cr);
          cg.addColorStop(0, `rgba(255, 240, 206, ${crestAlpha})`);
          cg.addColorStop(0.38, `rgba(255, 196, 108, ${crestAlpha * 0.58})`);
          cg.addColorStop(0.72, `rgba(130, 212, 240, ${crestAlpha * 0.22})`);
          cg.addColorStop(1, "rgba(40, 90, 150, 0)");
          ctx.fillStyle = cg;
          ctx.beginPath();
          ctx.arc(0, 0, cr, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        }
      }

      // 3) 880 Multi-Layer PS5 Particles (Emblem Vortex Shatter + Wave Curtain + Golden Bokeh River)
      ctx.lineCap = "round";
      for (let i = 0; i < motes.length; i++) {
        const m = motes[i];
        const localT = elapsed - m.delay;
        if (localT <= 0 || localT >= m.life) continue;

        const p = localT / m.life;
        m.prevX = m.x;
        m.prevY = m.y;

        const damp = Math.exp(-m.drag * dt);
        m.vx *= damp;
        m.vy = m.vy * damp - m.lift * dt * 0.35;

        // 2D curl-turbulence eddy so particle streams billow organically like PS5 GPU fluid dust
        const curlAngle = localT * m.curlFreq + m.curlPhase + m.x * 0.0022;
        const cxVel = -Math.sin(curlAngle) * m.curlAmp;
        const cyVel = Math.cos(curlAngle * 0.88) * m.curlAmp;

        m.x += (m.vx + cxVel) * dt;
        m.y += (m.vy + cyVel) * dt;

        if (m.x < -90 || m.x > W + 90 || m.y < -90 || m.y > H + 90) continue;

        const envIn = smoothstep(0.0, 0.09, p);
        const envOut = 1 - smoothstep(0.36, 1.0, p);
        const twinkle =
          m.tier === "bokeh"
            ? 0.84 + 0.16 * Math.sin(localT * m.twinkleFreq * 0.45 + m.twinklePhase)
            : 0.46 + 0.54 * Math.pow(0.5 + 0.5 * Math.sin(localT * m.twinkleFreq + m.twinklePhase), 1.4);

        const alpha = clamp01(m.alpha * envIn * envOut * twinkle);
        if (alpha <= 0.008) continue;

        const drawSize = m.size * (1 - p * 0.2);

        // Silky high-velocity comet shimmer streak during initial burst/wave surge
        if (m.trail > 0) {
          const dx = m.x - m.prevX;
          const dy = m.y - m.prevY;
          const stepDist = Math.hypot(dx, dy);
          if (stepDist > 2.2) {
            const streakScale = Math.min(3.4, m.trail * 2.4);
            ctx.globalAlpha = alpha * 0.52;
            ctx.strokeStyle =
              m.tone === "teal"
                ? "rgba(170, 236, 255, 0.9)"
                : m.tone === "gold"
                  ? "rgba(255, 214, 128, 0.92)"
                  : "rgba(255, 244, 216, 0.92)";
            ctx.lineWidth = Math.max(1.1, drawSize * 0.26);
            ctx.beginPath();
            ctx.moveTo(m.x, m.y);
            ctx.lineTo(m.x - dx * streakScale, m.y - dy * streakScale);
            ctx.stroke();
          }
        }

        const spr = sprites[m.tier][m.tone];
        ctx.globalAlpha = alpha;
        ctx.drawImage(spr, m.x - drawSize * 0.5, m.y - drawSize * 0.5, drawSize, drawSize);
      }

      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = "source-over";
      raf = requestAnimationFrame(frame);
    };

    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  }, [reduced]);

  if (reduced) return null;

  return (
    <canvas
      ref={canvasRef}
      data-ps5-boot-transition
      width={W}
      height={H}
      className="pointer-events-none absolute inset-0 z-[62] h-full w-full"
    />
  );
}
