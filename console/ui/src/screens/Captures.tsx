import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Camera, Image as ImageIcon, Upload, Wallpaper } from "lucide-react";
import { HintBar } from "../components/Glyph";
import { Dialog, Menu } from "../components/Dialog";
import { SmartImg } from "../components/SmartImg";
import { api, onInvalidatedDomain, useAppSnapshot, type CaptureView } from "../lib/bridge";
import { useActions } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { sfx } from "../lib/sound";
import { useSettings } from "../lib/settings";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

const SYSTEM_FILTER = "__system__";

type GalleryItem =
  | {
      kind: "capture";
      id: string;
      gameId: string | null;
      image: string;
      thumbnail: string;
      width: number;
      height: number;
      capturedAt: string;
      isNew: boolean;
      capture: CaptureView;
    }
  | {
      kind: "wallpaper";
      id: string;
      gameId: string;
      image: string;
      thumbnail: string;
      wallpaperUrl: string;
    };

function formatCaptureTime(iso: string): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return iso;
  return new Date(t).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

/** 媒体相册与壁纸墙: 统一管理用户截图/本地导入壁纸与官方/插件自动拉取的游戏壁纸。 */
export function Captures({ nav, initialGameId }: { nav: Nav; initialGameId?: string }) {
  const snapshot = useAppSnapshot();
  const { s } = useSettings();
  const [captures, setCaptures] = useState<CaptureView[]>([]);
  const [loading, setLoading] = useState(true);
  const [importing, setImporting] = useState(false);
  const [zone, setZone] = useState<"import" | "filters" | "grid">("grid");
  const [f, setF] = useState(0);
  const [i, setI] = useState(0);
  const [view, setView] = useState<number | null>(null);
  const [menu, setMenu] = useState(false);
  const [del, setDel] = useState(false);
  const filtersRef = useRef<HTMLDivElement>(null);
  const appliedInitialRef = useRef<string | undefined>(undefined);

  const cols = s.textSize === "xlarge" ? 4 : 5;
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const wallpaperSet = useMemo(() => new Set(s.homeWallpaperIds), [s.homeWallpaperIds]);

  const load = useCallback(async () => {
    try {
      const res = await api.capturesList(undefined, { silent: true });
      setCaptures([...res.data].sort((a, b) => b.capturedAt.localeCompare(a.capturedAt)));
    } catch {
      /* keep previous */
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return onInvalidatedDomain("captures", () => void load());
  }, [load]);

  const allItems = useMemo<GalleryItem[]>(() => {
    const out: GalleryItem[] = [];
    const seenUrls = new Set<string>();

    for (const c of captures) {
      out.push({
        kind: "capture",
        id: c.id,
        gameId: c.gameId,
        image: c.image,
        thumbnail: c.thumbnail,
        width: c.width,
        height: c.height,
        capturedAt: c.capturedAt,
        isNew: c.isNew,
        capture: c,
      });
      seenUrls.add(`${c.gameId ?? ""}::${c.image}`);
    }

    for (const g of snapshot.games) {
      const wps = g.media.wallpapers ?? [];
      wps.forEach((wp, idx) => {
        if (!wp) return;
        const key = `${g.id}::${wp}`;
        if (seenUrls.has(key)) return;
        seenUrls.add(key);
        out.push({
          kind: "wallpaper",
          id: `wp:${g.id}:${idx}:${wp}`,
          gameId: g.id,
          image: wp,
          thumbnail: wp,
          wallpaperUrl: wp,
        });
      });
    }

    return out;
  }, [captures, snapshot.games]);

  const filters = useMemo(() => {
    const out: (string | null)[] = [null];
    const seen = new Set<string>();
    let hasSystem = false;

    if (initialGameId && gamesById.has(initialGameId)) {
      seen.add(initialGameId);
      out.push(initialGameId);
    }

    for (const item of allItems) {
      if (item.gameId) {
        if (!seen.has(item.gameId)) {
          seen.add(item.gameId);
          out.push(item.gameId);
        }
      } else {
        hasSystem = true;
      }
    }
    if (hasSystem) out.push(SYSTEM_FILTER);
    return out;
  }, [allItems, initialGameId, gamesById]);

  useEffect(() => {
    if (!initialGameId || appliedInitialRef.current === initialGameId) return;
    const idx = filters.indexOf(initialGameId);
    if (idx >= 0) {
      appliedInitialRef.current = initialGameId;
      setF(idx);
      setI(0);
    }
  }, [initialGameId, filters]);

  useEffect(() => {
    setF((prev) => Math.min(prev, Math.max(0, filters.length - 1)));
  }, [filters.length]);

  useScrollFocused(filtersRef, f, { axis: "x", active: view === null && !menu && !del, margin: 24 });

  const activeFilter = filters[f] ?? null;
  const list = useMemo(() => {
    if (activeFilter === null) return allItems;
    if (activeFilter === SYSTEM_FILTER) return allItems.filter((item) => item.gameId === null);
    return allItems.filter((item) => item.gameId === activeFilter);
  }, [allItems, activeFilter]);

  useEffect(() => {
    setI((prev) => Math.min(prev, Math.max(0, list.length - 1)));
    if (view !== null && view >= list.length) setView(list.length > 0 ? list.length - 1 : null);
  }, [list.length, view]);

  const cur = list[view ?? i];
  const gameName = (gameId: string | null) =>
    gameId ? gamesById.get(gameId)?.title ?? gameId : "系统截图";

  const targetImportGameId =
    activeFilter && activeFilter !== SYSTEM_FILTER ? activeFilter : undefined;

  const handleImportWallpaper = async () => {
    if (importing) return;
    setImporting(true);
    try {
      const res = await api.capturesImportWallpaper(targetImportGameId);
      if (res.data) {
        await load();
        toast.push({
          kind: "info",
          title: "已导入本地壁纸",
          body: targetImportGameId ? `${gameName(targetImportGameId)} · 已加入相册与壁纸墙` : "已加入媒体相册",
        });
      }
    } catch {
      /* bridge toast */
    } finally {
      setImporting(false);
    }
  };

  const handleSetWallpaper = async (c: CaptureView) => {
    setMenu(false);
    try {
      await api.capturesSetHomeWallpaper(c.id);
      toast.push({
        kind: "info",
        title: "已加入首页轮播壁纸",
        body: `${gameName(c.gameId)} · 可在设置 → 首页切换轮播`,
      });
    } catch {
      /* bridge toast */
    }
  };

  const handleSetBackground = async (c: CaptureView) => {
    setMenu(false);
    if (!c.gameId) return;
    try {
      await api.capturesSetGameBackground(c.id, c.gameId);
      toast.push({
        kind: "info",
        title: "已设为该游戏背景",
        body: `${gameName(c.gameId)} · 已锁定为主视觉背景`,
      });
    } catch {
      /* bridge toast */
    }
  };

  const handleAdoptWallpaper = async (
    item: Extract<GalleryItem, { kind: "wallpaper" }>,
    setAsBackground: boolean,
    addToHome: boolean,
  ) => {
    setMenu(false);
    try {
      await api.capturesAdoptGameWallpaper(item.gameId, item.wallpaperUrl, setAsBackground, addToHome);
      await load();
      toast.push({
        kind: "info",
        title:
          setAsBackground && addToHome
            ? "已设为游戏背景并加入首页轮播"
            : setAsBackground
              ? "已设为该游戏背景"
              : "已加入首页轮播壁纸",
        body: gameName(item.gameId),
      });
    } catch {
      /* bridge toast */
    }
  };

  const handleDelete = async (c: CaptureView) => {
    setDel(false);
    try {
      await api.capturesDelete(c.id);
      setCaptures((prev) => prev.filter((item) => item.id !== c.id));
      setView(null);
      toast.push({ kind: "info", title: "已删除截图" });
    } catch {
      /* bridge toast */
    }
  };

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (view !== null) {
        if (a === "left") view > 0 ? (sfx.move("left"), setView(view - 1)) : sfx.edge();
        if (a === "right") view < list.length - 1 ? (sfx.move("right"), setView(view + 1)) : sfx.edge();
        if (a === "options" || a === "confirm") (sfx.open(), setMenu(true));
        if (a === "back") (sfx.back(), setView(null));
        return;
      }
      if (a === "square") {
        sfx.confirm();
        void handleImportWallpaper();
        return;
      }
      if (a === "back") return (sfx.back(), nav.back());
      if (zone === "import") {
        if (a === "confirm") {
          sfx.confirm();
          void handleImportWallpaper();
        }
        if (a === "down") (sfx.move("down"), setZone("filters"));
        return;
      }
      if (zone === "filters" || list.length === 0) {
        if (a === "up") (sfx.move("up"), setZone("import"));
        if (a === "left") f > 0 ? (sfx.move("left"), setF(f - 1), setI(0)) : sfx.edge();
        if (a === "right") f < filters.length - 1 ? (sfx.move("right"), setF(f + 1), setI(0)) : sfx.edge();
        if (a === "down" && list.length > 0) (sfx.move("down"), setZone("grid"));
        return;
      }
      if (a === "left") i % cols > 0 ? (sfx.tick("left"), setI(i - 1)) : sfx.edge();
      if (a === "right") i % cols < cols - 1 && i < list.length - 1 ? (sfx.tick("right"), setI(i + 1)) : sfx.edge();
      if (a === "down") i + cols < list.length ? (sfx.tick("down"), setI(i + cols)) : sfx.edge();
      if (a === "up") i >= cols ? (sfx.tick("up"), setI(i - cols)) : (sfx.move("up"), setZone("filters"));
      if (a === "confirm" && list[i]) (sfx.open(), setView(i));
      if (a === "options" && list[i]) (sfx.open(), setMenu(true));
    },
    !menu && !del,
  );

  const row = Math.floor(i / cols);
  const autoWpCount = allItems.filter((x) => x.kind === "wallpaper").length;

  return (
    <div
      className="absolute inset-0"
      style={{
        background:
          "radial-gradient(90% 80% at 80% 0%, color-mix(in srgb, var(--glow) 14%, #0b1020), var(--surface) 65%)",
      }}
    >
      <div className="absolute left-[96px] right-[96px] top-[48px] flex items-center justify-between gap-6">
        <div className="flex items-baseline gap-5">
          <span className="text-[34px] font-light">媒体相册与壁纸墙</span>
          <span className="flex gap-5 text-[16px] text-white/55">
            <span className="flex items-center gap-1.5">
              <ImageIcon size={17} /> {captures.length} 张截图/本地壁纸
            </span>
            {autoWpCount > 0 && (
              <span className="flex items-center gap-1.5">
                <Wallpaper size={17} /> {autoWpCount} 张自动壁纸
              </span>
            )}
            {s.homeWallpaperIds.length > 0 && (
              <span className="flex items-center gap-1.5 text-[color:var(--glow)]">
                首页轮播 {s.homeWallpaperIds.length} 张
              </span>
            )}
          </span>
        </div>

        <button
          onMouseEnter={() => setZone("import")}
          onClick={() => {
            sfx.confirm();
            void handleImportWallpaper();
          }}
          className="blur-surface relative flex h-[48px] items-center gap-2.5 rounded-full border border-white/15 bg-white/12 px-5 text-[17px] font-medium text-white transition-colors hover:bg-white/20"
          style={{ ["--r" as string]: "999px" }}
        >
          <Upload size={18} />
          <span>
            {importing
              ? "正在导入…"
              : targetImportGameId
                ? `导入本地壁纸 · ${gameName(targetImportGameId)}`
                : "导入本地壁纸"}
          </span>
          {zone === "import" && <span className="focus-ring" style={{ inset: -6 }} />}
        </button>
      </div>

      <div
        ref={filtersRef}
        className="scrollbar-none absolute left-[80px] right-[80px] top-[116px] flex gap-3 overflow-x-auto px-4 py-4"
      >
        {filters.map((key, k) => {
          const label = key === null ? "全部" : key === SYSTEM_FILTER ? "系统截图" : gameName(key);
          const selected = k === f;
          return (
            <button
              key={key ?? "all"}
              data-focus-item={selected ? "true" : undefined}
              onClick={() => (setZone("filters"), setF(k), setI(0))}
              className="relative min-h-[46px] flex-none rounded-full px-5 py-2 text-[17px]"
              style={{
                background: selected ? "#fff" : "rgba(255,255,255,.1)",
                color: selected ? "#000" : "#fff",
                ["--r" as string]: "999px",
              }}
            >
              {label}
              {zone === "filters" && selected && <span className="focus-ring" style={{ inset: -6 }} />}
            </button>
          );
        })}
      </div>

      <div className="absolute bottom-[100px] left-[82px] right-[82px] top-[200px] overflow-hidden">
        {loading ? (
          <div className="flex h-full items-center justify-center text-[19px] text-white/55">
            正在加载媒体相册与壁纸墙…
          </div>
        ) : list.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center text-white/55">
            <Camera size={52} strokeWidth={1.4} className="text-white/35" />
            <div className="text-[22px] text-white/80">暂无截图或壁纸</div>
            <div className="text-[16px] text-white/45">
              按 □ 导入本地高清壁纸，或在控制中心截图、在设置中拉取游戏壁纸墙
            </div>
          </div>
        ) : (
          <div
            className="grid gap-5 p-[14px]"
            style={{
              gridTemplateColumns: `repeat(${cols}, 1fr)`,
              transform: `translateY(${-Math.max(0, (row - 1) * 228)}px)`,
              transition: "transform 180ms",
            }}
          >
            {list.map((item, k) => {
              const focused = zone === "grid" && k === i;
              const isHomeWallpaper = item.kind === "capture" && wallpaperSet.has(item.id);
              const isCurrentHero =
                item.kind === "wallpaper" &&
                gamesById.get(item.gameId)?.media.hero === item.wallpaperUrl;
              return (
                <div
                  key={item.id}
                  onMouseEnter={() => (setZone("grid"), setI(k))}
                  onClick={() => (setZone("grid"), setI(k), setView(k))}
                  className={`relative aspect-video cursor-pointer ${focused ? "pop" : ""}`}
                  style={{ ["--r" as string]: "12px" }}
                >
                  <SmartImg
                    srcs={[item.thumbnail, item.image]}
                    alt={gameName(item.gameId)}
                    className="h-full w-full rounded-[12px] bg-white/[.06] object-cover"
                    fallback={
                      <div className="flex h-full w-full items-center justify-center rounded-[12px] bg-white/[.07] text-[14px] text-white/45">
                        壁纸
                      </div>
                    }
                  />
                  <div className="absolute left-2 top-2 flex items-center gap-1.5">
                    {item.kind === "capture" && item.isNew && (
                      <span className="rounded-full bg-[color:var(--glow)] px-2 py-0.5 text-[11px] font-semibold text-black">
                        新
                      </span>
                    )}
                    <span
                      className={`blur-surface rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        item.kind === "wallpaper"
                          ? "border border-sky-300/35 bg-sky-500/35 text-sky-50"
                          : "bg-black/65 text-white/85"
                      }`}
                    >
                      {item.kind === "wallpaper" ? "官方/插件壁纸" : "截图 / 本地壁纸"}
                    </span>
                  </div>
                  {(isHomeWallpaper || isCurrentHero) && (
                    <span className="blur-surface absolute right-2 top-2 rounded-full bg-emerald-500/80 px-2.5 py-0.5 text-[11px] font-semibold text-black">
                      {isHomeWallpaper ? "已设壁纸" : "当前背景"}
                    </span>
                  )}
                  {focused && <span className="focus-ring" style={{ inset: -7 }} />}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {zone === "grid" && list[i] && (
        <div className="absolute bottom-[44px] left-[96px] text-[17px] text-white/60">
          {gameName(list[i].gameId)} ·{" "}
          {list[i].kind === "capture"
            ? `${list[i].width}×${list[i].height} · ${formatCaptureTime(list[i].capturedAt)}`
            : "官方/插件自动拉取壁纸"}
        </div>
      )}

      <HintBar
        items={
          list.length > 0
            ? [
                { g: "cross", label: "查看" },
                { g: "options", label: "选项" },
                { g: "square", label: "导入壁纸" },
                { g: "circle", label: "返回" },
              ]
            : [
                { g: "square", label: "导入壁纸" },
                { g: "circle", label: "返回" },
              ]
        }
      />

      <AnimatePresence>
        {view !== null && cur && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="absolute inset-0 z-30 bg-black"
          >
            <AnimatePresence mode="wait">
              <motion.div
                key={cur.id}
                initial={{ opacity: 0, scale: 0.98 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.2 }}
                className="absolute inset-0"
              >
                <SmartImg
                  srcs={[cur.image, cur.thumbnail]}
                  alt={gameName(cur.gameId)}
                  className="h-full w-full object-contain"
                />
              </motion.div>
            </AnimatePresence>
            <div className="absolute inset-x-0 bottom-0 flex items-end justify-between bg-gradient-to-t from-black/85 to-transparent px-[96px] pb-[44px] pt-20">
              <div>
                <div className="flex items-center gap-3 text-[24px]">
                  <span>{gameName(cur.gameId)}</span>
                  <span className="rounded-full bg-white/15 px-3 py-0.5 text-[14px] text-white/80">
                    {cur.kind === "wallpaper" ? "官方/插件壁纸" : "截图 / 本地壁纸"}
                  </span>
                </div>
                <div className="mt-1 text-[16px] text-white/55">
                  {cur.kind === "capture"
                    ? `${cur.width}×${cur.height} · ${formatCaptureTime(cur.capturedAt)}`
                    : "自动拉取壁纸墙素材"}{" "}
                  · {view + 1}/{list.length}
                </div>
              </div>
              <div className="text-[16px] text-white/70">← → 切换 · ✕ 选项 · ○ 关闭</div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence>
        {menu && cur && (
          <Menu
            key="cap-menu"
            title={cur.kind === "wallpaper" ? "壁纸选项" : "截图与壁纸选项"}
            style={{ right: 96, bottom: 150 }}
            onClose={() => setMenu(false)}
            items={
              cur.kind === "wallpaper"
                ? [
                    {
                      label: "设为该游戏背景",
                      hint: gameName(cur.gameId),
                      run: () => void handleAdoptWallpaper(cur, true, false),
                    },
                    {
                      label: "加入首页轮播壁纸",
                      hint: "保存到相册并启用轮播",
                      run: () => void handleAdoptWallpaper(cur, false, true),
                    },
                    {
                      label: "同时设为背景并加入轮播",
                      run: () => void handleAdoptWallpaper(cur, true, true),
                    },
                  ]
                : [
                    {
                      label: wallpaperSet.has(cur.id) ? "已在首页轮播壁纸中" : "加入首页轮播壁纸",
                      run: () => void handleSetWallpaper(cur.capture),
                    },
                    ...(cur.gameId
                      ? [
                          {
                            label: "设为该游戏背景",
                            hint: gameName(cur.gameId),
                            run: () => void handleSetBackground(cur.capture),
                          },
                        ]
                      : []),
                    {
                      label: "删除截图",
                      danger: true,
                      run: () => (setMenu(false), setDel(true)),
                    },
                  ]
            }
          />
        )}
        {del && cur && cur.kind === "capture" && (
          <Dialog
            key="cap-del"
            title="删除这张截图/本地壁纸？"
            body="将同时移除文件及首页壁纸/游戏背景引用，删除后无法恢复。"
            buttons={[
              { label: "删除", tone: "danger", run: () => void handleDelete(cur.capture) },
              { label: "取消", run: () => setDel(false) },
            ]}
            initial={1}
            onCancel={() => setDel(false)}
          />
        )}
      </AnimatePresence>
    </div>
  );
}
