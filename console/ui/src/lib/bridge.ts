import { useSyncExternalStore } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { sfx, sound } from "./sound";
import { toast } from "./toast";

// ---- Stage 3 / 4 Canonical DTOs ----

export type WindowKind = "main" | "overlay";
export type PresentationMode = "lobby" | "game_foreground" | "overlay_interactive";
export type SessionLifecycle = "idle" | "launching" | "launcher_transition" | "running" | "failed";
export type ActionPhase = "press" | "repeat" | "release";
export type PerfLevel = "off" | "fps" | "standard" | "detail";
export type GamePerfLevel = "global" | PerfLevel;
export type GameSource = "steam" | "epic" | "xbox" | "local";
export type TrophyTier = "bronze" | "silver" | "gold";
export type TrophyDisplayTier = TrophyTier | "platinum";
export type TrophySource = "live" | "cache" | "unavailable";

export interface TrophyView {
  apiName: string;
  name: string;
  description: string;
  tier: TrophyTier;
  hidden: boolean;
  unlocked: boolean;
  unlockedAt: string | null;
  globalPercent: number | null;
  icon: MediaUrl | null;
}

export interface TrophySetView {
  gameId: string;
  available: boolean;
  source: TrophySource;
  fetchedAt: string | null;
  stale: boolean;
  unavailableReason: string | null;
  items: TrophyView[];
  platinum: boolean;
  platform?: AccountProvider;
  title?: string | null;
  cover?: MediaUrl | null;
}

export interface CabinetCounts {
  bronze: number;
  silver: number;
  gold: number;
  platinum: number;
}

export interface CabinetGame {
  gameId: string;
  title?: string | null;
  platform?: AccountProvider;
  cover?: MediaUrl | null;
  gold?: number;
  silver?: number;
  bronze?: number;
  unlocked: number;
  total: number;
  platinum: boolean;
  platinumAt: string | null;
}

export interface CabinetTrophy {
  gameId: string;
  trophy: TrophyView;
  platform?: AccountProvider;
  gameTitle?: string | null;
}

export type CabinetRecentEntry = CabinetTrophy;
export type CabinetRareEntry = CabinetTrophy;

export interface CabinetView {
  points: number;
  level: number;
  levelProgress: number;
  counts: CabinetCounts;
  games: CabinetGame[];
  recent: CabinetRecentEntry[];
  rarest: CabinetRareEntry[];
}

export interface ArchiveMonth {
  month: string;
  seconds: number | null;
}

export interface ArchiveTimeline {
  apiName: string;
  unlockedAt: string;
}

export type NewsSource = "live" | "cache" | "cache_stale" | "unsupported";

export type NewsBlockView =
  | { kind: "heading"; text: string }
  | { kind: "paragraph"; text: string }
  | { kind: "list"; items: string[] }
  | { kind: "quote"; text: string }
  | { kind: "image"; url: string; alt?: string | null };

export interface NewsArticleView {
  id: string;
  title: string;
  author: string;
  publishedAt: string;
  feedLabel: string;
  summary: string;
  blocks: NewsBlockView[];
}

export interface GameNewsView {
  gameId: string;
  source: NewsSource;
  cachedAt: string | null;
  items: NewsArticleView[];
}

export interface InvokeOptions {
  silent?: boolean;
}

export interface ArchiveView {
  gameId: string;
  historyStart: string | null;
  totalPlaytimeSeconds: number;
  months: ArchiveMonth[];
  hourlySeconds: number[];
  timeline: ArchiveTimeline[];
}
export type InvalidatedDomain =
  | "catalog"
  | "display"
  | "audio"
  | "captures"
  | "storage"
  | "notes"
  | "network"
  | "trophies"
  | "plugins"
  | "accounts";
export type OverlayKind = "steam" | "game_bar";
export type PowerKind = "sleep" | "shutdown" | "restart" | "exit_desktop";
export type OsSettingsTarget =
  | "display"
  | "graphics"
  | "sound"
  | "network"
  | "wifi"
  | "bluetooth"
  | "windows_update"
  | "storage"
  | "apps";
export type ExternalLinkTarget = "steamgriddb_api" | "ytdlp_releases" | "psn_ssocookie";

export type GamepadAction =
  | "up"
  | "down"
  | "left"
  | "right"
  | "confirm"
  | "back"
  | "square"
  | "triangle"
  | "options"
  | "l1"
  | "r1"
  | "home";

export interface GamepadActionEvent {
  deviceId: string;
  playerSlot: 1 | 2 | 3 | 4;
  action: GamepadAction;
  phase: ActionPhase;
  holdMs: number;
}

export type ControllerBattery =
  | { kind: "percent"; value: number }
  | { kind: "level"; level: "empty" | "low" | "medium" | "full" | "wired" }
  | { kind: "unknown" };

export interface ControllerDevice {
  deviceId: string;
  playerSlot: 1 | 2 | 3 | 4;
  name: string;
  transport: "usb" | "bluetooth" | "xinput" | "unknown";
  transportDiagnostic: string | null;
  battery: ControllerBattery;
  connected: boolean;
}

export const TRANSPORT_LABEL: Record<ControllerDevice["transport"], string> = {
  usb: "有线 USB",
  bluetooth: "蓝牙",
  xinput: "XInput",
  unknown: "已连接",
};

export function formatBattery(b: ControllerBattery): { text: string; pct: number | null } {
  if (b.kind === "percent") return { text: `${b.value}%`, pct: Math.max(0, Math.min(100, b.value)) };
  if (b.kind === "level") {
    const map = {
      empty: { text: "电量耗尽", pct: 5 },
      low: { text: "低电量", pct: 20 },
      medium: { text: "中等", pct: 60 },
      full: { text: "满电", pct: 100 },
      wired: { text: "有线供电", pct: 100 },
    };
    return map[b.level];
  }
  return { text: "电量未知", pct: null };
}

export interface PerfSample {
  level: PerfLevel;
  fps: number | null;
  fpsUnavailableReason: string | null;
  frameTimeMs: number | null;
  fps1Low?: number | null;
  cpuPercent: number | null;
  ramUsedGb: number | null;
  ramTotalGb: number | null;
  gpuPercent: number | null;
  vramUsedGb: number | null;
  vramTotalGb: number | null;
  gpuTempC: number | null;
  gpuPowerW: number | null;
  gpuFanRpm?: number | null;
  gpuFanPercent?: number | null;
  displayMode: string;
}

export interface SystemCapabilities {
  hdrSupported: boolean;
  hdrWritable: boolean;
  vrrWritable: boolean;
  audioOutputSwitchable: boolean;
  fpsAvailable: boolean;
  reasons: Record<string, string>;
}

export type NavigationScreen =
  | "home"
  | "media"
  | "library"
  | "trophies"
  | "cabinet"
  | "archive"
  | "downloads"
  | "notifications"
  | "settings"
  | "captures"
  | "game_config";

export interface NavigationTarget {
  screen: NavigationScreen;
  gameId?: string;
}

export interface Read<T> {
  rev: number;
  data: T;
}

export interface Commit {
  rev: number;
}

export interface IpcError {
  code: string;
  message: string;
  retryable: boolean;
}

export interface DiagnosticView {
  source: string;
  code: string;
  message: string;
}

export type MediaUrl = string;

export interface SessionView {
  lifecycle: SessionLifecycle;
  sessionId: string | null;
  gameId: string | null;
  startedAt: string | null;
  canFocus: boolean;
  canClose: boolean;
  canForceClose: boolean;
  focusRequired: boolean;
  error: IpcError | null;
}

export interface GameTrack {
  title: string;
  url: MediaUrl;
  source: string;
}

export interface GameMedia {
  cover: MediaUrl | null;
  hero: MediaUrl | null;
  logo: MediaUrl | null;
  trailer: MediaUrl | null;
  theme: MediaUrl | null;
  wallpapers?: MediaUrl[];
  tracks?: GameTrack[];
}

