import { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Stage } from "./components/Stage";
import { Toasts } from "./components/Toasts";
import { ProtoMenu, type JumpGroup } from "./components/ProtoMenu";
import { PlatinumCelebration } from "./components/PlatinumCelebration";
import { ControlCenter } from "./components/ControlCenter";
import { GameView } from "./components/GameView";
import { PowerMenu, PowerOverlay } from "./components/Power";
import { Dialog } from "./components/Dialog";
import { Boot } from "./screens/Boot";
import { Home } from "./screens/Home";
import { Library } from "./screens/Library";
import { Trophies } from "./screens/Trophies";
import { Media } from "./screens/Media";
import { Settings } from "./screens/Settings";
import { Cabinet } from "./screens/Cabinet";
import { Archive } from "./screens/Archive";
import { UserSelect } from "./screens/UserSelect";
import { Setup } from "./screens/Setup";
import { Notifications } from "./screens/Notifications";
import { Downloads } from "./screens/Downloads";
import { Captures } from "./screens/Captures";
import { AddLocal } from "./screens/AddLocal";
import { GameConfig } from "./screens/GameConfig";
import { GAMES, type Game } from "./data/games";
import { live, useStore } from "./lib/store";
import { useActions } from "./lib/input";
import { sfx, sound } from "./lib/sound";
import { celebrate, toast, useCelebration } from "./lib/toast";
import { nightActive, useSettings } from "./lib/settings";
import { activeUser, system, useSystem } from "./lib/system";

export type Screen =
  | "boot" | "setup" | "users" | "home" | "library" | "trophies" | "media" | "settings" | "cabinet" | "archive"
  | "notifications" | "downloads" | "captures" | "addlocal" | "config";
type Opts = { game?: Game; search?: boolean; focus?: number };

export interface Nav {
  go: (s: Screen, o?: Opts) => void;
  back: () => void;
  launch: (g: Game) => void;
  quick: () => void;
}

