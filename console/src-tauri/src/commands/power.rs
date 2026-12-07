use super::{denied, invalid};
use crate::{
    coordinator::AppCoordinator,
    dto::{
        Commit, DownloadStatus, OsSettingsTarget, PowerKind, PowerResult, Read, SessionLifecycle,
    },
    error::IpcError,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Manager, State, WebviewWindow};

struct Confirmation {
    token: String,
    caller: String,
    kind: PowerKind,
    session_id: Option<String>,
    not_before: Instant,
    expires: Instant,
}
#[derive(Default)]
pub struct PowerConfirmations(Mutex<Option<Confirmation>>);
fn confirmed_launch_lease(
    runtime: &super::session::SessionRuntime,
    confirmed: bool,
) -> Option<std::sync::MutexGuard<'_, ()>> {
    confirmed.then(|| runtime.launch.lock().expect("launch lock poisoned"))
}
fn consume_confirmation(
    confirmation: &mut Option<Confirmation>,
    supplied: &str,
    caller: &str,
    kind: PowerKind,
    session_id: &Option<String>,
    now: Instant,
) -> Result<(), IpcError> {
    let stored = confirmation.as_ref().ok_or_else(invalid)?;
    if stored.token != supplied
        || stored.caller != caller
        || stored.kind != kind
        || &stored.session_id != session_id
        || now >= stored.expires
    {
        *confirmation = None;
        return Err(invalid());
    }
    if now < stored.not_before {
        return Err(invalid());
    }
    *confirmation = None;
    Ok(())
}

/// The caller holds the launch lease. Retain the result before releasing the
/// subscription so a failed persistence can retry without stopping twice.
pub(crate) fn stop_and_settle<T>(
    runtime: &super::session::SessionRuntime,
    id: &shell_core::ids::SessionId,
    stop: impl FnOnce() -> Result<shell_core::ports::SessionCompletion, IpcError>,
    settle: impl FnOnce(&shell_core::ports::SessionCompletion) -> Result<T, IpcError>,
) -> Result<T, IpcError> {
    let cached = runtime
        .pending_settlement
        .lock()
        .expect("settlement lock poisoned")
        .clone()
        .filter(|value| &value.session_id == id);
    let completion = match cached {
        Some(completion) => completion,
        None => {
            let completion = stop()?;
            if &completion.session_id != id {
                return Err(invalid());
            }
            *runtime
                .pending_settlement
                .lock()
                .expect("settlement lock poisoned") = Some(completion.clone());
            completion
        }
    };
    let completion = runtime.exclude_sleep(&completion);
    runtime.release_completed(id);
    super::session::settle_or_retain(runtime, &completion, || settle(&completion))
}

fn prepare_desktop_exit(
    runtime: &super::session::SessionRuntime,
    launch_desktop: impl FnOnce() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    launch_desktop()?;
    let mut generation = runtime
        .generation
        .lock()
        .expect("session generation poisoned");
    *generation = generation.wrapping_add(1);
    Ok(())
}

pub(crate) fn open_explorer(executable: &std::path::Path) -> Result<(), IpcError> {
    std::process::Command::new(executable)
        .spawn()
        .map_err(|_| {
            shell_core::error::CoreError::new(
                shell_core::error::ErrorCode::Io,
                "Cannot open desktop",
                true,
            )
        })?;
    Ok(())
}

