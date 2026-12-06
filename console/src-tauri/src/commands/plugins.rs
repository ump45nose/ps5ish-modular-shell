use super::{library, main_only, CommandPaths};
use crate::{
    coordinator::{AppCoordinator, GameProjection},
    dto::{Commit, InvalidatedDomain, MediaLaunchPhase, MediaLaunchSnapshot, PluginView, Read},
    error::IpcError,
    media_proto::MediaRegistry,
};
use shell_core::{ids::GameId, ports::Platform};
use shell_win::{platform::WinPlatform, plugins::PluginRuntime};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{Emitter, Manager, WebviewWindow};

#[derive(Default)]
pub struct PluginWork {
    queue: Mutex<Queue>,
}
#[derive(Default)]
struct Queue {
    running: bool,
    all: bool,
    plugins: bool,
    ids: BTreeSet<String>,
}
fn directories(root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let packaged = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("plugins")));
    if cfg!(debug_assertions) && packaged.as_ref().is_none_or(|p| !p.is_dir()) {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../plugins"));
    }
    if let Some(p) = packaged {
        dirs.push(p);
    }
    dirs.push(root.join("plugins"));
    dirs
}
fn notify(c: &AppCoordinator) -> Result<Commit, IpcError> {
    c.commit(|_| Ok(true), |_| Ok(()), vec![InvalidatedDomain::Plugins])
}
fn blocking_error() -> IpcError {
    shell_core::error::CoreError::new(
        shell_core::error::ErrorCode::Io,
        "Plugin operation failed",
        true,
    )
    .into()
}
#[tauri::command]
pub async fn plugins_list(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<Read<Vec<PluginView>>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let data = PluginRuntime::list_views(
            platform.ports.storage.as_ref(),
            &directories(&paths.data_root),
            &paths.data_root,
        )?;
        Ok(Read {
            rev: app.state::<AppCoordinator>().snapshot().rev,
            data,
        })
    })
    .await
    .map_err(|_| blocking_error())?
}
#[tauri::command]
pub async fn plugins_set_enabled(
    window: WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    enabled: bool,
) -> Result<Read<PluginView>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let data = PluginRuntime::set_enabled(
            platform.ports.storage.as_ref(),
            &directories(&paths.data_root),
            &paths.data_root,
            &id,
            enabled,
        )?;
        Ok(Read {
            rev: notify(&app.state::<AppCoordinator>())?.rev,
            data,
        })
    })
    .await
    .map_err(|_| blocking_error())?
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigArgs {
    id: String,
    #[serde(default, deserialize_with = "present")]
    api_key: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    binary_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    service_url: Option<Option<String>>,
}
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    <Option<String> as serde::Deserialize>::deserialize(d).map(Some)
}
#[tauri::command]
pub async fn plugins_update_config(
    window: WebviewWindow,
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<Read<PluginView>, IpcError> {
    main_only(window.label())?;
    let tauri::ipc::InvokeBody::Json(body) = request.body() else {
        return Err(super::invalid());
    };
    let args: ConfigArgs = serde_json::from_value(body.clone()).map_err(|_| super::invalid())?;
    tauri::async_runtime::spawn_blocking(move || {
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let data = PluginRuntime::update_config(
            platform.ports.storage.as_ref(),
            &directories(&paths.data_root),
            &paths.data_root,
            &args.id,
            args.api_key,
            args.binary_path,
            args.service_url,
        )?;
        Ok(Read {
            rev: notify(&app.state::<AppCoordinator>())?.rev,
            data,
        })
    })
    .await
    .map_err(|_| blocking_error())?
}

fn media_view(app: &tauri::AppHandle, id: &str) -> Result<PluginView, IpcError> {
    if !matches!(id, "embyview" | "emby-web") {
        return Err(super::invalid());
    }
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    PluginRuntime::list_views(
        platform.ports.storage.as_ref(),
        &directories(&paths.data_root),
        &paths.data_root,
    )?
    .into_iter()
    .find(|v| v.id == id)
    .ok_or_else(super::invalid)
}
fn record_opened(app: &tauri::AppHandle, id: &str) -> Result<(), IpcError> {
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    PluginRuntime::record_opened(
        platform.ports.storage.as_ref(),
        &directories(&paths.data_root),
        &paths.data_root,
        id,
    )?;
    notify(&app.state::<AppCoordinator>())?;
    Ok(())
}
static MAIN_HIDDEN_FOR_MEDIA: AtomicBool = AtomicBool::new(false);

fn sync_main_window_for_media(app: &tauri::AppHandle, phase: MediaLaunchPhase) {
    let handle = app.clone();
    if phase == MediaLaunchPhase::Running {
        let _ = app.run_on_main_thread(move || {
            if PluginRuntime::media_state().phase != MediaLaunchPhase::Running {
                return;
            }
            if let Some(main) = handle.get_webview_window("main") {
                if main.is_visible().unwrap_or(false) {
                    MAIN_HIDDEN_FOR_MEDIA.store(true, Ordering::SeqCst);
                    let _ = main.hide();
                }
            }
            let _ = PluginRuntime::focus_active_media_window();
        });
    } else {
        let _ = app.run_on_main_thread(move || {
            if PluginRuntime::media_state().phase == MediaLaunchPhase::Running {
                return;
            }
            if MAIN_HIDDEN_FOR_MEDIA.swap(false, Ordering::SeqCst) {
                if let Some(main) = handle.get_webview_window("main") {
                    let _ = main.show();
                    let _ = main.unminimize();
                    let _ = main.set_focus();
                    if let Ok(hwnd) = main.hwnd() {
                        PluginRuntime::foreground_window(hwnd.0 as usize, true);
                    }
                }
            }
        });
    }
}
fn emit_media(app: &tauri::AppHandle, snapshot: MediaLaunchSnapshot) {
    sync_main_window_for_media(app, snapshot.phase);
    let _ = app.emit("media-launch-state", snapshot);
}
#[tauri::command]
pub async fn media_plugin_launch(
    window: WebviewWindow,
    app: tauri::AppHandle,
    id: String,
) -> Result<MediaLaunchSnapshot, IpcError> {
    main_only(window.label())?;
    let hwnd = window.hwnd().map_err(|_| blocking_error())?.0 as usize;
    tauri::async_runtime::spawn_blocking(move || {
        let view = media_view(&app, &id)?;
        if !view.enabled {
            return Err(super::invalid());
        }
        if id == "emby-web" {
            if matches!(
                PluginRuntime::media_state().phase,
                MediaLaunchPhase::Launching
                    | MediaLaunchPhase::Running
                    | MediaLaunchPhase::Unresponsive
            ) {
                return Err(super::invalid());
            }
            PluginRuntime::open_web(view.service_url.as_deref().ok_or_else(super::invalid)?)?;
            record_opened(&app, &id)?;
            return Ok(MediaLaunchSnapshot::default());
        }
        let path = view
            .resolved_binary_path
            .as_deref()
            .map(Path::new)
            .and_then(|p| p.canonicalize().ok());
        let event_app = app.clone();
        let snapshot =
            PluginRuntime::media_launch(path.as_deref(), hwnd, move |s| emit_media(&event_app, s))?;
        if snapshot.phase != MediaLaunchPhase::NotFound {
            record_opened(&app, &id)?;
        }
        Ok(snapshot)
    })
    .await
    .map_err(|_| blocking_error())?
}
#[tauri::command]
pub fn media_plugin_wait_more(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<MediaLaunchSnapshot, IpcError> {
    main_only(window.label())?;
    Ok(PluginRuntime::media_wait_more(|s| emit_media(&app, s))?)
}
#[tauri::command]
pub fn media_plugin_cancel(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<MediaLaunchSnapshot, IpcError> {
    main_only(window.label())?;
    let hwnd = window.hwnd().map_err(|_| blocking_error())?.0 as usize;
    Ok(PluginRuntime::media_cancel(hwnd, |s| emit_media(&app, s))?)
}
#[tauri::command]
pub fn media_plugin_ack_exit(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<MediaLaunchSnapshot, IpcError> {
    main_only(window.label())?;
    Ok(PluginRuntime::media_ack_exit(|s| emit_media(&app, s))?)
}
#[tauri::command]
pub fn media_plugin_state(window: WebviewWindow) -> Result<MediaLaunchSnapshot, IpcError> {
    main_only(window.label())?;
    Ok(PluginRuntime::media_state())
}
#[tauri::command]
pub async fn media_plugin_rediscover(
    window: WebviewWindow,
    app: tauri::AppHandle,
    id: String,
) -> Result<Read<PluginView>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let data = media_view(&app, &id)?;
        Ok(Read {
            rev: notify(&app.state::<AppCoordinator>())?.rev,
            data,
        })
    })
    .await
    .map_err(|_| blocking_error())?
}
#[tauri::command]
pub async fn plugins_run_media_sync(
    window: WebviewWindow,
    game_id: Option<String>,
    app: tauri::AppHandle,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        if let Some(id) = &game_id {
            if !coordinator.read(|s| {
                s.documents
                    .catalog
                    .facts
                    .get(&GameId(id.clone()))
                    .is_some_and(|f| f.platform == Platform::Steam)
            }) {
                return Err(super::invalid());
            }
        }
        let rev = coordinator.snapshot().rev;
        start_media_sync(app.clone(), game_id, true);
        Ok(Commit { rev })
    })
    .await
    .map_err(|_| blocking_error())?
}
pub(super) fn start_media_sync(app: tauri::AppHandle, game_id: Option<String>, plugins: bool) {
    let work = app.state::<PluginWork>();
    let mut q = work.queue.lock().expect("plugin queue poisoned");
    if let Some(id) = game_id {
        if !q.all {
            q.ids.insert(id);
        }
    } else {
        q.all = true;
        q.ids.clear();
    }
    q.plugins |= plugins;
    if q.running {
        return;
    }
    q.running = true;
    drop(q);
    std::thread::spawn(move || loop {
        let work = app.state::<PluginWork>();
        let (all, ids, plugins) = {
            let mut q = work.queue.lock().expect("plugin queue poisoned");
            if !q.all && q.ids.is_empty() {
                q.running = false;
                break;
            }
            (
                std::mem::take(&mut q.all),
                std::mem::take(&mut q.ids),
                std::mem::take(&mut q.plugins),
            )
        };
        let coordinator = app.state::<AppCoordinator>();
        let games = coordinator.read(|s| {
            s.documents
                .catalog
                .facts
                .values()
                .filter(|f| {
                    f.platform == Platform::Steam && ((all && f.installed) || ids.contains(&f.id.0))
                })
                .map(|f| (f.id.clone(), f.source_id.clone(), f.title.clone()))
                .collect::<Vec<_>>()
        });
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let media = app.state::<Arc<MediaRegistry>>();
        let sync_state = app.state::<super::SyncProgressState>();
        let dirs = directories(&paths.data_root);
        let total = games.len() as u32;
        let phase_label = if plugins {
            "正在同步已安装游戏媒体与壁纸"
        } else {
            "正在拉取已安装游戏官方媒体与壁纸"
        };
        sync_state.update_media(&app, |s| {
            s.running = true;
            s.phase = Some(phase_label.into());
            s.current = 0;
            s.total = total;
            s.succeeded = 0;
            s.failed = 0;
            s.current_game = None;
            s.last_error = None;
        });
        let mut succeeded = 0u32;
        let mut failed = 0u32;
        let mut last_error: Option<String> = None;
        for (idx, (id, app_id, title)) in games.into_iter().enumerate() {
            if PluginRuntime::is_shutting_down() {
                break;
            }
            if app_id.is_empty() || !app_id.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            sync_state.update_media(&app, |s| {
                s.current_game = Some(title.clone());
            });
            let fs = platform.ports.storage.as_ref();
            let cache_path = paths
                .data_root
                .join("cache/store_meta")
                .join(format!("{app_id}.json"));
            let mut cache = fs.read_limited(&cache_path, 4 * 1024 * 1024).ok();
            if cache.is_none() && !all {
                let api = platform.ports.steam_api.clone();
                if tauri::async_runtime::block_on(api.store_appdetails(&app_id)).is_ok() {
                    cache = fs.read_limited(&cache_path, 4 * 1024 * 1024).ok();
                }
            }
            let old = coordinator.read(|s| {
                s.snapshot
                    .games
                    .iter()
                    .find(|g| g.id == id.0)
                    .map(|g| g.media.clone())
            });
            let Some(old) = old else { continue };
            let game_media_root = fs.canonicalize(&paths.data_root.join("game-media")).ok();
            let has_healthy_official_cover = old
                .cover
                .as_deref()
                .and_then(|url| media.descriptor_for_url(url))
                .filter(|desc| {
                    let name = desc
                        .canonical_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    !(game_media_root
                        .as_deref()
                        .is_some_and(|gm| desc.canonical_path.starts_with(gm))
                        && name.starts_with("cover."))
                })
                .and_then(|desc| fs.read_limited(&desc.canonical_path, 256 * 1024).ok())
                .is_some_and(|bytes| shell_core::plugins::is_valid_portrait_cover(&bytes));
            let existing = shell_win::plugins::ExistingGameMedia {
                has_official_cover: has_healthy_official_cover,
                has_hero: old.hero.is_some(),
                has_logo: old.logo.is_some(),
                has_trailer: old.trailer.is_some(),
                has_theme: old.theme.is_some(),
            };
            let official = PluginRuntime::sync_official_media(
                fs,
                &paths.data_root,
                &app_id,
                cache.as_deref(),
                existing,
            );
            let report = if plugins {
                PluginRuntime::run_enabled_plugins(
                    fs,
                    &dirs,
                    &paths.data_root,
                    &app_id,
                    &title,
                    existing,
                )
            } else {
                Default::default()
            };
            if let Some(err) = report.last_error {
                failed += 1;
                last_error = Some(err);
            } else {
                succeeded += 1;
            }
            if report.state_changed {
                if let Err(e) = notify(&coordinator) {
                    eprintln!("Plugin status update failed: {}", e.message);
                }
            }
            if official.updated || report.updated {
                if let Err(e) = refresh_media(&app, &id, &app_id) {
                    eprintln!("Plugin media update failed: {}", e.message);
                }
            }
            sync_state.update_media(&app, |s| {
                s.current = (idx + 1) as u32;
                s.succeeded = succeeded;
                s.failed = failed;
                s.last_error = last_error.clone();
            });
        }
        sync_state.update_media(&app, |s| {
            s.running = false;
            s.phase = Some("媒体同步完成".into());
            s.current_game = None;
            s.last_error = last_error.clone();
        });
    });
}
fn refresh_media(app: &tauri::AppHandle, id: &GameId, app_id: &str) -> Result<(), IpcError> {
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let media = app.state::<Arc<MediaRegistry>>();
    let (docs, old) = coordinator.read(|s| {
        (
            s.documents.clone(),
            s.snapshot.games.iter().find(|g| g.id == id.0).cloned(),
        )
    });
    let Some(game) = old else { return Ok(()) };
    let mut projections = BTreeMap::new();
    projections.insert(
        id.clone(),
        GameProjection {
            can_start: game.can_start,
            can_install: game.can_install,
            platinum: game.platinum,
            trophy_progress: game.trophy_progress.clone(),
            media: game.media.clone(),
        },
    );
    let (prepared, mut damaged) =
        crate::prepare_game_media(platform.as_ref(), &paths.data_root, &docs, &projections)
            .map_err(|_| super::invalid())?;
    coordinator.commit_with_media(
        media.as_ref(),
        |state, tx| {
            if !state
                .documents
                .catalog
                .facts
                .get(id)
                .is_some_and(|f| f.platform == Platform::Steam && f.source_id == app_id)
                || state.documents.catalog.overrides.get(id) != docs.catalog.overrides.get(id)
                || state
                    .snapshot
                    .games
                    .iter()
                    .find(|g| g.id == id.0)
                    .is_none_or(|g| g.media != game.media)
            {
                return Ok(false);
            }
            let captures = state
                .documents
                .catalog
                .overrides
                .get(id)
                .and_then(|v| v.assets.get("background"))
                .filter(|v| v.starts_with("capture:"))
                .map(|_| BTreeSet::from([id.clone()]))
                .unwrap_or_default();
            library::replace_scanned_media(tx, prepared, &mut projections, &captures, &mut damaged);
            let previous = state.snapshot.games.clone();
            apply_media(
                &mut state.snapshot.games,
                id,
                projections.remove(id).expect("projection exists").media,
            );
            tx.sync_game_assets(
                library::revocable_media_urls(&previous, &state.documents),
                library::media_urls(&state.snapshot.games),
            );
            Ok(state.snapshot.games != previous)
        },
        |_| Ok(()),
        vec![],
    )?;
    if damaged {
        eprintln!("Some refreshed game media could not be loaded");
    }
    Ok(())
}
fn apply_media(games: &mut [crate::dto::GameView], id: &GameId, media: crate::dto::GameMedia) {
    if let Some(game) = games.iter_mut().find(|game| game.id == id.0) {
        game.media = media;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_preserves_three_states() {
        for (value, expected) in [
            (serde_json::json!({"id":"a"}), None),
            (
                serde_json::json!({"id":"a", "apiKey":null,"binaryPath":null,"serviceUrl":null}),
                Some(None),
            ),
            (
                serde_json::json!({"id":"a", "apiKey":"x","binaryPath":"x","serviceUrl":"x"}),
                Some(Some("x".to_string())),
            ),
        ] {
            let args: ConfigArgs = serde_json::from_value(value).unwrap();
            assert_eq!(args.api_key, expected);
            assert_eq!(args.binary_path, expected);
            assert_eq!(args.service_url, expected);
        }
    }
    #[test]
    fn media_projection_updates_only_selected_game() {
        let game: crate::dto::GameView = serde_json::from_value(serde_json::json!({
            "id":"steam:1", "source":"steam", "title":"Game", "genres":[], "description":null,
            "developers":[], "publishers":[], "releaseDate":null, "metacritic":null,
            "installed":true, "canStart":true, "canInstall":false, "favorite":false,
            "playtimeSeconds":0, "lastPlayedAt":null, "sizeBytes":null, "platinum":false,
            "trophyProgress":null, "media":{"cover":null,"hero":"capture","logo":null,"trailer":null,"theme":null}
        })).unwrap();
        let mut games = vec![
            game.clone(),
            crate::dto::GameView {
                id: "steam:2".into(),
                ..game.clone()
            },
        ];
        let mut media = game.media.clone();
        media.cover = Some("cover".into());
        media.trailer = Some("trailer".into());
        apply_media(&mut games, &GameId(game.id.clone()), media.clone());
        assert_eq!(games[0].media, media);
        assert_eq!(games[0].media.hero.as_deref(), Some("capture"));
        assert_eq!(games[1].media, game.media);
    }
    #[test]
    fn commands_require_main_window() {
        assert!(main_only("main").is_ok());
        assert!(main_only("overlay").is_err());
        assert!(main_only("other").is_err());
    }
}
