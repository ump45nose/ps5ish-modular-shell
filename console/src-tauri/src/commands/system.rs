use super::{denied, invalid, main_only, CommandPaths};
use crate::{coordinator::AppCoordinator, dto, error::IpcError};
use shell_core::{catalog::game_config, ids::GameId, storage_io::save_document};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager, State, WebviewWindow};

#[tauri::command]
pub fn system_open_external_url(
    app: tauri::AppHandle,
    window: WebviewWindow,
    target: dto::ExternalLinkTarget,
) -> Result<dto::Commit, IpcError> {
    main_only(window.label())?;
    app.state::<Arc<shell_win::platform::WinPlatform>>()
        .ports
        .launcher
        .open_external_url(target)?;
    Ok(dto::Commit {
        rev: app.state::<AppCoordinator>().snapshot().rev,
    })
}

static AUDIO_WRITE: Mutex<()> = Mutex::new(());

enum NetworkAction {
    Status,
    Scan,
    Connect(String, Option<String>),
    Disconnect,
    Proxy(bool, Option<String>),
}
async fn network_action(
    app: tauri::AppHandle,
    label: &str,
    action: NetworkAction,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    if label != "main" && label != "overlay" {
        return Err(denied());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let coordinator = app.state::<AppCoordinator>();
        let mutated = !matches!(action, NetworkAction::Status);
        let status = match action {
            NetworkAction::Status => platform.ports.network.status(),
            NetworkAction::Scan => platform.ports.network.scan_wifi(),
            NetworkAction::Connect(ssid, password) => platform
                .ports
                .network
                .connect_wifi(&ssid, password.as_deref()),
            NetworkAction::Disconnect => platform.ports.network.disconnect_wifi(),
            NetworkAction::Proxy(enabled, server) => {
                platform.ports.network.set_proxy(enabled, server.as_deref())
            }
        }?;
        let rev = if mutated {
            coordinator
                .commit(
                    |s| {
                        s.snapshot.online = status.online;
                        Ok(true)
                    },
                    |_| Ok(()),
                    vec![dto::InvalidatedDomain::Network],
                )?
                .rev
        } else {
            coordinator.snapshot().rev
        };
        Ok(dto::Read { rev, data: status })
    })
    .await
    .map_err(|_| {
        IpcError::from(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Network operation failed",
            true,
        ))
    })?
}
#[tauri::command]
pub async fn network_get_status(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    network_action(app, window.label(), NetworkAction::Status).await
}
#[tauri::command]
pub async fn network_scan_wifi(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    network_action(app, window.label(), NetworkAction::Scan).await
}
#[tauri::command]
pub async fn network_connect_wifi(
    app: tauri::AppHandle,
    window: WebviewWindow,
    ssid: String,
    password: Option<String>,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    network_action(app, window.label(), NetworkAction::Connect(ssid, password)).await
}
#[tauri::command]
pub async fn network_disconnect_wifi(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    network_action(app, window.label(), NetworkAction::Disconnect).await
}
#[tauri::command]
pub async fn network_set_proxy(
    app: tauri::AppHandle,
    window: WebviewWindow,
    enabled: bool,
    server: Option<String>,
) -> Result<dto::Read<dto::NetworkStatusView>, IpcError> {
    network_action(app, window.label(), NetworkAction::Proxy(enabled, server)).await
}

