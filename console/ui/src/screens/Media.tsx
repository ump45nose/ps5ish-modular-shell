import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import { TopBar, TOP_ITEMS, type TopItem } from "../components/TopBar";
import { Dialog, Menu } from "../components/Dialog";
import { Glyph } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import { NetworkSheet } from "../components/NetworkSheet";
import {
  api,
  getPreviewParams,
  normalizeIpcError,
  onInvalidatedDomain,
  useAppSnapshot,
  useMediaLaunchState,
  type NetworkStatusView,
  type PluginView,
} from "../lib/bridge";
import { bgm } from "../lib/bgm";
import { useActions, type Action } from "../lib/input";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

export interface MediaProps {
  nav: Nav;
  sel?: number;
  setSel?: (n: number) => void;
  onPower?: () => void;
  onResumeBgm?: () => void;
  bootActive?: boolean;
}

type Zone = "top" | "rail" | "actions";
type KbEdit = { kind: "binaryPath" | "serviceUrl"; plugin: PluginView };

const TILE_TOP = 150;
const TILE_LEFT = 96;
const TILE_BIG = 246;
const TILE_SMALL = 174;
const TILE_GAP = 22;
const LAUNCH_OVERLAY_DELAY_MS = 300;

function parseHexRgb(hex: string | null | undefined, fallback: [number, number, number]): [number, number, number] {
  if (!hex) return fallback;
  const clean = hex.trim().replace(/^#/, "");
  if (clean.length === 3) {
    const r = Number.parseInt(clean[0] + clean[0], 16);
    const g = Number.parseInt(clean[1] + clean[1], 16);
    const b = Number.parseInt(clean[2] + clean[2], 16);
    if (!Number.isNaN(r) && !Number.isNaN(g) && !Number.isNaN(b)) return [r, g, b];
  }
  if (clean.length === 6) {
    const r = Number.parseInt(clean.slice(0, 2), 16);
    const g = Number.parseInt(clean.slice(2, 4), 16);
    const b = Number.parseInt(clean.slice(4, 6), 16);
    if (!Number.isNaN(r) && !Number.isNaN(g) && !Number.isNaN(b)) return [r, g, b];
  }
  return fallback;
}

function formatLastOpened(iso: string | null | undefined): string {
  if (!iso) return "从未打开";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "从未打开";
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfDate = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((startOfToday - startOfDate) / 86_400_000);
  if (diffDays === 0) return `今天 ${hm}`;
  if (diffDays === 1) return `昨天 ${hm}`;
  return `${d.getMonth() + 1}月${d.getDate()}日 ${hm}`;
}

function ServiceGlyph({
  icon,
  size,
  className = "",
}: {
  icon: string | null | undefined;
  size: number;
  className?: string;
}) {
  if (icon === "globe") {
    return (
      <svg
        viewBox="0 0 24 24"
        width={size}
        height={size}
        fill="none"
        stroke="currentColor"
        strokeWidth={1.7}
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
        className={className}
      >
        <circle cx="12" cy="12" r="8.5" />
        <path d="M3.5 12h17M12 3.5c2.6 2.4 3.8 5.2 3.8 8.5s-1.2 6.1-3.8 8.5c-2.6-2.4-3.8-5.2-3.8-8.5s1.2-6.1 3.8-8.5z" />
      </svg>
    );
  }
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      aria-hidden="true"
      className={className}
    >
      <path d="M9 6.8v10.4l8.6-5.2z" fill="currentColor" />
    </svg>
  );
}

