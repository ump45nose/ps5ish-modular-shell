//! IPC-only data: domain objects containing paths, handles or secrets never cross this boundary.
use crate::error::IpcError;
use serde::{Deserialize, Serialize};
pub use shell_core::accounts::{AccountProvider, AccountStatus, AccountView};
pub use shell_core::catalog::game_config::{GamePerfLevel, SemanticMode as DisplayModeSpec};
pub use shell_core::notifications::NoticeKind;
pub use shell_core::ports::{
    ActionPhase, BatteryLevel, ControllerBattery, ControllerTransport, ExternalLinkTarget,
    GamepadAction, GamepadActionEvent, PerfLevel, Platform as GameSource,
};
pub use shell_core::scanners::DownloadKind;
pub use shell_core::trophies::Tier as TrophyTier;
use std::collections::BTreeMap;

macro_rules! string_enum { ($name:ident { $($variant:ident),+ $(,)? }) => {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum $name { $($variant),+ }
}; }
string_enum!(WindowKind { Main, Overlay });
string_enum!(PresentationMode {
    Lobby,
    GameForeground,
    OverlayInteractive
});
string_enum!(SessionLifecycle {
    Idle,
    Launching,
    LauncherTransition,
    Running,
    Failed
});
string_enum!(DownloadStatus {
    Downloading,
    Queued,
    Paused,
    Complete,
    Unknown
});
string_enum!(PowerKind {
    Sleep,
    Shutdown,
    Restart,
    ExitDesktop
});
string_enum!(OsSettingsTarget {
    Display,
    Graphics,
    Sound,
    Network,
    Wifi,
    Bluetooth,
    WindowsUpdate,
    Storage,
    Apps
});
string_enum!(Screen {
    Home,
    Library,
    Trophies,
    Cabinet,
    Archive,
    Downloads,
    Notifications,
    Settings,
    Captures,
    GameConfig
});
string_enum!(NoticeScreen {
    Home,
    Trophies,
    Downloads,
    Settings,
    Captures
});
string_enum!(TrophySource {
    Live,
    Cache,
    Unavailable
});
string_enum!(Completeness {
    Complete,
    Partial,
    Failed
});
string_enum!(DownloadActionKind {
    Pause,
    Resume,
    Prioritize,
    OpenPlatform
});
string_enum!(SizeSource {
    Manifest,
    Measured,
    Unknown
});
string_enum!(PlatformActionStatus {
    OpenedPlatform,
    Completed
});
string_enum!(PlatformTarget {
    Steam,
    Epic,
    Xbox,
    Library
});

