// Original synthesized UI sound set with shared reverb, mono folddown and suspend support.
let ctx: AudioContext | null = null;
let master: GainNode | null = null;
let reverb: GainNode | null = null;
let enabled = true;
let volume = 0.7;
let mono = false;
let noiseBuf: AudioBuffer | null = null;

function applyChannelMode() {
  if (!master) return;
  master.channelCount = mono ? 1 : 2;
  master.channelCountMode = mono ? "explicit" : "max";
  master.channelInterpretation = "speakers";
}

function ac() {
  if (!ctx) {
    ctx = new AudioContext();
    master = ctx.createGain();
    master.gain.value = volume;
    applyChannelMode();
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -18;
    comp.ratio.value = 3;
    master.connect(comp).connect(ctx.destination);
    const len = Math.floor(ctx.sampleRate * 1.8);
    const ir = ctx.createBuffer(2, len, ctx.sampleRate);
    for (let c = 0; c < 2; c++) {
      const d = ir.getChannelData(c);
      for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, 3.2);
    }
    const conv = ctx.createConvolver();
    conv.buffer = ir;
    reverb = ctx.createGain();
    reverb.gain.value = 0.32;
    reverb.connect(conv).connect(master);
    noiseBuf = ctx.createBuffer(1, ctx.sampleRate, ctx.sampleRate);
    const n = noiseBuf.getChannelData(0);
    for (let i = 0; i < n.length; i++) n[i] = Math.random() * 2 - 1;
  }
  if (ctx.state === "suspended") void ctx.resume();
  return ctx;
}

export const sound = {
  unlock() { ac(); },
  get ready() { return !!ctx && ctx.state === "running"; },
  setEnabled(v: boolean) { enabled = v; if (!v) pad.stop(); },
  setVolume(v: number) { volume = v; if (master && ctx) master.gain.setTargetAtTime(v, ctx.currentTime, 0.05); },
  setMono(v: boolean) { mono = v; applyChannelMode(); },
  suspend() {
    pad.stop(0.05);
    if (ctx && ctx.state === "running") void ctx.suspend();
  },
  get enabled() { return enabled; },
};

type Voice = { f: number; to?: number; type?: OscillatorType; dur: number; gain: number; at?: number; attack?: number; pan?: number; wet?: number };

function out(pan = 0, wet = 0) {
  const c = ctx!;
  const p = c.createStereoPanner();
  p.pan.value = mono ? 0 : pan;
  p.connect(master!);
  if (wet) {
    const w = c.createGain();
    w.gain.value = wet;
    p.connect(w).connect(reverb!);
  }
  return p;
}

function tone(v: Voice) {
  const c = ctx!;
  const t = c.currentTime + (v.at ?? 0);
  const o = c.createOscillator();
  const g = c.createGain();
  o.type = v.type ?? "sine";
  o.frequency.setValueAtTime(v.f, t);
  if (v.to) o.frequency.exponentialRampToValueAtTime(v.to, t + v.dur * 0.8);
  g.gain.setValueAtTime(0, t);
  g.gain.linearRampToValueAtTime(v.gain, t + (v.attack ?? 0.004));
  g.gain.exponentialRampToValueAtTime(0.0001, t + v.dur);
  o.connect(g).connect(out(v.pan, v.wet));
  o.start(t);
  o.stop(t + v.dur + 0.05);
}

function air(opts: { from: number; to: number; dur: number; gain: number; at?: number; pan?: number; q?: number; type?: BiquadFilterType; wet?: number }) {
  const c = ctx!;
  const t = c.currentTime + (opts.at ?? 0);
  const s = c.createBufferSource();
  s.buffer = noiseBuf;
  const f = c.createBiquadFilter();
  f.type = opts.type ?? "bandpass";
  f.Q.value = opts.q ?? 1.2;
  f.frequency.setValueAtTime(opts.from, t);
  f.frequency.exponentialRampToValueAtTime(opts.to, t + opts.dur);
  const g = c.createGain();
  g.gain.setValueAtTime(0, t);
  g.gain.linearRampToValueAtTime(opts.gain, t + Math.min(0.02, opts.dur / 3));
  g.gain.exponentialRampToValueAtTime(0.0001, t + opts.dur);
  s.connect(f).connect(g).connect(out(opts.pan, opts.wet));
  s.start(t, Math.random() * 0.5);
  s.stop(t + opts.dur + 0.05);
}

