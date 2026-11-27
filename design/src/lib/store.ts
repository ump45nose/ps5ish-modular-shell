import { useSyncExternalStore } from "react";
import { GAMES, type Game } from "../data/games";

// Prototype-only mutable state: favourites and simulated trophy unlocks.
type State = { favorites: Set<number>; unlocked: Set<string>; version: number };
const state: State = { favorites: new Set(GAMES.filter((g) => g.favorite).map((g) => g.appid)), unlocked: new Set(), version: 0 };
const subs = new Set<() => void>();
const emit = () => { state.version++; subs.forEach((s) => s()); };

export const store = {
  toggleFavorite(id: number) {
    if (state.favorites.has(id)) state.favorites.delete(id); else state.favorites.add(id);
    emit();
  },
  unlock(id: string) { state.unlocked.add(id); emit(); },
  isFavorite: (id: number) => state.favorites.has(id),
};

export function useStore() {
  useSyncExternalStore((cb) => (subs.add(cb), () => subs.delete(cb)), () => state.version);
  return state;
}

/** Game with simulated unlocks applied. */
export function live(g: Game, s: State): Game {
  const extra = g.trophies.filter((t) => !t.earned && s.unlocked.has(t.id));
  if (!extra.length) return { ...g, favorite: s.favorites.has(g.appid) };
  const trophies = g.trophies.map((t) => (s.unlocked.has(t.id) ? { ...t, earned: true, hidden: false, date: "刚刚", name: t.hidden ? "最后的誓言" : t.name } : t));
  const earned = Math.min(g.achTotal, g.earned + extra.filter((t) => t.tier !== "platinum").length);
  const tiers = structuredClone(g.tiers);
  extra.forEach((t) => (tiers[t.tier].earned = Math.min(tiers[t.tier].total, tiers[t.tier].earned + 1)));
  return { ...g, trophies, earned, tiers, favorite: s.favorites.has(g.appid) };
}