struct PerfState {
    session_target: Option<shell_core::ids::SessionId>,
    level: shell_core::ports::PerfLevel,
    active: bool,
    subscription: Option<Box<dyn shell_core::ports::Subscription>>,
    generation: Arc<std::sync::atomic::AtomicU64>,
}
impl PerfState {
    fn needs_target_refresh(&self, target: Option<&shell_core::ids::SessionId>) -> bool {
        self.active
            && self.level != shell_core::ports::PerfLevel::Off
            && (self.session_target.as_ref() != target || self.subscription.is_none())
    }
    fn configure(
        &mut self,
        backend: &dyn shell_core::ports::PerfBackend,
        level: shell_core::ports::PerfLevel,
        active: bool,
        session: Option<&shell_core::ids::SessionId>,
        sink: shell_core::ports::EventSink<shell_core::ports::PerfSample>,
    ) -> Result<u64, IpcError> {
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let subscription = match backend.set_level(
            if active {
                level
            } else {
                shell_core::ports::PerfLevel::Off
            },
            session,
            sink,
        ) {
            Ok(subscription) => subscription,
            Err(error) => {
                self.subscription = None;
                return Err(error.into());
            }
        };
        self.subscription = subscription;
        self.session_target = session.cloned();
        self.level = level;
        self.active = active;
        Ok(generation)
    }
}
pub struct PerfRuntime(Mutex<PerfState>, Mutex<()>);
impl Default for PerfRuntime {
    fn default() -> Self {
        Self::new(shell_core::ports::PerfLevel::Off)
    }
}
impl PerfRuntime {
    pub fn new(level: shell_core::ports::PerfLevel) -> Self {
        Self(
            Mutex::new(PerfState {
                session_target: None,
                level,
                active: false,
                subscription: None,
                generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            Mutex::new(()),
        )
    }
    fn apply(
        state: &mut PerfState,
        app: &tauri::AppHandle,
        backend: &dyn shell_core::ports::PerfBackend,
        level: shell_core::ports::PerfLevel,
        active: bool,
    ) -> Result<(), IpcError> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let session = app
            .state::<AppCoordinator>()
            .snapshot()
            .session
            .session_id
            .map(shell_core::ids::SessionId);
        let generation = state.configure(backend, level, active, session.as_ref(), tx)?;
        if active && level != shell_core::ports::PerfLevel::Off {
            let app = app.clone();
            let current = state.generation.clone();
            std::thread::spawn(move || {
                while let Ok(sample) = rx.recv() {
                    if current.load(std::sync::atomic::Ordering::SeqCst) != generation {
                        break;
                    }
                    let Some(overlay) = app.get_webview_window("overlay") else {
                        break;
                    };
                    let Ok(mut value) = serde_json::to_value(sample) else {
                        continue;
                    };
                    if let Some(object) = value.as_object_mut() {
                        if object
                            .get("displayMode")
                            .is_none_or(serde_json::Value::is_null)
                        {
                            object.insert("displayMode".into(), serde_json::json!("Unavailable"));
                        }
                        object.insert(
                            "rev".into(),
                            serde_json::json!(app.state::<AppCoordinator>().snapshot().rev),
                        );
                    }
                    let _ = overlay.emit("perf:sample", value);
                }
            });
        }
        Ok(())
    }
    /// Called by the window executor after an overlay transition succeeds.
    pub fn set_overlay_active(
        &self,
        app: &tauri::AppHandle,
        backend: &dyn shell_core::ports::PerfBackend,
        active: bool,
    ) -> Result<(), IpcError> {
        let mut state = self.0.lock().expect("perf state poisoned");
        if state.active == active
            && !(active
                && state.level != shell_core::ports::PerfLevel::Off
                && state.subscription.is_none())
        {
            return Ok(());
        }
        let level = state.level;
        Self::apply(&mut state, app, backend, level, active)
    }

    /// Session patches also occur while overlay visibility and level stay fixed.
    pub fn refresh_session_target(
        &self,
        app: &tauri::AppHandle,
        backend: &dyn shell_core::ports::PerfBackend,
    ) -> Result<(), IpcError> {
        let _operation = self.1.lock().expect("perf operation lock poisoned");
        let target = app
            .state::<AppCoordinator>()
            .snapshot()
            .session
            .session_id
            .map(shell_core::ids::SessionId);
        let mut state = self.0.lock().expect("perf state poisoned");
        if !state.needs_target_refresh(target.as_ref()) {
            return Ok(());
        }
        let level = state.level;
        Self::apply(&mut state, app, backend, level, true)
    }

    /// Serialize both settings entry points through one transaction. `persist`
    /// validates and commits the complete settings change exactly once.
    /// The caller must run off the UI thread because window dispatch can wait.
    pub fn update_settings(
        &self,
        app: &tauri::AppHandle,
        backend: &dyn shell_core::ports::PerfBackend,
        level: shell_core::ports::PerfLevel,
        persist: impl FnOnce() -> Result<dto::Commit, IpcError>,
    ) -> Result<dto::Commit, IpcError> {
        self.transaction(
            level,
            |state, level, active| Self::apply(state, app, backend, level, active),
            persist,
            |enabled| update_perf_window(app, enabled),
        )
    }

    /// Apply a game override or restore global preferences without persisting settings.
    pub fn set_transient_level(
        &self,
        app: &tauri::AppHandle,
        backend: &dyn shell_core::ports::PerfBackend,
        level: shell_core::ports::PerfLevel,
    ) -> Result<(), IpcError> {
        self.transaction(
            level,
            |state, level, active| Self::apply(state, app, backend, level, active),
            || {
                Ok(dto::Commit {
                    rev: app.state::<AppCoordinator>().snapshot().rev,
                })
            },
            |enabled| update_perf_window(app, enabled),
        )
        .map(|_| ())
    }

    fn transaction(
        &self,
        level: shell_core::ports::PerfLevel,
        mut apply: impl FnMut(
            &mut PerfState,
            shell_core::ports::PerfLevel,
            bool,
        ) -> Result<(), IpcError>,
        persist: impl FnOnce() -> Result<dto::Commit, IpcError>,
        mut update_window: impl FnMut(bool) -> Result<(), IpcError>,
    ) -> Result<dto::Commit, IpcError> {
        let _operation = self.1.lock().expect("perf operation lock poisoned");
        let old = {
            let mut state = self.0.lock().expect("perf state poisoned");
            let old = state.level;
            let active = state.active;
            if old != level
                || (active
                    && level != shell_core::ports::PerfLevel::Off
                    && state.subscription.is_none())
            {
                if let Err(error) = apply(&mut state, level, active) {
                    if apply(&mut state, old, active).is_err() {
                        return Err(IpcError {
                            code: shell_core::error::ErrorCode::Io,
                            message:
                                "性能采样启动失败，且未能恢复之前的采样；请关闭性能浮层后重试。"
                                    .into(),
                            retryable: true,
                        });
                    }
                    return Err(error);
                }
            }
            old
        };
        // Window effects may call set_overlay_active, so the state lock must be released.
        let result =
            update_window(level != shell_core::ports::PerfLevel::Off).and_then(|()| persist());
        if result.is_err() {
            let runtime_restore = {
                let mut state = self.0.lock().expect("perf state poisoned");
                let active = state.active;
                if state.level != old {
                    apply(&mut state, old, active)
                } else {
                    Ok(())
                }
            };
            let window_restore = update_window(old != shell_core::ports::PerfLevel::Off);
            runtime_restore?;
            window_restore?;
        }
        result
    }
}

fn update_perf_window(app: &tauri::AppHandle, enabled: bool) -> Result<(), IpcError> {
    crate::window_orchestrator::host::set_perf_overlay(app.clone(), enabled).map_err(|_| {
        shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Io,
            "Cannot update performance overlay",
            true,
        )
        .into()
    })
}

