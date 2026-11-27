import { Play, Image as ImageIcon, Music2, BarChart3, Layers, NotebookPen, Check, AlertTriangle, Newspaper, Puzzle, SlidersHorizontal } from "lucide-react";
import { SmartImg } from "../components/SmartImg";
import { TrophyIcon } from "../components/TrophyIcon";
import { Eq } from "../components/Eq";
import { pct, hasPlatinum, type Game } from "../data/games";

export const HUB = ["trophies", "trailer", "news", "dlc", "screens", "music", "archive", "config", "assets", "notes"] as const;
export type HubKind = (typeof HUB)[number];
export const HUB_W: Record<HubKind, number> = { trophies: 520, trailer: 560, news: 520, dlc: 360, screens: 440, music: 420, archive: 420, config: 400, assets: 420, notes: 400 };

export function HubCard({ kind, game, x, w, focused, musicOn, onClick }: { kind: HubKind; game: Game; x: number; w: number; focused: boolean; musicOn: boolean; onClick: () => void }) {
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
          <div className="h-full rounded-full" style={{ width: `${pct(game)}%`, background: hasPlatinum(game) ? "linear-gradient(90deg,#8fb2e6,#fff)" : "var(--glow)" }} />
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
        <div className="text-[15px] text-white/40">该平台未提供成就 · 上次同步 2 分钟前</div>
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
  if (kind === "archive") {
    const max = Math.max(...game.months.map((m) => m.hours), 1);
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<BarChart3 size={20} />, "沉浸档案")}
        <div className="mt-4 flex items-end gap-2">
          <span className="tabular text-[56px] font-semibold leading-none">{game.hours}</span>
          <span className="pb-1.5 text-[18px] text-white/60">小时</span>
        </div>
        <div className="mt-1 text-[15px] text-white/50">{game.sessions} 次会话 · 首次游玩 {game.firstPlayed}</div>
        <div className="mt-auto flex h-[96px] items-end gap-[7px]">
          {game.months.map((m, i) => (
            <span key={i} className="flex-1 rounded-t-[4px]" style={{ height: `${(m.hours / max) * 100}%`, minHeight: 3, background: i === game.months.length - 1 ? "var(--glow)" : "color-mix(in srgb, var(--glow) 35%, rgba(255,255,255,.15))" }} />
          ))}
        </div>
        <div className="mt-2 flex justify-between text-[13px] text-white/40"><span>12 个月</span><span>时长曲线 · 奖杯时间线 →</span></div>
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
  if (kind === "news") {
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<Newspaper size={20} />, "更新与新闻")}
        <div className="mt-4 space-y-3.5">
          {game.news.slice(0, 3).map((n) => (
            <div key={n.title}>
              <div className="truncate text-[17px]">{n.title}</div>
              <div className="text-[13px] text-white/45">{n.date} · 官方公告</div>
            </div>
          ))}
          {!game.news.length && <div className="text-[16px] text-white/50">暂无公告</div>}
        </div>
        <div className="mt-auto text-[14px] text-white/45">来自 Steam 社区公告 · ✕ 阅读</div>
      </div>
    );
  }
  if (kind === "dlc") {
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<Puzzle size={20} />, "DLC 与追加内容")}
        <div className="tabular mt-5 text-[56px] font-semibold leading-none">{game.dlcCount}</div>
        <div className="mt-1 text-[16px] text-white/55">{game.dlcCount ? "个追加内容 · 已拥有的会自动安装" : "该游戏没有追加内容"}</div>
        <div className="mt-auto text-[14px] text-white/45">购买在平台客户端完成</div>
      </div>
    );
  }
  if (kind === "config") {
    body = (
      <div className="flex h-full flex-col p-7">
        {head(<SlidersHorizontal size={20} />, "游戏配置")}
        <div className="mt-5 space-y-2.5 text-[17px]">
          <div className="flex justify-between"><span className="text-white/55">画面</span><span>跟随系统 · HDR</span></div>
          <div className="flex justify-between"><span className="text-white/55">帧率</span><span>{game.needsKbm ? "锁 60" : "不限制"}</span></div>
          <div className="flex justify-between"><span className="text-white/55">手柄</span><span>{game.needsKbm ? "映射到键鼠" : "默认"}</span></div>
          <div className="flex justify-between"><span className="text-white/55">性能叠加</span><span>跟随全局</span></div>
        </div>
        <div className="mt-auto text-[14px] text-white/45">启动时自动套用</div>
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
