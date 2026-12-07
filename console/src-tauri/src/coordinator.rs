//! Serialized commits and a single snapshot shared by both windows.
use crate::{
    dto::{AppSnapshot, AppStatePatch, Commit, InvalidatedDomain, StateChanged},
    error::IpcError,
};
use shell_core::error::{CoreError, ErrorCode};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
pub type EventSink = Arc<dyn Fn(StateChanged) + Send + Sync>;

#[derive(Clone)]
pub struct CoordinatorState {
    pub snapshot: AppSnapshot,
    pub documents: StartupDocuments,
}

struct CoordinatorData {
    state: CoordinatorState,
    session_generation: u64,
}

pub struct AppCoordinator {
    state: Mutex<CoordinatorData>,
    // A separate writer gate allows snapshot reads while persistence is in progress.
    writer: Mutex<()>,
    recovery_required: AtomicBool,
    emit: EventSink,
}
impl AppCoordinator {
    pub fn new(mut initial: CoordinatorState, emit: EventSink) -> Result<Self, IpcError> {
        initial.snapshot.rev = 0;
        reproject(&mut initial)?;
        Ok(Self {
            state: Mutex::new(CoordinatorData {
                state: initial,
                session_generation: 0,
            }),
            writer: Mutex::new(()),
            recovery_required: AtomicBool::new(false),
            emit,
        })
    }
    pub fn snapshot(&self) -> AppSnapshot {
        self.state
            .lock()
            .expect("coordinator poisoned")
            .state
            .snapshot
            .clone()
    }
    /// Capture session identity and its internal generation under one lock.
    pub fn capture_session(&self) -> (crate::dto::SessionView, u64) {
        let data = self.state.lock().expect("coordinator poisoned");
        (data.state.snapshot.session.clone(), data.session_generation)
    }
    pub fn read<T>(&self, read: impl FnOnce(&CoordinatorState) -> T) -> T {
        read(&self.state.lock().expect("coordinator poisoned").state)
    }
    /// Stop further writes if a durable capture transaction cannot be recovered.
    /// Startup recovery must finish before another coordinator is created.
    pub(crate) fn require_recovery(&self) {
        self.recovery_required.store(true, Ordering::SeqCst);
    }
    fn ensure_writable(&self) -> Result<(), IpcError> {
        if self.recovery_required.load(Ordering::SeqCst) {
            return Err(CoreError::new(
                ErrorCode::Io,
                "Capture transaction recovery required; restart the shell",
                true,
            )
            .into());
        }
        Ok(())
    }
    /// Mutate a private candidate; persist it before publishing it or emitting any event.
    /// External I/O and slow work happen before this call and must be identity-checked in `change`.
    pub fn commit<C, P>(
        &self,
        change: C,
        persist: P,
        invalidated_domains: Vec<InvalidatedDomain>,
    ) -> Result<Commit, IpcError>
    where
        C: FnOnce(&mut CoordinatorState) -> Result<bool, IpcError>,
        P: FnOnce(&CoordinatorState) -> Result<(), IpcError>,
    {
        self.commit_inner(change, persist, invalidated_domains, None)
    }
    /// Commit only if no session transition occurred since capture started.
    pub fn commit_for_session<C, P>(
        &self,
        generation: u64,
        change: C,
        persist: P,
        invalidated_domains: Vec<InvalidatedDomain>,
    ) -> Result<Commit, IpcError>
    where
        C: FnOnce(&mut CoordinatorState) -> Result<bool, IpcError>,
        P: FnOnce(&CoordinatorState) -> Result<(), IpcError>,
    {
        self.commit_inner(change, persist, invalidated_domains, Some(generation))
    }
    /// Hold the writer while media registration, validation and persistence are
    /// staged. The registry transaction publishes only after persistence succeeds.
    pub fn commit_with_media<C, P>(
        &self,
        media: &crate::media_proto::MediaRegistry,
        change: C,
        persist: P,
        invalidated_domains: Vec<InvalidatedDomain>,
    ) -> Result<Commit, IpcError>
    where
        C: FnOnce(
            &mut CoordinatorState,
            &mut crate::media_proto::MediaTransaction<'_>,
        ) -> Result<bool, IpcError>,
        P: FnOnce(&CoordinatorState) -> Result<(), IpcError>,
    {
        let _writer = self.writer.lock().expect("coordinator writer poisoned");
        self.ensure_writable()?;
        let data = self.state.lock().expect("coordinator poisoned");
        let previous = data.state.clone();
        let generation = data.session_generation;
        drop(data);
        let mut next = previous.clone();
        let prepared = media
            .transaction(|tx| -> Result<Option<(AppStatePatch, u64)>, IpcError> {
                let changed = change(&mut next, tx)?;
                reproject(&mut next)?;
                next.snapshot.rev = previous.snapshot.rev;
                let patch = difference(&previous.snapshot, &next.snapshot);
                if !changed && patch == AppStatePatch::default() {
                    return Ok(None);
                }
                next.snapshot.rev = previous
                    .snapshot
                    .rev
                    .checked_add(1)
                    .filter(|rev| *rev <= MAX_SAFE_INTEGER)
                    .ok_or_else(|| {
                        CoreError::new(ErrorCode::Io, "State revision exhausted", false)
                    })?;
                validate(&next.snapshot)?;
                let next_generation = if previous.snapshot.session != next.snapshot.session {
                    generation.checked_add(1).ok_or_else(|| {
                        CoreError::new(ErrorCode::Io, "Session generation exhausted", false)
                    })?
                } else {
                    generation
                };
                persist(&next)?;
                Ok(Some((patch, next_generation)))
            })
            .map_err(|_| {
                IpcError::from(CoreError::new(
                    ErrorCode::Io,
                    "Media registry unavailable",
                    true,
                ))
            })??;
        let Some((patch, next_generation)) = prepared else {
            return Ok(Commit {
                rev: previous.snapshot.rev,
            });
        };
        let rev = next.snapshot.rev;
        let mut data = self.state.lock().expect("coordinator poisoned");
        data.state = next;
        data.session_generation = next_generation;
        drop(data);
        (self.emit)(StateChanged {
            rev,
            patch,
            invalidated_domains,
        });
        Ok(Commit { rev })
    }
    fn commit_inner<C, P>(
        &self,
        change: C,
        persist: P,
        invalidated_domains: Vec<InvalidatedDomain>,
        expected_generation: Option<u64>,
    ) -> Result<Commit, IpcError>
    where
        C: FnOnce(&mut CoordinatorState) -> Result<bool, IpcError>,
        P: FnOnce(&CoordinatorState) -> Result<(), IpcError>,
    {
        let _writer = self.writer.lock().expect("coordinator writer poisoned");
        self.ensure_writable()?;
        let data = self.state.lock().expect("coordinator poisoned");
        if expected_generation.is_some_and(|generation| generation != data.session_generation) {
            return Err(
                CoreError::new(ErrorCode::StaleSession, "Capture session changed", true).into(),
            );
        }
        let previous = data.state.clone();
        let generation = data.session_generation;
        drop(data);
        let mut next = previous.clone();
        let changed = change(&mut next)?;
        reproject(&mut next)?;
        // The version belongs to the coordinator, never to a caller.
        next.snapshot.rev = previous.snapshot.rev;
        let patch = difference(&previous.snapshot, &next.snapshot);
        if !changed && patch == AppStatePatch::default() {
            return Ok(Commit {
                rev: previous.snapshot.rev,
            });
        }
        next.snapshot.rev = previous
            .snapshot
            .rev
            .checked_add(1)
            .filter(|rev| *rev <= MAX_SAFE_INTEGER)
            .ok_or_else(|| CoreError::new(ErrorCode::Io, "State revision exhausted", false))?;
        validate(&next.snapshot)?;
        let next_generation = if previous.snapshot.session != next.snapshot.session {
            generation.checked_add(1).ok_or_else(|| {
                CoreError::new(ErrorCode::Io, "Session generation exhausted", false)
            })?
        } else {
            generation
        };
        persist(&next)?;
        let rev = next.snapshot.rev;
        let mut data = self.state.lock().expect("coordinator poisoned");
        data.state = next;
        data.session_generation = next_generation;
        drop(data);
        (self.emit)(StateChanged {
            rev,
            patch,
            invalidated_domains,
        });
        Ok(Commit { rev })
    }
}
fn validate(snapshot: &AppSnapshot) -> Result<(), IpcError> {
    fn safe(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Number(n) => n.as_u64().map_or_else(
                || {
                    n.as_i64()
                        .is_none_or(|v| v.unsigned_abs() <= MAX_SAFE_INTEGER)
                },
                |v| v <= MAX_SAFE_INTEGER,
            ),
            serde_json::Value::Array(a) => a.iter().all(safe),
            serde_json::Value::Object(o) => o.values().all(safe),
            _ => true,
        }
    }
    if !snapshot.settings.preferences.trailer_delay.is_finite()
        || snapshot.controllers.iter().any(|device| {
            !(1..=4).contains(&device.player_slot)
                || match device.battery {
                    crate::dto::ControllerBattery::Percent { value } => value > 100,
                    _ => false,
                }
        })
    {
        return Err(
            CoreError::new(ErrorCode::InvalidArgument, "Invalid snapshot value", false).into(),
        );
    }
    let value = serde_json::to_value(snapshot)
        .map_err(|_| CoreError::new(ErrorCode::InvalidArgument, "Invalid snapshot", false))?;
    if !safe(&value) {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Snapshot contains unsafe integer",
            false,
        )
        .into());
    }
    Ok(())
}
// Persisted domains always come from the private documents; callers supply only
// current platform/media facts and transient session/presentation state.
fn reproject(state: &mut CoordinatorState) -> Result<(), IpcError> {
    let old = &state.snapshot;
    let games = old
        .games
        .iter()
        .map(|game| {
            (
                shell_core::ids::GameId(game.id.clone()),
                GameProjection {
                    can_start: game.can_start,
                    can_install: game.can_install,
                    platinum: game.platinum,
                    trophy_progress: game.trophy_progress.clone(),
                    media: game.media.clone(),
                },
            )
        })
        .collect();
    let inputs = ProjectionInputs {
        games,
        controllers: old.controllers.clone(),
        downloads: old.downloads.clone(),
        online: old.online,
    };
    let prev_boot_media_url = old.settings.boot_media_url.clone();
    let mut projected = project_documents(&state.documents, inputs)?;
    projected.rev = old.rev;
    projected.presentation_mode = old.presentation_mode;
    projected.session = old.session.clone();
    if state.documents.settings.boot_media.file.is_some() {
        projected.settings.boot_media_url = prev_boot_media_url;
    } else {
        projected.settings.boot_media_url = None;
    }
    projected.settings.boot_media_missing =
        projected.settings.boot_mode != "builtin" && projected.settings.boot_media_url.is_none();
    state.snapshot = projected;
    Ok(())
}
fn difference(a: &AppSnapshot, b: &AppSnapshot) -> AppStatePatch {
    AppStatePatch {
        presentation_mode: (a.presentation_mode != b.presentation_mode)
            .then_some(b.presentation_mode),
        session: (a.session != b.session).then(|| b.session.clone()),
        games: (a.games != b.games).then(|| b.games.clone()),
        collections: (a.collections != b.collections).then(|| b.collections.clone()),
        hidden_ids: (a.hidden_ids != b.hidden_ids).then(|| b.hidden_ids.clone()),
        settings: (a.settings != b.settings).then(|| b.settings.clone()),
        controllers: (a.controllers != b.controllers).then(|| b.controllers.clone()),
        downloads: (a.downloads != b.downloads).then(|| b.downloads.clone()),
        unread_notice_count: (a.unread_notice_count != b.unread_notice_count)
            .then_some(b.unread_notice_count),
        online: (a.online != b.online).then_some(b.online),
    }
}
#[tauri::command]
pub fn get_app_snapshot(coordinator: tauri::State<'_, AppCoordinator>) -> AppSnapshot {
    coordinator.snapshot()
}

