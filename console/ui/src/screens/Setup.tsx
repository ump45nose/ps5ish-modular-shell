import { useCallback, useEffect, useMemo, useState } from "react";
import { Check, RefreshCw, Volume2, Wifi, WifiOff } from "lucide-react";
import { Backdrop } from "../components/Backdrop";
import { Glyph, HintBar } from "../components/Glyph";
import { stepOption, type OptionSpec } from "../components/Options";
import { PlatformIcon } from "../components/PlatformIcon";
import { StatusCluster } from "../components/RunningChip";
import { SettingRow, type RowKind } from "../components/SettingRow";
import { SmartImg } from "../components/SmartImg";
import {
  api,
  formatBattery,
  normalizeIpcError,
  onInvalidatedDomain,
  TRANSPORT_LABEL,
  useAppSnapshot,
  type AccountView,
  type AudioDevicesView,
  type ControllerDevice,
  type DisplayCapabilities,
  type LibraryRefreshResult,
} from "../lib/bridge";
import { useActions } from "../lib/input";
import { PRESETS, useSettings } from "../lib/settings";
import { sfx } from "../lib/sound";
import { toast } from "../lib/toast";
import type { Nav } from "../App";

export interface SetupProps {
  nav: Nav;
  bootActive?: boolean;
}

const STEPS = [
  { id: "pad", name: "手柄" },
  { id: "display", name: "电视画面" },
  { id: "audio_net", name: "声音与网络" },
  { id: "games", name: "游戏" },
] as const;

type StepId = (typeof STEPS)[number]["id"];

interface WizardRow {
  id: string;
  label: string;
  desc?: string;
  kind?: RowKind;
  spec?: OptionSpec;
  value?: unknown;
  readonlyText?: string;
  valueText?: string;
  onChange?: (v: unknown) => void;
  onActivate?: () => void;
}

function fmtHz(num: number, den: number): number {
  return den ? Math.round(num / den) : num;
}

/**
 * Opus 5.5 4-step first-run TV setup wizard backed by real IPC commands:
 * 1. 手柄与欢迎 (language, 1P-4P rumble test, gamepad art)
 * 2. 电视画面 (corner safe-area markers, display mode/HDR, TV preview)
 * 3. 声音与网络 (audio output, volume, OS Wi-Fi/Network settings)
 * 4. 游戏与主题 (Steam login, platform scan, theme preset, fanned covers)
 */