export function Media({
  nav,
  sel: controlledSel,
  setSel: setControlledSel,
  onPower,
  onResumeBgm,
  bootActive = false,
}: MediaProps) {
  const snapshot = useAppSnapshot();
  const launchState = useMediaLaunchState();
  const previewParams = useMemo(() => getPreviewParams(), []);

  const [plugins, setPlugins] = useState<PluginView[]>([]);
  const [innerSel, setInnerSel] = useState(0);
  const sel = controlledSel ?? innerSel;
  const setSel = setControlledSel ?? setInnerSel;

  const [zone, setZone] = useState<Zone>("rail");
  const [topIdx, setTopIdx] = useState(1); // "media" tab
  const [topPulse, setTopPulse] = useState(0);
  const [act, setAct] = useState(0);
  const [menuOpen, setMenuOpen] = useState(false);
  const [kbEdit, setKbEdit] = useState<KbEdit | null>(null);
  const [kbDraft, setKbDraft] = useState("");
  const [netSheetOpen, setNetSheetOpen] = useState(false);
  const [netStatus, setNetStatus] = useState<NetworkStatusView | null>(null);

  // S2 300ms anti-flash overlay state + 0.4s loading dots
  const [showLaunchingOverlay, setShowLaunchingOverlay] = useState(
    () => previewParams.mediaState === "s2",
  );
  const [dotIdx, setDotIdx] = useState(0);
  const prevPhaseRef = useRef(launchState.phase);

  const loadPlugins = useCallback(async () => {
    const res = await api.pluginsList({ silent: true }).catch(() => null);
    if (res) setPlugins(res.data);
  }, []);

  useEffect(() => {
    void loadPlugins();
    return onInvalidatedDomain("plugins", () => void loadPlugins());
  }, [loadPlugins]);

  const mediaPlugins = useMemo(() => {
    return plugins
      .filter(
        (p) =>
          p.enabled &&
          (p.capabilities.includes("media_launcher") || p.capabilities.includes("media_web")),
      )
      .sort((a, b) => (a.order ?? 99) - (b.order ?? 99));
  }, [plugins]);

  const count = mediaPlugins.length;
  const idx = count > 0 ? Math.min(sel, count - 1) : 0;
  const active = mediaPlugins[idx] ?? null;

  // Apply preview ?mediaCard=emby-web once plugins load
  const appliedPreviewCardRef = useRef(false);
  useEffect(() => {
    if (appliedPreviewCardRef.current || !previewParams.mediaCard || mediaPlugins.length === 0) return;
    const found = mediaPlugins.findIndex((p) => p.id === previewParams.mediaCard);
    if (found >= 0) {
      appliedPreviewCardRef.current = true;
      setSel(found);
    }
  }, [previewParams.mediaCard, mediaPlugins, setSel]);

  // 300ms anti-flash for S2 launching screen
  useEffect(() => {
    if (launchState.phase !== "launching") {
      setShowLaunchingOverlay(false);
      return;
    }
    if (previewParams.mediaState === "s2") {
      setShowLaunchingOverlay(true);
      return;
    }
    setShowLaunchingOverlay(false);
    const timer = window.setTimeout(() => {
      setShowLaunchingOverlay(true);
    }, LAUNCH_OVERLAY_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [launchState.phase, previewParams.mediaState]);

  // 0.4s loading dots cycle on S2
  useEffect(() => {
    if (!showLaunchingOverlay) {
      setDotIdx(0);
      return;
    }
    setDotIdx(0);
    const id = window.setInterval(() => {
      setDotIdx((n) => (n + 1) % 3);
    }, 400);
    return () => window.clearInterval(id);
  }, [showLaunchingOverlay]);

  // Keep focus on EmbyView card when returning from exited(0) / idle
  useEffect(() => {
    const prev = prevPhaseRef.current;
    prevPhaseRef.current = launchState.phase;
    if (
      (launchState.phase === "exited" || launchState.phase === "idle") &&
      prev !== "idle" &&
      prev !== "exited"
    ) {
      const targetId = launchState.pluginId ?? "embyview";
      const targetIdx = mediaPlugins.findIndex((p) => p.id === targetId);
      if (targetIdx >= 0) setSel(targetIdx);
      setZone("rail");
      setAct(0);
    }
  }, [launchState.phase, launchState.pluginId, mediaPlugins, setSel]);

  const launchPlugin = useCallback(
    async (plugin: PluginView) => {
      if (plugin.capabilities.includes("media_web") && !plugin.serviceUrl?.trim()) {
        sfx.open();
        setKbDraft("");
        setKbEdit({ kind: "serviceUrl", plugin });
        toast.push({
          kind: "info",
          title: "请先配置 Emby 网页地址",
          body: "输入以 http:// 或 https:// 开头的家庭 Emby 地址",
        });
        return;
      }

      sfx.confirm();
      const isLauncher = plugin.capabilities.includes("media_launcher");
      if (isLauncher) {
        bgm.suspend();
      }
      try {
        const next = await api.mediaPluginLaunch(plugin.id, { silent: true });
        if (
          isLauncher &&
          next.phase !== "launching" &&
          next.phase !== "running" &&
          next.phase !== "unresponsive"
        ) {
          onResumeBgm?.();
        }
      } catch (err) {
        if (isLauncher) {
          onResumeBgm?.();
        }
        const norm = normalizeIpcError(err);
        toast.push({
          kind: "error",
          title: `无法打开 ${plugin.name}`,
          body: norm.message,
        });
      }
    },
    [onResumeBgm],
  );

  const handleRediscover = useCallback(async () => {
    try {
      const res = await api.mediaPluginRediscover("embyview", { silent: true });
      setPlugins((prev) => prev.map((p) => (p.id === res.data.id ? res.data : p)));
      if (res.data.available) {
        await api.mediaPluginAckExit({ silent: true }).catch(() => {});
        await launchPlugin(res.data);
      } else {
        toast.push({
          kind: "info",
          title: "仍未找到 EmbyView",
          body: "装好后再试，或在设置 → 媒体与插件里指定程序位置。",
        });
      }
    } catch (err) {
      toast.push({
        kind: "error",
        title: "重新查找失败",
        body: normalizeIpcError(err).message,
      });
    }
  }, [launchPlugin]);

  const handleWaitMore = useCallback(() => {
    void api.mediaPluginWaitMore({ silent: true }).catch(() => {});
  }, []);

  const handleCancelLaunch = useCallback(() => {
    sfx.back();
    void api
      .mediaPluginCancel({ silent: true })
      .then((next) => {
        if (next.phase === "idle") {
          onResumeBgm?.();
        }
      })
      .catch(() => {
        onResumeBgm?.();
      });
  }, [onResumeBgm]);

  const handleAckExit = useCallback(() => {
    void api
      .mediaPluginAckExit({ silent: true })
      .then((next) => {
        if (next.phase === "idle") {
          onResumeBgm?.();
        }
      })
      .catch(() => {
        onResumeBgm?.();
      });
  }, [onResumeBgm]);

  const handleRetryAfterCrash = useCallback(async () => {
    await api.mediaPluginAckExit({ silent: true }).catch(() => {});
    const embyview = mediaPlugins.find((p) => p.id === "embyview") ?? active;
    if (embyview) {
      await launchPlugin(embyview);
    }
  }, [mediaPlugins, active, launchPlugin]);

  const handleKbDone = useCallback(
    async (val: string) => {
      const target = kbEdit;
      setKbEdit(null);
      if (!target) return;
      const trimmed = val.trim();
      try {
        if (target.kind === "binaryPath") {
          const res = await api.pluginsUpdateConfig(target.plugin.id, {
            binaryPath: trimmed || null,
          });
          setPlugins((prev) => prev.map((p) => (p.id === target.plugin.id ? res.data : p)));
          toast.push({
            kind: "info",
            title: trimmed ? "已保存程序位置" : "已恢复自动查找",
            body: trimmed || res.data.resolvedBinaryPath || undefined,
          });
        } else {
          const res = await api.pluginsUpdateConfig(target.plugin.id, {
            serviceUrl: trimmed || null,
          });
          setPlugins((prev) => prev.map((p) => (p.id === target.plugin.id ? res.data : p)));
          toast.push({
            kind: "info",
            title: trimmed ? "已保存 Emby 网页地址" : "已清除网页地址",
            body: trimmed || undefined,
          });
        }
      } catch {
        // Error surfaced by bridge toast
      }
    },
    [kbEdit],
  );

  const pickTop = useCallback(
    (item: TopItem) => {
      sfx.confirm();
      setTopPulse((p) => p + 1);
      if (item === "games") {
        nav.go("home");
        return;
      }
      if (item === "media") {
        setZone("rail");
        return;
      }
      if (item === "network") {
        setNetSheetOpen(true);
        void api
          .networkGetStatus({ silent: true })
          .then((res) => setNetStatus(res.data))
          .catch(() => {});
      } else if (item === "search") {
        nav.go("library", { search: true });
      } else if (item === "downloads") {
        nav.go("downloads");
      } else if (item === "notifications") {
        nav.go("notifications");
      } else if (item === "controllers") {
        nav.quick();
      } else if (item === "settings") {
        nav.go("settings");
      } else if (item === "profile") {
        nav.go("settings", { cat: "accounts" });
      } else if (item === "power") {
        onPower?.();
      }
    },
    [nav, onPower],
  );

  const menuItems = useMemo(() => {
    if (!active) return [];
    if (active.capabilities.includes("media_web")) {
      return [
        {
          label: "网页地址",
          hint: active.serviceUrl ? "已配置" : "未设置",
          run: () => {
            setMenuOpen(false);
            setKbDraft(active.serviceUrl ?? "");
            setKbEdit({ kind: "serviceUrl", plugin: active });
          },
        },
        {
          label: "在设置中查看",
          run: () => {
            setMenuOpen(false);
            nav.go("settings", { cat: "plugins" });
          },
        },
      ];
    }
    return [
      {
        label: "EmbyView 设置",
        run: () => {
          setMenuOpen(false);
          nav.go("settings", { cat: "plugins" });
        },
      },
      {
        label: "程序位置",
        hint: active.binaryPath ? "自定义" : active.available ? "自动发现" : "未找到",
        run: () => {
          setMenuOpen(false);
          setKbDraft(active.binaryPath ?? active.resolvedBinaryPath ?? "");
          setKbEdit({ kind: "binaryPath", plugin: active });
        },
      },
    ];
  }, [active, nav]);

  const errorModalKind =
    launchState.phase === "not_found" ||
    launchState.phase === "unresponsive" ||
    launchState.phase === "crashed"
      ? launchState.phase
      : null;

  const overlayActive =
    showLaunchingOverlay ||
    Boolean(errorModalKind) ||
    menuOpen ||
    Boolean(kbEdit) ||
    netSheetOpen;

  // S2 Launching input handler (○ Cancel)
  useActions(
    (a: Action) => {
      if (a === "back") {
        handleCancelLaunch();
        return;
      }
      if (a === "quick" || a === "power") return false;
    },
    showLaunchingOverlay && !errorModalKind && !bootActive,
  );

  // Main S1 input handler
  useActions(
    (a: Action) => {
      if (a === "quick" || a === "power") return false;
      if (a === "options" && active) {
        sfx.open();
        setMenuOpen(true);
        return;
      }
      if (zone === "top") {
        if (a === "left") topIdx > 0 ? (sfx.move("left"), setTopIdx(topIdx - 1)) : sfx.edge();
        if (a === "right")
          topIdx < TOP_ITEMS.length - 1 ? (sfx.move("right"), setTopIdx(topIdx + 1)) : sfx.edge();
        if (a === "l1") {
          sfx.move("left");
          nav.go("home");
          return;
        }
        if (a === "r1") {
          sfx.edge();
          return;
        }
        if (a === "down" || a === "back") {
          sfx.move("down");
          setZone("rail");
        }
        if (a === "confirm") pickTop(TOP_ITEMS[topIdx]);
        return;
      }
      if (zone === "rail") {
        if (a === "l1") {
          sfx.move("left");
          nav.go("home");
          return;
        }
        if (a === "r1") {
          sfx.edge();
          return;
        }
        if (a === "left") {
          if (idx > 0) {
            sfx.move("left");
            setSel(idx - 1);
          } else {
            sfx.edge();
          }
          return;
        }
        if (a === "right") {
          if (idx < count - 1) {
            sfx.move("right");
            setSel(idx + 1);
          } else {
            sfx.edge();
          }
          return;
        }
        if (a === "up") {
          sfx.move("up");
          setTopIdx(1);
          setZone("top");
          return;
        }
        if (a === "down") {
          if (active) {
            sfx.move("down");
            setAct(0);
            setZone("actions");
          } else {
            sfx.edge();
          }
          return;
        }
        if (a === "confirm" && active) {
          void launchPlugin(active);
          return;
        }
        if (a === "back") {
          sfx.move("left");
          nav.go("home");
          return;
        }
        return;
      }
      if (zone === "actions") {
        if (a === "l1") {
          sfx.move("left");
          nav.go("home");
          return;
        }
        if (a === "r1") {
          sfx.edge();
          return;
        }
        if (a === "left") act > 0 ? (sfx.move("left"), setAct(act - 1)) : sfx.edge();
        if (a === "right") act < 1 ? (sfx.move("right"), setAct(act + 1)) : sfx.edge();
        if (a === "up" || a === "back") {
          a === "back" ? sfx.back() : sfx.move("up");
          setZone("rail");
          return;
        }
        if (a === "confirm" && active) {
          if (act === 0) void launchPlugin(active);
          else {
            sfx.open();
            setMenuOpen(true);
          }
        }
      }
    },
    !overlayActive && !bootActive,
  );

  const accentHex = active?.accentColor || "#d97757";
  const [r, g, b] = parseHexRgb(accentHex, [217, 119, 87]);
  const dr = Math.round(r * 0.55);
  const dg = Math.round(g * 0.47);
  const db = Math.round(b * 0.41);

  const launchingPlugin =
    mediaPlugins.find((p) => p.id === (launchState.pluginId ?? "embyview")) ??
    mediaPlugins[0] ??
    null;
  const launchAccent = launchingPlugin?.accentColor || "#d97757";
  const [lr, lg, lb] = parseHexRgb(launchAccent, [217, 119, 87]);

  return (
    <div className="absolute inset-0 overflow-hidden bg-[#0b0a0c]" data-media-screen>
      {/* Dual radial brand glow background */}
      <div
        className="pointer-events-none absolute inset-0 transition-[background] duration-500"
        style={{
          background: `radial-gradient(1100px 760px at 78% 26%, rgba(${r},${g},${b},0.50), rgba(${r},${g},${b},0) 62%), radial-gradient(900px 700px at 14% 96%, rgba(${dr},${dg},${db},0.55), rgba(${dr},${dg},${db},0) 64%), #0b0a0c`,
        }}
      />

      {/* Right-side 10% opacity watermark icon */}
      {active && (
        <div
          className="pointer-events-none absolute text-white"
          style={{ right: 90, top: 250, opacity: 0.1 }}
        >
          <ServiceGlyph icon={active.icon} size={760} />
        </div>
      )}

      {/* Left-bottom dark vignette shade */}
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          background:
            "linear-gradient(90deg, rgba(6,8,13,.72) 0, rgba(6,8,13,.2) 50%, rgba(6,8,13,0) 70%), linear-gradient(0deg, rgba(6,8,13,.8) 0, rgba(6,8,13,0) 45%)",
        }}
      />

      {/* TopBar with Games / Media tab switcher */}
      <TopBar
        focus={zone === "top" ? TOP_ITEMS[topIdx] : null}
        activeSection="media"
        visible={!showLaunchingOverlay}
        onPick={pickTop}
        confirmPulse={topPulse}
      />

      {/* Square Service Cards Rail aligned at top: 150px */}
      <div
        className="absolute flex items-start"
        style={{ left: TILE_LEFT, top: TILE_TOP, gap: TILE_GAP }}
        data-media-rail
      >
        {mediaPlugins.map((plugin, i) => {
          const selected = i === idx;
          const size = selected ? TILE_BIG : TILE_SMALL;
          const radius = selected ? 28 : 22;
          const bg = plugin.accentColor || "#d97757";
          return (
            <button
              key={plugin.id}
              data-media-card={plugin.id}
              data-selected={selected ? "true" : "false"}
              aria-label={plugin.name}
              onMouseEnter={() => {
                if (zone === "rail" && i !== idx) {
                  sfx.move(i > idx ? "right" : "left");
                  setSel(i);
                }
              }}
              onClick={() => {
                setZone("rail");
                if (selected) void launchPlugin(plugin);
                else {
                  sfx.move(i > idx ? "right" : "left");
                  setSel(i);
                }
              }}
              className="relative flex flex-none cursor-pointer items-center justify-center text-white"
              style={{
                width: size,
                height: size,
                borderRadius: radius,
                background: bg,
                boxShadow: "0 10px 30px rgba(0,0,0,.45)",
                transition:
                  "width var(--slide-ms) cubic-bezier(.25,.8,.25,1), height var(--slide-ms) cubic-bezier(.25,.8,.25,1), border-radius var(--slide-ms) ease",
                ["--r" as string]: `${radius}px`,
              }}
            >
              <ServiceGlyph icon={plugin.icon} size={selected ? 120 : 80} />
              {selected && zone === "rail" && !errorModalKind && !showLaunchingOverlay && (
                <span className="focus-ring" />
              )}
            </button>
          );
        })}
      </div>

      {/* Bottom-left Hero Info & Action Buttons */}
      {active ? (
        <div className="absolute left-[96px] bottom-[112px] z-10" data-media-hero>
          <div className="flex items-center gap-[30px]">
            <span
              className="inline-flex flex-none items-center justify-center text-white"
              style={{
                width: 132,
                height: 132,
                borderRadius: 34,
                background: accentHex,
              }}
            >
              <ServiceGlyph icon={active.icon} size={92} />
            </span>
            <h1
              className="m-0 font-semibold text-white"
              style={{ fontSize: 104, letterSpacing: "-0.01em", lineHeight: 1 }}
            >
              {active.name}
            </h1>
          </div>

          <div className="mt-6 flex items-center gap-4 text-[22px] text-white/75" data-media-meta>
            <span>{active.category || "影视"}</span>
            <span className="h-[5px] w-[5px] rounded-full bg-white/45" />
            <span>上次打开 {formatLastOpened(active.lastOpenedAt)}</span>
          </div>

          <div className="mt-8 flex items-center gap-4">
            <button
              data-media-open-btn
              onMouseEnter={() => {
                setZone("actions");
                setAct(0);
              }}
              onClick={() => void launchPlugin(active)}
              className={`ms-btn ms-btn-primary h-[68px] cursor-pointer px-11 text-[22px] ${
                !errorModalKind && !showLaunchingOverlay && ((zone === "actions" && act === 0) || zone === "rail")
                  ? "is-focus"
                  : ""
              }`}
            >
              <svg viewBox="0 0 24 24" width={22} height={22} aria-hidden="true">
                <path d="M8 5.5v13l10.5-6.5z" fill="currentColor" stroke="none" />
              </svg>
              <span>打开</span>
            </button>

            <button
              data-media-more-btn
              aria-label="更多选项"
              onMouseEnter={() => {
                setZone("actions");
                setAct(1);
              }}
              onClick={() => {
                sfx.open();
                setMenuOpen(true);
              }}
              className={`ms-btn h-[68px] w-[68px] cursor-pointer p-0 ${
                zone === "actions" && act === 1 && !errorModalKind && !showLaunchingOverlay
                  ? "is-focus"
                  : ""
              }`}
            >
              <svg viewBox="0 0 24 24" width={24} height={24} aria-hidden="true">
                <circle cx="5" cy="12" r="1.9" fill="currentColor" stroke="none" />
                <circle cx="12" cy="12" r="1.9" fill="currentColor" stroke="none" />
                <circle cx="19" cy="12" r="1.9" fill="currentColor" stroke="none" />
              </svg>
            </button>
          </div>
        </div>
      ) : (
        <div className="absolute left-[96px] top-[440px] max-w-[720px]">
          <div className="text-[44px] font-light text-white">暂无已启用的媒体服务</div>
          <p className="mt-3 text-[20px] text-white/65">
            前往「设置 → 媒体与插件」启用 EmbyView 或 Emby 网页插件。
          </p>
        </div>
      )}

      {/* S1 Bottom-right Hints (strictly <= 3 items) */}
      {!showLaunchingOverlay && !errorModalKind && !menuOpen && !kbEdit && !netSheetOpen && (
        <div
          className="ms-hint-bar pointer-events-none absolute bottom-[38px] right-[96px] z-20 flex items-center gap-7 text-[17px] text-white/85"
          data-media-hints
        >
          <span className="flex items-center gap-2.5 whitespace-nowrap">
            <Glyph kind="cross" size={28} />
            <span>打开</span>
          </span>
          <span className="flex items-center gap-2.5 whitespace-nowrap">
            <Glyph kind="options" size={28} />
            <span>更多</span>
          </span>
          <span className="flex items-center gap-2 whitespace-nowrap">
            <Glyph kind="l1" size={28} />
            <Glyph kind="r1" size={28} />
            <span className="ml-0.5">游戏 / 媒体</span>
          </span>
        </div>
      )}

      {/* ··· Options Menu */}
      <AnimatePresence>
        {menuOpen && active && (
          <>
            <div className="absolute inset-0 z-[71]" onClick={() => setMenuOpen(false)} />
            <Menu
              key={`media-menu-${active.id}`}
              title={active.name}
              style={{ left: 320, bottom: 204 }}
              width={360}
              onClose={() => setMenuOpen(false)}
              items={menuItems}
            />
          </>
        )}
      </AnimatePresence>

      {/* S2 Launching Transition Screen (300ms anti-flash) */}
      <AnimatePresence>
        {showLaunchingOverlay && !errorModalKind && (
          <motion.div
            key="media-s2-launching"
            data-media-launching
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.2 }}
            className="absolute inset-0 z-40 overflow-hidden"
            style={{
              background: `radial-gradient(900px 700px at 50% 46%, rgba(${lr},${lg},${lb},0.38), rgba(${lr},${lg},${lb},0) 64%), #08070a`,
            }}
          >
            <div
              className="absolute left-0 right-0 flex flex-col items-center"
              style={{ top: 330, gap: 44 }}
            >
              <span
                className="inline-flex flex-none items-center justify-center text-white"
                style={{
                  width: 220,
                  height: 220,
                  borderRadius: 56,
                  background: launchAccent,
                }}
              >
                <ServiceGlyph icon={launchingPlugin?.icon ?? "play"} size={150} />
              </span>
              <div
                className="text-white"
                style={{ fontSize: 40, fontWeight: 300, letterSpacing: "0.02em" }}
              >
                正在打开 {launchingPlugin?.name ?? "EmbyView"}
              </div>
              <div className="flex items-center" style={{ gap: 16 }} data-media-dots>
                {[0, 1, 2].map((d) => {
                  const bg =
                    d === dotIdx
                      ? "#ffffff"
                      : d === (dotIdx + 1) % 3
                        ? "rgba(255,255,255,0.5)"
                        : "rgba(255,255,255,0.25)";
                  return (
                    <i
                      key={d}
                      style={{
                        display: "block",
                        width: 14,
                        height: 14,
                        borderRadius: "50%",
                        background: bg,
                        transition: "background 180ms ease",
                      }}
                    />
                  );
                })}
              </div>
            </div>

            <div className="ms-hint-bar pointer-events-none absolute bottom-[38px] right-[96px] z-20 flex items-center gap-7 text-[17px] text-white/85">
              <span className="flex items-center gap-2.5 whitespace-nowrap">
                <Glyph kind="circle" size={28} />
                <span>取消</span>
              </span>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* S3 Error Dialogs (not_found / unresponsive / crashed) */}
      <AnimatePresence>
        {errorModalKind === "not_found" && (
          <Dialog
            key="media-s3-not-found"
            icon={<AlertTriangle size={36} className="text-white" strokeWidth={1.75} />}
            title="EmbyView 没能打开"
            body="这台电脑上没找到 EmbyView。装好后选「重新查找」，也可以在设置里指定位置。"
            onCancel={handleAckExit}
            buttons={[
              {
                label: "重新查找",
                tone: "primary",
                icon: <RefreshCw size={20} strokeWidth={2} />,
                run: () => void handleRediscover(),
              },
              {
                label: "返回",
                run: handleAckExit,
              },
            ]}
          />
        )}
        {errorModalKind === "unresponsive" && (
          <Dialog
            key="media-s3-unresponsive"
            icon={<AlertTriangle size={36} className="text-white" strokeWidth={1.75} />}
            title="EmbyView 没有响应"
            body="已经等了 15 秒还没打开。"
            onCancel={handleCancelLaunch}
            buttons={[
              {
                label: "再等等",
                tone: "primary",
                run: handleWaitMore,
              },
              {
                label: "关掉并返回",
                run: handleCancelLaunch,
              },
            ]}
          />
        )}
        {errorModalKind === "crashed" && (
          <Dialog
            key="media-s3-crashed"
            icon={<AlertTriangle size={36} className="text-white" strokeWidth={1.75} />}
            title="EmbyView 意外退出了"
            body="可以再打开一次；如果总是这样，请在设置里导出诊断。"
            onCancel={handleAckExit}
            buttons={[
              {
                label: "再打开一次",
                tone: "primary",
                run: () => void handleRetryAfterCrash(),
              },
              {
                label: "返回",
                run: handleAckExit,
              },
            ]}
          />
        )}
      </AnimatePresence>

      {/* Inline OSK for binaryPath / serviceUrl */}
      <AnimatePresence>
        {kbEdit && (
          <Keyboard
            title={
              kbEdit.kind === "binaryPath"
                ? `配置 ${kbEdit.plugin.name} 程序位置（留空自动查找）`
                : `配置 ${kbEdit.plugin.name} 网页地址`
            }
            value={kbDraft}
            onChange={setKbDraft}
            onDone={(val) => void handleKbDone(val)}
            onClose={() => setKbEdit(null)}
            placeholder={
              kbEdit.kind === "binaryPath"
                ? "例如 C:\\Users\\Sofa\\AppData\\Local\\Programs\\EmbyView\\EmbyView.exe"
                : "例如 http://192.168.1.10:8096"
            }
          />
        )}
      </AnimatePresence>

      {/* Network quick-switch sheet */}
      <AnimatePresence>
        {netSheetOpen && (
          <NetworkSheet
            key="media-network-sheet"
            status={netStatus}
            fallbackOnline={snapshot.online}
            onStatusChange={setNetStatus}
            onClose={() => setNetSheetOpen(false)}
            placement="center"
          />
        )}
      </AnimatePresence>
    </div>
  );
}
