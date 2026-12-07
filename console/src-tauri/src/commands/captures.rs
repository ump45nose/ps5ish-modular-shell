use super::{main_only, CommandPaths};
use crate::{coordinator::AppCoordinator, dto, error::IpcError, media_proto::MediaRegistry};
use shell_core::{
    captures::CaptureIndex,
    error::{CoreError, ErrorCode},
    ids::{CaptureId, GameId, NoticeId, SessionId},
    ports::{AssetDescriptor, AssetKind, CaptureTarget, CapturedFiles, StorageFs},
    storage_io::{load_document, save_document, LoadedDocument},
};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{Manager, State, WebviewWindow};

fn failure(message: &str) -> IpcError {
    IpcError {
        code: ErrorCode::Io,
        message: message.into(),
        retryable: true,
    }
}
struct CaptureMask {
    app: tauri::AppHandle,
    token: Option<u64>,
}
impl CaptureMask {
    fn restore(&mut self) -> Result<(), IpcError> {
        if let Some(token) = self.token.take() {
            crate::window_orchestrator::host::end_capture_mask(self.app.clone(), token).map_err(
                |_| failure("Screenshot was saved but the overlay could not be restored"),
            )?;
        }
        Ok(())
    }
}
impl Drop for CaptureMask {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("{}", error.message);
        }
    }
}

#[derive(Default)]
pub struct CaptureRuntime(pub Mutex<HashSet<String>>);
fn index(fs: &dyn StorageFs, root: &Path) -> Result<CaptureIndex, IpcError> {
    Ok(
        match load_document(fs, &root.join("captures/index.json"), 1)? {
            LoadedDocument::Missing => CaptureIndex::default(),
            LoadedDocument::Loaded { value, .. } => value,
        },
    )
}
fn descriptor(
    fs: &dyn StorageFs,
    root: &Path,
    relative: &Path,
) -> Result<AssetDescriptor, IpcError> {
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(super::invalid());
    }
    let allowed_root = fs.canonicalize(root)?;
    let canonical_path = fs.canonicalize(&root.join(relative))?;
    if !canonical_path.starts_with(&allowed_root) {
        return Err(super::invalid());
    }
    Ok(AssetDescriptor {
        canonical_path,
        allowed_root,
        kind: AssetKind::Png,
        mime: "image/png".into(),
    })
}
#[tauri::command]
pub fn captures_list(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    runtime: State<'_, CaptureRuntime>,
    game_id: Option<String>,
) -> Result<dto::Read<Vec<dto::CaptureView>>, IpcError> {
    main_only(window.label())?;
    let fs = platform.ports.storage.as_ref();
    let index = index(fs, &paths.data_root)?;
    let game_id = game_id.map(GameId);
    let is_new = runtime.0.lock().map_err(|_| {
        IpcError::from(CoreError::new(
            ErrorCode::Io,
            "Capture runtime unavailable",
            true,
        ))
    })?;
    let data = shell_core::captures::list_captures(&index, game_id.as_ref())
        .into_iter()
        .map(|capture| {
            let image = media
                .register(descriptor(fs, &paths.data_root, &capture.png_path)?)
                .map_err(|_| super::invalid())?;
            let thumbnail = media
                .register(descriptor(fs, &paths.data_root, &capture.thumbnail_path)?)
                .map_err(|_| super::invalid())?;
            let captured_at = chrono::DateTime::from_timestamp_millis(capture.captured_at)
                .ok_or_else(super::invalid)?
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            Ok(dto::CaptureView {
                id: capture.id.0.clone(),
                game_id: capture.game_id.as_ref().map(|id| id.0.clone()),
                captured_at,
                image,
                thumbnail,
                width: capture.width,
                height: capture.height,
                is_new: is_new.contains(&capture.id.0),
            })
        })
        .collect::<Result<Vec<_>, IpcError>>()?;
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data,
    })
}
#[tauri::command]
pub fn captures_set_home_wallpaper(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    id: String,
) -> Result<dto::Commit, IpcError> {
    main_only(window.label())?;
    let fs = platform.ports.storage.as_ref();
    coordinator.commit(
        |state| {
            if !index(fs, &paths.data_root)?
                .captures
                .iter()
                .any(|c| c.id.0 == id)
            {
                return Err(CoreError::new(ErrorCode::NotFound, "Capture not found", false).into());
            }
            let ids = &mut state.documents.settings.preferences.home_wallpaper_ids;
            if ids.contains(&id) {
                return Ok(false);
            }
            ids.push(id);
            Ok(true)
        },
        |state| {
            save_document(
                fs,
                &paths.data_root.join("settings.json"),
                &state.documents.settings,
            )?;
            Ok(())
        },
        vec![],
    )
}

#[tauri::command]
pub fn captures_set_game_background(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    id: String,
    game_id: String,
) -> Result<dto::Commit, IpcError> {
    main_only(window.label())?;
    set_game_background(
        &coordinator,
        platform.ports.storage.as_ref(),
        &paths.data_root,
        &media,
        &id,
        &game_id,
    )
}

