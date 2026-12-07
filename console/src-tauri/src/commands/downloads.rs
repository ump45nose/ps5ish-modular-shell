use super::{denied, invalid, main_only};
use crate::{coordinator::AppCoordinator, dto, error::IpcError};
use shell_core::{
    ids::GameId,
    ports::{DownloadAction as Action, Platform, StorageSizeSource},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Instant;
use tauri::{Emitter, Manager, State};

type StorageKey = Vec<(String, Option<String>, Option<u64>)>;
#[derive(Default)]
pub struct StorageRuntime(
    Mutex<Option<(StorageKey, dto::StorageSummary, Instant)>>,
    AtomicU64,
    Mutex<Option<DownloadObserver>>,
    AtomicBool,
);
struct DownloadObserver {
    paths: Vec<std::path::PathBuf>,
    target: Arc<Mutex<String>>,
    _subscription: Box<dyn shell_core::ports::Subscription>,
}
impl StorageRuntime {
    /// Called on host shutdown to stop filesystem notifications and release workers.
    pub fn stop_download_observer(&self) {
        self.3.store(true, Ordering::SeqCst);
        self.2.lock().expect("download observer poisoned").take();
    }
    pub fn invalidate(&self) {
        *self.0.lock().expect("storage cache poisoned") = None;
    }
    fn get_or_compute(
        &self,
        key: StorageKey,
        requested: Instant,
        compute: impl FnOnce() -> Result<dto::StorageSummary, IpcError>,
    ) -> Result<dto::StorageSummary, IpcError> {
        let mut cached = self.0.lock().expect("storage cache poisoned");
        if let Some((old_key, data, completed)) = cached.as_ref() {
            if old_key == &key && requested <= *completed {
                return Ok(data.clone());
            }
        }
        let data = compute()?;
        *cached = Some((key, data.clone(), Instant::now()));
        Ok(data)
    }
}

pub(crate) fn scan_downloads(
    platform: &shell_win::platform::WinPlatform,
) -> Result<Vec<dto::DownloadView>, IpcError> {
    Ok(match platform.ports.registry.steam_install_root()? {
        Some(root) => {
            let batch = shell_core::scanners::scan_steam(platform.ports.storage.as_ref(), &root);
            if !batch.is_complete() {
                return Err(shell_core::error::CoreError::new(
                    shell_core::error::ErrorCode::Io,
                    "Steam download observation incomplete",
                    true,
                )
                .into());
            }
            batch
                .downloads
                .into_iter()
                .map(|d| dto::DownloadView {
                    game_id: d.game_id.0,
                    kind: d.kind,
                    status: dto::DownloadStatus::Unknown,
                    downloaded_bytes: d.downloaded_bytes,
                    total_bytes: d.total_bytes,
                    bytes_per_second: None,
                    eta_seconds: None,
                })
                .collect()
        }
        None => Vec::new(),
    })
}

fn download_watch_paths(
    platform: &shell_win::platform::WinPlatform,
) -> Result<Vec<std::path::PathBuf>, IpcError> {
    let Some(root) = platform.ports.registry.steam_install_root()? else {
        return Ok(vec![]);
    };
    let manifest = match platform
        .ports
        .storage
        .read_limited(&root.join("steamapps/libraryfolders.vdf"), 8 * 1024 * 1024)
    {
        Ok(bytes) => Some(bytes),
        Err(error) if error.code == shell_core::error::ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    watch_paths_for_manifest(&root, manifest.as_deref())
}
fn watch_paths_for_manifest(
    root: &std::path::Path,
    bytes: Option<&[u8]>,
) -> Result<Vec<std::path::PathBuf>, IpcError> {
    let mut paths = std::collections::BTreeSet::from([root.join("steamapps")]);
    if let Some(bytes) = bytes {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
        let (doc, error) = shell_core::scanners::vdf::parse_lenient(text);
        if error.is_some() {
            return Err(invalid());
        }
        if let Some(libraries) = doc.get("libraryfolders").and_then(|v| v.object()) {
            for (key, value) in libraries {
                if key.bytes().all(|b| b.is_ascii_digit()) {
                    if let Some(path) = value.text().or_else(|| value.string("path")) {
                        paths.insert(std::path::PathBuf::from(path).join("steamapps"));
                    }
                }
            }
        }
    }
    Ok(paths.into_iter().collect())
}

fn ensure_download_observer(
    app: &tauri::AppHandle,
    platform: &Arc<shell_win::platform::WinPlatform>,
    runtime: &Arc<StorageRuntime>,
    label: &str,
) -> Result<(), IpcError> {
    if runtime.3.load(Ordering::SeqCst) {
        return Ok(());
    }
    let paths = download_watch_paths(platform)?;
    let mut observer = runtime.2.lock().expect("download observer poisoned");
    if runtime.3.load(Ordering::SeqCst) {
        return Ok(());
    }
    if let Some(current) = observer.as_mut() {
        if current.paths == paths {
            *current.target.lock().expect("download target poisoned") = label.into();
            return Ok(());
        }
    }
    if paths.is_empty() {
        observer.take();
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let subscription = platform.ports.storage.watch(&paths, tx)?;
    let target = Arc::new(Mutex::new(label.to_owned()));
    let target_worker = target.clone();
    let weak_runtime = Arc::downgrade(runtime);
    let platform = platform.clone();
    let app = app.clone();
    *observer = Some(DownloadObserver {
        paths,
        target,
        _subscription: subscription,
    });
    std::thread::spawn(move || {
        let mut next = Instant::now() + std::time::Duration::from_secs(1);
        while rx.recv().is_ok() {
            while let Some(wait) = next.checked_duration_since(Instant::now()) {
                match rx.recv_timeout(wait) {
                    Ok(_) => (),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            let Some(runtime) = weak_runtime.upgrade() else {
                return;
            };
            if runtime.3.load(Ordering::SeqCst) {
                return;
            }
            let generation = runtime.1.fetch_add(1, Ordering::SeqCst) + 1;
            match scan_downloads(&platform).and_then(|items| {
                publish_downloads(&app.state::<AppCoordinator>(), &runtime, generation, items)
            }) {
                Ok((commit, true)) => {
                    let label = target_worker
                        .lock()
                        .expect("download target poisoned")
                        .clone();
                    if let Some(window) = app.get_webview_window(&label) {
                        let _ = window
                            .emit("downloads:progress", serde_json::json!({"rev": commit.rev}));
                    }
                }
                Ok(_) => (),
                Err(error) => eprintln!("Download observation failed: {}", error.message),
            }
            next = Instant::now() + std::time::Duration::from_secs(1);
            let label = target_worker
                .lock()
                .expect("download target poisoned")
                .clone();
            if let Err(error) = ensure_download_observer(&app, &platform, &runtime, &label) {
                eprintln!("Download watcher failed: {}", error.message);
            }
        }
    });
    Ok(())
}

fn publish_downloads(
    coordinator: &AppCoordinator,
    runtime: &StorageRuntime,
    generation: u64,
    items: Vec<dto::DownloadView>,
) -> Result<(dto::Commit, bool), IpcError> {
    let mut changed = false;
    let commit = coordinator.commit(
        |state| {
            if runtime.1.load(Ordering::SeqCst) != generation {
                return Err(shell_core::error::CoreError::new(
                    shell_core::error::ErrorCode::StaleSession,
                    "Download observation superseded",
                    true,
                )
                .into());
            }
            changed = state.snapshot.downloads != items;
            state.snapshot.downloads = items;
            Ok(changed)
        },
        |_| Ok(()),
        vec![],
    )?;
    Ok((commit, changed))
}

#[tauri::command]
pub async fn downloads_get_snapshot(
    window: tauri::WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    runtime: State<'_, Arc<StorageRuntime>>,
) -> Result<dto::Read<dto::DownloadsSnapshot>, IpcError> {
    if !matches!(window.label(), "main" | "overlay") {
        return Err(denied());
    }
    let generation = runtime.1.fetch_add(1, Ordering::SeqCst) + 1;
    let scan_platform = Arc::clone(platform.inner());
    let scan_runtime = Arc::clone(runtime.inner());
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    let items = tauri::async_runtime::spawn_blocking(
        move || -> Result<Vec<dto::DownloadView>, IpcError> {
            ensure_download_observer(&app, &scan_platform, &scan_runtime, &label)?;
            scan_downloads(&scan_platform)
        },
    )
    .await
    .map_err(|_| {
        shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Download observation task failed",
            true,
        )
    })??;
    let (commit, changed) = publish_downloads(&coordinator, &runtime, generation, items)?;
    if changed {
        let _ = window.emit("downloads:progress", serde_json::json!({"rev": commit.rev}));
    }
    let now = chrono::DateTime::from_timestamp_millis(platform.ports.clock.utc_now())
        .ok_or_else(invalid)?
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let controls = [
        dto::DownloadActionKind::Pause,
        dto::DownloadActionKind::Resume,
        dto::DownloadActionKind::Prioritize,
        dto::DownloadActionKind::OpenPlatform,
    ]
    .into_iter()
    .map(|kind| {
        let available = kind == dto::DownloadActionKind::OpenPlatform;
        dto::DownloadControl {
            kind,
            available,
            reason: (!available)
                .then(|| "The platform does not expose a verified download control API".into()),
        }
    })
    .collect();
    coordinator.read(|state| {
        Ok(dto::Read {
            rev: state.snapshot.rev,
            data: dto::DownloadsSnapshot {
                items: state.snapshot.downloads.clone(),
                observed_at: now,
                controls,
            },
        })
    })
}

#[tauri::command]
pub fn downloads_control(
    window: tauri::WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    action: dto::DownloadAction,
) -> Result<dto::Read<dto::PlatformActionResult>, IpcError> {
    main_only(window.label())?;
    let id = action.game_id.map(GameId);
    let (action, target) = match action.kind {
        dto::DownloadActionKind::Pause => {
            (Action::Pause { game_id: id }, dto::PlatformTarget::Steam)
        }
        dto::DownloadActionKind::Resume => {
            (Action::Resume { game_id: id }, dto::PlatformTarget::Steam)
        }
        dto::DownloadActionKind::Prioritize => (
            Action::Prioritize {
                game_id: id.ok_or_else(invalid)?,
            },
            dto::PlatformTarget::Steam,
        ),
        dto::DownloadActionKind::OpenPlatform => {
            let source = match id {
                Some(id) => coordinator
                    .read(|s| s.documents.catalog.facts.get(&id).map(|f| f.platform))
                    .ok_or_else(invalid)?,
                None => Platform::Steam,
            };
            let target = match source {
                Platform::Steam => dto::PlatformTarget::Steam,
                Platform::Epic => dto::PlatformTarget::Epic,
                Platform::Xbox => dto::PlatformTarget::Xbox,
                Platform::Local => return Err(invalid()),
            };
            (Action::OpenPlatform { platform: source }, target)
        }
    };
    platform.ports.storage_backend.downloads_control(action)?;
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data: dto::PlatformActionResult {
            status: dto::PlatformActionStatus::OpenedPlatform,
            target,
        },
    })
}

#[tauri::command]
pub async fn storage_get_summary(
    window: tauri::WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    runtime: State<'_, Arc<StorageRuntime>>,
) -> Result<dto::Read<dto::StorageSummary>, IpcError> {
    main_only(window.label())?;
    let (key, games, unavailable) = coordinator.read(|state| {
        let key = state
            .documents
            .catalog
            .facts
            .values()
            .filter(|f| f.installed)
            .map(|f| (f.id.0.clone(), f.install_root.clone(), f.install_bytes))
            .collect::<StorageKey>();
        let unavailable = state
            .documents
            .catalog
            .facts
            .values()
            .filter(|f| f.installed && f.install_root.is_none())
            .map(|f| dto::StorageGame {
                game_id: f.id.0.clone(),
                drive_id: None,
                size_bytes: f.install_bytes,
                size_source: if f.install_bytes.is_some() {
                    dto::SizeSource::Manifest
                } else {
                    dto::SizeSource::Unknown
                },
                unavailable_reason: Some("Installation location is unavailable".into()),
            })
            .collect::<Vec<_>>();
        let games = state
            .documents
            .catalog
            .facts
            .values()
            .filter(|f| f.installed)
            .filter_map(|f| {
                f.install_root
                    .as_ref()
                    .map(|path| shell_core::ports::InstalledGameSize {
                        game_id: f.id.clone(),
                        install_root: path.into(),
                        known_bytes: f.install_bytes,
                    })
            })
            .collect::<Vec<_>>();
        (key, games, unavailable)
    });
    let scan_platform = Arc::clone(platform.inner());
    let scan_runtime = Arc::clone(runtime.inner());
    let scan_key = key.clone();
    let requested = Instant::now();
    let data = tauri::async_runtime::spawn_blocking(move || {
        scan_runtime.get_or_compute(scan_key, requested, || {
            let summary = scan_platform
                .ports
                .storage_backend
                .summarize(&games, &AtomicBool::new(false))?;
            let drives = summary
                .volumes
                .into_iter()
                .map(|v| {
                    let id = v.path.to_string_lossy().into_owned();
                    let relevant: Vec<_> = summary
                        .games
                        .iter()
                        .filter(|g| g.drive_id.as_deref() == Some(id.as_str()))
                        .collect();
                    let games_bytes = relevant
                        .iter()
                        .try_fold(0u64, |sum, g| sum.checked_add(g.size_bytes?));
                    let other_bytes = v
                        .total_bytes
                        .zip(v.available_bytes)
                        .and_then(|(total, free)| total.checked_sub(free))
                        .zip(games_bytes)
                        .and_then(|(used, games)| used.checked_sub(games));
                    dto::StorageDrive {
                        label: id.clone(),
                        id,
                        total_bytes: v.total_bytes,
                        free_bytes: v.available_bytes,
                        games_bytes,
                        other_bytes,
                        unavailable_reason: v.unavailable_reason,
                    }
                })
                .collect();
            let mut games: Vec<_> = summary
                .games
                .into_iter()
                .map(|g| dto::StorageGame {
                    game_id: g.game_id.0,
                    drive_id: g.drive_id,
                    size_bytes: g.size_bytes,
                    size_source: match g.size_source {
                        StorageSizeSource::Manifest => dto::SizeSource::Manifest,
                        StorageSizeSource::Measured => dto::SizeSource::Measured,
                        StorageSizeSource::Unknown => dto::SizeSource::Unknown,
                    },
                    unavailable_reason: g.unavailable_reason,
                })
                .collect();
            games.extend(unavailable);
            Ok(dto::StorageSummary { drives, games })
        })
    })
    .await
    .map_err(|_| {
        shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Storage scan task failed",
            true,
        )
    })??;
    let (rev, current_key) = coordinator.read(|state| {
        (
            state.snapshot.rev,
            state
                .documents
                .catalog
                .facts
                .values()
                .filter(|f| f.installed)
                .map(|f| (f.id.0.clone(), f.install_root.clone(), f.install_bytes))
                .collect::<StorageKey>(),
        )
    });
    if current_key != key {
        runtime.invalidate();
        return Err(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::StaleSession,
            "Library changed during storage scan",
            true,
        )
        .into());
    }
    Ok(dto::Read { rev, data })
}