/// Load the durable domain documents after the primary instance owns the mutex.
/// Pending overrides are returned for platform-specific recovery before game launch.
#[derive(Clone, Default)]
pub struct StartupDocuments {
    pub settings: shell_core::settings::StoredSettings,
    pub catalog: shell_core::catalog::Catalog,
    pub notifications: shell_core::notifications::Notifications,
    pub pending_overrides: Option<shell_core::catalog::game_config::ActiveOverrides>,
}
pub fn initialize_documents(
    fs: &dyn shell_core::ports::StorageFs,
    data_root: &std::path::Path,
    legacy_parent: &std::path::Path,
    now: shell_core::time::UtcMillis,
) -> Result<StartupDocuments, IpcError> {
    use shell_core::{
        captures::recover_pending_deletes,
        migration::{apply_import_plan, build_import_plan},
        storage_io::{load_document, Document, LoadedDocument},
    };
    fn loaded<T: Document + Default>(
        v: LoadedDocument<T>,
        domain: &'static str,
        recovered: &mut Vec<&'static str>,
    ) -> T {
        match v {
            LoadedDocument::Missing => T::default(),
            LoadedDocument::Loaded {
                value,
                source,
                diagnostics,
            } => {
                if source == shell_core::storage_io::DocumentSource::Backup
                    || !diagnostics.is_empty()
                {
                    recovered.push(domain);
                }
                value
            }
        }
    }
    recover_pending_deletes(fs, data_root)?;
    let plan = build_import_plan(fs, legacy_parent, data_root, now)?;
    apply_import_plan(fs, &plan)?;
    let mut recovered = Vec::new();
    if plan.catalog_recovered_from_backup {
        recovered.push("catalog");
    }
    let settings = loaded(
        load_document(fs, &data_root.join("settings.json"), 1)?,
        "settings",
        &mut recovered,
    );
    let catalog = loaded(
        load_document(fs, &data_root.join("catalog.json"), 1)?,
        "catalog",
        &mut recovered,
    );
    let mut notifications = loaded(
        load_document(fs, &data_root.join("notifications.json"), 1)?,
        "notifications",
        &mut recovered,
    );
    let pending_overrides = match load_document(fs, &data_root.join("active_overrides.json"), 1)? {
        LoadedDocument::Missing => None,
        LoadedDocument::Loaded {
            value,
            source,
            diagnostics,
        } => {
            if source == shell_core::storage_io::DocumentSource::Backup || !diagnostics.is_empty() {
                recovered.push("overrides");
            }
            Some(value)
        }
    };
    let mut changed = false;
    for domain in recovered {
        use shell_core::{
            ids::NoticeId,
            notifications::{Notice, NoticeKind},
        };
        let title = match domain {
            "settings" => "设置已从备份恢复",
            "catalog" => "游戏资料已从备份恢复",
            "notifications" => "通知已从备份恢复",
            _ => "游戏设置恢复记录已从备份读取",
        };
        changed |= shell_core::notifications::push(
            &mut notifications,
            Notice {
                id: NoticeId(format!("document-backup:{domain}")),
                kind: NoticeKind::System,
                occurred_at: now,
                read_at: None,
                title: title.into(),
                body: Some(
                    "主数据不可用，已读取有效备份；最近的更改可能缺失，请检查相关内容。".into(),
                ),
                target: None,
            },
        )?;
    }
    if changed {
        shell_core::storage_io::save_document(
            fs,
            &data_root.join("notifications.json"),
            &notifications,
        )?;
    }
    Ok(StartupDocuments {
        settings,
        catalog,
        notifications,
        pending_overrides,
    })
}