fn set_game_background(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    root: &Path,
    media: &MediaRegistry,
    id: &str,
    game_id: &str,
) -> Result<dto::Commit, IpcError> {
    let capture = index(fs, root)?
        .captures
        .into_iter()
        .find(|c| c.id.0 == id)
        .ok_or_else(|| {
            IpcError::from(CoreError::new(
                ErrorCode::NotFound,
                "Capture not found",
                false,
            ))
        })?;
    let image = descriptor(fs, root, &capture.png_path)?;
    let urls = |s: &crate::coordinator::CoordinatorState| -> Vec<String> {
        super::library::media_urls(&s.snapshot.games)
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    coordinator.commit_with_media(
        media,
        |state, tx| {
            let captures = index(fs, root)?;
            if !captures.captures.iter().any(|c| c == &capture) {
                return Err(
                    CoreError::new(ErrorCode::StaleSession, "Capture changed", true).into(),
                );
            }
            let prior = urls(state);
            let previous_capture = state
                .documents
                .catalog
                .overrides
                .get(&GameId(game_id.into()))
                .and_then(|item| item.assets.get("background"))
                .and_then(|asset| asset.strip_prefix("capture:"))
                .is_some_and(|id| captures.captures.iter().any(|item| item.id.0 == id));
            let game = state
                .snapshot
                .games
                .iter_mut()
                .find(|game| game.id == game_id)
                .ok_or_else(|| {
                    IpcError::from(CoreError::new(ErrorCode::NotFound, "Game not found", false))
                })?;
            let album_handle = previous_capture.then(|| game.media.hero.clone()).flatten();
            let url = tx
                .register(image, false)
                .map_err(|_| failure("Cannot register screenshot"))?;
            let override_ = state
                .documents
                .catalog
                .overrides
                .entry(GameId(game_id.into()))
                .or_default();
            let asset = format!("capture:{}", capture.id.0);
            let changed = override_.assets.get("background") != Some(&asset)
                || game.media.hero.as_deref() != Some(&url);
            override_.assets.insert("background".into(), asset);
            game.media.hero = Some(url);
            let mut current = urls(state);
            current.extend(album_handle);
            tx.sync_game_assets(
                prior.iter().map(String::as_str),
                current.iter().map(String::as_str),
            );
            Ok(changed)
        },
        |state| {
            save_document(fs, &root.join("catalog.json"), &state.documents.catalog)?;
            Ok(())
        },
        vec![],
    )
}

#[tauri::command]
pub fn captures_delete(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    runtime: State<'_, CaptureRuntime>,
    id: String,
) -> Result<dto::Commit, IpcError> {
    main_only(window.label())?;
    let result = delete_capture(
        &coordinator,
        platform.ports.storage.as_ref(),
        &paths.data_root,
        &media,
        &id,
    )?;
    runtime
        .0
        .lock()
        .expect("capture runtime poisoned")
        .remove(&id);
    Ok(result)
}

/// Prepare under the coordinator writer; the core journal decides rollback or
/// roll-forward. A failed recovery fences subsequent writes until restart.
fn delete_capture(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    root: &Path,
    media: &MediaRegistry,
    id: &str,
) -> Result<dto::Commit, IpcError> {
    let prepared = std::cell::RefCell::new(None);
    coordinator.commit_with_media(
        media,
        |state, tx| {
            let captures = index(fs, root)?;
            let plan = shell_core::captures::prepare_delete_capture(
                &captures, &state.documents.settings.preferences, &state.documents.catalog,
                &CaptureId(id.to_owned()),
            )?;
            let full = descriptor(fs, root, &plan.capture.png_path)?;
            let thumbnail = descriptor(fs, root, &plan.capture.thumbnail_path)?;
            tx.revoke_by_asset(&full);
            tx.revoke_by_asset(&thumbnail);
            let before = (state.documents.settings.clone(), state.documents.catalog.clone());
            state.documents.settings.preferences.home_wallpaper_ids.retain(|value| value != id);
            for game_id in &plan.background_games {
                if let Some(override_) = state.documents.catalog.overrides.get_mut(game_id) {
                    override_.assets.remove("background");
                }
                if let Some(game) = state.snapshot.games.iter_mut().find(|game| game.id == game_id.0) {
                    game.media.hero = None;
                }
            }
            *prepared.borrow_mut() = Some((plan, before));
            Ok(true)
        },
        |_| {
            let prepared = prepared.borrow();
            let (plan, (settings, catalog)) = prepared.as_ref().expect("capture delete plan");
            let settings_path = root.join("settings.json");
            if matches!(load_document::<shell_core::settings::StoredSettings>(fs, &settings_path, 1)?, LoadedDocument::Missing) {
                save_document(fs, &settings_path, settings)?;
            }
            let catalog_path = root.join("catalog.json");
            if matches!(load_document::<shell_core::catalog::Catalog>(fs, &catalog_path, 1)?, LoadedDocument::Missing) {
                save_document(fs, &catalog_path, catalog)?;
            }
            if let Err(error) = shell_core::captures::commit_delete_capture(fs, root, plan.clone()) {
                if let Err(recovery) = shell_core::captures::recover_pending_deletes(fs, root) {
                    coordinator.require_recovery();
                    return Err(IpcError::from(CoreError::new(
                        recovery.code, format!("Capture deletion failed ({error}); recovery failed ({recovery}); restart required"), recovery.retryable,
                    )));
                }
                let captures = match index(fs, root) {
                    Ok(captures) => captures,
                    Err(error) => { coordinator.require_recovery(); return Err(error); }
                };
                if captures.captures.iter().any(|capture| capture.id == plan.capture.id) {
                    return Err(error.into());
                }
            }
            Ok(())
        },
        vec![dto::InvalidatedDomain::Captures],
    )
}

fn register_capture(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    root: &Path,
    files: &CapturedFiles,
    session: Option<&str>,
    generation: u64,
) -> Result<dto::Commit, IpcError> {
    let next = std::cell::RefCell::new(None);
    coordinator.commit_for_session(
        generation,
        |state| {
            if state.snapshot.session.session_id.as_deref() != session
                || (session.is_some()
                    && state.snapshot.session.game_id.as_deref()
                        != files.game_id.as_ref().map(|id| id.0.as_str()))
                || (session.is_none() && files.game_id.is_some())
            {
                return Err(CoreError::new(
                    ErrorCode::StaleSession,
                    "Capture session changed",
                    true,
                )
                .into());
            }
            let mut captures = index(fs, root)?;
            shell_core::captures::register_capture(fs, root, &mut captures, files)?;
            *next.borrow_mut() = Some(captures);
            Ok(true)
        },
        |_| {
            save_document(
                fs,
                &root.join("captures/index.json"),
                next.borrow().as_ref().expect("capture index"),
            )?;
            Ok(())
        },
        vec![dto::InvalidatedDomain::Captures],
    )
}

#[tauri::command]
pub async fn captures_take_screenshot(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<dto::Read<dto::CaptureView>, IpcError> {
    if !matches!(window.label(), "main" | "overlay") {
        return Err(super::denied());
    }
    tauri::async_runtime::spawn_blocking(move || capture_once(app))
        .await
        .map_err(|_| failure("Screenshot task failed"))?
}

fn capture_once(app: tauri::AppHandle) -> Result<dto::Read<dto::CaptureView>, IpcError> {
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let media = app.state::<Arc<MediaRegistry>>();
    let runtime = app.state::<CaptureRuntime>();
    let (session, generation) = coordinator.capture_session();
    let session_id = session.session_id.clone();
    let target = if let Some(id) = &session_id {
        if session.lifecycle != dto::SessionLifecycle::Running {
            return Err(CoreError::new(
                ErrorCode::StaleSession,
                "Game is not ready for capture",
                true,
            )
            .into());
        }
        CaptureTarget::Session(SessionId(id.clone()))
    } else {
        let displays = platform.ports.system.display_state()?;
        if displays.len() != 1 {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "Capture display is ambiguous",
                false,
            )
            .into());
        }
        CaptureTarget::Display(displays[0].display_id.clone())
    };
    let id = CaptureId(super::power::token()?);
    let token = crate::window_orchestrator::host::begin_capture_mask(app.clone())
        .map_err(|_| failure("Cannot hide the overlay for capture"))?;
    let mut mask = CaptureMask {
        app: app.clone(),
        token: Some(token),
    };
    let outcome = platform.ports.capture.capture(target, id);
    let result = match outcome {
        Ok(files) => {
            let built = (|| -> Result<(dto::CaptureView, dto::Commit), IpcError> {
                let captured_at = chrono::DateTime::from_timestamp_millis(files.captured_at)
                    .ok_or_else(super::invalid)?
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let full = descriptor(
                    platform.ports.storage.as_ref(),
                    &paths.data_root,
                    files
                        .png_path
                        .strip_prefix(&paths.data_root)
                        .map_err(|_| super::invalid())?,
                )?;
                let thumb = descriptor(
                    platform.ports.storage.as_ref(),
                    &paths.data_root,
                    files
                        .thumbnail_path
                        .strip_prefix(&paths.data_root)
                        .map_err(|_| super::invalid())?,
                )?;
                let image = media
                    .register(full.clone())
                    .map_err(|_| failure("Cannot register screenshot"))?;
                let thumbnail = match media.register(thumb.clone()) {
                    Ok(url) => url,
                    Err(_) => {
                        let _ = media.revoke_by_asset(&full);
                        return Err(failure("Cannot register screenshot thumbnail"));
                    }
                };
                let commit = match register_capture(
                    &coordinator,
                    platform.ports.storage.as_ref(),
                    &paths.data_root,
                    &files,
                    session_id.as_deref(),
                    generation,
                ) {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = media.revoke_by_asset(&full);
                        let _ = media.revoke_by_asset(&thumb);
                        return Err(error);
                    }
                };
                runtime
                    .0
                    .lock()
                    .expect("capture runtime poisoned")
                    .insert(files.capture_id.0.clone());
                Ok((
                    dto::CaptureView {
                        id: files.capture_id.0.clone(),
                        game_id: files.game_id.as_ref().map(|id| id.0.clone()),
                        captured_at,
                        image,
                        thumbnail,
                        width: files.width,
                        height: files.height,
                        is_new: true,
                    },
                    commit,
                ))
            })();
            if built.is_err() && platform.ports.capture.discard_unregistered(&files).is_err() {
                Err(failure(
                    "Screenshot failed and temporary files could not be removed",
                ))
            } else {
                built
            }
        }
        Err(error) => Err(error.into()),
    };
    let restore = mask.restore();
    let (view, commit) = match result {
        Ok(value) => value,
        Err(error) => {
            return Err(if restore.is_err() {
                failure("Screenshot failed and the overlay could not be restored")
            } else {
                error
            })
        }
    };
    finish_saved_capture(view, commit, restore, |view| {
        let notice = shell_core::notifications::Notice {
            id: NoticeId(format!("capture:{}", view.id)),
            kind: shell_core::notifications::NoticeKind::Info,
            occurred_at: platform.ports.clock.utc_now(),
            read_at: None,
            title: "Screenshot captured".into(),
            body: None,
            target: Some(shell_core::notifications::NoticeTarget::Captures),
        };
        let saved = super::notifications::persist_notices(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("notifications.json"),
            vec![notice],
            None,
        );
        if let Some((commit, views)) = super::notifications::report_notice_save(
            &app,
            super::notifications::NoticeSource::Screenshot,
            saved,
        ) {
            if super::notifications::deliver_notices(&app, &coordinator, commit.rev, views).is_err()
            {
                eprintln!("Screenshot notification display failed");
            }
        }
    })
}