export interface GameView {
  id: string;
  source: GameSource;
  title: string;
  genres: string[];
  description?: string | null;
  developers?: string[];
  publishers?: string[];
  releaseDate?: string | null;
  metacritic?: number | null;
  zhSupported?: boolean;
  zhAudio?: boolean;
  controllerSupport?: string | null;
  modes?: string[];
  requiredAge?: number | null;
  dlcCount?: number;
  installed: boolean;
  canStart: boolean;
  canInstall: boolean;
  favorite: boolean;
  playtimeSeconds: number;
  lastPlayedAt: string | null;
  sizeBytes: number | null;
  platinum: boolean;
  trophyProgress: { unlocked: number; total: number } | null;
  media: GameMedia;
}

export interface SyncTaskStatus {
  running: boolean;
  phase: string | null;
  current: number;
  total: number;
  succeeded: number;
  failed: number;
  currentGame: string | null;
  lastError: string | null;
  updatedAt: string | null;
}

export interface SyncStatusView {
  account: SyncTaskStatus;
  media: SyncTaskStatus;
}

export type PluginCapability =
  | "artwork_4k"
  | "trailer_4k"
  | "theme_bgm"
  | "media_launcher"
  | "media_web";

export interface PluginView {
  id: string;
  name: string;
  description: string;
  version: string;
  capabilities: PluginCapability[];
  enabled: boolean;
  available: boolean;
  availabilityReason: string | null;
  requiresApiKey: boolean;
  hasApiKey: boolean;
  apiKeyMask: string | null;
  binaryPath: string | null;
  resolvedBinaryPath: string | null;
  serviceUrl: string | null;
  lastOpenedAt: string | null;
  accentColor: string | null;
  icon: string | null;
  category: string | null;
  order: number | null;
  lastError: string | null;
}

export type MediaLaunchPhase =
  | "idle"
  | "launching"
  | "running"
  | "unresponsive"
  | "exited"
  | "not_found"
  | "crashed";

export interface MediaLaunchSnapshot {
  phase: MediaLaunchPhase;
  pluginId: string | null;
  spawnedByUs: boolean;
  exitCode: number | null;
}

export interface PreviewParams {
  screen: string | null;
  mediaState: "s1" | "s2" | "s3-not-found" | "s3-timeout" | "s3-unresponsive" | "s3-crashed" | null;
  mediaCard: string | null;
  skipBoot: boolean;
}

export type AccountProvider = "steam" | "psn" | "xbox" | "epic";
export type AccountStatus = "connected" | "local_only" | "disconnected" | "coming_soon";

export interface AccountView {
  provider: AccountProvider;
  status: AccountStatus;
  accountId: string | null;
  displayName: string | null;
  avatar: string | null;
  hasCustomAvatar?: boolean;
  lastSyncedAt: string | null;
  syncedGamesCount: number;
  detail: string | null;
}

export interface UserProfileSummary {
  displayName: string;
  avatar: MediaUrl | null;
  hasCustomAvatar: boolean;
}

export interface CollectionView {
  id: string;
  name: string;
  gameIds: string[];
}

export type Preset = "ps5" | "midnight" | "ember";
export type MotionMode = "soft" | "brisk" | "reduced";
export type AppProxyMode = "system" | "custom" | "direct";
export type BootMode = "builtin" | "video" | "image";

export interface BootMediaView {
  mode: BootMode;
  mediaUrl: MediaUrl | null;
  mediaKind: "video" | "image" | null;
  mediaName: string | null;
  mediaMissing: boolean;
}

export interface Preferences {
  language: string;
  preset: Preset;
  motion: MotionMode;
  focusSweep: boolean;
  particles: boolean;
  trailerAutoplay: boolean;
  trailerDelay: number;
  immersiveUi: boolean;
  trailerAudio: boolean;
  sound: boolean;
  volume: number;
  trophySummary: boolean;
  trophyLayout: "vertical" | "horizontal";
  showHidden: boolean;
  libCols: number;
  coverAspect: "square" | "portrait";
  libTitles: boolean;
  homeCount: number;
  homeSort: "recent" | "name";
  specs: boolean;
  homeBg: "trailer" | "slideshow" | "static";
  slideInterval: number;
  dynamicColor: boolean;
  platinumCelebrate: boolean;
  homeInfo: boolean;
  night: boolean;
  nightWindow: "off" | "22-7" | "23-8";
  safeArea: number;
  vibration: boolean;
  notifyTrophy: boolean;
  notifyDownload: boolean;
  notifyBattery: boolean;
  notifyUpdate: boolean;
  dnd: boolean;
  textSize: "normal" | "large" | "xlarge";
  highContrast: boolean;
  monoAudio: boolean;
  powerDefault: "sleep" | "off";
  autoSleep: number;
  perfOverlay: PerfLevel;
  homeWallpaperIds: string[];
}

export interface SettingsView extends Preferences {
  setupComplete: boolean;
  scanSteam: boolean;
  autoStartSteam: boolean;
  scanEpic: boolean;
  scanXbox: boolean;
  enableSdlGamepad: boolean;
  autoSyncOwnedSteam: boolean;
  steamId64: string | null;
  hasSteamApiKey: boolean;
  steamApiKeyMask: string | null;
  appProxyMode: AppProxyMode;
  appProxyUrl: string | null;
  bootMode: BootMode;
  bootMediaUrl: MediaUrl | null;
  bootMediaKind: "video" | "image" | null;
  bootMediaName: string | null;
  bootMediaMissing: boolean;
}

export interface SteamLocalAccountView {
  steamId64: string;
  accountName: string;
  personaName: string;
  mostRecent: boolean;
}

export interface WifiNetworkView {
  ssid: string;
  signalPercent: number;
  secured: boolean;
  connected: boolean;
  saved: boolean;
}

export interface ProxyConfigView {
  enabled: boolean;
  server: string | null;
}

export interface NetworkStatusView {
  online: boolean;
  connectionKind: "ethernet" | "wifi" | "offline" | "other";
  activeAdapter: string | null;
  activeWifiSsid: string | null;
  wifiAvailable: boolean;
  wifiNetworks: WifiNetworkView[];
  proxy: ProxyConfigView;
}

export type SettingsPatch = Partial<
  Omit<
    SettingsView,
    "hasSteamApiKey" | "steamApiKeyMask" | "bootMediaUrl" | "bootMediaKind" | "bootMediaName" | "bootMediaMissing"
  >
> & {
  steamApiKey?: string | null;
};

export interface DownloadView {
  gameId: string;
  kind: "install" | "update";
  status: "downloading" | "queued" | "paused" | "complete" | "unknown";
  downloadedBytes: number | null;
  totalBytes: number | null;
  bytesPerSecond: number | null;
  etaSeconds: number | null;
}

export interface DlcItemView {
  appId: string;
  name: string;
  headerImage: MediaUrl | null;
  releaseDate: string | null;
  owned: boolean;
  isFree: boolean;
  priceText: string | null;
  discountPercent: number;
}

export interface GameDlcView {
  gameId: string;
  source: NewsSource;
  cachedAt: string | null;
  ownedCount: number;
  totalCount: number;
  items: DlcItemView[];
}

export interface AppSnapshot {
  rev: number;
  presentationMode: PresentationMode;
  session: SessionView;
  games: GameView[];
  collections: CollectionView[];
  hiddenIds: string[];
  settings: SettingsView;
  controllers: ControllerDevice[];
  downloads: DownloadView[];
  unreadNoticeCount: number;
  online: boolean;
}

export type AppStatePatch = Partial<Omit<AppSnapshot, "rev">>;

export interface LocalGameInput {
  candidateId: string;
  title?: string;
  arguments?: string[];
}

export interface LocalCandidateView {
  candidateId: string;
  title: string;
  fileName: string;
  score: number;
  reasons: string[];
}

export interface LocalScanResult {
  candidates: LocalCandidateView[];
  truncated: boolean;
  diagnostics: DiagnosticView[];
}

export interface DirectoryEntry {
  name: string;
  kind: "directory" | "exe";
  dir?: string;
  candidateId?: string;
}

export interface DirectoryPage {
  path: string | null;
  parent: string | null;
  entries: DirectoryEntry[];
  nextCursor: string | null;
}

export interface LibraryRefreshResult {
  platforms: { source: GameSource; completeness: "complete" | "partial" | "failed" }[];
  diagnostics: DiagnosticView[];
}

