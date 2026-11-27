// Original synthesized UI sound set (no console audio is reproduced).
// Shared reverb bus, filtered-noise "air" transients, directional panning and FM bells.
let ctx: AudioContext | null = null;
let master: GainNode | null = null;
let reverb: GainNode | null = null;
let enabled = true;
let volume = 0.7;
let noiseBuf: AudioBuffer | null = null;

function ac() {
  if (!ctx) {
    ctx = new AudioContext();
    master = ctx.createGain();
    master.gain.value = volume;
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -18;
    comp.ratio.value = 3;
    master.connect(comp).connect(ctx.destination);
    // Synthesized stereo impulse response, ~1.8 s decay.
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
  setVolume(v: number) { volume = v; if (master) master.gain.setTargetAtTime(v, ctx!.currentTime, 0.05); },
  get enabled() { return enabled; },
};

type Voice = { f: number; to?: number; type?: OscillatorType; dur: number; gain: number; at?: number; attack?: number; pan?: number; wet?: number };

function out(pan = 0, wet = 0) {
  const c = ctx!;
  const p = c.createStereoPanner();
  p.pan.value = pan;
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

/** Two-operator FM bell. */
function bell(f: number, at = 0, gain = 0.05, dur = 1.4, pan = 0, wet = 0.5) {
  const c = ctx!;
  const t = c.currentTime + at;
  const car = c.createOscillator();
  const mod = c.createOscillator();
  const mg = c.createGain();
  const g = c.createGain();
  car.frequency.value = f;
  mod.frequency.value = f * 3.5;
  mg.gain.setValueAtTime(f * 2.2, t);
  mg.gain.exponentialRampToValueAtTime(f * 0.05, t + dur * 0.7);
  mod.connect(mg).connect(car.frequency);
  g.gain.setValueAtTime(0, t);
  g.gain.linearRampToValueAtTime(gain, t + 0.005);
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
  /** Rail / list movement: soft air transient with a short sine, panned toward the direction. */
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
  /** Dense grid movement: lighter and higher than move(). */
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
  trophy() {
    if (!live()) return;
    bell(1046, 0, 0.05, 1.3, -0.15);
    bell(1568, 0.09, 0.04, 1.5, 0.15);
    bell(2093, 0.18, 0.025, 1.6, 0);
  },
  platinum() {
    if (!live()) return;
    const c = ctx!;
    // Low swell that opens up under the arpeggio.
    const t = c.currentTime;
    const lp = c.createBiquadFilter();
    lp.type = "lowpass";
    lp.frequency.setValueAtTime(200, t);
    lp.frequency.exponentialRampToValueAtTime(2400, t + 2.2);
    const g = c.createGain();
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(0.06, t + 1.2);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 4.2);
    lp.connect(g).connect(out(0, 0.6));
    [130.8, 196, 261.6, 329.6].forEach((f, i) => {
      const o = c.createOscillator();
      o.type = i % 2 ? "triangle" : "sawtooth";
      o.frequency.value = f;
      o.detune.value = (i - 1.5) * 7;
      o.connect(lp);
      o.start(t);
      o.stop(t + 4.3);
    });
    [1046, 1318, 1568, 2093, 2637, 3136].forEach((f, i) => bell(f, 0.35 + i * 0.11, 0.045, 1.8, (i % 2 ? 0.25 : -0.25), 0.6));
    air({ from: 6000, to: 12000, dur: 2.4, gain: 0.025, at: 1.0, type: "highpass", q: 0.5, wet: 0.8 });
  },
  boot() {
    if (!live()) return;
    [392, 587, 784].forEach((f, i) => tone({ f, dur: 2.2, gain: 0.03, attack: 0.5, at: i * 0.18, wet: 0.6 }));
    bell(1175, 0.7, 0.035, 2.2, 0, 0.7);
    air({ from: 300, to: 4000, dur: 1.4, gain: 0.03, type: "lowpass", q: 0.6, wet: 0.5 });
  },
};

// Ambient pad standing in for a game's theme song during the music stage.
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
