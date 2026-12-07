use super::{denied, invalid, main_only, CommandPaths};
use crate::{
    coordinator::AppCoordinator,
    dto::{self, Commit, SettingsPatch},
    error::IpcError,
    media_proto::MediaRegistry,
};
use shell_core::{
    error::{CoreError, ErrorCode},
    ports::{AssetDescriptor, AssetKind, StorageFs},
    settings::{self, BootMediaConfig, SecretChange},
    storage_io::save_document,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{Manager, State, WebviewWindow};

const QUICK: &[&str] = &[
    "appProxyMode",
    "appProxyUrl",
    "dnd",
    "night",
    "nightWindow",
    "sound",
    "volume",
    "monoAudio",
    "perfOverlay",
    "vibration",
];

pub(crate) fn discover_steam_account(app: &tauri::AppHandle) -> Result<(), IpcError> {
    use tauri::Manager;
    let coordinator = app.state::<AppCoordinator>();
    if coordinator.read(|s| s.documents.settings.credentials.steam_id64.is_some()) {
        return Ok(());
    }
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let Some(root) = platform.ports.registry.steam_install_root()? else {
        return Ok(());
    };
    let accounts =
        match shell_core::scanners::read_local_accounts(platform.ports.storage.as_ref(), &root) {
            Ok(accounts) => accounts,
            Err(error) if error.code == shell_core::error::ErrorCode::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
    let Some(account) = accounts.first() else {
        return Ok(());
    };
    let paths = app.state::<CommandPaths>();
    coordinator.commit(
        |state| {
            if state.documents.settings.credentials.steam_id64.is_some() {
                return Ok(false);
            }
            state.documents.settings.credentials.steam_id64 = Some(account.steam_id64.clone());
            Ok(true)
        },
        |state| {
            save_document(
                platform.ports.storage.as_ref(),
                &paths.data_root.join("settings.json"),
                &state.documents.settings,
            )?;
            Ok(())
        },
        vec![],
    )?;
    Ok(())
}

#[tauri::command]
pub fn steam_list_local_accounts(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
) -> Result<crate::dto::Read<Vec<crate::dto::SteamLocalAccountView>>, IpcError> {
    super::main_only(window.label())?;
    let accounts = match platform.ports.registry.steam_install_root()? {
        Some(root) => {
            match shell_core::scanners::read_local_accounts(platform.ports.storage.as_ref(), &root)
            {
                Ok(accounts) => accounts,
                Err(error) if error.code == shell_core::error::ErrorCode::NotFound => vec![],
                Err(error) => return Err(error.into()),
            }
        }
        None => vec![],
    };
    Ok(crate::dto::Read {
        rev: coordinator.snapshot().rev,
        data: accounts
            .into_iter()
            .map(|a| crate::dto::SteamLocalAccountView {
                steam_id64: a.steam_id64,
                account_name: a.account_name,
                persona_name: a.persona_name,
                most_recent: a.most_recent,
            })
            .collect(),
    })
}

fn parse_patch(
    label: &str,
    patch: SettingsPatch,
    current: &settings::StoredSettings,
) -> Result<settings::SettingsPatch, IpcError> {
    if label != "main" && label != "overlay" {
        return Err(denied());
    }
    let mut result = settings::SettingsPatch::default();
    let mut sources = current.platform_sources.clone();
    let mut sources_changed = false;
    for (key, value) in patch.0 {
        if label == "overlay" && !QUICK.contains(&key.as_str()) {
            return Err(denied());
        }
        match key.as_str() {
            "setupComplete" => result.setup_complete = Some(value.as_bool().ok_or_else(invalid)?),
            "enableSdlGamepad" => {
                result.enable_sdl_gamepad = Some(value.as_bool().ok_or_else(invalid)?)
            }
            "autoSyncOwnedSteam" => {
                result.auto_sync_owned_steam = Some(value.as_bool().ok_or_else(invalid)?)
            }
            "autoStartSteam" => {
                result.auto_start_steam = Some(value.as_bool().ok_or_else(invalid)?)
            }
            "scanSteam" | "scanEpic" | "scanXbox" => {
                let enabled = value.as_bool().ok_or_else(invalid)?;
                match key.as_str() {
                    "scanSteam" => sources.steam = enabled,
                    "scanEpic" => sources.epic = enabled,
                    _ => sources.xbox = enabled,
                }
                sources_changed = true;
            }
            "steamApiKey" => {
                result.steam_api_key = if value.is_null() {
                    SecretChange::Clear
                } else {
                    SecretChange::Set(value.as_str().ok_or_else(invalid)?.to_owned())
                }
            }
            "steamId64" => {
                result.steam_id64 = Some(if value.is_null() {
                    None
                } else {
                    Some(value.as_str().ok_or_else(invalid)?.to_owned())
                })
            }
            "bootMode" => {
                result.boot_mode = Some(value.as_str().ok_or_else(invalid)?.to_owned());
            }
            _ => {
                result.preferences.insert(key, value);
            }
        }
    }
    if sources_changed {
        result.platform_sources = Some(sources);
    }
    Ok(result)
}

#[cfg(test)]
fn update(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    label: &str,
    patch: SettingsPatch,
) -> Result<Commit, IpcError> {
    update_inner(coordinator, fs, path, label, patch, |_| Ok(()))
}

fn update_inner(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    label: &str,
    patch: SettingsPatch,
    mut apply_vibration: impl FnMut(bool) -> Result<(), IpcError>,
) -> Result<Commit, IpcError> {
    let vibration_change = std::cell::Cell::new(None);
    let proxy_change = std::cell::Cell::new(false);
    coordinator.commit(
        |state| {
            let patch = parse_patch(label, patch, &state.documents.settings)?;
            let next = settings::validate_patch(&state.documents.settings, &patch)?;
            let changed = next != state.documents.settings;
            proxy_change.set(
                state.documents.settings.preferences.app_proxy_mode
                    != next.preferences.app_proxy_mode
                    || state.documents.settings.preferences.app_proxy_url
                        != next.preferences.app_proxy_url,
            );
            let old_vibration = state.documents.settings.preferences.vibration;
            if old_vibration != next.preferences.vibration {
                vibration_change.set(Some((old_vibration, next.preferences.vibration)));
            }
            if state.documents.settings.credentials.steam_id64 != next.credentials.steam_id64 {
                clear_steam_trophy_projections(state);
            }
            state.documents.settings = next;
            Ok(changed)
        },
        |state| {
            if let Some((_, next)) = vibration_change.get() {
                apply_vibration(next)?;
            }
            if let Err(error) = save_document(fs, path, &state.documents.settings) {
                if let Some((old, _)) = vibration_change.get() {
                    apply_vibration(old)?;
                }
                return Err(error.into());
            }
            if proxy_change.get() {
                let p = &state.documents.settings.preferences;
                shell_win::steam_http::set_app_proxy(&p.app_proxy_mode, p.app_proxy_url.as_deref());
            }
            Ok(())
        },
        vec![],
    )
}

pub(super) fn clear_steam_trophy_projections(state: &mut crate::coordinator::CoordinatorState) {
    for game in &mut state.snapshot.games {
        if game.source == shell_core::ports::Platform::Steam {
            game.platinum = false;
            game.trophy_progress = None;
        }
    }
}

fn requested_perf(
    label: &str,
    patch: &SettingsPatch,
    current: &settings::StoredSettings,
) -> Result<Option<shell_core::ports::PerfLevel>, IpcError> {
    let Some(value) = patch.0.get("perfOverlay") else {
        return Ok(None);
    };
    // Validate the entire patch before changing runtime state; update validates
    // it again under the coordinator's serialized commit to handle races.
    let parsed = parse_patch(label, patch.clone(), current)?;
    settings::validate_patch(current, &parsed)?;
    super::system::parse_perf_level(value.as_str().ok_or_else(invalid)?).map(Some)
}

fn reconcile_saved_settings(
    committed: Result<Commit, IpcError>,
    reconcile: impl FnOnce() -> Result<(), String>,
) -> Result<Commit, IpcError> {
    let commit = committed?;
    if let Err(error) = reconcile() {
        eprintln!("Settings saved; display reconciliation failed: {error}");
        return Err(IpcError {
            code: shell_core::error::ErrorCode::Io,
            message: "Settings were saved, but pending display notifications could not be updated"
                .into(),
            retryable: true,
        });
    }
    Ok(commit)
}

#[tauri::command]
pub async fn settings_update(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, super::system::PerfRuntime>,
    session_runtime: State<'_, super::session::SessionRuntime>,
    patch: SettingsPatch,
) -> Result<Commit, IpcError> {
    use tauri::Manager;
    let _launch = patch
        .0
        .contains_key("vibration")
        .then(|| session_runtime.launch.lock().expect("launch lock poisoned"));
    let level = coordinator
        .read(|state| requested_perf(window.label(), &patch, &state.documents.settings))?;
    let persist = || {
        update_inner(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("settings.json"),
            window.label(),
            patch,
            |enabled| {
                platform.ports.gamepad.apply_shell_profile(
                    shell_core::ports::ControllerProfile {
                        swap_confirm_back: false,
                        deadzone: 0.25,
                        rumble_strength: if enabled { 1.0 } else { 0.0 },
                    },
                )?;
                Ok(())
            },
        )
    };
    let committed = match level {
        Some(level) => runtime.update_settings(
            window.app_handle(),
            platform.ports.perf.as_ref(),
            level,
            persist,
        ),
        None => persist(),
    };
    // Window reconciliation can dispatch to the UI and commit another state;
    // never hold the session launch lease or performance transaction here.
    drop(_launch);
    reconcile_saved_settings(committed, || {
        crate::window_orchestrator::host::reconcile_display_preferences(window.app_handle().clone())
    })
}

const BOOT_MEDIA_DIR: &str = "boot-media";

fn boot_media_descriptor(
    fs: &dyn StorageFs,
    data_root: &Path,
    file_name: &str,
    mime: &str,
) -> Result<AssetDescriptor, IpcError> {
    if !settings::valid_boot_filename(file_name) {
        return Err(invalid());
    }
    let kind = match mime {
        "video/mp4" | "video/webm" => AssetKind::Video,
        "image/png" | "image/jpeg" | "image/webp" => AssetKind::Hero,
        _ => return Err(invalid()),
    };
    let dir = data_root.join(BOOT_MEDIA_DIR);
    let allowed_root = fs.canonicalize(&dir)?;
    let canonical_path = fs.canonicalize(&dir.join(file_name))?;
    if !canonical_path.starts_with(&allowed_root) {
        return Err(invalid());
    }
    Ok(AssetDescriptor {
        canonical_path,
        allowed_root,
        kind,
        mime: mime.to_owned(),
    })
}

/// Register persisted managed boot media on startup. Missing or unreadable files
/// never block startup; `boot_media_missing` is marked so the UI falls back cleanly.
pub fn apply_initial_boot_media(
    fs: &dyn StorageFs,
    data_root: &Path,
    stored: &settings::StoredSettings,
    media: &MediaRegistry,
    snapshot: &mut dto::AppSnapshot,
) {
    let cfg = &stored.boot_media;
    snapshot.settings.boot_mode = cfg.mode.clone();
    snapshot.settings.boot_media_kind = cfg.media_kind().map(str::to_owned);
    snapshot.settings.boot_media_name = cfg.name.clone();
    snapshot.settings.boot_media_url = None;
    snapshot.settings.boot_media_missing = false;

    if let (Some(file), Some(mime)) = (cfg.file.as_deref(), cfg.mime.as_deref()) {
        match boot_media_descriptor(fs, data_root, file, mime)
            .ok()
            .and_then(|desc| media.register(desc).ok())
        {
            Some(url) => {
                snapshot.settings.boot_media_url = Some(url);
            }
            None => {
                snapshot.settings.boot_media_missing = cfg.mode != "builtin";
            }
        }
    } else if cfg.mode != "builtin" {
        snapshot.settings.boot_media_missing = true;
    }
}

fn boot_media_view_from_snapshot(snapshot: &dto::AppSnapshot) -> dto::BootMediaView {
    dto::BootMediaView {
        mode: snapshot.settings.boot_mode.clone(),
        media_url: snapshot.settings.boot_media_url.clone(),
        media_kind: snapshot.settings.boot_media_kind.clone(),
        media_name: snapshot.settings.boot_media_name.clone(),
        media_missing: snapshot.settings.boot_media_missing,
    }
}

fn import_boot_media_from_path(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    data_root: &Path,
    settings_path: &Path,
    media: &MediaRegistry,
    kind: &str,
    source_path: &Path,
) -> Result<(dto::BootMediaView, Commit), IpcError> {
    use std::io::{Read, Write};
    if !matches!(kind, "video" | "image") {
        return Err(CoreError::new(ErrorCode::InvalidArgument, "无效的启动素材类型", false).into());
    }
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let max_bytes = if kind == "video" {
        settings::MAX_BOOT_VIDEO_BYTES
    } else {
        settings::MAX_BOOT_IMAGE_BYTES
    };
    let mut src = std::fs::File::open(source_path).map_err(|_| {
        IpcError::from(CoreError::new(
            ErrorCode::Io,
            "无法打开所选启动素材文件",
            true,
        ))
    })?;
    let meta = src.metadata().map_err(|_| {
        IpcError::from(CoreError::new(
            ErrorCode::Io,
            "无法读取所选启动素材信息",
            true,
        ))
    })?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "所选启动素材为空文件或不可读取",
            false,
        )
        .into());
    }
    if meta.len() > max_bytes {
        let limit_mb = max_bytes / (1024 * 1024);
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            format!(
                "所选{}大小超出 {limit_mb} MB 限制",
                if kind == "video" {
                    "启动视频"
                } else {
                    "启动图片"
                }
            ),
            false,
        )
        .into());
    }
    let mut header = [0u8; 16];
    let mut header_len = 0usize;
    while header_len < header.len() {
        let n = src.read(&mut header[header_len..]).map_err(|_| {
            IpcError::from(CoreError::new(ErrorCode::Io, "读取所选启动素材失败", true))
        })?;
        if n == 0 {
            break;
        }
        header_len += n;
    }
    let (canonical_ext, mime) = settings::detect_boot_media(kind, ext, &header[..header_len])?;

    let managed_dir = data_root.join(BOOT_MEDIA_DIR);
    std::fs::create_dir_all(&managed_dir).map_err(|_| {
        IpcError::from(CoreError::new(
            ErrorCode::Io,
            "无法创建启动素材托管目录",
            true,
        ))
    })?;
    let token = super::power::token()?;
    let target_file = format!("boot-{token}.{canonical_ext}");
    let target_path = managed_dir.join(&target_file);

    let copy_res = (|| -> Result<(), IpcError> {
        let mut dst = std::fs::File::create(&target_path).map_err(|_| {
            IpcError::from(CoreError::new(
                ErrorCode::Io,
                "无法写入应用启动素材目录",
                true,
            ))
        })?;
        let mut total = header_len as u64;
        dst.write_all(&header[..header_len])
            .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "复制启动素材失败", true)))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = src.read(&mut buf).map_err(|_| {
                IpcError::from(CoreError::new(ErrorCode::Io, "读取所选启动素材失败", true))
            })?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > max_bytes {
                let limit_mb = max_bytes / (1024 * 1024);
                return Err(CoreError::new(
                    ErrorCode::InvalidArgument,
                    format!(
                        "所选{}大小超出 {limit_mb} MB 限制",
                        if kind == "video" {
                            "启动视频"
                        } else {
                            "启动图片"
                        }
                    ),
                    false,
                )
                .into());
            }
            dst.write_all(&buf[..n]).map_err(|_| {
                IpcError::from(CoreError::new(ErrorCode::Io, "复制启动素材失败", true))
            })?;
        }
        dst.sync_all().map_err(|_| {
            IpcError::from(CoreError::new(
                ErrorCode::Io,
                "同步启动素材到磁盘失败",
                true,
            ))
        })?;
        Ok(())
    })();
    if let Err(err) = copy_res {
        let _ = std::fs::remove_file(&target_path);
        return Err(err);
    }

    let new_desc = match boot_media_descriptor(fs, data_root, &target_file, mime) {
        Ok(desc) => desc,
        Err(err) => {
            let _ = std::fs::remove_file(&target_path);
            return Err(err);
        }
    };
    let display_name = settings::sanitize_boot_media_name(
        source_path.file_name().and_then(|s| s.to_str()),
        &target_file,
    );
    let old_file: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    let commit = coordinator.commit_with_media(
        media,
        |state, tx| {
            if let (Some(prev_file), Some(prev_mime)) = (
                state.documents.settings.boot_media.file.as_deref(),
                state.documents.settings.boot_media.mime.as_deref(),
            ) {
                if prev_file != target_file {
                    if let Ok(prev_desc) =
                        boot_media_descriptor(fs, data_root, prev_file, prev_mime)
                    {
                        tx.revoke_by_asset(&prev_desc);
                    }
                    *old_file.borrow_mut() = Some(managed_dir.join(prev_file));
                }
            }
            let url = tx.register(new_desc.clone(), true).map_err(|_| {
                IpcError::from(CoreError::new(
                    ErrorCode::Io,
                    "无法注册启动素材媒体句柄",
                    true,
                ))
            })?;
            state.documents.settings.boot_media = BootMediaConfig {
                mode: kind.to_owned(),
                file: Some(target_file.clone()),
                mime: Some(mime.to_owned()),
                name: Some(display_name.clone()),
            };
            state.snapshot.settings.boot_media_url = Some(url);
            Ok(true)
        },
        |state| {
            save_document(fs, settings_path, &state.documents.settings)?;
            Ok(())
        },
        vec![],
    );
    match commit {
        Ok(commit) => {
            if let Some(prev) = old_file.into_inner() {
                let _ = std::fs::remove_file(prev);
            }
            let view = boot_media_view_from_snapshot(&coordinator.snapshot());
            Ok((view, commit))
        }
        Err(err) => {
            let _ = std::fs::remove_file(&target_path);
            Err(err)
        }
    }
}