export type LaunchChoice = "focus_current" | "close_then_launch" | "cancel";
export type LaunchResult =
  | { status: "launching"; sessionId: string }
  | { status: "already_running"; sessionId: string }
  | { status: "running_conflict"; sessionId: string; gameId: string; choices: LaunchChoice[] }
  | { status: "installation_opened" };

export interface FocusResult {
  status: "focused" | "focus_required";
}

export type CloseResult =
  | { status: "close_requested" }
  | { status: "force_wait"; notBefore: string; expiresAt: string }
  | { status: "terminated" };

export type PowerResult =
  | {
      status: "confirmation_required";
      confirmToken: string;
      notBefore: string;
      expiresAt: string;
      runningGameId: string | null;
      alternatives: PowerKind[];
    }
  | { status: "accepted" };

export interface DisplayModeSpec {
  width: number;
  height: number;
  refreshNumerator: number;
  refreshDenominator: number;
}

export interface DisplayRequest {
  displayId: string;
  modeId?: string;
  hdr?: boolean;
}

export interface DisplayState {
  displayId: string;
  displayKey: string;
  modeId: string;
  hdrEnabled: boolean | null;
}

export interface DisplayCapabilities {
  capabilities: SystemCapabilities;
  displays: {
    id: string;
    displayKey: string;
    name: string;
    modes: {
      id: string;
      width: number;
      height: number;
      refreshNumerator: number;
      refreshDenominator: number;
    }[];
  }[];
  current: DisplayState[];
}

export interface DisplayApplyResult {
  current: DisplayState;
  appliedFields: ("mode" | "hdr")[];
}

export interface AudioDevicesView {
  devices: { deviceId: string; name: string; isDefault: boolean; available: boolean }[];
  outputDeviceId: string | null;
  scalar: number | null;
  outputSwitchable: boolean;
  unavailableReason: string | null;
}

export interface GameDisplayConfig {
  displayKey: string;
  mode?: DisplayModeSpec;
  hdr?: boolean;
}

export interface GameControllerConfig {
  swapConfirmBack: boolean;
  deadzone: number;
  rumbleStrength: number;
}

export interface GameConfig {
  autoApply: boolean;
  display?: GameDisplayConfig;
  controller?: GameControllerConfig;
  launchArguments: string[];
  perfLevel: GamePerfLevel;
}

export interface GameConfigView {
  config: GameConfig;
  unavailableReasons: Record<string, string>;
}

export type OverrideField = "display_mode" | "hdr" | "controller" | "perf_level";

export type OverrideValue =
  | { type: "display_mode"; value: { display_key: string; mode: DisplayModeSpec } }
  | { type: "hdr"; value: { display_key: string; enabled: boolean } }
  | { type: "controller"; value: GameControllerConfig }
  | { type: "perf_level"; value: GamePerfLevel };

export interface RecoveryField {
  field: OverrideField;
  original: OverrideValue;
}

export type RecoveryStatus = "clear" | "active_game" | "pending";

export interface RecoveryView {
  status: RecoveryStatus;
  pendingFields: RecoveryField[];
  nextStep: string | null;
}

export interface CaptureView {
  id: string;
  gameId: string | null;
  capturedAt: string;
  image: MediaUrl;
  thumbnail: MediaUrl;
  width: number;
  height: number;
  isNew: boolean;
}

export type NoticeKind = "trophy" | "download" | "battery" | "system" | "info";
export type NoticeScreen = "home" | "trophies" | "downloads" | "settings" | "captures";

export interface NoticeTarget {
  screen: NoticeScreen;
  gameId?: string;
}

export interface NoticeView {
  id: string;
  kind: NoticeKind;
  occurredAt: string;
  readAt: string | null;
  title: string;
  body: string | null;
  target: NoticeTarget | null;
}

export type DownloadActionKind = "pause" | "resume" | "prioritize" | "open_platform";
export type SizeSource = "manifest" | "measured" | "unknown";
export type PlatformActionStatus = "opened_platform" | "completed";
export type PlatformTarget = "steam" | "epic" | "xbox" | "library";

export interface DownloadAction {
  kind: DownloadActionKind;
  gameId?: string;
}

export interface DownloadControl {
  kind: DownloadActionKind;
  available: boolean;
  reason: string | null;
}

export interface DownloadsSnapshot {
  items: DownloadView[];
  observedAt: string;
  controls: DownloadControl[];
}

export interface StorageDrive {
  id: string;
  label: string;
  totalBytes: number | null;
  freeBytes: number | null;
  gamesBytes: number | null;
  otherBytes: number | null;
  unavailableReason: string | null;
}

export interface StorageGame {
  gameId: string;
  driveId: string | null;
  sizeBytes: number | null;
  sizeSource: SizeSource;
  unavailableReason: string | null;
}

export interface StorageSummary {
  drives: StorageDrive[];
  games: StorageGame[];
}

export interface PlatformActionResult {
  status: PlatformActionStatus;
  target: PlatformTarget;
}

export interface DownloadsProgressEvent {
  rev: number;
}

// ---- Events ----

export interface StateChangedEvent {
  rev: number;
  patch: AppStatePatch;
  invalidatedDomains?: InvalidatedDomain[];
}

export interface NavigationRequestedEvent {
  navId: string;
  target: NavigationTarget;
}

export interface PrepareSuspendEvent {
  epoch: number;
}

export type GamepadActionPayload = GamepadActionEvent & { rev: number };

export interface LibraryChangedEvent {
  rev: number;
  diagnostics: DiagnosticView[];
}

export interface TrophiesUnlockedEvent {
  rev: number;
  gameId: string;
  apiNames: string[];
  platinum: boolean;
  tier?: TrophyDisplayTier;
  trophyName?: string | null;
  platform?: AccountProvider;
  title?: string | null;
  cover?: MediaUrl | null;
  platinumAt?: string | null;
  totalTrophies?: number;
  tierCounts?: { gold: number; silver: number; bronze: number };
}

export interface NotificationsPushedEvent {
  rev: number;
  notice: NoticeView;
  toast: boolean;
}

export type PerfSamplePayload = PerfSample & { rev: number };

// ---- Runtime Detection & Media URL Conversion ----

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getPreviewParams(): PreviewParams {
  if (isTauriRuntime() || typeof window === "undefined") {
    return { screen: null, mediaState: null, mediaCard: null, skipBoot: false };
  }
  const params = new URLSearchParams(window.location.search);
  const screen = params.get("screen");
  const rawState = params.get("mediaState");
  const mediaState =
    rawState === "s1" ||
    rawState === "s2" ||
    rawState === "s3-not-found" ||
    rawState === "s3-timeout" ||
    rawState === "s3-unresponsive" ||
    rawState === "s3-crashed"
      ? rawState
      : null;
  const mediaCard = params.get("mediaCard");
  const skipBoot = Boolean(screen) || params.get("skipBoot") === "1" || params.get("boot") === "skip";
  return { screen, mediaState, mediaCard, skipBoot };
}

function makePreviewTodayIso(hour: number, minute: number): string {
  const d = new Date();
  d.setHours(hour, minute, 0, 0);
  return d.toISOString();
}

let previewPlugins: PluginView[] = [
  {
    id: "embyview",
    name: "EmbyView",
    description: "客厅全屏 Emby 客户端，支持手柄直控、115 直连与外挂字幕。",
    version: "1.0.0",
    capabilities: ["media_launcher"],
    enabled: true,
    available: true,
    availabilityReason: null,
    requiresApiKey: false,
    hasApiKey: false,
    apiKeyMask: null,
    binaryPath: null,
    resolvedBinaryPath: "C:\\Users\\Sofa\\AppData\\Local\\Programs\\EmbyView\\EmbyView.exe",
    serviceUrl: null,
    lastOpenedAt: makePreviewTodayIso(20, 31),
    accentColor: "#d97757",
    icon: "play",
    category: "影视",
    order: 1,
    lastError: null,
  },
  {
    id: "emby-web",
    name: "Emby 网页",
    description: "使用浏览器打开家庭 Emby 网页端。",
    version: "1.0.0",
    capabilities: ["media_web"],
    enabled: true,
    available: true,
    availabilityReason: null,
    requiresApiKey: false,
    hasApiKey: false,
    apiKeyMask: null,
    binaryPath: null,
    resolvedBinaryPath: null,
    serviceUrl: "http://192.168.1.10:8096",
    lastOpenedAt: null,
    accentColor: "#3f8f3a",
    icon: "globe",
    category: "影视",
    order: 2,
    lastError: null,
  },
];

