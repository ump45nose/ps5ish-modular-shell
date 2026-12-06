pub mod commands;
pub mod coordinator;
pub mod dto;
pub mod error;
pub mod media_proto;
pub mod single_instance;
pub mod window_orchestrator;

use std::sync::{Arc, OnceLock};
use tauri::{Emitter, Manager};

fn schedule_session_reconciliation(session_changed: bool, schedule: impl FnOnce()) {
    if session_changed {
        schedule();
    }
}

/// State commits invoke their event sink while holding the writer gate. Dispatch
/// session-dependent reconciliation from a worker so the UI can commit.
fn queue_session_display_reconciliation(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        if let Err(error) = app
            .state::<commands::system::PerfRuntime>()
            .refresh_session_target(&app, platform.ports.perf.as_ref())
        {
            eprintln!(
                "Session performance target refresh failed: {}",
                error.message
            );
            let _ = app.emit(
                "window:diagnostic",
                serde_json::json!({"message": "Unable to update performance sampling target"}),
            );
        }
        if let Err(error) = window_orchestrator::host::reconcile_display_preferences(app.clone()) {
            eprintln!("Session display reconciliation failed: {error}");
            if let Err(emit_error) = app.emit(
                "window:diagnostic",
                serde_json::json!({"message": "Unable to update pending display notifications"}),
            ) {
                eprintln!("Unable to publish window diagnostic: {emit_error}");
            }
        }
    });
}

/// Only packaged application pages may become a top-level document.
pub fn trusted_navigation(url: &tauri::Url) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("tauri.localhost")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

pub fn trusted_steam_auth_navigation(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("store.steampowered.com" | "steamcommunity.com" | "login.steampowered.com")
        )
        && url.port().is_none_or(|port| port == 443)
        && url.username().is_empty()
        && url.password().is_none()
}
fn trusted_account_auth_navigation(url: &tauri::Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|host| hosts.contains(&host))
        && url.port().is_none_or(|p| p == 443)
        && url.username().is_empty()
        && url.password().is_none()
}
pub fn trusted_psn_auth_navigation(url: &tauri::Url) -> bool {
    trusted_account_auth_navigation(
        url,
        &[
            "web.np.playstation.com",
            "www.playstation.com",
            "my.playstation.com",
            "my.support.playstation.com",
            "io.playstation.com",
            "account.sony.com",
            "www.account.sony.com",
            "my.account.sony.com",
            "ca.account.sony.com",
            "auth.api.sonyentertainmentnetwork.com",
            "id.sonyentertainmentnetwork.com",
        ],
    )
}
pub fn trusted_xbox_auth_navigation(url: &tauri::Url) -> bool {
    trusted_account_auth_navigation(
        url,
        &[
            "login.live.com",
            "login.microsoftonline.com",
            "login.microsoft.com",
            "account.live.com",
            "account.microsoft.com",
            "sisu.xboxlive.com",
            "xbox.com",
            "www.xbox.com",
        ],
    )
}
pub fn trusted_epic_auth_navigation(url: &tauri::Url) -> bool {
    trusted_account_auth_navigation(
        url,
        &[
            "www.epicgames.com",
            "epicgames.com",
            "accounts.epicgames.com",
            "id.epicgames.com",
            "store.epicgames.com",
        ],
    )
}

fn network_online() -> Result<bool, String> {
    use windows::Win32::{
        Networking::NetworkListManager::{INetworkListManager, NetworkListManager},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        },
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| "Cannot initialize network status".to_string())?;
        let result = (|| {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)
                    .map_err(|_| "Cannot query network status".to_string())?;
            manager
                .IsConnectedToInternet()
                .map(|v| v.0 != 0)
                .map_err(|_| "Cannot query network status".to_string())
        })();
        CoUninitialize();
        result
    }
}
fn handle_network_event(
    event: &shell_core::ports::SystemEvent,
    coordinator: &coordinator::AppCoordinator,
    probe: impl FnOnce() -> Result<bool, String>,
) -> Result<(), String> {
    if !matches!(event, shell_core::ports::SystemEvent::NetworkChanged) {
        return Ok(());
    }
    let online = probe();
    coordinator
        .commit(
            |state| {
                if let Ok(online) = online.as_ref() {
                    state.snapshot.online = *online;
                }
                Ok(true)
            },
            |_| Ok(()),
            vec![dto::InvalidatedDomain::Network],
        )
        .map_err(|error| error.message)?;
    online.map(|_| ())
}
fn device_views(
    devices: Vec<shell_core::ports::ControllerDevice>,
) -> Result<Vec<dto::ControllerDevice>, String> {
    devices
        .into_iter()
        .map(|mut d| {
            // Adapter diagnostics can contain native paths; only expose a fixed diagnostic.
            if d.transport_diagnostic.is_some() {
                d.transport_diagnostic = Some("Transport details unavailable".into());
            }
            serde_json::to_value(d)
                .and_then(serde_json::from_value)
                .map_err(|_| "Invalid controller information".into())
        })
        .collect()
}

#[derive(Default)]
struct PreparedGameMedia {
    cover: Option<shell_core::ports::AssetDescriptor>,
    hero: Option<shell_core::ports::AssetDescriptor>,
    logo: Option<shell_core::ports::AssetDescriptor>,
    trailer: Option<shell_core::ports::AssetDescriptor>,
    theme: Option<shell_core::ports::AssetDescriptor>,
    wallpapers: Vec<shell_core::ports::AssetDescriptor>,
    tracks: Vec<(String, String, shell_core::ports::AssetDescriptor)>,
}
type PreparedMedia = std::collections::BTreeMap<shell_core::ids::GameId, PreparedGameMedia>;