function bell(
  f: number,
  at = 0,
  gain = 0.05,
  dur = 1.4,
  pan = 0,
  wet = 0.5,
  ratio = 3.5,
  modIndex = 2.2,
) {
  const c = ctx!;
  const t = c.currentTime + at;
  const car = c.createOscillator();
  const mod = c.createOscillator();
  const mg = c.createGain();
  const g = c.createGain();
  car.frequency.value = f;
  mod.frequency.value = f * ratio;
  mg.gain.setValueAtTime(f * modIndex, t);
  mg.gain.exponentialRampToValueAtTime(f * 0.04, t + dur * 0.72);
  mod.connect(mg).connect(car.frequency);
  g.gain.setValueAtTime(0, t);
  g.gain.linearRampToValueAtTime(gain, t + 0.004);
  g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
  car.connect(g).connect(out(pan, wet));
  car.start(t);
  mod.start(t);
  car.stop(t + dur + 0.05);
  mod.stop(t + dur + 0.05);
}

let lastMove = 0;
let alt = 0;
const live = () => enabled && !!ctx && (ac(), true);
export type Dir = "left" | "right" | "up" | "down";
const PAN: Record<Dir, number> = { left: -0.35, right: 0.35, up: 0, down: 0 };

export const sfx = {
  move(dir?: Dir) {
    if (!live()) return;
    const n = performance.now();
    if (n - lastMove < 40) return;
    lastMove = n;
    const pan = dir ? PAN[dir] : 0;
    const k = 1 + (alt++ % 2) * 0.03;
    air({ from: 2800, to: 5200, dur: 0.06, gain: 0.05, pan, q: 1.6 });
    tone({ f: 1760 * k, to: 1640 * k, dur: 0.085, gain: 0.03, pan, wet: 0.08 });
  },
  tick(dir?: Dir) {
    if (!live()) return;
    const n = performance.now();
    if (n - lastMove < 35) return;
    lastMove = n;
    const pan = dir ? PAN[dir] * 0.7 : 0;
    tone({ f: 2480, to: 2350, dur: 0.05, gain: 0.025, pan });
    air({ from: 5000, to: 7000, dur: 0.035, gain: 0.025, pan, q: 2 });
  },
  tab() {
    if (!live()) return;
    air({ from: 900, to: 3600, dur: 0.16, gain: 0.05, q: 0.8 });
    tone({ f: 1175, to: 1568, dur: 0.12, gain: 0.03, wet: 0.15 });
  },
  edge() {
    if (!live()) return;
    tone({ f: 240, to: 170, type: "triangle", dur: 0.11, gain: 0.06 });
    air({ from: 600, to: 300, dur: 0.06, gain: 0.03, type: "lowpass" });
  },
  confirm() {
    if (!live()) return;
    air({ from: 2000, to: 6000, dur: 0.08, gain: 0.04 });
    tone({ f: 1318, dur: 0.24, gain: 0.045, wet: 0.25 });
    tone({ f: 1976, dur: 0.3, gain: 0.03, at: 0.045, wet: 0.3 });
  },
  back() {
    if (!live()) return;
    air({ from: 4200, to: 1600, dur: 0.1, gain: 0.035 });
    tone({ f: 1480, to: 920, dur: 0.15, gain: 0.04, wet: 0.15 });
  },
  toggle(on: boolean) {
    if (!live()) return;
    const [a, b] = on ? [1568, 2093] : [2093, 1397];
    tone({ f: a, dur: 0.06, gain: 0.035 });
    tone({ f: b, dur: 0.1, gain: 0.035, at: 0.055, wet: 0.12 });
  },
  slider(v: number) {
    if (!live()) return;
    tone({ f: 700 + v * 1400, dur: 0.045, gain: 0.03 });
  },
  open() {
    if (!live()) return;
    air({ from: 350, to: 2600, dur: 0.3, gain: 0.05, type: "lowpass", q: 0.7 });
    tone({ f: 660, to: 990, dur: 0.35, gain: 0.02, attack: 0.08, wet: 0.35 });
  },
  trophy(tier: "bronze" | "silver" | "gold" | "platinum" = "bronze") {
    if (!live()) return;
    if (tier === "platinum") {
      sfx.platinum();
      return;
    }
    if (tier === "bronze") {
      // Warm forged copper-bronze: crisp 2-note fifth chime (~0.85s, non-intrusive)
      tone({ f: 440, type: "triangle", dur: 0.36, gain: 0.032, attack: 0.006, wet: 0.24 });
      bell(880, 0, 0.05, 0.72, -0.14, 0.34, 2.76, 1.72);
      bell(1318.5, 0.085, 0.046, 0.85, 0.14, 0.4, 2.76, 1.62);
      air({ from: 1800, to: 4200, dur: 0.15, gain: 0.022, at: 0.015, q: 1.4, wet: 0.24 });
      return;
    }
    if (tier === "silver") {
      // Sleek brushed sterling: luminous 3-note crystalline chime (~1.15s)
      tone({ f: 493.88, type: "sine", dur: 0.56, gain: 0.028, attack: 0.01, wet: 0.4 });
      bell(987.77, 0, 0.046, 0.92, -0.22, 0.46, 3.5, 2.1);
      bell(1479.98, 0.08, 0.047, 1.05, 0.04, 0.5, 3.5, 2.25);
      bell(1975.53, 0.16, 0.043, 1.2, 0.24, 0.56, 3.5, 2.4);
      air({ from: 3200, to: 8600, dur: 0.36, gain: 0.026, at: 0.07, type: "highpass", q: 0.8, wet: 0.52 });
      return;
    }
    // Gold: triumphant imperial fanfare with warm velvet chord bloom & 4-note arpeggio (~1.65s)
    const c = ctx!;
    const t = c.currentTime;
    const lp = c.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.setValueAtTime(460, t);
    lp.frequency.exponentialRampToValueAtTime(2400, t + 0.65);
    const padGain = c.createGain();
    padGain.gain.setValueAtTime(0, t);
    padGain.gain.linearRampToValueAtTime(0.042, t + 0.2);
    padGain.gain.exponentialRampToValueAtTime(0.0001, t + 1.55);
    lp.connect(padGain).connect(out(0, 0.52));
    [293.66, 440, 587.33].forEach((f, idx) => {
      const o = c.createOscillator();
      o.type = idx === 1 ? "triangle" : "sine";
      o.frequency.value = f;
      o.detune.value = (idx - 1) * 5;
      o.connect(lp);
      o.start(t);
      o.stop(t + 1.6);
    });
    bell(1174.66, 0, 0.052, 1.1, -0.26, 0.52, 3.0, 2.2);
    bell(1479.98, 0.08, 0.052, 1.2, 0.18, 0.55, 3.0, 2.3);
    bell(1760.0, 0.16, 0.049, 1.35, -0.14, 0.58, 3.25, 2.4);
    bell(2349.32, 0.24, 0.047, 1.6, 0.24, 0.64, 3.5, 2.6);
    air({ from: 4200, to: 10500, dur: 0.72, gain: 0.028, at: 0.14, type: "highpass", q: 0.6, wet: 0.6 });
  },
  platinum() {
    if (!live()) return;
    const c = ctx!;
    const t = c.currentTime;
    // Act 0-1 (0.00s): Deep sapphire sub-impact & anamorphic air swell
    tone({ f: 104, to: 65.4, type: "sine", dur: 1.45, gain: 0.072, attack: 0.024, wet: 0.36 });
    air({ from: 900, to: 8800, dur: 0.68, gain: 0.034, at: 0.06, type: "bandpass", q: 0.9, wet: 0.56 });
    // Act 2 (0.20s): Sweeping cathedral crystalline pad (Cmaj9 voicing)
    const lp = c.createBiquadFilter();
    lp.type = "lowpass";
    lp.Q.value = 1.6;
    lp.frequency.setValueAtTime(200, t);
    lp.frequency.exponentialRampToValueAtTime(3400, t + 1.75);
    lp.frequency.exponentialRampToValueAtTime(1150, t + 4.1);
    const g = c.createGain();
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(0.068, t + 0.82);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 4.25);
    lp.connect(g).connect(out(0, 0.68));
    [130.81, 196.0, 261.63, 329.63, 493.88].forEach((f, i) => {
      const o = c.createOscillator();
      o.type = i % 2 ? "triangle" : "sawtooth";
      o.frequency.value = f;
      o.detune.value = (i - 2) * 6;
      o.connect(lp);
      o.start(t);
      o.stop(t + 4.35);
    });
    // Act 2 (0.24s): Cascading 7-note diamond chime ladder synced with shockwave & spark burst
    const ladder = [1046.5, 1318.51, 1567.98, 1975.53, 2093.0, 2637.02, 3135.96];
    ladder.forEach((f, i) =>
      bell(
        f,
        0.24 + i * 0.1,
        i === ladder.length - 1 ? 0.054 : 0.045,
        i === ladder.length - 1 ? 2.45 : 1.75,
        (i % 2 ? 0.32 : -0.32) * (0.6 + i * 0.06),
        0.68,
        3.5,
        2.5,
      ),
    );
    // Act 3 (1.04s): Celestial diamond starlight shimmer synced with game title reveal
    bell(4186.01, 1.04, 0.024, 2.3, 0, 0.78, 4.0, 1.8);
    air({ from: 6000, to: 13500, dur: 2.35, gain: 0.028, at: 0.8, type: "highpass", q: 0.5, wet: 0.8 });
  },
  boot() {
    if (!live()) return;
    const c = ctx!;
    const t = c.currentTime;
    // Deep oceanic sub-pulse & silky intake breath
    tone({ f: 98.0, to: 73.42, type: "sine", dur: 2.35, gain: 0.048, attack: 0.24, wet: 0.45 });
    air({ from: 420, to: 5400, dur: 1.35, gain: 0.024, at: 0.05, type: "bandpass", q: 0.85, wet: 0.58 });
    // Ethereal PS5-style Gmaj9 stereo pad swell
    const lp = c.createBiquadFilter();
    lp.type = "lowpass";
    lp.Q.value = 1.25;
    lp.frequency.setValueAtTime(240, t);
    lp.frequency.exponentialRampToValueAtTime(2350, t + 1.15);
    lp.frequency.exponentialRampToValueAtTime(860, t + 2.85);
    const g = c.createGain();
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(0.052, t + 0.72);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 2.95);
    lp.connect(g).connect(out(0, 0.66));
    [196.0, 293.66, 369.99, 440.0, 587.33].forEach((f, i) => {
      const o = c.createOscillator();
      o.type = i % 2 === 0 ? "sine" : "triangle";
      o.frequency.value = f;
      o.detune.value = (i - 2) * 5.5;
      o.connect(lp);
      o.start(t);
      o.stop(t + 3.05);
    });
    // Crystalline champagne-gold bell bloom on emblem ignition
    bell(1174.66, 0.52, 0.034, 2.1, -0.18, 0.68, 3.5, 1.9);
    bell(1479.98, 0.64, 0.03, 2.25, 0.18, 0.72, 3.5, 2.0);
    bell(1760.0, 0.78, 0.026, 2.4, 0, 0.76, 4.0, 1.7);
    air({ from: 4800, to: 11200, dur: 1.85, gain: 0.018, at: 0.58, type: "highpass", q: 0.55, wet: 0.78 });
  },
  bootReveal() {
    if (!live()) return;
    // Stereo left-to-right PS5 particle wave whoosh + cascading golden stardust shimmer
    air({ from: 680, to: 4800, dur: 0.52, gain: 0.032, pan: -0.28, type: "bandpass", q: 0.9, wet: 0.55 });
    air({ from: 2600, to: 10800, dur: 0.92, gain: 0.024, at: 0.08, pan: 0.26, type: "highpass", q: 0.65, wet: 0.74 });
    [1567.98, 1975.53, 2349.32, 2959.96].forEach((f, i) =>
      bell(f, 0.04 + i * 0.065, 0.022 - i * 0.003, 1.35, -0.24 + i * 0.16, 0.72, 3.5, 1.65),
    );
  },
};