#[tauri::command]
pub fn storage_uninstall(
    window: tauri::WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, super::CommandPaths>,
    sessions: State<'_, super::session::SessionRuntime>,
    game_id: String,
) -> Result<dto::Read<dto::PlatformActionResult>, IpcError> {
    use shell_core::{
        catalog::LaunchMetadata,
        error::{CoreError, ErrorCode},
        ports::UninstallPlan,
        storage_io::save_document,
    };
    main_only(window.label())?;
    let _lease = sessions.launch.lock().expect("launch lock poisoned");
    let mut result = None;
    let commit =
        coordinator.commit(
            |state| {
                let id = GameId(game_id);
                if state.snapshot.session.game_id.as_deref() == Some(id.0.as_str())
                    && matches!(
                        state.snapshot.session.lifecycle,
                        dto::SessionLifecycle::Launching
                            | dto::SessionLifecycle::LauncherTransition
                            | dto::SessionLifecycle::Running
                    )
                {
                    return Err(CoreError::new(
                        ErrorCode::FileBusy,
                        "Cannot uninstall an active game",
                        true,
                    )
                    .into());
                }
                let fact =
                    state.documents.catalog.facts.get(&id).ok_or_else(|| {
                        CoreError::new(ErrorCode::NotFound, "Game not found", false)
                    })?;
                let (plan, target) = match &fact.launch {
                    LaunchMetadata::Steam { app_id } => (
                        UninstallPlan::Steam {
                            app_id: app_id.clone(),
                        },
                        dto::PlatformTarget::Steam,
                    ),
                    LaunchMetadata::Epic {
                        namespace,
                        catalog_item_id,
                        app_name,
                    } => (
                        UninstallPlan::Epic {
                            namespace: namespace.clone(),
                            catalog_item_id: catalog_item_id.clone(),
                            app_name: app_name.clone(),
                        },
                        dto::PlatformTarget::Epic,
                    ),
                    LaunchMetadata::Xbox { aumid } => (
                        UninstallPlan::Xbox {
                            aumid: aumid.clone(),
                        },
                        dto::PlatformTarget::Xbox,
                    ),
                    LaunchMetadata::Local { executable, .. } => {
                        if !state.documents.catalog.manual_games.contains_key(&id) {
                            return Err(invalid());
                        }
                        let dir = std::path::Path::new(executable)
                            .parent()
                            .ok_or_else(invalid)?
                            .to_owned();
                        (
                            UninstallPlan::Local {
                                installation_directory: dir,
                            },
                            dto::PlatformTarget::Library,
                        )
                    }
                };
                platform.ports.storage_backend.uninstall(plan)?;
                let local = target == dto::PlatformTarget::Library;
                if local {
                    state.documents.catalog.manual_games.remove(&id);
                    state.documents.catalog.facts.remove(&id);
                    for collection in state.documents.catalog.collections.values_mut() {
                        collection.members.remove(&id);
                    }
                    state.snapshot.games.retain(|g| g.id != id.0);
                }
                result = Some(dto::PlatformActionResult {
                    status: if local {
                        dto::PlatformActionStatus::Completed
                    } else {
                        dto::PlatformActionStatus::OpenedPlatform
                    },
                    target,
                });
                Ok(local)
            },
            |state| {
                save_document(
                    platform.ports.storage.as_ref(),
                    &paths.data_root.join("catalog.json"),
                    &state.documents.catalog,
                )?;
                Ok(())
            },
            vec![],
        )?;
    Ok(dto::Read {
        rev: commit.rev,
        data: result.expect("uninstall result"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observes_all_steam_libraries_and_rejects_broken_manifest() {
        let root = std::path::Path::new("C:\\Steam");
        let manifest =
            br#""libraryfolders" { "0" { "path" "C:\\Steam" } "1" { "path" "D:\\Games" } }"#;
        let paths = watch_paths_for_manifest(root, Some(manifest)).unwrap();
        assert!(paths.contains(&root.join("steamapps")));
        assert!(paths.contains(&std::path::PathBuf::from("D:\\Games").join("steamapps")));
        assert!(watch_paths_for_manifest(root, Some(br#""libraryfolders" { "0""#)).is_err());
    }
    #[test]
    fn native_directory_watch_delivers_manifest_change() {
        use shell_core::ports::StorageFs;
        let root = std::env::temp_dir().join(format!(
            "downloads-w34-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let watch = fs.watch(std::slice::from_ref(&root), tx).unwrap();
        std::fs::write(root.join("appmanifest_1.acf"), b"changed").unwrap();
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .path,
            root
        );
        drop(watch);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn storage_scans_are_shared_and_invalidation_reloads() {
        let runtime = Arc::new(StorageRuntime::default());
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let gate = Arc::new(std::sync::Barrier::new(5));
        let requested = Instant::now();
        let mut workers = Vec::new();
        for _ in 0..4 {
            let (runtime, calls, gate) = (runtime.clone(), calls.clone(), gate.clone());
            workers.push(std::thread::spawn(move || {
                gate.wait();
                runtime
                    .get_or_compute(vec![], requested, || {
                        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        Ok(dto::StorageSummary {
                            drives: vec![],
                            games: vec![],
                        })
                    })
                    .unwrap();
            }));
        }
        gate.wait();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        runtime
            .get_or_compute(vec![], Instant::now(), || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(dto::StorageSummary {
                    drives: vec![],
                    games: vec![],
                })
            })
            .unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        runtime.invalidate();
        runtime
            .get_or_compute(vec![], requested, || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(dto::StorageSummary {
                    drives: vec![],
                    games: vec![],
                })
            })
            .unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn older_download_observation_cannot_overwrite_newer_result() {
        use crate::coordinator::{
            project_documents, CoordinatorState, ProjectionInputs, StartupDocuments,
        };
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
        let runtime = StorageRuntime::default();
        let old = runtime.1.fetch_add(1, Ordering::SeqCst) + 1;
        let new = runtime.1.fetch_add(1, Ordering::SeqCst) + 1;
        let item = |bytes| dto::DownloadView {
            game_id: "steam:1".into(),
            kind: dto::DownloadKind::Install,
            status: dto::DownloadStatus::Unknown,
            downloaded_bytes: Some(bytes),
            total_bytes: None,
            bytes_per_second: None,
            eta_seconds: None,
        };
        publish_downloads(&coordinator, &runtime, new, vec![item(200)]).unwrap();
        assert!(publish_downloads(&coordinator, &runtime, old, vec![item(100)]).is_err());
        assert_eq!(
            coordinator.snapshot().downloads[0].downloaded_bytes,
            Some(200)
        );
        assert_eq!(coordinator.snapshot().rev, 1);
    }
}