pub fn parse_perf_level(name: &str) -> Result<shell_core::ports::PerfLevel, IpcError> {
    match name {
        "off" => Ok(shell_core::ports::PerfLevel::Off),
        "fps" => Ok(shell_core::ports::PerfLevel::Fps),
        "standard" => Ok(shell_core::ports::PerfLevel::Standard),
        "detail" => Ok(shell_core::ports::PerfLevel::Detail),
        _ => Err(invalid()),
    }
}

fn persist_perf_level(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    level: shell_core::ports::PerfLevel,
) -> Result<dto::Commit, IpcError> {
    let name = match level {
        shell_core::ports::PerfLevel::Off => "off",
        shell_core::ports::PerfLevel::Fps => "fps",
        shell_core::ports::PerfLevel::Standard => "standard",
        shell_core::ports::PerfLevel::Detail => "detail",
    };
    coordinator.commit(
        |state| {
            let changed = state.documents.settings.preferences.perf_overlay != name;
            state.documents.settings.preferences.perf_overlay = name.into();
            Ok(changed)
        },
        |state| {
            save_document(fs, path, &state.documents.settings)?;
            Ok(())
        },
        vec![],
    )
}

#[tauri::command]
pub async fn perf_set_level(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, PerfRuntime>,
    level: shell_core::ports::PerfLevel,
) -> Result<dto::Commit, IpcError> {
    permitted(window.label())?;
    runtime.update_settings(
        window.app_handle(),
        platform.ports.perf.as_ref(),
        level,
        || {
            persist_perf_level(
                &coordinator,
                platform.ports.storage.as_ref(),
                &paths.data_root.join("settings.json"),
                level,
            )
        },
    )
}