fn prepare_game_media(
    platform: &shell_win::platform::WinPlatform,
    root: &std::path::Path,
    documents: &coordinator::StartupDocuments,
    games: &std::collections::BTreeMap<shell_core::ids::GameId, coordinator::GameProjection>,
) -> Result<(PreparedMedia, bool), String> {
    use shell_core::{
        assets::{index_game_assets, resolve_asset, AssetCandidate},
        captures::CaptureIndex,
        error::ErrorCode,
        ports::{AssetKind, Platform},
        storage_io::{load_document, LoadedDocument},
    };
    let fs = platform.ports.storage.as_ref();
    let damaged = std::cell::Cell::new(false);
    let needs_steam = games.keys().any(|id| {
        documents
            .catalog
            .facts
            .get(id)
            .is_some_and(|fact| fact.platform == Platform::Steam)
    });
    let steam_root = if needs_steam {
        match platform.ports.registry.steam_install_root() {
            Ok(root) => root,
            Err(_) => {
                damaged.set(true);
                None
            }
        }
    } else {
        None
    };
    let music =
        steam_root
            .as_deref()
            .and_then(
                |root| match shell_core::assets::SteamMusicIndex::discover(fs, root) {
                    Ok(index) => Some(index),
                    Err(_) => {
                        damaged.set(true);
                        None
                    }
                },
            );
    let steam_cache = steam_root
        .as_ref()
        .map(|root| root.join("appcache").join("librarycache"));
    let needs_captures = games.keys().any(|id| {
        documents
            .catalog
            .overrides
            .get(id)
            .is_some_and(|value| value.assets.contains_key("background"))
    });
    let captures = if needs_captures {
        match load_document::<CaptureIndex>(fs, &root.join("captures").join("index.json"), 1) {
            Ok(LoadedDocument::Missing) => CaptureIndex::default(),
            Ok(LoadedDocument::Loaded { value, .. }) => value,
            Err(_) => {
                damaged.set(true);
                CaptureIndex::default()
            }
        }
    } else {
        CaptureIndex::default()
    };
    let descriptor = |path: std::path::PathBuf,
                      allowed: std::path::PathBuf,
                      kind: AssetKind|
     -> Option<shell_core::ports::AssetDescriptor> {
        let candidate = AssetCandidate {
            id: "asset".into(),
            path,
            root: allowed,
            kind,
        };
        let index = match index_game_assets(fs, [candidate]) {
            Ok(index) => index,
            Err(error) if error.code == ErrorCode::NotFound => return None,
            Err(_) => {
                damaged.set(true);
                return None;
            }
        };
        resolve_asset(&index, "asset").ok().cloned()
    };
    let mut prepared = PreparedMedia::new();
    for id in games.keys() {
        let Some(fact) = documents.catalog.facts.get(id) else {
            continue;
        };
        let allowed = match fact.platform {
            Platform::Steam => steam_cache.clone(),
            _ => fact.install_root.as_ref().map(std::path::PathBuf::from),
        };
        let mut assets = PreparedGameMedia::default();
        if let Some(allowed) = &allowed {
            if let Some(path) = fact.assets.get("cover") {
                assets.cover = descriptor(path.into(), allowed.clone(), AssetKind::Cover);
            }
            if let Some(path) = fact
                .assets
                .get("hero")
                .or_else(|| fact.assets.get("background"))
            {
                assets.hero = descriptor(path.into(), allowed.clone(), AssetKind::Hero);
            }
            if let Some(path) = fact.assets.get("logo") {
                assets.logo = descriptor(path.into(), allowed.clone(), AssetKind::Logo);
            }
        }
        let installed_root = fact.install_root.as_ref().map(std::path::PathBuf::from);
        let mut local_tracks: Vec<(String, shell_core::ports::AssetDescriptor)> = Vec::new();
        let is_portrait_cover = |desc: &shell_core::ports::AssetDescriptor| -> bool {
            fs.read_limited(&desc.canonical_path, 256 * 1024)
                .ok()
                .is_some_and(|bytes| shell_core::plugins::is_valid_portrait_cover(&bytes))
        };
        if fact.platform == Platform::Steam {
            if let Some(cache) = &steam_cache {
                match shell_core::assets::discover_steam_assets(
                    fs,
                    cache,
                    &fact.source_id,
                    installed_root.as_deref(),
                ) {
                    Ok(index) => {
                        if let Ok(steam_cover) = resolve_asset(&index, "cover") {
                            let current_ok = assets.cover.as_ref().is_some_and(is_portrait_cover);
                            if !current_ok
                                && (assets.cover.is_none() || is_portrait_cover(steam_cover))
                            {
                                assets.cover = Some(steam_cover.clone());
                            }
                        }
                        if assets.hero.is_none() {
                            assets.hero = resolve_asset(&index, "hero").ok().cloned();
                        }
                        if assets.logo.is_none() {
                            assets.logo = resolve_asset(&index, "logo").ok().cloned();
                        }
                        assets.theme = resolve_asset(&index, "soundtrack").ok().cloned();
                        local_tracks.extend(index.tracks().iter().cloned());
                    }
                    Err(_) => damaged.set(true),
                }
            }
        }
        if let Some(install_root) = &installed_root {
            if let Some(path) = fact
                .assets
                .get("theme")
                .or_else(|| fact.assets.get("soundtrack"))
            {
                assets.theme = descriptor(path.into(), install_root.clone(), AssetKind::Soundtrack)
                    .or(assets.theme);
            }
            if let Some(path) = fact
                .assets
                .get("trailer")
                .or_else(|| fact.assets.get("video"))
            {
                let path = std::path::PathBuf::from(path);
                let kind = if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("m3u8"))
                {
                    AssetKind::Hls
                } else {
                    AssetKind::Video
                };
                assets.trailer = descriptor(path, install_root.clone(), kind);
            }
        }
        let mut seen_track_paths = std::collections::BTreeSet::new();
        let mut seen_wallpaper_paths = std::collections::BTreeSet::new();
        if fact.platform == Platform::Steam {
            let mut steam_music_tracks = Vec::new();
            if let Some(music) = &music {
                match music.tracks(fs, &fact.title, 8) {
                    Ok(tracks) => {
                        if assets.theme.is_none() {
                            assets.theme = tracks.first().map(|(_, d)| d.clone());
                        }
                        steam_music_tracks = tracks;
                    }
                    Err(_) => damaged.set(true),
                }
            }
            match shell_core::assets::discover_downloaded_assets(fs, root, &fact.source_id) {
                Ok(index) => {
                    // Priority: official Steam CDN 2x portrait -> local Steam official portrait -> plugin portrait fallback -> any existing fallback.
                    if let Ok(official_cover) = resolve_asset(&index, "cover_official") {
                        if is_portrait_cover(official_cover) {
                            assets.cover = Some(official_cover.clone());
                        }
                    } else if !assets.cover.as_ref().is_some_and(is_portrait_cover) {
                        if let Ok(plugin_cover) = resolve_asset(&index, "cover") {
                            if is_portrait_cover(plugin_cover) {
                                assets.cover = Some(plugin_cover.clone());
                            }
                        }
                    }
                    assets.hero = resolve_asset(&index, "hero").ok().cloned().or(assets.hero);
                    assets.logo = resolve_asset(&index, "logo").ok().cloned().or(assets.logo);
                    assets.trailer = resolve_asset(&index, "trailer")
                        .ok()
                        .cloned()
                        .or(assets.trailer);
                    if let Ok(downloaded_theme) = resolve_asset(&index, "soundtrack") {
                        assets.theme = Some(downloaded_theme.clone());
                        if seen_track_paths.insert(downloaded_theme.canonical_path.clone()) {
                            assets.tracks.push((
                                "主题曲".into(),
                                "插件/主题曲".into(),
                                downloaded_theme.clone(),
                            ));
                        }
                    }
                    for wp in index.wallpapers() {
                        if seen_wallpaper_paths.insert(wp.canonical_path.clone()) {
                            assets.wallpapers.push(wp.clone());
                        }
                    }
                }
                Err(_) => damaged.set(true),
            }
            for (title, desc) in steam_music_tracks.into_iter().chain(local_tracks) {
                if assets.tracks.len() >= 8 {
                    break;
                }
                if seen_track_paths.insert(desc.canonical_path.clone()) {
                    assets.tracks.push((title, "官方原声".into(), desc));
                }
            }
        }
        // Keep non-override hero in wallpapers as well (deduplicated by canonical path)
        if let Some(hero) = &assets.hero {
            if seen_wallpaper_paths.insert(hero.canonical_path.clone()) {
                assets.wallpapers.insert(0, hero.clone());
            }
        }
        if let Some(capture_id) = documents
            .catalog
            .overrides
            .get(id)
            .and_then(|value| value.assets.get("background"))
            .and_then(|value| value.strip_prefix("capture:"))
        {
            if let Some(capture) = captures
                .captures
                .iter()
                .find(|item| item.id.0 == capture_id)
            {
                assets.hero = descriptor(
                    root.join(&capture.png_path),
                    root.to_path_buf(),
                    AssetKind::Hero,
                );
                if assets.hero.is_none() {
                    damaged.set(true);
                }
            } else {
                damaged.set(true);
            }
        }
        for (key, present) in [
            ("cover", assets.cover.is_some()),
            ("hero", assets.hero.is_some()),
            ("logo", assets.logo.is_some()),
            ("trailer", assets.trailer.is_some()),
            ("theme", assets.theme.is_some()),
        ] {
            if fact.assets.contains_key(key) && !present {
                damaged.set(true);
            }
        }
        if (fact.assets.contains_key("background") && assets.hero.is_none())
            || (fact.assets.contains_key("video") && assets.trailer.is_none())
            || (fact.assets.contains_key("soundtrack") && assets.theme.is_none())
        {
            damaged.set(true);
        }
        prepared.insert(id.clone(), assets);
    }
    Ok((prepared, damaged.get()))
}

