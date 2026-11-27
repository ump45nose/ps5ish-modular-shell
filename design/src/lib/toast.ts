import { useSyncExternalStore } from "react";
import type { Tier } from "../data/games";

export type Toast = { id: number; kind: "info" | "trophy" | "platinum"; title: string; body?: string; tier?: Tier; icon?: string; image?: string };
let list: Toast[] = [];
let seq = 0;
const subs = new Set<() => void>();
const emit = () => subs.forEach((s) => s());

export const toast = {
  push(t: Omit<Toast, "id">) {
    const item = { ...t, id: ++seq };
    list = [...list, item];
    emit();
    window.setTimeout(() => {
      list = list.filter((x) => x.id !== item.id);
      emit();
    }, t.kind === "platinum" ? 6500 : t.kind === "trophy" ? 4800 : 3200);
  },
};

export function useToasts() {
  return useSyncExternalStore((cb) => (subs.add(cb), () => subs.delete(cb)), () => list);
}

// Full-screen platinum celebration request.
export type Celebration = { game: import("../data/games").Game; date: string; replay?: boolean };
let current: Celebration | null = null;
const csubs = new Set<() => void>();
export const celebrate = {
  show(c: Celebration) { current = c; csubs.forEach((s) => s()); },
  hide() { current = null; csubs.forEach((s) => s()); },
};
export function useCelebration() {
  return useSyncExternalStore((cb) => (csubs.add(cb), () => csubs.delete(cb)), () => current);
}
