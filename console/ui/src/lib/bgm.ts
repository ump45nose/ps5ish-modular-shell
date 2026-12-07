import { useSyncExternalStore } from "react";
import {
  onPrepareSuspend,
  resolveMediaUrl,
  type GameTrack,
  type GameView,
} from "./bridge";
import { pad, sound } from "./sound";

export interface BgmTrackItem {
  title: string;
  url: string | null;
  source: string;
}

export interface BgmSnapshot {
  gameId: string | null;
  trackIndex: number;
  activeTrack: BgmTrackItem | null;
  muted: boolean;
  trailerDucked: boolean;
  playing: boolean;
}

export function gameToneHz(id: string): number {
  let hash = 0;
  for (let i = 0; i < id.length; i++) hash = (hash * 31 + id.charCodeAt(i)) | 0;
  const roots = [110, 123.47, 130.81, 146.83, 164.81, 174.61, 196];
  return roots[Math.abs(hash) % roots.length];
}

export function getGameTracks(game: GameView | null | undefined): BgmTrackItem[] {
  if (!game) return [];
  const raw: GameTrack[] = game.media.tracks ?? [];
  const out: BgmTrackItem[] = [];
  const seen = new Set<string>();
  for (const t of raw) {
    if (!t.url || seen.has(t.url)) continue;
    seen.add(t.url);
    out.push({
      title: t.title?.trim() || `${game.title} 原声`,
      url: t.url,
      source: t.source?.trim() || "游戏原声",
    });
  }
  if (out.length === 0 && game.media.theme) {
    out.push({
      title: `${game.title} 主题曲`,
      url: game.media.theme,
      source: "游戏主题曲素材",
    });
  }
  return out;
}

class BgmController {
  private audio: HTMLAudioElement | null = null;
  private subs = new Set<() => void>();
  private trackIndexByGame = new Map<string, number>();

  private targetGame: GameView | null = null;
  private activeGameId: string | null = null;
  private activeResolvedUrl: string | null = null;
  private usingPad = false;

  private soundEnabled = true;
  private volume = 70;
  private night = false;
  private muted = false;
  private trailerDucked = false;
  private suspended = false;

  private snapshot: BgmSnapshot = {
    gameId: null,
    trackIndex: 0,
    activeTrack: null,
    muted: false,
    trailerDucked: false,
    playing: false,
  };

  constructor() {
    if (typeof window !== "undefined") {
      onPrepareSuspend(() => this.suspend());
      const retryOnGesture = () => {
        if (this.suspended) return;
        if (this.targetGame && this.shouldBeAudible()) {
          this.syncPlayback(false);
        }
      };
      window.addEventListener("pointerdown", retryOnGesture, { passive: true });
      window.addEventListener("keydown", retryOnGesture, { passive: true });
    }
  }

  private ensureAudio(): HTMLAudioElement | null {
    if (typeof window === "undefined") return null;
    if (!this.audio) {
      const el = new Audio();
      el.loop = true;
      el.preload = "auto";
      el.addEventListener("error", () => {
        if (this.targetGame && this.shouldBeAudible()) {
          this.fallbackToPad(this.targetGame.id);
        }
      });
      this.audio = el;
    }
    return this.audio;
  }

  private effectiveVolume(): number {
    const capped = this.night ? Math.min(this.volume, 30) : this.volume;
    return Math.max(0, Math.min(1, capped / 100)) * 0.5;
  }

  private shouldBeAudible(): boolean {
    return (
      this.soundEnabled &&
      !this.muted &&
      !this.trailerDucked &&
      !this.suspended &&
      this.effectiveVolume() > 0
    );
  }

  private getCurrentTrack(game: GameView): { index: number; track: BgmTrackItem | null } {
    const tracks = getGameTracks(game);
    if (tracks.length === 0) {
      return {
        index: 0,
        track: { title: "主机环境主题音", url: null, source: "主机环境主题音" },
      };
    }
    const stored = this.trackIndexByGame.get(game.id) ?? 0;
    const index = ((stored % tracks.length) + tracks.length) % tracks.length;
    return { index, track: tracks[index] };
  }

  private emit() {
    const game = this.targetGame;
    const { index, track } = game ? this.getCurrentTrack(game) : { index: 0, track: null };
    const playing = Boolean(game && this.shouldBeAudible() && (this.usingPad || (this.audio && !this.audio.paused)));
    this.snapshot = {
      gameId: game?.id ?? null,
      trackIndex: index,
      activeTrack: track,
      muted: this.muted,
      trailerDucked: this.trailerDucked,
      playing,
    };
    this.subs.forEach((cb) => cb());
  }

  private fallbackToPad(gameId: string) {
    if (this.audio && !this.audio.paused) {
      this.audio.pause();
    }
    this.usingPad = true;
    sound.unlock();
    pad.start(gameToneHz(gameId));
    this.emit();
  }

