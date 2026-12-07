use super::denied;
use crate::{
    coordinator::AppCoordinator,
    dto::{
        CloseResult, Commit, FocusResult, FocusStatus, LaunchChoice, LaunchResult,
        NavigationTarget, Read, SessionLifecycle, SessionView,
    },
    error::IpcError,
};
use shell_core::{
    catalog::LaunchMetadata,
    error::{CoreError, ErrorCode},
    ids::{GameId, SessionId},
    ports::{
        FocusResult as NativeFocus, InstallPlan, LaunchSpec, PlatformOverlay, SessionEvent,
        Subscription, TrackingSpec,
    },
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, State, WebviewWindow};
fn installation_plan(launch: &LaunchMetadata) -> Result<InstallPlan, IpcError> {
    match launch {
        LaunchMetadata::Steam { app_id } => Ok(InstallPlan::Steam {
            app_id: app_id.clone(),
        }),
        LaunchMetadata::Epic {
            namespace,
            catalog_item_id,
            app_name,
        } => Ok(InstallPlan::Epic {
            namespace: namespace.clone(),
            catalog_item_id: catalog_item_id.clone(),
            app_name: app_name.clone(),
        }),
        _ => Err(CoreError::new(
            ErrorCode::Unsupported,
            "Game installation is unavailable",
            false,
        )
        .into()),
    }
}

struct CloseGuard {
    caller: String,
    session_id: String,
    not_before: Instant,
    expires: Instant,
    not_before_utc: String,
    expires_utc: String,
}
#[derive(Default)]
pub struct CloseGuards(Mutex<Option<CloseGuard>>);
#[derive(Default)]
pub struct SessionRuntime {
    pub(crate) launch: Mutex<()>,
    pub(crate) generation: Mutex<u64>,
    subscription: Mutex<Option<(SessionId, Box<dyn Subscription>)>>,
    pub(crate) pending_settlement: Mutex<Option<shell_core::ports::SessionCompletion>>,
    sleep_gaps: Mutex<SleepGaps>,
}
#[derive(Default)]
struct SleepGaps {
    next_id: u64,
    gaps: Vec<SleepGap>,
}
struct SleepGap {
    id: u64,
    session_id: SessionId,
    start: i64,
    end: Option<i64>,
}
impl SessionRuntime {
    pub(crate) fn begin_sleep(&self, session_id: Option<SessionId>, now: i64) -> Option<u64> {
        let session_id = session_id?;
        let mut sleep = self.sleep_gaps.lock().expect("sleep gaps poisoned");
        sleep.next_id = sleep.next_id.wrapping_add(1);
        let id = sleep.next_id;
        sleep.gaps.push(SleepGap {
            id,
            session_id,
            start: now,
            end: None,
        });
        Some(id)
    }
    pub(crate) fn wake(&self, id: Option<u64>, now: i64) {
        let mut sleep = self.sleep_gaps.lock().expect("sleep gaps poisoned");
        for gap in &mut sleep.gaps {
            if Some(gap.id) == id && gap.end.is_none() {
                gap.end = Some(now.max(gap.start));
            }
        }
    }
    pub(crate) fn cancel_sleep(&self, id: Option<u64>) {
        if let Some(id) = id {
            self.sleep_gaps
                .lock()
                .expect("sleep gaps poisoned")
                .gaps
                .retain(|gap| gap.id != id);
        }
    }
    pub(crate) fn exclude_sleep(
        &self,
        completion: &shell_core::ports::SessionCompletion,
    ) -> shell_core::ports::SessionCompletion {
        let sleep = self.sleep_gaps.lock().expect("sleep gaps poisoned");
        let mut intervals = completion.intervals.clone();
        for gap in sleep
            .gaps
            .iter()
            .filter(|gap| gap.session_id == completion.session_id)
        {
            let Some(end) = gap.end else { continue };
            if end <= gap.start {
                continue;
            }
            let mut remaining = Vec::new();
            for interval in intervals {
                if gap.start >= interval.end || end <= interval.start {
                    remaining.push(interval);
                } else {
                    if interval.start < gap.start {
                        remaining.push(shell_core::ports::RunningInterval {
                            start: interval.start,
                            end: gap.start,
                        });
                    }
                    if end < interval.end {
                        remaining.push(shell_core::ports::RunningInterval {
                            start: end,
                            end: interval.end,
                        });
                    }
                }
            }
            intervals = remaining;
        }
        shell_core::ports::SessionCompletion {
            session_id: completion.session_id.clone(),
            intervals,
        }
    }
    pub(crate) fn clear_sleep(&self, session_id: &SessionId) {
        self.sleep_gaps
            .lock()
            .expect("sleep gaps poisoned")
            .gaps
            .retain(|gap| &gap.session_id != session_id);
    }
    /// Called under the launch lease, from the event consumer or maintenance exit.
    /// Drop outside the slot lock: the platform subscription joins its tracker.
    pub(crate) fn release_completed(&self, session_id: &SessionId) {
        let subscription = {
            let mut slot = self
                .subscription
                .lock()
                .expect("subscription lock poisoned");
            if slot.as_ref().is_some_and(|(id, _)| id == session_id) {
                slot.take()
            } else {
                None
            }
        };
        drop(subscription);
    }
}
pub(crate) fn settle_or_retain<T>(
    runtime: &SessionRuntime,
    completion: &shell_core::ports::SessionCompletion,
    settle: impl FnOnce() -> Result<T, IpcError>,
) -> Result<T, IpcError> {
    *runtime
        .pending_settlement
        .lock()
        .expect("settlement lock poisoned") = Some(completion.clone());
    let result = settle();
    if result.is_ok() {
        runtime.clear_sleep(&completion.session_id);
        let mut pending = runtime
            .pending_settlement
            .lock()
            .expect("settlement lock poisoned");
        if pending
            .as_ref()
            .is_some_and(|p| p.session_id == completion.session_id)
        {
            *pending = None;
        }
    }
    result
}
fn stale() -> IpcError {
    CoreError::new(ErrorCode::StaleSession, "Stale session", false).into()
}
fn invalid() -> IpcError {
    CoreError::new(
        ErrorCode::InvalidArgument,
        "Confirmation is not valid",
        false,
    )
    .into()
}
fn caller(label: &str) -> Result<(), IpcError> {
    if label == "main" || label == "overlay" {
        Ok(())
    } else {
        Err(denied())
    }
}
fn confirm_force(
    guard: &mut Option<CloseGuard>,
    caller: &str,
    session_id: &str,
    now: Instant,
    utc: chrono::DateTime<chrono::Utc>,
) -> Result<Option<CloseResult>, IpcError> {
    match guard.as_ref() {
        None => {
            let value = CloseGuard {
                caller: caller.into(),
                session_id: session_id.into(),
                not_before: now + Duration::from_secs(2),
                expires: now + Duration::from_secs(30),
                not_before_utc: (utc + chrono::Duration::seconds(2)).to_rfc3339(),
                expires_utc: (utc + chrono::Duration::seconds(30)).to_rfc3339(),
            };
            let result = CloseResult::ForceWait {
                not_before: value.not_before_utc.clone(),
                expires_at: value.expires_utc.clone(),
            };
            *guard = Some(value);
            Ok(Some(result))
        }
        Some(value) if value.caller != caller || value.session_id != session_id => {
            *guard = None;
            Err(stale())
        }
        Some(value) if now >= value.expires => {
            *guard = None;
            Err(invalid())
        }
        Some(value) if now < value.not_before => Err(invalid()),
        Some(_) => {
            *guard = None;
            Ok(None)
        }
    }
}
fn current(
    coordinator: &AppCoordinator,
    label: &str,
    id: Option<&str>,
) -> Result<(u64, String), IpcError> {
    caller(label)?;
    coordinator.read(|state| {
        let current = state
            .snapshot
            .session
            .session_id
            .clone()
            .ok_or_else(stale)?;
        if id.is_some_and(|id| id != current) {
            return Err(stale());
        }
        Ok((state.snapshot.rev, current))
    })
}