fn permitted(label: &str) -> Result<(), IpcError> {
    if matches!(label, "main" | "overlay") {
        Ok(())
    } else {
        Err(denied())
    }
}
fn state_view(s: shell_core::ports::DisplayState) -> dto::DisplayState {
    dto::DisplayState {
        display_id: s.display_id,
        display_key: s.display_key,
        mode_id: s.mode_id,
        hdr_enabled: s.hdr_enabled,
    }
}
fn capabilities(c: shell_core::ports::DisplayCapabilities) -> dto::DisplayCapabilities {
    let p = c.capabilities;
    dto::DisplayCapabilities {
        capabilities: dto::SystemCapabilities {
            hdr_supported: p.hdr_supported,
            hdr_writable: p.hdr_writable,
            vrr_writable: p.vrr_writable,
            audio_output_switchable: p.audio_output_switchable,
            fps_available: p.fps_available,
            reasons: p.reasons,
        },
        displays: c
            .displays
            .into_iter()
            .map(|d| dto::Display {
                id: d.id,
                display_key: d.display_key,
                name: d.name,
                modes: d
                    .modes
                    .into_iter()
                    .map(|m| dto::DisplayMode {
                        id: m.id,
                        width: m.width,
                        height: m.height,
                        refresh_numerator: m.refresh_numerator,
                        refresh_denominator: m.refresh_denominator,
                    })
                    .collect(),
            })
            .collect(),
        current: c.current.into_iter().map(state_view).collect(),
    }
}
#[tauri::command]
pub fn display_list_capabilities(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
) -> Result<dto::Read<dto::DisplayCapabilities>, IpcError> {
    main_only(window.label())?;
    let data = capabilities(platform.ports.system.display_capabilities()?);
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data,
    })
}
#[tauri::command]
pub fn display_apply(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    sessions: State<'_, super::session::SessionRuntime>,
    req: dto::DisplayRequest,
) -> Result<dto::Read<dto::DisplayApplyResult>, IpcError> {
    main_only(window.label())?;
    let _launch = sessions.launch.lock().expect("launch lock poisoned");
    let caps = platform.ports.system.display_capabilities()?;
    let display = caps
        .displays
        .iter()
        .find(|d| d.id == req.display_id)
        .ok_or_else(invalid)?;
    if req
        .mode_id
        .as_ref()
        .is_some_and(|id| !display.modes.iter().any(|m| &m.id == id))
        || (req.hdr.is_some() && !caps.capabilities.hdr_writable)
        || (req.mode_id.is_none() && req.hdr.is_none())
    {
        return Err(invalid());
    }
    let blocked = coordinator.read(|s| {
        s.documents.pending_overrides.as_ref().is_some_and(|a| {
            a.fields.iter().any(|(f, entry)| {
                use game_config::{OverrideField, OverrideValue};
                let same = match &entry.intended {
                    OverrideValue::DisplayMode { display_key, .. }
                    | OverrideValue::Hdr { display_key, .. } => display_key == &display.display_key,
                    _ => false,
                };
                same && ((*f == OverrideField::DisplayMode && req.mode_id.is_some())
                    || (*f == OverrideField::Hdr && req.hdr.is_some()))
            })
        })
    });
    if blocked {
        return Err(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::FileBusy,
            "Display is managed by a game transaction",
            true,
        )
        .into());
    }
    let result = platform
        .ports
        .system
        .apply_display(shell_core::ports::DisplayRequest {
            display_id: req.display_id,
            mode_id: req.mode_id,
            hdr: req.hdr,
        })?;
    let changed = result.original != result.current;
    let commit = coordinator.commit(
        |_| Ok(changed),
        |_| Ok(()),
        if changed {
            vec![dto::InvalidatedDomain::Display]
        } else {
            vec![]
        },
    )?;
    Ok(dto::Read {
        rev: commit.rev,
        data: dto::DisplayApplyResult {
            current: state_view(result.current),
            applied_fields: result
                .applied_fields
                .into_iter()
                .map(|f| match f {
                    shell_core::ports::DisplayField::Mode => dto::DisplayField::Mode,
                    shell_core::ports::DisplayField::Hdr => dto::DisplayField::Hdr,
                })
                .collect(),
        },
    })
}
#[tauri::command]
pub fn audio_list_devices(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
) -> Result<dto::Read<dto::AudioDevicesView>, IpcError> {
    permitted(window.label())?;
    let system = &platform.ports.system;
    let caps = system.capabilities()?;
    let audio = system.audio_state()?;
    let devices: Vec<dto::AudioDevice> = system
        .audio_devices()?
        .into_iter()
        .map(|d| dto::AudioDevice {
            device_id: d.device_id,
            name: d.name,
            is_default: d.is_default,
            available: d.available,
        })
        .collect();
    let output_switchable =
        caps.audio_output_switchable && devices.iter().any(|device| device.available);
    let unavailable_reason = if !caps.audio_output_switchable {
        caps.reasons.get("audio_output_switchable").cloned()
    } else if !output_switchable {
        Some("No active audio output devices are available".into())
    } else {
        None
    };
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data: dto::AudioDevicesView {
            devices,
            output_device_id: audio.output_id,
            scalar: audio.scalar.map(f64::from),
            output_switchable,
            unavailable_reason,
        },
    })
}
#[tauri::command]
pub fn audio_set_output(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    device_id: String,
) -> Result<dto::Commit, IpcError> {
    permitted(window.label())?;
    let _audio_write = AUDIO_WRITE.lock().expect("audio write lock poisoned");
    let system = &platform.ports.system;
    let before = system.audio_state()?;
    let after = system.set_audio_output(&device_id)?;
    let changed = before != after;
    coordinator.commit(
        |_| Ok(changed),
        |_| Ok(()),
        if changed {
            vec![dto::InvalidatedDomain::Audio]
        } else {
            vec![]
        },
    )
}