export default function App() {
  const st = useStore();
  const sys = useSystem();
  const { s } = useSettings();
  const [screen, setScreen] = useState<Screen>("boot");
  const [history, setHistory] = useState<Screen[]>([]);
  const [opts, setOpts] = useState<Opts>({});
  const [sel, setSel] = useState(0);
  const [bump, setBump] = useState<number[]>([]);
  const [cc, setCc] = useState(false);
  const [power, setPower] = useState(false);
  const [swap, setSwap] = useState<Game | null>(null);
  const celebration = useCelebration();
  const night = nightActive(s);
  const user = activeUser();
  const session = sys.session;
  const inGame = !!session?.foreground;
  // A child profile always applies the family limits.
  const ageLimit = user.child ? 12 : s.ageLimit;

  const games = useMemo(() => {
    const l = [...GAMES, ...sys.local]
      .map((g) => live(g, st))
      .map((g) => (system.isUninstalled(g.appid) ? { ...g, installed: false } : g))
      .filter((g) => (!ageLimit || g.age <= ageLimit) && !sys.hidden.has(g.appid));
    return l.map((g) => ({ ...g, lastPlayedRank: bump.includes(g.appid) ? -100 + bump.indexOf(g.appid) : g.lastPlayedRank }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [st.version, bump, ageLimit, sys.v]);
  const byId = (id?: number) => games.find((g) => g.appid === id) ?? GAMES.map((g) => live(g, st)).find((g) => g.appid === id);
  const railGames = useMemo(() => [...games].sort((a, b) => (s.homeSort === "name" ? a.name.localeCompare(b.name, "zh") : a.lastPlayedRank - b.lastPlayedRank)), [games, s.homeSort]);
  const current = railGames[Math.min(sel, railGames.length - 1)] ?? games[0];

  const startGame = (g: Game) => {
    setBump((b) => [g.appid, ...b.filter((x) => x !== g.appid)]);
    setSel(0);
    system.launch(g);
  };

  const nav: Nav = {
    go(next, o = {}) {
      setCc(false);
      setPower(false);
      if (session?.foreground && next !== "boot") system.foreground(false);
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
      setScreen(["boot", "setup", "users"].includes(prev) ? "home" : prev);
    },
    launch(g) {
      setCc(false);
      if (session && session.game.appid !== g.appid) return setSwap(g);
      if (session) return system.foreground(true);
      startGame(g);
    },
    quick() {
      sfx.open();
      setCc(true);
    },
  };

  // Global: Home button → control center, P → power menu (anywhere except boot/setup).
  useActions((a) => {
    if (["boot", "setup"].includes(screen) && !inGame) return;
    if (a === "quick") nav.quick();
    if (a === "power") (sfx.open(), setPower(true));
  });

  const trophyGame = byId(opts.game?.appid) ?? current;
  const steamGame = byId(2807960)!;
  const epicGame = byId(1174180) ?? GAMES.find((g) => g.appid === 1174180)!;
  const go = (sc: Screen, o?: Opts) => () => (sound.unlock(), nav.go(sc, o));
  const groups: JumpGroup[] = [
    { name: "开机与用户", items: [
      { label: "启屏", run: go("boot") },
      { label: "首次设置向导", run: go("setup") },
      { label: "用户选择", run: go("users") },
      { label: "电源菜单", run: () => (sound.unlock(), screen === "boot" && nav.go("home"), setPower(true)) },
      { label: "睡眠模式", run: () => system.power("sleeping") },
    ] },
    { name: "主页与游戏库", items: [
      { label: "首页 · 沉浸预览", run: go("home") },
      { label: "游戏库", run: go("library") },
      { label: "添加本地游戏", run: go("addlocal") },
      { label: "游戏配置（十字军之王 III）", run: go("config", { game: byId(1158310) }) },
      { label: "沉浸档案（浪人崛起）", run: go("archive", { game: byId(1340990) }) },
    ] },
    { name: "游戏中", items: [
      { label: "启动 Steam 游戏 → 运行中", run: () => (sound.unlock(), system.close(), startGame(steamGame)) },
      { label: "Epic 游戏 · 启动器过渡", run: () => (sound.unlock(), system.close(), system.failNext(null), startGame(epicGame)) },
      { label: "启动器需要登录 → 虚拟鼠标", run: () => (sound.unlock(), system.close(), system.failNext("login"), startGame(epicGame)) },
      { label: "启动失败", run: () => (sound.unlock(), system.close(), system.failNext("crash"), startGame(steamGame)) },
      { label: "窗口失焦提示", run: () => (sound.unlock(), !sys.session && startGame(steamGame), window.setTimeout(() => system.focusLost(true), sys.session ? 0 : 2600)) },
      { label: "控制中心", run: () => (sound.unlock(), screen === "boot" && nav.go("home"), setCc(true)) },
    ] },
    { name: "奖杯", items: [
      { label: "奖杯 · 进行中（浪人崛起）", run: go("trophies", { game: byId(1340990) }) },
      { label: "奖杯 · 白金解锁演示（对马岛）", run: () => (go("trophies", { game: byId(2215430) })(), toast.push({ kind: "info", title: "白金解锁演示", body: "选中最后一个隐藏奖杯，按 □ 模拟解锁" })) },
      { label: "奖杯柜", run: go("cabinet") },
      { label: "白金全屏庆祝", run: () => (sound.unlock(), celebrate.show({ game: byId(1245620)!, date: "2026-08-30 23:41", replay: true })) },
    ] },
    { name: "系统", items: [
      { label: "通知中心", run: go("notifications") },
      { label: "下载与存储", run: go("downloads") },
      { label: "相册", run: go("captures") },
      { label: "设置", run: go("settings") },
      { label: sys.online ? "模拟断网" : "恢复网络", run: () => (system.setOnline(!sys.online), toast.push({ kind: "info", title: sys.online ? "网络已断开" : "网络已恢复", body: sys.online ? "下载暂停，成就将在恢复后同步" : "下载继续" })) },
      { label: "影视（占位，后续接入 embyview）", run: go("media") },
    ] },
  ];

  const bootDone = () => {
    setSel(0);
    setScreen(system.get().setupDone ? "users" : "setup");
  };

  return (
    <>
      <Stage>
        <AnimatePresence mode="wait">
          {!inGame && (
            <motion.div
              key={screen + (["trophies", "archive", "config"].includes(screen) ? trophyGame.appid : "")}
              className="absolute inset-0"
              initial={{ opacity: 0, scale: screen === "home" ? 1.02 : 0.985 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.22, ease: "easeOut" }}
            >
              {screen === "boot" && <Boot onDone={bootDone} />}
              {screen === "setup" && <Setup nav={nav} />}
              {screen === "users" && <UserSelect nav={nav} />}
              {screen === "home" && <Home games={games} sel={sel} setSel={setSel} nav={nav} />}
              {screen === "library" && <Library games={games} nav={nav} initial={opts} />}
              {screen === "trophies" && <Trophies game={trophyGame} nav={nav} />}
              {screen === "media" && <Media nav={nav} />}
              {screen === "settings" && <Settings nav={nav} />}
              {screen === "cabinet" && <Cabinet games={games} nav={nav} />}
              {screen === "archive" && <Archive game={trophyGame} nav={nav} />}
              {screen === "notifications" && <Notifications nav={nav} />}
              {screen === "downloads" && <Downloads nav={nav} />}
              {screen === "captures" && <Captures nav={nav} />}
              {screen === "addlocal" && <AddLocal nav={nav} />}
              {screen === "config" && <GameConfig game={trophyGame} nav={nav} />}
            </motion.div>
          )}
        </AnimatePresence>
        <AnimatePresence>{session?.foreground && <motion.div key="game" className="absolute inset-0 z-40" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.45 }}><GameView session={session} nav={nav} /></motion.div>}</AnimatePresence>
        <AnimatePresence>{cc && <ControlCenter key="cc" nav={nav} current={current} onClose={() => setCc(false)} onPower={() => setPower(true)} />}</AnimatePresence>
        {power && <PowerMenu nav={nav} onClose={() => setPower(false)} />}
        <AnimatePresence>
          {swap && session && (
            <Dialog
              key="swap"
              title={`关闭《${session.game.name}》并启动《${swap.name}》？`}
              body="同一时间只运行一个游戏。未保存的进度可能会丢失。"
              buttons={[
                { label: "关闭并启动", tone: "primary", run: () => (system.close(), startGame(swap), setSwap(null)) },
                { label: `返回《${session.game.name}》`, run: () => (system.foreground(true), setSwap(null)) },
                { label: "取消", run: () => setSwap(null) },
              ]}
              onCancel={() => setSwap(null)}
            />
          )}
        </AnimatePresence>
        <Toasts />
        <AnimatePresence>{celebration && <PlatinumCelebration key="plat" c={celebration} />}</AnimatePresence>
        <PowerOverlay nav={nav} />
        {/* Night mode: warm, dimmed filter over the whole canvas */}
        <div className="pointer-events-none absolute inset-0 z-[90]" style={{ background: "rgba(40,20,0,.28)", mixBlendMode: "multiply", opacity: night ? 1 : 0, transition: "opacity 800ms ease" }} />
        <div className="pointer-events-none absolute inset-0 z-[90] bg-black" style={{ opacity: night ? 0.16 : 0, transition: "opacity 800ms ease" }} />
      </Stage>
      <ProtoMenu groups={groups} />
    </>
  );
}