  private syncPlayback(forceRestartTrack: boolean) {
    const game = this.targetGame;
    if (!game) {
      this.stopAllAudio(true);
      this.emit();
      return;
    }

    const { track } = this.getCurrentTrack(game);
    const resolvedUrl = resolveMediaUrl(track?.url);
    const sameTarget =
      !forceRestartTrack &&
      this.activeGameId === game.id &&
      this.activeResolvedUrl === resolvedUrl;

    if (!this.shouldBeAudible()) {
      // Preserve activeGameId & currentTime when ducked/muted so resuming continues seamlessly!
      pad.stop(0.25);
      this.usingPad = false;
      if (this.audio && !this.audio.paused) {
        this.audio.pause();
      }
      if (!sameTarget) {
        this.activeGameId = game.id;
        this.activeResolvedUrl = resolvedUrl;
      }
      this.emit();
      return;
    }

    const vol = this.effectiveVolume();

    if (resolvedUrl) {
      const el = this.ensureAudio();
      if (!el) {
        this.fallbackToPad(game.id);
        return;
      }
      pad.stop(0.25);
      this.usingPad = false;
      el.volume = vol;

      if (sameTarget && el.src) {
        if (el.paused) {
          void el.play().then(() => this.emit()).catch(() => this.fallbackToPad(game.id));
        } else {
          this.emit();
        }
        return;
      }

      this.activeGameId = game.id;
      this.activeResolvedUrl = resolvedUrl;
      el.src = resolvedUrl;
      el.currentTime = 0;
      void el.play().then(() => this.emit()).catch(() => this.fallbackToPad(game.id));
      return;
    }

    // No audio track URL: use ambient synthesized pad.
    if (this.audio && !this.audio.paused) {
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
    }
    this.activeGameId = game.id;
    this.activeResolvedUrl = null;
    this.usingPad = true;
    pad.start(gameToneHz(game.id));
    this.emit();
  }

  private stopAllAudio(clearTarget: boolean) {
    pad.stop(0.35);
    this.usingPad = false;
    if (this.audio) {
      this.audio.pause();
      if (clearTarget) {
        this.audio.removeAttribute("src");
        this.audio.load();
      }
    }
    if (clearTarget) {
      this.activeGameId = null;
      this.activeResolvedUrl = null;
    }
  }

  /** Set the active game whose BGM should play. No-op (zero gap) when game + track URL match. */
  setGame(game: GameView | null) {
    this.suspended = false;
    const prevId = this.targetGame?.id ?? null;
    const nextId = game?.id ?? null;
    this.targetGame = game;
    if (!game) {
      if (prevId !== null || this.activeGameId !== null) {
        this.stopAllAudio(true);
        this.emit();
      }
      return;
    }
    this.syncPlayback(false);
  }

  stop() {
    this.setGame(null);
  }

  setConfig(cfg: { enabled: boolean; volume: number; night: boolean }) {
    const changed =
      this.soundEnabled !== cfg.enabled ||
      this.volume !== cfg.volume ||
      this.night !== cfg.night;
    this.soundEnabled = cfg.enabled;
    this.volume = cfg.volume;
    this.night = cfg.night;
    if (!changed) return;
    if (this.audio) {
      this.audio.volume = this.effectiveVolume();
    }
    if (this.targetGame) {
      this.syncPlayback(false);
    } else {
      this.emit();
    }
  }

  setMuted(muted: boolean) {
    if (this.muted === muted) return;
    this.muted = muted;
    this.syncPlayback(false);
  }

  toggleMuted(): boolean {
    this.setMuted(!this.muted);
    return !this.muted;
  }

  setTrailerDucked(ducked: boolean) {
    if (this.trailerDucked === ducked) return;
    this.trailerDucked = ducked;
    this.syncPlayback(false);
  }

  selectTrack(game: GameView, trackIndex: number) {
    const tracks = getGameTracks(game);
    if (tracks.length === 0) return;
    const nextIdx = ((trackIndex % tracks.length) + tracks.length) % tracks.length;
    const prevIdx = this.trackIndexByGame.get(game.id) ?? 0;
    this.trackIndexByGame.set(game.id, nextIdx);
    this.targetGame = game;
    this.suspended = false;
    if (this.muted) this.muted = false;
    this.syncPlayback(prevIdx !== nextIdx);
  }

  nextTrack(game: GameView) {
    const tracks = getGameTracks(game);
    if (tracks.length <= 1) {
      this.toggleMuted();
      return;
    }
    const cur = this.trackIndexByGame.get(game.id) ?? 0;
    this.selectTrack(game, (cur + 1) % tracks.length);
  }

  getTrackIndex(gameId: string): number {
    return this.trackIndexByGame.get(gameId) ?? 0;
  }

  suspend() {
    this.suspended = true;
    pad.stop(0.05);
    this.usingPad = false;
    if (this.audio && !this.audio.paused) {
      this.audio.pause();
    }
    this.emit();
  }

  getSnapshot(): BgmSnapshot {
    return this.snapshot;
  }

  subscribe(cb: () => void): () => void {
    this.subs.add(cb);
    return () => {
      this.subs.delete(cb);
    };
  }
}

export const bgm = new BgmController();

export function useBgmState(): BgmSnapshot {
  return useSyncExternalStore(
    (cb) => bgm.subscribe(cb),
    () => bgm.getSnapshot(),
  );
}
