import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const WORKTREE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const DIST_DIR = path.join(WORKTREE, "console/ui/dist");
const ASSETS_PATH = process.argv[2];
const DLC_ART_PATH = process.argv[3];
if (!ASSETS_PATH) {
  throw new Error("Pass the read-only assets.json path as the first argument");
}
const OUT_DIR = path.join(WORKTREE, "artifacts/ui-verify");

const distFiles = fs.readdirSync(path.join(DIST_DIR, "assets"));
const cssFile = distFiles.find((f) => f.endsWith(".css"));
const jsFile = distFiles.find((f) => f.endsWith(".js"));
if (!cssFile || !jsFile) {
  throw new Error(`Missing dist assets in ${DIST_DIR}/assets`);
}

const css = fs
  .readFileSync(path.join(DIST_DIR, "assets", cssFile), "utf8")
  .replaceAll("/assets/", "../../console/ui/dist/assets/");
const js = fs
  .readFileSync(path.join(DIST_DIR, "assets", jsFile), "utf8")
  .replace(/([`"'])\/assets\//g, "$1../../console/ui/dist/assets/");
const assets = JSON.parse(fs.readFileSync(ASSETS_PATH, "utf8"));
const dlcSamples = DLC_ART_PATH && fs.existsSync(DLC_ART_PATH)
  ? JSON.parse(fs.readFileSync(DLC_ART_PATH, "utf8"))
  : {};

const harnessScript = `
(function() {
  const ASSETS = ${JSON.stringify(assets)};
  const DLC_ART = ${JSON.stringify(dlcSamples)};
  const params = new URLSearchParams(window.location.search);
  const bootScenario = params.get("boot") || "skip";
  const withRunning = params.get("running") === "1";
  const notesFailMode = params.get("notesFail") || "";
  const bootSaveFail = params.get("bootSaveFail") === "1";
  const persistKey = params.get("persistKey") || "";
  const reducedMode = params.get("reduced") === "1" || bootScenario === "reduced-muted";
  const mutedMode = params.get("muted") === "1" || bootScenario === "reduced-muted";

  const art = (id) => ASSETS[id] || { hero: null, cover: null, logo: null };
  const makeGame = (idx, id, title, source, appId, extra = {}) => {
    const a = art(appId);
    const now = Date.now();
    return {
      id,
      source,
      title,
      genres: extra.genres ?? ["动作", "角色扮演"],
      description: extra.description ?? "在辽阔的奇幻世界展开探索与战斗，支持 4K 120Hz 与手柄自适应震动。",
      developers: extra.developers ?? ["FromSoftware"],
      publishers: extra.publishers ?? ["Bandai Namco"],
      releaseDate: extra.releaseDate ?? "2024-08-20",
      metacritic: extra.metacritic ?? 90,
      zhSupported: extra.zhSupported ?? true,
      zhAudio: extra.zhAudio ?? false,
      controllerSupport: extra.controllerSupport ?? "full",
      modes: extra.modes ?? ["单人"],
      requiredAge: extra.requiredAge ?? 16,
      dlcCount: extra.dlcCount ?? 0,
      installed: extra.installed ?? true,
      canStart: extra.installed ?? true,
      canInstall: !(extra.installed ?? true),
      favorite: Boolean(extra.favorite),
      playtimeSeconds: extra.playtimeSeconds ?? (idx < 6 ? (140 - idx * 18) * 3600 : (24 - idx) * 1800),
      lastPlayedAt: extra.lastPlayedAt !== undefined ? extra.lastPlayedAt : (idx < 14 ? new Date(now - idx * 86400_000 * 2).toISOString() : null),
      sizeBytes: extra.sizeBytes ?? (12 + idx * 3) * 1024 * 1024 * 1024,
      platinum: Boolean(extra.platinum),
      trophyProgress: extra.trophyProgress !== undefined ? extra.trophyProgress : { unlocked: 18, total: 42 },
      media: {
        cover: a.cover || null,
        hero: a.hero || a.cover || null,
        logo: a.logo || null,
        trailer: null,
        theme: null,
        wallpapers: a.hero ? [a.hero] : [],
        tracks: extra.tracks ?? [{ title: title + " · Main Theme", url: "", source: "游戏原声" }],
      },
    };
  };

  const GAMES = [
    makeGame(0, "steam:2358720", "黑神话：悟空", "steam", "2358720", { favorite: true, platinum: true, playtimeSeconds: 86 * 3600, developers: ["游戏科学"], dlcCount: 3, trophyProgress: { unlocked: 81, total: 81 }, genres: ["动作", "冒险"], zhAudio: true, metacritic: 82 }),
    makeGame(1, "steam:1245620", "艾尔登法环", "steam", "1245620", { favorite: true, playtimeSeconds: 164 * 3600, developers: ["FromSoftware"], dlcCount: 4, trophyProgress: { unlocked: 34, total: 42 }, genres: ["角色扮演", "动作"], metacritic: 94 }),
    makeGame(2, "steam:1091500", "赛博朋克 2077", "steam", "1091500", { playtimeSeconds: 92 * 3600, developers: ["CD PROJEKT RED"], dlcCount: 2, trophyProgress: { unlocked: 29, total: 57 }, genres: ["角色扮演", "科幻"] }),
    makeGame(3, "steam:1086940", "博德之门 3", "steam", "1086940", { favorite: true, playtimeSeconds: 118 * 3600, developers: ["Larian Studios"], trophyProgress: { unlocked: 21, total: 54 }, genres: ["策略", "角色扮演"] }),
    makeGame(4, "steam:1174180", "荒野大镖客：救赎 2", "steam", "1174180", { playtimeSeconds: 74 * 3600, developers: ["Rockstar Games"], genres: ["冒险", "剧情"] }),
    makeGame(5, "steam:1593500", "战神", "steam", "1593500", { playtimeSeconds: 45 * 3600, developers: ["Santa Monica Studio"], genres: ["动作", "冒险"] }),
    makeGame(6, "steam:2215430", "对马岛之魂 导演剪辑版", "steam", "2215430", { playtimeSeconds: 38 * 3600, developers: ["Sucker Punch"], genres: ["动作", "冒险"] }),
    makeGame(7, "steam:1145350", "黑帝斯 II", "steam", "1145350", { playtimeSeconds: 31 * 3600, developers: ["Supergiant Games"], genres: ["动作", "独立"] }),
    makeGame(8, "steam:1030300", "空洞骑士：丝之歌", "steam", "1030300", { playtimeSeconds: 19 * 3600, developers: ["Team Cherry"], genres: ["冒险", "独立"] }),
    makeGame(9, "epic:alan-wake-2", "心灵杀手 2：豪华终极典藏版", "epic", "1158310", { playtimeSeconds: 15 * 3600, developers: ["Remedy"], trophyProgress: null, genres: ["冒险", "生存恐怖"] }),
    makeGame(10, "steam:413150", "星露谷物语", "steam", "413150", { playtimeSeconds: 62 * 3600, developers: ["ConcernedApe"], genres: ["模拟", "独立"] }),
    makeGame(11, "steam:529340", "罪恶装备：奋战", "steam", "529340", { playtimeSeconds: 12 * 3600, developers: ["Arc System Works"], genres: ["动作", "格斗"] }),
    makeGame(12, "steam:1340990", "光与影：33号远征队", "steam", "1340990", { playtimeSeconds: 27 * 3600, developers: ["Sandfall Interactive"], genres: ["角色扮演", "策略"] }),
    makeGame(13, "steam:2868840", "怪物猎人：荒野", "steam", "2868840", { playtimeSeconds: 51 * 3600, developers: ["CAPCOM"], genres: ["动作", "冒险"] }),
    makeGame(14, "steam:3489700", "剑星：完全版", "steam", "3489700", { playtimeSeconds: 22 * 3600, developers: ["SHIFT UP"], installed: false, genres: ["动作"] }),
    makeGame(15, "xbox:forza-horizon-5", "极限竞速：地平线 5", "xbox", "2215430", { playtimeSeconds: 16 * 3600, developers: ["Playground Games"], genres: ["模拟", "竞速"] }),
    makeGame(16, "epic:hades-classic", "控制：终极合辑", "epic", "1091500", { playtimeSeconds: 14 * 3600, developers: ["Remedy"], genres: ["动作"] }),
    makeGame(17, "xbox:hi-fi-rush", "完美音浪 Hi-Fi RUSH", "xbox", "1145350", { playtimeSeconds: 11 * 3600, developers: ["Tango Gameworks"], genres: ["动作"] }),
    makeGame(18, "local:stardew-portable", "星露谷物语 · 本地绿色版", "local", "413150", { playtimeSeconds: 128 * 3600, lastPlayedAt: null, developers: ["本地添加"], genres: ["模拟", "独立"], trophyProgress: null }),
    makeGame(19, "steam:wukong-challenge", "黑神话：悟空 · 复战连战挑战版", "steam", "2358720", { playtimeSeconds: 7 * 3600, lastPlayedAt: null, developers: ["游戏科学"], genres: ["动作"] }),
    makeGame(20, "xbox:ori-will", "精灵与萤火意志 · 4K HDR 增强版", "xbox", "1030300", { playtimeSeconds: 18 * 3600, lastPlayedAt: null, developers: ["Moon Studios"], genres: ["冒险", "独立"] }),
  ];

  // Sample official DLC artwork mapped from read-only test fixture (never bundled into product)
  const firstDlcImages = Object.values(DLC_ART).flat().slice(0, 4);
  const sampleHeroImg = art("2358720").hero || art("1245620").hero || "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

  let persistedBoot = null;
  if (persistKey) {
    try {
      const raw = localStorage.getItem("sofalud-verify-boot:" + persistKey);
      if (raw) persistedBoot = JSON.parse(raw);
    } catch {}
  }

  let initialBootMode = "builtin";
  let initialBootUrl = null;
  let initialBootKind = null;
  let initialBootName = null;
  let initialBootMissing = false;

  if (persistedBoot) {
    initialBootMode = persistedBoot.bootMode;
    initialBootUrl = persistedBoot.bootMediaUrl;
    initialBootKind = persistedBoot.bootMediaKind;
    initialBootName = persistedBoot.bootMediaName;
    initialBootMissing = Boolean(persistedBoot.bootMediaMissing);
  } else if (bootScenario === "image") {
    initialBootMode = "image";
    initialBootUrl = sampleHeroImg;
    initialBootKind = "image";
    initialBootName = "sofalud-poster.png";
  } else if (bootScenario === "corrupt") {
    initialBootMode = "video";
    initialBootUrl = "data:video/mp4;base64,AAAAinvalidcorruptvideo";
    initialBootKind = "video";
    initialBootName = "broken-intro.mp4";
  } else if (bootScenario === "missing") {
    initialBootMode = "video";
    initialBootUrl = null;
    initialBootKind = "video";
    initialBootName = "deleted-intro.mp4";
    initialBootMissing = true;
  } else if (bootScenario === "video") {
    initialBootMode = "video";
    initialBootUrl = window.__TEST_BOOT_VIDEO_URL || null;
    initialBootKind = "video";
    initialBootName = "console-intro.webm";
  }

  const DEFAULT_SETTINGS = {
    language: "zh-CN",
    preset: "ps5",
    motion: reducedMode ? "reduced" : "soft",
    focusSweep: true,
    particles: true,
    trailerAutoplay: false,
    trailerDelay: 3,
    immersiveUi: false,
    trailerAudio: false,
    sound: !mutedMode,
    volume: 70,
    trophySummary: true,
    trophyLayout: "vertical",
    showHidden: false,
    libCols: 6,
    coverAspect: "square",
    libTitles: false,
    homeCount: 12,
    homeSort: "recent",
    specs: false,
    homeBg: "static",
    slideInterval: 8,
    dynamicColor: true,
    platinumCelebrate: true,
    homeInfo: true,
    night: false,
    nightWindow: "off",
    safeArea: 100,
    vibration: true,
    notifyTrophy: true,
    notifyDownload: true,
    notifyBattery: true,
    notifyUpdate: false,
    dnd: false,
    textSize: "normal",
    highContrast: false,
    monoAudio: false,
    powerDefault: "sleep",
    autoSleep: 60,
    perfOverlay: "off",
    homeWallpaperIds: [],
    setupComplete: bootScenario !== "setup",
    scanSteam: true,
    autoStartSteam: true,
    scanEpic: true,
    scanXbox: true,
    enableSdlGamepad: true,
    autoSyncOwnedSteam: true,
    steamId64: "76561198000000001",
    hasSteamApiKey: true,
    steamApiKeyMask: "****9F2A",
    appProxyMode: "system",
    appProxyUrl: null,
    bootMode: initialBootMode,
    bootMediaUrl: initialBootUrl,
    bootMediaKind: initialBootKind,
    bootMediaName: initialBootName,
    bootMediaMissing: initialBootMissing,
  };

  let rev = 1;
  const listeners = new Map();
  let callbackSeq = 1;
  const callbacks = new Map();

  function emitEvent(name, payload) {
    const set = listeners.get(name);
    if (!set) return;
    for (const cbId of set) {
      const fn = callbacks.get(cbId);
      if (fn) fn({ event: name, id: cbId, payload });
    }
  }

  let snapshot = {
    rev,
    presentationMode: "lobby",
    session: withRunning
      ? {
          lifecycle: "running",
          sessionId: "sess-bg-1",
          gameId: "steam:1245620",
          startedAt: new Date(Date.now() - 42 * 60_000).toISOString(),
          canFocus: true,
          canClose: true,
          canForceClose: true,
          focusRequired: false,
          error: null,
        }
      : {
          lifecycle: "idle",
          sessionId: null,
          gameId: null,
          startedAt: null,
          canFocus: false,
          canClose: false,
          canForceClose: false,
          focusRequired: false,
          error: null,
        },
    games: GAMES,
    collections: [{ id: "col-1", name: "魂类与动作", gameIds: ["steam:2358720", "steam:1245620", "steam:1593500"] }],
    hiddenIds: ["steam:3489700"],
    settings: { ...DEFAULT_SETTINGS },
    controllers: [
      {
        deviceId: "pad-1",
        playerSlot: 1,
        name: "DualSense Wireless Controller",
        transport: "bluetooth",
        transportDiagnostic: null,
        battery: { kind: "percent", value: 84 },
        connected: true,
      },
    ],
    downloads: [],
    unreadNoticeCount: 2,
    online: true,
  };

  const notesStore = {
    "steam:2358720": "下次从第三章营地出发，优先升级禁字法与定身术。\\n留意隐藏支线四渎龙王位置，补齐最后一件珍玩。",
    "steam:1245620": "幽影之地碎片还差 3 个，先去劳弗古遗迹。",
    "steam:1091500": "",
  };
  let notesReadFailedOnce = false;
  let notesReadFailArmed = false;
  let notesSaveFailedOnce = false;
  let initFailedOnce = false;
  let recoveryState = {
    status: "pending",
    pendingFields: [
      {
        field: "display_mode",
        original: {
          type: "display_mode",
          value: { display_key: "DISPLAY-1", mode: { width: 3840, height: 2160, refreshNumerator: 120, refreshDenominator: 1 } },
        },
      },
    ],
    nextStep: "请确认主显示器已连接后重试恢复。",
  };

  const gameConfigs = {
    "steam:2358720": {
      autoApply: true,
      display: {
        displayKey: "DISPLAY-1",
        mode: { width: 3840, height: 2160, refreshNumerator: 120, refreshDenominator: 1 },
        hdr: true,
      },
      controller: { swapConfirmBack: false, deadzone: 0.15, rumbleStrength: 0.8 },
      launchArguments: ["-dx12", "--save-dir", "D:\\\\My Games\\\\Wukong\\\\"],
      perfLevel: "fps",
    },
  };

  const launchLog = [];
  window.__VERIFY_LOG = { launchLog, commands: [] };
  window.__SET_TEST_VIDEO_URL = (url) => {
    window.__TEST_BOOT_VIDEO_URL = url;
    snapshot.settings.bootMediaUrl = url;
  };
  window.__ARM_NOTES_READ_FAIL = () => {
    notesReadFailArmed = true;
  };

  function commitPatch(patch, domains = []) {
    rev += 1;
    snapshot = { ...snapshot, ...patch, rev };
    emitEvent("app:state_changed", { rev, patch, invalidatedDomains: domains });
    return { rev };
  }

  function saveBootPersistence() {
    if (!persistKey) return;
    try {
      localStorage.setItem(
        "sofalud-verify-boot:" + persistKey,
        JSON.stringify({
          bootMode: snapshot.settings.bootMode,
          bootMediaUrl: snapshot.settings.bootMediaUrl,
          bootMediaKind: snapshot.settings.bootMediaKind,
          bootMediaName: snapshot.settings.bootMediaName,
          bootMediaMissing: snapshot.settings.bootMediaMissing,
        }),
      );
    } catch {}
  }

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    convertFileSrc: (path, protocol) => path,
    transformCallback: (fn, once) => {
      const id = callbackSeq++;
      callbacks.set(id, (arg) => {
        if (once) callbacks.delete(id);
        fn(arg);
      });
      return id;
    },
    unregisterCallback: (id) => callbacks.delete(id),
    invoke: async (cmd, args = {}) => {
      window.__VERIFY_LOG.commands.push({ cmd, args });
      if (cmd === "plugin:event|listen") {
        const set = listeners.get(args.event) || new Set();
        set.add(args.handler);
        listeners.set(args.event, set);
        return args.handler;
      }
      if (cmd === "plugin:event|unlisten") {
        const set = listeners.get(args.event);
        if (set) set.delete(args.eventId);
        return null;
      }
      if (cmd === "get_app_snapshot") {
        if (bootScenario === "init-error" && !initFailedOnce) {
          initFailedOnce = true;
          throw { code: "io", message: "无法连接主机状态服务（模拟初始化失败）", retryable: true };
        }
        if (bootScenario === "video" && window.__TEST_BOOT_VIDEO_URL) {
          snapshot.settings.bootMediaUrl = window.__TEST_BOOT_VIDEO_URL;
        }
        return JSON.parse(JSON.stringify(snapshot));
      }
      if (cmd === "window_ready_ack" || cmd === "window_suspend_ack" || cmd === "presentation_set_mode") {
        return { rev };
      }
      if (cmd === "sync_get_status") {
        return {
          rev,
          data: {
            account: { running: false, phase: null, current: 0, total: 0, succeeded: 0, failed: 0, currentGame: null, lastError: null, updatedAt: null },
            media: { running: false, phase: null, current: 0, total: 0, succeeded: 0, failed: 0, currentGame: null, lastError: null, updatedAt: null },
          },
        };
      }
      if (cmd === "accounts_list") {
        return {
          rev,
          data: [
            { provider: "steam", status: "connected", accountId: "76561198000000001", displayName: "SofaPlayer", avatar: null, hasCustomAvatar: false, lastSyncedAt: new Date().toISOString(), syncedGamesCount: 16, detail: null },
          ],
        };
      }
      if (cmd === "plugins_list") return { rev, data: [] };
      if (cmd === "steam_list_local_accounts") return { rev, data: [] };
      if (cmd === "network_get_status") {
        return {
          rev,
          data: { online: true, connectionKind: "ethernet", activeAdapter: "Ethernet", activeWifiSsid: null, wifiAvailable: false, wifiNetworks: [], proxy: { enabled: false, server: null } },
        };
      }
      if (cmd === "display_list_capabilities") {
        return {
          rev,
          data: {
            capabilities: { hdrSupported: true, hdrWritable: true, vrrWritable: false, audioOutputSwitchable: true, fpsAvailable: true, reasons: { vrr: "VRR 请在 Windows 系统设置调整" } },
            displays: [
              {
                id: "disp-1",
                displayKey: "DISPLAY-1",
                name: "LG OLED TV",
                modes: [
                  { id: "m1", width: 3840, height: 2160, refreshNumerator: 120, refreshDenominator: 1 },
                  { id: "m2", width: 2560, height: 1440, refreshNumerator: 120, refreshDenominator: 1 },
                ],
              },
            ],
            current: [{ displayId: "disp-1", displayKey: "DISPLAY-1", modeId: "m1", hdrEnabled: true }],
          },
        };
      }
      if (cmd === "audio_list_devices") {
        return {
          rev,
          data: {
            devices: [{ deviceId: "aud-1", name: "HDMI · LG TV", isDefault: true, available: true }],
            outputDeviceId: "aud-1",
            scalar: 0.7,
            outputSwitchable: true,
            unavailableReason: null,
          },
        };
      }
      if (cmd === "system_recovery_get") {
        return { rev, data: recoveryState };
      }
      if (cmd === "system_recovery_retry") {
        recoveryState = { status: "clear", pendingFields: [], nextStep: null };
        return { rev, data: recoveryState };
      }
      if (cmd === "notifications_list") {
        return {
          rev,
          data: [
            { id: "n1", kind: "system", occurredAt: new Date().toISOString(), readAt: null, title: "欢迎使用 SOFALUD", body: "原版 PS5 局部精修与自定义启动体验已就绪。", target: null },
          ],
        };
      }
      if (cmd === "notes_get") {
        if ((notesFailMode === "read" && !notesReadFailedOnce) || notesReadFailArmed) {
          notesReadFailedOnce = true;
          notesReadFailArmed = false;
          throw { code: "io", message: "模拟笔记读取失败：磁盘暂时不可用", retryable: true };
        }
        return { rev, data: notesStore[args.gameId] ?? "" };
      }
      if (cmd === "notes_save") {
        if (notesFailMode === "save" && !notesSaveFailedOnce) {
          notesSaveFailedOnce = true;
          throw { code: "io", message: "模拟保存失败：文字仍保留在编辑框中", retryable: true };
        }
        notesStore[args.gameId] = args.content ?? "";
        return commitPatch({}, ["notes"]);
      }
      if (cmd === "trophies_get_game") {
        const g = GAMES.find((x) => x.id === args.gameId);
        return {
          rev,
          data: {
            gameId: args.gameId,
            available: Boolean(g?.trophyProgress),
            source: g?.trophyProgress ? "cache" : "unavailable",
            fetchedAt: new Date().toISOString(),
            stale: false,
            unavailableReason: null,
            platinum: Boolean(g?.platinum),
            items: g?.trophyProgress
              ? [
                  { apiName: "t1", name: "初登天命", description: "击败首位大妖", tier: "bronze", hidden: false, unlocked: true, unlockedAt: "2026-11-20T12:00:00Z", globalPercent: 62.5, icon: g.media.cover },
                  { apiName: "t2", name: "金身不坏", description: "集齐全部法宝", tier: "gold", hidden: false, unlocked: true, unlockedAt: "2026-11-25T16:00:00Z", globalPercent: 4.1, icon: g.media.cover },
                  { apiName: "t3", name: "百战不殆", description: "完成全部隐藏支线", tier: "silver", hidden: false, unlocked: false, unlockedAt: null, globalPercent: 14.3, icon: g.media.cover },
                ]
              : [],
          },
        };
      }
      if (cmd === "trophies_get_archive") {
        const g = GAMES.find((x) => x.id === args.gameId);
        return {
          rev,
          data: {
            gameId: args.gameId,
            historyStart: "2025-12-01T00:00:00Z",
            totalPlaytimeSeconds: g?.playtimeSeconds ?? 0,
            months: Array.from({ length: 12 }, (_, idx) => ({
              month: "2026-" + String(idx + 1).padStart(2, "0"),
              seconds: (idx % 4 === 0 ? 12 : idx * 3 + 4) * 3600,
            })),
            hourlySeconds: Array.from({ length: 24 }, () => 1800),
            timeline: [],
          },
        };
      }
      if (cmd === "captures_list") {
        const g = GAMES.find((x) => x.id === args.gameId);
        return {
          rev,
          data: g?.media.hero
            ? [{ id: "cap-1", gameId: g.id, capturedAt: new Date().toISOString(), image: g.media.hero, thumbnail: g.media.hero, width: 1920, height: 1080, isNew: false }]
            : [],
        };
      }
      if (cmd === "games_get_news") {
        return {
          rev,
          data: {
            gameId: args.gameId,
            source: "cache",
            cachedAt: new Date().toISOString(),
            items: [
              { id: "news-1", title: "1.0.12 性能与画质优化更新说明", author: "官方团队", publishedAt: "2026-11-24T10:00:00Z", feedLabel: "官方公告", summary: "优化 4K 帧率稳定性与手柄自适应扳机反馈。", blocks: [{ kind: "paragraph", text: "优化 4K 帧率稳定性与手柄自适应扳机反馈。" }] },
              { id: "news-2", title: "新挑战模式现已开放", author: "官方团队", publishedAt: "2026-11-10T10:00:00Z", feedLabel: "官方公告", summary: "新增连战试炼与新外观。", blocks: [] },
            ],
          },
        };
      }
      if (cmd === "games_get_dlc") {
        const g = GAMES.find((x) => x.id === args.gameId);
        const total = g?.dlcCount ?? 0;
        const items = total > 0
          ? [
              { appId: "dlc-1", name: "黄金树幽影 扩展包", headerImage: firstDlcImages[0]?.icon ?? g?.media.hero ?? null, releaseDate: "2026-10-15", owned: true, isFree: false, priceText: "¥198", discountPercent: 0 },
              { appId: "dlc-2", name: "原声音乐精选集", headerImage: firstDlcImages[1]?.icon ?? g?.media.hero ?? null, releaseDate: "2026-08-20", owned: true, isFree: false, priceText: "¥48", discountPercent: 0 },
              { appId: "dlc-3", name: "数字艺术设定集", headerImage: firstDlcImages[2]?.icon ?? g?.media.hero ?? null, releaseDate: "2026-06-01", owned: false, isFree: false, priceText: "¥68", discountPercent: 0 },
              { appId: "dlc-4", name: "豪华外观组合包", headerImage: firstDlcImages[3]?.icon ?? g?.media.hero ?? null, releaseDate: "2025-12-01", owned: false, isFree: true, priceText: null, discountPercent: 0 },
            ].slice(0, total)
          : [];
        return {
          rev,
          data: {
            gameId: args.gameId,
            source: g?.source === "steam" ? "cache" : "unsupported",
            cachedAt: new Date().toISOString(),
            ownedCount: items.filter((x) => x.owned).length,
            totalCount: total,
            items,
          },
        };
      }
      if (cmd === "settings_update") {
        if (bootSaveFail && args.patch && "bootMode" in args.patch) {
          throw { code: "io", message: "模拟保存失败：无法写入 settings.json，已保留原启动配置", retryable: true };
        }
        const nextSettings = { ...snapshot.settings, ...(args.patch || {}) };
        commitPatch({ settings: nextSettings });
        saveBootPersistence();
        return { rev };
      }
      if (cmd === "boot_media_import") {
        if (bootSaveFail) {
          throw { code: "io", message: "模拟导入保存失败：已保留上次有效启动配置", retryable: true };
        }
        const kind = args.kind;
        const url = kind === "video" ? (window.__TEST_BOOT_VIDEO_URL || "data:video/webm;base64,") : sampleHeroImg;
        const name = kind === "video" ? "custom-boot.webm" : "custom-boot.png";
        const nextSettings = {
          ...snapshot.settings,
          bootMode: kind,
          bootMediaUrl: url,
          bootMediaKind: kind,
          bootMediaName: name,
          bootMediaMissing: false,
        };
        commitPatch({ settings: nextSettings });
        saveBootPersistence();
        return {
          rev,
          data: { mode: kind, mediaUrl: url, mediaKind: kind, mediaName: name, mediaMissing: false },
        };
      }
      if (cmd === "boot_media_reset") {
        const nextSettings = {
          ...snapshot.settings,
          bootMode: "builtin",
          bootMediaUrl: null,
          bootMediaKind: null,
          bootMediaName: null,
          bootMediaMissing: false,
        };
        commitPatch({ settings: nextSettings });
        saveBootPersistence();
        return { rev };
      }
      if (cmd === "session_launch_game") {
        launchLog.push(args.gameId);
        return { rev, data: { status: "launching", sessionId: "sess-test" } };
      }
      if (cmd === "game_config_get") {
        return {
          rev,
          data: {
            config: gameConfigs[args.gameId] || { autoApply: false, launchArguments: [], perfLevel: "global" },
            unavailableReasons: {},
          },
        };
      }
      if (cmd === "game_config_save") {
        gameConfigs[args.gameId] = args.cfg;
        return { rev };
      }
      if (cmd === "library_toggle_favorite") {
        const nextGames = snapshot.games.map((g) => g.id === args.gameId ? { ...g, favorite: !g.favorite } : g);
        return commitPatch({ games: nextGames }, ["catalog"]);
      }
      return { rev };
    },
  };
})();
`;

fs.mkdirSync(OUT_DIR, { recursive: true });
const html = `<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>SOFALUD Real Compiled React Verification</title>
  <style>${css}</style>
  <script>${harnessScript}</script>
</head>
<body>
  <div id="root"></div>
  <script type="module">${js.replace(/<\/script>/g, "<\\/script>")}</script>
</body>
</html>
`;

const outPath = path.join(OUT_DIR, "real-ui-preview.html");
fs.writeFileSync(outPath, html, "utf8");
console.log("Built real-ui-preview.html:", outPath);
