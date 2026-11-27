import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Stage } from "./components/Stage";
import { Toasts } from "./components/Toasts";
import { Launch } from "./components/Launch";
import { ProtoMenu } from "./components/ProtoMenu";
import { Boot } from "./screens/Boot";
import { Home } from "./screens/Home";
import { Library } from "./screens/Library";
import { Trophies } from "./screens/Trophies";
import { Media } from "./screens/Media";
import { Settings } from "./screens/Settings";
import { QuickPanel } from "./screens/QuickPanel";
import { Cabinet } from "./screens/Cabinet";
import { Archive } from "./screens/Archive";
import { PlatinumCelebration } from "./components/PlatinumCelebration";
import { GAMES, type Game } from "./data/games";
import { live, useStore } from "./lib/store";
import { useActions } from "./lib/input";
import { sfx, sound } from "./lib/sound";
import { toast, celebrate, useCelebration } from "./lib/toast";
import { nightActive, useSettings } from "./lib/settings";

export type Screen = "boot" | "home" | "library" | "trophies" | "media" | "settings" | "cabinet" | "archive";
type Opts = { game?: Game; search?: boolean; focus?: number };

export interface Nav {
  go: (s: Screen, o?: Opts) => void;
  back: () => void;
  launch: (g: Game) => void;
  quick: () => void;
}

export default function App() {
  const st = useStore();
  const { s } = useSettings();
  const [screen, setScreen] = useState<Screen>("boot");
  const [history, setHistory] = useState<Screen[]>([]);
  const [opts, setOpts] = useState<Opts>({});
  const [sel, setSel] = useState(0);
  const [bump, setBump] = useState<number[]>([]);
  const [quick, setQuick] = useState(false);
  const [running, setRunning] = useState<Game | null>(null);
  const celebration = useCelebration();
  const night = nightActive(s);

  // Opening a game from the library moves it to the front of the home rail, like the console.
  const games = useMemo(() => {
    const l = GAMES.map((g) => live(g, st)).filter((g) => !s.ageLimit || g.age <= s.ageLimit);
    return l.map((g) => ({ ...g, lastPlayedRank: bump.includes(g.appid) ? -100 + bump.indexOf(g.appid) : g.lastPlayedRank }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [st.version, bump, s.ageLimit]);
  const byId = (id?: number) => games.find((g) => g.appid === id) ?? GAMES.map((g) => live(g, st)).find((g) => g.appid === id);
  const railGames = useMemo(() => [...games].sort((a, b) => (s.homeSort === "name" ? a.name.localeCompare(b.name, "zh") : a.lastPlayedRank - b.lastPlayedRank)), [games, s.homeSort]);
  const current = railGames[Math.min(sel, railGames.length - 1)] ?? games[0];

  const nav: Nav = {
    go(next, o = {}) {
      setQuick(false);
      if (next === "home" && o.game) {
        setBump((b) => [o.game!.appid, ...b.filter((x) => x !== o.game!.appid)]);
        setSel(0);
      }
      if (next !== screen) setHistory((h) => [...h.slice(-8), screen]);
      setOpts(o);
      setScreen(next);
    },
    back() {
      const prev = history[history.length - 1] ?? "home";
      setHistory((h) => h.slice(0, -1));
      setOpts({});
      setScreen(prev === "boot" ? "home" : prev);
    },
    launch(g) {
      setRunning(g);
    },
    quick() {
      sfx.confirm();
      setQuick(true);
    },
  };

  // Global: quick panel toggle from any screen.
  useActions((a) => {
    if (a === "quick" && screen !== "boot") nav.quick();
  });

  const trophyGame = byId(opts.game?.appid) ?? current;
  const jumps = [
    { label: "启屏", run: () => nav.go("boot") },
    { label: "首页 · 沉浸预览", run: () => (sound.unlock(), nav.go("home")) },
    { label: "游戏库", run: () => (sound.unlock(), nav.go("library")) },
    { label: "奖杯 · 进行中（浪人崛起）", run: () => (sound.unlock(), nav.go("trophies", { game: byId(1340990) })) },
    { label: "奖杯 · 已白金（艾尔登法环）", run: () => (sound.unlock(), nav.go("trophies", { game: byId(1245620) })) },
    { label: "奖杯 · 白金解锁演示（对马岛）", run: () => (sound.unlock(), nav.go("trophies", { game: byId(2215430) }), toast.push({ kind: "info", title: "白金解锁演示", body: "选中最后一个隐藏奖杯，按 □ 模拟解锁" })) },
    { label: "奖杯 · 空状态（Slay the Spire 2）", run: () => nav.go("trophies", { game: byId(2868840) }) },
    { label: "奖杯柜", run: () => (sound.unlock(), nav.go("cabinet")) },
    { label: "沉浸档案（浪人崛起）", run: () => (sound.unlock(), nav.go("archive", { game: byId(1340990) })) },
    { label: "白金全屏庆祝", run: () => { sound.unlock(); const g = byId(1245620)!; celebrate.show({ game: g, date: "2026-08-30 23:41", replay: true }); } },
    { label: "影视（占位，后续接入 embyview）", run: () => (sound.unlock(), nav.go("media")) },
    { label: "快捷面板", run: () => (screen === "boot" && nav.go("home"), setQuick(true)) },
    { label: "设置", run: () => nav.go("settings") },
  ];

  return (
    <>
      <Stage>
        <AnimatePresence mode="wait">
          <motion.div
            key={screen + (screen === "trophies" || screen === "archive" ? trophyGame.appid : "")}
            className="absolute inset-0"
            initial={{ opacity: 0, scale: screen === "home" ? 1.02 : 0.985 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.22, ease: "easeOut" }}
          >
            {screen === "boot" && <Boot onDone={() => (setSel(0), setScreen("home"))} />}
            {screen === "home" && !running && <Home games={games} sel={sel} setSel={setSel} nav={nav} />}
            {screen === "library" && <Library games={games} nav={nav} initial={opts} />}
            {screen === "trophies" && <Trophies game={trophyGame} nav={nav} />}
            {screen === "media" && <Media nav={nav} />}
            {screen === "settings" && <Settings nav={nav} />}
            {screen === "cabinet" && <Cabinet games={games} nav={nav} />}
            {screen === "archive" && <Archive game={trophyGame} nav={nav} />}
          </motion.div>
        </AnimatePresence>
        <AnimatePresence>{quick && <QuickPanel game={running ?? current} nav={nav} onClose={() => setQuick(false)} />}</AnimatePresence>
        <AnimatePresence>
          {running && (
            <Launch
              key="launch"
              game={running}
              onExit={() => {
                toast.push({ kind: "info", title: "欢迎回来", body: `${running.name} · 本次游玩 1 小时 24 分（模拟）` });
                setRunning(null);
              }}
            />
          )}
        </AnimatePresence>
        <Toasts />
        <AnimatePresence>{celebration && <PlatinumCelebration key="plat" c={celebration} />}</AnimatePresence>
        {/* Night mode: warm, dimmed filter over the whole canvas */}
        <div className="pointer-events-none absolute inset-0 z-[90]" style={{ background: "rgba(40,20,0,.28)", mixBlendMode: "multiply", opacity: night ? 1 : 0, transition: "opacity 800ms ease" }} />
        <div className="pointer-events-none absolute inset-0 z-[90] bg-black" style={{ opacity: night ? 0.16 : 0, transition: "opacity 800ms ease" }} />
      </Stage>
      <ProtoMenu jumps={jumps} />
    </>
  );
}