/// This specific error is nonfatal at startup; storage errors still abort startup.
pub fn override_recovery_pending() -> IpcError {
    IpcError { code: ErrorCode::Unsupported,
        message: "游戏设置尚未恢复，请在结束游戏后重试。若仍有显示恢复待办，请接回原显示器，或在系统设置中恢复记录中的原显示模式/HDR；外部修改不会被强制覆盖。".into(),
        retryable: true }
}

/// Startup tolerates device recovery todos, but never hides a failed durable write.
pub fn recover_startup_overrides(
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    system: &dyn shell_core::ports::SystemControl,
    pending: &mut Option<shell_core::catalog::game_config::ActiveOverrides>,
    restore_transient: impl FnMut(
        shell_core::catalog::game_config::OverrideField,
    ) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    if let Some(active) = pending {
        match recover_overrides(fs, path, system, active, restore_transient) {
            Ok(()) => *pending = None,
            Err(e) if e == override_recovery_pending() => (),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Reconcile persisted display changes against the current hardware and retain every
/// entry that cannot be observed or restored. Process-local overrides are reset
/// to the current global settings by the supplied callback.
pub fn recover_overrides(
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    system: &dyn shell_core::ports::SystemControl,
    active: &mut shell_core::catalog::game_config::ActiveOverrides,
    mut restore_transient: impl FnMut(
        shell_core::catalog::game_config::OverrideField,
    ) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    use shell_core::catalog::game_config::{
        record_restore_result, ApplyStatus, OverrideField, OverrideValue, SemanticMode,
    };
    use shell_core::ports::{DisplayCapabilities, DisplayRequest};
    fn observe(caps: &DisplayCapabilities, value: &OverrideValue) -> Option<OverrideValue> {
        let key = match value {
            OverrideValue::DisplayMode { display_key, .. }
            | OverrideValue::Hdr { display_key, .. } => display_key,
            _ => return None,
        };
        let display = caps.displays.iter().find(|d| &d.display_key == key)?;
        let state = caps
            .current
            .iter()
            .find(|s| s.display_key == *key && s.display_id == display.id)?;
        match value {
            OverrideValue::DisplayMode { .. } => {
                let mode = display.modes.iter().find(|m| m.id == state.mode_id)?;
                Some(OverrideValue::DisplayMode {
                    display_key: key.clone(),
                    mode: SemanticMode {
                        width: mode.width,
                        height: mode.height,
                        refresh_numerator: mode.refresh_numerator,
                        refresh_denominator: mode.refresh_denominator,
                    },
                })
            }
            OverrideValue::Hdr { .. } => Some(OverrideValue::Hdr {
                display_key: key.clone(),
                enabled: state.hdr_enabled?,
            }),
            _ => None,
        }
    }
    let fields: Vec<_> = active.fields.keys().copied().collect();
    let mut unresolved = false;
    for field in fields {
        let entry = active.fields[&field].clone();
        if entry.status == ApplyStatus::NotApplied {
            record_restore_result(fs, path, active, field, None)?;
            continue;
        }
        if matches!(field, OverrideField::Controller | OverrideField::PerfLevel) {
            if restore_transient(field).is_err() {
                unresolved = true;
                continue;
            }
            // The old process no longer exists; after reapplying global settings
            // the former transient override no longer applies.
            let mut restored = active.clone();
            restored
                .fields
                .get_mut(&field)
                .expect("existing field")
                .status = ApplyStatus::NotApplied;
            record_restore_result(fs, path, &mut restored, field, None)?;
            *active = restored;
            continue;
        }
        let caps = match system.display_capabilities() {
            Ok(caps) => caps,
            Err(_) => {
                unresolved = true;
                continue;
            }
        };
        let actual = observe(&caps, &entry.original);
        if actual.as_ref() == Some(&entry.original) {
            record_restore_result(fs, path, active, field, actual.as_ref())?;
            continue;
        }
        if actual.as_ref() != Some(&entry.intended) {
            unresolved = true;
            continue;
        }
        let (display_key, mode, hdr) = match &entry.original {
            OverrideValue::DisplayMode { display_key, mode } => (display_key, Some(mode), None),
            OverrideValue::Hdr {
                display_key,
                enabled,
            } => (display_key, None, Some(*enabled)),
            _ => {
                unresolved = true;
                continue;
            }
        };
        let Some(display) = caps.displays.iter().find(|d| &d.display_key == display_key) else {
            unresolved = true;
            continue;
        };
        let mode_id = if let Some(mode) = mode {
            let Some(found) = display.modes.iter().find(|m| {
                (
                    m.width,
                    m.height,
                    m.refresh_numerator,
                    m.refresh_denominator,
                ) == (
                    mode.width,
                    mode.height,
                    mode.refresh_numerator,
                    mode.refresh_denominator,
                )
            }) else {
                unresolved = true;
                continue;
            };
            Some(found.id.clone())
        } else {
            None
        };
        if system
            .apply_display(DisplayRequest {
                display_id: display.id.clone(),
                mode_id,
                hdr,
            })
            .is_err()
        {
            unresolved = true;
            continue;
        }
        let after = match system.display_capabilities() {
            Ok(caps) => caps,
            Err(_) => {
                unresolved = true;
                continue;
            }
        };
        let verified = observe(&after, &entry.original);
        if verified.as_ref() != Some(&entry.original) {
            unresolved = true;
            continue;
        }
        record_restore_result(fs, path, active, field, verified.as_ref())?;
    }
    if unresolved {
        return Err(override_recovery_pending());
    }
    Ok(())
}

/// Values obtained from the platform and media/trophy services, which are not
/// derivable from the persisted catalog itself.
pub struct GameProjection {
    pub can_start: bool,
    pub can_install: bool,
    pub platinum: bool,
    pub trophy_progress: Option<crate::dto::TrophyProgress>,
    pub media: crate::dto::GameMedia,
}
pub struct ProjectionInputs {
    pub games: std::collections::BTreeMap<shell_core::ids::GameId, GameProjection>,
    pub controllers: Vec<crate::dto::ControllerDevice>,
    pub downloads: Vec<crate::dto::DownloadView>,
    pub online: bool,
}
pub fn project_documents(
    documents: &StartupDocuments,
    inputs: ProjectionInputs,
) -> Result<AppSnapshot, IpcError> {
    use crate::dto::{CollectionView, GameView, PresentationMode, SessionView, SettingsView};
    use shell_core::settings::settings_view;
    fn bad() -> IpcError {
        CoreError::new(ErrorCode::Corrupt, "Invalid game projection", false).into()
    }
    fn valid_media_str(url: &str) -> bool {
        url.strip_prefix("ms-media://localhost/").is_some_and(|id| {
            id.len() == 32
                && id
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        })
    }
    fn valid_media(url: &Option<String>) -> bool {
        url.as_deref().is_none_or(valid_media_str)
    }
    let mut games = Vec::with_capacity(documents.catalog.facts.len());
    for (id, fact) in &documents.catalog.facts {
        let projection = inputs.games.get(id).ok_or_else(bad)?;
        if [
            &projection.media.cover,
            &projection.media.hero,
            &projection.media.logo,
            &projection.media.trailer,
            &projection.media.theme,
        ]
        .iter()
        .any(|url| !valid_media(url))
            || projection
                .media
                .wallpapers
                .iter()
                .any(|url| !valid_media_str(url))
            || projection
                .media
                .tracks
                .iter()
                .any(|track| !valid_media_str(&track.url))
        {
            return Err(bad());
        }
        let override_ = documents.catalog.overrides.get(id);
        let last_played_at = override_
            .and_then(|o| o.last_played_at)
            .map(|ms| {
                chrono::DateTime::from_timestamp_millis(ms)
                    .map(|v| v.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                    .ok_or_else(bad)
            })
            .transpose()?;
        games.push(GameView {
            id: id.0.clone(),
            source: fact.platform,
            title: override_
                .and_then(|o| o.title.clone())
                .unwrap_or_else(|| fact.title.clone()),
            genres: fact.tags.clone(),
            description: fact.description.clone(),
            developers: fact.developers.clone(),
            publishers: fact.publishers.clone(),
            release_date: fact.release_date.clone(),
            metacritic: fact.metacritic,
            zh_supported: fact.zh_supported,
            zh_audio: fact.zh_audio,
            controller_support: fact.controller_support.clone(),
            modes: fact.modes.clone(),
            required_age: fact.required_age,
            dlc_count: fact.dlc_count,
            installed: fact.installed,
            can_start: projection.can_start,
            can_install: projection.can_install,
            favorite: override_.is_some_and(|o| o.favorite),
            playtime_seconds: override_.map_or(0, |o| o.total_seconds),
            last_played_at,
            size_bytes: fact.install_bytes,
            platinum: projection.platinum,
            trophy_progress: projection.trophy_progress.clone(),
            media: projection.media.clone(),
        });
    }
    let collections = documents
        .catalog
        .collections
        .values()
        .map(|v| CollectionView {
            id: v.id.0.clone(),
            name: v.name.clone(),
            game_ids: v.members.iter().map(|id| id.0.clone()).collect(),
        })
        .collect();
    let hidden_ids = shell_core::catalog::hidden_ids(&documents.catalog)
        .into_iter()
        .map(|id| id.0)
        .collect();
    let settings = settings_view(&documents.settings);
    let boot_media_kind = settings.boot_media.media_kind().map(str::to_owned);
    let boot_media_missing = settings.boot_media.mode != "builtin";
    let snapshot = AppSnapshot {
        rev: 0,
        presentation_mode: PresentationMode::Lobby,
        session: SessionView::default(),
        games,
        collections,
        hidden_ids,
        settings: SettingsView {
            preferences: settings.preferences,
            setup_complete: settings.setup_complete,
            scan_steam: settings.platform_sources.steam,
            scan_epic: settings.platform_sources.epic,
            scan_xbox: settings.platform_sources.xbox,
            enable_sdl_gamepad: settings.enable_sdl_gamepad,
            auto_sync_owned_steam: settings.auto_sync_owned_steam,
            auto_start_steam: settings.auto_start_steam,
            steam_id64: settings.steam_id64,
            has_steam_api_key: settings.steam_key_configured,
            steam_api_key_mask: settings.steam_key_suffix,
            boot_mode: settings.boot_media.mode,
            boot_media_url: None,
            boot_media_kind,
            boot_media_name: settings.boot_media.name,
            boot_media_missing,
        },
        controllers: inputs.controllers,
        downloads: inputs.downloads,
        unread_notice_count: documents
            .notifications
            .notices
            .iter()
            .filter(|notice| notice.read_at.is_none())
            .count() as u64,
        online: inputs.online,
    };
    validate(&snapshot)?;
    Ok(snapshot)
}

/// Read only cached trophy facts for the configured account; no network requests.
pub fn initial_game_projections(
    fs: &dyn shell_core::ports::StorageFs,
    root: &std::path::Path,
    docs: &StartupDocuments,
) -> Result<std::collections::BTreeMap<shell_core::ids::GameId, GameProjection>, IpcError> {
    use shell_core::{
        ports::Platform,
        storage_io::{load_document, LoadedDocument},
        trophies::TrophyCache,
    };
    let cloud_summaries: std::collections::BTreeMap<String, (u64, u64)> = docs
        .settings
        .credentials
        .steam_id64
        .as_deref()
        .filter(|id| id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|account| {
            fs.read_limited(
                &root
                    .join("accounts")
                    .join(format!("steam_{account}_games.json")),
                8 * 1024 * 1024,
            )
            .ok()
        })
        .and_then(|bytes| {
            serde_json::from_slice::<Vec<shell_core::accounts::SteamWebOwnedGame>>(&bytes).ok()
        })
        .map(|list| {
            list.into_iter()
                .filter_map(|g| Some((g.app_id, (g.trophy_unlocked?, g.trophy_total?))))
                .filter(|(_, (_, total))| *total > 0)
                .collect()
        })
        .unwrap_or_default();
    let mut result = std::collections::BTreeMap::new();
    for (id, fact) in &docs.catalog.facts {
        let mut platinum = false;
        let mut trophy_progress = None;
        if let (Some(account), Platform::Steam, Some(app)) = (
            docs.settings.credentials.steam_id64.as_deref(),
            fact.platform,
            id.0.strip_prefix("steam:"),
        ) {
            if account.len() != 17
                || !account.bytes().all(|b| b.is_ascii_digit())
                || app.is_empty()
                || !app.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "Invalid trophy cache identity",
                    false,
                )
                .into());
            }
            let path = root
                .join("trophies")
                .join(account)
                .join(format!("{app}.json"));
            if let LoadedDocument::Loaded { value: cache, .. } =
                load_document::<TrophyCache>(fs, &path, 1)?
            {
                if cache.steam_id64 != account || cache.app_id != app {
                    return Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "Trophy cache identity mismatch",
                        false,
                    )
                    .into());
                }
                platinum = cache.platinum_awarded;
                trophy_progress = Some(crate::dto::TrophyProgress {
                    unlocked: cache.items.iter().filter(|t| t.unlocked).count() as u64,
                    total: cache.items.len() as u64,
                });
            } else if let Some(&(unlocked, total)) = cloud_summaries.get(app) {
                platinum = total > 0 && unlocked >= total;
                trophy_progress = Some(crate::dto::TrophyProgress {
                    unlocked: unlocked.min(total),
                    total,
                });
            }
        }
        result.insert(
            id.clone(),
            GameProjection {
                can_start: fact.installed,
                can_install: matches!(fact.platform, Platform::Steam | Platform::Epic)
                    && !fact.installed,
                platinum,
                trophy_progress,
                media: crate::dto::GameMedia::default(),
            },
        );
    }
    Ok(result)
}