let cachedWindowKind: WindowKind | null = null;

export function getWindowKind(): WindowKind {
  if (cachedWindowKind) return cachedWindowKind;
  if (isTauriRuntime()) {
    try {
      cachedWindowKind = getCurrentWindow().label === "overlay" ? "overlay" : "main";
      return cachedWindowKind;
    } catch {
      cachedWindowKind = "main";
      return cachedWindowKind;
    }
  }
  const params = typeof window !== "undefined" ? new URLSearchParams(window.location.search) : null;
  cachedWindowKind = params?.get("window") === "overlay" ? "overlay" : "main";
  return cachedWindowKind;
}

const MS_MEDIA_PREFIX = "ms-media://localhost/";

export function resolveMediaUrl(url: MediaUrl | null | undefined): string | null {
  if (!url) return null;
  if (url.startsWith(MS_MEDIA_PREFIX)) {
    const mediaId = url.slice(MS_MEDIA_PREFIX.length);
    if (!mediaId) return null;
    if (isTauriRuntime()) {
      return convertFileSrc(mediaId, "ms-media");
    }
    return `http://ms-media.localhost/${mediaId}`;
  }
  return url;
}

// ---- Error Normalization ----

const ACL_DENY_RE = /not allowed|permission|denied|forbidden|acl|unauthorized/i;

export function normalizeIpcError(err: unknown): IpcError {
  if (
    typeof err === "object" &&
    err !== null &&
    typeof (err as IpcError).code === "string" &&
    typeof (err as IpcError).message === "string"
  ) {
    return {
      code: (err as IpcError).code,
      message: (err as IpcError).message,
      retryable: Boolean((err as IpcError).retryable),
    };
  }
  const message =
    typeof err === "string"
      ? err
      : err instanceof Error
        ? err.message
        : "操作失败";
  if (ACL_DENY_RE.test(message)) {
    return { code: "forbidden", message, retryable: false };
  }
  return { code: "unknown", message: message || "操作失败", retryable: false };
}

async function call<T>(
  cmd: string,
  args?: Record<string, unknown>,
  opts?: InvokeOptions,
): Promise<T> {
  if (!isTauriRuntime()) {
    const err: IpcError = {
      code: "unsupported",
      message: `非 Tauri 预览环境无法调用 ${cmd}`,
      retryable: false,
    };
    if (!opts?.silent) toast.push({ kind: "error", title: "预览模式", body: err.message });
    throw err;
  }
  try {
    return await invoke<T>(cmd, args ?? {});
  } catch (raw) {
    const err = normalizeIpcError(raw);
    if (!opts?.silent) {
      toast.push({
        kind: "error",
        title: err.code === "forbidden" ? "无权限执行该操作" : "操作失败",
        body: err.message,
      });
    }
    throw err;
  }
}

// ---- P0 IPC Commands ----

