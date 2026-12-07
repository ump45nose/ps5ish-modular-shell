import type { GameSource } from "./bridge";

export type SortDirection = "asc" | "desc";

export interface LibraryViewState {
  tab: number;
  plat: GameSource | "all";
  genre: string;
  sort: number;
  direction: SortDirection;
  query: string;
  openColId: string | null;
  openHidden: boolean;
  focusIndex: number;
  focusedGameId: string | null;
  scrollTop: number;
  zone: "head" | "grid";
  head: number;
}

export const DEFAULT_LIBRARY_STATE: LibraryViewState = {
  tab: 0,
  plat: "all",
  genre: "",
  sort: 0,
  direction: "desc",
  query: "",
  openColId: null,
  openHidden: false,
  focusIndex: 0,
  focusedGameId: null,
  scrollTop: 0,
  zone: "grid",
  head: 0,
};

let savedState: LibraryViewState = { ...DEFAULT_LIBRARY_STATE };

export function getLibraryViewState(): LibraryViewState {
  return savedState;
}

export function setLibraryViewState(next: Partial<LibraryViewState>): LibraryViewState {
  savedState = { ...savedState, ...next };
  return savedState;
}

export function resetLibraryViewState(): LibraryViewState {
  savedState = { ...DEFAULT_LIBRARY_STATE };
  return savedState;
}