fn global_perf(value: &str) -> Result<shell_core::catalog::game_config::GamePerfLevel, IpcError> {
    use shell_core::catalog::game_config::GamePerfLevel;
    match value {
        "off" => Ok(GamePerfLevel::Off),
        "fps" => Ok(GamePerfLevel::Fps),
        "standard" => Ok(GamePerfLevel::Standard),
        "detail" => Ok(GamePerfLevel::Detail),
        _ => Err(invalid()),
    }
}
fn native_perf(
    value: shell_core::catalog::game_config::GamePerfLevel,
) -> Result<shell_core::ports::PerfLevel, IpcError> {
    use shell_core::catalog::game_config::GamePerfLevel;
    use shell_core::ports::PerfLevel;
    match value {
        GamePerfLevel::Off => Ok(PerfLevel::Off),
        GamePerfLevel::Fps => Ok(PerfLevel::Fps),
        GamePerfLevel::Standard => Ok(PerfLevel::Standard),
        GamePerfLevel::Detail => Ok(PerfLevel::Detail),
        GamePerfLevel::Global => Err(invalid()),
    }
}
fn sync_pending(
    app: &tauri::AppHandle,
    active: shell_core::catalog::game_config::ActiveOverrides,
) -> Result<(), IpcError> {
    app.state::<AppCoordinator>().commit(
        |state| {
            let pending = (!active.fields.is_empty()).then_some(active);
            let changed = state.documents.pending_overrides != pending;
            state.documents.pending_overrides = pending;
            Ok(changed)
        },
        |_| Ok(()),
        vec![],
    )?;
    Ok(())
}

