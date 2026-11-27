import { useEffect, useRef } from "react";

export type Action =
  | "left" | "right" | "up" | "down"
  | "confirm" | "back" | "square" | "triangle"
  | "options" | "quick" | "l1" | "r1" | "power";

type Handler = (a: Action) => boolean | void;
type Entry = { ref: { current: Handler } };

// Topmost enabled handler receives input; return false to pass it down the stack.
const stack: Entry[] = [];
const anyListeners = new Set<(a: Action) => void>();

export function dispatch(a: Action) {
  anyListeners.forEach((l) => l(a));
  for (let i = stack.length - 1; i >= 0; i--) {
    if (stack[i].ref.current(a) !== false) return;
  }
}

export function useActions(handler: Handler, enabled = true) {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => {
    if (!enabled) return;
    const e: Entry = { ref };
    stack.push(e);
    return () => {
      const i = stack.indexOf(e);
      if (i >= 0) stack.splice(i, 1);
    };
  }, [enabled]);
}

export function useAnyInput(fn: (a: Action) => void) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    const l = (a: Action) => ref.current(a);
    anyListeners.add(l);
    return () => void anyListeners.delete(l);
  }, []);
}

const KEYS: Record<string, Action> = {
  ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down",
  a: "left", d: "right", w: "up", s: "down",
  Enter: "confirm", " ": "confirm",
  Escape: "back", Backspace: "back",
  x: "square", t: "triangle", o: "options", F10: "options",
  q: "quick", "[": "l1", "]": "r1", p: "power",
};

let installed = false;
export function installInput() {
  if (installed) return;
  installed = true;
  window.addEventListener("keydown", (e) => {
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (e.ctrlKey && e.altKey && e.code === "Space") {
      e.preventDefault();
      dispatch("quick");
      return;
    }
    const a = KEYS[k];
    if (!a || e.metaKey || e.ctrlKey) return;
    e.preventDefault();
    dispatch(a);
  });

  // Standard Gamepad mapping, with an initial delay and repeat for held directions.
  const BUTTONS: Record<number, Action> = {
    0: "confirm", 1: "back", 2: "square", 3: "triangle", 4: "l1", 5: "r1",
    8: "quick", 9: "options", 16: "quick",
    12: "up", 13: "down", 14: "left", 15: "right",
  };
  const held = new Map<string, number>();
  const tick = () => {
    const now = performance.now();
    const pads = navigator.getGamepads?.() ?? [];
    const active = new Set<string>();
    for (const p of pads) {
      if (!p) continue;
      p.buttons.forEach((b, i) => b.pressed && BUTTONS[i] && active.add(BUTTONS[i]));
      const [x = 0, y = 0] = p.axes;
      if (x < -0.55) active.add("left");
      if (x > 0.55) active.add("right");
      if (y < -0.55) active.add("up");
      if (y > 0.55) active.add("down");
    }
    for (const a of active) {
      const next = held.get(a);
      if (next === undefined) {
        dispatch(a as Action);
        held.set(a, now + 360);
      } else if (now >= next && ["left", "right", "up", "down"].includes(a)) {
        dispatch(a as Action);
        held.set(a, now + 110);
      }
    }
    for (const a of [...held.keys()]) if (!active.has(a)) held.delete(a);
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}