export const api = {
  getAppSnapshot: () => call<AppSnapshot>("get_app_snapshot", undefined, { silent: true }),

  // Library & Collections
  libraryRefresh: () => call<Read<LibraryRefreshResult>>("library_refresh"),
  libraryToggleFavorite: (gameId: string) => call<Commit>("library_toggle_favorite", { gameId }),
  librarySetHidden: (gameId: string, hidden: boolean) =>
    call<Commit>("library_set_hidden", { gameId, hidden }),
  collectionsUpsert: (collection: { id?: string; name: string }) =>
    call<Read<CollectionView>>("collections_upsert", { collection }),
  collectionsDelete: (collectionId: string) =>
    call<Commit>("collections_delete", { collectionId }),
  collectionsAssign: (collectionId: string, gameIds: string[]) =>
    call<Commit>("collections_assign", { collectionId, gameIds }),
  localScanFolder: (dir: string) => call<Read<LocalScanResult>>("local_scan_folder", { dir }),
  localBrowseDir: (dir?: string, cursor?: string) =>
    call<Read<DirectoryPage>>("local_browse_dir", {
      ...(dir !== undefined ? { dir } : {}),
      ...(cursor !== undefined ? { cursor } : {}),
    }),
  localAddGames: (items: LocalGameInput[]) =>
    call<Read<{ gameIds: string[] }>>("local_add_games", { items }),

  // Session, Presentation & Window
  sessionLaunchGame: (gameId: string) => call<Read<LaunchResult>>("session_launch_game", { gameId }),
  sessionFocusGame: () => call<Read<FocusResult>>("session_focus_game"),
  sessionCloseGame: (sessionId: string, force: boolean) =>
    call<Read<CloseResult>>("session_close_game", { sessionId, force }),
  sessionOpenPlatformOverlay: (kind: OverlayKind) =>
    call<Commit>("session_open_platform_overlay", { kind }),
  presentationSetMode: (mode: PresentationMode) =>
    call<Commit>("presentation_set_mode", { mode }),
  presentationDismissCelebration: () => call<Commit>("presentation_dismiss_celebration"),
  navigationOpenScreen: (target: NavigationTarget) =>
    call<Commit>("navigation_open_screen", { target }),
  windowSuspendAck: (epoch: number) =>
    call<Commit>("window_suspend_ack", { epoch }, { silent: true }),
  windowReadyAck: (window: WindowKind) =>
    call<Commit>("window_ready_ack", { window }, { silent: true }),

  // Display, Audio, Gamepad, Settings, Recovery & Notes
  displayListCapabilities: (opts?: InvokeOptions) =>
    call<Read<DisplayCapabilities>>("display_list_capabilities", undefined, opts),
  displayApply: (req: DisplayRequest, opts?: InvokeOptions) =>
    call<Read<DisplayApplyResult>>("display_apply", { req }, opts),
  audioListDevices: (opts?: InvokeOptions) =>
    call<Read<AudioDevicesView>>("audio_list_devices", undefined, opts),
  audioSetOutput: (deviceId: string, opts?: InvokeOptions) =>
    call<Commit>("audio_set_output", { deviceId }, opts),
  audioSetVolume: (scalar: number, mono: boolean, opts?: InvokeOptions) =>
    call<Commit>("audio_set_volume", { scalar, mono }, opts),
  gamepadTestRumble: (deviceId: string, strength: number, opts?: InvokeOptions) =>
    call<Commit>("gamepad_test_rumble", { deviceId, strength }, opts),
  settingsUpdate: (patch: SettingsPatch, opts?: InvokeOptions) =>
    call<Commit>("settings_update", { patch }, opts),
  bootMediaImport: (kind: "video" | "image", opts?: InvokeOptions) =>
    call<Read<BootMediaView | null>>("boot_media_import", { kind }, opts),
  bootMediaReset: (opts?: InvokeOptions) =>
    call<Commit>("boot_media_reset", undefined, opts),
  notesGet: (gameId: string, opts?: InvokeOptions) =>
    call<Read<string>>("notes_get", { gameId }, opts),
  notesSave: (gameId: string, content: string, opts?: InvokeOptions) =>
    call<Commit>("notes_save", { gameId, content }, opts),
  systemRecoveryGet: (opts?: InvokeOptions) =>
    call<Read<RecoveryView>>("system_recovery_get", undefined, opts),
  systemRecoveryRetry: (opts?: InvokeOptions) =>
    call<Read<RecoveryView>>("system_recovery_retry", undefined, opts),

  // Power & OS Settings
  powerAction: (kind: PowerKind, confirmToken?: string) =>
    call<Read<PowerResult>>("power_action", {
      kind,
      ...(confirmToken !== undefined ? { confirmToken } : {}),
    }),
  systemOpenOsSettings: (target: OsSettingsTarget) =>
    call<Commit>("system_open_os_settings", { target }),
  systemOpenExternalUrl: (target: ExternalLinkTarget) =>
    call<Commit>("system_open_external_url", { target }),

  // Game News, Updates & DLC
  gamesGetNews: (
    gameId: string,
    forceRefresh = false,
    opts?: InvokeOptions,
  ): Promise<Read<GameNewsView>> =>
    call<Read<GameNewsView>>("games_get_news", { gameId, forceRefresh }, opts),
  gamesGetDlc: (
    gameId: string,
    forceRefresh = false,
    opts?: InvokeOptions,
  ): Promise<Read<GameDlcView>> =>
    call<Read<GameDlcView>>("games_get_dlc", { gameId, forceRefresh }, opts),
  gamesOpenSteamStore: (appId: string, opts?: InvokeOptions): Promise<void> =>
    call<void>("games_open_steam_store", { appId }, opts),

  // Trophies, Cabinet & Archive (Stage 5 W5.1)
  trophiesGetGame: (gameId: string, opts?: { silent?: boolean }) =>
    call<Read<TrophySetView>>("trophies_get_game", { gameId }, opts),
  trophiesRefresh: (gameId: string) =>
    call<Read<TrophySetView>>("trophies_refresh", { gameId }),
  trophiesGetCabinet: () => call<Read<CabinetView>>("trophies_get_cabinet"),
  trophiesGetArchive: (gameId: string, opts?: { silent?: boolean }) =>
    call<Read<ArchiveView>>("trophies_get_archive", { gameId }, opts),
  trophiesPreviewPlatinum: (gameId: string) =>
    call<Commit>("trophies_preview_platinum", { gameId }),

  // Notifications, Downloads & Storage (Stage 5 W5.2)
  notificationsList: (opts?: { silent?: boolean }) =>
    call<Read<NoticeView[]>>("notifications_list", undefined, opts),
  notificationsMarkRead: (id?: string) =>
    call<Commit>("notifications_mark_read", id !== undefined ? { id } : {}),
  notificationsClearRead: () => call<Commit>("notifications_clear_read"),
  downloadsGetSnapshot: (opts?: { silent?: boolean }) =>
    call<Read<DownloadsSnapshot>>("downloads_get_snapshot", undefined, opts),
  downloadsControl: (action: DownloadAction) =>
    call<Read<PlatformActionResult>>("downloads_control", { action }),
  storageGetSummary: (opts?: { silent?: boolean }) =>
    call<Read<StorageSummary>>("storage_get_summary", undefined, opts),
  storageUninstall: (gameId: string) =>
    call<Read<PlatformActionResult>>("storage_uninstall", { gameId }),

  // Game Config, Perf Overlay & Captures (Stage 5 W5.3)
  gameConfigGet: (gameId: string, opts?: InvokeOptions) =>
    call<Read<GameConfigView>>("game_config_get", { gameId }, opts),
  gameConfigSave: (gameId: string, cfg: GameConfig, opts?: InvokeOptions) =>
    call<Commit>("game_config_save", { gameId, cfg }, opts),
  perfSetLevel: (level: PerfLevel, opts?: InvokeOptions) =>
    call<Commit>("perf_set_level", { level }, opts),
  capturesList: (gameId?: string, opts?: { silent?: boolean }) =>
    call<Read<CaptureView[]>>("captures_list", gameId !== undefined ? { gameId } : {}, opts),
  capturesTakeScreenshot: () => call<Read<CaptureView>>("captures_take_screenshot"),
  capturesSetHomeWallpaper: (id: string) => call<Commit>("captures_set_home_wallpaper", { id }),
  capturesSetGameBackground: (id: string, gameId: string) =>
    call<Commit>("captures_set_game_background", { id, gameId }),
  capturesDelete: (id: string) => call<Commit>("captures_delete", { id }),
  capturesImportWallpaper: (gameId?: string): Promise<Read<CaptureView | null>> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ rev: snapshot.rev, data: null });
    }
    return call<Read<CaptureView | null>>("captures_import_wallpaper", { gameId: gameId ?? null });
  },
  capturesAdoptGameWallpaper: (
    gameId: string,
    wallpaperUrl: string,
    setAsBackground: boolean,
    addToHome: boolean,
  ): Promise<Read<CaptureView>> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({
        rev: snapshot.rev,
        data: {
          id: `mock-wp-${Date.now()}`,
          gameId,
          capturedAt: new Date().toISOString(),
          image: wallpaperUrl,
          thumbnail: wallpaperUrl,
          width: 1920,
          height: 1080,
          isNew: true,
        },
      });
    }
    return call<Read<CaptureView>>("captures_adopt_game_wallpaper", {
      gameId,
      wallpaperUrl,
      setAsBackground,
      addToHome,
    });
  },
  syncGetStatus: async (opts?: { silent?: boolean }): Promise<Read<SyncStatusView>> => {
    if (!isTauriRuntime()) {
      return { rev: snapshot.rev, data: syncStatus };
    }
    const res = await call<Read<SyncStatusView>>("sync_get_status", undefined, opts);
    updateSyncStatus(res.data, false);
    return res;
  },

  // Steam Local Accounts & Network Quick Switch
  steamListLocalAccounts: (opts?: { silent?: boolean }) =>
    call<Read<SteamLocalAccountView[]>>("steam_list_local_accounts", undefined, opts),
  networkGetStatus: (opts?: { silent?: boolean }) =>
    call<Read<NetworkStatusView>>("network_get_status", undefined, opts),
  networkScanWifi: () => call<Read<NetworkStatusView>>("network_scan_wifi"),
  networkConnectWifi: (ssid: string, password: string | null) =>
    call<Read<NetworkStatusView>>("network_connect_wifi", { ssid, password }),
  networkDisconnectWifi: () => call<Read<NetworkStatusView>>("network_disconnect_wifi"),
  networkSetProxy: (enabled: boolean, server: string | null) =>
    call<Read<NetworkStatusView>>("network_set_proxy", { enabled, server }),

  // Media Plugins & Unified Account Center (Phase 1)
  pluginsList: (opts?: { silent?: boolean }): Promise<Read<PluginView[]>> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ rev: snapshot.rev, data: previewPlugins.map((p) => ({ ...p })) });
    }
    return call<Read<PluginView[]>>("plugins_list", undefined, opts);
  },
  pluginsSetEnabled: (id: string, enabled: boolean): Promise<Read<PluginView>> => {
    if (!isTauriRuntime()) {
      previewPlugins = previewPlugins.map((p) => (p.id === id ? { ...p, enabled } : p));
      const found = previewPlugins.find((p) => p.id === id) ?? previewPlugins[0];
      notifyDomains(["plugins"]);
      return Promise.resolve({ rev: snapshot.rev, data: { ...found } });
    }
    return call<Read<PluginView>>("plugins_set_enabled", { id, enabled });
  },
  pluginsUpdateConfig: (
    id: string,
    cfg: { apiKey?: string | null; binaryPath?: string | null; serviceUrl?: string | null },
  ): Promise<Read<PluginView>> => {
    if (!isTauriRuntime()) {
      previewPlugins = previewPlugins.map((p) => {
        if (p.id !== id) return p;
        const nextBinary = cfg.binaryPath !== undefined ? cfg.binaryPath : p.binaryPath;
        const nextUrl = cfg.serviceUrl !== undefined ? cfg.serviceUrl : p.serviceUrl;
        return {
          ...p,
          binaryPath: nextBinary,
          resolvedBinaryPath: nextBinary ?? p.resolvedBinaryPath,
          serviceUrl: nextUrl,
        };
      });
      const found = previewPlugins.find((p) => p.id === id) ?? previewPlugins[0];
      notifyDomains(["plugins"]);
      return Promise.resolve({ rev: snapshot.rev, data: { ...found } });
    }
    return call<Read<PluginView>>("plugins_update_config", { id, ...cfg });
  },
  pluginsRunMediaSync: (gameId?: string | null) =>
    call<Commit>("plugins_run_media_sync", { gameId: gameId ?? null }),

  // External Media Launcher Handoff (Stage 1)
  mediaPluginLaunch: async (id: string, opts?: InvokeOptions): Promise<MediaLaunchSnapshot> => {
    if (!isTauriRuntime()) {
      const nowIso = new Date().toISOString();
      previewPlugins = previewPlugins.map((p) => (p.id === id ? { ...p, lastOpenedAt: nowIso } : p));
      notifyDomains(["plugins"]);
      const next: MediaLaunchSnapshot =
        id === "emby-web"
          ? { phase: "idle", pluginId: id, spawnedByUs: false, exitCode: null }
          : { phase: "launching", pluginId: id, spawnedByUs: true, exitCode: null };
      updateMediaLaunchState(next);
      return next;
    }
    const res = await call<MediaLaunchSnapshot>("media_plugin_launch", { id }, opts);
    updateMediaLaunchState(res);
    return res;
  },
  mediaPluginWaitMore: async (opts?: InvokeOptions): Promise<MediaLaunchSnapshot> => {
    if (!isTauriRuntime()) {
      const next: MediaLaunchSnapshot = {
        phase: "launching",
        pluginId: mediaLaunchState.pluginId ?? "embyview",
        spawnedByUs: mediaLaunchState.spawnedByUs,
        exitCode: null,
      };
      updateMediaLaunchState(next);
      return next;
    }
    const res = await call<MediaLaunchSnapshot>("media_plugin_wait_more", undefined, opts);
    updateMediaLaunchState(res);
    return res;
  },
  mediaPluginCancel: async (opts?: InvokeOptions): Promise<MediaLaunchSnapshot> => {
    if (!isTauriRuntime()) {
      const next: MediaLaunchSnapshot = {
        phase: "idle",
        pluginId: null,
        spawnedByUs: false,
        exitCode: null,
      };
      updateMediaLaunchState(next);
      return next;
    }
    const res = await call<MediaLaunchSnapshot>("media_plugin_cancel", undefined, opts);
    updateMediaLaunchState(res);
    return res;
  },
  mediaPluginAckExit: async (opts?: InvokeOptions): Promise<MediaLaunchSnapshot> => {
    if (!isTauriRuntime()) {
      const next: MediaLaunchSnapshot = {
        phase: "idle",
        pluginId: null,
        spawnedByUs: false,
        exitCode: null,
      };
      updateMediaLaunchState(next);
      return next;
    }
    const res = await call<MediaLaunchSnapshot>("media_plugin_ack_exit", undefined, opts);
    updateMediaLaunchState(res);
    return res;
  },
  mediaPluginState: async (opts?: InvokeOptions): Promise<MediaLaunchSnapshot> => {
    if (!isTauriRuntime()) {
      return mediaLaunchState;
    }
    const res = await call<MediaLaunchSnapshot>("media_plugin_state", undefined, opts);
    updateMediaLaunchState(res);
    return res;
  },
  mediaPluginRediscover: (id: string, opts?: InvokeOptions): Promise<Read<PluginView>> => {
    if (!isTauriRuntime()) {
      const found = previewPlugins.find((p) => p.id === id) ?? previewPlugins[0];
      notifyDomains(["plugins"]);
      return Promise.resolve({ rev: snapshot.rev, data: { ...found } });
    }
    return call<Read<PluginView>>("media_plugin_rediscover", { id }, opts);
  },
  accountsList: (opts?: { silent?: boolean }) =>
    call<Read<AccountView[]>>("accounts_list", undefined, opts),
  accountsBeginLogin: (provider: AccountProvider) =>
    call<Commit>("accounts_begin_login", { provider }),
  accountsSubmitPsnNpsso: (input: string) =>
    call<Commit>("accounts_submit_psn_npsso", { input }),
  accountsDisconnect: (provider: AccountProvider) =>
    call<Commit>("accounts_disconnect", { provider }),
  accountsSync: (provider: AccountProvider) =>
    call<Commit>("accounts_sync", { provider }),
  accountsImportAvatar: (): Promise<Read<boolean>> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ rev: snapshot.rev, data: false });
    }
    return call<Read<boolean>>("accounts_import_avatar");
  },
  accountsResetAvatar: (): Promise<Commit> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ rev: snapshot.rev });
    }
    return call<Commit>("accounts_reset_avatar");
  },
};

