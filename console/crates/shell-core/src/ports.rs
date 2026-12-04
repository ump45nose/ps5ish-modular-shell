//! Platform boundary. Implementations own native handles and cancel work when subscriptions drop.
use crate::{error::PortError, ids::*, time::*};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{atomic::AtomicBool, mpsc::SyncSender, Arc},
};

pub type PortResult<T> = Result<T, PortError>;
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = PortResult<T>> + Send + 'a>>;
pub type EventSink<T> = SyncSender<T>;
/// Dropping this handle ends the work associated with one bounded subscription.
pub trait Subscription: Send {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub path: PathBuf,
    pub is_dir: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryPage {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub entries: Vec<DirectoryEntry>,
    pub next_cursor: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetKind {
    Cover,
    Hero,
    Logo,
    Png,
    Video,
    Hls,
    Soundtrack,
    TrophyIcon,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetDescriptor {
    pub canonical_path: PathBuf,
    pub allowed_root: PathBuf,
    pub kind: AssetKind,
    pub mime: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
}
pub trait VerifiedMediaFile: Send + Sync {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn mime(&self) -> &str;
    fn canonical_path(&self) -> &std::path::Path;
    /// Each call is limited to 2 MiB and reads the already validated open file.
    fn read_at(&self, offset: u64, length: usize) -> PortResult<Vec<u8>>;
}
pub const MAX_MEDIA_READ: usize = 2 * 1024 * 1024;
/// Persistent data-root operations must be confined by the implementation through
/// the operation itself, not only by an earlier canonicalize call. A Windows
/// adapter must anchor them to a trusted root and reject reparse-point escapes,
/// including during parent creation, rename, replacement, backup and deletion.
/// Reads used for external game discovery may still access their configured roots.
pub trait StorageFs: Send + Sync {
    fn read_limited(&self, path: &std::path::Path, limit: usize) -> PortResult<Vec<u8>>;
    fn list_dir(
        &self,
        path: &std::path::Path,
        cursor: Option<&str>,
        limit: usize,
    ) -> PortResult<DirectoryPage>;
    fn canonicalize(&self, path: &std::path::Path) -> PortResult<PathBuf>;
    /// Same-directory temporary file, sync_all, atomic replace and previous version in .bak.
    /// If the destination does not exist, retain any existing .bak unchanged.
    fn replace_synced_atomic(&self, path: &std::path::Path, bytes: &[u8]) -> PortResult<()>;
    /// Atomically move without replacement on the same volume, creating the destination
    /// parent if needed. A successful move survives restart; failure leaves both paths unchanged.
    fn rename_same_volume(&self, from: &std::path::Path, to: &std::path::Path) -> PortResult<()>;
    fn remove_file(&self, path: &std::path::Path) -> PortResult<()>;
    fn watch(
        &self,
        paths: &[PathBuf],
        sink: EventSink<FileChange>,
    ) -> PortResult<Box<dyn Subscription>>;
    fn open_media(&self, asset: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>>;
}
pub trait RegistryReader: Send + Sync {
    fn read_hkcu_string(&self, subkey: &str, name: &str) -> PortResult<Option<String>>;
    fn read_hkcu_u32(&self, subkey: &str, name: &str) -> PortResult<Option<u32>>;
    fn steam_install_root(&self) -> PortResult<Option<PathBuf>>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Steam,
    Epic,
    Xbox,
    Local,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchSpec {
    Steam {
        app_id: String,
    },
    Epic {
        namespace: String,
        catalog_item_id: String,
        app_name: String,
    },
    Xbox {
        aumid: String,
    },
    Local {
        executable: PathBuf,
        arguments: Vec<String>,
        working_directory: Option<PathBuf>,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformOverlay {
    GameBar,
    Steam,
    Epic,
    Xbox,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsSettingsTarget {
    Display,
    Graphics,
    Sound,
    Network,
    Wifi,
    Bluetooth,
    WindowsUpdate,
    Storage,
    Apps,
    Power,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalLinkTarget {
    SteamgriddbApi,
    YtdlpReleases,
    #[serde(rename = "psn_ssocookie")]
    PsnSsoCookie,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPlan {
    Steam {
        app_id: String,
    },
    Epic {
        namespace: String,
        catalog_item_id: String,
        app_name: String,
    },
    Xbox {
        product_id: String,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchReceipt {
    pub accepted_at: UtcMillis,
    pub process: Option<ProcessToken>,
}
pub trait ProcessLauncher: Send + Sync {
    fn launch(&self, spec: LaunchSpec) -> PortResult<LaunchReceipt>;
    fn open_platform_overlay(&self, kind: PlatformOverlay) -> PortResult<()>;
    fn open_os_settings(&self, target: OsSettingsTarget) -> PortResult<()>;
    fn open_external_url(&self, target: ExternalLinkTarget) -> PortResult<()>;
    fn open_installation(&self, plan: InstallPlan) -> PortResult<()>;
    fn open_steam_store(&self, _app_id: &str) -> PortResult<()> {
        Err(PortError::new(
            crate::error::ErrorCode::Unsupported,
            "Steam store launcher unavailable",
            false,
        ))
    }
}
#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub token: Option<ProcessToken>,
    pub parent_pid: Option<u32>,
    pub executable: Option<PathBuf>,
}
#[derive(Debug, Clone)]
pub struct ForegroundWindow {
    pub token: GameWindowToken,
    pub title: Option<String>,
}
pub trait ProcessInspector: Send + Sync {
    fn snapshot(&self) -> PortResult<Vec<ProcessInfo>>;
    fn foreground_window(&self) -> PortResult<Option<ForegroundWindow>>;
    fn validate_window(&self, token: &GameWindowToken) -> PortResult<bool>;
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    pub package_family: String,
    pub install_location: Option<PathBuf>,
    pub display_name: String,
    pub aumids: Vec<String>,
}
pub trait InstalledAppsInspector: Send + Sync {
    fn list_current_user_apps(&self) -> PortResult<Vec<InstalledApp>>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionLifecycle {
    Idle,
    Launching,
    LauncherTransition,
    Running,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationMode {
    Lobby,
    GameForeground,
    OverlayInteractive,
}
#[derive(Debug, Clone)]
pub struct TrackingSpec {
    pub session_id: SessionId,
    pub game_id: GameId,
    pub launch_started_at: UtcMillis,
    pub expected_executable: Option<PathBuf>,
    pub install_root: Option<PathBuf>,
    pub platform: Platform,
}
#[derive(Debug, Clone)]
pub struct SessionUpdate {
    pub session_id: SessionId,
    pub lifecycle: SessionLifecycle,
    pub running_since: Option<UtcMillis>,
    pub can_focus: bool,
    pub can_close: bool,
    pub can_force_close: bool,
    pub error: Option<PortError>,
    pub focus_loss_reason: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunningInterval {
    pub start: UtcMillis,
    pub end: UtcMillis,
}
#[derive(Debug, Clone)]
pub struct SessionCompletion {
    pub session_id: SessionId,
    pub intervals: Vec<RunningInterval>,
}
#[derive(Debug, Clone)]
pub enum SessionEvent {
    Update(SessionUpdate),
    Completed(SessionCompletion),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusResult {
    Focused,
    FocusRequired,
}
pub trait SessionBackend: Send + Sync {
    fn begin(
        &self,
        spec: TrackingSpec,
        receipt: LaunchReceipt,
        sink: EventSink<SessionEvent>,
    ) -> PortResult<Box<dyn Subscription>>;
    fn focus(&self, session_id: &SessionId) -> PortResult<FocusResult>;
    fn close(&self, session_id: &SessionId, force: bool) -> PortResult<()>;
    fn stop_tracking(&self, session_id: &SessionId) -> PortResult<SessionCompletion>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadAction {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Square,
    Triangle,
    Options,
    L1,
    R1,
    Home,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionPhase {
    Press,
    Repeat,
    Release,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamepadActionEvent {
    pub device_id: String,
    pub player_slot: u8,
    pub action: GamepadAction,
    pub phase: ActionPhase,
    pub hold_ms: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerTransport {
    Usb,
    Bluetooth,
    Xinput,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryLevel {
    Empty,
    Low,
    Medium,
    Full,
    Wired,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControllerBattery {
    Percent { value: u8 },
    Level { level: BatteryLevel },
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerDevice {
    pub device_id: String,
    pub player_slot: u8,
    pub name: String,
    pub transport: ControllerTransport,
    pub transport_diagnostic: Option<String>,
    pub battery: ControllerBattery,
    pub connected: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTarget {
    Main,
    Overlay,
    GameOnly,
}
#[derive(Debug, Clone)]
pub struct ControllerProfile {
    pub swap_confirm_back: bool,
    pub deadzone: f32,
    pub rumble_strength: f32,
}
#[derive(Debug, Clone)]
pub enum GamepadEvent {
    Action(GamepadActionEvent),
    DevicesChanged(Vec<ControllerDevice>),
    Diagnostic(String),
}
pub trait GamepadBackend: Send + Sync {
    fn start(&self, sink: EventSink<GamepadEvent>) -> PortResult<Box<dyn Subscription>>;
    fn set_input_target(&self, target: InputTarget) -> PortResult<()>;
    fn devices(&self) -> PortResult<Vec<ControllerDevice>>;
    fn rumble(&self, device_id: &str, strength: f32) -> PortResult<()>;
    fn apply_shell_profile(&self, profile: ControllerProfile) -> PortResult<()>;
    fn stop(&self) -> PortResult<()>;
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemCapabilities {
    pub hdr_supported: bool,
    pub hdr_writable: bool,
    pub vrr_writable: bool,
    pub audio_output_switchable: bool,
    pub fps_available: bool,
    pub reasons: BTreeMap<String, String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayMode {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub refresh_numerator: u32,
    pub refresh_denominator: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayDevice {
    pub id: String,
    pub display_key: String,
    pub name: String,
    pub modes: Vec<DisplayMode>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayState {
    pub display_id: String,
    pub display_key: String,
    pub mode_id: String,
    pub hdr_enabled: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayCapabilities {
    pub capabilities: SystemCapabilities,
    pub displays: Vec<DisplayDevice>,
    pub current: Vec<DisplayState>,
}
#[derive(Debug, Clone)]
pub struct DisplayRequest {
    pub display_id: String,
    pub mode_id: Option<String>,
    pub hdr: Option<bool>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayField {
    Mode,
    Hdr,
}
#[derive(Debug, Clone)]
pub struct DisplayApplyResult {
    pub original: DisplayState,
    pub current: DisplayState,
    pub applied_fields: Vec<DisplayField>,
}
#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub device_id: String,
    pub name: String,
    pub is_default: bool,
    pub available: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioState {
    pub output_id: Option<String>,
    pub scalar: Option<f32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerKind {
    Sleep,
    Shutdown,
    Restart,
}
#[derive(Debug, Clone)]
pub enum SystemEvent {
    Wake,
    NetworkChanged,
    UserActivity,
    DisplayChanged,
    AudioChanged,
}
pub trait SystemControl: Send + Sync {
    fn capabilities(&self) -> PortResult<SystemCapabilities>;
    fn display_capabilities(&self) -> PortResult<DisplayCapabilities>;
    fn display_state(&self) -> PortResult<Vec<DisplayState>>;
    fn apply_display(&self, request: DisplayRequest) -> PortResult<DisplayApplyResult>;
    fn audio_devices(&self) -> PortResult<Vec<AudioDevice>>;
    fn audio_state(&self) -> PortResult<AudioState>;
    fn set_audio_output(&self, id: &str) -> PortResult<AudioState>;
    fn set_volume(&self, scalar: f32) -> PortResult<AudioState>;
    fn power(&self, kind: PowerKind) -> PortResult<()>;
    fn subscribe(&self, sink: EventSink<SystemEvent>) -> PortResult<Box<dyn Subscription>>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    Ethernet,
    Wifi,
    Offline,
    Other,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetworkView {
    pub ssid: String,
    pub signal_percent: u32,
    pub secured: bool,
    pub connected: bool,
    pub saved: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigView {
    pub enabled: bool,
    pub server: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatusView {
    pub online: bool,
    pub connection_kind: ConnectionKind,
    pub active_adapter: Option<String>,
    pub active_wifi_ssid: Option<String>,
    pub wifi_available: bool,
    pub wifi_networks: Vec<WifiNetworkView>,
    pub proxy: ProxyConfigView,
}
pub trait NetworkBackend: Send + Sync {
    fn status(&self) -> PortResult<NetworkStatusView>;
    fn scan_wifi(&self) -> PortResult<NetworkStatusView>;
    fn connect_wifi(&self, ssid: &str, password: Option<&str>) -> PortResult<NetworkStatusView>;
    fn disconnect_wifi(&self) -> PortResult<NetworkStatusView>;
    fn set_proxy(&self, enabled: bool, server: Option<&str>) -> PortResult<NetworkStatusView>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfLevel {
    Off,
    Fps,
    Standard,
    Detail,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfSample {
    pub level: PerfLevel,
    pub fps: Option<f32>,
    pub fps_unavailable_reason: Option<String>,
    pub frame_time_ms: Option<f32>,
    #[serde(default)]
    pub fps_1_low: Option<f32>,
    pub cpu_percent: Option<f32>,
    pub ram_used_gb: Option<f32>,
    pub ram_total_gb: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    #[serde(default)]
    pub gpu_fan_rpm: Option<u32>,
    #[serde(default)]
    pub gpu_fan_percent: Option<u8>,
    pub display_mode: Option<String>,
}
pub trait PerfBackend: Send + Sync {
    fn set_level(
        &self,
        level: PerfLevel,
        session_target: Option<&SessionId>,
        sink: EventSink<PerfSample>,
    ) -> PortResult<Option<Box<dyn Subscription>>>;
    fn stop(&self) -> PortResult<()>;
}
#[derive(Debug, Clone)]
pub enum CaptureTarget {
    Display(String),
    Session(SessionId),
}
#[derive(Debug, Clone)]
pub struct CapturedFiles {
    pub capture_id: CaptureId,
    pub png_path: PathBuf,
    pub thumbnail_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub captured_at: UtcMillis,
    pub game_id: Option<GameId>,
}
pub trait CaptureBackend: Send + Sync {
    fn capture(&self, target: CaptureTarget, capture_id: CaptureId) -> PortResult<CapturedFiles>;
    fn import_image(
        &self,
        _bytes: &[u8],
        _capture_id: CaptureId,
        _game_id: Option<GameId>,
    ) -> PortResult<CapturedFiles> {
        Err(PortError::new(
            crate::error::ErrorCode::Unsupported,
            "Image import unavailable",
            false,
        ))
    }
    fn discard_unregistered(&self, files: &CapturedFiles) -> PortResult<()>;
}
#[derive(Debug, Clone)]
pub struct InstalledGameSize {
    pub game_id: GameId,
    pub install_root: PathBuf,
    pub known_bytes: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageVolume {
    pub path: PathBuf,
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub unavailable_reason: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageSizeSource {
    Manifest,
    Measured,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageGameSize {
    pub game_id: GameId,
    pub drive_id: Option<String>,
    pub size_bytes: Option<u64>,
    pub size_source: StorageSizeSource,
    pub unavailable_reason: Option<String>,
}
#[derive(Debug, Clone)]
pub struct StorageSummary {
    pub volumes: Vec<StorageVolume>,
    pub games: Vec<StorageGameSize>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum DownloadAction {
    Pause { game_id: Option<GameId> },
    Resume { game_id: Option<GameId> },
    Prioritize { game_id: GameId },
    OpenPlatform { platform: Platform },
}
#[derive(Debug, Clone)]
pub enum UninstallPlan {
    Steam {
        app_id: String,
    },
    Epic {
        namespace: String,
        catalog_item_id: String,
        app_name: String,
    },
    Xbox {
        aumid: String,
    },
    Local {
        installation_directory: PathBuf,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalOperation {
    OpenedOfficialEntry,
    OpenedDirectory,
}
pub trait StorageBackend: Send + Sync {
    /// Implementations should stop scanning promptly when `cancelled` is set.
    fn summarize(
        &self,
        installed_games: &[InstalledGameSize],
        cancelled: &AtomicBool,
    ) -> PortResult<StorageSummary>;
    fn downloads_control(&self, action: DownloadAction) -> PortResult<ExternalOperation>;
    fn uninstall(&self, plan: UninstallPlan) -> PortResult<ExternalOperation>;
}
#[derive(Clone)]
pub struct SteamCredentials {
    pub api_key: String,
    pub steam_id64: String,
}
impl std::fmt::Debug for SteamCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SteamCredentials")
            .field("api_key", &"[redacted]")
            .field("steam_id64", &self.steam_id64)
            .finish()
    }
}
/// Official response bytes are parsed by the domain; dropping a future cancels its request.
pub trait SteamApi: Send + Sync {
    fn fetch_app_news<'a>(&'a self, _app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam news unavailable",
                false,
            ))
        })
    }
    fn fetch_news_image<'a>(&'a self, _url: &'a str) -> PortFuture<'a, AssetDescriptor> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam news images unavailable",
                false,
            ))
        })
    }
    fn fetch_steam_profile_xml<'a>(
        &'a self,
        _id: &'a str,
        _cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam account unavailable",
                false,
            ))
        })
    }
    fn fetch_steam_games_xml<'a>(
        &'a self,
        _id: &'a str,
        _cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam account unavailable",
                false,
            ))
        })
    }
    fn fetch_steam_owned_by_token<'a>(
        &'a self,
        _id: &'a str,
        _token: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam account unavailable",
                false,
            ))
        })
    }
    fn fetch_steam_dynamicstore_userdata<'a>(
        &'a self,
        _id: &'a str,
        _cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam account unavailable",
                false,
            ))
        })
    }
    fn fetch_steam_achievements_xml<'a>(
        &'a self,
        _id: &'a str,
        _app: &'a str,
        _cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam account unavailable",
                false,
            ))
        })
    }
    fn fetch_avatar<'a>(&'a self, _id: &'a str, _url: &'a str) -> PortFuture<'a, AssetDescriptor> {
        Box::pin(async {
            Err(PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam avatar unavailable",
                false,
            ))
        })
    }
    fn owned<'a>(&'a self, credentials: &'a SteamCredentials) -> PortFuture<'a, Vec<u8>>;
    fn player_achievements<'a>(
        &'a self,
        credentials: &'a SteamCredentials,
        app_id: &'a str,
    ) -> PortFuture<'a, Vec<u8>>;
    fn schema<'a>(
        &'a self,
        credentials: &'a SteamCredentials,
        app_id: &'a str,
    ) -> PortFuture<'a, Vec<u8>>;
    fn global_percentages<'a>(&'a self, app_id: &'a str) -> PortFuture<'a, Vec<u8>>;
    fn store_appdetails<'a>(&'a self, _app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(crate::error::PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam store metadata unavailable",
                false,
            ))
        })
    }
    fn fetch_app_dlc<'a>(&'a self, _app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Err(crate::error::PortError::new(
                crate::error::ErrorCode::Unsupported,
                "Steam DLC metadata unavailable",
                false,
            ))
        })
    }
    /// Only official static-image hosts, bounded to 2 MiB and saved in cache/trophy_icons.
    fn fetch_trophy_icon<'a>(&'a self, icon_url: &'a str) -> PortFuture<'a, AssetDescriptor>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibleMemoryLevel {
    Normal,
    Low,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuspendCompletion {
    pub epoch: u64,
    pub hresult: i32,
    pub success: bool,
}
pub trait WebviewLifecycle {
    fn set_visible(&self, visible: bool) -> PortResult<()>;
    fn try_suspend(
        &self,
        epoch: u64,
        completion: Box<dyn FnOnce(SuspendCompletion)>,
    ) -> PortResult<()>;
    fn resume(&self) -> PortResult<()>;
    fn set_visible_memory_level(&self, level: VisibleMemoryLevel) -> PortResult<()>;
}
pub trait WindowPlatform {
    fn set_overlay_interactive(&self, interactive: bool) -> PortResult<()>;
    fn composition_barrier(&self) -> PortResult<()>;
}
pub struct PlatformPorts {
    pub storage: Arc<dyn StorageFs>,
    pub registry: Arc<dyn RegistryReader>,
    pub launcher: Arc<dyn ProcessLauncher>,
    pub processes: Arc<dyn ProcessInspector>,
    pub installed_apps: Arc<dyn InstalledAppsInspector>,
    pub sessions: Arc<dyn SessionBackend>,
    pub gamepad: Arc<dyn GamepadBackend>,
    pub system: Arc<dyn SystemControl>,
    pub network: Arc<dyn NetworkBackend>,
    pub perf: Arc<dyn PerfBackend>,
    pub capture: Arc<dyn CaptureBackend>,
    pub storage_backend: Arc<dyn StorageBackend>,
    pub steam_api: Arc<dyn SteamApi>,
    pub clock: Arc<dyn Clock>,
}