fn register_imported_capture(
    app: &tauri::AppHandle,
    bytes: &[u8],
    game_id: Option<GameId>,
) -> Result<(dto::CaptureView, dto::Commit), IpcError> {
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let media = app.state::<Arc<MediaRegistry>>();
    let runtime = app.state::<CaptureRuntime>();
    let fs = platform.ports.storage.as_ref();
    let id = CaptureId(super::power::token()?);
    let files = platform.ports.capture.import_image(bytes, id, game_id)?;
    let built = (|| -> Result<(dto::CaptureView, dto::Commit), IpcError> {
        let captured_at = chrono::DateTime::from_timestamp_millis(files.captured_at)
            .ok_or_else(super::invalid)?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let full = descriptor(
            fs,
            &paths.data_root,
            files
                .png_path
                .strip_prefix(&paths.data_root)
                .map_err(|_| super::invalid())?,
        )?;
        let thumb = descriptor(
            fs,
            &paths.data_root,
            files
                .thumbnail_path
                .strip_prefix(&paths.data_root)
                .map_err(|_| super::invalid())?,
        )?;
        let image = media
            .register(full.clone())
            .map_err(|_| failure("无法注册壁纸原图"))?;
        let thumbnail = match media.register(thumb.clone()) {
            Ok(url) => url,
            Err(_) => {
                let _ = media.revoke_by_asset(&full);
                return Err(failure("无法注册壁纸缩略图"));
            }
        };
        let next = std::cell::RefCell::new(None);
        let commit = match coordinator.commit(
            |_| {
                let mut captures = index(fs, &paths.data_root)?;
                shell_core::captures::register_capture(
                    fs,
                    &paths.data_root,
                    &mut captures,
                    &files,
                )?;
                *next.borrow_mut() = Some(captures);
                Ok(true)
            },
            |_| {
                save_document(
                    fs,
                    &paths.data_root.join("captures/index.json"),
                    next.borrow().as_ref().expect("capture index"),
                )?;
                Ok(())
            },
            vec![dto::InvalidatedDomain::Captures],
        ) {
            Ok(value) => value,
            Err(error) => {
                let _ = media.revoke_by_asset(&full);
                let _ = media.revoke_by_asset(&thumb);
                return Err(error);
            }
        };
        runtime
            .0
            .lock()
            .expect("capture runtime poisoned")
            .insert(files.capture_id.0.clone());
        Ok((
            dto::CaptureView {
                id: files.capture_id.0.clone(),
                game_id: files.game_id.as_ref().map(|id| id.0.clone()),
                captured_at,
                image,
                thumbnail,
                width: files.width,
                height: files.height,
                is_new: true,
            },
            commit,
        ))
    })();
    if built.is_err() && platform.ports.capture.discard_unregistered(&files).is_err() {
        return Err(failure("壁纸导入失败且临时文件未能清理"));
    }
    built
}