fn initial_media(
    platform: &shell_win::platform::WinPlatform,
    root: &std::path::Path,
    documents: &coordinator::StartupDocuments,
    registry: &media_proto::MediaRegistry,
    games: &mut std::collections::BTreeMap<shell_core::ids::GameId, coordinator::GameProjection>,
) -> Result<bool, String> {
    let (prepared, mut damaged) = prepare_game_media(platform, root, documents, games)?;
    for (id, assets) in prepared {
        if let Some(game) = games.get_mut(&id) {
            let mut register = |value: Option<shell_core::ports::AssetDescriptor>| {
                value.and_then(|d| match registry.register(d) {
                    Ok(url) => Some(url),
                    Err(_) => {
                        damaged = true;
                        None
                    }
                })
            };
            game.media.cover = register(assets.cover);
            game.media.hero = register(assets.hero);
            game.media.logo = register(assets.logo);
            game.media.trailer = register(assets.trailer);
            game.media.theme = register(assets.theme);
            game.media.wallpapers = assets
                .wallpapers
                .into_iter()
                .filter_map(|d| register(Some(d)))
                .collect();
            game.media.tracks = assets
                .tracks
                .into_iter()
                .filter_map(|(title, source, d)| {
                    register(Some(d)).map(|url| dto::GameTrack { title, url, source })
                })
                .collect();
        }
    }
    Ok(damaged)
}

/// The persisted level is kept by PerfRuntime; a hidden overlay must not sample.
fn restore_hidden_perf(
    backend: &dyn shell_core::ports::PerfBackend,
) -> Result<(), error::IpcError> {
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    backend.set_level(shell_core::ports::PerfLevel::Off, None, tx)?;
    Ok(())
}