fn volume_transaction<T>(
    scalar: f32,
    read: impl Fn() -> Result<shell_core::ports::AudioState, IpcError>,
    mut write: impl FnMut(f32) -> Result<shell_core::ports::AudioState, IpcError>,
    commit: impl FnOnce(bool) -> Result<T, IpcError>,
    invalidate: impl FnOnce() -> Result<(), IpcError>,
) -> Result<T, IpcError> {
    let before = read()?;
    let original = before.scalar.ok_or_else(|| {
        IpcError::from(shell_core::error::CoreError::new(
            shell_core::error::ErrorCode::Unsupported,
            "System volume is unavailable",
            false,
        ))
    })?;
    let after = match write(scalar) {
        Ok(after) => after,
        Err(error) => {
            if read().map_or(true, |current| current != before) {
                invalidate()?;
            }
            return Err(error);
        }
    };
    let changed = before != after;
    match commit(changed) {
        Ok(result) => Ok(result),
        Err(error) => {
            if changed {
                let restored = read().is_ok_and(|current| current == after)
                    && write(original).is_ok_and(|actual| actual == before);
                if !restored {
                    invalidate()?;
                }
            }
            Err(error)
        }
    }
}
#[tauri::command]
pub fn audio_set_volume(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    scalar: f64,
    mono: bool,
) -> Result<dto::Commit, IpcError> {
    permitted(window.label())?;
    if !scalar.is_finite() || !(0.0..=1.0).contains(&scalar) {
        return Err(invalid());
    }
    let _audio_write = AUDIO_WRITE.lock().expect("audio write lock poisoned");
    let system = platform.ports.system.as_ref();
    volume_transaction(
        scalar as f32,
        || Ok(system.audio_state()?),
        |value| Ok(system.set_volume(value)?),
        |changed_audio| {
            coordinator.commit(
                |state| {
                    let prefs = &mut state.documents.settings.preferences;
                    let changed = prefs.mono_audio != mono;
                    prefs.mono_audio = mono;
                    Ok(changed || changed_audio)
                },
                |state| {
                    save_document(
                        platform.ports.storage.as_ref(),
                        &paths.data_root.join("settings.json"),
                        &state.documents.settings,
                    )?;
                    Ok(())
                },
                if changed_audio {
                    vec![dto::InvalidatedDomain::Audio]
                } else {
                    vec![]
                },
            )
        },
        || {
            coordinator.commit(
                |_| Ok(true),
                |_| Ok(()),
                vec![dto::InvalidatedDomain::Audio],
            )?;
            Ok(())
        },
    )
}

fn game_config_view(
    config: game_config::GameConfig,
    caps: shell_core::ports::PortResult<shell_core::ports::DisplayCapabilities>,
) -> Result<dto::GameConfigView, IpcError> {
    let mut reasons = std::collections::BTreeMap::new();
    match &caps {
        Ok(caps) => {
            if let Some(display) = &config.display {
                let (_, errors) = game_config::resolve_display(display, caps);
                if !errors.is_empty() {
                    reasons.insert(
                        "display".into(),
                        "保存的显示配置当前不可用，请连接原显示器或重新选择显示模式。".into(),
                    );
                }
            }
        }
        Err(_) => {
            reasons.insert(
                "display".into(),
                "无法查询显示设备；已保留保存的配置，请检查显示器连接后重试。".into(),
            );
        }
    }
    let config = serde_json::from_value(serde_json::to_value(config).map_err(|_| invalid())?)
        .map_err(|_| invalid())?;
    Ok(dto::GameConfigView {
        config,
        unavailable_reasons: reasons,
    })
}

