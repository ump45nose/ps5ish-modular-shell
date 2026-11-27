import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { LayoutGrid, MoreHorizontal, Play, Download, Image as ImageIcon, Music2, BarChart3, Layers, NotebookPen, Check, AlertTriangle } from "lucide-react";
import { Backdrop, type VideoState } from "../components/Backdrop";
import { TopBar, TOP_ITEMS, type TopItem } from "../components/TopBar";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { Eq } from "../components/Eq";
import { Spec } from "../components/Spec";
import { useActions, useAnyInput, type Action } from "../lib/input";
import { pad, sfx, sound } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { pct, hasPlatinum, type Game } from "../data/games";
import { store } from "../lib/store";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

const ANCHOR = 96;
const TOP = 124;
const SMALL = 116;
const BIG = 174; // 1.5× selected tile
const GAP = 18;

type Zone = "top" | "rail" | "actions" | "hub";
const HUB = ["trophies", "trailer", "screens", "music", "stats", "assets", "notes"] as const;
const HUB_W: Record<(typeof HUB)[number], number> = { trophies: 520, trailer: 560, screens: 440, music: 420, stats: 420, assets: 420, notes: 400 };
const HUB_GAP = 26;

export function Home({ games, sel, setSel, nav }: { games: Game[]; sel: number; setSel: (n: number) => void; nav: Nav }) {
  const { s } = useSettings();
  const rail = useMemo(() => {
    const list = [...games].sort((a, b) => (s.homeSort === "name" ? a.name.localeCompare(b.name, "zh") : a.lastPlayedRank - b.lastPlayedRank));
    return list.slice(0, s.homeCount);
  }, [games, s.homeCount, s.homeSort]);
  const count = rail.length + 1; // + library tile
  const idx = Math.min(sel, count - 1);
  const game: Game | undefined = rail[idx];

  const [zone, setZone] = useState<Zone>("rail");
  const [topIdx, setTopIdx] = useState(0);
  const [act, setAct] = useState(0);
  const [hub, setHub] = useState(0);
  const [stage, setStage] = useState<"image" | "music" | "loading" | "trailer">("image");
  const [wantVideo, setWantVideo] = useState(false);
  const [movie, setMovie] = useState(0);
  const [progress, setProgress] = useState(0);
  const [immersive, setImmersive] = useState(false);
  const [theater, setTheater] = useState(false);
  const [musicOn, setMusicOn] = useState(true);
  const [popKey, setPopKey] = useState(0);
  const [lastInput, setLastInput] = useState(0);
  const [menu, setMenu] = useState<number | null>(null);
  const [gallery, setGallery] = useState<number | null>(null);

  const actions = game ? ["play", "trailer", "more", ...(game.achTotal && s.trophySummary ? ["trophies"] : [])] : [];

  // Selection pipeline: background now → theme music at 200 ms → trailer after the stable dwell.
  useEffect(() => {
    setStage("image");
    setWantVideo(false);
    setImmersive(false);
    setTheater(false);
    setProgress(0);
    setMovie(0);
    if (!game) {
      pad.stop();
      return;
    }
    const t1 = window.setTimeout(() => {
      setStage("music");
      if (musicOn) pad.start(game.tone);
    }, 200);
    const t2 = s.trailerAutoplay && game.movies.length ? window.setTimeout(() => setWantVideo(true), s.trailerDelay * 1000) : 0;
    return () => {
      clearTimeout(t1);
      clearTimeout(t2);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [game?.appid, s.trailerAutoplay, s.trailerDelay]);

  useEffect(() => () => pad.stop(), []);

  const trailerAudible = s.sound && s.trailerAudio && sound.ready;
  const onVideo = (v: VideoState) => {
    if (v === "loading") setStage("loading");
    if (v === "playing") {
      setStage("trailer");
      if (trailerAudible) pad.stop(); // trailer audio takes ownership
    }
    if (v === "ended" || v === "error") {
      setWantVideo(false);
      setTheater(false);
      setStage("music");
      if (game && musicOn) pad.start(game.tone);
    }
  };

  useAnyInput(() => setLastInput(performance.now()));
  useEffect(() => {
    if (stage !== "trailer" || !s.immersiveUi || zone === "hub" || theater || menu !== null) return;
    const t = window.setTimeout(() => setImmersive(true), 5000);
    return () => clearTimeout(t);
  }, [stage, lastInput, s.immersiveUi, zone, theater, menu]);

  const move = (n: number) => {
    const next = Math.max(0, Math.min(count - 1, n));
    if (next !== idx) {
      sfx.move();
      setSel(next);
      setPopKey((k) => k + 1);
    }
  };

  const launch = () => {
    if (!game) return;
    sfx.confirm();
    if (game.installed) nav.launch(game);
    else toast.push({ kind: "info", title: "已交由 Steam 安装", body: `${game.name} · 安装进度在 Steam 客户端中显示` });
  };

  const playTrailer = (i = movie) => {
    if (!game?.movies.length) {
      toast.push({ kind: "info", title: "暂无官方预告", body: "自动素材将在下次稳定选中时重试" });
      return;
    }
    setMovie(i % game.movies.length);
    setWantVideo(false);
    window.setTimeout(() => setWantVideo(true), 30);
  };

  const pickTop = (item: TopItem) => {
    sfx.confirm();
    if (item === "media") nav.go("media");
    else if (item === "search") nav.go("library", { search: true });
    else if (item === "settings") nav.go("settings");
    else if (item === "profile") toast.push({ kind: "info", title: "玩家资料", body: "账号由 Playnite 与 Steam 管理" });
  };

  const MENU = game
    ? [
        { label: "查看奖杯", run: () => nav.go("trophies", { game }) },
        { label: store.isFavorite(game.appid) ? "取消收藏" : "加入收藏", run: () => store.toggleFavorite(game.appid) },
        { label: "在游戏库中显示", run: () => nav.go("library", { focus: game.appid }) },
        { label: "重新获取素材", run: () => toast.push({ kind: "info", title: "已加入素材队列", body: "背景 / 预告 / 主题曲 · 85 英寸 4K 规格" }) },
        { label: "游戏信息", run: () => toast.push({ kind: "info", title: game.name, body: `${game.developer} · ${game.release}` }) },
      ]
    : [];

  const hubRun = (k: (typeof HUB)[number]) => {
    if (!game) return;
    if (k === "trophies") nav.go("trophies", { game });
    if (k === "trailer") {
      setTheater(true);
      playTrailer(movie);
    }
    if (k === "screens" && game.screens.length) setGallery(0);
    if (k === "music") {
      setMusicOn((on) => {
        if (on) pad.stop();
        else pad.start(game.tone);
        return !on;
      });
    }
    if (k === "notes") nav.quick();
    if (k === "assets") toast.push({ kind: "info", title: "素材管理", body: "锁定 / 重新获取 / 清理 · 见设置 → 自动素材" });
  };

  useActions((a: Action) => {
    if (immersive) {
      setImmersive(false);
      return;
    }
    if (gallery !== null && game) {
      if (a === "left") setGallery((g) => Math.max(0, (g ?? 0) - 1));
      if (a === "right") setGallery((g) => Math.min(game.screens.length - 1, (g ?? 0) + 1));
      if (a === "back" || a === "confirm") {
        sfx.back();
        setGallery(null);
      }
      if (a === "left" || a === "right") sfx.move();
      return;
    }
    if (theater) {
      if (a === "back") {
        sfx.back();
        setTheater(false);
      }
      if (a === "right" && game) playTrailer(movie + 1);
      return;
    }
    if (menu !== null) {
      if (a === "up") setMenu((m) => Math.max(0, (m ?? 0) - 1));
      if (a === "down") setMenu((m) => Math.min(MENU.length - 1, (m ?? 0) + 1));
      if (a === "up" || a === "down") sfx.move();
      if (a === "confirm") {
        sfx.confirm();
        MENU[menu].run();
        setMenu(null);
      }
      if (a === "back") {
        sfx.back();
        setMenu(null);
      }
      return;
    }
    if (a === "quick") return false;
    if (a === "options" && game) {
      sfx.confirm();
      setMenu(0);
      return;
    }
    if (zone === "top") {
      if (a === "left") setTopIdx((i) => (sfx.move(), Math.max(0, i - 1)));
      if (a === "right") setTopIdx((i) => (sfx.move(), Math.min(TOP_ITEMS.length - 1, i + 1)));
      if (a === "down" || a === "back") {
        sfx.move();
        setZone("rail");
      }
      if (a === "confirm") pickTop(TOP_ITEMS[topIdx]);
      return;
    }
    if (zone === "rail") {
      if (a === "left") move(idx - 1);
      if (a === "right") move(idx + 1);
      if (a === "l1") move(0);
      if (a === "r1") move(count - 1);
      if (a === "up") {
        sfx.move();
        setZone("top");
      }
      if (a === "down" && game) {
        sfx.move();
        setAct(0);
        setZone("actions");
      }
      if (a === "confirm") game ? launch() : (sfx.confirm(), nav.go("library"));
      if (a === "triangle" && game) nav.go("trophies", { game });
      if (a === "back" && idx !== 0) move(0);
      return;
    }
    if (zone === "actions") {
      if (a === "left") setAct((i) => (sfx.move(), Math.max(0, i - 1)));
      if (a === "right") setAct((i) => (sfx.move(), Math.min(actions.length - 1, i + 1)));
      if (a === "up" || a === "back") {
        a === "back" ? sfx.back() : sfx.move();
        setZone("rail");
      }
      if (a === "down") {
        sfx.move();
        setZone("hub");
      }
      if (a === "confirm") {
        const k = actions[act];
        if (k === "play") launch();
        if (k === "trailer") (sfx.confirm(), playTrailer(movie + (stage === "trailer" ? 1 : 0)));
        if (k === "more") (sfx.confirm(), setMenu(0));
        if (k === "trophies") (sfx.confirm(), nav.go("trophies", { game }));
      }
      return;
    }
    if (zone === "hub") {
      if (a === "left") setHub((i) => (sfx.move(), Math.max(0, i - 1)));
      if (a === "right") setHub((i) => (sfx.move(), Math.min(HUB.length - 1, i + 1)));
      if (a === "up" || a === "back") {
        a === "back" ? sfx.back() : sfx.move();
        setZone("actions");
      }
      if (a === "confirm") {
        sfx.confirm();
        hubRun(HUB[hub]);
      }
    }
  });

  const tileX = (i: number) => ANCHOR + (i - idx) * (SMALL + GAP) + (i > idx ? BIG - SMALL : 0);
  const inHub = zone === "hub";
  const hideUi = immersive || theater;
  const video = game?.movies[movie]?.hls ?? null;
  const p = game ? pct(game) : 0;
  const plat = game ? hasPlatinum(game) : false;

  let hubLeft = 0;
  const hubX = HUB.map((k) => {
    const x = hubLeft;
    hubLeft += HUB_W[k] + HUB_GAP;
    return x;
  });
  const hubShift = Math.max(0, hubX[hub] + HUB_W[HUB[hub]] - (1920 - ANCHOR * 2));

  return (
    <div className="absolute inset-0">
      <Backdrop
        images={game ? game.hero : []}
        video={video}
        playVideo={wantVideo && !!game}
        muted={!trailerAudible}
        onVideo={onVideo}
        onProgress={setProgress}
        blur={inHub ? 26 : 0}
        dim={inHub ? 0.42 : gallery !== null ? 0.6 : 0}
        vignette={theater ? "none" : "home"}
        tint={game ? undefined : "radial-gradient(110% 90% at 30% 10%, #22304f 0%, #0a0e18 55%, #05070d 100%)"}
      />

      <TopBar section="games" focus={zone === "top" ? TOP_ITEMS[topIdx] : null} visible={!hideUi && !inHub} onPick={pickTop} />

      <div className="absolute inset-0" style={{ transform: inHub ? "translateY(-590px)" : "none", transition: "transform 520ms cubic-bezier(.2,.7,.2,1)", opacity: hideUi ? 0 : 1 }}>
        {/* Rail: tiles top-aligned, selected tile fixed at the anchor and enlarged 1.5× */}
        <div style={{ opacity: inHub ? 0 : 1, transition: "opacity 300ms ease" }}>
          {[...rail, null].map((g, i) => {
            const selected = i === idx;
            const size = selected ? BIG : SMALL;
            return (
              <div
                key={g?.appid ?? "library"}
                onMouseEnter={() => zone === "rail" && move(i)}
                onClick={() => (selected ? (g ? launch() : nav.go("library")) : move(i))}
                className="absolute cursor-pointer"
                style={{
                  left: 0,
                  top: TOP,
                  width: size,
                  height: size,
                  transform: `translateX(${tileX(i)}px)`,
                  opacity: i < idx ? 0 : i > idx + 12 ? 0 : 1,
                  transition: `transform var(--slide-ms) cubic-bezier(.25,.8,.25,1), width var(--slide-ms) cubic-bezier(.25,.8,.25,1), height var(--slide-ms) cubic-bezier(.25,.8,.25,1), opacity var(--slide-ms) ease`,
                  ["--r" as string]: selected ? "22px" : "18px",
                }}
              >
                <div key={selected ? popKey : undefined} className={`relative h-full w-full ${selected && zone === "rail" ? "pop" : ""}`}>
                  <div className={`relative h-full w-full overflow-hidden ${selected ? "sweep" : ""}`} style={{ borderRadius: selected ? 22 : 18, boxShadow: "0 10px 30px rgba(0,0,0,.45)" }}>
                    {g ? (
                      <SmartImg srcs={g.cover} className="h-full w-full object-cover" fallback={<FallbackCover g={g} />} />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center" style={{ background: "linear-gradient(145deg, rgba(255,255,255,.22), rgba(255,255,255,.06))", backdropFilter: "blur(20px)" }}>
                        <LayoutGrid size={selected ? 56 : 40} strokeWidth={1.5} />
                      </div>
                    )}
                  </div>
                  {selected && zone === "rail" && <span className="focus-ring" />}
                </div>
              </div>
            );
          })}
          <AnimatePresence mode="wait">
            <motion.div
              key={game?.appid ?? "lib"}
              initial={{ opacity: 0, x: -8 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
              className="absolute"
              style={{ left: ANCHOR + BIG + 24, top: TOP + SMALL + 14 }}
            >
              <div className="text-[26px] font-medium leading-tight text-white drop-shadow">{game ? game.name : "游戏库"}</div>
              <div className="mt-1 text-[16px] text-white/65">{game ? (game.installed ? "已安装 · Steam" : "未安装 · Steam") : `全部 ${games.length} 款游戏`}</div>
            </motion.div>
          </AnimatePresence>
          <Spec style={{ left: ANCHOR, top: TOP - 30 }}>锚点 x=96 · 选中 174px (1.5×) · 普通 116px · 间距 18 · 切换 260ms（柔和）/ 140ms（轻快）</Spec>
        </div>

        {game && (
          <GameInfo
            game={game}
            stage={stage}
            progress={progress}
            movieName={game.movies[movie]?.name}
            musicOn={musicOn}
            zone={zone}
            act={act}
            actions={actions}
            pct={p}
            plat={plat}
            showSummary={s.trophySummary}
            onAct={(i) => {
              setAct(i);
              setZone("actions");
            }}
          />
        )}

        {/* Game hub: activity-style cards that merge trophies, trailers, soundtrack and assets */}
        {game && (
          <div className="absolute" style={{ left: ANCHOR, top: 990, right: 0, opacity: inHub ? 1 : zone === "actions" ? 0.9 : 0, transition: "opacity 400ms ease" }}>
            <div className="mb-5 flex items-center gap-3 text-[20px] text-white/75">
              <span className="font-medium text-white">游戏主页</span>
              <span className="text-white/40">·</span>
              <span>奖杯、预告、原声与素材</span>
            </div>
            <div className="relative h-[340px]" style={{ transform: `translateX(${-hubShift}px)`, transition: "transform 300ms cubic-bezier(.2,.7,.2,1)" }}>
              {HUB.map((k, i) => (
                <HubCard key={k} kind={k} game={game} x={hubX[i]} w={HUB_W[k]} focused={inHub && hub === i} musicOn={musicOn} onClick={() => (setZone("hub"), setHub(i), hubRun(k))} />
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Immersive / theater: UI recedes, only the logo and trailer progress remain */}
      <AnimatePresence>
        {hideUi && game && (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.6 }} className="pointer-events-none absolute inset-0">
            <div className="absolute inset-x-0 bottom-0 h-[260px]" style={{ background: "linear-gradient(0deg, rgba(0,0,0,.7), transparent)" }} />
            <div className="absolute bottom-[78px] left-[96px] flex items-end gap-6">
              <SmartImg srcs={[game.logo]} className="max-h-[96px] max-w-[340px] object-contain object-left-bottom drop-shadow-2xl" fallback={<div className="text-[40px] font-semibold">{game.name}</div>} />
            </div>
            <div className="absolute bottom-[56px] left-[96px] right-[96px] h-[3px] overflow-hidden rounded-full bg-white/20">
              <div className="h-full bg-white" style={{ width: `${progress * 100}%`, transition: "width 250ms linear" }} />
            </div>
            <div className="absolute bottom-[78px] right-[96px] text-right text-[17px] text-white/75">
              <div className="mb-1 flex items-center justify-end gap-2 text-white"><Play size={16} fill="#fff" /> {game.movies[movie]?.name}</div>
              {theater ? "○ 返回 · → 下一段预告" : "按任意键返回"}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Options menu */}
      <AnimatePresence>
        {menu !== null && game && (
          <motion.div initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 12 }} transition={{ duration: 0.16 }} className="absolute bottom-[300px] left-[470px] z-30 w-[380px] overflow-hidden rounded-[18px] border border-white/10 py-2 shadow-2xl" style={{ background: "rgba(22,26,36,.92)", backdropFilter: "blur(30px)" }}>
            {MENU.map((m, i) => (
              <div key={m.label} onClick={() => (m.run(), setMenu(null))} className="relative mx-2 cursor-pointer rounded-[12px] px-5 py-3.5 text-[20px]" style={{ background: i === menu ? "rgba(255,255,255,.14)" : undefined }}>
                {m.label}
              </div>
            ))}
          </motion.div>
        )}
      </AnimatePresence>

      {/* Screenshot gallery */}
      <AnimatePresence>
        {gallery !== null && game && (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="absolute inset-0 z-30 flex flex-col items-center justify-center">
            <img src={game.screens[gallery]} className="max-h-[820px] max-w-[1560px] rounded-[18px] shadow-2xl" />
            <div className="mt-8 flex gap-3">
              {game.screens.map((_, i) => (
                <span key={i} className="h-1.5 rounded-full bg-white" style={{ width: i === gallery ? 36 : 10, opacity: i === gallery ? 1 : 0.4, transition: "all 200ms" }} />
              ))}
            </div>
            <HintBar items={[{ g: "dpad", label: "切换" }, { g: "circle", label: "关闭" }]} />
          </motion.div>
        )}
      </AnimatePresence>

      {!hideUi && gallery === null && (
        <HintBar
          items={
            zone === "hub"
              ? [{ g: "cross", label: "打开" }, { g: "circle", label: "返回" }]
              : [
                  { g: "cross", label: game ? (game.installed ? "开始" : "安装") : "打开" },
                  { g: "triangle", label: "奖杯" },
                  { g: "options", label: "选项" },
                  { g: "dpad", label: "向下 · 游戏主页" },
                ]
          }
          className={inHub ? "" : "opacity-80"}
        />
      )}
    </div>
  );
}

function FallbackCover({ g }: { g: Game }) {
  return (
    <div className="flex h-full w-full items-end p-3 text-[15px] font-semibold leading-tight" style={{ background: "linear-gradient(150deg,#3a4a6b,#151b2b)" }}>
      {g.name}
    </div>
  );
}

function GameInfo(props: {
  game: Game;
  stage: string;
  progress: number;
  movieName?: string;
  musicOn: boolean;
  zone: Zone;
  act: number;
  actions: string[];
  pct: number;
  plat: boolean;
  showSummary: boolean;
  onAct: (i: number) => void;
}) {
  const { game, stage, zone, act, actions } = props;
  const focused = (k: string) => zone === "actions" && actions[act] === k;
  const btn = (k: string, node: React.ReactNode, cls: string, style?: React.CSSProperties) => (
    <button key={k} onClick={() => props.onAct(actions.indexOf(k))} className={`relative flex items-center justify-center ${cls}`} style={{ ["--r" as string]: "999px", ...style }}>
      {node}
      {focused(k) && <span className="focus-ring pop" />}
    </button>
  );
  return (
    <AnimatePresence mode="wait">
      <motion.div key={game.appid} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.28, ease: "easeOut" }}>
        {/* Now-playing chip: theme music first, trailer audio takes over */}
        <div className="absolute left-[96px] top-[560px] flex h-[40px] items-center gap-3 rounded-full px-4 text-[16px]" style={{ background: "rgba(0,0,0,.35)", backdropFilter: "blur(16px)", opacity: stage === "image" ? 0 : 1, transition: "opacity 400ms" }}>
          {stage === "trailer" ? (
            <>
              <Play size={15} fill="#fff" />
              <span className="text-white/90">预告 · {props.movieName}</span>
              <span className="h-[3px] w-[90px] overflow-hidden rounded-full bg-white/25">
                <span className="block h-full bg-white" style={{ width: `${props.progress * 100}%` }} />
              </span>
            </>
          ) : stage === "loading" ? (
            <>
              <span className="h-3 w-3 animate-spin rounded-full border-2 border-white/30 border-t-white" />
              <span className="text-white/80">正在准备预告…（首帧确认后淡入）</span>
            </>
          ) : (
            <>
              <Eq playing={props.musicOn} className="text-white" />
              <span className="text-white/90">主题曲 · {game.theme.title}</span>
            </>
          )}
        </div>

        <div className="absolute left-[96px] top-[620px] h-[170px] w-[640px]">
          <SmartImg
            srcs={[game.logo]}
            className="absolute bottom-0 left-0 max-h-[170px] max-w-[600px] object-contain object-left-bottom drop-shadow-[0_8px_24px_rgba(0,0,0,.6)]"
            fallback={<div className="absolute bottom-0 left-0 text-[68px] font-bold leading-[1.02] tracking-tight drop-shadow-xl">{game.name}</div>}
          />
        </div>

        <div className="absolute left-[96px] top-[818px] flex items-center gap-5">
          {btn(
            "play",
            game.installed ? (
              <span className="flex items-center gap-3"><Play size={22} fill="currentColor" />开始游戏</span>
            ) : (
              <span className="flex items-center gap-3"><Download size={22} />安装</span>
            ),
            "h-[68px] w-[300px] rounded-full text-[23px] font-semibold",
            { background: "#fff", color: "#0b0d12" },
          )}
          {btn("trailer", <Play size={26} />, "h-[68px] w-[68px] rounded-full", { background: "rgba(255,255,255,.16)", backdropFilter: "blur(12px)" })}
          {btn("more", <MoreHorizontal size={28} />, "h-[68px] w-[68px] rounded-full", { background: "rgba(255,255,255,.16)", backdropFilter: "blur(12px)" })}
        </div>
        <div className="absolute left-[96px] top-[906px] text-[18px] text-white/70">
          上次游玩 {game.lastPlayed} · 已玩 {game.hours} 小时 · {game.genres.slice(0, 2).join(" / ")}
        </div>
        <Spec style={{ left: 96, top: 790 }}>主按钮 300×68 · 圆按钮 68 · 焦点 65ms→.965 / 190ms→1.012 / 300ms 归位</Spec>

        {props.showSummary && (
          <div className="absolute right-[96px] top-[804px]">
            {game.achTotal ? (
              <button
                onClick={() => actions.includes("trophies") && props.onAct(actions.indexOf("trophies"))}
                className="relative flex h-[100px] w-[540px] items-center overflow-hidden rounded-[20px] px-7"
                style={{ background: "rgba(10,12,18,.42)", backdropFilter: "blur(22px)", border: "1px solid rgba(255,255,255,.1)", ["--r" as string]: "20px" }}
              >
                <TrophyIcon tier={props.plat ? "platinum" : "gold"} size={50} glow={props.plat} />
                <div className="mx-6 h-[54px] w-px bg-white/15" />
                <div className="flex-1 text-left">
                  <div className="text-[15px] text-white/60">完成度</div>
                  <div className={`tabular text-[32px] font-semibold leading-tight ${props.plat ? "metal-text" : ""}`}>{props.pct}%</div>
                </div>
                <div className="flex-1 text-left">
                  <div className="text-[15px] text-white/60">已获得</div>
                  <div className="tabular text-[32px] font-semibold leading-tight">
                    {game.earned}
                    <span className="text-[22px] text-white/55">/{game.achTotal}</span>
                  </div>
                </div>
                <div className="absolute bottom-0 left-0 right-0 h-[3px] bg-white/10">
                  <div className="h-full" style={{ width: `${props.pct}%`, background: props.plat ? "linear-gradient(90deg,#8fb2e6,#fff)" : "#fff" }} />
                </div>
                {focused("trophies") && <span className="focus-ring pop" />}
              </button>
            ) : (
              <div className="flex h-[100px] w-[540px] items-center gap-4 rounded-[20px] px-7 text-[18px] text-white/60" style={{ background: "rgba(10,12,18,.35)", backdropFilter: "blur(22px)" }}>
                <TrophyIcon tier="silver" size={44} dim />
                该游戏暂未提供奖杯数据
              </div>
            )}
          </div>
        )}
      </motion.div>
    </AnimatePresence>
  );
}

function HubCard({ kind, game, x, w, focused, musicOn, onClick }: { kind: (typeof HUB)[number]; game: Game; x: number; w: number; focused: boolean; musicOn: boolean; onClick: () => void }) {
  const base = "absolute top-0 h-[340px] cursor-pointer overflow-hidden rounded-[22px] border border-white/10";
  const glass = { background: "rgba(16,19,28,.62)", backdropFilter: "blur(26px)" };
  const head = (icon: React.ReactNode, label: string) => (
    <div className="flex items-center gap-2.5 text-[18px] font-medium text-white/80">
      {icon}
      {label}
    </div>
  );
  let body: React.ReactNode = null;
  const recent = game.trophies.filter((t) => t.earned && t.tier !== "platinum").slice(0, 5);
  if (kind === "trophies") {
    body = game.achTotal ? (
      <div className="flex h-full flex-col p-7">
        {head(<TrophyIcon tier="gold" size={22} />, "奖杯")}
        <div className="mt-5 flex items-end gap-4">
          <span className={`tabular text-[60px] font-semibold leading-none ${hasPlatinum(game) ? "metal-text" : ""}`}>{pct(game)}%</span>
          <span className="pb-2 text-[18px] text-white/60">{game.earned}/{game.achTotal}</span>
        </div>
        <div className="mt-4 h-[5px] overflow-hidden rounded-full bg-white/12">
          <div className="h-full rounded-full bg-white" style={{ width: `${pct(game)}%` }} />
        </div>
        <div className="mt-6 flex gap-6">
          {(["platinum", "gold", "silver", "bronze"] as const).map((t) => (
            <span key={t} className="flex items-center gap-2 text-[19px] tabular">
              <TrophyIcon tier={t} size={28} dim={!game.tiers[t].earned} />
              {game.tiers[t].earned}
            </span>
          ))}
        </div>
        <div className="mt-auto flex gap-2.5">
          {recent.map((t) => (
            <SmartImg key={t.id} srcs={[t.icon]} className="h-[46px] w-[46px] rounded-[10px]" fallback={<TrophyIcon tier={t.tier} size={46} />} />
          ))}
        </div>
      </div>
    ) : (
      <div className="flex h-full flex-col items-center justify-center gap-4 p-8 text-center text-white/60">
        <TrophyIcon tier="silver" size={64} dim />
        <div className="text-[20px]">暂无奖杯数据</div>
        <div className="text-[15px] text-white/40">数据由 Playnite Achievements 提供 · 上次刷新 2 分钟前</div>
      </div>
    );
  }
  if (kind === "trailer") {
    const m = game.movies[0];
    body = m ? (
      <>
        <img src={m.thumb} className="absolute inset-0 h-full w-full object-cover" />
        <div className="absolute inset-0" style={{ background: "linear-gradient(0deg, rgba(0,0,0,.85), rgba(0,0,0,.05) 60%)" }} />
        <div className="absolute left-1/2 top-[42%] flex h-[78px] w-[78px] -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-white/20 backdrop-blur-md">
          <Play size={32} fill="#fff" />
        </div>
        <div className="absolute bottom-6 left-7 right-7">
          <div className="text-[15px] text-white/65">官方预告 · 共 {game.movies.length} 段</div>
          <div className="mt-1 truncate text-[22px] font-medium">{m.name}</div>
        </div>
      </>
    ) : (
      <div className="flex h-full items-center justify-center text-white/50">暂无官方预告</div>
    );
  }
  if (kind === "screens") {
    body = (
      <div className="flex h-full flex-col p-6">
        {head(<ImageIcon size={20} />, `截图 · ${game.screens.length}`)}
        <div className="mt-4 grid flex-1 grid-cols-2 gap-2.5">
          {game.screens.slice(0, 4).map((src) => (
            <img key={src} src={src} className="h-full w-full rounded-[10px] object-cover" />
          ))}
        </div>
      </div>
    );
  }
  if (kind === "music") {
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<Music2 size={20} />, "原声 · 主题曲")}
        <div className="mt-5 flex flex-col gap-3.5">
          {game.theme.tracks.map((t, i) => (
            <div key={t} className="flex items-center gap-3.5 text-[18px]">
              <span className="flex h-[38px] w-[38px] items-center justify-center rounded-[10px] bg-white/10">{i === 0 ? <Eq playing={musicOn} /> : <Music2 size={17} className="text-white/60" />}</span>
              <span className={`truncate ${i === 0 ? "text-white" : "text-white/60"}`}>{t}</span>
            </div>
          ))}
        </div>
        <div className="mt-auto text-[14px] text-white/45">{game.theme.source} · 预告结束自动恢复</div>
      </div>
    );
  }
  if (kind === "stats") {
    const max = Math.max(...game.week, 1);
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<BarChart3 size={20} />, "游玩统计")}
        <div className="mt-4 flex items-end gap-2">
          <span className="tabular text-[56px] font-semibold leading-none">{game.hours}</span>
          <span className="pb-1.5 text-[18px] text-white/60">小时</span>
        </div>
        <div className="mt-1 text-[15px] text-white/50">上次游玩 {game.lastPlayed}</div>
        <div className="mt-auto flex h-[96px] items-end gap-[7px]">
          {game.week.map((v, i) => (
            <span key={i} className="flex-1 rounded-t-[4px]" style={{ height: `${(v / max) * 100}%`, minHeight: 4, background: i === game.week.length - 1 ? "#fff" : "rgba(255,255,255,.3)" }} />
          ))}
        </div>
        <div className="mt-2 flex justify-between text-[13px] text-white/40"><span>14 天前</span><span>今天</span></div>
      </div>
    );
  }
  if (kind === "assets") {
    const rows: [string, string, boolean][] = [
      ["背景", "官方主视觉 · 3840 宽", true],
      ["预告", game.movies.length ? `官方 HLS · ${game.movies.length} 段` : "未获取", game.movies.length > 0],
      ["Logo", game.logo ? "透明 PNG" : "缺失 · 大标题回退", !!game.logo],
      ["主题曲", game.theme.source.split(" · ")[0], true],
    ];
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<Layers size={20} />, "自动素材 · 85 英寸 4K")}
        <div className="mt-5 flex flex-col gap-4">
          {rows.map(([k, v, ok]) => (
            <div key={k} className="flex items-center gap-3 text-[17px]">
              {ok ? <Check size={18} className="text-emerald-300" /> : <AlertTriangle size={18} className="text-amber-300" />}
              <span className="w-[64px] text-white/60">{k}</span>
              <span className="truncate text-white/90">{v}</span>
            </div>
          ))}
        </div>
        <div className="mt-auto text-[14px] text-white/45">低清素材不进入正式背景 / 预告</div>
      </div>
    );
  }
  if (kind === "notes") {
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<NotebookPen size={20} />, "笔记 · 追踪目标")}
        <p className="mt-4 text-[17px] leading-relaxed text-white/80">下次从第三章营地出发；优先升级弓箭。留意隐藏商人位置。</p>
        <div className="mt-auto rounded-[14px] bg-white/8 p-4">
          <div className="text-[14px] text-white/50">追踪</div>
          <div className="mt-1 text-[18px]">收集全部 30 个神社</div>
          <div className="mt-3 h-[4px] rounded-full bg-white/15"><div className="h-full w-[63%] rounded-full bg-white" /></div>
        </div>
      </div>
    );
  }
  return (
    <div onClick={onClick} className={base} style={{ left: x, width: w, ...glass, ["--r" as string]: "22px", overflow: "visible" }}>
      <div className="absolute inset-0 overflow-hidden rounded-[22px]">{body}</div>
      {focused && <span className="focus-ring pop" />}
    </div>
  );
}