fn reset_boot_media_inner(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    data_root: &Path,
    settings_path: &Path,
    media: &MediaRegistry,
) -> Result<Commit, IpcError> {
    let managed_dir = data_root.join(BOOT_MEDIA_DIR);
    let old_file: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    let commit = coordinator.commit_with_media(
        media,
        |state, tx| {
            let prev = &state.documents.settings.boot_media;
            if prev.mode == "builtin" && prev.file.is_none() {
                return Ok(false);
            }
            if let (Some(prev_file), Some(prev_mime)) = (prev.file.as_deref(), prev.mime.as_deref())
            {
                if let Ok(prev_desc) = boot_media_descriptor(fs, data_root, prev_file, prev_mime) {
                    tx.revoke_by_asset(&prev_desc);
                }
                *old_file.borrow_mut() = Some(managed_dir.join(prev_file));
            }
            state.documents.settings.boot_media = BootMediaConfig::default();
            state.snapshot.settings.boot_media_url = None;
            Ok(true)
        },
        |state| {
            save_document(fs, settings_path, &state.documents.settings)?;
            Ok(())
        },
        vec![],
    )?;
    if let Some(prev) = old_file.into_inner() {
        let _ = std::fs::remove_file(prev);
    }
    Ok(commit)
}

#[tauri::command]
pub async fn boot_media_import(
    window: WebviewWindow,
    app: tauri::AppHandle,
    kind: String,
) -> Result<dto::Read<Option<dto::BootMediaView>>, IpcError> {
    main_only(window.label())?;
    if !matches!(kind.as_str(), "video" | "image") {
        return Err(CoreError::new(ErrorCode::InvalidArgument, "无效的启动素材类型", false).into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let media = app.state::<Arc<MediaRegistry>>();
        let selected = if kind == "video" {
            shell_win::capture::pick_boot_video_file()?
        } else {
            shell_win::capture::pick_boot_image_file()?
        };
        let Some(source_path) = selected else {
            return Ok(dto::Read {
                rev: coordinator.snapshot().rev,
                data: None,
            });
        };
        let (view, commit) = import_boot_media_from_path(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root,
            &paths.data_root.join("settings.json"),
            &media,
            &kind,
            &source_path,
        )?;
        Ok(dto::Read {
            rev: commit.rev,
            data: Some(view),
        })
    })
    .await
    .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "导入启动素材任务失败", true)))?
}