/// Called under the launch lease on a worker; every successful field restore is durable.
pub(crate) fn recover_game_overrides(app: &tauri::AppHandle) -> Result<(), IpcError> {
    use shell_core::{catalog::game_config::OverrideField, ports::ControllerProfile};
    let coordinator = app.state::<AppCoordinator>();
    let (pending, preferences) = coordinator.read(|state| {
        (
            state.documents.pending_overrides.clone(),
            state.documents.settings.preferences.clone(),
        )
    });
    let Some(mut active) = pending else {
        return Ok(());
    };
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<super::CommandPaths>();
    let result = crate::coordinator::recover_overrides(
        platform.ports.storage.as_ref(),
        &paths.data_root.join("active_overrides.json"),
        platform.ports.system.as_ref(),
        &mut active,
        |field| {
            match field {
                OverrideField::Controller => {
                    platform
                        .ports
                        .gamepad
                        .apply_shell_profile(ControllerProfile {
                            swap_confirm_back: false,
                            deadzone: 0.25,
                            rumble_strength: if preferences.vibration { 1.0 } else { 0.0 },
                        })?
                }
                OverrideField::PerfLevel => app
                    .state::<super::system::PerfRuntime>()
                    .set_transient_level(
                        app,
                        platform.ports.perf.as_ref(),
                        native_perf(global_perf(&preferences.perf_overlay)?)?,
                    )?,
                _ => unreachable!(),
            }
            Ok(())
        },
    );
    sync_pending(app, active)?;
    result
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    status: RecoveryStatus,
    pending_fields: Vec<RecoveryField>,
    next_step: Option<String>,
}
#[derive(serde::Serialize)]
pub struct RecoveryField {
    field: shell_core::catalog::game_config::OverrideField,
    original: shell_core::catalog::game_config::OverrideValue,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum RecoveryStatus {
    Clear,
    ActiveGame,
    Pending,
}
fn recovery_view(coordinator: &AppCoordinator, runtime: &SessionRuntime) -> Read<RecoveryView> {
    let active_game = runtime
        .subscription
        .lock()
        .expect("subscription lock poisoned")
        .is_some();
    coordinator.read(|state| {
        let pending_fields: Vec<_> = state
            .documents
            .pending_overrides
            .as_ref()
            .map(|a| {
                a.fields
                    .iter()
                    .map(|(field, entry)| RecoveryField {
                        field: *field,
                        original: entry.original.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Read {
            rev: state.snapshot.rev,
            data: RecoveryView {
                status: if pending_fields.is_empty() {
                    RecoveryStatus::Clear
                } else if active_game {
                    RecoveryStatus::ActiveGame
                } else {
                    RecoveryStatus::Pending
                },
                next_step: (!pending_fields.is_empty() && !active_game)
                    .then(|| crate::coordinator::override_recovery_pending().message),
                pending_fields,
            },
        }
    })
}
#[tauri::command]
pub fn system_recovery_get(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    runtime: State<'_, SessionRuntime>,
) -> Result<Read<RecoveryView>, IpcError> {
    super::main_only(window.label())?;
    Ok(recovery_view(&coordinator, &runtime))
}
#[tauri::command]
pub async fn system_recovery_retry(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Read<RecoveryView>, IpcError> {
    super::main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = app.state::<SessionRuntime>();
        let _launch = runtime.launch.lock().expect("launch lock poisoned");
        let coordinator = app.state::<AppCoordinator>();
        // Recovery must never undo settings belonging to a currently tracked game.
        if runtime
            .subscription
            .lock()
            .expect("subscription lock poisoned")
            .is_some()
        {
            return Err(
                CoreError::new(ErrorCode::FileBusy, "Active game owns overrides", true).into(),
            );
        }
        match recover_game_overrides(&app) {
            Ok(()) => (),
            Err(e) if e == crate::coordinator::override_recovery_pending() => (),
            Err(e) => return Err(e),
        }
        Ok(recovery_view(&coordinator, &runtime))
    })
    .await
    .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "Recovery task failed", true)))?
}

// Caller owns the launch lease. Reuse the exact completion instead of focusing a dead process.
fn retry_settlement(app: &tauri::AppHandle) -> Result<(), IpcError> {
    let runtime = app.state::<SessionRuntime>();
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<super::CommandPaths>();
    settle_retained(&runtime, &coordinator, |catalog| {
        shell_core::storage_io::save_document(
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            catalog,
        )?;
        Ok(())
    })
}
fn settle_retained(
    runtime: &SessionRuntime,
    coordinator: &AppCoordinator,
    persist: impl FnOnce(&shell_core::catalog::Catalog) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    let pending = runtime
        .pending_settlement
        .lock()
        .expect("settlement lock poisoned")
        .clone();
    let Some(completion) = pending else {
        return Ok(());
    };
    settle_or_retain(runtime, &completion, || {
        coordinator.commit(
            |state| {
                if state.snapshot.session.session_id.as_deref() != Some(&completion.session_id.0) {
                    return Err(CoreError::new(
                        ErrorCode::StaleSession,
                        "Settlement session changed",
                        false,
                    )
                    .into());
                }
                let game = state.snapshot.session.game_id.clone().ok_or_else(invalid)?;
                shell_core::catalog::playtime::settle_session(
                    &mut state.documents.catalog,
                    &GameId(game),
                    &completion.session_id,
                    &completion.intervals,
                    &shell_win::WinLocalCalendar,
                )?;
                state.snapshot.session = SessionView::default();
                Ok(true)
            },
            |state| persist(&state.documents.catalog),
            vec![],
        )
    })?;
    Ok(())
}

fn apply_prepared_overrides(
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    active: &mut shell_core::catalog::game_config::ActiveOverrides,
    mut apply: impl FnMut(
        shell_core::catalog::game_config::OverrideField,
        &shell_core::catalog::game_config::OverrideValue,
    ) -> Result<(), IpcError>,
    mut publish: impl FnMut(shell_core::catalog::game_config::ActiveOverrides) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    let fields: Vec<_> = active.fields.keys().copied().collect();
    for field in fields {
        apply(field, &active.fields[&field].intended)?;
        shell_core::catalog::game_config::record_apply_result(fs, path, active, field, true)?;
        publish(active.clone())?;
    }
    Ok(())
}

fn apply_game_overrides(
    app: &tauri::AppHandle,
    config: &shell_core::catalog::game_config::GameConfig,
    game_id: &GameId,
    session_id: &SessionId,
) -> Result<(), IpcError> {
    use shell_core::catalog::game_config::{
        self, ControllerConfig, GamePerfLevel, OverrideField, OverrideValue, SemanticMode,
    };
    use shell_core::ports::{ControllerProfile, DisplayRequest};
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<super::CommandPaths>();
    let preferences = app
        .state::<AppCoordinator>()
        .read(|s| s.documents.settings.preferences.clone());
    let mut values = std::collections::BTreeMap::new();
    let mut request = None;
    if let Some(display) = config
        .display
        .as_ref()
        .filter(|display| display.mode.is_some() || display.hdr.is_some())
    {
        let caps = platform.ports.system.display_capabilities()?;
        let (resolved, diagnostics) = game_config::resolve_display(display, &caps);
        if !diagnostics.is_empty() || resolved.is_none() {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "Configured display unavailable",
                true,
            )
            .into());
        }
        let resolved = resolved.unwrap();
        let monitor = caps
            .displays
            .iter()
            .find(|d| d.id == resolved.display_id)
            .ok_or_else(invalid)?;
        let current = caps
            .current
            .iter()
            .find(|v| v.display_id == monitor.id)
            .ok_or_else(invalid)?;
        if let Some(mode) = &display.mode {
            let actual = monitor
                .modes
                .iter()
                .find(|v| v.id == current.mode_id)
                .ok_or_else(invalid)?;
            let original = SemanticMode {
                width: actual.width,
                height: actual.height,
                refresh_numerator: actual.refresh_numerator,
                refresh_denominator: actual.refresh_denominator,
            };
            values.insert(
                OverrideField::DisplayMode,
                (
                    OverrideValue::DisplayMode {
                        display_key: display.display_key.clone(),
                        mode: original,
                    },
                    OverrideValue::DisplayMode {
                        display_key: display.display_key.clone(),
                        mode: mode.clone(),
                    },
                ),
            );
        }
        if let Some(hdr) = display.hdr {
            let old = current.hdr_enabled.ok_or_else(invalid)?;
            values.insert(
                OverrideField::Hdr,
                (
                    OverrideValue::Hdr {
                        display_key: display.display_key.clone(),
                        enabled: old,
                    },
                    OverrideValue::Hdr {
                        display_key: display.display_key.clone(),
                        enabled: hdr,
                    },
                ),
            );
        }
        request = Some(resolved);
    }
    if let Some(controller) = &config.controller {
        values.insert(
            OverrideField::Controller,
            (
                OverrideValue::Controller(ControllerConfig {
                    swap_confirm_back: false,
                    deadzone: 0.25,
                    rumble_strength: if preferences.vibration { 1.0 } else { 0.0 },
                }),
                OverrideValue::Controller(controller.clone()),
            ),
        );
    }
    if config.perf_level != GamePerfLevel::Global {
        values.insert(
            OverrideField::PerfLevel,
            (
                OverrideValue::PerfLevel(global_perf(&preferences.perf_overlay)?),
                OverrideValue::PerfLevel(config.perf_level),
            ),
        );
    }
    values.retain(|_, (old, new)| old != new);
    if values.is_empty() {
        return Ok(());
    }
    let path = paths.data_root.join("active_overrides.json");
    let mut active = game_config::prepare_overrides(
        platform.ports.storage.as_ref(),
        &path,
        super::power::token()?,
        session_id.clone(),
        game_id.clone(),
        values,
    )?;
    sync_pending(app, active.clone())?;
    let apply_result = apply_prepared_overrides(
        platform.ports.storage.as_ref(),
        &path,
        &mut active,
        |field, intended| {
            match (&field, intended) {
                (OverrideField::DisplayMode, _) => {
                    let req = request.as_ref().ok_or_else(invalid)?;
                    let applied = platform.ports.system.apply_display(DisplayRequest {
                        display_id: req.display_id.clone(),
                        mode_id: req.mode_id.clone(),
                        hdr: None,
                    })?;
                    if Some(&applied.current.mode_id) != req.mode_id.as_ref() {
                        return Err(CoreError::new(
                            ErrorCode::Io,
                            "Display mode did not apply",
                            true,
                        )
                        .into());
                    }
                }
                (OverrideField::Hdr, _) => {
                    let req = request.as_ref().ok_or_else(invalid)?;
                    let applied = platform.ports.system.apply_display(DisplayRequest {
                        display_id: req.display_id.clone(),
                        mode_id: None,
                        hdr: req.hdr,
                    })?;
                    if applied.current.hdr_enabled != req.hdr {
                        return Err(CoreError::new(ErrorCode::Io, "HDR did not apply", true).into());
                    }
                }
                (OverrideField::Controller, OverrideValue::Controller(c)) => platform
                    .ports
                    .gamepad
                    .apply_shell_profile(ControllerProfile {
                        swap_confirm_back: c.swap_confirm_back,
                        deadzone: c.deadzone,
                        rumble_strength: c.rumble_strength,
                    })?,
                (OverrideField::PerfLevel, OverrideValue::PerfLevel(level)) => app
                    .state::<super::system::PerfRuntime>()
                    .set_transient_level(app, platform.ports.perf.as_ref(), native_perf(*level)?)?,
                _ => return Err(invalid()),
            }
            Ok(())
        },
        |state| sync_pending(app, state),
    );
    if let Err(error) = apply_result {
        return match recover_game_overrides(app) {
            Ok(()) => Err(error),
            Err(recovery) => Err(recovery),
        };
    }
    Ok(())
}