/// Acquire the primary lease before creating the data root or platform.
pub fn run() -> Result<(), String> {
    use shell_core::{
        catalog::game_config::OverrideField,
        ports::{ControllerProfile, GamepadEvent, PerfLevel},
    };
    use shell_win::{gamepad::NativeRoots, platform::WinPlatform};
    use std::{path::PathBuf, sync::mpsc};
    let (_instance, wake) = match single_instance::acquire()
        .map_err(|_| "Unable to establish the single-instance channel".to_string())?
    {
        single_instance::Instance::Secondary => return Ok(()),
        single_instance::Instance::Primary(instance, wake) => (instance, wake),
    };
    let legacy_parent = PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| "Local application data directory is unavailable".to_string())?,
    )
    .join("ModularShell");
    let data_root = legacy_parent.join("console");
    let executable = std::env::current_exe()
        .map_err(|_| "Application executable directory is unavailable".to_string())?;
    let executable_root = executable
        .parent()
        .ok_or_else(|| "Application executable directory is unavailable".to_string())?
        .to_path_buf();
    let roots = NativeRoots {
        resource_root: executable_root.clone(),
        executable_root,
    };
    // Migrate/read settings before constructing the input backend so SDL selection
    // reflects the persisted preference even on the first migrated launch.
    let bootstrap_fs = shell_win::fs::WinStorageFs::new(data_root.clone())
        .map_err(|_| "Unable to initialize storage".to_string())?;
    let mut documents = coordinator::initialize_documents(
        &bootstrap_fs,
        &data_root,
        &legacy_parent,
        chrono::Utc::now().timestamp_millis(),
    )
    .map_err(|e| e.message)?;
    shell_win::steam_http::set_app_proxy(
        &documents.settings.preferences.app_proxy_mode,
        documents.settings.preferences.app_proxy_url.as_deref(),
    );
    let platform = Arc::new(
        WinPlatform::with_gamepad_enabled(
            data_root.clone(),
            roots,
            documents.settings.enable_sdl_gamepad,
        )
        .map_err(|_| "Unable to initialize the platform services".to_string())?,
    );
    drop(bootstrap_fs);

    let (gamepad_tx, gamepad_rx) = mpsc::sync_channel(64);
    let gamepad_subscription = platform
        .ports
        .gamepad
        .start(gamepad_tx)
        .map_err(|_| "Unable to start gamepad input".to_string())?;
    let handle_cell: Arc<OnceLock<tauri::AppHandle>> = Arc::new(OnceLock::new());
    let events_handle = handle_cell.clone();
    std::thread::spawn(move || {
        while let Ok(event) = gamepad_rx.recv() {
            let Some(app) = events_handle.get() else {
                continue;
            };
            if let GamepadEvent::Action(action) = &event {
                if let Some(idle) = app.try_state::<commands::power::IdleSleep>() {
                    idle.activity();
                }
                if shell_win::plugins::PluginRuntime::media_state().phase
                    != dto::MediaLaunchPhase::Running
                {
                    window_orchestrator::handle_gamepad_action(app, action.clone());
                }
            }
            if let GamepadEvent::DevicesChanged(devices) = event {
                let Ok(devices) = device_views(devices) else {
                    continue;
                };
                if let Some(coordinator) = app.try_state::<coordinator::AppCoordinator>() {
                    if let Ok(commit) = coordinator.commit(
                        |state| {
                            state.snapshot.controllers = devices;
                            Ok(false)
                        },
                        |_| Ok(()),
                        vec![],
                    ) {
                        let _ = app.emit("gamepad:devices_changed", commit);
                    }
                }
            }
        }
    });
    let (system_tx, system_rx) = mpsc::sync_channel(64);
    let system_subscription = platform
        .ports
        .system
        .subscribe(system_tx)
        .map_err(|_| "Unable to observe system events".to_string())?;
    let system_handle = handle_cell.clone();
    std::thread::spawn(move || loop {
        match system_rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(event) => {
                if let Some(app) = system_handle.get() {
                    if let Some(coordinator) = app.try_state::<coordinator::AppCoordinator>() {
                        if let Err(error) =
                            handle_network_event(&event, &coordinator, network_online)
                        {
                            eprintln!("Network status refresh failed: {error}");
                            if let Err(emit_error) = app.emit(
                                "window:diagnostic",
                                serde_json::json!({
                                    "message": "Unable to refresh network status"
                                }),
                            ) {
                                eprintln!("Unable to publish network diagnostic: {emit_error}");
                            }
                        }
                    }
                    match event {
                        shell_core::ports::SystemEvent::Wake => {
                            if let Some(idle) = app.try_state::<commands::power::IdleSleep>() {
                                idle.activity();
                            }
                            window_orchestrator::resume_from_sleep(app.clone());
                        }
                        shell_core::ports::SystemEvent::UserActivity => {
                            if let Some(idle) = app.try_state::<commands::power::IdleSleep>() {
                                idle.activity();
                            }
                        }
                        _ => {}
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(app) = system_handle.get() {
                    if let (Some(idle), Some(coordinator), Some(runtime)) = (
                        app.try_state::<commands::power::IdleSleep>(),
                        app.try_state::<coordinator::AppCoordinator>(),
                        app.try_state::<commands::session::SessionRuntime>(),
                    ) {
                        let _launch = runtime.launch.lock().expect("launch lock poisoned");
                        if idle.should_sleep(&coordinator) {
                            let generation = idle.generation();
                            let platform = app.state::<Arc<WinPlatform>>();
                            match commands::power::downloads_allow_sleep(|| {
                                commands::downloads::scan_downloads(platform.as_ref())
                            }) {
                                Ok(true) => {
                                    if let Err(error) =
                                        commands::power::sleep_if_still_idle(app, generation)
                                    {
                                        idle.retry();
                                        eprintln!("Automatic sleep failed: {}", error.message);
                                    }
                                }
                                Ok(false) => idle.retry(),
                                Err(error) => {
                                    idle.retry();
                                    eprintln!(
                                        "Automatic sleep download check failed: {}",
                                        error.message
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    let global_profile = ControllerProfile {
        swap_confirm_back: false,
        deadzone: 0.25,
        rumble_strength: if documents.settings.preferences.vibration {
            1.0
        } else {
            0.0
        },
    };
    platform
        .ports
        .gamepad
        .apply_shell_profile(global_profile.clone())
        .map_err(|_| "Unable to restore gamepad settings".to_string())?;
    let initial_perf_level = match documents.settings.preferences.perf_overlay.as_str() {
        "off" => PerfLevel::Off,
        "fps" => PerfLevel::Fps,
        "standard" => PerfLevel::Standard,
        "detail" => PerfLevel::Detail,
        _ => return Err("Invalid performance setting".into()),
    };
    let perf_runtime = commands::system::PerfRuntime::new(initial_perf_level);
    coordinator::recover_startup_overrides(
        platform.ports.storage.as_ref(),
        &data_root.join("active_overrides.json"),
        platform.ports.system.as_ref(),
        &mut documents.pending_overrides,
        |field| {
            match field {
                OverrideField::Controller => platform
                    .ports
                    .gamepad
                    .apply_shell_profile(global_profile.clone())?,
                OverrideField::PerfLevel => restore_hidden_perf(platform.ports.perf.as_ref())?,
                _ => unreachable!(),
            }
            Ok(())
        },
    )
    .map_err(|e| format!("System settings recovery failed: {}", e.message))?;
    let mut games = coordinator::initial_game_projections(
        platform.ports.storage.as_ref(),
        &data_root,
        &documents,
    )
    .map_err(|e| e.message)?;
    if let Ok(Some(root)) = platform.ports.registry.steam_install_root() {
        coordinator::add_local_trophy_projections(
            platform.ports.storage.as_ref(),
            &root,
            &documents,
            &mut games,
        );
    }
    let controllers = device_views(
        platform
            .ports
            .gamepad
            .devices()
            .map_err(|_| "Unable to read controllers".to_string())?,
    )?;
    let registry = Arc::new(media_proto::MediaRegistry::default());
    let media_damaged = initial_media(
        platform.as_ref(),
        &data_root,
        &documents,
        registry.as_ref(),
        &mut games,
    )?;
    if media_damaged {
        use shell_core::{
            ids::NoticeId,
            notifications::{self, Notice, NoticeKind},
        };
        let changed = notifications::push(
            &mut documents.notifications,
            Notice {
                id: NoticeId("media:unavailable".into()),
                kind: NoticeKind::System,
                occurred_at: chrono::Utc::now().timestamp_millis(),
                read_at: None,
                title: "Some game media could not be loaded".into(),
                body: Some("Refresh the library after checking the game files.".into()),
                target: None,
            },
        )
        .map_err(|_| "Unable to record media diagnostic".to_string())?;
        if changed {
            shell_core::storage_io::save_document(
                platform.ports.storage.as_ref(),
                &data_root.join("notifications.json"),
                &documents.notifications,
            )
            .map_err(|_| "Unable to save media diagnostic".to_string())?;
        }
    }
    let mut snapshot = coordinator::project_documents(
        &documents,
        coordinator::ProjectionInputs {
            games,
            controllers,
            downloads: Vec::new(),
            online: network_online()?,
        },
    )
    .map_err(|e| e.message)?;
    commands::settings::apply_initial_boot_media(
        platform.ports.storage.as_ref(),
        &data_root,
        &documents.settings,
        registry.as_ref(),
        &mut snapshot,
    );
    let builder = media_proto::register_protocol(
        tauri::Builder::default(),
        registry.clone(),
        "http://tauri.localhost".into(),
    )
    .plugin(
        tauri::plugin::Builder::<tauri::Wry>::new("navigation-policy")
            .on_navigation(|webview, url| match webview.label() {
                "steam-auth" => trusted_steam_auth_navigation(url),
                "psn-auth" => trusted_psn_auth_navigation(url),
                "xbox-auth" => trusted_xbox_auth_navigation(url),
                "epic-auth" => trusted_epic_auth_navigation(url),
                _ => trusted_navigation(url),
            })
            .build(),
    );
    let runtime_platform = platform.clone();
    let app = builder
        .invoke_handler(tauri::generate_handler![
            coordinator::get_app_snapshot,
            window_orchestrator::host::presentation_set_mode,
            window_orchestrator::host::presentation_dismiss_celebration,
            window_orchestrator::host::window_suspend_ack,
            window_orchestrator::host::window_ready_ack,
            window_orchestrator::host::debug_toggle_fullscreen,
            commands::library::library_refresh,
            commands::news::games_get_news,
            commands::news::games_get_dlc,
            commands::news::games_open_steam_store,
            commands::plugins::plugins_list,
            commands::plugins::plugins_set_enabled,
            commands::plugins::plugins_update_config,
            commands::plugins::plugins_run_media_sync,
            commands::plugins::media_plugin_launch,
            commands::plugins::media_plugin_wait_more,
            commands::plugins::media_plugin_cancel,
            commands::plugins::media_plugin_ack_exit,
            commands::plugins::media_plugin_state,
            commands::plugins::media_plugin_rediscover,
            commands::accounts::accounts_list,
            commands::accounts::accounts_begin_login,
            commands::accounts::accounts_submit_psn_npsso,
            commands::accounts::accounts_disconnect,
            commands::accounts::accounts_sync,
            commands::accounts::accounts_import_avatar,
            commands::accounts::accounts_reset_avatar,
            commands::library::local_browse_dir,
            commands::library::local_scan_folder,
            commands::library::local_add_games,
            commands::library::library_toggle_favorite,
            commands::library::library_set_hidden,
            commands::library::collections_upsert,
            commands::library::collections_delete,
            commands::library::collections_assign,
            commands::library::notes_get,
            commands::library::notes_save,
            commands::session::system_recovery_get,
            commands::session::system_recovery_retry,
            commands::session::session_launch_game,
            commands::session::session_focus_game,
            commands::session::session_close_game,
            commands::session::session_open_platform_overlay,
            commands::session::gamepad_test_rumble,
            commands::session::navigation_open_screen,
            commands::settings::settings_update,
            commands::settings::steam_list_local_accounts,
            commands::settings::boot_media_import,
            commands::settings::boot_media_reset,
            commands::power::power_action,
            commands::power::system_open_os_settings,
            commands::system::system_open_external_url,
            commands::trophies::trophies_get_game,
            commands::trophies::trophies_refresh,
            commands::trophies::trophies_get_cabinet,
            commands::trophies::trophies_get_archive,
            commands::trophies::trophies_preview_platinum,
            commands::notifications::notifications_list,
            commands::notifications::notifications_mark_read,
            commands::notifications::notifications_clear_read,
            commands::downloads::downloads_get_snapshot,
            commands::downloads::downloads_control,
            commands::downloads::storage_get_summary,
            commands::downloads::storage_uninstall,
            commands::system::game_config_get,
            commands::system::game_config_save,
            commands::system::display_list_capabilities,
            commands::system::display_apply,
            commands::system::audio_list_devices,
            commands::system::audio_set_output,
            commands::system::audio_set_volume,
            commands::system::network_get_status,
            commands::system::network_scan_wifi,
            commands::system::network_connect_wifi,
            commands::system::network_disconnect_wifi,
            commands::system::network_set_proxy,
            commands::system::perf_set_level,
            commands::captures::captures_list,
            commands::captures::captures_set_home_wallpaper,
            commands::captures::captures_set_game_background,
            commands::captures::captures_take_screenshot,
            commands::captures::captures_delete,
            commands::captures::captures_import_wallpaper,
            commands::captures::captures_adopt_game_wallpaper,
            commands::sync_get_status
        ])
        .on_page_load(|webview, payload| {
            if cfg!(debug_assertions) && webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished {
                let _ = webview.eval("window.addEventListener('keydown', e => { if (e.isTrusted && e.key === 'F11') { e.preventDefault(); window.__TAURI_INTERNALS__.invoke('debug_toggle_fullscreen').catch(console.error); } });");
            }
            window_orchestrator::page_load(
                webview.app_handle(),
                webview.label(),
                payload.event() == tauri::webview::PageLoadEvent::Finished,
            );
        })
        .setup(move |app| {
            app.add_capability(tauri::ipc::CapabilityBuilder::new("account-main")
                .window("main")
                .permission("allow-accounts-list")
                .permission("allow-accounts-begin-login")
                .permission("allow-accounts-submit-psn-npsso")
                .permission("allow-accounts-disconnect")
                .permission("allow-accounts-sync")
                .permission("allow-accounts-import-avatar")
                .permission("allow-accounts-reset-avatar"))?;
            let app_handle = app.handle().clone();
            let emit_handle = app_handle.clone();
            let coordinator = coordinator::AppCoordinator::new(
                coordinator::CoordinatorState {
                    snapshot,
                    documents,
                },
                Arc::new(move |event| {
                    let session_changed = event.patch.session.is_some();
                    let _ = emit_handle.emit("app:state_changed", event);
                    schedule_session_reconciliation(session_changed, || queue_session_display_reconciliation(emit_handle.clone()));
                }),
            )
            .map_err(|e| std::io::Error::other(e.message))?;
            app.manage(coordinator);
            app.manage(Arc::new(shell_win::dpapi::SecretVault::new(runtime_platform.ports.storage.clone(), data_root.clone())));
            app.manage(commands::accounts::AccountRuntime::default());
            app.manage(commands::plugins::PluginWork::default());
            app.manage(commands::SyncProgressState::default());
            app.manage(commands::CommandPaths { data_root });
            app.manage(commands::library::LocalCandidates::default());
            app.manage(Arc::new(commands::library::LibraryRefreshRuntime::default()));
            app.manage(commands::session::SessionRuntime::default());
            app.manage(commands::session::CloseGuards::default());
            app.manage(commands::session::RumbleGuard::default());
            app.manage(commands::power::PowerConfirmations::default());
            app.manage(commands::power::IdleSleep::default());
            app.manage(commands::trophies::TrophyRuntime::default());
            app.manage(Arc::new(commands::news::NewsRuntime::default()));
            app.manage(Arc::new(commands::downloads::StorageRuntime::default()));
            app.manage(perf_runtime);
            app.manage(commands::captures::CaptureRuntime::default());
            app.manage(runtime_platform);
            app.manage(registry);
            let _ = handle_cell.set(app_handle.clone());
            match window_orchestrator::host::register_hotkeys(app_handle.clone()) {
                Ok((hotkeys, errors)) => {
                    app.manage(hotkeys);
                    if !errors.is_empty() {
                        // A conflicting global hotkey (e.g. Ctrl+Alt+P taken by another desktop app)
                        // is non-fatal because Ctrl+Alt+Home, View+Menu, and Q remain available.
                        // Log instead of interrupting fullscreen startup with a modal Win32 dialog.
                        eprintln!("{}", errors.join("\n"));
                    }
                }
                Err(error) => {
                    eprintln!("{error}");
                }
            }
            window_orchestrator::initialize_windows(&app_handle).map_err(std::io::Error::other)?;
            commands::library::start_automatic_refresh(app_handle.clone());
            std::thread::spawn(move || {
                while wake.recv().is_ok() {
                    window_orchestrator::wake_main(app_handle.clone());
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|e| format!("Unable to start application: {e}"))?;
    // Retain the primary lease and backend subscriptions for the event-loop lifetime.
    let _subscriptions = (gamepad_subscription, system_subscription);
    app.run(|handle, event| match event {
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed,
            ..
        } if label == "main" => {
            shell_win::plugins::PluginRuntime::request_shutdown();
            for aux in ["overlay", "steam-auth"] {
                if let Some(win) = handle.get_webview_window(aux) {
                    let _ = win.destroy();
                }
            }
            handle.exit(0);
        }
        tauri::RunEvent::Exit => {
            shell_win::plugins::PluginRuntime::request_shutdown();
            handle
                .state::<Arc<commands::downloads::StorageRuntime>>()
                .stop_download_observer();
        }
        _ => {}
    });
    Ok(())
}

pub fn show_startup_error(message: &str) {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let text: Vec<u16> = OsStr::new(message).encode_wide().chain(Some(0)).collect();
    let title: Vec<u16> = OsStr::new("SOFALUD").encode_wide().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

#[cfg(test)]
mod media_projection_tests {
    use super::*;
    use shell_core::{
        catalog::{GameFact, LaunchMetadata},
        ids::GameId,
        ports::Platform,
    };
    #[test]
    fn network_events_publish_only_verified_online_changes() {
        use shell_core::ports::SystemEvent;
        use std::sync::Mutex;
        let docs = coordinator::StartupDocuments::default();
        let snapshot = coordinator::project_documents(
            &docs,
            coordinator::ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let coordinator = coordinator::AppCoordinator::new(
            coordinator::CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        )
        .unwrap();
        handle_network_event(&SystemEvent::Wake, &coordinator, || {
            panic!("unrelated event must not probe")
        })
        .unwrap();
        handle_network_event(&SystemEvent::NetworkChanged, &coordinator, || Ok(true)).unwrap();
        handle_network_event(&SystemEvent::NetworkChanged, &coordinator, || Ok(true)).unwrap();
        assert!(coordinator.snapshot().online);
        assert_eq!(coordinator.snapshot().rev, 2);
        assert!(
            handle_network_event(&SystemEvent::NetworkChanged, &coordinator, || Err(
                "query failed".into()
            ))
            .is_err()
        );
        assert!(coordinator.snapshot().online);
        handle_network_event(&SystemEvent::NetworkChanged, &coordinator, || Ok(false)).unwrap();
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].patch.online, Some(true));
        assert_eq!(events[1].patch.online, None);
        assert_eq!(events[2].patch.online, None);
        assert_eq!(events[3].patch.online, Some(false));
        assert_eq!(events[3].rev, 4);
        assert!(events
            .iter()
            .all(|event| event.invalidated_domains == vec![dto::InvalidatedDomain::Network]));
    }
    #[test]
    fn successful_session_commits_schedule_reconciliation_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let docs = coordinator::StartupDocuments::default();
        let snapshot = coordinator::project_documents(
            &docs,
            coordinator::ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let scheduled = count.clone();
        let coordinator = coordinator::AppCoordinator::new(
            coordinator::CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(move |event| {
                schedule_session_reconciliation(event.patch.session.is_some(), || {
                    scheduled.fetch_add(1, Ordering::SeqCst);
                });
            }),
        )
        .unwrap();
        coordinator
            .commit(
                |state| {
                    state.snapshot.session.session_id = Some("running".into());
                    state.snapshot.session.lifecycle = dto::SessionLifecycle::Launching;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        coordinator
            .commit(
                |state| {
                    state.documents.settings.preferences.dnd = true;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let failed = coordinator.commit(
            |state| {
                state.snapshot.session = dto::SessionView::default();
                Ok(true)
            },
            |_| Err(commands::invalid()),
            vec![],
        );
        assert!(failed.is_err());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn downloaded_game_media_is_indexed_and_registered() {
        let root = std::env::temp_dir().join(format!(
            "downloaded-media-{}",
            commands::power::token().unwrap()
        ));
        let dir = root.join("game-media").join("123");
        let wp_dir = dir.join("wallpapers");
        std::fs::create_dir_all(&wp_dir).unwrap();
        for name in [
            "hero.jpg",
            "cover.png",
            "logo.webp",
            "trailer.mp4",
            "theme.mp3",
        ] {
            std::fs::write(dir.join(name), b"media").unwrap();
        }
        for name in ["sgdb_01.jpg", "steam_01.jpg", "steam_02.png", "ignored.txt"] {
            std::fs::write(wp_dir.join(name), b"wp").unwrap();
        }
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let index = shell_core::assets::discover_downloaded_assets(&fs, &root, "123").unwrap();
        let registry = media_proto::MediaRegistry::default();
        for name in ["hero", "cover", "logo", "trailer", "soundtrack"] {
            let descriptor = shell_core::assets::resolve_asset(&index, name).unwrap();
            assert!(descriptor
                .canonical_path
                .starts_with(&descriptor.allowed_root));
            assert!(registry
                .register(descriptor.clone())
                .unwrap()
                .starts_with("ms-media://"));
        }
        assert_eq!(index.wallpapers().len(), 3);
        for wp in index.wallpapers() {
            assert!(wp.canonical_path.starts_with(&wp.allowed_root));
            assert!(registry
                .register(wp.clone())
                .unwrap()
                .starts_with("ms-media://"));
        }
        assert!(shell_core::assets::discover_downloaded_assets(&fs, &root, "../123").is_err());
        drop(registry);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexed_game_projects_all_media_types_and_reuses_unchanged_handles() {
        let root = std::env::temp_dir().join(format!(
            "media-projection-{}",
            commands::power::token().unwrap()
        ));
        let install = root.join("game");
        let music_dir = install.join("game/main_menu/music/mp3");
        std::fs::create_dir_all(&music_dir).unwrap();
        let paths = [
            ("cover", install.join("cover.png")),
            ("hero", install.join("hero.png")),
            ("logo", install.join("logo.png")),
            ("trailer", install.join("trailer.mp4")),
            ("theme", music_dir.join("theme.mp3")),
        ];
        for (_, path) in &paths {
            std::fs::write(path, b"media").unwrap();
        }
        let roots = shell_win::gamepad::NativeRoots {
            resource_root: root.clone(),
            executable_root: root.clone(),
        };
        let platform =
            shell_win::platform::WinPlatform::with_gamepad_enabled(root.join("data"), roots, false)
                .unwrap();
        let mut docs = coordinator::StartupDocuments::default();
        let id = GameId("local:test".into());
        docs.catalog.facts.insert(
            id.clone(),
            GameFact {
                description: None,
                developers: vec![],
                publishers: vec![],
                release_date: None,
                metacritic: None,
                zh_supported: false,
                zh_audio: false,
                controller_support: None,
                modes: vec![],
                required_age: None,
                dlc_count: 0,
                id: id.clone(),
                platform: Platform::Local,
                source_id: "test".into(),
                title: "Test".into(),
                tags: vec![],
                installed: true,
                install_root: Some(install.to_string_lossy().into_owned()),
                install_bytes: None,
                launch: LaunchMetadata::Local {
                    executable: install.join("game.exe").to_string_lossy().into_owned(),
                    arguments: vec![],
                    working_directory: None,
                },
                assets: paths
                    .iter()
                    .map(|(key, path)| (key.to_string(), path.to_string_lossy().into_owned()))
                    .collect(),
            },
        );
        let broken_id = GameId("local:zbroken".into());
        let broken_playlist = install.join("broken.m3u8");
        std::fs::write(
            &broken_playlist,
            b"#EXTM3U\nhttps://outside.invalid/video.ts\n",
        )
        .unwrap();
        let mut broken = docs.catalog.facts[&id].clone();
        broken.id = broken_id.clone();
        broken.assets = [
            (
                "cover".to_owned(),
                install.join("missing.png").to_string_lossy().into_owned(),
            ),
            (
                "trailer".to_owned(),
                broken_playlist.to_string_lossy().into_owned(),
            ),
        ]
        .into_iter()
        .collect();
        docs.catalog.facts.insert(broken_id.clone(), broken);
        let mut games = coordinator::initial_game_projections(
            platform.ports.storage.as_ref(),
            &root.join("data"),
            &docs,
        )
        .unwrap();
        let registry = media_proto::MediaRegistry::default();
        assert!(
            initial_media(&platform, &root.join("data"), &docs, &registry, &mut games).unwrap()
        );
        assert!(games.contains_key(&broken_id));
        assert!(games[&broken_id].media.cover.is_none());
        assert!(games[&broken_id].media.trailer.is_none());
        let game = &games[&id];
        assert!([
            &game.media.cover,
            &game.media.hero,
            &game.media.logo,
            &game.media.trailer,
            &game.media.theme
        ]
        .iter()
        .all(|url| url
            .as_ref()
            .is_some_and(|url| url.starts_with("ms-media://localhost/"))));
        let before = game.media.clone();
        initial_media(&platform, &root.join("data"), &docs, &registry, &mut games).unwrap();
        assert_eq!(games[&id].media, before);
        let cover = prepare_game_media(&platform, &root.join("data"), &docs, &games)
            .unwrap()
            .0
            .remove(&id)
            .unwrap()
            .cover
            .unwrap();
        let snapshot = coordinator::project_documents(
            &docs,
            coordinator::ProjectionInputs {
                games,
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let coordinator = coordinator::AppCoordinator::new(
            coordinator::CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| panic!("unchanged refresh emitted a state event")),
        )
        .unwrap();
        let commit = coordinator
            .commit_with_media(
                &registry,
                |state, tx| {
                    let url = tx.register(cover, false).unwrap();
                    state.snapshot.games[0].media.cover = Some(url);
                    Ok(false)
                },
                |_| panic!("unchanged refresh persisted"),
                vec![],
            )
            .unwrap();
        assert_eq!(commit.rev, 0);
        drop(platform);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn startup_perf_recovery_keeps_hidden_sampler_off_and_propagates_failure() {
        use shell_core::ports::{
            EventSink, PerfBackend, PerfLevel, PerfSample, PortResult, Subscription,
        };
        struct Backend {
            calls: std::sync::Mutex<Vec<PerfLevel>>,
            fail: bool,
        }
        impl PerfBackend for Backend {
            fn set_level(
                &self,
                level: PerfLevel,
                _session: Option<&shell_core::ids::SessionId>,
                _sink: EventSink<PerfSample>,
            ) -> PortResult<Option<Box<dyn Subscription>>> {
                self.calls.lock().unwrap().push(level);
                if self.fail {
                    return Err(shell_core::error::CoreError::new(
                        shell_core::error::ErrorCode::Io,
                        "restore failed",
                        true,
                    ));
                }
                Ok(None)
            }
            fn stop(&self) -> PortResult<()> {
                Ok(())
            }
        }
        let backend = Backend {
            calls: std::sync::Mutex::new(Vec::new()),
            fail: false,
        };
        super::restore_hidden_perf(&backend).unwrap();
        assert_eq!(*backend.calls.lock().unwrap(), vec![PerfLevel::Off]);
        let failing = Backend {
            calls: std::sync::Mutex::new(Vec::new()),
            fail: true,
        };
        assert!(super::restore_hidden_perf(&failing).is_err());
        assert_eq!(*failing.calls.lock().unwrap(), vec![PerfLevel::Off]);
    }
}