macro_rules! dto { ($name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct $name { $(pub $field: $ty),* }
}; }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Read<T> {
    pub rev: u64,
    pub data: T,
}
dto!(Commit { rev: u64 });
dto!(DiagnosticView {
    source: String,
    code: String,
    message: String
});
dto!(ControllerDevice { device_id: String, player_slot: u8, name: String, transport: ControllerTransport, transport_diagnostic: Option<String>, battery: ControllerBattery, connected: bool });
dto!(PerfSample { level: PerfLevel, fps: Option<f64>, fps_unavailable_reason: Option<String>, frame_time_ms: Option<f64>, fps_1_low: Option<f64>, cpu_percent: Option<f64>, ram_used_gb: Option<f64>, ram_total_gb: Option<f64>, gpu_percent: Option<f64>, vram_used_gb: Option<f64>, vram_total_gb: Option<f64>, gpu_temp_c: Option<f64>, gpu_power_w: Option<f64>, gpu_fan_rpm: Option<u32>, gpu_fan_percent: Option<u8>, display_mode: String });
dto!(SystemCapabilities { hdr_supported: bool, hdr_writable: bool, vrr_writable: bool, audio_output_switchable: bool, fps_available: bool, reasons: BTreeMap<String, String> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationTarget {
    pub screen: Screen,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
}
dto!(SessionView { lifecycle: SessionLifecycle, session_id: Option<String>, game_id: Option<String>, started_at: Option<String>, can_focus: bool, can_close: bool, can_force_close: bool, focus_required: bool, error: Option<IpcError> });
impl Default for SessionView {
    fn default() -> Self {
        Self {
            lifecycle: SessionLifecycle::Idle,
            session_id: None,
            game_id: None,
            started_at: None,
            can_focus: false,
            can_close: false,
            can_force_close: false,
            focus_required: false,
            error: None,
        }
    }
}
dto!(TrophyProgress {
    unlocked: u64,
    total: u64
});
dto!(GameTrack {
    title: String,
    url: String,
    source: String
});
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameMedia {
    pub cover: Option<String>,
    pub hero: Option<String>,
    pub logo: Option<String>,
    pub trailer: Option<String>,
    pub theme: Option<String>,
    pub wallpapers: Vec<String>,
    pub tracks: Vec<GameTrack>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameView {
    pub id: String,
    pub source: GameSource,
    pub title: String,
    pub genres: Vec<String>,
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub release_date: Option<String>,
    pub metacritic: Option<u32>,
    #[serde(default)]
    pub zh_supported: bool,
    #[serde(default)]
    pub zh_audio: bool,
    #[serde(default)]
    pub controller_support: Option<String>,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub required_age: Option<u32>,
    #[serde(default)]
    pub dlc_count: u32,
    pub installed: bool,
    pub can_start: bool,
    pub can_install: bool,
    pub favorite: bool,
    pub playtime_seconds: u64,
    pub last_played_at: Option<String>,
    pub size_bytes: Option<u64>,
    pub platinum: bool,
    pub trophy_progress: Option<TrophyProgress>,
    pub media: GameMedia,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncTaskStatus {
    pub running: bool,
    pub phase: Option<String>,
    pub current: u32,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub current_game: Option<String>,
    pub last_error: Option<String>,
    pub updated_at: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusView {
    pub account: SyncTaskStatus,
    pub media: SyncTaskStatus,
}
dto!(CollectionView { id: String, name: String, game_ids: Vec<String> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootMediaView {
    pub mode: String,
    pub media_url: Option<String>,
    pub media_kind: Option<String>,
    pub media_name: Option<String>,
    pub media_missing: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    pub preferences: shell_core::settings::Preferences,
    pub setup_complete: bool,
    pub scan_steam: bool,
    pub scan_epic: bool,
    pub scan_xbox: bool,
    pub enable_sdl_gamepad: bool,
    pub auto_sync_owned_steam: bool,
    pub auto_start_steam: bool,
    pub steam_id64: Option<String>,
    pub has_steam_api_key: bool,
    pub steam_api_key_mask: Option<String>,
    pub boot_mode: String,
    pub boot_media_url: Option<String>,
    pub boot_media_kind: Option<String>,
    pub boot_media_name: Option<String>,
    pub boot_media_missing: bool,
}
// SettingsPatch accepts only the known preference keys and explicit fields; validation happens in the settings command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SettingsPatch(pub BTreeMap<String, serde_json::Value>);
dto!(DownloadView { game_id: String, kind: DownloadKind, status: DownloadStatus, downloaded_bytes: Option<u64>, total_bytes: Option<u64>, bytes_per_second: Option<u64>, eta_seconds: Option<u64> });
dto!(AppSnapshot { rev: u64, presentation_mode: PresentationMode, session: SessionView, games: Vec<GameView>, collections: Vec<CollectionView>, hidden_ids: Vec<String>, settings: SettingsView, controllers: Vec<ControllerDevice>, downloads: Vec<DownloadView>, unread_notice_count: u64, online: bool });
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_mode: Option<PresentationMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub games: Option<Vec<GameView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collections: Option<Vec<CollectionView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<SettingsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controllers: Option<Vec<ControllerDevice>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloads: Option<Vec<DownloadView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread_notice_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
}
string_enum!(InvalidatedDomain {
    Catalog,
    Display,
    Audio,
    Captures,
    Storage,
    Notes,
    Network,
    Trophies,
    Plugins,
    Accounts
});
pub type WifiNetworkView = shell_core::ports::WifiNetworkView;
pub type ProxyConfigView = shell_core::ports::ProxyConfigView;
pub type NetworkStatusView = shell_core::ports::NetworkStatusView;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChanged {
    pub rev: u64,
    pub patch: AppStatePatch,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub invalidated_domains: Vec<InvalidatedDomain>,
}
dto!(LocalGameInput { candidate_id: String, title: Option<String>, arguments: Option<Vec<String>> });
dto!(SteamLocalAccountView {
    steam_id64: String,
    account_name: String,
    persona_name: String,
    most_recent: bool
});
dto!(LocalCandidateView { candidate_id: String, title: String, file_name: String, score: f64, reasons: Vec<String> });
dto!(LocalScanResult { candidates: Vec<LocalCandidateView>, truncated: bool, diagnostics: Vec<DiagnosticView> });
string_enum!(DirectoryEntryKind { Directory, Exe });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntry {
    pub name: String,
    pub kind: DirectoryEntryKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate_id: Option<String>,
}
dto!(DirectoryPage { path: Option<String>, parent: Option<String>, entries: Vec<DirectoryEntry>, next_cursor: Option<String> });
dto!(PlatformRefresh {
    source: GameSource,
    completeness: Completeness
});
dto!(LibraryRefreshResult { platforms: Vec<PlatformRefresh>, diagnostics: Vec<DiagnosticView> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LaunchResult {
    Launching {
        session_id: String,
    },
    AlreadyRunning {
        session_id: String,
    },
    RunningConflict {
        session_id: String,
        game_id: String,
        choices: Vec<LaunchChoice>,
    },
    InstallationOpened,
}
string_enum!(LaunchChoice {
    FocusCurrent,
    CloseThenLaunch,
    Cancel
});
string_enum!(FocusStatus {
    Focused,
    FocusRequired
});
dto!(FocusResult {
    status: FocusStatus
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CloseResult {
    CloseRequested,
    ForceWait {
        not_before: String,
        expires_at: String,
    },
    Terminated,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PowerResult {
    ConfirmationRequired {
        confirm_token: String,
        not_before: String,
        expires_at: String,
        running_game_id: Option<String>,
        alternatives: Vec<PowerKind>,
    },
    Accepted,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDisplayConfig {
    pub display_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<DisplayModeSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
}
dto!(GameControllerConfig {
    swap_confirm_back: bool,
    deadzone: f64,
    rumble_strength: f64
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfig {
    pub auto_apply: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<GameDisplayConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<GameControllerConfig>,
    pub launch_arguments: Vec<String>,
    pub perf_level: GamePerfLevel,
}
dto!(GameConfigView { config: GameConfig, unavailable_reasons: BTreeMap<String, String> });
dto!(DisplayRequest { display_id: String, mode_id: Option<String>, hdr: Option<bool> });
dto!(DisplayState { display_id: String, display_key: String, mode_id: String, hdr_enabled: Option<bool> });
dto!(DisplayMode {
    id: String,
    width: u32,
    height: u32,
    refresh_numerator: u32,
    refresh_denominator: u32
});
dto!(Display { id: String, display_key: String, name: String, modes: Vec<DisplayMode> });
dto!(DisplayCapabilities { capabilities: SystemCapabilities, displays: Vec<Display>, current: Vec<DisplayState> });
string_enum!(DisplayField { Mode, Hdr });
dto!(DisplayApplyResult { current: DisplayState, applied_fields: Vec<DisplayField> });
dto!(AudioDevice {
    device_id: String,
    name: String,
    is_default: bool,
    available: bool
});
dto!(AudioDevicesView { devices: Vec<AudioDevice>, output_device_id: Option<String>, scalar: Option<f64>, output_switchable: bool, unavailable_reason: Option<String> });
dto!(TrophyView { api_name: String, name: String, description: String, tier: TrophyTier, hidden: bool, unlocked: bool, unlocked_at: Option<String>, global_percent: Option<f64>, icon: Option<String> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrophySetView {
    pub game_id: String,
    pub available: bool,
    pub source: TrophySource,
    pub fetched_at: Option<String>,
    pub stale: bool,
    pub unavailable_reason: Option<String>,
    pub items: Vec<TrophyView>,
    pub platinum: bool,
    #[serde(default = "default_trophy_platform")]
    pub platform: AccountProvider,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
}
fn default_trophy_platform() -> AccountProvider {
    AccountProvider::Steam
}
dto!(CabinetCounts {
    bronze: u64,
    silver: u64,
    gold: u64,
    platinum: u64
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CabinetGame {
    #[serde(default = "default_trophy_platform")]
    pub platform: AccountProvider,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub gold: u64,
    #[serde(default)]
    pub silver: u64,
    #[serde(default)]
    pub bronze: u64,
    pub game_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub unlocked: u64,
    pub total: u64,
    pub platinum: bool,
    pub platinum_at: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CabinetTrophy {
    pub game_id: String,
    pub trophy: TrophyView,
    #[serde(default = "default_trophy_platform")]
    pub platform: AccountProvider,
    #[serde(default)]
    pub game_title: Option<String>,
}
dto!(CabinetView { points: u64, level: u64, level_progress: f64, counts: CabinetCounts, games: Vec<CabinetGame>, recent: Vec<CabinetTrophy>, rarest: Vec<CabinetTrophy> });
dto!(ArchiveMonth { month: String, seconds: Option<u64> });
dto!(ArchiveTimeline {
    api_name: String,
    unlocked_at: String
});
dto!(ArchiveView { game_id: String, history_start: Option<String>, total_playtime_seconds: u64, months: Vec<ArchiveMonth>, hourly_seconds: Vec<u64>, timeline: Vec<ArchiveTimeline> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeTarget {
    pub screen: NoticeScreen,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
}
dto!(NoticeView { id: String, kind: NoticeKind, occurred_at: String, read_at: Option<String>, title: String, body: Option<String>, target: Option<NoticeTarget> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAction {
    pub kind: DownloadActionKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
}
dto!(DownloadControl { kind: DownloadActionKind, available: bool, reason: Option<String> });
dto!(DownloadsSnapshot { items: Vec<DownloadView>, observed_at: String, controls: Vec<DownloadControl> });
dto!(StorageDrive { id: String, label: String, total_bytes: Option<u64>, free_bytes: Option<u64>, games_bytes: Option<u64>, other_bytes: Option<u64>, unavailable_reason: Option<String> });
dto!(StorageGame { game_id: String, drive_id: Option<String>, size_bytes: Option<u64>, size_source: SizeSource, unavailable_reason: Option<String> });
dto!(StorageSummary { drives: Vec<StorageDrive>, games: Vec<StorageGame> });
dto!(PlatformActionResult {
    status: PlatformActionStatus,
    target: PlatformTarget
});
dto!(CaptureView { id: String, game_id: Option<String>, captured_at: String, image: String, thumbnail: String, width: u32, height: u32, is_new: bool });

pub use shell_core::plugins::{
    MediaLaunchPhase, MediaLaunchSnapshot, PluginCapability, PluginView,
};

string_enum!(NewsSource {
    Live,
    Cache,
    CacheStale,
    Unsupported
});
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewsBlockView {
    Heading { text: String },
    Paragraph { text: String },
    List { items: Vec<String> },
    Quote { text: String },
    Image { url: String, alt: Option<String> },
}
dto!(NewsArticleView {
    id: String, title: String, author: String, published_at: String,
    feed_label: String, summary: String, blocks: Vec<NewsBlockView>,
});
dto!(GameNewsView {
    game_id: String, source: NewsSource, cached_at: Option<String>, items: Vec<NewsArticleView>,
});
dto!(DlcItemView {
    app_id: String,
    name: String,
    header_image: Option<String>,
    release_date: Option<String>,
    owned: bool,
    is_free: bool,
    price_text: Option<String>,
    discount_percent: u8,
});
dto!(GameDlcView {
    game_id: String,
    source: NewsSource,
    cached_at: Option<String>,
    owned_count: usize,
    total_count: usize,
    items: Vec<DlcItemView>,
});