#[tauri::command]
pub fn game_config_get(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    game_id: String,
) -> Result<dto::Read<dto::GameConfigView>, IpcError> {
    main_only(window.label())?;
    let caps = platform.ports.system.display_capabilities();
    coordinator.read(|state| {
        let config = game_config::get_config(&state.documents.catalog, &GameId(game_id))?;
        Ok(dto::Read {
            rev: state.snapshot.rev,
            data: game_config_view(config, caps)?,
        })
    })
}
fn validate_display_change(
    before: &game_config::GameConfig,
    config: &game_config::GameConfig,
    capabilities: impl FnOnce() -> shell_core::ports::PortResult<shell_core::ports::DisplayCapabilities>,
) -> Result<(), IpcError> {
    // Unchanged display intent remains editable even while its hardware is unavailable.
    if before.display != config.display || (!before.auto_apply && config.auto_apply) {
        if let Some(display) = &config.display {
            let caps = capabilities().map_err(|_| IpcError {
                code: shell_core::error::ErrorCode::Io,
                message: "无法验证新的显示配置，请检查显示器连接后重试；原配置未更改。".into(),
                retryable: true,
            })?;
            if !game_config::resolve_display(display, &caps).1.is_empty() {
                return Err(IpcError {
                    code: shell_core::error::ErrorCode::InvalidArgument,
                    message: "所选显示模式或 HDR 当前不可用，请重新选择。".into(),
                    retryable: false,
                });
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn game_config_save(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    game_id: String,
    cfg: dto::GameConfig,
) -> Result<dto::Commit, IpcError> {
    main_only(window.label())?;
    let config: game_config::GameConfig =
        serde_json::from_value(serde_json::to_value(cfg).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
    coordinator.commit(
        |state| {
            let id = GameId(game_id);
            let before = game_config::get_config(&state.documents.catalog, &id)?;
            validate_display_change(&before, &config, || {
                platform.ports.system.display_capabilities()
            })?;
            let changed = before != config;
            game_config::save_config(&mut state.documents.catalog, &id, config)?;
            Ok(changed)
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
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::{
        ids::SessionId,
        ports::{EventSink, PerfBackend, PerfLevel, PerfSample, PortResult, Subscription},
    };
    #[test]
    fn unavailable_display_keeps_saved_config_and_allows_unrelated_edits() {
        let before = game_config::GameConfig {
            display: Some(game_config::DisplayConfig {
                display_key: "original-monitor".into(),
                mode: None,
                hdr: Some(true),
            }),
            launch_arguments: vec!["a b".into()],
            ..Default::default()
        };
        let error = || {
            shell_core::error::CoreError::new(shell_core::error::ErrorCode::Io, "secret path", true)
        };
        let view = game_config_view(before.clone(), Err(error())).unwrap();
        let returned: game_config::GameConfig =
            serde_json::from_value(serde_json::to_value(&view.config).unwrap()).unwrap();
        assert_eq!(returned, before);
        assert!(view.unavailable_reasons.contains_key("display"));
        assert!(!view.unavailable_reasons["display"].contains("secret"));
        let mut after = before.clone();
        after.launch_arguments.push("--new".into());
        validate_display_change(&before, &after, || {
            panic!("unchanged display must not query devices")
        })
        .unwrap();
        after.auto_apply = true;
        assert!(validate_display_change(&before, &after, || Err(error())).is_err());
        after.auto_apply = false;
        after.display.as_mut().unwrap().hdr = Some(false);
        assert!(validate_display_change(&before, &after, || Err(error())).is_err());
        after.display = None;
        validate_display_change(&before, &after, || {
            panic!("clearing does not apply a display mode")
        })
        .unwrap();
    }
    struct Lease(Arc<std::sync::atomic::AtomicUsize>);
    impl Subscription for Lease {}
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    #[derive(Default)]
    struct FakePerf {
        calls: Mutex<Vec<PerfLevel>>,
        drops: Arc<std::sync::atomic::AtomicUsize>,
        failures: Mutex<std::collections::VecDeque<bool>>,
    }
    impl PerfBackend for FakePerf {
        fn set_level(
            &self,
            level: PerfLevel,
            _: Option<&SessionId>,
            _: EventSink<PerfSample>,
        ) -> PortResult<Option<Box<dyn Subscription>>> {
            self.calls.lock().unwrap().push(level);
            if self.failures.lock().unwrap().pop_front().unwrap_or(false) {
                return Err(shell_core::error::CoreError::new(
                    shell_core::error::ErrorCode::Io,
                    "sampler start failed",
                    true,
                ));
            }
            Ok((level != PerfLevel::Off)
                .then(|| Box::new(Lease(self.drops.clone())) as Box<dyn Subscription>))
        }
        fn stop(&self) -> PortResult<()> {
            Ok(())
        }
    }
    #[test]
    fn performance_subscription_follows_visibility_and_discards_old_generation() {
        let runtime = PerfRuntime::new(PerfLevel::Standard);
        let backend = FakePerf::default();
        let mut state = runtime.0.lock().unwrap();
        // The saved non-off preference does not start a sampler while the
        // overlay begins hidden, including during startup recovery.
        assert_eq!(state.level, PerfLevel::Standard);
        assert!(!state.active);
        assert!(state.subscription.is_none());
        assert!(backend.calls.lock().unwrap().is_empty());
        assert_eq!(backend.drops.load(std::sync::atomic::Ordering::SeqCst), 0);
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        let first = state
            .configure(&backend, PerfLevel::Standard, true, None, tx)
            .unwrap();
        assert!(state.active && state.subscription.is_some());
        assert_eq!(state.level, PerfLevel::Standard);
        assert_eq!(*backend.calls.lock().unwrap(), vec![PerfLevel::Standard]);
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        let next = state
            .configure(&backend, PerfLevel::Standard, false, None, tx)
            .unwrap();
        assert!(next > first);
        assert_eq!(
            state.generation.load(std::sync::atomic::Ordering::SeqCst),
            next
        );
        assert!(!state.active && state.subscription.is_none());
        assert_eq!(state.level, PerfLevel::Standard);
        assert_eq!(backend.drops.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            *backend.calls.lock().unwrap(),
            vec![PerfLevel::Standard, PerfLevel::Off]
        );
    }

    #[test]
    fn active_sampler_rebinds_none_to_session_and_back_but_not_same_identity() {
        use shell_core::ids::SessionId;
        let runtime = PerfRuntime::new(PerfLevel::Standard);
        let backend = FakePerf::default();
        let mut state = runtime.0.lock().unwrap();
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        state
            .configure(&backend, PerfLevel::Standard, true, None, tx)
            .unwrap();
        let session = SessionId("game".into());
        assert!(state.needs_target_refresh(Some(&session)));
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        state
            .configure(&backend, PerfLevel::Standard, true, Some(&session), tx)
            .unwrap();
        assert!(!state.needs_target_refresh(Some(&session)));
        assert!(state.needs_target_refresh(None));
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        state
            .configure(&backend, PerfLevel::Standard, true, None, tx)
            .unwrap();
        assert!(!state.needs_target_refresh(None));
        assert_eq!(backend.calls.lock().unwrap().len(), 3);
        state.active = false;
        assert!(!state.needs_target_refresh(Some(&session)));
    }
    #[test]
    fn failed_sampler_switch_restores_previous_subscription() {
        let runtime = PerfRuntime::new(PerfLevel::Standard);
        let backend = FakePerf::default();
        {
            let mut state = runtime.0.lock().unwrap();
            let (tx, _) = std::sync::mpsc::sync_channel(1);
            state
                .configure(&backend, PerfLevel::Standard, true, None, tx)
                .unwrap();
        }
        backend.failures.lock().unwrap().extend([true, false]);
        let persisted = std::cell::Cell::new(false);
        let window_changed = std::cell::Cell::new(false);
        let result = runtime.transaction(
            PerfLevel::Detail,
            |state, level, active| {
                let (tx, _) = std::sync::mpsc::sync_channel(1);
                state
                    .configure(&backend, level, active, None, tx)
                    .map(|_| ())
            },
            || {
                persisted.set(true);
                Ok(dto::Commit { rev: 1 })
            },
            |_| {
                window_changed.set(true);
                Ok(())
            },
        );
        assert!(result.is_err());
        let state = runtime.0.lock().unwrap();
        assert_eq!(state.level, PerfLevel::Standard);
        assert!(state.active && state.subscription.is_some());
        assert_eq!(
            *backend.calls.lock().unwrap(),
            vec![PerfLevel::Standard, PerfLevel::Detail, PerfLevel::Standard]
        );
        assert_eq!(backend.drops.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(!persisted.get() && !window_changed.get());
    }

    #[test]
    fn failed_sampler_recovery_reports_failure_and_can_retry_same_level() {
        let runtime = PerfRuntime::new(PerfLevel::Standard);
        let backend = FakePerf::default();
        {
            let mut state = runtime.0.lock().unwrap();
            let (tx, _) = std::sync::mpsc::sync_channel(1);
            state
                .configure(&backend, PerfLevel::Standard, true, None, tx)
                .unwrap();
        }
        backend.failures.lock().unwrap().extend([true, true]);
        let run = |level| {
            runtime.transaction(
                level,
                |state, level, active| {
                    let (tx, _) = std::sync::mpsc::sync_channel(1);
                    state
                        .configure(&backend, level, active, None, tx)
                        .map(|_| ())
                },
                || Ok(dto::Commit { rev: 0 }),
                |_| Ok(()),
            )
        };
        let error = run(PerfLevel::Detail).unwrap_err();
        assert!(error.message.contains("未能恢复"));
        {
            let state = runtime.0.lock().unwrap();
            assert_eq!(state.level, PerfLevel::Standard);
            assert!(state.active && state.subscription.is_none());
        }
        run(PerfLevel::Standard).unwrap();
        assert!(runtime.0.lock().unwrap().subscription.is_some());
    }

    #[test]
    fn performance_window_failure_does_not_commit_settings() {
        use shell_core::error::{CoreError, ErrorCode};
        let runtime = PerfRuntime::new(PerfLevel::Off);
        let backend = FakePerf::default();
        let called = std::cell::Cell::new(false);
        let result = runtime.transaction(
            PerfLevel::Fps,
            |state, level, active| {
                let (tx, _) = std::sync::mpsc::sync_channel(1);
                state
                    .configure(&backend, level, active, None, tx)
                    .map(|_| ())
            },
            || {
                called.set(true);
                Ok(dto::Commit { rev: 4 })
            },
            |enabled| {
                if enabled {
                    Err(CoreError::new(ErrorCode::Io, "window failed", true).into())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result.unwrap_err().code, ErrorCode::Io);
        assert!(!called.get());
        assert_eq!(runtime.0.lock().unwrap().level, PerfLevel::Off);
    }

    #[test]
    fn shared_settings_transaction_rolls_back_and_releases_state_before_window() {
        use shell_core::error::{CoreError, ErrorCode};
        let runtime = PerfRuntime::new(PerfLevel::Off);
        runtime.0.lock().unwrap().active = true;
        let backend = FakePerf::default();
        let persist_count = std::cell::Cell::new(0);
        let run = |level, fail| {
            runtime.transaction(
                level,
                |state, level, active| {
                    let (tx, _) = std::sync::mpsc::sync_channel(1);
                    state
                        .configure(&backend, level, active, None, tx)
                        .map(|_| ())
                },
                || {
                    persist_count.set(persist_count.get() + 1);
                    if fail {
                        Err(CoreError::new(ErrorCode::Io, "write failed", true).into())
                    } else {
                        Ok(dto::Commit { rev: 7 })
                    }
                },
                |_| {
                    assert!(
                        runtime.0.try_lock().is_ok(),
                        "window callback must not hold the state lock"
                    );
                    Ok(())
                },
            )
        };
        assert!(run(PerfLevel::Standard, true).is_err());
        assert_eq!(runtime.0.lock().unwrap().level, PerfLevel::Off);
        assert_eq!(
            *backend.calls.lock().unwrap(),
            vec![PerfLevel::Standard, PerfLevel::Off]
        );
        assert_eq!(run(PerfLevel::Detail, false).unwrap().rev, 7);
        assert_eq!(runtime.0.lock().unwrap().level, PerfLevel::Detail);
        assert_eq!(persist_count.get(), 2);
    }

    #[test]
    fn audio_volume_failure_rolls_back_or_invalidates_actual_state() {
        use shell_core::{
            error::{CoreError, ErrorCode},
            ports::AudioState,
        };
        let audio = std::cell::RefCell::new(AudioState {
            output_id: Some("speaker".into()),
            scalar: Some(0.4),
        });
        let invalidated = std::cell::Cell::new(false);
        let result: Result<(), IpcError> = volume_transaction(
            0.8,
            || Ok(audio.borrow().clone()),
            |value| {
                audio.borrow_mut().scalar = Some(value);
                Ok(audio.borrow().clone())
            },
            |_| Err(CoreError::new(ErrorCode::Io, "save failed", true).into()),
            || {
                invalidated.set(true);
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(audio.borrow().scalar, Some(0.4));
        assert!(!invalidated.get());
        let result: Result<(), IpcError> = volume_transaction(
            0.8,
            || Ok(audio.borrow().clone()),
            |value| {
                if value == 0.4 {
                    return Err(CoreError::new(ErrorCode::Io, "restore failed", true).into());
                }
                audio.borrow_mut().scalar = Some(value);
                Ok(audio.borrow().clone())
            },
            |_| Err(CoreError::new(ErrorCode::Io, "save failed", true).into()),
            || {
                invalidated.set(true);
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(audio.borrow().scalar, Some(0.8));
        assert!(invalidated.get());
    }

    #[test]
    fn perf_command_persists_once_and_repeating_does_not_increment_revision() {
        use crate::coordinator::{
            project_documents, CoordinatorState, ProjectionInputs, StartupDocuments,
        };
        let root = std::env::temp_dir().join(format!(
            "perf-w34-{}",
            crate::commands::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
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
        let path = root.join("settings.json");
        assert_eq!(
            persist_perf_level(&coordinator, &fs, &path, PerfLevel::Standard)
                .unwrap()
                .rev,
            1
        );
        assert_eq!(
            persist_perf_level(&coordinator, &fs, &path, PerfLevel::Standard)
                .unwrap()
                .rev,
            1
        );
        let loaded = shell_core::storage_io::load_document::<shell_core::settings::StoredSettings>(
            &fs, &path, 1,
        )
        .unwrap();
        let shell_core::storage_io::LoadedDocument::Loaded { value, .. } = loaded else {
            panic!("settings missing")
        };
        assert_eq!(value.preferences.perf_overlay, "standard");
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
