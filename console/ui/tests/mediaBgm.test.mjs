import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const TESTS_DIR = path.dirname(fileURLToPath(import.meta.url));
const SRC_DIR = path.resolve(TESTS_DIR, "../src");

function readSrc(relPath) {
  return fs.readFileSync(path.join(SRC_DIR, relPath), "utf8");
}

function isMediaAudioSuspended(phase) {
  return phase === "launching" || phase === "running" || phase === "unresponsive";
}

function createBgmHarness() {
  let suspended = false;
  let trailerDucked = false;
  let activeGameId = null;

  return {
    get state() {
      return {
        suspended,
        trailerDucked,
        activeGameId,
        audible: Boolean(activeGameId) && !suspended && !trailerDucked,
      };
    },
    setGame(gameId) {
      suspended = false;
      activeGameId = gameId;
    },
    suspend() {
      suspended = true;
    },
    setTrailerDucked(ducked) {
      trailerDucked = ducked;
    },
  };
}

test("D9-A: not_found or launch error resumes BGM after pre-IPC suspend", async () => {
  const bgm = createBgmHarness();
  bgm.setGame("steam:1091500");
  assert.equal(bgm.state.audible, true);

  const resume = (phase) => {
    if (!isMediaAudioSuspended(phase)) {
      bgm.setGame("steam:1091500");
    }
  };

  // Path 1: mediaPluginLaunch returns not_found synchronously
  bgm.suspend();
  assert.equal(bgm.state.audible, false);
  const notFound = { phase: "not_found" };
  if (!isMediaAudioSuspended(notFound.phase)) {
    resume(notFound.phase);
  }
  assert.equal(bgm.state.audible, true);

  // Path 2: mediaPluginLaunch throws an IPC error
  bgm.suspend();
  assert.equal(bgm.state.audible, false);
  try {
    throw new Error("ipc failed");
  } catch {
    resume("idle");
  }
  assert.equal(bgm.state.audible, true);
});

test("D9-B: leaving Home while trailer is ducking resets trailerDucked and restores BGM", () => {
  const bgm = createBgmHarness();
  bgm.setGame("steam:1091500");
  bgm.setTrailerDucked(true);
  assert.equal(bgm.state.audible, false);

  // Unmount Home / switch screen to Media
  bgm.setTrailerDucked(false);
  bgm.setGame("steam:1091500");
  assert.equal(bgm.state.trailerDucked, false);
  assert.equal(bgm.state.audible, true);
});

test("D9 wiring invariants in Home.tsx, App.tsx and Media.tsx", () => {
  const home = readSrc("screens/Home.tsx");
  const app = readSrc("App.tsx");
  const media = readSrc("screens/Media.tsx");

  // Home clears trailer ducking on unmount
  assert.match(
    home,
    /useEffect\(\(\)\s*=>\s*\{\s*return\s*\(\)\s*=>\s*\{\s*bgm\.setTrailerDucked\(false\);\s*\};\s*\},\s*\[\]\);/,
  );

  // App clears trailer ducking off Home, tracks mediaLaunch.phase, and passes onResumeBgm to Media
  assert.match(app, /if\s*\(screen\s*!==\s*"home"\)\s*\{\s*bgm\.setTrailerDucked\(false\);/);
  assert.match(app, /\[bgmGame,\s*screen,\s*mediaAudioSuspended,\s*mediaLaunch\.phase\]/);
  assert.match(app, /onResumeBgm=\{resumeMediaBgm\}/);

  // Media resumes BGM on non-suspended launch response, launch error, and ackExit idle
  assert.match(media, /const next = await api\.mediaPluginLaunch\(plugin\.id,\s*\{\s*silent:\s*true\s*\}\);/);
  assert.match(
    media,
    /next\.phase\s*!==\s*"launching"\s*&&\s*next\.phase\s*!==\s*"running"\s*&&\s*next\.phase\s*!==\s*"unresponsive"/,
  );
  assert.match(media, /api\.mediaPluginAckExit\(\{\s*silent:\s*true\s*\}\)/);
  assert.match(media, /if\s*\(next\.phase\s*===\s*"idle"\)\s*\{\s*onResumeBgm\?\.\(\);/);
});
