import { useEffect, useRef } from "react";
import {
  onGamepadAction,
  onInputReset,
  onPrepareSuspend,
  type GamepadAction,
  type GamepadActionEvent,
} from "./bridge";

export type Action =
  | "left"
  | "right"
  | "up"
  | "down"
  | "confirm"
  | "back"
  | "square"
  | "triangle"
  | "options"
  | "quick"
  | "l1"
  | "r1"
  | "power";

type Handler = (a: Action) => boolean | void;
type Entry = { ref: { current: Handler } };

// Topmost enabled handler receives input; return false to pass it down the stack.
const stack: Entry[] = [];
const anyListeners = new Set<(a: Action) => void>();
const rawGamepadListeners = new Set<(ev: GamepadActionEvent) => void>();
const heldGamepadActions = new Map<string, GamepadActionEvent>();

let virtualKeyboardOpen = false;

export function setVirtualKeyboardOpen(open: boolean) {
  virtualKeyboardOpen = open;
}

export function isVirtualKeyboardOpen(): boolean {
  return virtualKeyboardOpen;
}

export function clearInputState() {
  heldGamepadActions.clear();
}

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
    return () => {
      anyListeners.delete(l);
    };
  }, []);
}

export function useGamepadEvents(fn: (ev: GamepadActionEvent) => void, enabled = true) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!enabled) return;
    const l = (ev: GamepadActionEvent) => ref.current(ev);
    rawGamepadListeners.add(l);
    return () => {
      rawGamepadListeners.delete(l);
    };
  }, [enabled]);
}

const KEYS: Record<string, Action> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
  a: "left",
  d: "right",
  w: "up",
  s: "down",
  Enter: "confirm",
  " ": "confirm",
  Escape: "back",
  Backspace: "back",
  x: "square",
  t: "triangle",
  o: "options",
  F10: "options",
  q: "quick",
  "[": "l1",
  "]": "r1",
  p: "power",
};

const GAMEPAD_MAP: Record<GamepadAction, Action> = {
  up: "up",
  down: "down",
  left: "left",
  right: "right",
  confirm: "confirm",
  back: "back",
  square: "square",
  triangle: "triangle",
  options: "options",
  l1: "l1",
  r1: "r1",
  home: "quick",
};

function isTextInputFocused(target: EventTarget | null): boolean {
  const el = (target instanceof HTMLElement ? target : document.activeElement) as HTMLElement | null;
  if (!el) return false;
  const tag = el.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  return el.isContentEditable;
}

let installed = false;

export function installInput() {
  if (installed) return;
  installed = true;

  // Foreground keyboard mapping with text-input / OSK guard.
  window.addEventListener("keydown", (e) => {
    if (document.visibilityState !== "visible" || !document.hasFocus()) return;

    if (e.ctrlKey && e.altKey && e.code === "Space") {
      e.preventDefault();
      dispatch("quick");
      return;
    }

    if (e.metaKey || e.ctrlKey || e.altKey) return;

    const textFocused = isTextInputFocused(e.target);
    if (textFocused || virtualKeyboardOpen) {
      // Never fire single-key shortcuts (such as Q, WASD, X, T, O, P) while typing or OSK is active.
      if (e.key.length === 1 || e.key === "Backspace" || e.key === " ") return;
      if (textFocused && e.key !== "Escape") return;
    }

    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const a = KEYS[k];
    if (!a) return;
    e.preventDefault();
    dispatch(a);
  });

  // Consume authoritative backend gamepad:action events (supports press/repeat/release).
  onGamepadAction((ev) => {
    const key = `${ev.deviceId}:${ev.action}`;
    if (ev.phase === "release") {
      heldGamepadActions.delete(key);
      rawGamepadListeners.forEach((l) => l(ev));
      return;
    }
    heldGamepadActions.set(key, ev);
    rawGamepadListeners.forEach((l) => l(ev));
    const mapped = GAMEPAD_MAP[ev.action];
    if (mapped) dispatch(mapped);
  });

  // Clear held state on window blur, hide, suspend, or power resume.
  window.addEventListener("blur", clearInputState);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") clearInputState();
  });
  onPrepareSuspend(clearInputState);
  onInputReset(clearInputState);
}