#[tauri::command]
pub async fn captures_import_wallpaper(
    window: WebviewWindow,
    app: tauri::AppHandle,
    game_id: Option<String>,
) -> Result<dto::Read<Option<dto::CaptureView>>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let validated_game_id = match game_id {
            Some(id) => {
                let gid = GameId(id);
                if !coordinator.read(|s| s.documents.catalog.facts.contains_key(&gid)) {
                    return Err(CoreError::new(ErrorCode::NotFound, "Game not found", false).into());
                }
                Some(gid)
            }
            None => None,
        };
        let Some(selected_path) = shell_win::capture::pick_wallpaper_file()? else {
            return Ok(dto::Read {
                rev: coordinator.snapshot().rev,
                data: None,
            });
        };
        use std::io::Read;
        let max_bytes = 24 * 1024 * 1024usize;
        let mut bytes = Vec::new();
        std::fs::File::open(&selected_path)
            .map_err(|_| failure("无法打开所选壁纸文件"))?
            .take((max_bytes + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| failure("无法读取所选壁纸文件"))?;
        if bytes.len() > max_bytes {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "壁纸图片大小超出 24MB 限制",
                false,
            )
            .into());
        }
        let (view, commit) = register_imported_capture(&app, &bytes, validated_game_id)?;
        Ok(dto::Read {
            rev: commit.rev,
            data: Some(view),
        })
    })
    .await
    .map_err(|_| failure("壁纸导入任务失败"))?
}