#[tauri::command]
pub async fn session_launch_game(
    app: tauri::AppHandle,
    window: WebviewWindow,
    game_id: String,
) -> Result<Read<LaunchResult>, IpcError> {
    super::main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || launch_game_inner(app, game_id))
        .await
        .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "Launch task failed", true)))?
}

fn requests_overrides(config: &shell_core::catalog::game_config::GameConfig) -> bool {
    use shell_core::catalog::game_config::GamePerfLevel;
    config.auto_apply
        && (config
            .display
            .as_ref()
            .is_some_and(|display| display.mode.is_some() || display.hdr.is_some())
            || config.controller.is_some()
            || config.perf_level != GamePerfLevel::Global)
}

fn launch_game_inner(
    app: tauri::AppHandle,
    game_id: String,
) -> Result<Read<LaunchResult>, IpcError> {
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let runtime = app.state::<SessionRuntime>();
    let _launch = runtime.launch.lock().expect("launch lock poisoned");
    retry_settlement(&app)?;
    let (rev, session, fact, config) = coordinator.read(|state| {
        let id = GameId(game_id.clone());
        (
            state.snapshot.rev,
            state.snapshot.session.clone(),
            state.documents.catalog.facts.get(&id).cloned(),
            state
                .documents
                .catalog
                .overrides
                .get(&id)
                .map(|v| v.config.clone())
                .unwrap_or_default(),
        )
    });
    if let (Some(id), Some(existing)) = (session.session_id, session.game_id) {
        if session.lifecycle != SessionLifecycle::Idle {
            return Ok(Read {
                rev,
                data: if existing == game_id {
                    LaunchResult::AlreadyRunning { session_id: id }
                } else {
                    LaunchResult::RunningConflict {
                        session_id: id,
                        game_id: existing,
                        choices: vec![
                            LaunchChoice::FocusCurrent,
                            LaunchChoice::CloseThenLaunch,
                            LaunchChoice::Cancel,
                        ],
                    }
                },
            });
        }
    }
    if runtime
        .subscription
        .lock()
        .expect("subscription lock poisoned")
        .is_some()
    {
        return Err(CoreError::new(
            ErrorCode::FileBusy,
            "Previous session cleanup is incomplete",
            true,
        )
        .into());
    }
    let fact = fact.ok_or_else(|| CoreError::new(ErrorCode::NotFound, "Game not found", false))?;
    if !fact.installed {
        platform
            .ports
            .launcher
            .open_installation(installation_plan(&fact.launch)?)?;
        return Ok(Read {
            rev,
            data: LaunchResult::InstallationOpened,
        });
    }
    let (spec, expected) = match fact.launch {
        LaunchMetadata::Steam { app_id } => (LaunchSpec::Steam { app_id }, None),
        LaunchMetadata::Epic {
            namespace,
            catalog_item_id,
            app_name,
        } => (
            LaunchSpec::Epic {
                namespace,
                catalog_item_id,
                app_name,
            },
            None,
        ),
        LaunchMetadata::Xbox { aumid } => (LaunchSpec::Xbox { aumid }, None),
        LaunchMetadata::Local {
            executable,
            mut arguments,
            working_directory,
        } => {
            arguments.extend(config.launch_arguments.iter().cloned());
            let path = std::path::PathBuf::from(executable);
            (
                LaunchSpec::Local {
                    executable: path.clone(),
                    arguments,
                    working_directory: working_directory.map(Into::into),
                },
                Some(path),
            )
        }
    };
    let session_id = super::power::token()?;
    match recover_game_overrides(&app) {
        Ok(()) => (),
        Err(e)
            if e == crate::coordinator::override_recovery_pending()
                && !requests_overrides(&config) => {}
        Err(e) => return Err(e),
    }
    if config.auto_apply {
        apply_game_overrides(
            &app,
            &config,
            &GameId(game_id.clone()),
            &SessionId(session_id.clone()),
        )?;
    }
    let now = chrono::Utc::now();
    let started_at = now.to_rfc3339();
    let id = session_id.clone();
    let game = game_id.clone();
    let commit = coordinator.commit(
        |state| {
            state.snapshot.session = SessionView {
                lifecycle: SessionLifecycle::Launching,
                session_id: Some(id),
                game_id: Some(game),
                started_at: Some(started_at),
                ..SessionView::default()
            };
            Ok(true)
        },
        |_| Ok(()),
        vec![],
    );
    let commit = match commit {
        Ok(commit) => commit,
        Err(error) => return Err(recover_game_overrides(&app).err().unwrap_or(error)),
    };
    let _ = app.emit("session:changed", &commit);
    let launch_failed = |error: IpcError, clear_session: bool| {
        let failure = recover_game_overrides(&app).err().unwrap_or(error);
        let _ = coordinator.commit(
            |state| {
                if state.snapshot.session.session_id.as_deref() != Some(&session_id) {
                    return Ok(false);
                }
                state.snapshot.session.lifecycle = SessionLifecycle::Failed;
                if clear_session {
                    state.snapshot.session.session_id = None;
                }
                state.snapshot.session.error = Some(failure.clone());
                Ok(true)
            },
            |_| Ok(()),
            vec![],
        );
        failure
    };
    let receipt = match platform.ports.launcher.launch(spec) {
        Ok(receipt) => receipt,
        Err(error) => return Err(launch_failed(error.into(), true)),
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let tracking = TrackingSpec {
        session_id: SessionId(session_id.clone()),
        game_id: GameId(game_id.clone()),
        launch_started_at: now.timestamp_millis(),
        expected_executable: expected,
        install_root: fact.install_root.map(Into::into),
        platform: fact.platform,
    };
    let subscription = match platform.ports.sessions.begin(tracking, receipt, tx) {
        Ok(value) => value,
        Err(error) => return Err(launch_failed(error.into(), false)),
    };
    *runtime
        .subscription
        .lock()
        .expect("subscription lock poisoned") = Some((SessionId(session_id.clone()), subscription));
    let generation = *runtime
        .generation
        .lock()
        .expect("session generation poisoned");
    let event_app = app.clone();
    std::thread::spawn(move || {
        let app = event_app;
        while let Ok(event) = rx.recv() {
            let coordinator = app.state::<AppCoordinator>();
            match event {
                SessionEvent::Update(update) => {
                    let runtime = app.state::<SessionRuntime>();
                    let current_generation = runtime
                        .generation
                        .lock()
                        .expect("session generation poisoned");
                    if *current_generation != generation {
                        continue;
                    }
                    let id = update.session_id.0;
                    let mut applied = false;
                    let result = coordinator.commit(
                        |state| {
                            if state.snapshot.session.session_id.as_deref() != Some(&id) {
                                return Ok(false);
                            }
                            let view = &mut state.snapshot.session;
                            let previous = view.clone();
                            view.lifecycle = match update.lifecycle {
                                shell_core::ports::SessionLifecycle::Idle => SessionLifecycle::Idle,
                                shell_core::ports::SessionLifecycle::Launching => {
                                    SessionLifecycle::Launching
                                }
                                shell_core::ports::SessionLifecycle::LauncherTransition => {
                                    SessionLifecycle::LauncherTransition
                                }
                                shell_core::ports::SessionLifecycle::Running => {
                                    SessionLifecycle::Running
                                }
                                shell_core::ports::SessionLifecycle::Failed => {
                                    SessionLifecycle::Failed
                                }
                            };
                            view.can_focus = update.can_focus;
                            view.can_close = update.can_close;
                            view.can_force_close = update.can_force_close;
                            view.focus_required = update.focus_loss_reason.is_some();
                            view.error = update.error.map(Into::into).or_else(|| {
                                (view.lifecycle == SessionLifecycle::Failed).then(|| IpcError {
                                    code: ErrorCode::Io,
                                    message: "等待游戏启动超时，请检查平台客户端是否需要登录或确认后重试。".into(),
                                    retryable: true,
                                })
                            });
                            applied = *view != previous;
                            Ok(applied)
                        },
                        |_| Ok(()),
                        vec![],
                    );
                    if applied {
                        if let Ok(commit) = result {
                            let _ = app.emit("session:changed", commit);
                        }
                    }
                }
                SessionEvent::Completed(completion) => {
                    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
                    let paths = app.state::<super::CommandPaths>();
                    let runtime = app.state::<SessionRuntime>();
                    let _launch = runtime.launch.lock().expect("launch lock poisoned");
                    runtime.release_completed(&completion.session_id);
                    if coordinator.snapshot().session.session_id.as_deref()
                        != Some(&completion.session_id.0)
                    {
                        break;
                    }
                    let completion = runtime.exclude_sleep(&completion);
                    let recovery = recover_game_overrides(&app);
                    let mut settled_current = false;
                    let result = settle_or_retain(&runtime, &completion, || {
                        if let Err(e) = recovery {
                            if e != crate::coordinator::override_recovery_pending() {
                                return Err(e);
                            }
                        }
                        coordinator.commit(
                            |state| {
                                if state.snapshot.session.session_id.as_deref()
                                    != Some(&completion.session_id.0)
                                {
                                    return Ok(false);
                                }
                                shell_core::catalog::playtime::settle_session(
                                    &mut state.documents.catalog,
                                    &GameId(game_id.clone()),
                                    &completion.session_id,
                                    &completion.intervals,
                                    &shell_win::WinLocalCalendar,
                                )?;
                                let failed =
                                    state.snapshot.session.lifecycle == SessionLifecycle::Failed;
                                let error = state.snapshot.session.error.clone();
                                state.snapshot.session = if failed {
                                    SessionView {
                                        lifecycle: SessionLifecycle::Failed,
                                        game_id: Some(game_id.clone()),
                                        error,
                                        ..SessionView::default()
                                    }
                                } else {
                                    SessionView::default()
                                };
                                settled_current = true;
                                Ok(true)
                            },
                            |state| {
                                shell_core::storage_io::save_document(
                                    platform.ports.storage.as_ref(),
                                    &paths.data_root.join("catalog.json"),
                                    &state.documents.catalog,
                                )?;
                                Ok(())
                            },
                            vec![],
                        )
                    });
                    match result {
                        Ok(commit) => {
                            let mut pending = runtime
                                .pending_settlement
                                .lock()
                                .expect("settlement lock poisoned");
                            if pending
                                .as_ref()
                                .is_some_and(|p| p.session_id == completion.session_id)
                            {
                                *pending = None;
                            }
                            let _ = app.emit("session:changed", commit);
                            if settled_current {
                                crate::window_orchestrator::wake_main(app.clone());
                            }
                        }
                        Err(error) => {
                            let still_current =
                                coordinator.snapshot().session.session_id.as_deref()
                                    == Some(&completion.session_id.0);
                            if still_current {
                                *runtime
                                    .pending_settlement
                                    .lock()
                                    .expect("settlement lock poisoned") = Some(completion.clone());
                            }
                            let _ = coordinator.commit(
                                |state| {
                                    if state.snapshot.session.session_id.as_deref()
                                        == Some(&completion.session_id.0)
                                    {
                                        state.snapshot.session.lifecycle = SessionLifecycle::Failed;
                                        state.snapshot.session.can_focus = false;
                                        state.snapshot.session.can_close = false;
                                        state.snapshot.session.can_force_close = false;
                                        state.snapshot.session.error = Some(error);
                                        return Ok(true);
                                    }
                                    Ok(false)
                                },
                                |_| Ok(()),
                                vec![],
                            );
                            if still_current {
                                crate::window_orchestrator::wake_main(app.clone());
                            }
                        }
                    }
                    break;
                }
            }
        }
    });
    Ok(Read {
        rev: commit.rev,
        data: LaunchResult::Launching { session_id },
    })
}
#[tauri::command]
pub fn session_focus_game(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
) -> Result<Read<FocusResult>, IpcError> {
    let (rev, id) = current(&coordinator, window.label(), None)?;
    let status = match platform.ports.sessions.focus(&SessionId(id))? {
        NativeFocus::Focused => FocusStatus::Focused,
        NativeFocus::FocusRequired => FocusStatus::FocusRequired,
    };
    Ok(Read {
        rev,
        data: FocusResult { status },
    })
}

#[tauri::command]
pub fn session_close_game(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    guards: State<'_, CloseGuards>,
    session_id: String,
    force: bool,
) -> Result<Read<CloseResult>, IpcError> {
    let (rev, _) = current(&coordinator, window.label(), Some(&session_id))?;
    if !force {
        platform
            .ports
            .sessions
            .close(&SessionId(session_id), false)?;
        return Ok(Read {
            rev,
            data: CloseResult::CloseRequested,
        });
    }
    let mut guard = guards.0.lock().expect("close guard poisoned");
    if let Some(data) = confirm_force(
        &mut guard,
        window.label(),
        &session_id,
        Instant::now(),
        chrono::Utc::now(),
    )? {
        Ok(Read { rev, data })
    } else {
        platform
            .ports
            .sessions
            .close(&SessionId(session_id), true)?;
        Ok(Read {
            rev,
            data: CloseResult::Terminated,
        })
    }
}

#[derive(Default)]
pub struct RumbleGuard(Mutex<Option<Instant>>);

#[tauri::command]
pub fn gamepad_test_rumble(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    guard: State<'_, RumbleGuard>,
    device_id: String,
    strength: f64,
) -> Result<Commit, IpcError> {
    caller(window.label())?;
    if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
        return Err(invalid());
    }
    let mut last = guard.0.lock().expect("rumble guard poisoned");
    let now = Instant::now();
    if last.is_some_and(|time| now.duration_since(time) < Duration::from_millis(500)) {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Rumble test requested too often",
            true,
        )
        .into());
    }
    if !platform
        .ports
        .gamepad
        .devices()?
        .iter()
        .any(|device| device.device_id == device_id)
    {
        return Err(
            CoreError::new(ErrorCode::NotFound, "Controller is not connected", false).into(),
        );
    }
    platform.ports.gamepad.rumble(&device_id, strength as f32)?;
    *last = Some(now);
    Ok(Commit {
        rev: coordinator.snapshot().rev,
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    Steam,
    GameBar,
}
#[tauri::command]
pub fn session_open_platform_overlay(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    kind: OverlayKind,
) -> Result<Commit, IpcError> {
    caller(window.label())?;
    platform.ports.launcher.open_platform_overlay(match kind {
        OverlayKind::Steam => PlatformOverlay::Steam,
        OverlayKind::GameBar => PlatformOverlay::GameBar,
    })?;
    Ok(Commit {
        rev: coordinator.snapshot().rev,
    })
}

#[tauri::command]
pub async fn navigation_open_screen(
    app: tauri::AppHandle,
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    target: NavigationTarget,
) -> Result<Commit, IpcError> {
    caller(window.label())?;
    if let Some(game_id) = &target.game_id {
        if !coordinator.read(|state| {
            state
                .documents
                .catalog
                .facts
                .contains_key(&shell_core::ids::GameId(game_id.clone()))
        }) {
            return Err(CoreError::new(ErrorCode::NotFound, "Unknown game", false).into());
        }
    }
    crate::window_orchestrator::host::request_navigation(app, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_completion_is_settled_before_launch_conflict_and_failed_write_keeps_intervals() {
        use crate::coordinator::{CoordinatorState, StartupDocuments};
        let game = GameId("steam:1".into());
        let fact: shell_core::catalog::GameFact = serde_json::from_value(serde_json::json!({
            "id":"steam:1", "platform":"steam", "sourceId":"1", "title":"Test", "tags":[],
            "installed":true, "launch":{"platform":"steam","app_id":"1"}, "assets":{}
        }))
        .unwrap();
        let mut documents = StartupDocuments::default();
        documents.catalog.facts.insert(game.clone(), fact);
        use shell_core::catalog::game_config::{
            ActiveOverrides, ApplyStatus, OverrideEntry, OverrideField, OverrideValue,
        };
        documents.pending_overrides = Some(ActiveOverrides {
            schema: 1,
            transaction_id: "private-transaction".into(),
            session_id: SessionId("ended".into()),
            game_id: game.clone(),
            fields: std::collections::BTreeMap::from([(
                OverrideField::Hdr,
                OverrideEntry {
                    original: OverrideValue::Hdr {
                        display_key: "display".into(),
                        enabled: false,
                    },
                    intended: OverrideValue::Hdr {
                        display_key: "display".into(),
                        enabled: true,
                    },
                    status: ApplyStatus::Applied,
                },
            )]),
        });
        let mut snapshot = crate::coordinator::project_documents(
            &documents,
            crate::coordinator::ProjectionInputs {
                games: std::collections::BTreeMap::from([(
                    game.clone(),
                    crate::coordinator::GameProjection {
                        can_start: true,
                        can_install: false,
                        platinum: false,
                        trophy_progress: None,
                        media: Default::default(),
                    },
                )]),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        snapshot.session = SessionView {
            lifecycle: SessionLifecycle::Failed,
            session_id: Some("ended".into()),
            game_id: Some(game.0.clone()),
            ..Default::default()
        };
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let runtime = SessionRuntime::default();
        let completion = shell_core::ports::SessionCompletion {
            session_id: SessionId("ended".into()),
            intervals: vec![
                shell_core::ports::RunningInterval {
                    start: 1000,
                    end: 5000,
                },
                shell_core::ports::RunningInterval {
                    start: 9000,
                    end: 12000,
                },
            ],
        };
        *runtime.pending_settlement.lock().unwrap() = Some(completion.clone());
        assert!(
            settle_retained(&runtime, &coordinator, |_| Err(CoreError::new(
                ErrorCode::Io,
                "write failed",
                true
            )
            .into()))
            .is_err()
        );
        assert_eq!(
            coordinator.snapshot().session.session_id.as_deref(),
            Some("ended")
        );
        assert_eq!(
            runtime
                .pending_settlement
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .intervals,
            completion.intervals
        );
        settle_retained(&runtime, &coordinator, |catalog| {
            assert_eq!(catalog.overrides[&game].total_seconds, 7);
            // The candidate has not been published before the durable write.
            assert_eq!(
                coordinator.snapshot().session.session_id.as_deref(),
                Some("ended")
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(
            coordinator.snapshot().session.lifecycle,
            SessionLifecycle::Idle
        );
        assert!(coordinator.snapshot().session.session_id.is_none());
        assert!(runtime.pending_settlement.lock().unwrap().is_none());
        assert!(coordinator.read(|state| state.documents.pending_overrides.is_some()));
        let view = serde_json::to_value(recovery_view(&coordinator, &runtime)).unwrap();
        assert_eq!(view["data"]["status"], "pending");
        assert_eq!(view["data"]["pendingFields"][0]["field"], "hdr");
        assert_eq!(
            view["data"]["pendingFields"][0]["original"]["value"]["enabled"],
            false
        );
        assert!(view["data"]["nextStep"].is_string());
        assert!(!view.to_string().contains("private-transaction"));
        settle_retained(&runtime, &coordinator, |_| panic!("already settled")).unwrap();
        assert_eq!(
            coordinator.read(|s| s.documents.catalog.overrides[&game].total_seconds),
            7
        );
    }
    #[test]
    fn unresolved_settings_do_not_block_launch_without_new_overrides() {
        use shell_core::catalog::game_config::GameConfig;
        let mut config = GameConfig::default();
        assert!(!requests_overrides(&config));
        config.auto_apply = true;
        assert!(!requests_overrides(&config));
        config.perf_level = shell_core::catalog::game_config::GamePerfLevel::Fps;
        assert!(requests_overrides(&config));
    }
    #[test]
    fn cloud_installation_plan_preserves_epic_identity_and_rejects_xbox_title_id() {
        let launch = LaunchMetadata::Epic {
            namespace: "sandbox".into(),
            catalog_item_id: "catalog".into(),
            app_name: "app".into(),
        };
        assert_eq!(
            installation_plan(&launch).unwrap(),
            InstallPlan::Epic {
                namespace: "sandbox".into(),
                catalog_item_id: "catalog".into(),
                app_name: "app".into()
            }
        );
        assert_eq!(
            installation_plan(&LaunchMetadata::Steam { app_id: "1".into() }).unwrap(),
            InstallPlan::Steam { app_id: "1".into() }
        );
        assert_eq!(
            installation_plan(&LaunchMetadata::Xbox {
                aumid: "123".into()
            })
            .unwrap_err()
            .code,
            ErrorCode::Unsupported
        );
    }

    struct DropFlag(Arc<std::sync::atomic::AtomicBool>);
    impl Subscription for DropFlag {}
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn sleep_exclusion_is_idempotent_and_preserves_tracker_gaps() {
        use shell_core::ports::{RunningInterval, SessionCompletion};
        let runtime = SessionRuntime::default();
        let id = SessionId("game".into());
        let marker = runtime.begin_sleep(Some(id.clone()), 2000);
        runtime.wake(marker, 5000);
        runtime.wake(marker, 7000);
        let completion = SessionCompletion {
            session_id: id.clone(),
            intervals: vec![RunningInterval {
                start: 1000,
                end: 8000,
            }],
        };
        let adjusted = runtime.exclude_sleep(&completion);
        assert_eq!(
            adjusted.intervals,
            vec![
                RunningInterval {
                    start: 1000,
                    end: 2000
                },
                RunningInterval {
                    start: 5000,
                    end: 8000
                },
            ]
        );
        assert_eq!(
            runtime.exclude_sleep(&adjusted).intervals,
            adjusted.intervals
        );
        let already_split = SessionCompletion {
            session_id: id.clone(),
            intervals: vec![
                RunningInterval {
                    start: 1000,
                    end: 1500,
                },
                RunningInterval {
                    start: 5500,
                    end: 8000,
                },
            ],
        };
        assert_eq!(
            runtime.exclude_sleep(&already_split).intervals,
            already_split.intervals
        );
        let game = GameId("steam:1".into());
        let mut catalog = shell_core::catalog::Catalog::default();
        catalog.facts.insert(
            game.clone(),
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
                id: game.clone(),
                platform: shell_core::ports::Platform::Steam,
                source_id: "1".into(),
                title: "Game".into(),
                tags: vec![],
                installed: true,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam { app_id: "1".into() },
                assets: Default::default(),
            },
        );
        assert!(settle_or_retain(&runtime, &adjusted, || Err::<(), _>(invalid())).is_err());
        settle_or_retain(&runtime, &adjusted, || {
            shell_core::catalog::playtime::settle_session(
                &mut catalog,
                &game,
                &id,
                &adjusted.intervals,
                &shell_win::WinLocalCalendar,
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(catalog.overrides[&game].total_seconds, 4);
        // A successful settlement clears the recorded gap.
        assert_eq!(
            runtime.exclude_sleep(&completion).intervals,
            completion.intervals
        );
        let marker = runtime.begin_sleep(Some(id.clone()), 2000);
        runtime.wake(marker, 5000);
        let other = SessionCompletion {
            session_id: SessionId("other".into()),
            intervals: completion.intervals.clone(),
        };
        assert_eq!(runtime.exclude_sleep(&other).intervals, other.intervals);
        runtime.clear_sleep(&id);
        assert_eq!(
            runtime.exclude_sleep(&completion).intervals,
            completion.intervals
        );
    }

    #[test]
    fn two_real_sessions_release_tracker_after_completion() {
        use shell_core::ports::{ProcessLauncher, SessionBackend};
        use std::{fs, process::Command};

        let root = std::env::temp_dir().join(format!(
            "w33-tracker-{}",
            super::super::power::token().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("helper.rs");
        let executable = root.join("game.exe");
        fs::write(
            &source,
            "fn main() { std::thread::sleep(std::time::Duration::from_millis(3500)); }",
        )
        .unwrap();
        let rustc = std::path::PathBuf::from(env!("CARGO")).with_file_name("rustc.exe");
        assert!(Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .unwrap()
            .success());
        let tracker = shell_win::session::WinSessionTracker::default();
        let runtime = Arc::new(SessionRuntime::default());
        for n in 0..2 {
            let id = SessionId(format!("session-{n}"));
            let started = chrono::Utc::now().timestamp_millis();
            let receipt = shell_win::process::WinProcessLauncher
                .launch(LaunchSpec::Local {
                    executable: executable.clone(),
                    arguments: vec![],
                    working_directory: Some(root.clone()),
                })
                .unwrap();
            let (sink, rx) = std::sync::mpsc::sync_channel(64);
            let subscription = tracker
                .begin(
                    TrackingSpec {
                        session_id: id.clone(),
                        game_id: GameId("local:test".into()),
                        launch_started_at: started,
                        expected_executable: Some(executable.clone()),
                        install_root: Some(root.clone()),
                        platform: shell_core::ports::Platform::Local,
                    },
                    receipt,
                    sink,
                )
                .unwrap();
            *runtime.subscription.lock().unwrap() = Some((id.clone(), subscription));
            let consumer = runtime.clone();
            let expected = id.clone();
            let thread = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(20);
                while Instant::now() < deadline {
                    if let Ok(SessionEvent::Completed(completion)) =
                        rx.recv_timeout(Duration::from_secs(1))
                    {
                        assert_eq!(completion.session_id, expected);
                        assert!(!completion.intervals.is_empty());
                        let _launch = consumer.launch.lock().unwrap();
                        consumer.release_completed(&completion.session_id);
                        return;
                    }
                }
                panic!("session did not finish");
            });
            thread.join().unwrap();
            assert!(runtime.subscription.lock().unwrap().is_none());
        }
        assert!(root.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_completion_does_not_drop_current_subscription() {
        let runtime = SessionRuntime::default();
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        *runtime.subscription.lock().unwrap() =
            Some((SessionId("new".into()), Box::new(DropFlag(dropped.clone()))));
        runtime.release_completed(&SessionId("old".into()));
        assert!(!dropped.load(std::sync::atomic::Ordering::SeqCst));
        runtime.release_completed(&SessionId("new".into()));
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn maintenance_settlement_retry_retains_completion() {
        let runtime = SessionRuntime::default();
        let id = SessionId("one".into());
        let completion = shell_core::ports::SessionCompletion {
            session_id: id.clone(),
            intervals: vec![shell_core::ports::RunningInterval {
                start: 1000,
                end: 5000,
            }],
        };
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        *runtime.subscription.lock().unwrap() =
            Some((id.clone(), Box::new(DropFlag(dropped.clone()))));
        let _launch = runtime.launch.lock().unwrap();
        let first = super::super::power::stop_and_settle(
            &runtime,
            &id,
            || Ok(completion.clone()),
            |_| Err::<(), _>(CoreError::new(ErrorCode::Io, "write failed", true).into()),
        );
        assert!(first.is_err());
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert!(runtime.subscription.lock().unwrap().is_none());
        assert_eq!(
            runtime
                .pending_settlement
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .intervals,
            completion.intervals
        );
        super::super::power::stop_and_settle(
            &runtime,
            &id,
            || panic!("retry must use retained completion"),
            |saved| {
                assert_eq!(saved.intervals, completion.intervals);
                Ok(())
            },
        )
        .unwrap();
        assert!(runtime.pending_settlement.lock().unwrap().is_none());
        let next_dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        *runtime.subscription.lock().unwrap() = Some((
            SessionId("two".into()),
            Box::new(DropFlag(next_dropped.clone())),
        ));
        runtime.release_completed(&id);
        assert!(!next_dropped.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn maintenance_release_does_not_join_the_event_consumer() {
        struct WorkerSubscription(Option<std::thread::JoinHandle<()>>);
        impl Subscription for WorkerSubscription {}
        impl Drop for WorkerSubscription {
            fn drop(&mut self) {
                if let Some(worker) = self.0.take() {
                    worker.join().unwrap();
                }
            }
        }
        let runtime = Arc::new(SessionRuntime::default());
        let id = SessionId("one".into());
        let completion = shell_core::ports::SessionCompletion {
            session_id: id.clone(),
            intervals: vec![],
        };
        let _launch = runtime.launch.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let sent = completion.clone();
        let tracker = std::thread::spawn(move || tx.send(sent).unwrap());
        *runtime.subscription.lock().unwrap() =
            Some((id.clone(), Box::new(WorkerSubscription(Some(tracker)))));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let event_runtime = runtime.clone();
        let consumer = std::thread::spawn(move || {
            let event = rx.recv().unwrap();
            ready_tx.send(()).unwrap();
            let _launch = event_runtime.launch.lock().unwrap();
            event_runtime.release_completed(&event.session_id);
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        super::super::power::stop_and_settle(&runtime, &id, || Ok(completion), |_| Ok(())).unwrap();
        drop(_launch);
        consumer.join().unwrap();
        assert!(runtime.subscription.lock().unwrap().is_none());
    }
    #[test]
    fn failed_settlement_retains_exact_intervals_for_retry() {
        let runtime = SessionRuntime::default();
        let completion = shell_core::ports::SessionCompletion {
            session_id: SessionId("one".into()),
            intervals: vec![shell_core::ports::RunningInterval {
                start: 1_000,
                end: 5_000,
            }],
        };
        let failure = settle_or_retain(&runtime, &completion, || {
            Err::<(), _>(CoreError::new(ErrorCode::Io, "write failed", true).into())
        });
        assert!(failure.is_err());
        let pending = runtime.pending_settlement.lock().unwrap().clone().unwrap();
        assert_eq!(pending.session_id, completion.session_id);
        assert_eq!(pending.intervals, completion.intervals);
        settle_or_retain(&runtime, &pending, || Ok(())).unwrap();
        assert!(runtime.pending_settlement.lock().unwrap().is_none());
    }
    #[test]
    fn failed_override_application_leaves_durable_recovery_state() {
        use shell_core::catalog::game_config::{
            self, ApplyStatus, ControllerConfig, GamePerfLevel, OverrideField, OverrideValue,
        };
        use shell_core::storage_io::{load_document, LoadedDocument};
        let root = std::env::temp_dir().join(format!(
            "w33-override-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let path = root.join("active.json");
        let original = ControllerConfig {
            swap_confirm_back: false,
            deadzone: 0.25,
            rumble_strength: 1.0,
        };
        let changed = ControllerConfig {
            swap_confirm_back: true,
            ..original.clone()
        };
        let values = std::collections::BTreeMap::from([
            (
                OverrideField::Controller,
                (
                    OverrideValue::Controller(original),
                    OverrideValue::Controller(changed),
                ),
            ),
            (
                OverrideField::PerfLevel,
                (
                    OverrideValue::PerfLevel(GamePerfLevel::Off),
                    OverrideValue::PerfLevel(GamePerfLevel::Fps),
                ),
            ),
        ]);
        let mut active = game_config::prepare_overrides(
            &fs,
            &path,
            "tx".into(),
            SessionId("s".into()),
            GameId("g".into()),
            values,
        )
        .unwrap();
        let result = apply_prepared_overrides(
            &fs,
            &path,
            &mut active,
            |field, _| {
                if field == OverrideField::PerfLevel {
                    Err(invalid())
                } else {
                    Ok(())
                }
            },
            |_| Ok(()),
        );
        assert!(result.is_err());
        let LoadedDocument::Loaded { value: saved, .. } =
            load_document::<game_config::ActiveOverrides>(&fs, &path, 1).unwrap()
        else {
            panic!("transaction missing")
        };
        assert_eq!(
            saved.fields[&OverrideField::Controller].status,
            ApplyStatus::Applied
        );
        assert_eq!(
            saved.fields[&OverrideField::PerfLevel].status,
            ApplyStatus::Pending
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn force_wait_is_bound_to_window_session_and_monotonic_time() {
        let start = Instant::now();
        let utc = chrono::Utc::now();
        let mut guard = None;
        assert!(matches!(
            confirm_force(&mut guard, "main", "one", start, utc).unwrap(),
            Some(CloseResult::ForceWait { .. })
        ));
        assert!(confirm_force(
            &mut guard,
            "main",
            "one",
            start + Duration::from_millis(1999),
            utc
        )
        .is_err());
        assert!(confirm_force(
            &mut guard,
            "main",
            "one",
            start + Duration::from_secs(2),
            utc
        )
        .unwrap()
        .is_none());
        assert!(confirm_force(&mut guard, "main", "one", start, utc)
            .unwrap()
            .is_some());
        assert!(confirm_force(
            &mut guard,
            "overlay",
            "one",
            start + Duration::from_secs(2),
            utc
        )
        .is_err());
        assert!(confirm_force(&mut guard, "main", "one", start, utc)
            .unwrap()
            .is_some());
        assert!(confirm_force(
            &mut guard,
            "main",
            "two",
            start + Duration::from_secs(2),
            utc
        )
        .is_err());
        assert!(confirm_force(&mut guard, "main", "one", start, utc)
            .unwrap()
            .is_some());
        assert!(confirm_force(
            &mut guard,
            "main",
            "one",
            start + Duration::from_secs(30),
            utc
        )
        .is_err());
    }
}