/// Add local achievement summaries only when no persisted trophy set exists.
pub fn add_local_trophy_projections(
    fs: &dyn shell_core::ports::StorageFs,
    steam_root: &std::path::Path,
    docs: &StartupDocuments,
    games: &mut std::collections::BTreeMap<shell_core::ids::GameId, GameProjection>,
) {
    let Some(account) = docs.settings.credentials.steam_id64.as_deref() else {
        return;
    };
    let dir = steam_root.join("appcache").join("stats");
    let mut schemas = std::collections::BTreeSet::new();
    let mut entries = 0usize;
    let mut cursor = None;
    let mut cursors = std::collections::BTreeSet::new();
    loop {
        let Ok(page) = fs.list_dir(&dir, cursor.as_deref(), 256) else {
            return;
        };
        entries += page.entries.len();
        if entries > 100_000 {
            return;
        }
        for entry in page.entries {
            if let Some(name) = entry.path.file_name().and_then(|s| s.to_str()) {
                if let Some(id) = name
                    .strip_prefix("UserGameStatsSchema_")
                    .and_then(|s| s.strip_suffix(".bin"))
                {
                    schemas.insert(id.to_owned());
                }
            }
        }
        let Some(next) = page.next_cursor else {
            break;
        };
        if !cursors.insert(next.clone()) {
            return;
        }
        cursor = Some(next);
    }
    for (id, fact) in &docs.catalog.facts {
        if fact.platform != shell_core::ports::Platform::Steam || !schemas.contains(&fact.source_id)
        {
            continue;
        }
        let Some(projection) = games.get_mut(id).filter(|g| g.trophy_progress.is_none()) else {
            continue;
        };
        if let Ok(items) = shell_core::trophies::steam_binary::read_local(
            fs,
            steam_root,
            account,
            &fact.source_id,
            None,
        ) {
            if !items.is_empty() {
                projection.platinum = items.iter().all(|item| item.unlocked);
                projection.trophy_progress = Some(crate::dto::TrophyProgress {
                    unlocked: items.iter().filter(|item| item.unlocked).count() as u64,
                    total: items.len() as u64,
                });
            }
        }
    }
}