#[tauri::command]
pub async fn captures_adopt_game_wallpaper(
    window: WebviewWindow,
    app: tauri::AppHandle,
    game_id: String,
    wallpaper_url: String,
    set_as_background: bool,
    add_to_home: bool,
) -> Result<dto::Read<dto::CaptureView>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let media = app.state::<Arc<MediaRegistry>>();
        let allowed = coordinator.read(|s| {
            s.snapshot
                .games
                .iter()
                .find(|g| g.id == game_id)
                .is_some_and(|g| {
                    g.media.hero.as_deref() == Some(wallpaper_url.as_str())
                        || g.media.wallpapers.iter().any(|u| u == &wallpaper_url)
                })
        });
        if !allowed {
            return Err(
                CoreError::new(ErrorCode::AccessDenied, "所选壁纸不属于当前游戏", false).into(),
            );
        }
        let desc = media
            .descriptor_for_url(&wallpaper_url)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "壁纸资源不可用", false))?;
        let file = shell_win::fs::open_media(&desc)?;
        let len = file.len();
        let max_bytes = 24 * 1024 * 1024u64;
        if len == 0 || len > max_bytes {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "壁纸图片大小超出 24MB 限制",
                false,
            )
            .into());
        }
        let mut bytes = Vec::with_capacity(len as usize);
        let chunk_max = shell_core::ports::MAX_MEDIA_READ;
        while (bytes.len() as u64) < len {
            let remaining = (len - bytes.len() as u64) as usize;
            let count = remaining.min(chunk_max);
            let chunk = file.read_at(bytes.len() as u64, count)?;
            if chunk.len() != count {
                return Err(failure("读取壁纸文件不完整"));
            }
            bytes.extend_from_slice(&chunk);
        }
        let (view, mut commit) =
            register_imported_capture(&app, &bytes, Some(GameId(game_id.clone())))?;
        let fs = platform.ports.storage.as_ref();
        if set_as_background {
            commit = set_game_background(
                &coordinator,
                fs,
                &paths.data_root,
                &media,
                &view.id,
                &game_id,
            )?;
        }
        if add_to_home {
            let capture_id = view.id.clone();
            commit = coordinator.commit(
                |state| {
                    let ids = &mut state.documents.settings.preferences.home_wallpaper_ids;
                    if ids.contains(&capture_id) {
                        return Ok(false);
                    }
                    ids.push(capture_id);
                    Ok(true)
                },
                |state| {
                    save_document(
                        fs,
                        &paths.data_root.join("settings.json"),
                        &state.documents.settings,
                    )?;
                    Ok(())
                },
                vec![],
            )?;
        }
        Ok(dto::Read {
            rev: commit.rev,
            data: view,
        })
    })
    .await
    .map_err(|_| failure("壁纸采纳任务失败"))?
}

