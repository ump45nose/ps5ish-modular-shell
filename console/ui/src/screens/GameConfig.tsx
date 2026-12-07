import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence } from "motion/react";
import {
  AlertTriangle,
  Check,
  Gamepad2,
  Gauge,
  Info,
  Monitor,
  RefreshCw,
  Terminal,
} from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { Dialog } from "../components/Dialog";
import { Glyph, HintBar } from "../components/Glyph";
import { Keyboard } from "../components/Keyboard";
import { stepOption, type OptionSpec } from "../components/Options";
import { PlatformIcon } from "../components/PlatformIcon";
import { RunningChip, StatusCluster } from "../components/RunningChip";
import { SettingRow, type RowKind } from "../components/SettingRow";
import { SmartImg } from "../components/SmartImg";
import {
  api,
  normalizeIpcError,
  useAppSnapshot,
  type DisplayCapabilities,
  type DisplayModeSpec,
  type GameConfig,
  type GameDisplayConfig,
  type GamePerfLevel,
} from "../lib/bridge";
import { formatLaunchArgs, parseLaunchArgs } from "../lib/launchArgs";
import { useActions } from "../lib/input";
import { useScrollFocused } from "../lib/scroll";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import { SOURCE_NAME } from "./HomeInfo";
import type { Nav } from "../App";

const modeKey = (m: DisplayModeSpec) =>
  `${m.width}x${m.height}@${m.refreshNumerator}/${m.refreshDenominator}`;
const formatMode = (m: DisplayModeSpec) =>
  `${m.width} × ${m.height} · ${m.refreshDenominator > 0 ? Math.round(m.refreshNumerator / m.refreshDenominator) : 60} Hz`;

const PERF_OPTIONS: { v: GamePerfLevel; label: string }[] = [
  { v: "global", label: "跟随全局" },
  { v: "off", label: "关闭" },
  { v: "fps", label: "仅帧率" },
  { v: "standard", label: "标准" },
  { v: "detail", label: "详细" },
];

const SECS = [
  { id: "display", label: "显示", icon: Monitor },
  { id: "pad", label: "外壳手柄", icon: Gamepad2 },
  { id: "perf", label: "性能浮层", icon: Gauge },
  { id: "args", label: "启动参数", icon: Terminal },
] as const;

interface DraftState {
  autoApply: boolean;
  displayModeDirty: boolean;
  displayKey: string;
  modeVal: string; // "sys" or modeKey
  hdrVal: "sys" | "on" | "off";
  savedDisplay?: GameDisplayConfig;
  ctrlEnabled: boolean;
  swapConfirmBack: boolean;
  rumblePct: number;
  deadzonePct: number;
  argsText: string;
  perfLevel: GamePerfLevel;
}

interface ConfigRow {
  k: string;
  label: string;
  desc?: string;
  kind?: RowKind;
  spec?: OptionSpec;
  readonlyText?: string;
  valueText?: string;
  changed?: boolean;
}

function configToDraft(cfg: GameConfig, caps: DisplayCapabilities | null): DraftState {
  return {
    autoApply: cfg.autoApply,
    displayModeDirty: false,
    displayKey: cfg.display?.displayKey ?? caps?.displays[0]?.displayKey ?? "",
    modeVal: cfg.display?.mode ? modeKey(cfg.display.mode) : "sys",
    hdrVal: cfg.display?.hdr === true ? "on" : cfg.display?.hdr === false ? "off" : "sys",
    savedDisplay: cfg.display ? structuredClone(cfg.display) : undefined,
    ctrlEnabled: Boolean(cfg.controller),
    swapConfirmBack: cfg.controller?.swapConfirmBack ?? false,
    rumblePct: Math.round((cfg.controller?.rumbleStrength ?? 1) * 100),
    deadzonePct: Math.round((cfg.controller?.deadzone ?? 0.24) * 100),
    argsText: formatLaunchArgs(cfg.launchArguments ?? []),
    perfLevel: cfg.perfLevel ?? "global",
  };
}

function buildConfigPayload(
  draft: DraftState,
  uniqueModes: [string, DisplayModeSpec][],
  hdrWritable: boolean,
): GameConfig {
  let display: GameDisplayConfig | undefined;
  if (!draft.displayModeDirty) {
    // Preserve exact persisted display config untouched (survives disconnected monitor or query failure!)
    display = draft.savedDisplay;
  } else {
    const mode =
      draft.modeVal !== "sys" ? uniqueModes.find(([k]) => k === draft.modeVal)?.[1] : undefined;
    const hdr =
      hdrWritable && draft.hdrVal !== "sys"
        ? draft.hdrVal === "on"
        : !hdrWritable
          ? draft.savedDisplay?.hdr
          : undefined;
    if (draft.displayKey && (mode || hdr !== undefined)) {
      display = {
        displayKey: draft.displayKey,
        ...(mode ? { mode } : {}),
        ...(hdr !== undefined ? { hdr } : {}),
      };
    }
  }

  return {
    autoApply: draft.autoApply,
    ...(display ? { display } : {}),
    ...(draft.ctrlEnabled
      ? {
          controller: {
            swapConfirmBack: draft.swapConfirmBack,
            deadzone: Math.max(0, Math.min(1, Number((draft.deadzonePct / 100).toFixed(2)))),
            rumbleStrength: Math.max(0, Math.min(1, Number((draft.rumblePct / 100).toFixed(2)))),
          },
        }
      : {}),
    launchArguments: parseLaunchArgs(draft.argsText),
    perfLevel: draft.perfLevel,
  };
}