#[tauri::command]
pub fn boot_media_reset(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    reset_boot_media_inner(
        &coordinator,
        platform.ports.storage.as_ref(),
        &paths.data_root,
        &paths.data_root.join("settings.json"),
        &media,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::{
        project_documents, CoordinatorState, EventSink, GameProjection, ProjectionInputs,
        StartupDocuments,
    };

    fn coordinator(
        documents: StartupDocuments,
        games: std::collections::BTreeMap<shell_core::ids::GameId, GameProjection>,
        sink: EventSink,
    ) -> AppCoordinator {
        let snapshot = project_documents(
            &documents,
            ProjectionInputs {
                games,
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents,
            },
            sink,
        )
        .unwrap()
    }

    #[test]
    fn display_reconciliation_runs_only_after_save_and_reports_saved_state() {
        let called = std::cell::Cell::new(false);
        let failure = reconcile_saved_settings(Err(invalid()), || {
            called.set(true);
            Ok(())
        });
        assert!(failure.is_err());
        assert!(!called.get());
        let error =
            reconcile_saved_settings(Ok(Commit { rev: 7 }), || Err("window failure".into()))
                .unwrap_err();
        assert!(error.message.contains("were saved"));
        assert!(error.retryable);
        assert_eq!(
            reconcile_saved_settings(Ok(Commit { rev: 7 }), || Ok(()))
                .unwrap()
                .rev,
            7
        );
    }

    #[test]
    fn overlay_limits_and_unknown_keys_are_enforced() {
        let current = settings::StoredSettings::default();
        let patch =
            |key: &str, value| SettingsPatch([(key.to_string(), value)].into_iter().collect());
        assert!(parse_patch(
            "overlay",
            patch("steamApiKey", serde_json::json!("secret")),
            &current
        )
        .is_err());
        assert!(parse_patch(
            "overlay",
            patch("autoStartSteam", serde_json::json!(false)),
            &current
        )
        .is_err());
        assert!(parse_patch(
            "main",
            patch("autoStartSteam", serde_json::json!("false")),
            &current
        )
        .is_err());
        let valid = parse_patch(
            "main",
            patch("autoStartSteam", serde_json::json!(false)),
            &current,
        )
        .unwrap();
        assert!(
            !settings::validate_patch(&current, &valid)
                .unwrap()
                .auto_start_steam
        );
        let quick =
            parse_patch("overlay", patch("volume", serde_json::json!(23)), &current).unwrap();
        assert_eq!(
            settings::validate_patch(&current, &quick)
                .unwrap()
                .preferences
                .volume,
            23
        );
        let unknown = parse_patch(
            "main",
            patch("unexpected", serde_json::json!(true)),
            &current,
        )
        .unwrap();
        assert!(settings::validate_patch(&current, &unknown).is_err());
    }

    #[test]
    fn perf_patch_validates_all_fields_and_window_permissions_before_runtime() {
        let current = settings::StoredSettings::default();
        let patch = |values| SettingsPatch(values);
        let valid = patch(
            [
                ("perfOverlay".into(), serde_json::json!("standard")),
                ("volume".into(), serde_json::json!(40)),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(
            requested_perf("overlay", &valid, &current).unwrap(),
            Some(shell_core::ports::PerfLevel::Standard)
        );
        let forbidden = patch(
            [
                ("perfOverlay".into(), serde_json::json!("fps")),
                ("steamApiKey".into(), serde_json::json!("private")),
            ]
            .into_iter()
            .collect(),
        );
        assert!(requested_perf("overlay", &forbidden, &current).is_err());
        let invalid = patch(
            [
                ("perfOverlay".into(), serde_json::json!("fps")),
                ("volume".into(), serde_json::json!(101)),
            ]
            .into_iter()
            .collect(),
        );
        assert!(requested_perf("main", &invalid, &current).is_err());
        let invalid_level = patch(
            [("perfOverlay".into(), serde_json::json!("invalid"))]
                .into_iter()
                .collect(),
        );
        assert!(requested_perf("main", &invalid_level, &current).is_err());
    }

    #[test]
    fn settings_persist_and_events_never_expose_key() {
        use shell_core::storage_io::{load_document, LoadedDocument};
        use std::sync::{Arc, Mutex};
        let root = std::env::temp_dir().join(format!(
            "w33-settings-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let docs = StartupDocuments::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let coordinator = coordinator(
            docs,
            Default::default(),
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        );
        let patch = SettingsPatch(
            [
                ("steamApiKey".into(), serde_json::json!("private-key-value")),
                ("setupComplete".into(), serde_json::json!(true)),
                ("scanSteam".into(), serde_json::json!(true)),
                ("perfOverlay".into(), serde_json::json!("detail")),
                ("volume".into(), serde_json::json!(50)),
            ]
            .into_iter()
            .collect(),
        );
        update(
            &coordinator,
            &fs,
            &root.join("settings.json"),
            "main",
            patch,
        )
        .unwrap();
        let loaded =
            load_document::<settings::StoredSettings>(&fs, &root.join("settings.json"), 1).unwrap();
        let LoadedDocument::Loaded { value, .. } = loaded else {
            panic!("settings absent")
        };
        assert_eq!(
            value.credentials.steam_api_key.as_deref(),
            Some("private-key-value")
        );
        assert!(value.setup_complete && value.platform_sources.steam);
        assert_eq!(value.preferences.perf_overlay, "detail");
        assert_eq!(value.preferences.volume, 50);
        assert_eq!(coordinator.snapshot().rev, 1);
        assert_eq!(events.lock().unwrap().len(), 1);
        let exposed =
            serde_json::to_string(&(coordinator.snapshot(), events.lock().unwrap().clone()))
                .unwrap();
        assert!(!exposed.contains("private-key-value"));
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn steam_account_change_clears_old_trophies_in_same_commit() {
        use crate::dto::{GameMedia, TrophyProgress};
        use shell_core::{
            catalog::{GameFact, LaunchMetadata},
            ids::GameId,
            ports::Platform,
        };
        let root = std::env::temp_dir().join(format!(
            "w33-account-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let id = GameId("steam:123".into());
        let mut docs = StartupDocuments::default();
        docs.settings.credentials.steam_id64 = Some("11111111111111111".into());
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
                platform: Platform::Steam,
                source_id: "123".into(),
                title: "Game".into(),
                tags: vec![],
                installed: true,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam {
                    app_id: "123".into(),
                },
                assets: Default::default(),
            },
        );
        let mut games = std::collections::BTreeMap::new();
        games.insert(
            id,
            GameProjection {
                can_start: true,
                can_install: false,
                platinum: true,
                trophy_progress: Some(TrophyProgress {
                    unlocked: 3,
                    total: 3,
                }),
                media: GameMedia::default(),
            },
        );
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = events.clone();
        let coordinator = coordinator(
            docs,
            games,
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        );
        let patch = SettingsPatch(
            [("steamId64".into(), serde_json::json!("22222222222222222"))]
                .into_iter()
                .collect(),
        );
        update(
            &coordinator,
            &fs,
            &root.join("settings.json"),
            "main",
            patch,
        )
        .unwrap();
        let snapshot = coordinator.snapshot();
        assert!(!snapshot.games[0].platinum && snapshot.games[0].trophy_progress.is_none());
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert!(events[0].patch.games.is_some());
        drop(events);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn proxy_patch_works_in_both_windows_and_updates_runtime() {
        let root = std::env::temp_dir().join(format!(
            "proxy-settings-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let coordinator = coordinator(
            StartupDocuments::default(),
            Default::default(),
            Arc::new(|_| {}),
        );
        for label in ["main", "overlay"] {
            let patch = SettingsPatch(
                [
                    ("appProxyMode".into(), serde_json::json!("custom")),
                    (
                        "appProxyUrl".into(),
                        serde_json::json!(if label == "main" { "7890" } else { "7897" }),
                    ),
                ]
                .into_iter()
                .collect(),
            );
            update(&coordinator, &fs, &root.join("settings.json"), label, patch).unwrap();
            assert_eq!(
                shell_win::steam_http::effective_proxy().unwrap().0,
                Some(format!(
                    "http://127.0.0.1:{}",
                    if label == "main" { 7890 } else { 7897 }
                ))
            );
        }
        shell_win::steam_http::set_app_proxy("system", None);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vibration_is_applied_and_rolled_back_when_save_fails() {
        let root = std::env::temp_dir().join(format!(
            "w33-vibration-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let docs = StartupDocuments::default();
        let coordinator = coordinator(docs, Default::default(), Arc::new(|_| {}));
        let patch = || {
            SettingsPatch(
                [("vibration".into(), serde_json::json!(false))]
                    .into_iter()
                    .collect(),
            )
        };
        let mut applied = Vec::new();
        assert!(update_inner(
            &coordinator,
            &fs,
            &root.join("..").join("outside-settings.json"),
            "main",
            patch(),
            |value| {
                applied.push(value);
                Ok(())
            }
        )
        .is_err());
        assert_eq!(applied, [false, true]);
        assert!(coordinator.snapshot().settings.preferences.vibration);
        applied.clear();
        update_inner(
            &coordinator,
            &fs,
            &root.join("settings.json"),
            "main",
            patch(),
            |value| {
                applied.push(value);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(applied, [false]);
        assert!(!coordinator.snapshot().settings.preferences.vibration);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn boot_media_import_persists_across_source_removal_and_handles_failures() {
        use shell_core::storage_io::{load_document, LoadedDocument};
        let root = std::env::temp_dir().join(format!(
            "boot-media-test-{}",
            super::super::power::token().unwrap()
        ));
        let src_dir = root.join("external");
        let data_root = root.join("data");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&data_root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(data_root.clone()).unwrap();
        let settings_path = data_root.join("settings.json");
        let media = MediaRegistry::default();
        let coordinator = coordinator(
            StartupDocuments::default(),
            Default::default(),
            Arc::new(|_| {}),
        );

        // 1. Valid MP4 import copies into managed directory and registers ms-media URL.
        let mp4_src = src_dir.join("intro-4k.mp4");
        std::fs::write(&mp4_src, b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00mp41").unwrap();
        let (view, commit) = import_boot_media_from_path(
            &coordinator,
            &fs,
            &data_root,
            &settings_path,
            &media,
            "video",
            &mp4_src,
        )
        .unwrap();
        assert_eq!(commit.rev, 1);
        assert_eq!(view.mode, "video");
        assert_eq!(view.media_kind.as_deref(), Some("video"));
        assert_eq!(view.media_name.as_deref(), Some("intro-4k.mp4"));
        assert!(!view.media_missing);
        let first_url = view.media_url.clone().unwrap();
        assert!(first_url.starts_with("ms-media://localhost/"));
        assert!(media.descriptor_for_url(&first_url).is_some());

        // Delete original source file and simulate restart reload.
        std::fs::remove_file(&mp4_src).unwrap();
        let LoadedDocument::Loaded {
            value: reloaded, ..
        } = load_document::<settings::StoredSettings>(&fs, &settings_path, 1).unwrap()
        else {
            panic!("settings should persist");
        };
        assert_eq!(reloaded.boot_media.mode, "video");
        let fresh_media = MediaRegistry::default();
        let mut reloaded_snapshot = project_documents(
            &StartupDocuments {
                settings: reloaded.clone(),
                ..Default::default()
            },
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: true,
            },
        )
        .unwrap();
        apply_initial_boot_media(
            &fs,
            &data_root,
            &reloaded,
            &fresh_media,
            &mut reloaded_snapshot,
        );
        assert!(!reloaded_snapshot.settings.boot_media_missing);
        assert!(reloaded_snapshot
            .settings
            .boot_media_url
            .as_deref()
            .is_some_and(|u| u.starts_with("ms-media://localhost/")));

        // 2. Corrupt file rejected without altering existing valid config.
        let bad_png = src_dir.join("broken.png");
        std::fs::write(&bad_png, b"not-a-valid-png").unwrap();
        assert!(import_boot_media_from_path(
            &coordinator,
            &fs,
            &data_root,
            &settings_path,
            &media,
            "image",
            &bad_png,
        )
        .is_err());
        assert_eq!(coordinator.snapshot().settings.boot_mode, "video");
        assert_eq!(
            coordinator.snapshot().settings.boot_media_url.as_deref(),
            Some(first_url.as_str())
        );

        // 3. Save failure preserves previous valid config, media handle, and removes staged file.
        let valid_png = src_dir.join("poster.png");
        std::fs::write(&valid_png, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let before_files: Vec<_> = std::fs::read_dir(data_root.join(BOOT_MEDIA_DIR))
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.file_name()))
            .collect();
        assert!(import_boot_media_from_path(
            &coordinator,
            &fs,
            &data_root,
            &data_root.join("..").join("outside-settings.json"),
            &media,
            "image",
            &valid_png,
        )
        .is_err());
        assert_eq!(coordinator.snapshot().settings.boot_mode, "video");
        assert!(media.descriptor_for_url(&first_url).is_some());
        let after_fail_files: Vec<_> = std::fs::read_dir(data_root.join(BOOT_MEDIA_DIR))
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.file_name()))
            .collect();
        assert_eq!(before_files, after_fail_files);

        // 4. Valid PNG replacement revokes old handle and cleans old managed file.
        let (img_view, _) = import_boot_media_from_path(
            &coordinator,
            &fs,
            &data_root,
            &settings_path,
            &media,
            "image",
            &valid_png,
        )
        .unwrap();
        assert_eq!(img_view.mode, "image");
        assert!(media.descriptor_for_url(&first_url).is_none());
        let second_url = img_view.media_url.clone().unwrap();
        assert!(media.descriptor_for_url(&second_url).is_some());

        // 5. Missing managed file on startup marks boot_media_missing without crashing.
        let mut missing_docs = StartupDocuments::default();
        missing_docs.settings.boot_media = BootMediaConfig {
            mode: "video".into(),
            file: Some("boot-nonexistent.mp4".into()),
            mime: Some("video/mp4".into()),
            name: Some("gone.mp4".into()),
        };
        let mut missing_snap = project_documents(
            &missing_docs,
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: true,
            },
        )
        .unwrap();
        apply_initial_boot_media(
            &fs,
            &data_root,
            &missing_docs.settings,
            &fresh_media,
            &mut missing_snap,
        );
        assert!(missing_snap.settings.boot_media_url.is_none());
        assert!(missing_snap.settings.boot_media_missing);

        // 6. Reset reverts to builtin, revokes media handle, and removes managed file.
        reset_boot_media_inner(&coordinator, &fs, &data_root, &settings_path, &media).unwrap();
        assert_eq!(coordinator.snapshot().settings.boot_mode, "builtin");
        assert!(coordinator.snapshot().settings.boot_media_url.is_none());
        assert!(media.descriptor_for_url(&second_url).is_none());
        let remaining: Vec<_> = std::fs::read_dir(data_root.join(BOOT_MEDIA_DIR))
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert!(remaining.is_empty());

        // 7. Overlay cannot patch bootMode.
        let overlay_patch = SettingsPatch(
            [("bootMode".into(), serde_json::json!("builtin"))]
                .into_iter()
                .collect(),
        );
        assert!(parse_patch(
            "overlay",
            overlay_patch,
            &settings::StoredSettings::default()
        )
        .is_err());

        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