#[tauri::command]
pub fn system_open_os_settings(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    target: OsSettingsTarget,
) -> Result<Commit, IpcError> {
    if window.label() != "main" && window.label() != "overlay" {
        return Err(denied());
    }
    let target = match target {
        OsSettingsTarget::Display => shell_core::ports::OsSettingsTarget::Display,
        OsSettingsTarget::Graphics => shell_core::ports::OsSettingsTarget::Graphics,
        OsSettingsTarget::Sound => shell_core::ports::OsSettingsTarget::Sound,
        OsSettingsTarget::Network => shell_core::ports::OsSettingsTarget::Network,
        OsSettingsTarget::Wifi => shell_core::ports::OsSettingsTarget::Wifi,
        OsSettingsTarget::Bluetooth => shell_core::ports::OsSettingsTarget::Bluetooth,
        OsSettingsTarget::WindowsUpdate => shell_core::ports::OsSettingsTarget::WindowsUpdate,
        OsSettingsTarget::Storage => shell_core::ports::OsSettingsTarget::Storage,
        OsSettingsTarget::Apps => shell_core::ports::OsSettingsTarget::Apps,
    };
    platform.ports.launcher.open_os_settings(target)?;
    Ok(Commit {
        rev: coordinator.snapshot().rev,
    })
}

/// Updated by the host's system-event subscription on user activity and wake.
pub struct IdleSleep(Mutex<IdleState>);
struct IdleState {
    last_activity: Instant,
    attempted: bool,
    retry_after: Instant,
    generation: u64,
}
impl Default for IdleSleep {
    fn default() -> Self {
        let now = Instant::now();
        Self(Mutex::new(IdleState {
            last_activity: now,
            attempted: false,
            retry_after: now,
            generation: 0,
        }))
    }
}
impl IdleSleep {
    pub fn activity(&self) {
        let now = Instant::now();
        let mut idle = self.0.lock().expect("idle sleep poisoned");
        idle.last_activity = now;
        idle.attempted = false;
        idle.retry_after = now;
        idle.generation = idle.generation.wrapping_add(1);
    }
    pub fn retry(&self) {
        let mut idle = self.0.lock().expect("idle sleep poisoned");
        idle.attempted = false;
        idle.retry_after = Instant::now() + Duration::from_secs(60);
    }
    pub fn generation(&self) -> u64 {
        self.0.lock().expect("idle sleep poisoned").generation
    }
    pub fn still_due(
        &self,
        coordinator: &AppCoordinator,
        generation: u64,
        system_idle: Duration,
    ) -> bool {
        let (minutes, occupied) = idle_conditions(coordinator);
        let idle = self.0.lock().expect("idle sleep poisoned");
        final_idle_due(
            minutes,
            occupied,
            generation,
            idle.generation,
            idle.last_activity.elapsed(),
            system_idle,
        )
    }
    pub fn should_sleep(&self, coordinator: &AppCoordinator) -> bool {
        let (minutes, occupied) = idle_conditions(coordinator);
        let mut idle = self.0.lock().expect("idle sleep poisoned");
        if Instant::now() < idle.retry_after
            || !sleep_due(
                minutes,
                occupied,
                idle.attempted,
                idle.last_activity.elapsed(),
            )
        {
            return false;
        }
        idle.attempted = true;
        true
    }
}

