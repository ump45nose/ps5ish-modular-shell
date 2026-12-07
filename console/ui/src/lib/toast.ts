import { useSyncExternalStore } from "react";
import type { GameView, TrophyDisplayTier } from "./bridge";

export type Toast = {
  id: number;
  kind: "info" | "error" | "trophy" | "platinum";
  title: string;
  body?: string;
  tier?: TrophyDisplayTier;
  icon?: string | null;
  image?: string | null;
};

let list: Toast[] = [];
let seq = 0;
const subs = new Set<() => void>();
const emit = () => subs.forEach((s) => s());

export const toast = {
  push(t: Omit<Toast, "id">) {
    const item: Toast = { ...t, id: ++seq };
    list = [...list, item];
    emit();
    const ttl = t.kind === "platinum" ? 6500 : t.kind === "trophy" ? 4800 : t.kind === "error" ? 4200 : 3200;
    window.setTimeout(() => {
      list = list.filter((x) => x.id !== item.id);
      emit();
    }, ttl);
  },
};

export function useToasts() {
  return useSyncExternalStore(
    (cb) => {
      subs.add(cb);
      return () => subs.delete(cb);
    },
    () => list,
  );
}

export type Celebration = {
  game: GameView;
  date: string;
  replay?: boolean;
  totalTrophies?: number;
  tierCounts?: { gold: number; silver: number; bronze: number };
};
let current: Celebration | null = null;
const csubs = new Set<() => void>();

export const celebrate = {
  show(c: Celebration) {
    current = c;
    csubs.forEach((s) => s());
  },
  hide() {
    current = null;
    csubs.forEach((s) => s());
  },
};

export function useCelebration() {
  return useSyncExternalStore(
    (cb) => {
      csubs.add(cb);
      return () => csubs.delete(cb);
    },
    () => current,
  );
}
