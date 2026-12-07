import { useEffect, useRef, useState } from "react";
import { motion, type Transition } from "motion/react";
import { AlertTriangle, Newspaper, RefreshCw, WifiOff } from "lucide-react";
import { HintBar } from "./Glyph";
import { SmartImg } from "./SmartImg";
import type { GameNewsView, GameView, NewsBlockView } from "../lib/bridge";
import { useActions, type Action } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { useMotion } from "../lib/settings";
import { sfx } from "../lib/sound";

export interface NewsReaderProps {
  game: GameView;
  news: GameNewsView | null;
  loading: boolean;
  refreshing: boolean;
  error?: string | null;
  onRefresh: () => void;
  onClose: () => void;
}

const MAX_ARTICLES = 10;
const STEP_SCROLL_PX = 200;
const PAGE_SCROLL_PX = 520;

function formatDate(iso: string | null | undefined): string {
  if (!iso) return "";
  return iso.length >= 10 ? iso.slice(0, 10) : iso;
}

function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 16).replace("T", " ");
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function formatCachedAgo(iso: string | null | undefined): string {
  if (!iso) return "";
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return formatDate(iso);
  const diffMin = Math.max(0, Math.floor((Date.now() - ms) / 60_000));
  if (diffMin < 1) return "刚刚";
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr} 小时前`;
  return formatDateTime(iso);
}

export function NewsReader({
  game,
  news,
  loading,
  refreshing,
  error,
  onRefresh,
  onClose,
}: NewsReaderProps) {
  const m = useMotion();
  const reduced = m.focus === 0;
  const items = (news?.items ?? []).slice(0, MAX_ARTICLES);
  const [activeIdx, setActiveIdx] = useState(0);
  const [pane, setPane] = useState<"list" | "body">("list");
  const navRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  const safeIdx = items.length > 0 ? Math.min(activeIdx, items.length - 1) : 0;
  const activeArticle = items[safeIdx] ?? null;
  const isStale = news?.source === "cache_stale";
  const isUnsupported = news?.source === "unsupported" || game.source !== "steam";
  const cachedTime = formatDateTime(news?.cachedAt);

  useEffect(() => {
    if (bodyRef.current) {
      bodyRef.current.scrollTop = 0;
    }
  }, [activeArticle?.id]);

  useScrollFocused(navRef, safeIdx, {
    active: pane === "list" && items.length > 0,
    margin: 20,
    resetKey: game.id,
  });

  const scrollBodyBy = (delta: number) => {
    const el = bodyRef.current;
    if (!el) return;
    const maxTop = Math.max(0, el.scrollHeight - el.clientHeight);
    if (maxTop <= 0) {
      sfx.edge();
      return;
    }
    const next = Math.max(0, Math.min(maxTop, el.scrollTop + delta));
    if (Math.abs(next - el.scrollTop) < 1) {
      sfx.edge();
      return;
    }
    el.scrollTo({ top: next, behavior: reduced ? "instant" : "smooth" });
  };

  useActions((a: Action) => {
    if (a === "quick" || a === "power") return false;
    if (a === "back") {
      sfx.back();
      onClose();
      return;
    }
    if (a === "square") {
      if (isUnsupported) return;
      if (refreshing) {
        sfx.edge();
      } else {
        sfx.confirm();
        onRefresh();
      }
      return;
    }
    if (items.length === 0) return;

    if (pane === "list") {
      if (a === "up") {
        if (safeIdx > 0) {
          sfx.move("up");
          setActiveIdx(safeIdx - 1);
        } else {
          sfx.edge();
        }
      } else if (a === "down") {
        if (safeIdx < items.length - 1) {
          sfx.move("down");
          setActiveIdx(safeIdx + 1);
        } else {
          sfx.edge();
        }
      } else if (a === "right" || a === "confirm") {
        sfx.move("right");
        setPane("body");
      } else if (a === "l1") {
        scrollBodyBy(-PAGE_SCROLL_PX);
      } else if (a === "r1") {
        scrollBodyBy(PAGE_SCROLL_PX);
      }
      return;
    }

    // pane === "body"
    if (a === "left") {
      sfx.move("left");
      setPane("list");
    } else if (a === "up") {
      scrollBodyBy(-STEP_SCROLL_PX);
    } else if (a === "down") {
      scrollBodyBy(STEP_SCROLL_PX);
    } else if (a === "l1") {
      scrollBodyBy(-PAGE_SCROLL_PX);
    } else if (a === "r1") {
      scrollBodyBy(PAGE_SCROLL_PX);
    }
  });

  const fade: Transition = reduced ? { duration: 0 } : { duration: 0.2, ease: "easeOut" };

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={fade}
      className="blur-surface absolute inset-0 z-[55] flex flex-col px-[80px] pb-[94px] pt-[54px]"
      style={{ background: "rgba(5, 7, 13, 0.86)" }}
    >
      {/* Top Bar */}
      <div className="flex flex-none items-center justify-between gap-6 border-b border-white/10 pb-5">
        <div className="flex min-w-0 items-center gap-3.5">
          <Newspaper size={24} strokeWidth={1.75} className="flex-none text-white/80" />
          <span className="truncate text-[24px] font-semibold tracking-tight text-white">
            {game.title} · 更新与新闻
          </span>
          {isStale ? (
            <span className="flex-none rounded-full border border-amber-400/35 bg-amber-500/15 px-3.5 py-1 text-[14px] font-medium text-amber-300">
              离线缓存
            </span>
          ) : !isUnsupported ? (
            <span className="flex-none rounded-full border border-white/15 bg-white/[.08] px-3.5 py-1 text-[14px] font-medium text-white/80">
              Steam 官方社区公告
            </span>
          ) : null}
        </div>
        <div className="tabular flex flex-none items-center gap-3 text-[15px] text-white/50">
          {refreshing ? (
            <span className="flex items-center gap-2 text-white/80">
              <RefreshCw size={16} className={reduced ? "" : "animate-spin"} />
              正在刷新官方公告…
            </span>
          ) : items.length > 0 ? (
            <span>
              共 {items.length} 条官方公告
              {news?.cachedAt ? ` · 缓存于 ${formatCachedAgo(news.cachedAt)}` : ""}
            </span>
          ) : null}
        </div>
      </div>

      {/* Offline Cache Banner */}
      {isStale && (
        <div className="mt-4 flex flex-none items-center gap-3 rounded-[14px] border border-amber-400/25 bg-amber-500/10 px-5 py-3 text-[15px] leading-snug text-amber-200">
          <WifiOff size={18} strokeWidth={1.75} className="flex-none text-amber-300" />
          <span>
            当前处于离线状态或 Steam 接口暂不可达，正在显示
            {cachedTime ? ` ${cachedTime} 的` : ""}
            本地缓存公告与缓存插图。联网后按 □ 刷新。
          </span>
        </div>
      )}

      {/* Body */}
      <div className="mt-5 min-h-0 flex-1">
        {loading && !news ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[72px] w-[72px] items-center justify-center rounded-[20px] border border-white/12 bg-white/[.05] text-white/75">
              <RefreshCw size={30} strokeWidth={1.6} className={reduced ? "" : "animate-spin"} />
            </div>
            <div className="text-[22px] font-medium text-white">正在加载官方公告…</div>
            <div className="text-[16px] text-white/50">正在同步 Steam 社区更新日志与本地缓存插图</div>
          </div>
        ) : error && !news ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[76px] w-[76px] items-center justify-center rounded-[22px] border border-amber-400/25 bg-amber-500/10 text-amber-300">
              <AlertTriangle size={34} strokeWidth={1.55} />
            </div>
            <div className="text-[24px] font-medium text-white">官方公告加载失败</div>
            <div className="max-w-[600px] text-[17px] leading-relaxed text-white/55">
              {error}。请检查网络或代理设置后按 □ 重试。
            </div>
          </div>
        ) : items.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="flex h-[76px] w-[76px] items-center justify-center rounded-[22px] border border-white/12 bg-white/[.05] text-white/50">
              <Newspaper size={36} strokeWidth={1.45} />
            </div>
            <div className="text-[24px] font-medium text-white">暂无官方公告</div>
            <div className="max-w-[600px] text-[17px] leading-relaxed text-white/50">
              {isUnsupported
                ? "本地游戏暂不提供官方公告；无社区更新日志的游戏同样诚实显示空态。"
                : "该游戏暂未发布 Steam 官方社区公告。你可以按 □ 重新检查更新。"}
            </div>
          </div>
        ) : (
          <div className="grid h-full min-h-0 grid-cols-[440px_1fr] gap-6">
            {/* Left Column: Article List */}
            <div
              ref={navRef}
              className="scrollbar-none flex min-h-0 flex-col gap-3 overflow-y-auto px-3 py-3"
            >
              {items.map((article, i) => {
                const selected = i === safeIdx;
                const focusedHere = selected && pane === "list";
                const dateStr = formatDate(article.publishedAt);
                const sourceLabel = article.author || article.feedLabel || "官方公告";
                return (
                  <button
                    key={article.id}
                    type="button"
                    data-focus-item={selected ? "true" : undefined}
                    onClick={() => {
                      sfx.move("down");
                      setActiveIdx(i);
                      setPane("list");
                    }}
                    className={`relative flex-none cursor-pointer rounded-[14px] border px-5 py-4 text-left transition-colors ${
                      selected
                        ? "border-white/30 bg-white/[.12]"
                        : "border-white/[.08] bg-white/[.035] hover:bg-white/[.07]"
                    }`}
                    style={{ ["--r" as string]: "14px" }}
                  >
                    <div className="line-clamp-2 text-[18px] font-medium leading-snug text-white">
                      {article.title}
                    </div>
                    <div className="tabular mt-2 truncate text-[14px] text-white/50">
                      {dateStr ? `${dateStr} · ${sourceLabel}` : sourceLabel}
                    </div>
                    {focusedHere && (
                      <span
                        className="focus-ring"
                        style={{ inset: -4, borderRadius: 18 }}
                      />
                    )}
                  </button>
                );
              })}
            </div>

            {/* Right Column: Article Body */}
            <div
              onClick={() => setPane("body")}
              className="relative flex min-h-0 flex-col rounded-[18px] border transition-[border-color,box-shadow]"
              style={{
                background: "rgba(14, 17, 26, 0.74)",
                borderColor: pane === "body" ? "rgba(255, 255, 255, 0.42)" : "rgba(255, 255, 255, 0.1)",
                boxShadow:
                  pane === "body"
                    ? "0 0 0 1px rgba(255, 255, 255, 0.14), 0 0 28px color-mix(in srgb, var(--glow) 20%, transparent)"
                    : "none",
                ["--r" as string]: "18px",
              }}
            >
              {activeArticle && (
                <div
                  ref={bodyRef}
                  className="min-h-0 flex-1 overflow-y-auto rounded-[18px] px-10 py-8"
                  style={{
                    scrollbarWidth: "thin",
                    scrollbarColor: "rgba(255,255,255,0.24) transparent",
                  }}
                >
                  <h1
                    className="font-semibold leading-snug text-white"
                    style={{ fontSize: "calc(26px * var(--text-scale))" }}
                  >
                    {activeArticle.title}
                  </h1>
                  <div className="tabular mt-3 flex flex-wrap items-center gap-x-5 gap-y-1 text-[15px] text-white/50">
                    {activeArticle.publishedAt && <span>发布于 {formatDate(activeArticle.publishedAt)}</span>}
                    {activeArticle.author && <span>来源：{activeArticle.author}</span>}
                    {activeArticle.feedLabel && <span>{activeArticle.feedLabel}</span>}
                  </div>

                  <div className="mt-6 space-y-4">
                    {activeArticle.blocks.length > 0 ? (
                      activeArticle.blocks.map((block, idx) => (
                        <NewsBlock key={idx} block={block} articleTitle={activeArticle.title} />
                      ))
                    ) : activeArticle.summary ? (
                      <p className="whitespace-pre-line text-[18px] leading-[1.7] text-white/85">
                        {activeArticle.summary}
                      </p>
                    ) : (
                      <p className="text-[17px] text-white/50">该公告暂无正文内容。</p>
                    )}
                  </div>
                </div>
              )}
              {pane === "body" && (
                <span
                  className="focus-ring"
                  style={{ inset: -4, borderRadius: 22 }}
                />
              )}
            </div>
          </div>
        )}
      </div>

      {/* Bottom PS HintBar */}
      <HintBar
        items={
          isUnsupported
            ? [{ g: "circle", label: "关闭" }]
            : items.length === 0
              ? [
                  { g: "square", label: refreshing ? "刷新中…" : "刷新" },
                  { g: "circle", label: "关闭" },
                ]
              : pane === "list"
                ? [
                    { g: "dpad", label: "↑↓ 切换文章 · → 滚动正文" },
                    { g: "square", label: refreshing ? "刷新中…" : "强制刷新" },
                    { g: "circle", label: "关闭" },
                  ]
                : [
                    { g: "dpad", label: "↑↓ 滚动正文 · ← 返回列表" },
                    { g: "l1", label: "上翻" },
                    { g: "r1", label: "下翻" },
                    { g: "square", label: refreshing ? "刷新中…" : "强制刷新" },
                    { g: "circle", label: "关闭" },
                  ]
        }
      />
    </motion.div>
  );
}

function NewsBlock({ block, articleTitle }: { block: NewsBlockView; articleTitle: string }) {
  if (block.kind === "heading") {
    return <h2 className="pt-2 text-[20px] font-semibold text-[#cfe2ff]">{block.text}</h2>;
  }
  if (block.kind === "paragraph") {
    return (
      <p className="whitespace-pre-line text-[18px] leading-[1.72] text-white/85">{block.text}</p>
    );
  }
  if (block.kind === "list") {
    return (
      <ul className="list-disc space-y-2 pl-6 text-[17px] leading-[1.65] text-white/82">
        {block.items.map((item, i) => (
          <li key={i}>{item}</li>
        ))}
      </ul>
    );
  }
  if (block.kind === "quote") {
    return (
      <blockquote className="rounded-r-[12px] border-l-[3px] border-white/30 bg-white/[.04] px-5 py-3.5 text-[17px] leading-[1.65] text-white/75">
        {block.text}
      </blockquote>
    );
  }
  if (block.kind === "image") {
    return (
      <figure className="my-4 overflow-hidden rounded-[14px] border border-white/10 bg-white/[.04]">
        <SmartImg
          srcs={[block.url]}
          alt={block.alt ?? articleTitle}
          className="max-h-[460px] w-full bg-black/30 object-contain"
          fallback={null}
        />
        {block.alt && <figcaption className="px-4 py-2.5 text-[14px] text-white/50">{block.alt}</figcaption>}
      </figure>
    );
  }
  return null;
}