fn idle_conditions(coordinator: &AppCoordinator) -> (u16, bool) {
    coordinator.read(|state| {
        let game = state.snapshot.session.session_id.is_some()
            && matches!(
                state.snapshot.session.lifecycle,
                SessionLifecycle::Launching
                    | SessionLifecycle::LauncherTransition
                    | SessionLifecycle::Running
                    | SessionLifecycle::Failed
            );
        (state.documents.settings.preferences.auto_sleep, game)
    })
}
fn final_idle_due(
    minutes: u16,
    occupied: bool,
    expected: u64,
    current: u64,
    activity_elapsed: Duration,
    system_elapsed: Duration,
) -> bool {
    expected == current
        && sleep_due(minutes, occupied, false, activity_elapsed)
        && sleep_due(minutes, occupied, false, system_elapsed)
}
/// Read keyboard/mouse activity directly; the system event consumer may be busy scanning.
pub(crate) fn system_idle_time() -> Result<Duration, IpcError> {
    #[repr(C)]
    struct LastInput {
        size: u32,
        tick: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(info: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut info = LastInput {
        size: std::mem::size_of::<LastInput>() as u32,
        tick: 0,
    };
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return Err(IpcError::from(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Cannot read user activity",
            true,
        )));
    }
    Ok(Duration::from_millis(u64::from(
        unsafe { GetTickCount() }.wrapping_sub(info.tick),
    )))
}
fn recheck_idle(app: &tauri::AppHandle, generation: u64) -> Result<bool, IpcError> {
    let idle = app.state::<IdleSleep>();
    let coordinator = app.state::<AppCoordinator>();
    let check = system_idle_time();
    if check
        .as_ref()
        .is_ok_and(|elapsed| idle.still_due(&coordinator, generation, *elapsed))
    {
        return Ok(true);
    }
    let system_was_newer = check.as_ref().is_ok_and(|elapsed| {
        let state = idle.0.lock().expect("idle sleep poisoned");
        state.generation == generation && *elapsed < state.last_activity.elapsed()
    });
    if system_was_newer {
        idle.activity();
    } else {
        idle.retry();
    }
    check.map(|_| false)
}
pub(crate) fn sleep_if_still_idle(
    app: &tauri::AppHandle,
    generation: u64,
) -> Result<bool, IpcError> {
    if !recheck_idle(app, generation)? {
        return Ok(false);
    }
    sleep_after_preparation(app, || recheck_idle(app, generation))
}
fn sleep_after_preparation(
    app: &tauri::AppHandle,
    recheck: impl FnOnce() -> Result<bool, IpcError>,
) -> Result<bool, IpcError> {
    crate::window_orchestrator::host::prepare_for_sleep(app.clone()).map_err(|_| {
        IpcError::from(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Sleep preparation failed",
            true,
        ))
    })?;
    match recheck() {
        Ok(true) => {}
        result => {
            crate::window_orchestrator::resume_from_sleep(app.clone());
            return result;
        }
    }
    let runtime = app.state::<super::session::SessionRuntime>();
    let session_id = app
        .state::<AppCoordinator>()
        .snapshot()
        .session
        .session_id
        .map(shell_core::ids::SessionId);
    let result = invoke_sleep(
        &runtime,
        session_id,
        || chrono::Utc::now().timestamp_millis(),
        || {
            app.state::<Arc<shell_win::platform::WinPlatform>>()
                .ports
                .system
                .power(shell_core::ports::PowerKind::Sleep)
                .map_err(Into::into)
        },
    );
    if let Err(error) = result {
        crate::window_orchestrator::resume_from_sleep(app.clone());
        return Err(error);
    }
    Ok(true)
}
fn invoke_sleep(
    runtime: &super::session::SessionRuntime,
    session_id: Option<shell_core::ids::SessionId>,
    now: impl Fn() -> i64,
    sleep: impl FnOnce() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    let marker = runtime.begin_sleep(session_id, now());
    match sleep() {
        Ok(()) => {
            runtime.wake(marker, now());
            Ok(())
        }
        Err(error) => {
            runtime.cancel_sleep(marker);
            Err(error)
        }
    }
}
fn sleep_due(minutes: u16, occupied: bool, attempted: bool, elapsed: Duration) -> bool {
    minutes != 0
        && !occupied
        && !attempted
        && elapsed >= Duration::from_secs(u64::from(minutes) * 60)
}

pub(crate) fn downloads_allow_sleep(
    observe: impl FnOnce() -> Result<Vec<crate::dto::DownloadView>, IpcError>,
) -> Result<bool, IpcError> {
    Ok(!observe()?.iter().any(|item| {
        matches!(
            item.status,
            DownloadStatus::Downloading | DownloadStatus::Queued | DownloadStatus::Unknown
        )
    }))
}