class Pad {
  private nodes: { o: OscillatorNode; g: GainNode }[] = [];
  private bus: GainNode | null = null;
  private timer = 0;
  private lfo: OscillatorNode | null = null;
  root = 0;
  start(rootHz: number) {
    if (!enabled || !ctx) return;
    if (this.bus && this.root === rootHz) return;
    this.stop(0.25);
    const c = ac();
    this.root = rootHz;
    const bus = c.createGain();
    const lp = c.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.value = 900;
    const lfo = c.createOscillator();
    const lfoGain = c.createGain();
    lfo.frequency.value = 0.08;
    lfoGain.gain.value = 400;
    lfo.connect(lfoGain).connect(lp.frequency);
    lfo.start();
    this.lfo = lfo;
    bus.gain.setValueAtTime(0, c.currentTime);
    bus.gain.linearRampToValueAtTime(0.05, c.currentTime + 1.2);
    const send = c.createGain();
    send.gain.value = 0.7;
    bus.connect(lp);
    lp.connect(master!);
    lp.connect(send).connect(reverb!);
    this.bus = bus;
    const chords = [[1, 1.26, 1.5, 2], [0.89, 1.12, 1.33, 1.78], [0.75, 1, 1.26, 1.5], [0.84, 1.06, 1.26, 1.68]];
    let step = 0;
    const play = () => {
      const t = c.currentTime;
      this.nodes.forEach(({ o, g }) => {
        g.gain.setTargetAtTime(0, t, 0.6);
        o.stop(t + 3);
      });
      this.nodes = chords[step++ % chords.length].map((m, i) => {
        const o = c.createOscillator();
        const g = c.createGain();
        o.type = i === 0 ? "sine" : "triangle";
        o.frequency.value = rootHz * m;
        o.detune.value = (i - 1.5) * 6;
        g.gain.setValueAtTime(0, t);
        g.gain.linearRampToValueAtTime(0.22 / (i + 1), t + 1.4);
        o.connect(g).connect(bus);
        o.start(t);
        return { o, g };
      });
    };
    play();
    this.timer = window.setInterval(play, 4200);
  }
  stop(fade = 0.6) {
    window.clearInterval(this.timer);
    if (!ctx || !this.bus) return;
    const t = ctx.currentTime;
    this.bus.gain.cancelScheduledValues(t);
    this.bus.gain.setTargetAtTime(0, t, fade / 3);
    this.nodes.forEach(({ o }) => o.stop(t + fade + 0.5));
    this.lfo?.stop(t + fade + 0.5);
    this.lfo = null;
    this.nodes = [];
    this.bus = null;
    this.root = 0;
  }
}
export const pad = new Pad();
