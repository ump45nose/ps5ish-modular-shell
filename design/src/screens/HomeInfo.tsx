import { AnimatePresence, motion } from "motion/react";
import { MoreHorizontal, Play, Download, Gamepad2, Languages, Users, Image as ImageIcon, Keyboard, Rocket, X } from "lucide-react";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon, TIER_NAME } from "../components/TrophyIcon";
import { Eq } from "../components/Eq";
import { Spec } from "../components/Spec";
import { pct, hasPlatinum, profile, recentTrophies, SOURCE_NAME, type Game } from "../data/games";

export type Stage = "image" | "music" | "loading" | "trailer";

export function GameInfo(props: {
  game: Game;
  stage: Stage;
  progress: number;
  movieName?: string;
  musicOn: boolean;
  slide: { i: number; n: number } | null;
  focusedAction: string | null;
  showSummary: boolean;
  showInfo: boolean;
  inHub: boolean;
  running: string | null;
  onAct: (k: string) => void;
}) {
  const { game, stage } = props;
  const plat = hasPlatinum(game);
  const p = pct(game);
  const platDate = game.trophies.find((t) => t.tier === "platinum")?.date;
  const btn = (k: string, node: React.ReactNode, cls: string, style?: React.CSSProperties) => (
    <button key={k} onClick={() => props.onAct(k)} className={`relative flex items-center justify-center ${cls}`} style={{ ["--r" as string]: "999px", ...style }}>
      {node}
      {props.focusedAction === k && <span className="focus-ring pop" />}
    </button>
  );
  return (
    <AnimatePresence mode="wait">
      <motion.div key={game.appid} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.28, ease: "easeOut" }}>
        {/* Now playing: theme song → trailer, or the wallpaper slideshow index */}
        <div className="absolute left-[96px] top-[516px] flex h-[40px] items-center gap-3 rounded-full px-4 text-[16px]" style={{ background: "rgba(0,0,0,.35)", backdropFilter: "blur(16px)", opacity: stage === "image" || props.inHub ? 0 : 1, transition: "opacity 400ms" }}>
          {stage === "trailer" ? (
            <>
              <Play size={15} fill="#fff" />
              <span className="text-white/90">预告 · {props.movieName}</span>
              <span className="h-[3px] w-[90px] overflow-hidden rounded-full bg-white/25">
                <span className="block h-full" style={{ width: `${props.progress * 100}%`, background: "var(--glow)" }} />
              </span>
            </>
          ) : stage === "loading" ? (
            <>
              <span className="h-3 w-3 animate-spin rounded-full border-2 border-white/30 border-t-white" />
              <span className="text-white/80">正在准备预告…（首帧确认后淡入）</span>
            </>
          ) : (
            <>
              <Eq playing={props.musicOn} className="text-[color:var(--glow)]" />
              <span className="text-white/90">主题曲 · {game.theme.title}</span>
              {props.slide && (
                <span className="ml-1 flex items-center gap-2 border-l border-white/20 pl-3 text-white/70">
                  <ImageIcon size={15} /> 壁纸 {props.slide.i + 1}/{props.slide.n}
                  <span className="flex gap-1">
                    {Array.from({ length: props.slide.n }, (_, k) => (
                      <span key={k} className="h-1.5 rounded-full bg-white" style={{ width: k === props.slide!.i ? 14 : 5, opacity: k === props.slide!.i ? 1 : 0.4, transition: "all 300ms" }} />
                    ))}
                  </span>
                </span>
              )}
            </>
          )}
        </div>

        <div className="absolute left-[96px] top-[572px] h-[170px] w-[680px]">
          <SmartImg
            srcs={[game.logo]}
            className="absolute bottom-0 left-0 max-h-[170px] max-w-[600px] object-contain object-left-bottom drop-shadow-[0_8px_24px_rgba(0,0,0,.6)]"
            fallback={<div className="absolute bottom-0 left-0 text-[68px] font-bold leading-[1.02] tracking-tight drop-shadow-xl">{game.name}</div>}
          />
        </div>

        <div className="absolute left-[96px] top-[772px] flex items-center gap-5">
          {props.running ? (
            <>
              {btn("resume", <span className="flex items-center gap-3"><Play size={22} fill="currentColor" />返回游戏</span>, "h-[68px] w-[300px] rounded-full text-[23px] font-semibold", { background: "#fff", color: "#0b0d12" })}
              {btn("close", <span className="flex items-center gap-2.5"><X size={22} />关闭游戏</span>, "h-[68px] rounded-full px-8 text-[20px]", { background: "rgba(255,255,255,.16)", backdropFilter: "blur(12px)" })}
            </>
          ) : btn(
            "play",
            game.installed ? <span className="flex items-center gap-3"><Play size={22} fill="currentColor" />开始游戏</span> : <span className="flex items-center gap-3"><Download size={22} />安装</span>,
            "h-[68px] w-[300px] rounded-full text-[23px] font-semibold",
            { background: "#fff", color: "#0b0d12" },
          )}
          {btn("trailer", <Play size={26} />, "h-[68px] w-[68px] rounded-full", { background: "rgba(255,255,255,.16)", backdropFilter: "blur(12px)" })}
          {btn("more", <MoreHorizontal size={28} />, "h-[68px] w-[68px] rounded-full", { background: "rgba(255,255,255,.16)", backdropFilter: "blur(12px)" })}
          {plat && (
            <span className="relative ml-2 flex h-[48px] items-center gap-2.5 overflow-hidden rounded-full px-5" style={{ background: "linear-gradient(120deg, rgba(150,185,240,.22), rgba(255,255,255,.08))" }}>
              <span className="plat-edge" />
              <TrophyIcon tier="platinum" size={26} glow />
              <span className="metal-text text-[18px] font-semibold">白金达成</span>
              <span className="text-[15px] text-white/60">{platDate?.slice(0, 10)}</span>
            </span>
          )}
        </div>
        <div className="absolute left-[96px] top-[862px] flex items-center gap-3 text-[18px] text-white/70">
          {props.running && (
            <>
              <span className="flex items-center gap-2 text-emerald-300"><span className="h-2 w-2 rounded-full bg-emerald-400" />运行中 {props.running}</span>
              <span className="text-white/30">·</span>
            </>
          )}
          <span>上次游玩 {game.lastPlayed}</span>
          <span className="text-white/30">·</span>
          <span>已玩 {game.hours} 小时</span>
          <span className="text-white/30">·</span>
          <span>{game.installed ? "已安装" : "未安装"} · {SOURCE_NAME[game.source]}</span>
        </div>
        <Spec style={{ left: 96, top: 744 }}>主按钮 300×68 · 圆按钮 68 · 焦点 65ms→.965 / 190ms→1.012 / 300ms 归位</Spec>

        {props.showInfo && (
          <div className="absolute right-[96px] top-[478px] w-[560px]" style={{ opacity: props.inHub ? 0 : 1, transition: "opacity 300ms" }}>
            <div className="flex flex-wrap gap-2">
              {game.genres.map((g) => (
                <span key={g} className="rounded-full border border-white/15 bg-black/25 px-3 py-1 text-[15px] text-white/80 backdrop-blur">{g}</span>
              ))}
            </div>
            <p className="mt-4 line-clamp-3 text-[18px] leading-[1.6] text-white/80 drop-shadow">{game.short}</p>
            <div className="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2 text-[15px] text-white/70">
              {game.metacritic && (
                <span className="flex items-center gap-2">
                  <span className="flex h-[28px] w-[34px] items-center justify-center rounded-[6px] text-[15px] font-bold text-black" style={{ background: game.metacritic >= 85 ? "#66cc33" : game.metacritic >= 75 ? "#ffcc33" : "#ff6a4d" }}>{game.metacritic}</span>
                  Metacritic
                </span>
              )}
              {game.controller && <span className="flex items-center gap-1.5"><Gamepad2 size={17} /> 完全支持手柄</span>}
              {game.zh && <span className="flex items-center gap-1.5"><Languages size={17} /> {game.zhAudio ? "中文配音" : "简体中文"}</span>}
              {game.modes.length > 0 && <span className="flex items-center gap-1.5"><Users size={17} /> {game.modes.slice(0, 2).join(" / ")}</span>}
              {game.age > 0 && <span className="rounded-[5px] border border-white/40 px-1.5 text-[13px] font-semibold">{game.age}+</span>}
            </div>
            {(game.needsKbm || game.source !== "steam") && (
              <div className="mt-3 flex flex-wrap gap-2 text-[15px]">
                {game.needsKbm && <span className="flex items-center gap-1.5 rounded-full bg-amber-200/15 px-3 py-1 text-amber-100/90"><Keyboard size={15} /> 需要键盘和鼠标</span>}
                {(game.source === "epic" || game.source === "xbox") && <span className="flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1 text-white/80"><Rocket size={15} /> 通过 {game.source === "epic" ? "Epic Games 启动器" : "Xbox 应用"}启动</span>}
                {game.source === "local" && <span className="rounded-full bg-white/10 px-3 py-1 text-white/80">本地游戏 · 手动添加</span>}
              </div>
            )}
            <div className="mt-3 text-[15px] text-white/50">
              {game.developer}
              {game.publisher && game.publisher !== game.developer ? ` · ${game.publisher}` : ""} · {game.release}
            </div>
          </div>
        )}

        {props.showSummary && (
          <div className="absolute right-[96px] top-[792px]">
            {game.achTotal ? (
              <button
                onClick={() => props.onAct("trophies")}
                className="relative flex h-[100px] w-[560px] items-center rounded-[20px] px-7"
                style={{ background: plat ? "linear-gradient(120deg, rgba(40,58,95,.55), rgba(10,12,18,.45))" : "rgba(10,12,18,.42)", backdropFilter: "blur(22px)", border: plat ? "none" : "1px solid rgba(255,255,255,.1)", ["--r" as string]: "20px" }}
              >
                {plat && <span className="plat-edge" style={{ borderRadius: 20 }} />}
                <TrophyIcon tier={plat ? "platinum" : "gold"} size={50} glow={plat} />
                <div className="mx-6 h-[54px] w-px bg-white/15" />
                <div className="flex-1 text-left">
                  <div className="text-[15px] text-white/60">完成度</div>
                  <div className={`tabular text-[32px] font-semibold leading-tight ${plat ? "metal-text" : ""}`}>{p}%</div>
                </div>
                <div className="flex-1 text-left">
                  <div className="text-[15px] text-white/60">{plat ? "白金" : "已获得"}</div>
                  <div className={`tabular text-[32px] font-semibold leading-tight ${plat ? "metal-text" : ""}`}>
                    {game.earned}
                    <span className="text-[22px] opacity-60">/{game.achTotal}</span>
                  </div>
                </div>
                <div className="absolute bottom-0 left-5 right-5 h-[3px] overflow-hidden rounded-full bg-white/10">
                  <div className="h-full" style={{ width: `${p}%`, background: plat ? "linear-gradient(90deg,#8fb2e6,#fff,#a9c4ef)" : "var(--glow)" }} />
                </div>
                {props.focusedAction === "trophies" && <span className={`focus-ring pop ${plat ? "platinum" : ""}`} />}
              </button>
            ) : (
              <div className="flex h-[100px] w-[560px] items-center gap-4 rounded-[20px] px-7 text-[18px] text-white/60" style={{ background: "rgba(10,12,18,.35)", backdropFilter: "blur(22px)" }}>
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

/** Info shown when the 奖杯柜 tile is selected: profile summary and a cross-game "recently earned" feed. */
export function CabinetPreview({ games }: { games: Game[] }) {
  const pr = profile(games);
  const recent = recentTrophies(games).slice(0, 6);
  return (
    <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.28 }}>
      <div className="absolute left-[96px] top-[480px] flex items-end gap-10">
        <div>
          <div className="text-[20px] text-white/60">奖杯柜</div>
          <div className="mt-1 flex items-end gap-4">
            <span className="metal-text tabular text-[96px] font-semibold leading-none">{pr.level}</span>
            <span className="pb-3 text-[22px] text-white/70">奖杯等级</span>
          </div>
          <div className="mt-3 h-[5px] w-[420px] overflow-hidden rounded-full bg-white/15">
            <div className="h-full rounded-full" style={{ width: `${pr.next * 100}%`, background: "linear-gradient(90deg,#8fb2e6,#fff)" }} />
          </div>
        </div>
        <div className="flex gap-8 pb-4">
          {(["platinum", "gold", "silver", "bronze"] as const).map((t) => (
            <div key={t} className="flex items-center gap-3">
              <TrophyIcon tier={t} size={44} glow={t === "platinum"} />
              <div>
                <div className={`tabular text-[30px] font-semibold leading-none ${t === "platinum" ? "metal-text" : ""}`}>{pr.tiers[t]}</div>
                <div className="mt-1 text-[14px] text-white/55">{TIER_NAME[t].replace("奖杯", "")}</div>
              </div>
            </div>
          ))}
        </div>
      </div>
      <div className="absolute left-[96px] top-[700px]">
        <div className="mb-4 text-[20px] font-medium">最近获得</div>
        <div className="flex gap-5">
          {recent.map(({ t, g }) => (
            <div key={t.id} className="relative flex w-[270px] items-center gap-4 rounded-[18px] p-4" style={{ background: t.tier === "platinum" ? "linear-gradient(120deg, rgba(150,185,240,.22), rgba(255,255,255,.06))" : "rgba(10,12,18,.45)", backdropFilter: "blur(20px)" }}>
              {t.tier === "platinum" && <span className="plat-edge" style={{ borderRadius: 18 }} />}
              <SmartImg srcs={[t.icon]} className="h-[64px] w-[64px] flex-none rounded-[12px]" fallback={<span className="flex h-[64px] w-[64px] flex-none items-center justify-center rounded-[12px] bg-white/8"><TrophyIcon tier={t.tier} size={44} glow /></span>} />
              <div className="min-w-0">
                <div className={`truncate text-[17px] font-medium ${t.tier === "platinum" ? "metal-text" : ""}`}>{t.tier === "platinum" ? "白金奖杯" : t.name}</div>
                <div className="truncate text-[14px] text-white/55">{g.name}</div>
                <div className="mt-1 flex items-center gap-1.5 text-[13px] text-white/45"><TrophyIcon tier={t.tier} size={16} />{t.date?.slice(0, 10)}</div>
              </div>
            </div>
          ))}
        </div>
      </div>
    </motion.div>
  );
}

export function LibraryPreview({ games }: { games: Game[] }) {
  return (
    <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.28 }} className="absolute left-[96px] top-[520px]">
      <div className="text-[64px] font-semibold leading-none">游戏库</div>
      <div className="mt-4 text-[20px] text-white/65">
        {games.length} 款游戏 · 已安装 {games.filter((g) => g.installed).length} · 收藏 {games.filter((g) => g.favorite).length} · 白金 {games.filter(hasPlatinum).length}
      </div>
      <div className="mt-8 flex gap-3">
        {games.slice(0, 9).map((g) => (
          <SmartImg key={g.appid} srcs={g.cover} className="h-[150px] w-[100px] rounded-[8px] object-cover shadow-xl" />
        ))}
      </div>
    </motion.div>
  );
}