pub(crate) fn token() -> Result<String, IpcError> {
    #[link(name = "advapi32")]
    extern "system" {
        #[link_name = "SystemFunction036"]
        fn random(buffer: *mut u8, len: u32) -> u8;
    }
    let mut bytes = [0u8; 16];
    if unsafe { random(bytes.as_mut_ptr(), bytes.len() as u32) } == 0 {
        return Err(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Random generator failed",
            true,
        )
        .into());
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn sleep_now(app: &tauri::AppHandle) -> Result<(), IpcError> {
    sleep_after_preparation(app, || Ok(true)).map(|_| ())
}

#[tauri::command]
pub async fn power_action(
    app: tauri::AppHandle,
    window: WebviewWindow,
    kind: PowerKind,
    confirm_token: Option<String>,
) -> Result<Read<PowerResult>, IpcError> {
    let label = window.label().to_owned();
    if label != "main" && label != "overlay" {
        return Err(denied());
    }
    tauri::async_runtime::spawn_blocking(move || {
        power_action_inner(app, label, kind, confirm_token)
    })
    .await
    .map_err(|_| {
        IpcError::from(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Power operation failed",
            true,
        ))
    })?
}

fn power_action_inner(
    app: tauri::AppHandle,
    label: String,
    kind: PowerKind,
    confirm_token: Option<String>,
) -> Result<Read<PowerResult>, IpcError> {
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<super::CommandPaths>();
    let runtime = app.state::<super::session::SessionRuntime>();
    let confirmations = app.state::<PowerConfirmations>();
    // The launch lease remains held from the authoritative session read through
    // the confirmed OS action, so a new game cannot appear after validation.
    let _launch = confirmed_launch_lease(
        &runtime,
        confirm_token.is_some() || kind == PowerKind::Sleep,
    );
    let (rev, session_id, game_id) = coordinator.read(|state| {
        (
            state.snapshot.rev,
            state.snapshot.session.session_id.clone(),
            state.snapshot.session.game_id.clone(),
        )
    });
    if kind == PowerKind::Sleep {
        sleep_now(&app)?;
        return Ok(Read {
            rev,
            data: PowerResult::Accepted,
        });
    }
    let mut confirmation = confirmations.0.lock().expect("power confirmation poisoned");
    if let Some(supplied) = confirm_token {
        consume_confirmation(
            &mut confirmation,
            &supplied,
            label.as_str(),
            kind,
            &session_id,
            Instant::now(),
        )?;
        match kind {
            PowerKind::Shutdown => platform
                .ports
                .system
                .power(shell_core::ports::PowerKind::Shutdown)?,
            PowerKind::Restart => platform
                .ports
                .system
                .power(shell_core::ports::PowerKind::Restart)?,
            PowerKind::ExitDesktop => {
                super::session::recover_game_overrides(&app)?;
                // Explorer must be available before we relinquish tracking of a live game.
                let root = std::env::var_os("SystemRoot").ok_or_else(invalid)?;
                prepare_desktop_exit(&runtime, || {
                    open_explorer(&std::path::PathBuf::from(root).join("explorer.exe"))
                })?;
                if let Some(id) = session_id {
                    let session_id = shell_core::ids::SessionId(id.clone());
                    let settled = stop_and_settle(
                        &runtime,
                        &session_id,
                        || Ok(platform.ports.sessions.stop_tracking(&session_id)?),
                        |completion| {
                            coordinator.commit(
                                |state| {
                                    if state.snapshot.session.session_id.as_deref() != Some(&id) {
                                        return Ok(false);
                                    }
                                    let game_id = state
                                        .snapshot
                                        .session
                                        .game_id
                                        .clone()
                                        .ok_or_else(invalid)?;
                                    shell_core::catalog::playtime::settle_session(
                                        &mut state.documents.catalog,
                                        &shell_core::ids::GameId(game_id),
                                        &completion.session_id,
                                        &completion.intervals,
                                        &shell_win::WinLocalCalendar,
                                    )?;
                                    state.snapshot.session = crate::dto::SessionView::default();
                                    state.documents.pending_overrides = None;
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
                        },
                    );
                    if let Err(error) = settled {
                        let visible = error.clone();
                        let _ = coordinator.commit(
                            |state| {
                                if state.snapshot.session.session_id.as_deref() != Some(&id) {
                                    return Ok(false);
                                }
                                state.snapshot.session.lifecycle = SessionLifecycle::Failed;
                                state.snapshot.session.can_focus = false;
                                state.snapshot.session.can_close = false;
                                state.snapshot.session.can_force_close = false;
                                state.snapshot.session.error = Some(visible);
                                Ok(true)
                            },
                            |_| Ok(()),
                            vec![],
                        );
                        return Err(error);
                    }
                    let mut pending = runtime
                        .pending_settlement
                        .lock()
                        .expect("settlement lock poisoned");
                    if pending.as_ref().is_some_and(|p| p.session_id.0 == id) {
                        *pending = None;
                    }
                }
                app.exit(0);
            }
            PowerKind::Sleep => unreachable!(),
        }
        return Ok(Read {
            rev,
            data: PowerResult::Accepted,
        });
    }
    let delay = if kind == PowerKind::ExitDesktop { 3 } else { 0 };
    let token = token()?;
    let now = Instant::now();
    let utc = chrono::Utc::now();
    *confirmation = Some(Confirmation {
        token: token.clone(),
        caller: label.as_str().to_owned(),
        kind,
        session_id,
        not_before: now + Duration::from_secs(delay),
        expires: now + Duration::from_secs(30),
    });
    Ok(Read {
        rev,
        data: PowerResult::ConfirmationRequired {
            confirm_token: token,
            not_before: (utc + chrono::Duration::seconds(delay as i64)).to_rfc3339(),
            expires_at: (utc + chrono::Duration::seconds(30)).to_rfc3339(),
            running_game_id: game_id.clone(),
            alternatives: if game_id.is_some() && kind != PowerKind::ExitDesktop {
                vec![PowerKind::Sleep]
            } else {
                vec![]
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_and_automatic_sleep_record_only_successful_sleep() {
        use shell_core::{
            ids::SessionId,
            ports::{RunningInterval, SessionCompletion},
        };
        use std::cell::Cell;
        for succeeds in [true, false] {
            let runtime = super::super::session::SessionRuntime::default();
            let id = SessionId("game".into());
            let clock = Cell::new(1000);
            let result = invoke_sleep(
                &runtime,
                Some(id.clone()),
                || clock.get(),
                || {
                    clock.set(3000);
                    if succeeds {
                        Ok(())
                    } else {
                        Err(invalid())
                    }
                },
            );
            assert_eq!(result.is_ok(), succeeds);
            let completion = SessionCompletion {
                session_id: id,
                intervals: vec![RunningInterval {
                    start: 0,
                    end: 4000,
                }],
            };
            let adjusted = runtime.exclude_sleep(&completion);
            assert_eq!(
                adjusted.intervals,
                if succeeds {
                    vec![
                        RunningInterval {
                            start: 0,
                            end: 1000,
                        },
                        RunningInterval {
                            start: 3000,
                            end: 4000,
                        },
                    ]
                } else {
                    completion.intervals
                }
            );
        }
    }
    #[test]
    fn idle_recheck_rejects_activity_and_changed_settings_during_scan() {
        let elapsed = Duration::from_secs(180);
        assert!(final_idle_due(2, false, 4, 4, elapsed, elapsed));
        assert!(!final_idle_due(2, false, 4, 5, elapsed, elapsed));
        assert!(!final_idle_due(4, false, 4, 4, elapsed, elapsed));
        assert!(!final_idle_due(0, false, 4, 4, elapsed, elapsed));
        assert!(!final_idle_due(
            2,
            false,
            4,
            4,
            elapsed,
            Duration::from_secs(1)
        ));
        assert!(!final_idle_due(2, true, 4, 4, elapsed, elapsed));
    }

    #[test]
    fn idle_sleep_checks_downloads_without_a_download_page_and_fails_closed() {
        let item = crate::dto::DownloadView {
            game_id: "steam:1".into(),
            kind: shell_core::scanners::DownloadKind::Install,
            status: DownloadStatus::Unknown,
            downloaded_bytes: None,
            total_bytes: None,
            bytes_per_second: None,
            eta_seconds: None,
        };
        assert!(!downloads_allow_sleep(|| Ok(vec![item])).unwrap());
        assert!(downloads_allow_sleep(|| Ok(vec![])).unwrap());
        assert!(downloads_allow_sleep(|| Err(invalid())).is_err());
    }

    #[test]
    fn idle_sleep_respects_activity_and_game_or_download_occupation() {
        let threshold = Duration::from_secs(60);
        assert!(!sleep_due(0, false, false, threshold));
        assert!(!sleep_due(
            1,
            false,
            false,
            threshold - Duration::from_secs(1)
        ));
        assert!(!sleep_due(1, true, false, threshold));
        assert!(!sleep_due(1, false, true, threshold));
        assert!(sleep_due(1, false, false, threshold));
    }

    #[test]
    fn failed_desktop_start_keeps_tracking_generation() {
        let runtime = super::super::session::SessionRuntime::default();
        let generation = *runtime.generation.lock().unwrap();
        assert!(prepare_desktop_exit(&runtime, || Err(invalid())).is_err());
        assert_eq!(*runtime.generation.lock().unwrap(), generation);
        prepare_desktop_exit(&runtime, || Ok(())).unwrap();
        assert_ne!(*runtime.generation.lock().unwrap(), generation);
    }

    #[test]
    fn confirmation_is_single_use_bound_and_monotonic() {
        let start = Instant::now();
        let make = || {
            Some(Confirmation {
                token: "token".into(),
                caller: "main".into(),
                kind: PowerKind::ExitDesktop,
                session_id: Some("session".into()),
                not_before: start + Duration::from_secs(3),
                expires: start + Duration::from_secs(30),
            })
        };
        let session = Some("session".to_owned());
        let consume = |guard: &mut Option<Confirmation>, caller, session: &Option<String>, sec| {
            consume_confirmation(
                guard,
                "token",
                caller,
                PowerKind::ExitDesktop,
                session,
                start + Duration::from_secs(sec),
            )
        };
        let mut guard = make();
        assert!(consume(&mut guard, "main", &session, 2).is_err());
        assert!(consume(&mut guard, "main", &session, 3).is_ok());
        assert!(consume(&mut guard, "main", &session, 3).is_err());
        for (caller, session, sec) in [
            ("main", session.clone(), 30),
            ("main", Some("other".into()), 3),
            ("overlay", session.clone(), 3),
        ] {
            let mut guard = make();
            assert!(consume(&mut guard, caller, &session, sec).is_err());
            assert!(guard.is_none());
        }
    }

    #[test]
    fn confirmed_power_rechecks_session_after_inflight_launch() {
        let runtime = Arc::new(super::super::session::SessionRuntime::default());
        let session = Arc::new(Mutex::new(None::<String>));
        let launch = runtime.launch.lock().unwrap();
        let start = Instant::now();
        let confirmation = Confirmation {
            token: "token".into(),
            caller: "main".into(),
            kind: PowerKind::Shutdown,
            session_id: None,
            not_before: start,
            expires: start + Duration::from_secs(30),
        };
        let (started, wait) = std::sync::mpsc::channel();
        let worker_runtime = runtime.clone();
        let worker_session = session.clone();
        let worker = std::thread::spawn(move || {
            started.send(()).unwrap();
            let _lease = confirmed_launch_lease(&worker_runtime, true);
            let current = worker_session.lock().unwrap().clone();
            consume_confirmation(
                &mut Some(confirmation),
                "token",
                "main",
                PowerKind::Shutdown,
                &current,
                Instant::now(),
            )
        });
        wait.recv().unwrap();
        *session.lock().unwrap() = Some("new-session".into());
        drop(launch);
        assert!(worker.join().unwrap().is_err());
    }
}