export function Setup({ nav, bootActive = false }: SetupProps) {
  const snapshot = useAppSnapshot();
  const { s, set } = useSettings();
  const [step, setStep] = useState(0);
  const [r, setR] = useState(0); // 0..rows.length-1 = rows, rows.length = primary CTA, rows.length+1 = secondary CTA
  const [dir, setDir] = useState(1);

  const [displayCaps, setDisplayCaps] = useState<DisplayCapabilities | null>(null);
  const [selectedDisplayId, setSelectedDisplayId] = useState("");
  const [audioView, setAudioView] = useState<AudioDevicesView | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanResult, setScanResult] = useState<LibraryRefreshResult | null>(null);
  const [accounts, setAccounts] = useState<AccountView[]>([]);
  const [finishing, setFinishing] = useState(false);

  const id: StepId = STEPS[step].id;
  const connectedPads = useMemo(
    () => snapshot.controllers.filter((c) => c.connected).sort((a, b) => a.playerSlot - b.playerSlot),
    [snapshot.controllers],
  );
  const primaryPad = connectedPads[0] ?? null;

  const loadDisplay = useCallback(async () => {
    const res = await api.displayListCapabilities({ silent: true }).catch(() => null);
    if (res) {
      setDisplayCaps(res.data);
      setSelectedDisplayId((prev) => prev || res.data.current[0]?.displayId || res.data.displays[0]?.id || "");
    }
  }, []);

  const loadAudio = useCallback(async () => {
    const res = await api.audioListDevices({ silent: true }).catch(() => null);
    if (res) setAudioView(res.data);
  }, []);

  const loadAccounts = useCallback(async () => {
    const res = await api.accountsList({ silent: true }).catch(() => null);
    if (res) setAccounts(res.data);
  }, []);

  const runScan = useCallback(async () => {
    setScanning(true);
    try {
      const res = await api.libraryRefresh();
      setScanResult(res.data);
      sfx.toggle(true);
    } catch {
      // bridge toast
    } finally {
      setScanning(false);
    }
  }, []);

  useEffect(() => {
    if (id === "display") void loadDisplay();
    if (id === "audio_net") void loadAudio();
    if (id === "games") {
      void loadAccounts();
      if (!scanResult && !scanning) void runScan();
    }
  }, [id, loadDisplay, loadAudio, loadAccounts, runScan, scanResult, scanning]);

  useEffect(() => {
    const u1 = onInvalidatedDomain("display", () => id === "display" && void loadDisplay());
    const u2 = onInvalidatedDomain("audio", () => id === "audio_net" && void loadAudio());
    const u3 = onInvalidatedDomain("accounts", () => id === "games" && void loadAccounts());
    return () => {
      u1();
      u2();
      u3();
    };
  }, [id, loadDisplay, loadAudio, loadAccounts]);

  const activeDisplay = useMemo(
    () => displayCaps?.displays.find((d) => d.id === selectedDisplayId) ?? displayCaps?.displays[0] ?? null,
    [displayCaps, selectedDisplayId],
  );
  const activeDisplayState = useMemo(
    () => displayCaps?.current.find((c) => c.displayId === activeDisplay?.id) ?? displayCaps?.current[0] ?? null,
    [displayCaps, activeDisplay],
  );

  const testRumble = useCallback(
    (pad?: ControllerDevice) => {
      const target = pad ?? primaryPad;
      if (!target) {
        sfx.edge();
        toast.push({ kind: "info", title: "未检测到手柄", body: "现在可以用键盘和鼠标操作" });
        return;
      }
      sfx.confirm();
      void api.gamepadTestRumble(target.deviceId, 0.7).then(() => {
        toast.push({ kind: "info", title: `${target.playerSlot}P 震动测试`, body: target.name });
      });
    },
    [primaryPad],
  );

  const rows = useMemo<WizardRow[]>(() => {
    if (id === "pad") {
      return [
        {
          id: "language",
          label: "系统语言",
          kind: "edit",
          spec: {
            type: "segment",
            options: [
              { v: "zh-CN", label: "简体中文" },
              { v: "en-US", label: "English" },
            ],
          },
          value: s.language,
          onChange: (v) => void set("language", String(v)),
        },
        ...(primaryPad
          ? [
              {
                id: "rumble",
                label: `测试震动 · ${primaryPad.playerSlot}P ${primaryPad.name}`,
                desc: `${TRANSPORT_LABEL[primaryPad.transport]} · ${formatBattery(primaryPad.battery).text}`,
                kind: "nav" as const,
                spec: { type: "action" as const },
                valueText: "测试",
                onActivate: () => testRumble(primaryPad),
              },
            ]
          : []),
      ];
    }

    if (id === "display") {
      const list: WizardRow[] = [
        {
          id: "safeArea",
          label: "显示区域",
          desc: "让屏幕四个角的白色标记刚好贴合电视边缘",
          kind: "edit",
          spec: { type: "slider", min: 90, max: 100, step: 1, unit: "%" },
          value: s.safeArea,
          onChange: (v) => void set("safeArea", Number(v)),
        },
      ];
      if (activeDisplay && activeDisplay.modes.length > 0) {
        list.push({
          id: "mode",
          label: "分辨率与刷新率",
          kind: "edit",
          spec: {
            type: "choice",
            options: activeDisplay.modes.map((m) => ({
              v: m.id,
              label: `${m.width} × ${m.height} · ${fmtHz(m.refreshNumerator, m.refreshDenominator)} Hz`,
            })),
          },
          value: activeDisplayState?.modeId ?? activeDisplay.modes[0].id,
          onChange: (v) => {
            void api
              .displayApply({ displayId: activeDisplay.id, modeId: String(v) })
              .then((res) => {
                setDisplayCaps((prev) =>
                  prev
                    ? {
                        ...prev,
                        current: prev.current.map((c) => (c.displayId === res.data.current.displayId ? res.data.current : c)),
                      }
                    : prev,
                );
              })
              .catch(() => {
                // bridge.ts already displays the error toast
              });
          },
        });
      }
      return list;
    }

    if (id === "audio_net") {
      const availableDevices = audioView?.devices.filter((d) => d.available) ?? [];
      const list: WizardRow[] = [];
      if (availableDevices.length > 0) {
        list.push({
          id: "audioOut",
          label: "声音输出",
          kind: audioView?.outputSwitchable ? "edit" : "ro",
          spec: {
            type: "choice",
            options: availableDevices.map((d) => ({ v: d.deviceId, label: d.name })),
          },
          value:
            audioView?.outputDeviceId ??
            availableDevices.find((d) => d.isDefault)?.deviceId ??
            availableDevices[0].deviceId,
          readonlyText:
            availableDevices.find((d) => d.deviceId === audioView?.outputDeviceId)?.name ??
            availableDevices[0].name,
          onChange: (v) => {
            const devId = String(v);
            void api
              .audioSetOutput(devId)
              .then(() => {
                setAudioView((prev) => (prev ? { ...prev, outputDeviceId: devId } : prev));
              })
              .catch(() => {
                // bridge.ts already displays the error toast
              });
          },
        });
      }
      list.push(
        {
          id: "volume",
          label: "音量",
          kind: "edit",
          spec: { type: "slider", min: 0, max: 100, step: 10, unit: "%" },
          value: s.volume,
          onChange: (v) => {
            const nextVol = Number(v);
            void set("volume", nextVol);
            void api.audioSetVolume(nextVol / 100, s.monoAudio, { silent: true }).catch(() => {});
          },
        },
        {
          id: "os_wifi",
          label: "Windows 网络与 Wi-Fi 设置",
          desc: snapshot.online ? "当前网络已连接" : "当前处于离线状态",
          kind: "ext",
          valueText: "打开",
          onActivate: () => void api.systemOpenOsSettings("wifi").catch(() => {}),
        },
      );
      return list;
    }

    // games step
    const steamAcc = accounts.find((a) => a.provider === "steam");
    const steamConnected = steamAcc?.status === "connected";
    return [
      {
        id: "steamLogin",
        label: steamConnected ? `Steam 已登录 · ${steamAcc?.displayName ?? "已连接"}` : "登录 Steam 账号（支持扫码）",
        desc: "自动同步已购游戏与完整奖杯，也可直接跳过",
        kind: "nav",
        spec: { type: "action" },
        valueText: steamConnected ? "同步" : "登录",
        onActivate: () => {
          if (steamConnected) void api.accountsSync("steam").catch(() => {});
          else void api.accountsBeginLogin("steam").catch(() => {});
        },
      },
      {
        id: "preset",
        label: "主机配色",
        kind: "edit",
        spec: {
          type: "segment",
          options: Object.entries(PRESETS).map(([v, p]) => ({ v, label: p.name })),
        },
        value: s.preset,
        onChange: (v) => void set("preset", v as keyof typeof PRESETS),
      },
    ];
  }, [
    id,
    s.language,
    s.safeArea,
    s.volume,
    s.monoAudio,
    s.preset,
    primaryPad,
    activeDisplay,
    activeDisplayState,
    audioView,
    snapshot.online,
    accounts,
    set,
    testRumble,
  ]);

  const hasSecondaryBtn = id === "games";
  const ctaStart = rows.length;
  const totalFocus = rows.length + (hasSecondaryBtn ? 2 : 1);

  useEffect(() => {
    setR(ctaStart); // Default focus on primary CTA for smooth couch onboarding!
  }, [step, ctaStart]);

  const finishSetup = async (target: "home" | "settings") => {
    if (finishing) return;
    setFinishing(true);
    sfx.boot();
    try {
      await api.settingsUpdate({ setupComplete: true }, { silent: true });
    } catch (err) {
      const norm = normalizeIpcError(err);
      if (norm.code !== "unsupported") {
        toast.push({ kind: "error", title: "保存首次设置状态失败", body: norm.message });
      }
    } finally {
      setFinishing(false);
    }
    if (target === "settings") nav.go("settings", { cat: "accounts" });
    else nav.go("home");
  };

  const advance = () => {
    if (step === STEPS.length - 1) {
      void finishSetup("home");
      return;
    }
    sfx.open();
    setStep((cur) => Math.min(STEPS.length - 1, cur + 1));
  };

  useActions((a) => {
    if (a === "up") r > 0 ? (sfx.move("up"), setR(r - 1)) : sfx.edge();
    if (a === "down") r < totalFocus - 1 ? (sfx.move("down"), setR(r + 1)) : sfx.edge();
    if (r >= ctaStart && hasSecondaryBtn) {
      if (a === "left" && r === ctaStart + 1) (sfx.move("left"), setR(ctaStart));
      if (a === "right" && r === ctaStart) (sfx.move("right"), setR(ctaStart + 1));
    }
    const row = r < rows.length ? rows[r] : null;
    if ((a === "left" || a === "right") && row && row.spec && row.spec.type !== "action" && row.kind !== "ro") {
      const d = a === "left" ? -1 : 1;
      setDir(d);
      const v = stepOption(row.spec, row.value, d);
      if (v !== undefined) row.onChange?.(v);
    }
    if (a === "confirm") {
      if (row) {
        if (row.kind === "ext" || row.spec?.type === "action" || !row.spec) {
          sfx.confirm();
          row.onActivate?.();
        } else if (row.kind !== "ro") {
          const v = stepOption(row.spec, row.value, 1);
          if (v !== undefined) row.onChange?.(v);
        }
      } else if (r === ctaStart) {
        advance();
      } else if (hasSecondaryBtn && r === ctaStart + 1) {
        void finishSetup("settings");
      }
    }
    if (a === "square" && id === "games" && !scanning) {
      void runScan();
    }
    if (a === "back") step > 0 ? (sfx.back(), setStep(step - 1)) : sfx.edge();
  }, !bootActive);

  const sampleHero = snapshot.games[0]?.media.hero ?? snapshot.games[0]?.media.cover ?? null;
  const fanGames = snapshot.games.slice(0, 5);
  const steamInstalledCount = snapshot.games.filter((g) => g.source === "steam" && g.installed).length;
  const activeModeObj = activeDisplay?.modes.find((m) => m.id === activeDisplayState?.modeId);
  const cornerInset = Math.round(28 + (100 - s.safeArea) * 4);

  return (
    <div className="absolute inset-0 overflow-hidden bg-[#06080d]">
      <Backdrop images={[sampleHero]} blur={46} dim={0.5} vignette="none" kenBurns={false} />
      <div
        className="pointer-events-none absolute inset-0"
        style={{ background: "linear-gradient(90deg, rgba(6,8,13,.8), rgba(6,8,13,.38))" }}
      />

      {/* TV Safe-Area Corner Brackets on Display step */}
      {id === "display" && (
        <>
          <span
            className="pointer-events-none absolute z-30 h-[62px] w-[62px] border-l-4 border-t-4 border-white/90 transition-all duration-150"
            style={{ top: cornerInset, left: cornerInset }}
          />
          <span
            className="pointer-events-none absolute z-30 h-[62px] w-[62px] border-r-4 border-t-4 border-white/90 transition-all duration-150"
            style={{ top: cornerInset, right: cornerInset }}
          />
          <span
            className="pointer-events-none absolute z-30 h-[62px] w-[62px] border-b-4 border-l-4 border-white/90 transition-all duration-150"
            style={{ bottom: cornerInset, left: cornerInset }}
          />
          <span
            className="pointer-events-none absolute z-30 h-[62px] w-[62px] border-b-4 border-r-4 border-white/90 transition-all duration-150"
            style={{ bottom: cornerInset, right: cornerInset }}
          />
        </>
      )}

      {/* Top Horizontal Step Pills */}
      <div className="absolute left-[150px] top-[64px] z-20 flex items-center gap-4 text-[21px] text-[color:var(--faint)]">
        {STEPS.map((st, idx) => (
          <div key={st.id} className="flex items-center gap-4">
            {idx > 0 && <span className="h-[1.5px] w-[36px] bg-white/20" />}
            <button
              onClick={() => setStep(idx)}
              className="flex h-[50px] items-center gap-3 rounded-full pl-2 pr-5 transition-colors"
              style={{ color: idx === step ? "#ffffff" : idx < step ? "rgba(255,255,255,0.8)" : "var(--faint)" }}
            >
              <span
                className="flex h-[34px] w-[34px] items-center justify-center rounded-full text-[17px] font-semibold"
                style={{
                  background:
                    idx === step ? "#ffffff" : idx < step ? "rgba(255,255,255,0.22)" : "transparent",
                  color: idx === step ? "#0a0c11" : "#ffffff",
                  boxShadow: idx > step ? "inset 0 0 0 1.5px rgba(255,255,255,0.3)" : undefined,
                }}
              >
                {idx < step ? <Check size={18} /> : idx + 1}
              </span>
              <span>{st.name}</span>
            </button>
          </div>
        ))}
      </div>

      <div className="absolute right-[104px] top-[58px] z-20">
        <StatusCluster />
      </div>

      {/* Left Main Copy + Real Controls + Action Buttons */}
      <div className="absolute left-[150px] top-[200px] z-10 w-[820px]">
        <div className="text-[20px] tracking-wide text-[color:var(--faint)]">
          {step === 0 ? "欢迎使用 SOFALUD" : `第 ${step + 1} 步，共 ${STEPS.length} 步`}
        </div>

        <h1 className="mt-4 text-[58px] font-light leading-[1.18] tracking-tight text-white">
          {id === "pad" ? (
            <>
              拿起手柄，
              <br />
              马上就能开始
            </>
          ) : id === "display" ? (
            <>
              屏幕四个角的
              <br />
              标记都看得到吗？
            </>
          ) : id === "audio_net" ? (
            <>
              确认电视声音
              <br />
              与网络连接
            </>
          ) : (
            <span className="inline-flex flex-wrap items-center gap-x-3">
              <span>找到了 {snapshot.games.length} 款</span>
              <span className="inline-flex items-center gap-2">
                <PlatformIcon source="steam" size={46} />
                <span>游戏</span>
              </span>
            </span>
          )}
        </h1>

        <p className="mt-4 max-w-[740px] text-[23px] leading-relaxed text-[color:var(--dim)]">
          {id === "pad"
            ? primaryPad
              ? `已连接 ${primaryPad.name}。确认一下电视画面与声音，就可以开始玩了。`
              : "暂未检测到手柄，也可以先用键盘和鼠标完成初始设置。"
            : id === "display"
              ? "看得到四个白角就说明画面完整。看不全的话，调一下下方的显示区域即可。"
              : id === "audio_net"
                ? "选择默认声音输出与音量，联网后即可同步成就、封面和更新。"
                : `已识别 ${steamInstalledCount} 款已安装的 Steam 游戏。Epic、Xbox 和本地游戏也可随时在设置中添加。`}
        </p>

        <div className="mt-7 flex flex-col gap-1.5">
          {rows.map((row, k) => (
            <SettingRow
              key={row.id}
              label={row.label}
              desc={row.desc}
              kind={row.kind}
              spec={row.spec}
              value={row.value}
              dir={dir}
              readonlyText={row.readonlyText}
              valueText={row.valueText}
              focused={r === k}
              onMouseEnter={() => setR(k)}
              onClick={() => {
                setR(k);
                if (row.kind === "ext" || row.spec?.type === "action" || !row.spec) {
                  sfx.confirm();
                  row.onActivate?.();
                } else if (row.kind !== "ro") {
                  const v = stepOption(row.spec, row.value, 1);
                  if (v !== undefined) row.onChange?.(v);
                }
              }}
            />
          ))}
        </div>

        <div className="mt-8 flex items-center gap-4">
          <button
            onMouseEnter={() => setR(ctaStart)}
            onClick={advance}
            className={`ms-btn ms-btn-primary h-[74px] min-w-[260px] px-10 text-[25px] ${
              r === ctaStart ? "is-focus" : ""
            } ${finishing ? "is-disabled" : ""}`}
          >
            {id === "pad" && <Glyph kind="cross" size={26} inverted />}
            <span>
              {id === "pad"
                ? "继续"
                : id === "display"
                  ? "看得到，继续"
                  : id === "audio_net"
                    ? "下一步"
                    : finishing
                      ? "正在进入…"
                      : "开始游玩"}
            </span>
          </button>

          {hasSecondaryBtn && (
            <button
              onMouseEnter={() => setR(ctaStart + 1)}
              onClick={() => void finishSetup("settings")}
              className={`ms-btn h-[74px] px-9 text-[23px] ${r === ctaStart + 1 ? "is-focus" : ""}`}
            >
              添加其他平台
            </button>
          )}
        </div>

        {id === "pad" && (
          <div className="mt-5 text-[19px] text-[color:var(--faint)]">
            没有手柄也可以用键盘方向键、回车和鼠标操作
          </div>
        )}
      </div>

      {/* Right Visual Stage */}
      <div className="pointer-events-none absolute right-[110px] top-[180px] h-[720px] w-[780px]">
        {id === "pad" && (
          <div className="flex h-full flex-col items-center justify-center gap-8">
            <svg
              viewBox="0 0 560 360"
              className="w-[520px]"
              fill="none"
              stroke="rgba(255,255,255,.85)"
              strokeWidth="3"
              strokeLinejoin="round"
            >
              <path
                d="M150 60h260c46 0 78 28 92 80l40 150c10 40-12 66-44 66-26 0-40-16-58-44l-26-40c-8-12-18-18-32-18H178c-14 0-24 6-32 18l-26 40c-18 28-32 44-58 44-32 0-54-26-44-66l40-150c14-52 46-80 92-80z"
                fill="rgba(255,255,255,.04)"
              />
              <rect x="215" y="76" width="130" height="72" rx="14" strokeOpacity=".5" />
              <circle cx="212" cy="202" r="32" fill="rgba(255,255,255,.06)" />
              <circle cx="348" cy="202" r="32" fill="rgba(255,255,255,.06)" />
              <path d="M142 114v56M114 142h56" strokeWidth="10" strokeLinecap="round" strokeOpacity=".75" />
              <circle cx="418" cy="116" r="10" />
              <circle cx="446" cy="144" r="10" />
              <circle cx="418" cy="172" r="10" />
              <circle cx="390" cy="144" r="10" />
            </svg>
            <div className="flex items-center gap-4 text-[21px] text-[color:var(--dim)]">
              {primaryPad ? (
                <>
                  <span>{TRANSPORT_LABEL[primaryPad.transport]}</span>
                  <span>·</span>
                  <span>电量 {formatBattery(primaryPad.battery).text}</span>
                  <span>·</span>
                  <span>已连接 {connectedPads.length} 支手柄</span>
                </>
              ) : (
                <span>支持最多 4 支手柄（1P – 4P）即时接入</span>
              )}
            </div>
          </div>
        )}

        {id === "display" && (
          <div className="flex h-full flex-col items-center justify-center gap-7">
            <div className="h-[410px] w-[700px] overflow-hidden rounded-[22px] border border-white/10 shadow-[0_40px_100px_rgba(0,0,0,.6)]">
              <SmartImg
                srcs={[sampleHero]}
                className="h-full w-full object-cover"
                fallback={
                  <div
                    className="h-full w-full"
                    style={{ background: "linear-gradient(135deg,#1a2a5a,#5a1a4a 50%,#c8702a)" }}
                  />
                }
              />
            </div>
            <div className="flex flex-wrap justify-center gap-3 text-[20px] text-white/85">
              <span className="rounded-full bg-white/10 px-5 py-2">
                {activeDisplay?.name ?? "主显示器"}
              </span>
              <span className="rounded-full bg-white/10 px-5 py-2">
                {activeModeObj
                  ? `${activeModeObj.width} × ${activeModeObj.height} · ${fmtHz(activeModeObj.refreshNumerator, activeModeObj.refreshDenominator)} Hz`
                  : "默认显示模式"}
              </span>
              <span className="rounded-full bg-white/10 px-5 py-2">
                {activeDisplayState?.hdrEnabled ? "HDR 已开启" : "SDR"} · 安全区 {s.safeArea}%
              </span>
            </div>
          </div>
        )}

        {id === "audio_net" && (
          <div className="flex h-full flex-col justify-center gap-5 px-6">
            <div className="ms-panel flex items-center gap-5 px-8 py-7">
              <span className="flex h-[60px] w-[60px] flex-none items-center justify-center rounded-full bg-white/10">
                <Volume2 size={28} />
              </span>
              <div className="min-w-0">
                <div className="text-[18px] text-[color:var(--faint)]">声音输出</div>
                <div className="mt-1 truncate text-[25px] text-white">
                  {audioView?.devices.find((d) => d.deviceId === audioView.outputDeviceId)?.name ?? "系统默认音频输出"}
                </div>
                <div className="mt-1 text-[19px] text-[color:var(--dim)]">音量 {s.volume}%</div>
              </div>
            </div>
            <div className="ms-panel flex items-center gap-5 px-8 py-7">
              <span className="flex h-[60px] w-[60px] flex-none items-center justify-center rounded-full bg-white/10">
                {snapshot.online ? (
                  <Wifi size={28} className="text-emerald-300" />
                ) : (
                  <WifiOff size={28} className="text-amber-300" />
                )}
              </span>
              <div>
                <div className="text-[18px] text-[color:var(--faint)]">网络状态</div>
                <div className="mt-1 text-[25px] text-white">
                  {snapshot.online ? "已连接到网络" : "当前处于离线状态"}
                </div>
                <div className="mt-1 text-[19px] text-[color:var(--dim)]">
                  {snapshot.online ? "可自动同步奖杯与游戏元数据" : "离线仍可启动已安装游戏"}
                </div>
              </div>
            </div>
          </div>
        )}

        {id === "games" && (
          <div className="relative flex h-full flex-col items-center justify-center">
            {scanning ? (
              <div className="flex items-center gap-3 text-[24px] text-white/85">
                <RefreshCw size={26} className="animate-spin" />
                <span>正在扫描本机游戏库…</span>
              </div>
            ) : fanGames.length > 0 ? (
              <>
                <div className="relative h-[460px] w-[720px]">
                  {fanGames.map((g, idx) => {
                    const poses = [
                      [20, 120, -14, 0.9],
                      [145, 68, -7, 0.95],
                      [270, 30, 0, 1],
                      [395, 68, 7, 0.95],
                      [520, 120, 14, 0.9],
                    ];
                    const [x, y, rot, sc] = poses[idx] ?? poses[2];
                    return (
                      <div
                        key={g.id}
                        className="absolute h-[360px] w-[240px] overflow-hidden rounded-[18px] shadow-[0_30px_70px_rgba(0,0,0,.6)]"
                        style={{
                          left: x,
                          top: y,
                          transform: `rotate(${rot}deg) scale(${sc})`,
                          zIndex: idx === 2 ? 5 : 5 - Math.abs(2 - idx),
                        }}
                      >
                        <SmartImg
                          srcs={[g.media.cover, g.media.hero]}
                          alt={g.title}
                          className="h-full w-full object-cover"
                          fallback={
                            <div className="flex h-full w-full items-end bg-white/10 p-4 text-[18px] font-medium">
                              {g.title}
                            </div>
                          }
                        />
                      </div>
                    );
                  })}
                </div>
                <div className="mt-6 text-[21px] text-[color:var(--dim)]">
                  {snapshot.games.length > 5
                    ? `以及另外 ${snapshot.games.length - 5} 款游戏`
                    : `共识别 ${snapshot.games.length} 款游戏`}
                </div>
              </>
            ) : (
              <div className="text-[22px] text-[color:var(--dim)]">
                暂未发现已安装游戏，进入后可在游戏库添加本地游戏
              </div>
            )}
          </div>
        )}
      </div>

      <HintBar
        className="!left-[140px]"
        items={[
          { g: "cross", label: "确认" },
          ...(id === "games" ? [{ g: "square" as const, label: "重新扫描" }] : []),
          ...(step > 0 ? [{ g: "circle" as const, label: "上一步" }] : []),
        ]}
      />
    </div>
  );
}