/**
 * Opus 5.5 Per-Game Config screen:
 * - Read failure enters safe recovery screen and blocks saving (never overwrites persisted config).
 * - Display query failure preserves saved display config and still allows editing unrelated fields.
 * - Launch arguments preserve string[] boundaries & quoted spaces with live token preview.
 * - Save bar surfaces unsaved / saving / failed (preserving edits!) / saved, plus unsaved leave dialog.
 * - Honestly reflects real display capabilities without faking a 15s display preview timer.
 */
export function GameConfig({ gameId, nav }: { gameId?: string; nav: Nav }) {
  const snapshot = useAppSnapshot();
  const gamesById = useMemo(() => new Map(snapshot.games.map((g) => [g.id, g])), [snapshot.games]);
  const game = useMemo(
    () => (gameId ? gamesById.get(gameId) : snapshot.games[0]) ?? null,
    [gameId, gamesById, snapshot.games],
  );

  const session = snapshot.session;
  const sessionActive =
    session.lifecycle === "launching" ||
    session.lifecycle === "launcher_transition" ||
    session.lifecycle === "running";
  const runningGame = sessionActive && session.gameId ? gamesById.get(session.gameId) ?? null : null;
  const bgRunningGame = runningGame && (!game || runningGame.id !== game.id) ? runningGame : null;

  const [loadState, setLoadState] = useState<"loading" | "ready" | "error">("loading");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [failFocus, setFailFocus] = useState(0); // 0=retry, 1=back

  const [caps, setCaps] = useState<DisplayCapabilities | null>(null);
  const [reasons, setReasons] = useState<Record<string, string>>({});
  const [initialDraft, setInitialDraft] = useState<DraftState | null>(null);
  const [draft, setDraft] = useState<DraftState | null>(null);

  const [sec, setSec] = useState(0);
  const [zone, setZone] = useState<"secs" | "rows" | "savebar">("rows");
  const [r, setR] = useState(0);
  const [barIdx, setBarIdx] = useState(1); // 0=discard, 1=save
  const [dir, setDir] = useState(1);
  const [kb, setKb] = useState(false);

  const [saveState, setSaveState] = useState<"clean" | "saving" | "failed" | "saved">("clean");
  const [saveError, setSaveError] = useState<string | null>(null);
  const [leaveDialog, setLeaveDialog] = useState(false);
  const rowsRef = useRef<HTMLDivElement>(null);

  const loadConfig = useCallback(async () => {
    if (!game?.id) return;
    setLoadState("loading");
    setLoadError(null);
    setSaveState("clean");
    setSaveError(null);

    const [cfgSettled, capSettled] = await Promise.allSettled([
      api.gameConfigGet(game.id, { silent: true }),
      api.displayListCapabilities({ silent: true }),
    ]);

    const capData = capSettled.status === "fulfilled" ? capSettled.value.data : null;
    setCaps(capData);

    if (cfgSettled.status === "rejected") {
      setLoadError(normalizeIpcError(cfgSettled.reason).message || "配置文件暂时无法读取");
      setInitialDraft(null);
      setDraft(null);
      setLoadState("error");
      setFailFocus(0);
      return;
    }

    const cfgData = cfgSettled.value.data;
    setReasons(cfgData.unavailableReasons ?? {});
    const d = configToDraft(cfgData.config, capData);
    setInitialDraft(d);
    setDraft(d);
    setLoadState("ready");
  }, [game?.id]);

  useEffect(() => {
    void loadConfig();
  }, [loadConfig]);

  const activeDisplay = useMemo(
    () =>
      (draft?.displayKey ? caps?.displays.find((d) => d.displayKey === draft.displayKey) : undefined) ??
      caps?.displays[0] ??
      null,
    [caps, draft?.displayKey],
  );

  const uniqueModes = useMemo(() => {
    const map = new Map<string, DisplayModeSpec>();
    for (const m of activeDisplay?.modes ?? []) {
      const k = modeKey(m);
      if (!map.has(k)) {
        map.set(k, {
          width: m.width,
          height: m.height,
          refreshNumerator: m.refreshNumerator,
          refreshDenominator: m.refreshDenominator,
        });
      }
    }
    // Keep saved semantic mode visible even if current monitor does not report it
    if (draft?.savedDisplay?.mode) {
      const k = modeKey(draft.savedDisplay.mode);
      if (!map.has(k)) map.set(k, draft.savedDisplay.mode);
    }
    return Array.from(map.entries());
  }, [activeDisplay, draft?.savedDisplay?.mode]);

  const hdrWritable = caps?.capabilities.hdrWritable ?? false;
  const hdrReason =
    caps?.capabilities.reasons.hdr_writable ??
    caps?.capabilities.reasons.hdr ??
    "由 Windows 控制，这里只显示状态";

  // Diff tracking per section & overall
  const diff = useMemo(() => {
    if (!draft || !initialDraft) {
      return { dirty: false, count: 0, bySec: [false, false, false, false] };
    }
    let count = 0;
    const displayChanged =
      draft.autoApply !== initialDraft.autoApply ||
      draft.displayKey !== initialDraft.displayKey ||
      draft.modeVal !== initialDraft.modeVal ||
      draft.hdrVal !== initialDraft.hdrVal;
    if (draft.autoApply !== initialDraft.autoApply) count++;
    if (draft.displayKey !== initialDraft.displayKey) count++;
    if (draft.modeVal !== initialDraft.modeVal) count++;
    if (draft.hdrVal !== initialDraft.hdrVal) count++;

    const padChanged =
      draft.ctrlEnabled !== initialDraft.ctrlEnabled ||
      draft.swapConfirmBack !== initialDraft.swapConfirmBack ||
      draft.rumblePct !== initialDraft.rumblePct ||
      draft.deadzonePct !== initialDraft.deadzonePct;
    if (draft.ctrlEnabled !== initialDraft.ctrlEnabled) count++;
    if (draft.swapConfirmBack !== initialDraft.swapConfirmBack) count++;
    if (draft.rumblePct !== initialDraft.rumblePct) count++;
    if (draft.deadzonePct !== initialDraft.deadzonePct) count++;

    const perfChanged = draft.perfLevel !== initialDraft.perfLevel;
    if (perfChanged) count++;

    const prevArgs = parseLaunchArgs(initialDraft.argsText);
    const nextArgs = parseLaunchArgs(draft.argsText);
    const argsChanged =
      prevArgs.length !== nextArgs.length || prevArgs.some((v, idx) => v !== nextArgs[idx]);
    if (argsChanged) count++;

    return {
      dirty: count > 0,
      count,
      bySec: [displayChanged, padChanged, perfChanged, argsChanged],
    };
  }, [draft, initialDraft]);

  const parsedTokens = useMemo(() => (draft ? parseLaunchArgs(draft.argsText) : []), [draft]);

  const rows = useMemo<ConfigRow[]>(() => {
    if (!draft || !initialDraft) return [];
    if (sec === 0) {
      const list: ConfigRow[] = [];
      if (caps && caps.displays.length > 1) {
        list.push({
          k: "displayKey",
          label: "目标显示器",
          desc: "跨重启稳定标识，拔插端口不漂移",
          kind: "edit",
          spec: { type: "choice", options: caps.displays.map((d) => ({ v: d.displayKey, label: d.name })) },
          changed: draft.displayKey !== initialDraft.displayKey,
        });
      }
      list.push({
        k: "mode",
        label: "显示模式",
        desc: activeDisplay
          ? "开始这款游戏时使用，退出游戏后恢复平时设置"
          : reasons.display ?? "未检测到显示器，已保留原设置",
        kind: activeDisplay ? "edit" : "dis",
        spec: {
          type: "choice",
          options: [
            { v: "sys", label: "跟随系统" },
            ...uniqueModes.map(([k, spec]) => ({ v: k, label: formatMode(spec) })),
          ],
        },
        changed: draft.modeVal !== initialDraft.modeVal,
      });
      list.push({
        k: "hdr",
        label: "HDR",
        desc: hdrWritable ? "开始这款游戏时切换，退出后自动恢复" : hdrReason,
        kind: hdrWritable ? "edit" : "ro",
        spec: {
          type: "segment",
          options: [
            { v: "sys", label: "跟随系统" },
            { v: "on", label: "开" },
            { v: "off", label: "关" },
          ],
        },
        readonlyText:
          draft.hdrVal === "on"
            ? "已保存：开（只读）"
            : draft.hdrVal === "off"
              ? "已保存：关（只读）"
              : caps?.capabilities.hdrSupported
                ? "跟随系统（只读）"
                : "不支持",
        changed: draft.hdrVal !== initialDraft.hdrVal,
      });
      list.push({
        k: "autoApply",
        label: "开始游戏时自动切换",
        desc: "退出游戏后恢复成平时的设置",
        kind: "edit",
        spec: { type: "toggle" },
        changed: draft.autoApply !== initialDraft.autoApply,
      });
      if (!hdrWritable) {
        list.push({
          k: "os_display",
          label: "Windows 显示设置",
          desc: "HDR、缩放和多显示器在这里更改",
          kind: "ext",
          valueText: "打开",
        });
      }
      return list;
    }

    if (sec === 1) {
      const padDis: RowKind = draft.ctrlEnabled ? "edit" : "dis";
      return [
        {
          k: "ctrlEnabled",
          label: "为这款游戏单独设置",
          desc: "关闭时跟随「设置 › 手柄」",
          kind: "edit",
          spec: { type: "toggle" },
          changed: draft.ctrlEnabled !== initialDraft.ctrlEnabled,
        },
        {
          k: "swapConfirmBack",
          label: "确认键",
          desc: draft.ctrlEnabled ? undefined : "先打开「为这款游戏单独设置」",
          kind: padDis,
          spec: {
            type: "segment",
            options: [
              { v: false, label: "✕ 确认" },
              { v: true, label: "○ 确认" },
            ],
          },
          changed: draft.swapConfirmBack !== initialDraft.swapConfirmBack,
        },
        {
          k: "rumblePct",
          label: "震动强度",
          desc: draft.ctrlEnabled ? undefined : "先打开「为这款游戏单独设置」",
          kind: padDis,
          spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" },
          changed: draft.rumblePct !== initialDraft.rumblePct,
        },
        {
          k: "deadzonePct",
          label: "摇杆死区",
          desc: draft.ctrlEnabled ? undefined : "先打开「为这款游戏单独设置」",
          kind: padDis,
          spec: { type: "slider", min: 0, max: 30, step: 2, unit: "%" },
          changed: draft.deadzonePct !== initialDraft.deadzonePct,
        },
      ];
    }

    if (sec === 2) {
      return [
        {
          k: "perfLevel",
          label: "游戏中显示",
          desc: "退出游戏后恢复全局性能叠加层档位",
          kind: "edit",
          spec: { type: "segment", options: PERF_OPTIONS },
          changed: draft.perfLevel !== initialDraft.perfLevel,
        },
      ];
    }

    // Section 3: Launch arguments
    if (game?.source === "local" || parsedTokens.length > 0) {
      return [
        {
          k: "args",
          label: "编辑启动参数",
          desc: "支持用英文双引号保留含空格的路径参数",
          kind: "edit",
          spec: { type: "action" },
          valueText: parsedTokens.length > 0 ? `${parsedTokens.length} 个参数` : "未设置",
          changed: diff.bySec[3],
        },
      ];
    }
    return [];
  }, [
    draft,
    initialDraft,
    sec,
    caps,
    activeDisplay,
    reasons.display,
    uniqueModes,
    hdrWritable,
    hdrReason,
    game?.source,
    parsedTokens.length,
    diff.bySec,
  ]);

  useEffect(() => {
    setR((prev) => Math.min(prev, Math.max(0, rows.length - 1)));
  }, [rows.length]);

  useScrollFocused(rowsRef, r, { active: zone === "rows" && !kb && !leaveDialog, margin: 20, resetKey: sec });

  const saveBusy = useRef(false);

  const updateDraft = (fn: (prev: DraftState) => DraftState) => {
    if (saveBusy.current) return;
    setDraft((prev) => (prev ? fn(prev) : prev));
    if (saveState === "saved" || saveState === "failed") {
      setSaveState("clean");
      setSaveError(null);
    }
  };

  const getRowVal = (k: string): unknown => {
    if (!draft) return undefined;
    if (k === "displayKey") return activeDisplay?.displayKey ?? draft.displayKey;
    if (k === "mode") return draft.modeVal;
    if (k === "hdr") return draft.hdrVal;
    if (k === "autoApply") return draft.autoApply;
    if (k === "ctrlEnabled") return draft.ctrlEnabled;
    if (k === "swapConfirmBack") return draft.swapConfirmBack;
    if (k === "rumblePct") return draft.rumblePct;
    if (k === "deadzonePct") return draft.deadzonePct;
    if (k === "perfLevel") return draft.perfLevel;
    return undefined;
  };

  const applyRow = (row: ConfigRow, d: number) => {
    if (!draft || saveBusy.current) return;
    if (row.kind === "ro" || row.kind === "dis") {
      sfx.edge();
      toast.push({ kind: "info", title: row.kind === "ro" ? "该项为只读" : "该项当前不可编辑", body: row.desc });
      return;
    }
    if (row.k === "os_display") {
      sfx.confirm();
      void api.systemOpenOsSettings("display").catch(() => {});
      return;
    }
    if (row.k === "args") {
      sfx.open();
      setKb(true);
      return;
    }
    if (!row.spec) return;
    setDir(d);
    const nv = stepOption(row.spec, getRowVal(row.k), d);
    if (nv === undefined) return;
    updateDraft((prev) => {
      if (row.k === "displayKey") {
        return { ...prev, displayModeDirty: true, displayKey: String(nv), modeVal: "sys" };
      }
      if (row.k === "mode") {
        return {
          ...prev,
          displayModeDirty: true,
          displayKey: activeDisplay?.displayKey ?? prev.displayKey,
          modeVal: String(nv),
        };
      }
      if (row.k === "hdr") {
        return {
          ...prev,
          displayModeDirty: true,
          displayKey: activeDisplay?.displayKey ?? prev.displayKey,
          hdrVal: nv as "sys" | "on" | "off",
        };
      }
      if (row.k === "autoApply") return { ...prev, autoApply: Boolean(nv) };
      if (row.k === "ctrlEnabled") return { ...prev, ctrlEnabled: Boolean(nv) };
      if (row.k === "swapConfirmBack") return { ...prev, ctrlEnabled: true, swapConfirmBack: Boolean(nv) };
      if (row.k === "rumblePct") return { ...prev, ctrlEnabled: true, rumblePct: Number(nv) };
      if (row.k === "deadzonePct") return { ...prev, ctrlEnabled: true, deadzonePct: Number(nv) };
      if (row.k === "perfLevel") return { ...prev, perfLevel: nv as GamePerfLevel };
      return prev;
    });
  };

  const doSave = useCallback(
    async (leaveAfter = false): Promise<boolean> => {
      if (!game || !draft || loadState !== "ready" || saveBusy.current) return false;
      saveBusy.current = true;
      setSaveState("saving");
      setSaveError(null);
      try {
        const payload = buildConfigPayload(draft, uniqueModes, hdrWritable);
        await api.gameConfigSave(game.id, payload, { silent: true });
        const synced = configToDraft(payload, caps);
        setInitialDraft(synced);
        setDraft(synced);
        setSaveState("saved");
        sfx.toggle(true);
        if (leaveAfter) {
          nav.back();
        }
        return true;
      } catch (err) {
        const msg = normalizeIpcError(err).message || "配置保存失败，更改已保留，请再试一次";
        setSaveState("failed");
        setSaveError(msg);
        sfx.edge();
        return false;
      } finally {
        saveBusy.current = false;
      }
    },
    [game, draft, loadState, saveState, uniqueModes, hdrWritable, caps, nav],
  );

  const discardChanges = useCallback(() => {
    if (!initialDraft || saveBusy.current) return;
    sfx.back();
    setDraft(structuredClone(initialDraft));
    setSaveState("clean");
    setSaveError(null);
    toast.push({ kind: "info", title: "已放弃未保存的更改" });
  }, [initialDraft]);

  const requestLeave = useCallback(() => {
    if (saveBusy.current) return;
    if (loadState === "ready" && (diff.dirty || saveState === "failed")) {
      sfx.open();
      setLeaveDialog(true);
      return;
    }
    sfx.back();
    nav.back();
  }, [loadState, diff.dirty, saveState, nav]);

  useActions(
    (a) => {
      if (a === "quick" || a === "power") return false;
      if (loadState === "error") {
        if (a === "left") failFocus > 0 ? (sfx.move("left"), setFailFocus(0)) : sfx.edge();
        if (a === "right") failFocus < 1 ? (sfx.move("right"), setFailFocus(1)) : sfx.edge();
        if (a === "confirm") {
          if (failFocus === 0) (sfx.confirm(), void loadConfig());
          else (sfx.back(), nav.back());
        }
        if (a === "back") (sfx.back(), nav.back());
        return;
      }
      if (loadState !== "ready") {
        if (a === "back") (sfx.back(), nav.back());
        return;
      }

      if (a === "triangle" && (diff.dirty || saveState === "failed")) {
        void doSave(false);
        return;
      }
      if (a === "square" && (diff.dirty || saveState === "failed") && saveState !== "saving") {
        discardChanges();
        return;
      }

      if (zone === "secs") {
        if (a === "up") sec > 0 ? (sfx.move("up"), setSec(sec - 1)) : sfx.edge();
        if (a === "down") sec < SECS.length - 1 ? (sfx.move("down"), setSec(sec + 1)) : sfx.edge();
        if (a === "right" || a === "confirm") {
          if (rows.length > 0) (sfx.open(), setZone("rows"), setR(0));
          else if (diff.dirty || saveState === "failed") (sfx.move("down"), setZone("savebar"), setBarIdx(1));
          else sfx.edge();
        }
        if (a === "back") requestLeave();
        return;
      }

      if (zone === "savebar") {
        const hasTwo = diff.dirty || saveState === "failed" || saveState === "saving";
        if (a === "up") {
          if (rows.length > 0) (sfx.move("up"), setZone("rows"));
          else (sfx.move("up"), setZone("secs"));
          return;
        }
        if (hasTwo) {
          if (a === "left") barIdx > 0 ? (sfx.move("left"), setBarIdx(0)) : sfx.edge();
          if (a === "right") barIdx < 1 ? (sfx.move("right"), setBarIdx(1)) : sfx.edge();
          if (a === "confirm" && saveState !== "saving") {
            if (barIdx === 0) discardChanges();
            else void doSave(false);
          }
        } else if (a === "confirm") {
          requestLeave();
        }
        if (a === "back") requestLeave();
        return;
      }

      // zone === "rows"
      const row = rows[r];
      if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
      if (a === "down") {
        if (r < rows.length - 1) (sfx.move("down"), setR(r + 1));
        else (sfx.move("down"), setZone("savebar"), setBarIdx(1));
      }
      if (
        a === "left" &&
        (!row || row.spec?.type === "toggle" || row.spec?.type === "action" || row.kind === "ro" || row.kind === "ext" || row.kind === "dis")
      ) {
        sfx.back();
        setZone("secs");
        return;
      }
      if ((a === "left" || a === "right" || a === "confirm") && row) {
        applyRow(row, a === "left" ? -1 : 1);
      }
      if (a === "back") (sfx.back(), setZone("secs"));
    },
    !kb && !leaveDialog,
  );

  if (!game) {
    return (
      <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 bg-[#06080d]">
        <div className="text-[24px] text-[color:var(--dim)]">未找到对应游戏</div>
        <button onClick={() => nav.back()} className="ms-btn ms-btn-primary is-focus h-[60px] px-8 text-[20px]">
          返回
        </button>
      </div>
    );
  }

  const busy = saveState === "saving";
  const showDirtyActions = diff.dirty || saveState === "failed" || busy;

  return (
    <div className="absolute inset-0 overflow-hidden bg-[#06080d]">
      <Backdrop images={[game.media.hero, game.media.cover]} blur={46} dim={0.56} vignette="none" kenBurns={false} />
      <div
        className="pointer-events-none absolute inset-0"
        style={{ background: "linear-gradient(180deg, rgba(6,8,13,.28), rgba(6,8,13,.72))" }}
      />

      {/* Header bound explicitly to viewed game A */}
      <div className="absolute left-[120px] top-[42px] z-20 flex items-center gap-6">
        <SmartImg
          srcs={[game.media.cover, game.media.hero]}
          alt={game.title}
          className="h-[92px] w-[62px] flex-none rounded-[10px] object-cover shadow-xl"
          fallback={<div className="h-[92px] w-[62px] rounded-[10px] bg-white/10" />}
        />
        <div className="min-w-0">
          <div className="text-[19px] tracking-wide text-[color:var(--faint)]">游戏配置</div>
          <h1 className="m-0 max-w-[920px] truncate text-[40px] font-normal leading-tight text-white">
            {game.title}
          </h1>
        </div>
      </div>

      {/* Top right: RunningChip B (if different game running) + Status */}
      <div className="absolute right-[104px] top-[48px] z-20 flex h-[68px] items-center gap-4">
        {bgRunningGame && <RunningChip game={bgRunningGame} />}
        <StatusCluster />
      </div>

      {/* Left Navigation */}
      <nav className="absolute left-[104px] top-[192px] z-10 flex w-[450px] flex-col gap-1.5">
        {SECS.map((item, k) => {
          const Icon = item.icon;
          const isSel = loadState === "ready" && k === sec;
          const isFx = loadState === "ready" && zone === "secs" && k === sec;
          const disabledNav = loadState !== "ready";
          return (
            <button
              key={item.id}
              disabled={disabledNav}
              onMouseEnter={() => !disabledNav && (setSec(k), setZone("secs"))}
              onClick={() => !disabledNav && (setSec(k), setZone("rows"), setR(0))}
              className="flex h-[74px] items-center gap-5 rounded-[20px] px-6 text-left text-[25px] transition-colors"
              style={{
                opacity: disabledNav ? 0.35 : 1,
                background: isFx ? "#ffffff" : isSel ? "rgba(255,255,255,0.11)" : "transparent",
                color: isFx ? "#0a0c11" : isSel ? "#ffffff" : "rgba(255,255,255,0.78)",
                boxShadow: isFx ? "var(--ring-focus)" : undefined,
              }}
            >
              <Icon size={26} className="flex-none opacity-85" />
              <span className="flex-1">{item.label}</span>
              {loadState === "ready" && diff.bySec[k] && (
                <span
                  className="text-[18px]"
                  style={{ color: isFx ? "rgba(10,12,17,0.58)" : "var(--faint)" }}
                >
                  已修改
                </span>
              )}
            </button>
          );
        })}
      </nav>

      {/* Main Content */}
      {loadState === "loading" ? (
        <div className="absolute left-[620px] top-[340px] flex items-center gap-4 text-[22px] text-[color:var(--dim)]">
          <span className="h-6 w-6 animate-spin rounded-full border-2 border-white/25 border-t-white" />
          <span>正在读取《{game.title}》的配置…</span>
        </div>
      ) : loadState === "error" ? (
        /* Safe Read-Failure Screen: blocks editing & saving to protect original persisted config */
        <div className="absolute left-[620px] top-[300px] w-[1040px]">
          <div className="mb-8 flex h-[84px] w-[84px] items-center justify-center rounded-full bg-white/10 text-amber-200">
            <AlertTriangle size={40} />
          </div>
          <h2 className="m-0 text-[40px] font-normal text-white">没能读取这款游戏的配置</h2>
          <p className="mt-4 max-w-[860px] text-[23px] leading-relaxed text-[color:var(--dim)]">
            {loadError ? `${loadError}。` : ""}
            为了不覆盖你原来的设置，这里先不显示任何选项，也不会保存。
          </p>
          <div className="mt-10 flex items-center gap-4">
            <button
              onMouseEnter={() => setFailFocus(0)}
              onClick={() => (sfx.confirm(), void loadConfig())}
              className={`ms-btn ms-btn-primary h-[74px] px-10 text-[24px] ${
                failFocus === 0 ? "is-focus" : ""
              }`}
            >
              <RefreshCw size={24} />
              <span>重试</span>
            </button>
            <button
              onMouseEnter={() => setFailFocus(1)}
              onClick={() => (sfx.back(), nav.back())}
              className={`ms-btn h-[74px] px-10 text-[24px] ${failFocus === 1 ? "is-focus" : ""}`}
            >
              <span>返回</span>
            </button>
          </div>
        </div>
      ) : (
        <>
          <div
            ref={rowsRef}
            className="scrollbar-none absolute bottom-[144px] left-[610px] right-[104px] top-[192px] overflow-y-auto px-2 pb-6"
          >
            {sec === 0 && (
              <>
                <div className="mb-5 px-6 text-[19px] text-[color:var(--faint)]">
                  {activeDisplay ? activeDisplay.name : "当前未检测到可用显示设备"}
                </div>
                {reasons.display && (
                  <div className="mb-5 flex items-start gap-3 rounded-[18px] border border-amber-300/30 bg-amber-500/12 px-6 py-4 text-[18px] text-amber-100">
                    <AlertTriangle size={21} className="mt-0.5 flex-none text-amber-300" />
                    <span>{reasons.display}（修改其他项不会覆盖已保存的显示配置）</span>
                  </div>
                )}
              </>
            )}

            <div className="flex flex-col gap-1.5">
              {rows.map((row, k) => (
                <SettingRow
                  key={row.k}
                  label={row.label}
                  desc={row.desc}
                  kind={row.kind}
                  spec={row.spec}
                  value={getRowVal(row.k)}
                  dir={dir}
                  readonlyText={row.readonlyText}
                  valueText={row.valueText}
                  changed={row.changed}
                  focused={zone === "rows" && r === k}
                  onMouseEnter={() => (setZone("rows"), setR(k))}
                  onClick={() => (setZone("rows"), setR(k), applyRow(row, 1))}
                />
              ))}
            </div>

            {sec === 0 && (
              <div className="mt-6 flex items-start gap-3 px-6 text-[19px] leading-relaxed text-[color:var(--faint)]">
                <Info size={21} className="mt-1 flex-none" />
                <span>
                  保存后的显示设置将在启动此游戏时生效，并在游戏退出后由系统恢复事务自动还原。
                </span>
              </div>
            )}

            {sec === 1 && (
              <div className="mt-6 flex items-start gap-3 px-6 text-[19px] leading-relaxed text-[color:var(--faint)]">
                <Info size={21} className="mt-1 flex-none" />
                <span>只改变本外壳里的菜单操作，不会改动游戏内的按键。</span>
              </div>
            )}

            {sec === 2 && (
              <div className="mt-6 flex items-center gap-6 px-6 text-[19px] text-[color:var(--faint)]">
                <span>样式参考</span>
                <div className="rounded-[10px] bg-black/55 px-4 py-2.5 font-mono text-[18px] font-semibold text-white">
                  <span className="text-[#9fe8a8]">120</span> FPS
                </div>
                <div className="rounded-[10px] bg-black/55 px-4 py-2.5 font-mono text-[18px] font-semibold text-white">
                  <span className="text-[#9fe8a8]">118</span> FPS · GPU 72% · 61°C
                </div>
              </div>
            )}

            {sec === 3 && (
              game.source === "local" || parsedTokens.length > 0 ? (
                <div className="mt-5 px-6">
                  <div className="text-[19px] text-[color:var(--faint)]">参数内容与分词边界预览</div>
                  <div
                    onClick={() => { if (!saveBusy.current) { sfx.open(); setKb(true); } }}
                    className="mt-3 cursor-pointer rounded-[20px] border border-white/15 bg-white/[.06] px-7 py-6 font-mono text-[22px] leading-relaxed text-white"
                  >
                    {draft?.argsText.trim() ? (
                      draft.argsText
                    ) : (
                      <span className="font-sans text-[color:var(--faint)]">
                        未设置参数 · 按 ✕ 打开键盘输入（如 --mods-path &quot;E:\Games\My Mods&quot;）
                      </span>
                    )}
                  </div>
                  {parsedTokens.length > 0 && (
                    <div className="mt-4 flex flex-wrap gap-2.5">
                      {parsedTokens.map((tok, idx) => (
                        <span
                          key={`${tok}-${idx}`}
                          className="rounded-[12px] bg-white/10 px-4 py-2 font-mono text-[19px] text-white/92"
                        >
                          {tok.split(" ").map((part, pIdx, arr) => (
                            <span key={pIdx}>
                              {part}
                              {pIdx < arr.length - 1 && (
                                <span
                                  title="保留的参数内空格"
                                  className="mx-0.5 inline-block w-[0.6em] border-b-2 border-white/55 align-baseline"
                                >
                                  &nbsp;
                                </span>
                              )}
                            </span>
                          ))}
                        </span>
                      ))}
                    </div>
                  )}
                  <div className="mt-5 flex items-start gap-3 text-[19px] leading-relaxed text-[color:var(--faint)]">
                    <Info size={21} className="mt-1 flex-none" />
                    <span>
                      {parsedTokens.length > 0
                        ? `引号里的空格会原样保留，以上会作为 ${parsedTokens.length} 个独立参数交给游戏。`
                        : "使用英文双引号包裹含空格的路径，将保留为单个启动参数。"}
                    </span>
                  </div>
                </div>
              ) : (
                <div className="mt-2 flex items-start gap-5 rounded-[22px] bg-white/[.06] px-8 py-7">
                  <PlatformIcon source={game.source} size={38} className="mt-0.5 text-white/90" />
                  <div>
                    <div className="text-[25px] font-medium text-white">
                      {SOURCE_NAME[game.source]} 游戏的启动参数在 {SOURCE_NAME[game.source]} 里设置
                    </div>
                    <p className="mt-2 text-[20px] leading-relaxed text-[color:var(--dim)]">
                      请在 {SOURCE_NAME[game.source]} 客户端中打开这款游戏的属性填写启动选项。此处的启动参数仅对本地添加的游戏生效。
                    </p>
                  </div>
                </div>
              )
            )}
          </div>

          {/* Bottom Save Bar: clean / dirty / saving / failed / saved */}
          <div
            className="absolute inset-x-0 bottom-0 z-20 flex h-[126px] items-center gap-4 px-[104px] pl-[120px]"
            style={{ background: "linear-gradient(transparent, rgba(6,8,13,.82) 38%)" }}
          >
            <div className="flex min-w-0 flex-1 items-center gap-3.5 text-[21px] text-[color:var(--dim)]">
              {saveState === "saving" ? (
                <>
                  <span className="h-5 w-5 animate-spin rounded-full border-2 border-white/30 border-t-white" />
                  <span>正在保存…</span>
                </>
              ) : saveState === "failed" ? (
                <>
                  <span className="flex h-[44px] w-[44px] flex-none items-center justify-center rounded-full bg-rose-500/20 text-[color:var(--danger-soft)]">
                    <AlertTriangle size={22} />
                  </span>
                  <div className="min-w-0 leading-snug">
                    <div className="font-semibold text-[color:var(--danger-soft)]">没保存上</div>
                    <div className="truncate text-[19px] text-white/82">
                      {saveError || "配置文件暂时无法写入"} · 更改还在，可以再试一次
                    </div>
                  </div>
                </>
              ) : diff.dirty ? (
                <>
                  <span className="h-2.5 w-2.5 flex-none rounded-full bg-white" />
                  <span>{diff.count} 项更改还没保存</span>
                </>
              ) : saveState === "saved" ? (
                <>
                  <Check size={22} className="text-emerald-300" />
                  <span>已保存，下次开始游戏时生效</span>
                </>
              ) : (
                <span>全部更改已与已保存配置同步</span>
              )}
            </div>

            {showDirtyActions ? (
              <>
                <button
                  disabled={busy}
                  onMouseEnter={() => (setZone("savebar"), setBarIdx(0))}
                  onClick={discardChanges}
                  className={`ms-btn h-[68px] px-7 text-[21px] ${
                    zone === "savebar" && barIdx === 0 ? "is-focus" : ""
                  } ${busy ? "is-disabled" : ""}`}
                >
                  <Glyph kind="square" size={24} />
                  <span>放弃更改</span>
                </button>
                <button
                  disabled={busy}
                  onMouseEnter={() => (setZone("savebar"), setBarIdx(1))}
                  onClick={() => void doSave(false)}
                  className={`ms-btn ms-btn-primary h-[68px] min-w-[230px] px-8 text-[22px] ${
                    zone === "savebar" && barIdx === 1 ? "is-focus" : ""
                  } ${busy ? "is-disabled" : ""}`}
                >
                  {busy ? (
                    <>
                      <span className="h-5 w-5 animate-spin rounded-full border-2 border-current border-r-transparent" />
                      <span>保存中</span>
                    </>
                  ) : (
                    <>
                      <Glyph kind="triangle" size={24} inverted />
                      <span>{saveState === "failed" ? "再试一次" : "保存"}</span>
                    </>
                  )}
                </button>
              </>
            ) : (
              <button
                onMouseEnter={() => setZone("savebar")}
                onClick={requestLeave}
                className={`ms-btn h-[68px] px-8 text-[21px] ${zone === "savebar" ? "is-focus" : ""}`}
              >
                <Glyph kind="circle" size={24} />
                <span>返回</span>
              </button>
            )}
          </div>
        </>
      )}

      {loadState === "error" && (
        <HintBar
          items={[
            { g: "cross", label: "选择" },
            { g: "circle", label: "返回" },
          ]}
        />
      )}

      {/* Unsaved Changes Leave Confirmation */}
      <AnimatePresence>
        {leaveDialog && (
          <Dialog
            key="gc-unsaved-leave"
            title="还有未保存的更改"
            body={
              saveState === "failed"
                ? "上次保存未成功，你的编辑内容仍保留在当前页面。要再次尝试保存，还是放弃更改并离开？"
                : `《${game.title}》有 ${diff.count} 项配置更改尚未保存。`
            }
            initial={0}
            onCancel={() => setLeaveDialog(false)}
            buttons={[
              {
                label: "保存并离开",
                tone: "primary",
                run: () => {
                  setLeaveDialog(false);
                  void doSave(true);
                },
              },
              {
                label: "放弃更改并离开",
                tone: "danger",
                run: () => {
                  setLeaveDialog(false);
                  nav.back();
                },
              },
              {
                label: "继续编辑",
                run: () => setLeaveDialog(false),
              },
            ]}
          />
        )}
      </AnimatePresence>

      {/* Launch Arguments Keyboard */}
      <AnimatePresence>
        {kb && draft && (
          <Keyboard
            title={`启动参数 · ${game.title}`}
            value={draft.argsText}
            onChange={(v) => updateDraft((prev) => ({ ...prev, argsText: v }))}
            placeholder='--mods-path "E:\Games\Mods" --no-terminal'
            onDone={(v) => {
              updateDraft((prev) => ({ ...prev, argsText: v }));
              setKb(false);
            }}
            onClose={() => setKb(false)}
          />
        )}
      </AnimatePresence>
    </div>
  );
}