// ---- Authoritative Store & Rev Synchronization ----

export const DEFAULT_SETTINGS: SettingsView = {
  language: "zh-CN",
  preset: "ps5",
  motion: "soft",
  focusSweep: true,
  particles: true,
  trailerAutoplay: true,
  trailerDelay: 2.5,
  immersiveUi: true,
  trailerAudio: true,
  sound: true,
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
  homeBg: "trailer",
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
  setupComplete: false,
  scanSteam: true,
  autoStartSteam: true,
  scanEpic: true,
  scanXbox: true,
  enableSdlGamepad: true,
  autoSyncOwnedSteam: true,
  steamId64: null,
  hasSteamApiKey: false,
  steamApiKeyMask: null,
  appProxyMode: "system",
  appProxyUrl: null,
  bootMode: "builtin",
  bootMediaUrl: null,
  bootMediaKind: null,
  bootMediaName: null,
  bootMediaMissing: false,
};

const EMPTY_SNAPSHOT: AppSnapshot = {
  rev: 0,
  presentationMode: "lobby",
  session: {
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
  games: [],
  collections: [],
  hiddenIds: [],
  settings: DEFAULT_SETTINGS,
  controllers: [],
  downloads: [],
  unreadNoticeCount: 0,
  online: true,
};

export const EMPTY_SYNC_TASK: SyncTaskStatus = {
  running: false,
  phase: null,
  current: 0,
  total: 0,
  succeeded: 0,
  failed: 0,
  currentGame: null,
  lastError: null,
  updatedAt: null,
};

export const EMPTY_SYNC_STATUS: SyncStatusView = {
  account: EMPTY_SYNC_TASK,
  media: EMPTY_SYNC_TASK,
};

export interface BridgeInitState {
  status: "loading" | "ready" | "error";
  error: string | null;
}

export const EMPTY_MEDIA_LAUNCH: MediaLaunchSnapshot = {
  phase: "idle",
  pluginId: null,
  spawnedByUs: false,
  exitCode: null,
};

let snapshot: AppSnapshot = EMPTY_SNAPSHOT;
let syncStatus: SyncStatusView = EMPTY_SYNC_STATUS;
let mediaLaunchState: MediaLaunchSnapshot = EMPTY_MEDIA_LAUNCH;
let bridgeReady = false;
let bridgeInitState: BridgeInitState = { status: "loading", error: null };
let initialized = false;
let resyncPromise: Promise<void> | null = null;
let resyncQueued = false;
let pendingStateEvents: StateChangedEvent[] = [];
const unlisteners: UnlistenFn[] = [];

const storeSubs = new Set<() => void>();
const syncStoreSubs = new Set<() => void>();
const syncProgressSubs = new Set<(status: SyncStatusView) => void>();
const mediaLaunchStoreSubs = new Set<() => void>();
const mediaLaunchEventSubs = new Set<(state: MediaLaunchSnapshot) => void>();

function updateMediaLaunchState(next: MediaLaunchSnapshot, notifyEventSubs = true) {
  if (
    mediaLaunchState.phase === next.phase &&
    mediaLaunchState.pluginId === next.pluginId &&
    mediaLaunchState.spawnedByUs === next.spawnedByUs &&
    mediaLaunchState.exitCode === next.exitCode
  ) {
    return;
  }
  mediaLaunchState = next;
  mediaLaunchStoreSubs.forEach((cb) => cb());
  if (notifyEventSubs) {
    mediaLaunchEventSubs.forEach((cb) => cb(next));
  }
}

function updateSyncStatus(next: SyncStatusView, notifyEventSubs: boolean) {
  syncStatus = next;
  syncStoreSubs.forEach((cb) => cb());
  if (notifyEventSubs) {
    syncProgressSubs.forEach((cb) => cb(next));
  }
}
const suspendSubs = new Set<() => void>();
const inputResetSubs = new Set<() => void>();
const gamepadSubs = new Set<(ev: GamepadActionPayload) => void>();
const navSubs = new Set<(target: NavigationTarget, navId: string) => void>();
const trophySubs = new Set<(ev: TrophiesUnlockedEvent) => void>();
const noticeSubs = new Set<(ev: NotificationsPushedEvent) => void>();
const downloadsSubs = new Set<(ev: DownloadsProgressEvent) => void>();
const libraryDiagSubs = new Set<(ev: LibraryChangedEvent) => void>();
const perfSubs = new Set<(ev: PerfSamplePayload) => void>();
const newsImagesSubs = new Set<(gameId: string) => void>();
const dlcImagesSubs = new Set<(gameId: string) => void>();
const domainSubs = new Map<InvalidatedDomain, Set<() => void>>();

let pendingNav: NavigationRequestedEvent | null = null;

// Bounded TTL deduplication for display-intent events (not dropped by snapshot.rev).
const INTENT_TTL_MS = 60_000;
const seenIntents = new Map<string, number>();

function acceptIntent(key: string): boolean {
  const now = Date.now();
  for (const [k, exp] of seenIntents) {
    if (exp <= now) seenIntents.delete(k);
  }
  const existing = seenIntents.get(key);
  if (existing !== undefined && existing > now) return false;
  seenIntents.set(key, now + INTENT_TTL_MS);
  return true;
}

function notifyStore() {
  storeSubs.forEach((cb) => cb());
}

function notifyDomains(domains?: InvalidatedDomain[]) {
  if (!domains?.length) return;
  for (const d of domains) {
    domainSubs.get(d)?.forEach((cb) => cb());
  }
}

function applyStateChanged(ev: StateChangedEvent) {
  if (ev.rev <= snapshot.rev) return;
  if (ev.rev > snapshot.rev + 1) {
    void requestResync(false);
    return;
  }
  const prevOnline = snapshot.online;
  snapshot = { ...snapshot, ...ev.patch, rev: ev.rev };
  notifyStore();
  notifyDomains(ev.invalidatedDomains);
  if (ev.patch.online !== undefined && ev.patch.online !== prevOnline) {
    toast.push({
      kind: "info",
      title: ev.patch.online ? "网络已恢复" : "网络已断开",
      body: ev.patch.online ? "在线服务与成就同步已恢复" : "当前处于离线状态",
    });
  }
}

function drainPendingEvents() {
  if (pendingStateEvents.length === 0) return;
  const queued = pendingStateEvents.sort((a, b) => a.rev - b.rev);
  pendingStateEvents = [];
  for (const ev of queued) {
    if (ev.rev <= snapshot.rev) continue;
    if (ev.rev > snapshot.rev + 1) {
      void requestResync(false);
      return;
    }
    applyStateChanged(ev);
  }
}

async function requestResync(sendReadyAck: boolean): Promise<void> {
  if (!isTauriRuntime()) {
    const pv = getPreviewParams();
    if (pv.screen || pv.skipBoot) {
      snapshot = {
        ...snapshot,
        settings: { ...snapshot.settings, setupComplete: true },
        controllers: [
          {
            deviceId: "preview-pad-1",
            playerSlot: 1,
            name: "DualSense Wireless Controller",
            transport: "bluetooth",
            transportDiagnostic: null,
            battery: { kind: "percent", value: 84 },
            connected: true,
          },
        ],
      };
    }
    if (pv.mediaState === "s2") {
      updateMediaLaunchState(
        { phase: "launching", pluginId: "embyview", spawnedByUs: true, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-not-found") {
      updateMediaLaunchState(
        { phase: "not_found", pluginId: "embyview", spawnedByUs: false, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-timeout" || pv.mediaState === "s3-unresponsive") {
      updateMediaLaunchState(
        { phase: "unresponsive", pluginId: "embyview", spawnedByUs: true, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-crashed") {
      updateMediaLaunchState(
        { phase: "crashed", pluginId: "embyview", spawnedByUs: true, exitCode: 1 },
        false,
      );
    }
    bridgeReady = true;
    bridgeInitState = { status: "ready", error: null };
    notifyStore();
    return;
  }
  if (resyncPromise) {
    resyncQueued = true;
    return resyncPromise;
  }
  if (!bridgeReady) {
    bridgeInitState = { status: "loading", error: null };
    notifyStore();
  }
  const run = async () => {
    try {
      const next = await api.getAppSnapshot();
      snapshot = next;
      bridgeReady = true;
      bridgeInitState = { status: "ready", error: null };
      notifyStore();
      drainPendingEvents();
      if (sendReadyAck) {
        await api.windowReadyAck(getWindowKind()).catch(() => {});
      }
    } catch (raw) {
      if (!bridgeReady) {
        const err = normalizeIpcError(raw);
        bridgeInitState = {
          status: "error",
          error: err.message || "无法连接主机后台服务，请重试初始化",
        };
        notifyStore();
      }
    } finally {
      resyncPromise = null;
      if (resyncQueued) {
        resyncQueued = false;
        void requestResync(sendReadyAck);
      } else if (bridgeReady) {
        drainPendingEvents();
      }
    }
  };
  resyncPromise = run();
  return resyncPromise;
}

export async function retryBridgeInit(): Promise<void> {
  await requestResync(true);
  void api.mediaPluginState({ silent: true }).catch(() => {});
}

export async function initBridge(): Promise<void> {
  if (initialized) return;
  initialized = true;

  if (!isTauriRuntime()) {
    const pv = getPreviewParams();
    if (pv.screen || pv.skipBoot) {
      snapshot = {
        ...snapshot,
        settings: { ...snapshot.settings, setupComplete: true },
        controllers: [
          {
            deviceId: "preview-pad-1",
            playerSlot: 1,
            name: "DualSense Wireless Controller",
            transport: "bluetooth",
            transportDiagnostic: null,
            battery: { kind: "percent", value: 84 },
            connected: true,
          },
        ],
      };
    }
    if (pv.mediaState === "s2") {
      updateMediaLaunchState(
        { phase: "launching", pluginId: "embyview", spawnedByUs: true, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-not-found") {
      updateMediaLaunchState(
        { phase: "not_found", pluginId: "embyview", spawnedByUs: false, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-timeout" || pv.mediaState === "s3-unresponsive") {
      updateMediaLaunchState(
        { phase: "unresponsive", pluginId: "embyview", spawnedByUs: true, exitCode: null },
        false,
      );
    } else if (pv.mediaState === "s3-crashed") {
      updateMediaLaunchState(
        { phase: "crashed", pluginId: "embyview", spawnedByUs: true, exitCode: 1 },
        false,
      );
    }
    bridgeReady = true;
    bridgeInitState = { status: "ready", error: null };
    notifyStore();
    return;
  }

  // Register ALL event listeners BEFORE fetching initial snapshot.
  const regs: Promise<UnlistenFn>[] = [
    listen<StateChangedEvent>("app:state_changed", (e) => {
      if (!bridgeReady || resyncPromise) {
        pendingStateEvents.push(e.payload);
        return;
      }
      applyStateChanged(e.payload);
    }),
    listen<PrepareSuspendEvent>("window:prepare_suspend", (e) => {
      sound.suspend();
      suspendSubs.forEach((cb) => {
        try {
          cb();
        } catch {
          // Never block suspend ack on a media callback error.
        }
      });
      void api.windowSuspendAck(e.payload.epoch).catch(() => {});
    }),
    listen<Commit>("power:resumed", () => {
      inputResetSubs.forEach((cb) => cb());
      void requestResync(true);
    }),
    listen<GamepadActionPayload>("gamepad:action", (e) => {
      gamepadSubs.forEach((cb) => cb(e.payload));
    }),
    listen<NavigationRequestedEvent>("navigation:requested", (e) => {
      if (!acceptIntent(`nav:${e.payload.navId}`)) return;
      if (navSubs.size === 0) {
        pendingNav = e.payload;
        return;
      }
      navSubs.forEach((cb) => cb(e.payload.target, e.payload.navId));
    }),
    listen<NotificationsPushedEvent>("notifications:pushed", (e) => {
      if (!acceptIntent(`notice:${e.payload.notice.id}`)) return;
      if (e.payload.toast && (e.payload.notice.kind !== "trophy" || !snapshot.settings.platinumCelebrate)) {
        toast.push({
          kind: "info",
          title: e.payload.notice.title,
          body: e.payload.notice.body ?? undefined,
        });
      }
      noticeSubs.forEach((cb) => cb(e.payload));
    }),
    listen<DownloadsProgressEvent>("downloads:progress", (e) => {
      downloadsSubs.forEach((cb) => cb(e.payload));
    }),
    listen<TrophiesUnlockedEvent>("trophies:unlocked", (e) => {
      const isPreview = e.payload.platinum && e.payload.apiNames.length === 0;
      if (!isPreview) {
        const key = `trophy:${e.payload.gameId}:${e.payload.apiNames.join(",")}:${e.payload.platinum ? 1 : 0}`;
        if (!acceptIntent(key)) return;
      }
      if (!e.payload.platinum && e.payload.apiNames.length > 0 && snapshot.settings.notifyTrophy) {
        const game = snapshot.games.find((g) => g.id === e.payload.gameId);
        const tier: TrophyDisplayTier = e.payload.tier ?? "bronze";
        const singleName = e.payload.apiNames.length === 1 ? e.payload.trophyName?.trim() : null;
        sound.unlock();
        sfx.trophy(tier);
        toast.push({
          kind: "trophy",
          title: singleName || game?.title || "解锁新奖杯",
          body: singleName
            ? game?.title ?? "已解锁新奖杯"
            : `已解锁 ${e.payload.apiNames.length} 个奖杯`,
          tier,
          icon: game?.media.cover ?? null,
        });
      }
      trophySubs.forEach((cb) => cb(e.payload));
    }),
    listen<LibraryChangedEvent>("library:changed", (e) => {
      libraryDiagSubs.forEach((cb) => cb(e.payload));
    }),
    listen<PerfSamplePayload>("perf:sample", (e) => {
      perfSubs.forEach((cb) => cb(e.payload));
    }),
    listen<SyncStatusView>("sync:progress", (e) => {
      updateSyncStatus(e.payload, true);
    }),
    listen<string>("news:images-ready", (e) => {
      if (typeof e.payload === "string") {
        newsImagesSubs.forEach((cb) => cb(e.payload));
      }
    }),
    listen<string>("dlc:images-ready", (e) => {
      if (typeof e.payload === "string") {
        dlcImagesSubs.forEach((cb) => cb(e.payload));
      }
    }),
    listen<MediaLaunchSnapshot>("media-launch-state", (e) => {
      updateMediaLaunchState(e.payload, true);
    }),
    listen<{ message: string }>("window:diagnostic", (e) => {
      if (e.payload?.message) {
        toast.push({ kind: "error", title: "系统提示", body: e.payload.message });
      }
    }),
  ];

  const resolved = await Promise.all(regs);
  unlisteners.push(...resolved);

  let wasHidden = document.visibilityState === "hidden";
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
      wasHidden = true;
    } else if (wasHidden) {
      wasHidden = false;
      void requestResync(true);
    }
  });

  await requestResync(true);
  void api.mediaPluginState({ silent: true }).catch(() => {});
}

// ---- Subscriptions & React Hooks ----

export function getSnapshot(): AppSnapshot {
  return snapshot;
}

export function useAppSnapshot(): AppSnapshot {
  return useSyncExternalStore(
    (cb) => {
      storeSubs.add(cb);
      return () => storeSubs.delete(cb);
    },
    () => snapshot,
  );
}

export function useBridgeReady(): boolean {
  return useSyncExternalStore(
    (cb) => {
      storeSubs.add(cb);
      return () => storeSubs.delete(cb);
    },
    () => bridgeReady,
  );
}

export function useBridgeInitState(): BridgeInitState {
  return useSyncExternalStore(
    (cb) => {
      storeSubs.add(cb);
      return () => storeSubs.delete(cb);
    },
    () => bridgeInitState,
  );
}

export function useWindowKind(): WindowKind {
  return getWindowKind();
}

export function onPrepareSuspend(fn: () => void): () => void {
  suspendSubs.add(fn);
  return () => {
    suspendSubs.delete(fn);
  };
}

export function onInputReset(fn: () => void): () => void {
  inputResetSubs.add(fn);
  return () => {
    inputResetSubs.delete(fn);
  };
}

export function onGamepadAction(fn: (ev: GamepadActionPayload) => void): () => void {
  gamepadSubs.add(fn);
  return () => {
    gamepadSubs.delete(fn);
  };
}

export function onInvalidatedDomain(domain: InvalidatedDomain, fn: () => void): () => void {
  let set = domainSubs.get(domain);
  if (!set) {
    set = new Set();
    domainSubs.set(domain, set);
  }
  set.add(fn);
  return () => {
    set?.delete(fn);
  };
}

export function onNavigationRequested(
  fn: (target: NavigationTarget, navId: string) => void,
): () => void {
  navSubs.add(fn);
  if (pendingNav) {
    const queued = pendingNav;
    pendingNav = null;
    fn(queued.target, queued.navId);
  }
  return () => {
    navSubs.delete(fn);
  };
}

export function onTrophiesUnlocked(fn: (ev: TrophiesUnlockedEvent) => void): () => void {
  trophySubs.add(fn);
  return () => {
    trophySubs.delete(fn);
  };
}

export function onNotificationsPushed(fn: (ev: NotificationsPushedEvent) => void): () => void {
  noticeSubs.add(fn);
  return () => {
    noticeSubs.delete(fn);
  };
}

export function onDownloadsProgress(fn: (ev: DownloadsProgressEvent) => void): () => void {
  downloadsSubs.add(fn);
  return () => {
    downloadsSubs.delete(fn);
  };
}

export function onLibraryChanged(fn: (ev: LibraryChangedEvent) => void): () => void {
  libraryDiagSubs.add(fn);
  return () => {
    libraryDiagSubs.delete(fn);
  };
}

export function onPerfSample(fn: (ev: PerfSamplePayload) => void): () => void {
  perfSubs.add(fn);
  return () => {
    perfSubs.delete(fn);
  };
}

export function onSyncProgress(cb: (status: SyncStatusView) => void): () => void {
  syncProgressSubs.add(cb);
  return () => {
    syncProgressSubs.delete(cb);
  };
}

export function onNewsImagesReady(cb: (gameId: string) => void): () => void {
  newsImagesSubs.add(cb);
  return () => {
    newsImagesSubs.delete(cb);
  };
}

export function onDlcImagesReady(cb: (gameId: string) => void): () => void {
  dlcImagesSubs.add(cb);
  return () => {
    dlcImagesSubs.delete(cb);
  };
}

export function onMediaLaunchState(cb: (state: MediaLaunchSnapshot) => void): () => void {
  mediaLaunchEventSubs.add(cb);
  return () => {
    mediaLaunchEventSubs.delete(cb);
  };
}

export function getMediaLaunchSnapshot(): MediaLaunchSnapshot {
  return mediaLaunchState;
}

export function useMediaLaunchState(): MediaLaunchSnapshot {
  return useSyncExternalStore(
    (cb) => {
      mediaLaunchStoreSubs.add(cb);
      return () => mediaLaunchStoreSubs.delete(cb);
    },
    () => mediaLaunchState,
  );
}

export function getSyncStatusSnapshot(): SyncStatusView {
  return syncStatus;
}

export function useSyncStatus(): SyncStatusView {
  return useSyncExternalStore(
    (cb) => {
      syncStoreSubs.add(cb);
      return () => syncStoreSubs.delete(cb);
    },
    () => syncStatus,
  );
}

let userProfile: UserProfileSummary = {
  displayName: "",
  avatar: null,
  hasCustomAvatar: false,
};
const userProfileSubs = new Set<() => void>();
let userProfileInitialized = false;

function setUserProfile(next: UserProfileSummary) {
  if (
    userProfile.displayName === next.displayName &&
    userProfile.avatar === next.avatar &&
    userProfile.hasCustomAvatar === next.hasCustomAvatar
  ) {
    return;
  }
  userProfile = next;
  userProfileSubs.forEach((cb) => cb());
}

function refreshUserProfile() {
  if (!isTauriRuntime()) return;
  void api
    .accountsList({ silent: true })
    .then((res) => {
      const steam = res.data.find((a) => a.provider === "steam");
      setUserProfile({
        displayName: steam?.displayName ?? steam?.accountId ?? "",
        avatar: steam?.avatar ?? null,
        hasCustomAvatar: Boolean(steam?.hasCustomAvatar),
      });
    })
    .catch(() => {});
}

export function useUserProfile(): UserProfileSummary {
  return useSyncExternalStore(
    (cb) => {
      userProfileSubs.add(cb);
      if (!userProfileInitialized) {
        userProfileInitialized = true;
        refreshUserProfile();
        onInvalidatedDomain("accounts", () => refreshUserProfile());
      }
      return () => {
        userProfileSubs.delete(cb);
      };
    },
    () => userProfile,
  );
}

export function forceResync(): Promise<void> {
  return requestResync(true);
}
