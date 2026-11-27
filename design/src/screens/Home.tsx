import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { LayoutGrid, Play } from "lucide-react";
import { Backdrop, type VideoState } from "../components/Backdrop";
import { TopBar, TOP_ITEMS, type TopItem } from "../components/TopBar";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import { HintBar } from "../components/Glyph";
import { Spec } from "../components/Spec";
import { useActions, useAnyInput, type Action } from "../lib/input";
import { pad, sfx, sound } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { hasPlatinum, SOURCE_NAME, type Game } from "../data/games";
import { store } from "../lib/store";
import { toast } from "../lib/toast";
import { fmtSession, system, useSystem } from "../lib/system";
import { Dialog, Menu } from "../components/Dialog";
import { HUB, HUB_W, HubCard, type HubKind } from "./HomeHub";
import { CabinetPreview, GameInfo, LibraryPreview, type Stage } from "./HomeInfo";
import type { Nav } from "../App";

const ANCHOR = 96;
const TOP = 124;
const SMALL = 116;
const BIG = 174; // 1.5× selected tile
const GAP = 18;
const HUB_GAP = 26;
const HUB_SHIFT = 560;

type Zone = "top" | "rail" | "actions" | "hub";
type Tile = Game | "library" | "cabinet";

export function Home({ games, sel, setSel, nav }: { games: Game[]; sel: number; setSel: (n: number) => void; nav: Nav }) {
  const { s } = useSettings();
  const sys = useSystem();
  const runningId = sys.session?.game.appid;
  // The running game always sits first on the rail, like a suspended console title.
  const rail = useMemo<Tile[]>(() => {
    const list = [...games].sort((a, b) => (s.homeSort === "name" ? a.name.localeCompare(b.name, "zh") : a.lastPlayedRank - b.lastPlayedRank));
    const run = list.find((g) => g.appid === runningId) ?? sys.session?.game;
    const rest = list.filter((g) => g.appid !== runningId);
    return [...(run ? [run] : []), ...rest.slice(0, s.homeCount - (run ? 1 : 0)), "library", "cabinet"];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games, s.homeCount, s.homeSort, runningId]);
  const count = rail.length;
  const idx = Math.min(sel, count - 1);
  const tile = rail[idx];
  const game: Game | undefined = typeof tile === "object" ? tile : undefined;
  const plat = game ? hasPlatinum(game) : false;
  const isRunning = !!game && game.appid === runningId;
  const [profileMenu, setProfileMenu] = useState(false);
  const [closing, setClosing] = useState(false);
  const [newsOpen, setNewsOpen] = useState(false);

  const [zone, setZone] = useState<Zone>("rail");
  const [topIdx, setTopIdx] = useState(0);
  const [act, setAct] = useState(0);
  const [hub, setHub] = useState(0);
  const [stage, setStage] = useState<Stage>("image");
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
  const [slide, setSlide] = useState(0);

  const actions = game ? [...(isRunning ? ["resume", "close"] : ["play", "trailer"]), "more", ...(game.achTotal && s.trophySummary ? ["trophies"] : [])] : [];
  const wallpapers = game ? [game.hero[0], ...game.screens].filter(Boolean) : [];
  const slideshow = s.homeBg === "slideshow" && wallpapers.length > 1;

  // Selection pipeline: background now → theme music at 200 ms → trailer after the stable dwell.
  useEffect(() => {
    setStage("image");
    setWantVideo(false);
    setImmersive(false);
    setTheater(false);
    setProgress(0);
    setMovie(0);
    setSlide(0);
    if (!game || isRunning) {
      pad.stop(); // a suspended game keeps the home screen silent
      return;
    }
    const t1 = window.setTimeout(() => {
      setStage("music");
      if (musicOn) pad.start(game.tone);
    }, 200);
    const auto = s.homeBg === "trailer" && s.trailerAutoplay && game.movies.length;
    const t2 = auto ? window.setTimeout(() => setWantVideo(true), s.trailerDelay * 1000) : 0;
    return () => {
      clearTimeout(t1);
      clearTimeout(t2);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [game?.appid, s.trailerAutoplay, s.trailerDelay, s.homeBg, isRunning]);

  // Wallpaper slideshow: cross-fade through key art and screenshots while the theme song plays.
  useEffect(() => {
    if (!slideshow || wantVideo) return;
    const t = window.setInterval(() => setSlide((n) => (n + 1) % wallpapers.length), s.slideInterval * 1000);
    return () => clearInterval(t);
  }, [slideshow, wantVideo, wallpapers.length, s.slideInterval, game?.appid]);

  useEffect(() => () => pad.stop(), []);

  const trailerAudible = s.sound && s.trailerAudio && !s.night && sound.ready;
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
    const idle = stage === "trailer" ? 5000 : slideshow && stage === "music" ? 12000 : 0;
    if (!idle || !s.immersiveUi || zone === "hub" || theater || menu !== null || gallery !== null) return;
    const t = window.setTimeout(() => setImmersive(true), idle);
    return () => clearTimeout(t);
  }, [stage, slideshow, lastInput, s.immersiveUi, zone, theater, menu, gallery]);

  const move = (n: number, dir: "left" | "right") => {
    const next = Math.max(0, Math.min(count - 1, n));
    if (next === idx) return sfx.edge();
    sfx.move(dir);
    setSel(next);
    setPopKey((k) => k + 1);
  };

  const launch = () => {
    if (!game) return;
    sfx.confirm();
    if (game.installed) nav.launch(game);
    else toast.push({ kind: "info", title: `已加入下载队列`, body: `${game.name} · 通过 ${SOURCE_NAME[game.source]} 安装，进度见“下载与存储”` });
  };

  const openTile = () => {
    if (game) return launch();
    sfx.open();
    nav.go(tile === "library" ? "library" : "cabinet");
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
    else if (item === "downloads" || item === "notifications") nav.go(item);
    else if (item === "profile") setProfileMenu(true);
  };

  const MENU = game
    ? [
        { label: "查看奖杯", run: () => nav.go("trophies", { game }) },
        { label: "沉浸档案", run: () => nav.go("archive", { game }) },
        { label: store.isFavorite(game.appid) ? "取消收藏" : "加入收藏", run: () => store.toggleFavorite(game.appid) },
        { label: "在游戏库中显示", run: () => nav.go("library", { focus: game.appid }) },
        { label: "重新获取素材", run: () => toast.push({ kind: "info", title: "已加入素材队列", body: "背景 / 预告 / 主题曲 · 85 英寸 4K 规格" }) },
      ]
    : [];

  const hubRun = (k: HubKind) => {
    if (!game) return;
    if (k === "trophies") (sfx.open(), nav.go("trophies", { game }));
    if (k === "archive") (sfx.open(), nav.go("archive", { game }));
    if (k === "trailer") {
      sfx.confirm();
      setTheater(true);
      playTrailer(movie);
    }
    if (k === "screens" && game.screens.length) (sfx.open(), setGallery(0));
    if (k === "music") {
      sfx.toggle(!musicOn);
      setMusicOn((on) => {
        if (on) pad.stop();
        else pad.start(game.tone);
        return !on;
      });
    }
    if (k === "notes") nav.quick();
    if (k === "assets") (sfx.confirm(), toast.push({ kind: "info", title: "素材管理", body: "锁定 / 重新获取 / 清理 · 见设置 → 自动素材" }));
    if (k === "config") (sfx.open(), nav.go("config", { game }));
    if (k === "news") (sfx.open(), setNewsOpen(true));
    if (k === "dlc") (sfx.confirm(), toast.push({ kind: "info", title: `${game.dlcCount} 个追加内容`, body: "已拥有的 DLC 随游戏自动安装；购买请在平台客户端完成" }));
  };

  useActions((a: Action) => {
    if (a === "quick" || a === "power") return false;
    if (immersive) {
      setImmersive(false);
      return;
    }
    if (gallery !== null && game) {
      if (a === "left") gallery > 0 ? (sfx.move("left"), setGallery(gallery - 1)) : sfx.edge();
      if (a === "right") gallery < game.screens.length - 1 ? (sfx.move("right"), setGallery(gallery + 1)) : sfx.edge();
      if (a === "back" || a === "confirm") (sfx.back(), setGallery(null));
      return;
    }
    if (theater) {
      if (a === "back") (sfx.back(), setTheater(false));
      if (a === "right" && game) (sfx.move("right"), playTrailer(movie + 1));
      return;
    }
    if (menu !== null) {
      if (a === "up") menu > 0 ? (sfx.move("up"), setMenu(menu - 1)) : sfx.edge();
      if (a === "down") menu < MENU.length - 1 ? (sfx.move("down"), setMenu(menu + 1)) : sfx.edge();
      if (a === "confirm") (sfx.confirm(), MENU[menu].run(), setMenu(null));
      if (a === "back") (sfx.back(), setMenu(null));
      return;
    }
    if (a === "options" && game) return (sfx.open(), setMenu(0));
    if (zone === "top") {
      if (a === "left") topIdx > 0 ? (sfx.move("left"), setTopIdx(topIdx - 1)) : sfx.edge();
      if (a === "right") topIdx < TOP_ITEMS.length - 1 ? (sfx.move("right"), setTopIdx(topIdx + 1)) : sfx.edge();
      if (a === "down" || a === "back") (sfx.move("down"), setZone("rail"));
      if (a === "confirm") pickTop(TOP_ITEMS[topIdx]);
      return;
    }
    if (zone === "rail") {
      if (a === "left") move(idx - 1, "left");
      if (a === "right") move(idx + 1, "right");
      if (a === "l1") move(0, "left");
      if (a === "r1") move(count - 1, "right");
      if (a === "up") (sfx.move("up"), setZone("top"));
      if (a === "down") game ? (sfx.move("down"), setAct(0), setZone("actions")) : sfx.edge();
      if (a === "confirm") openTile();
      if (a === "triangle") game ? (sfx.open(), nav.go("trophies", { game })) : (sfx.open(), nav.go("cabinet"));
      if (a === "back" && idx !== 0) move(0, "left");
      return;
    }
    if (zone === "actions") {
      if (a === "left") act > 0 ? (sfx.move("left"), setAct(act - 1)) : sfx.edge();
      if (a === "right") act < actions.length - 1 ? (sfx.move("right"), setAct(act + 1)) : sfx.edge();
      if (a === "up" || a === "back") (a === "back" ? sfx.back() : sfx.move("up"), setZone("rail"));
      if (a === "down") (sfx.open(), setZone("hub"));
      if (a === "confirm") runAction(actions[act]);
      return;
    }
    if (zone === "hub") {
      if (a === "left") hub > 0 ? (sfx.move("left"), setHub(hub - 1)) : sfx.edge();
      if (a === "right") hub < HUB.length - 1 ? (sfx.move("right"), setHub(hub + 1)) : sfx.edge();
      if (a === "up" || a === "back") (sfx.back(), setZone("actions"));
      if (a === "confirm") hubRun(HUB[hub]);
    }
  });

  function runAction(k: string) {
    if (k === "play") launch();
    if (k === "resume" && game) (sfx.confirm(), nav.launch(game));
    if (k === "close") (sfx.open(), setClosing(true));
    if (k === "trailer") (sfx.confirm(), playTrailer(movie + (stage === "trailer" ? 1 : 0)));
    if (k === "more") (sfx.open(), setMenu(0));
    if (k === "trophies" && game) (sfx.open(), nav.go("trophies", { game }));
  }

  const tileX = (i: number) => ANCHOR + (i - idx) * (SMALL + GAP) + (i > idx ? BIG - SMALL : 0);
  const inHub = zone === "hub";
  const hideUi = immersive || theater;
  const video = game?.movies[movie]?.hls ?? null;

  let hubLeft = 0;
  const hubX = HUB.map((k) => {
    const x = hubLeft;
    hubLeft += HUB_W[k] + HUB_GAP;
    return x;
  });
  const hubShift = Math.max(0, hubX[hub] + HUB_W[HUB[hub]] - (1920 - ANCHOR * 2));

  const bgImages = game ? (slideshow && !wantVideo ? [wallpapers[slide % wallpapers.length], game.hero[1]] : game.hero) : [];
  const accent = s.dynamicColor && game ? game.accent : undefined;
  const tint =
    tile === "cabinet"
      ? "radial-gradient(90% 80% at 70% 15%, #2c4270 0%, #0d1424 50%, #04060c 100%)"
      : "radial-gradient(110% 90% at 30% 10%, #22304f 0%, #0a0e18 55%, #05070d 100%)";

  return (
    <div className="absolute inset-0" style={accent ? ({ ["--glow" as string]: accent } as React.CSSProperties) : undefined}>
      <Backdrop
        images={bgImages}
        video={video}
        playVideo={wantVideo && !!game}
        muted={!trailerAudible}
        onVideo={onVideo}
        onProgress={setProgress}
        blur={inHub ? 26 : 0}
        dim={inHub ? 0.42 : gallery !== null ? 0.6 : 0}
        vignette={theater ? "none" : "home"}
        tint={tint}
      />
      {/* Dynamic colour wash from the game's key art */}
      {accent && !hideUi && <div className="pointer-events-none absolute inset-0" style={{ background: "radial-gradient(80% 60% at 10% 100%, color-mix(in srgb, var(--glow) 22%, transparent), transparent 70%)", transition: "background 600ms" }} />}
      {(plat || tile === "cabinet") && !hideUi && <PlatinumDust />}

      <TopBar section="games" focus={zone === "top" ? TOP_ITEMS[topIdx] : null} visible={!hideUi && !inHub} onPick={pickTop} />

      <div className="absolute inset-0" style={{ transform: inHub ? `translateY(-${HUB_SHIFT}px)` : "none", transition: "transform 520ms cubic-bezier(.2,.7,.2,1)", opacity: hideUi ? 0 : 1 }}>
        {/* Rail: tiles top-aligned, selected tile fixed at the anchor and enlarged 1.5× */}
        <div style={{ opacity: inHub ? 0 : 1, transition: "opacity 300ms ease" }}>
          {rail.map((t, i) => {
            const selected = i === idx;
            const size = selected ? BIG : SMALL;
            const g = typeof t === "object" ? t : null;
            const tp = g ? hasPlatinum(g) : t === "cabinet";
            return (
              <div
                key={g?.appid ?? (t as string)}
                onMouseEnter={() => zone === "rail" && i !== idx && move(i, i > idx ? "right" : "left")}
                onClick={() => (selected ? openTile() : move(i, i > idx ? "right" : "left"))}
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
                {selected && accent && <span className="game-halo" />}
                <div key={selected ? popKey : undefined} className={`relative h-full w-full ${selected && zone === "rail" ? "pop" : ""}`}>
                  <div className={`relative h-full w-full overflow-hidden ${selected ? `sweep ${tp ? "sweep-plat" : ""}` : ""}`} style={{ borderRadius: selected ? 22 : 18, boxShadow: "0 10px 30px rgba(0,0,0,.45)" }}>
                    {g ? (
                      <SmartImg srcs={g.cover} className="h-full w-full object-cover" fallback={<FallbackCover g={g} />} />
                    ) : t === "library" ? (
                      <div className="flex h-full w-full items-center justify-center" style={{ background: "linear-gradient(145deg, rgba(255,255,255,.22), rgba(255,255,255,.06))", backdropFilter: "blur(20px)" }}>
                        <LayoutGrid size={selected ? 56 : 40} strokeWidth={1.5} />
                      </div>
                    ) : (
                      <div className="flex h-full w-full items-center justify-center" style={{ background: "radial-gradient(circle at 50% 35%, #46629a, #141d33 75%)" }}>
                        <TrophyIcon tier="platinum" size={selected ? 92 : 62} glow />
                      </div>
                    )}
                    {g && g.appid === runningId && (
                      <span className="absolute inset-x-0 bottom-0 flex items-center justify-center gap-1.5 bg-black/60 py-1 text-[12px] font-medium backdrop-blur" style={{ fontSize: selected ? 14 : 11 }}>
                        <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />运行中
                      </span>
                    )}
                    {tp && g && g.appid !== runningId && (
                      <span className="absolute bottom-1.5 right-1.5 flex items-center justify-center rounded-full bg-black/55 backdrop-blur" style={{ width: selected ? 38 : 28, height: selected ? 38 : 28 }}>
                        <TrophyIcon tier="platinum" size={selected ? 26 : 19} glow />
                      </span>
                    )}
                  </div>
                  {selected && zone === "rail" && <span className={`focus-ring ${tp ? "platinum" : ""}`} />}
                </div>
              </div>
            );
          })}
          <AnimatePresence mode="wait">
            <motion.div key={game?.appid ?? String(tile)} initial={{ opacity: 0, x: -8 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.18 }} className="absolute" style={{ left: ANCHOR + BIG + 24, top: TOP + SMALL + 14 }}>
              <div className="flex items-center gap-3 text-[26px] font-medium leading-tight text-white drop-shadow">
                {game ? game.name : tile === "library" ? "游戏库" : "奖杯柜"}
                {plat && <TrophyIcon tier="platinum" size={26} glow />}
              </div>
              <div className="mt-1 text-[16px] text-white/65">{game ? (isRunning ? "运行中" : plat ? `白金达成 · ${SOURCE_NAME[game.source]}` : `${game.installed ? "已安装" : "未安装"} · ${SOURCE_NAME[game.source]}`) : tile === "library" ? `全部 ${games.length} 款游戏` : "全部奖杯与展柜"}</div>
            </motion.div>
          </AnimatePresence>
          <Spec style={{ left: ANCHOR, top: TOP - 30 }}>锚点 x=96 · 选中 174px (1.5×) · 普通 116px · 间距 18 · 切换 260ms（柔和）/ 140ms（轻快）</Spec>
        </div>

        {game ? (
          <GameInfo
            game={game}
            stage={stage}
            progress={progress}
            movieName={game.movies[movie]?.name}
            musicOn={musicOn}
            slide={slideshow && !wantVideo ? { i: slide % wallpapers.length, n: wallpapers.length } : null}
            focusedAction={zone === "actions" ? actions[act] : null}
            showSummary={s.trophySummary}
            showInfo={s.homeInfo}
            inHub={inHub}
            running={isRunning && sys.session ? fmtSession(Date.now() - sys.session.startedAt) : null}
            onAct={(k) => {
              setAct(Math.max(0, actions.indexOf(k)));
              setZone("actions");
              runAction(k);
            }}
          />
        ) : tile === "cabinet" ? (
          <CabinetPreview games={games} />
        ) : (
          <LibraryPreview games={games} />
        )}

        {/* Game hub: activity-style cards that merge trophies, trailers, soundtrack and assets */}
        {game && (
          <div className="absolute" style={{ left: ANCHOR, top: 960, right: 0, opacity: inHub ? 1 : zone === "actions" ? 0.9 : 0, transition: "opacity 400ms ease" }}>
            <div className="mb-5 flex items-center gap-3 text-[20px] text-white/75">
              <span className="font-medium text-white">游戏主页</span>
              <span className="text-white/40">·</span>
              <span>奖杯、预告、原声、沉浸档案与素材</span>
            </div>
            <div className="relative h-[340px]" style={{ transform: `translateX(${-hubShift}px)`, transition: "transform 300ms cubic-bezier(.2,.7,.2,1)" }}>
              {HUB.map((k, i) => (
                <HubCard key={k} kind={k} game={game} x={hubX[i]} w={HUB_W[k]} focused={inHub && hub === i} musicOn={musicOn} onClick={() => (setZone("hub"), setHub(i), hubRun(k))} />
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Immersive / theater: UI recedes, only the logo and progress remain */}
      <AnimatePresence>
        {hideUi && game && (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.6 }} className="pointer-events-none absolute inset-0">
            <div className="absolute inset-x-0 bottom-0 h-[260px]" style={{ background: "linear-gradient(0deg, rgba(0,0,0,.7), transparent)" }} />
            <div className="absolute bottom-[78px] left-[96px] flex items-end gap-6">
              <SmartImg srcs={[game.logo]} className="max-h-[96px] max-w-[340px] object-contain object-left-bottom drop-shadow-2xl" fallback={<div className="text-[40px] font-semibold">{game.name}</div>} />
            </div>
            {stage === "trailer" && (
              <div className="absolute bottom-[56px] left-[96px] right-[96px] h-[3px] overflow-hidden rounded-full bg-white/20">
                <div className="h-full" style={{ width: `${progress * 100}%`, background: "var(--glow)", transition: "width 250ms linear" }} />
              </div>
            )}
            <div className="absolute bottom-[78px] right-[96px] text-right text-[17px] text-white/75">
              {stage === "trailer" ? (
                <div className="mb-1 flex items-center justify-end gap-2 text-white"><Play size={16} fill="#fff" /> {game.movies[movie]?.name}</div>
              ) : (
                <div className="mb-1 text-white">壁纸 {(slide % wallpapers.length) + 1}/{wallpapers.length} · {game.theme.title}</div>
              )}
              {theater ? "○ 返回 · → 下一段预告" : "按任意键返回"}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {menu !== null && game && (
          <motion.div initial={{ opacity: 0, y: 12, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: 12 }} transition={{ duration: 0.18 }} className="absolute bottom-[300px] left-[470px] z-30 w-[380px] overflow-hidden rounded-[18px] border border-white/10 py-2 shadow-2xl" style={{ background: "rgba(22,26,36,.92)", backdropFilter: "blur(30px)" }}>
            {MENU.map((m, i) => (
              <div key={m.label} onClick={() => (m.run(), setMenu(null))} className="relative mx-2 cursor-pointer rounded-[12px] px-5 py-3.5 text-[20px]">
                {i === menu && <motion.span layoutId="home-menu" className="absolute inset-0 rounded-[12px] bg-white/15" transition={{ type: "spring", stiffness: 500, damping: 38 }} />}
                <span className="relative">{m.label}</span>
              </div>
            ))}
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {gallery !== null && game && (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="absolute inset-0 z-30 flex flex-col items-center justify-center">
            <AnimatePresence mode="wait">
              <motion.img key={gallery} src={game.screens[gallery]} initial={{ opacity: 0, scale: 0.97 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }} className="max-h-[820px] max-w-[1560px] rounded-[18px] shadow-2xl" />
            </AnimatePresence>
            <div className="mt-8 flex gap-3">
              {game.screens.map((_, i) => (
                <span key={i} className="h-1.5 rounded-full bg-white" style={{ width: i === gallery ? 36 : 10, opacity: i === gallery ? 1 : 0.4, transition: "all 200ms" }} />
              ))}
            </div>
            <HintBar items={[{ g: "dpad", label: "切换" }, { g: "circle", label: "关闭" }]} />
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {profileMenu && (
          <Menu
            key="pm"
            title={system.get().users.find((u) => u.id === system.get().user)?.name}
            style={{ right: 78, top: 110 }}
            onClose={() => setProfileMenu(false)}
            items={[
              { label: "奖杯柜", run: () => (setProfileMenu(false), nav.go("cabinet")) },
              { label: "相册", run: () => (setProfileMenu(false), nav.go("captures")) },
              { label: "切换用户", run: () => (setProfileMenu(false), nav.go("users")) },
            ]}
          />
        )}
        {closing && sys.session && (
          <Dialog key="close" title={`关闭《${sys.session.game.name}》？`} body="未保存的进度可能会丢失。" initial={1} onCancel={() => setClosing(false)} buttons={[{ label: "关闭游戏", tone: "danger", run: () => { const n = sys.session!.game.name; system.close(); setClosing(false); toast.push({ kind: "info", title: "游戏已关闭", body: n }); } }, { label: "取消", run: () => setClosing(false) }]} />
        )}
        {newsOpen && game && (
          <Dialog key="news" wide title={`${game.name} · 更新与新闻`} body={<div className="space-y-4">{game.news.map((n) => <div key={n.title}><div className="text-[19px] text-white">{n.title}</div><div className="text-[14px] text-white/45">{n.date}</div><div className="mt-1 line-clamp-2 text-[16px]">{n.body}</div></div>)}</div>} buttons={[{ label: "关闭", run: () => setNewsOpen(false) }]} onCancel={() => setNewsOpen(false)} />
        )}
      </AnimatePresence>

      {!hideUi && gallery === null && (
        <HintBar
          items={
            zone === "hub"
              ? [{ g: "cross", label: "打开" }, { g: "circle", label: "返回" }]
              : game
                ? [{ g: "cross", label: game.installed ? "开始" : "安装" }, { g: "triangle", label: "奖杯" }, { g: "options", label: "选项" }, { g: "dpad", label: "向下 · 游戏主页" }]
                : [{ g: "cross", label: "打开" }]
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

/** Slow platinum motes drifting over the background of completed games. */
function PlatinumDust() {
  const motes = useMemo(() => Array.from({ length: 26 }, (_, i) => ({ x: 4 + ((i * 37.7) % 92), d: 9 + (i % 7) * 1.6, delay: -(i * 1.9) % 14, s: 1.5 + (i % 3) })), []);
  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden">
      {motes.map((m, i) => (
        <span key={i} className="absolute rounded-full" style={{ left: `${m.x}%`, bottom: -10, width: m.s, height: m.s, background: "#e6efff", opacity: 0.55, boxShadow: "0 0 10px #a9c4ef", animation: `rise ${m.d}s linear ${m.delay}s infinite` }} />
      ))}
    </div>
  );
}
