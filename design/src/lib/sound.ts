// Original, synthesized UI sounds and a soft ambient "theme" pad. No console audio is reproduced.
let ctx: AudioContext | null = null;
let master: GainNode | null = null;
let enabled = true;
let volume = 0.7;

function ac() {
  if (!ctx) {
    ctx = new AudioContext();
    master = ctx.createGain();
    master.gain.value = volume;
    master.connect(ctx.destination);
  }
  if (ctx.state === "suspended") void ctx.resume();
  return ctx;
}

export const sound = {
  unlock() { ac(); },
  get ready() { return !!ctx && ctx.state === "running"; },
  setEnabled(v: boolean) { enabled = v; if (!v) pad.stop(); },
  setVolume(v: number) { volume = v; if (master) master.gain.value = v; },
  get enabled() { return enabled; },
};

let lastMove = 0;
function blip(freqs: number[], dur: number, type: OscillatorType, gain: number, spacing = 0) {
  if (!enabled || !ctx) return;
  const c = ac();
  freqs.forEach((f, i) => {
    const t = c.currentTime + i * spacing;
    const o = c.createOscillator();
    const g = c.createGain();
    o.type = type;
    o.frequency.setValueAtTime(f, t);
    o.frequency.exponentialRampToValueAtTime(f * 0.82, t + dur);
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(gain, t + 0.006);
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    o.connect(g).connect(master!);
    o.start(t);
    o.stop(t + dur + 0.02);
  });
}

export const sfx = {
  move() {
    const n = performance.now();
    if (n - lastMove < 45) return; // rate-limit like the shipped navigation sound
    lastMove = n;
    blip([2200], 0.085, "sine", 0.05);
  },
  confirm() { blip([1320, 1980], 0.17, "sine", 0.06, 0.045); },
  back() { blip([1500, 980], 0.14, "sine", 0.05, 0.04); },
  trophy() { blip([1046, 1568, 2093], 0.5, "triangle", 0.05, 0.08); },
  platinum() { blip([784, 1046, 1318, 1568, 2093, 2637], 0.9, "triangle", 0.055, 0.09); },
  boot() { blip([392, 587, 784, 1175], 1.6, "sine", 0.05, 0.22); },
};

// Ambient pad that stands in for a game's theme song during the music stage.
class Pad {
  private nodes: { o: OscillatorNode; g: GainNode }[] = [];
  private bus: GainNode | null = null;
  private timer = 0;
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
    lp.frequency.value = 1100;
    bus.gain.setValueAtTime(0, c.currentTime);
    bus.gain.linearRampToValueAtTime(0.05, c.currentTime + 1.2);
    bus.connect(lp).connect(master!);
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
    const nodes = this.nodes;
    nodes.forEach(({ o }) => o.stop(t + fade + 0.5));
    this.nodes = [];
    this.bus = null;
    this.root = 0;
  }
}
export const pad = new Pad();