fn finish_saved_capture(
    view: dto::CaptureView,
    commit: dto::Commit,
    restore: Result<(), IpcError>,
    notify: impl FnOnce(&dto::CaptureView),
) -> Result<dto::Read<dto::CaptureView>, IpcError> {
    notify(&view);
    if restore.is_err() {
        return Err(IpcError {
            code: ErrorCode::Io,
            message: "Screenshot was saved but the overlay could not be restored".into(),
            retryable: false,
        });
    }
    Ok(dto::Read {
        rev: commit.rev,
        data: view,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::{
        project_documents, CoordinatorState, ProjectionInputs, StartupDocuments,
    };
    struct FailedIndexSave<'a>(&'a dyn StorageFs);
    impl StorageFs for FailedIndexSave<'_> {
        fn read_limited(
            &self,
            path: &Path,
            limit: usize,
        ) -> shell_core::ports::PortResult<Vec<u8>> {
            self.0.read_limited(path, limit)
        }
        fn list_dir(
            &self,
            path: &Path,
            cursor: Option<&str>,
            limit: usize,
        ) -> shell_core::ports::PortResult<shell_core::ports::DirectoryPage> {
            self.0.list_dir(path, cursor, limit)
        }
        fn canonicalize(&self, path: &Path) -> shell_core::ports::PortResult<std::path::PathBuf> {
            self.0.canonicalize(path)
        }
        fn replace_synced_atomic(&self, _: &Path, _: &[u8]) -> shell_core::ports::PortResult<()> {
            Err(CoreError::new(
                ErrorCode::Io,
                "injected index save failure",
                true,
            ))
        }
        fn rename_same_volume(&self, from: &Path, to: &Path) -> shell_core::ports::PortResult<()> {
            self.0.rename_same_volume(from, to)
        }
        fn remove_file(&self, path: &Path) -> shell_core::ports::PortResult<()> {
            self.0.remove_file(path)
        }
        fn watch(
            &self,
            paths: &[std::path::PathBuf],
            sink: shell_core::ports::EventSink<shell_core::ports::FileChange>,
        ) -> shell_core::ports::PortResult<Box<dyn shell_core::ports::Subscription>> {
            self.0.watch(paths, sink)
        }
        fn open_media(
            &self,
            descriptor: &AssetDescriptor,
        ) -> shell_core::ports::PortResult<Box<dyn shell_core::ports::VerifiedMediaFile>> {
            self.0.open_media(descriptor)
        }
    }
    #[test]
    fn capture_registration_persists_once_and_rejects_stale_session() {
        let root = std::env::temp_dir().join(format!(
            "capture-w34-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(root.join("captures")).unwrap();
        let png_path = root.join("captures/full.png");
        let thumbnail_path = root.join("captures/thumb.png");
        std::fs::write(&png_path, b"full").unwrap();
        std::fs::write(&thumbnail_path, b"thumb").unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let docs = StartupDocuments::default();
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let files = CapturedFiles {
            capture_id: CaptureId("capture-1".into()),
            png_path,
            thumbnail_path,
            width: 1,
            height: 1,
            captured_at: 0,
            game_id: None,
        };
        assert!(
            register_capture(&coordinator, &fs, &root, &files, Some("old-session"), 0).is_err()
        );
        assert!(index(&fs, &root).unwrap().captures.is_empty());
        coordinator
            .commit(
                |state| {
                    state.snapshot.session.game_id = Some("failed-game".into());
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert!(
            register_capture(&coordinator, &FailedIndexSave(&fs), &root, &files, None, 1).is_err()
        );
        assert!(index(&fs, &root).unwrap().captures.is_empty());
        assert_eq!(coordinator.snapshot().rev, 1);
        let (idle, old_generation) = coordinator.capture_session();
        coordinator
            .commit(
                |state| {
                    state.snapshot.session.session_id = Some("running".into());
                    state.snapshot.session.game_id = Some("game".into());
                    state.snapshot.session.lifecycle = dto::SessionLifecycle::Running;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        coordinator
            .commit(
                |state| {
                    state.snapshot.session = idle;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert!(register_capture(&coordinator, &fs, &root, &files, None, old_generation).is_err());
        assert!(index(&fs, &root).unwrap().captures.is_empty());
        let (_, current_generation) = coordinator.capture_session();
        assert_eq!(
            register_capture(&coordinator, &fs, &root, &files, None, current_generation)
                .unwrap()
                .rev,
            4
        );
        assert!(
            register_capture(&coordinator, &fs, &root, &files, None, current_generation).is_err()
        );
        assert_eq!(index(&fs, &root).unwrap().captures.len(), 1);
        let view = dto::CaptureView {
            id: "capture-1".into(),
            game_id: None,
            captured_at: "1970-01-01T00:00:00.000Z".into(),
            image: "image".into(),
            thumbnail: "thumbnail".into(),
            width: 1,
            height: 1,
            is_new: true,
        };
        let result = finish_saved_capture(
            view,
            dto::Commit { rev: 4 },
            Err(failure("injected restore failure")),
            |view| {
                let notice = shell_core::notifications::Notice {
                    id: NoticeId(format!("capture:{}", view.id)),
                    kind: shell_core::notifications::NoticeKind::Info,
                    occurred_at: 0,
                    read_at: None,
                    title: "Screenshot captured".into(),
                    body: None,
                    target: Some(shell_core::notifications::NoticeTarget::Captures),
                };
                super::super::notifications::persist_notices(
                    &coordinator,
                    &fs,
                    &root.join("notifications.json"),
                    vec![notice],
                    None,
                )
                .unwrap();
            },
        );
        let error = result.unwrap_err();
        assert!(!error.retryable && error.message.contains("was saved"));
        let view = dto::CaptureView {
            id: "capture-1".into(),
            game_id: None,
            captured_at: "1970-01-01T00:00:00.000Z".into(),
            image: "image".into(),
            thumbnail: "thumbnail".into(),
            width: 1,
            height: 1,
            is_new: true,
        };
        let mut diagnostic = String::new();
        let saved = finish_saved_capture(view, dto::Commit { rev: 4 }, Ok(()), |_| {
            let notice = shell_core::notifications::Notice {
                id: NoticeId("capture:other".into()),
                kind: shell_core::notifications::NoticeKind::Info,
                occurred_at: 0,
                read_at: None,
                title: "Screenshot captured".into(),
                body: None,
                target: None,
            };
            let result = super::super::notifications::persist_notices(
                &coordinator,
                &fs,
                &root,
                vec![notice],
                None,
            );
            assert!(super::super::notifications::notice_save_outcome(
                result,
                super::super::notifications::NoticeSource::Screenshot,
                |message| {
                    diagnostic = message.into();
                    Ok(())
                }
            )
            .is_none());
        });
        assert!(saved.is_ok());
        assert_eq!(diagnostic, "Screenshot notification could not be saved");
        assert!(!diagnostic.contains(&root.to_string_lossy().to_string()));
        let LoadedDocument::Loaded { value: notices, .. } =
            load_document::<shell_core::notifications::Notifications>(
                &fs,
                &root.join("notifications.json"),
                1,
            )
            .unwrap()
        else {
            panic!("missing screenshot notice")
        };
        assert_eq!(notices.notices.len(), 1);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn background_transaction_preserves_state_on_failures_and_shared_media() {
        use crate::coordinator::GameProjection;
        use shell_core::{
            catalog::{GameFact, LaunchMetadata},
            ports::Platform,
        };
        let root = std::env::temp_dir().join(format!(
            "background-w34-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(root.join("captures")).unwrap();
        std::fs::write(root.join("captures/old.png"), b"old").unwrap();
        std::fs::write(root.join("captures/new.png"), b"new").unwrap();
        std::fs::write(root.join("captures/newthumb.png"), b"newthumb").unwrap();
        std::fs::write(root.join("captures/oldthumb.png"), b"oldthumb").unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let media = MediaRegistry::default();
        let old_descriptor = descriptor(&fs, &root, Path::new("captures/old.png")).unwrap();
        let old_url = media.register(old_descriptor.clone()).unwrap();
        let mut docs = StartupDocuments::default();
        let mut projections = std::collections::BTreeMap::new();
        for n in 1..=2 {
            let id = GameId(format!("steam:{n}"));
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
                    source_id: n.to_string(),
                    title: format!("Game {n}"),
                    tags: vec![],
                    installed: true,
                    install_root: None,
                    install_bytes: None,
                    launch: LaunchMetadata::Steam {
                        app_id: n.to_string(),
                    },
                    assets: Default::default(),
                },
            );
            docs.catalog
                .overrides
                .entry(id.clone())
                .or_default()
                .assets
                .insert("background".into(), "capture:capture-2".into());
            projections.insert(
                id,
                GameProjection {
                    can_start: true,
                    can_install: false,
                    platinum: false,
                    trophy_progress: None,
                    media: dto::GameMedia {
                        cover: None,
                        hero: Some(old_url.clone()),
                        logo: None,
                        trailer: None,
                        theme: None,
                        ..Default::default()
                    },
                },
            );
        }
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: projections,
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        save_document(&fs, &root.join("catalog.json"), &docs.catalog).unwrap();
        save_document(
            &fs,
            &root.join("captures/index.json"),
            &CaptureIndex {
                schema: 1,
                captures: vec![
                    shell_core::captures::Capture {
                        id: CaptureId("capture-1".into()),
                        game_id: None,
                        captured_at: 0,
                        png_path: "captures/new.png".into(),
                        thumbnail_path: "captures/newthumb.png".into(),
                        width: 1,
                        height: 1,
                    },
                    shell_core::captures::Capture {
                        id: CaptureId("capture-2".into()),
                        game_id: None,
                        captured_at: 0,
                        png_path: "captures/old.png".into(),
                        thumbnail_path: "captures/oldthumb.png".into(),
                        width: 1,
                        height: 1,
                    },
                ],
            },
        )
        .unwrap();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let original_catalog = std::fs::read(root.join("catalog.json")).unwrap();
        assert!(set_game_background(
            &coordinator,
            &FailedIndexSave(&fs),
            &root,
            &media,
            "capture-1",
            "steam:1"
        )
        .is_err());
        assert_eq!(coordinator.snapshot().rev, 0);
        assert_eq!(
            std::fs::read(root.join("catalog.json")).unwrap(),
            original_catalog
        );
        assert_eq!(
            coordinator.snapshot().games[0].media.hero.as_deref(),
            Some(old_url.as_str())
        );
        assert_eq!(media.register(old_descriptor.clone()).unwrap(), old_url);
        set_game_background(&coordinator, &fs, &root, &media, "capture-1", "steam:1").unwrap();
        assert_eq!(coordinator.snapshot().rev, 1);
        assert_ne!(
            coordinator.snapshot().games[0].media.hero.as_deref(),
            Some(old_url.as_str())
        );
        assert_eq!(
            coordinator.snapshot().games[1].media.hero.as_deref(),
            Some(old_url.as_str())
        );
        assert_eq!(media.register(old_descriptor.clone()).unwrap(), old_url);
        let after_success = std::fs::read(root.join("catalog.json")).unwrap();
        let unavailable = MediaRegistry::default();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = unavailable.transaction::<(), ()>(|_| panic!("inject poisoned media lock"));
        }));
        assert!(set_game_background(
            &coordinator,
            &fs,
            &root,
            &unavailable,
            "capture-1",
            "steam:2"
        )
        .is_err());
        assert_eq!(coordinator.snapshot().rev, 1);
        assert_eq!(
            std::fs::read(root.join("catalog.json")).unwrap(),
            after_success
        );
        assert_eq!(
            coordinator.snapshot().games[1].media.hero.as_deref(),
            Some(old_url.as_str())
        );
        set_game_background(&coordinator, &fs, &root, &media, "capture-1", "steam:2").unwrap();
        assert!(coordinator
            .snapshot()
            .games
            .iter()
            .all(|game| game.media.hero.as_deref() != Some(old_url.as_str())));
        assert_eq!(
            media.register(old_descriptor).unwrap(),
            old_url,
            "album capture must retain its old URL"
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    struct FailDeletePhase<'a> {
        inner: &'a dyn StorageFs,
        phase: &'static str,
        remaining: std::sync::atomic::AtomicUsize,
    }
    impl StorageFs for FailDeletePhase<'_> {
        fn read_limited(
            &self,
            path: &Path,
            limit: usize,
        ) -> shell_core::ports::PortResult<Vec<u8>> {
            self.inner.read_limited(path, limit)
        }
        fn list_dir(
            &self,
            path: &Path,
            cursor: Option<&str>,
            limit: usize,
        ) -> shell_core::ports::PortResult<shell_core::ports::DirectoryPage> {
            self.inner.list_dir(path, cursor, limit)
        }
        fn canonicalize(&self, path: &Path) -> shell_core::ports::PortResult<std::path::PathBuf> {
            self.inner.canonicalize(path)
        }
        fn replace_synced_atomic(
            &self,
            path: &Path,
            bytes: &[u8],
        ) -> shell_core::ports::PortResult<()> {
            if path.ends_with("pending_delete.json")
                && String::from_utf8_lossy(bytes).contains(self.phase)
                && self
                    .remaining
                    .try_update(
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                        |n| n.checked_sub(1),
                    )
                    .is_ok()
            {
                return Err(CoreError::new(
                    ErrorCode::Io,
                    "injected phase failure",
                    true,
                ));
            }
            self.inner.replace_synced_atomic(path, bytes)
        }
        fn rename_same_volume(&self, from: &Path, to: &Path) -> shell_core::ports::PortResult<()> {
            self.inner.rename_same_volume(from, to)
        }
        fn remove_file(&self, path: &Path) -> shell_core::ports::PortResult<()> {
            self.inner.remove_file(path)
        }
        fn watch(
            &self,
            paths: &[std::path::PathBuf],
            sink: shell_core::ports::EventSink<shell_core::ports::FileChange>,
        ) -> shell_core::ports::PortResult<Box<dyn shell_core::ports::Subscription>> {
            self.inner.watch(paths, sink)
        }
        fn open_media(
            &self,
            descriptor: &AssetDescriptor,
        ) -> shell_core::ports::PortResult<Box<dyn shell_core::ports::VerifiedMediaFile>> {
            self.inner.open_media(descriptor)
        }
    }
    #[test]
    fn delete_initializes_documents_and_obeys_phase_recovery() {
        for (phase, failures, deleted, fenced) in [
            ("", 0, true, false),
            ("Staged", 1, false, false),
            ("RefsCleaned", 1, false, false),
            ("IndexCleaned", 1, true, false),
            ("IndexCleaned", 2, false, true),
        ] {
            let root = std::env::temp_dir().join(format!(
                "delete-w34-{}",
                super::super::power::token().unwrap()
            ));
            std::fs::create_dir(&root).unwrap();
            std::fs::create_dir(root.join("captures")).unwrap();
            std::fs::write(root.join("captures/full.png"), b"full").unwrap();
            std::fs::write(root.join("captures/thumb.png"), b"thumb").unwrap();
            let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
            let media = MediaRegistry::default();
            let full = descriptor(&fs, &root, Path::new("captures/full.png")).unwrap();
            let thumb = descriptor(&fs, &root, Path::new("captures/thumb.png")).unwrap();
            let old_full = media.register(full).unwrap();
            let old_thumb = media.register(thumb).unwrap();
            let mut docs = StartupDocuments::default();
            docs.settings
                .preferences
                .home_wallpaper_ids
                .push("capture-1".into());
            let game_id = GameId("steam:1".into());
            docs.catalog.facts.insert(
                game_id.clone(),
                shell_core::catalog::GameFact {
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
                    id: game_id.clone(),
                    platform: shell_core::ports::Platform::Steam,
                    source_id: "1".into(),
                    title: "Game".into(),
                    tags: vec![],
                    installed: true,
                    install_root: None,
                    install_bytes: None,
                    launch: shell_core::catalog::LaunchMetadata::Steam { app_id: "1".into() },
                    assets: Default::default(),
                },
            );
            docs.catalog
                .overrides
                .entry(game_id.clone())
                .or_default()
                .assets
                .insert("background".into(), "capture:capture-1".into());
            let mut games = std::collections::BTreeMap::new();
            games.insert(
                game_id,
                crate::coordinator::GameProjection {
                    can_start: true,
                    can_install: false,
                    platinum: false,
                    trophy_progress: None,
                    media: dto::GameMedia {
                        cover: None,
                        hero: Some(old_full.clone()),
                        logo: None,
                        trailer: None,
                        theme: None,
                        ..Default::default()
                    },
                },
            );
            let snapshot = project_documents(
                &docs,
                ProjectionInputs {
                    games,
                    controllers: vec![],
                    downloads: vec![],
                    online: false,
                },
            )
            .unwrap();
            let coordinator = AppCoordinator::new(
                CoordinatorState {
                    snapshot,
                    documents: docs,
                },
                Arc::new(|_| {}),
            )
            .unwrap();
            save_document(
                &fs,
                &root.join("captures/index.json"),
                &CaptureIndex {
                    schema: 1,
                    captures: vec![shell_core::captures::Capture {
                        id: CaptureId("capture-1".into()),
                        game_id: None,
                        captured_at: 0,
                        png_path: "captures/full.png".into(),
                        thumbnail_path: "captures/thumb.png".into(),
                        width: 1,
                        height: 1,
                    }],
                },
            )
            .unwrap();
            let failing = FailDeletePhase {
                inner: &fs,
                phase,
                remaining: std::sync::atomic::AtomicUsize::new(failures),
            };
            let result = delete_capture(&coordinator, &failing, &root, &media, "capture-1");
            assert_eq!(result.is_ok(), deleted, "phase={phase} failures={failures}");
            assert!(root.join("settings.json").is_file() && root.join("catalog.json").is_file());
            if fenced {
                assert!(coordinator
                    .commit(|_| Ok(true), |_| Ok(()), vec![])
                    .is_err());
                shell_core::captures::recover_pending_deletes(&fs, &root).unwrap();
                assert!(index(&fs, &root).unwrap().captures.is_empty());
            } else {
                assert_eq!(index(&fs, &root).unwrap().captures.is_empty(), deleted);
                assert_eq!(root.join("captures/full.png").exists(), !deleted);
                assert_eq!(
                    coordinator.snapshot().games[0].media.hero.is_none(),
                    deleted
                );
                assert_eq!(
                    coordinator.read(|s| s.documents.catalog.overrides[&GameId("steam:1".into())]
                        .assets
                        .contains_key("background")),
                    !deleted
                );
                let LoadedDocument::Loaded { value: catalog, .. } =
                    load_document::<shell_core::catalog::Catalog>(
                        &fs,
                        &root.join("catalog.json"),
                        1,
                    )
                    .unwrap()
                else {
                    panic!("missing catalog")
                };
                assert_eq!(
                    catalog.overrides[&GameId("steam:1".into())]
                        .assets
                        .contains_key("background"),
                    !deleted
                );
                assert_eq!(
                    coordinator
                        .snapshot()
                        .settings
                        .preferences
                        .home_wallpaper_ids
                        .is_empty(),
                    deleted
                );
            }
            if !fenced {
                if deleted {
                    std::fs::write(root.join("captures/full.png"), b"replacement").unwrap();
                    std::fs::write(root.join("captures/thumb.png"), b"replacement").unwrap();
                }
                for url in [old_full, old_thumb] {
                    let path = url.strip_prefix("ms-media://localhost").unwrap();
                    let request = tauri::http::Request::builder()
                        .uri(path)
                        .body(Vec::new())
                        .unwrap();
                    let status = crate::media_proto::handle(
                        &media,
                        request,
                        "main",
                        "http://tauri.localhost",
                    )
                    .status();
                    assert_eq!(status, if deleted { 404 } else { 200 });
                }
            }
            drop(fs);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
