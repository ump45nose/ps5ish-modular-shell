//! UI-thread window policy. Effects must be executed in order on the UI thread.
//! The host owns timers, event delivery, native windows and WebView controllers;
//! it must report TrySuspend completion (including an immediate call failure).
use crate::dto::{NavigationTarget, PresentationMode, WindowKind};
use shell_core::ports::{
    ActionPhase, GamepadAction, InputTarget, SuspendCompletion, VisibleMemoryLevel,
    WebviewLifecycle,
};

pub const SUSPEND_ACK_TIMEOUT_MS: u64 = 150;

pub fn validate_presentation_caller(label: &str) -> Result<(), crate::error::IpcError> {
    if matches!(label, "main" | "overlay") {
        Ok(())
    } else {
        Err(crate::commands::denied())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    SetInputTarget(InputTarget),
    PrepareSuspend {
        window: WindowKind,
        epoch: u64,
    },
    Resume(WindowKind),
    Visibility {
        window: WindowKind,
        visible: bool,
    },
    Memory {
        window: WindowKind,
        low: bool,
    },
    OverlayInteractive(bool),
    TrySuspend {
        window: WindowKind,
        epoch: u64,
    },
    Diagnostic {
        window: WindowKind,
        message: String,
    },
    NavigationRequested {
        nav_id: String,
        target: NavigationTarget,
    },
}

/// Execute only the WebView2 portion of an effect, on the owning UI thread.
/// The caller must surface errors and stop the remaining dependent effects.
pub fn apply_lifecycle_effect(
    lifecycle: &dyn WebviewLifecycle,
    effect: &Effect,
    completion: Box<dyn FnOnce(SuspendCompletion)>,
) -> shell_core::ports::PortResult<()> {
    match *effect {
        Effect::Resume(_) => lifecycle.resume(),
        Effect::Visibility { visible, .. } => lifecycle.set_visible(visible),
        Effect::Memory { low, .. } => lifecycle.set_visible_memory_level(if low {
            VisibleMemoryLevel::Low
        } else {
            VisibleMemoryLevel::Normal
        }),
        Effect::TrySuspend { epoch, .. } => lifecycle.try_suspend(epoch, completion),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRoute {
    Window(WindowKind),
    OpenOverlay,
    Discard,
}

#[derive(Default)]
struct WindowState {
    navigation_ready: bool,
    ready: bool,
    visible: bool,
    low_power: bool,
    awaiting_ack: Option<u64>,
    hidden_for_epoch: Option<u64>,
    in_flight: Option<u64>,
    suspended: bool,
    retried: bool,
    retry_pending: bool,
}

pub struct WindowOrchestrator {
    epoch: u64,
    mode: PresentationMode,
    perf_overlay: bool,
    toast_overlay: bool,
    trophy_overlay: bool,
    celebration_pending: bool,
    celebration_return: Option<PresentationMode>,
    last_base_mode: PresentationMode,
    capture_mask: Option<(u64, u64)>,
    next_capture: u64,
    sleeping: bool,
    main: WindowState,
    overlay: WindowState,
    pending_navigation: Option<(String, NavigationTarget)>,
    next_navigation: u64,
}
impl Default for WindowOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}
impl WindowOrchestrator {
    pub fn new() -> Self {
        Self {
            epoch: 0,
            mode: PresentationMode::Lobby,
            perf_overlay: false,
            toast_overlay: false,
            trophy_overlay: false,
            celebration_pending: false,
            celebration_return: None,
            last_base_mode: PresentationMode::Lobby,
            capture_mask: None,
            next_capture: 0,
            sleeping: false,
            main: WindowState {
                visible: true,
                ..Default::default()
            },
            overlay: WindowState::default(),
            pending_navigation: None,
            next_navigation: 0,
        }
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn mode(&self) -> PresentationMode {
        self.mode
    }
    fn state(&mut self, window: WindowKind) -> &mut WindowState {
        match window {
            WindowKind::Main => &mut self.main,
            WindowKind::Overlay => &mut self.overlay,
        }
    }
    fn visible_target(&self, window: WindowKind) -> bool {
        if self.sleeping {
            return false;
        }
        match window {
            WindowKind::Main => self.mode == PresentationMode::Lobby,
            WindowKind::Overlay => {
                self.capture_mask.is_none()
                    && (self.celebration_return.is_some()
                        || self.celebration_pending
                        || self.mode == PresentationMode::OverlayInteractive
                        || self.toast_overlay
                        || (self.mode == PresentationMode::GameForeground
                            && (self.perf_overlay || self.trophy_overlay)))
            }
        }
    }
    pub fn set_mode(
        &mut self,
        mode: PresentationMode,
        game_running: bool,
    ) -> Result<Vec<Effect>, &'static str> {
        if self.sleeping {
            return Err("Window is preparing for sleep");
        }
        if mode == PresentationMode::GameForeground && !game_running {
            return Err("No running game");
        }
        self.celebration_return = None;
        self.celebration_pending = false;
        if mode != PresentationMode::OverlayInteractive {
            self.last_base_mode = mode;
        }
        self.mode = mode;
        Ok(self.transition())
    }
    pub fn begin_celebration(&mut self) -> Vec<Effect> {
        self.celebration_pending = false;
        if self.celebration_return.is_none() {
            self.celebration_return = Some(self.last_base_mode);
        }
        self.transition()
    }
    pub fn set_celebration_pending(&mut self, active: bool) -> Vec<Effect> {
        if self.celebration_pending == active {
            return Vec::new();
        }
        let visible = self.visible_target(WindowKind::Overlay);
        self.celebration_pending = active;
        if visible == self.visible_target(WindowKind::Overlay) {
            Vec::new()
        } else {
            self.transition()
        }
    }
    pub fn dismiss_celebration(&mut self) -> Option<(PresentationMode, Vec<Effect>)> {
        let mode = self.celebration_return.take()?;
        self.mode = mode;
        Some((mode, self.transition()))
    }
    pub fn begin_capture(&mut self) -> Result<(u64, Vec<Effect>), &'static str> {
        if self.capture_mask.is_some() || self.sleeping {
            return Err("Window capture is unavailable");
        }
        self.next_capture = self
            .next_capture
            .checked_add(1)
            .expect("capture token exhausted");
        let token = self.next_capture;
        self.capture_mask = Some((token, 0));
        let effects = self.transition();
        self.capture_mask = Some((token, self.epoch));
        Ok((token, effects))
    }
    pub fn end_capture(&mut self, token: u64) -> Option<(bool, Vec<Effect>)> {
        let (current_token, epoch) = self.capture_mask?;
        if current_token != token {
            return None;
        }
        let focus = epoch == self.epoch
            && (self.mode == PresentationMode::OverlayInteractive
                || self.celebration_return.is_some());
        self.capture_mask = None;
        Some((focus, self.transition()))
    }
    pub fn set_sleeping(&mut self, sleeping: bool) -> Vec<Effect> {
        self.sleeping = sleeping;
        self.transition()
    }
    pub fn set_perf_overlay(&mut self, active: bool) -> Vec<Effect> {
        if self.perf_overlay == active {
            return Vec::new();
        }
        let was_visible = self.visible_target(WindowKind::Overlay);
        self.perf_overlay = active;
        if was_visible == self.visible_target(WindowKind::Overlay) {
            Vec::new()
        } else {
            self.transition()
        }
    }
    pub fn set_toast_overlay(&mut self, active: bool) -> Vec<Effect> {
        if self.toast_overlay == active {
            return Vec::new();
        }
        let was_visible = self.visible_target(WindowKind::Overlay);
        self.toast_overlay = active;
        if was_visible == self.visible_target(WindowKind::Overlay) {
            Vec::new()
        } else {
            self.transition()
        }
    }
    pub fn set_trophy_overlay(&mut self, active: bool) -> Vec<Effect> {
        if self.trophy_overlay == active {
            return Vec::new();
        }
        let was_visible = self.visible_target(WindowKind::Overlay);
        self.trophy_overlay = active;
        if was_visible == self.visible_target(WindowKind::Overlay) {
            Vec::new()
        } else {
            self.transition()
        }
    }
    pub fn trophy_target(&self) -> WindowKind {
        if self.mode == PresentationMode::Lobby && self.celebration_return.is_none() {
            WindowKind::Main
        } else {
            WindowKind::Overlay
        }
    }
    fn transition(&mut self) -> Vec<Effect> {
        self.epoch = self.epoch.checked_add(1).expect("window epoch exhausted");
        let epoch = self.epoch;
        let mut effects = vec![Effect::SetInputTarget(
            if self.sleeping || self.capture_mask.is_some() {
                InputTarget::GameOnly
            } else if self.celebration_return.is_some() {
                InputTarget::Overlay
            } else {
                match self.mode {
                    PresentationMode::Lobby => InputTarget::Main,
                    PresentationMode::GameForeground => InputTarget::GameOnly,
                    PresentationMode::OverlayInteractive => InputTarget::Overlay,
                }
            },
        )];
        for window in [WindowKind::Main, WindowKind::Overlay] {
            let visible = self.visible_target(window);
            let low = window == WindowKind::Overlay
                && visible
                && self.mode != PresentationMode::OverlayInteractive
                && self.celebration_return.is_none();
            let interactive = self.mode == PresentationMode::OverlayInteractive
                || self.celebration_return.is_some();
            let state = self.state(window);
            state.retried = false;
            state.retry_pending = false;
            if visible {
                if !state.visible || state.suspended || state.in_flight.is_some() {
                    state.ready = false;
                }
                state.awaiting_ack = None;
                state.hidden_for_epoch = None;
                if state.low_power && !low {
                    effects.push(Effect::Memory { window, low: false });
                    state.low_power = false;
                }
                // Resume is required even while an older TrySuspend is in flight.
                effects.push(Effect::Resume(window));
                state.suspended = false;
                if window == WindowKind::Overlay {
                    effects.push(Effect::OverlayInteractive(interactive));
                }
                effects.push(Effect::Visibility {
                    window,
                    visible: true,
                });
                state.visible = true;
                if low && !state.low_power {
                    effects.push(Effect::Memory { window, low: true });
                    state.low_power = true;
                }
            } else {
                if state.low_power {
                    effects.push(Effect::Memory { window, low: false });
                    state.low_power = false;
                }
                state.awaiting_ack = Some(epoch);
                state.hidden_for_epoch = None;
                effects.push(Effect::PrepareSuspend { window, epoch });
            }
        }
        effects
    }
    /// Call for either the matching acknowledgement or the 150 ms timeout.
    pub fn suspend_ack(&mut self, window: WindowKind, epoch: u64) -> Vec<Effect> {
        if epoch != self.epoch || self.visible_target(window) {
            return Vec::new();
        }
        let state = self.state(window);
        if state.awaiting_ack != Some(epoch) {
            return Vec::new();
        }
        state.awaiting_ack = None;
        state.hidden_for_epoch = Some(epoch);
        state.visible = false;
        let mut effects = vec![Effect::Visibility {
            window,
            visible: false,
        }];
        if state.navigation_ready && state.in_flight.is_none() && !state.suspended {
            state.in_flight = Some(epoch);
            effects.push(Effect::TrySuspend { window, epoch });
        }
        effects
    }
    pub fn navigation_started(&mut self, window: WindowKind) {
        let state = self.state(window);
        state.navigation_ready = false;
        state.ready = false;
    }
    pub fn navigation_completed(&mut self, window: WindowKind) -> Vec<Effect> {
        let epoch = self.epoch;
        let visible = self.visible_target(window);
        let state = self.state(window);
        state.navigation_ready = true;
        if !visible
            && state.hidden_for_epoch == Some(epoch)
            && state.in_flight.is_none()
            && !state.suspended
        {
            if state.retry_pending {
                state.retried = true;
                state.retry_pending = false;
            }
            state.in_flight = Some(epoch);
            return vec![Effect::TrySuspend { window, epoch }];
        }
        Vec::new()
    }
    pub fn suspend_completed(
        &mut self,
        window: WindowKind,
        result: SuspendCompletion,
    ) -> Vec<Effect> {
        let epoch = self.epoch;
        let visible = self.visible_target(window);
        let state = self.state(window);
        if state.in_flight != Some(result.epoch) {
            return Vec::new();
        }
        state.in_flight = None;
        let mut effects = Vec::new();
        if result.hresult < 0 || !result.success {
            effects.push(Effect::Diagnostic {
                window,
                message: format!(
                    "TrySuspend failed: HRESULT 0x{:08X}, success={}",
                    result.hresult as u32, result.success
                ),
            });
        }
        if visible || state.awaiting_ack.is_some() {
            // A stale operation may have suspended after Resume, before the new hide ACK.
            state.suspended = false;
            effects.push(Effect::Resume(window));
        } else {
            state.suspended = result.hresult >= 0 && result.success;
            if !state.suspended
                && !state.retried
                && state.navigation_ready
                && state.hidden_for_epoch == Some(epoch)
            {
                state.retried = true;
                state.in_flight = Some(epoch);
                effects.push(Effect::TrySuspend { window, epoch });
            } else if !state.suspended && !state.retried {
                state.retry_pending = true;
            }
        }
        effects
    }
    pub fn queue_navigation(&mut self, target: NavigationTarget) -> Vec<Effect> {
        self.next_navigation = self
            .next_navigation
            .checked_add(1)
            .expect("navigation id exhausted");
        self.pending_navigation = Some((format!("nav-{}", self.next_navigation), target));
        self.deliver_navigation()
    }
    pub fn window_ready(&mut self, window: WindowKind) -> Vec<Effect> {
        self.state(window).ready = true;
        if window == WindowKind::Main {
            self.deliver_navigation()
        } else {
            Vec::new()
        }
    }
    fn deliver_navigation(&mut self) -> Vec<Effect> {
        if self.mode == PresentationMode::Lobby && self.main.visible && self.main.ready {
            if let Some((nav_id, target)) = self.pending_navigation.take() {
                return vec![Effect::NavigationRequested { nav_id, target }];
            }
        }
        Vec::new()
    }
    pub fn route_action(&self, action: GamepadAction, phase: ActionPhase) -> InputRoute {
        if self.sleeping || self.capture_mask.is_some() {
            return InputRoute::Discard;
        }
        if self.celebration_return.is_some() {
            return InputRoute::Window(WindowKind::Overlay);
        }
        match self.mode {
            PresentationMode::Lobby
                if action == GamepadAction::Home && phase == ActionPhase::Press =>
            {
                InputRoute::OpenOverlay
            }
            PresentationMode::Lobby => InputRoute::Window(WindowKind::Main),
            PresentationMode::OverlayInteractive => InputRoute::Window(WindowKind::Overlay),
            PresentationMode::GameForeground
                if action == GamepadAction::Home && phase == ActionPhase::Press =>
            {
                InputRoute::OpenOverlay
            }
            PresentationMode::GameForeground => InputRoute::Discard,
        }
    }
}

// WebView2 controllers are apartment-bound and are never placed in Tauri managed state.
pub mod host {
    use super::*;
    use crate::{coordinator::AppCoordinator, dto::Commit, error::IpcError};
    use shell_core::{error::ErrorCode, ports::GamepadActionEvent};
    use shell_win::{
        platform::WinPlatform, webview_suspend::WebView2Lifecycle, window::WinWindowPlatform,
    };
    use std::{
        cell::RefCell,
        sync::{
            atomic::{AtomicU8, Ordering},
            mpsc, Arc, OnceLock,
        },
        time::Duration,
    };
    use tauri::{Emitter, Manager};

    #[derive(Default)]
    struct UiRuntime {
        policy: WindowOrchestrator,
        main: Option<WebView2Lifecycle>,
        overlay: Option<WebView2Lifecycle>,
        started: bool,
        failure: Option<String>,
        leases: Vec<DisplayLease>,
        next_lease: u64,
        sleep_generation: u64,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DisplayKind {
        Toast,
        Trophy,
        Celebration,
    }
    struct DisplayLease {
        id: String,
        token: u64,
        kind: DisplayKind,
        payload: serde_json::Value,
        delivered: bool,
        delivered_to: Option<WindowKind>,
    }
    thread_local! { static UI: RefCell<UiRuntime> = RefCell::new(UiRuntime::default()); }
    static UI_THREAD: OnceLock<u32> = OnceLock::new();
    const UI_UPDATE_TIMEOUT: Duration = Duration::from_secs(2);

    fn dispatch_and_wait<T: Send + 'static>(
        on_ui: bool,
        dispatch: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), String>,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        timeout: Duration,
    ) -> Result<T, String> {
        if on_ui {
            return work();
        }
        let (tx, rx) = mpsc::sync_channel(1);
        // A timed-out request that has not started must not run later.
        let state = Arc::new(AtomicU8::new(0));
        let queued = state.clone();
        dispatch(Box::new(move || {
            if queued
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let _ = tx.send(work());
            }
        }))?;
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("Window thread stopped".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if state
                    .compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
                {
                    Err("Window update timed out before execution".into())
                } else {
                    Err("Window update timed out while executing; outcome unknown".into())
                }
            }
        }
    }
    fn label(window: WindowKind) -> &'static str {
        match window {
            WindowKind::Main => "main",
            WindowKind::Overlay => "overlay",
        }
    }
    fn kind(label: &str) -> Option<WindowKind> {
        match label {
            "main" => Some(WindowKind::Main),
            "overlay" => Some(WindowKind::Overlay),
            _ => None,
        }
    }
    fn failure(message: impl Into<String>) -> IpcError {
        IpcError {
            code: ErrorCode::Io,
            message: message.into(),
            retryable: true,
        }
    }
    fn diagnostic(app: &tauri::AppHandle, message: &str) {
        eprintln!("Window operation failed: {message}");
        let _ = app.emit(
            "window:diagnostic",
            serde_json::json!({ "message": message }),
        );
    }
    fn execute(
        app: &tauri::AppHandle,
        ui: &mut UiRuntime,
        effects: Vec<Effect>,
    ) -> Result<(), String> {
        for effect in effects {
            match effect {
                Effect::SetInputTarget(target) => app
                    .state::<Arc<WinPlatform>>()
                    .ports
                    .gamepad
                    .set_input_target(target)
                    .map_err(|e| e.to_string())?,
                Effect::PrepareSuspend { window, epoch } => {
                    let target = app
                        .get_webview_window(label(window))
                        .ok_or("Window missing")?;
                    target
                        .emit(
                            "window:prepare_suspend",
                            serde_json::json!({ "epoch": epoch }),
                        )
                        .map_err(|e| e.to_string())?;
                    let app = app.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(SUSPEND_ACK_TIMEOUT_MS));
                        dispatch_ack(app, window, epoch);
                    });
                }
                Effect::OverlayInteractive(interactive) => {
                    let window = app.get_webview_window("overlay").ok_or("Overlay missing")?;
                    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
                    use shell_core::ports::WindowPlatform;
                    WinWindowPlatform::new(hwnd)
                        .and_then(|w| w.set_overlay_interactive(interactive))
                        .map_err(|e| e.to_string())?;
                }
                Effect::Diagnostic { message, .. } => diagnostic(app, &message),
                Effect::NavigationRequested { nav_id, target } => {
                    app.get_webview_window("main")
                        .ok_or("Main window missing")?
                        .emit(
                            "navigation:requested",
                            serde_json::json!({ "navId": nav_id, "target": target }),
                        )
                        .map_err(|e| e.to_string())?;
                }
                ref effect @ (Effect::Resume(_)
                | Effect::Visibility { .. }
                | Effect::Memory { .. }
                | Effect::TrySuspend { .. }) => {
                    let window = match *effect {
                        Effect::Resume(w)
                        | Effect::Visibility { window: w, .. }
                        | Effect::Memory { window: w, .. }
                        | Effect::TrySuspend { window: w, .. } => w,
                        _ => unreachable!(),
                    };
                    let lifecycle = match window {
                        WindowKind::Main => ui.main.as_ref(),
                        WindowKind::Overlay => ui.overlay.as_ref(),
                    }
                    .ok_or("WebView controller not ready")?;
                    let callback_app = app.clone();
                    let callback =
                        Box::new(move |result| dispatch_completion(callback_app, window, result));
                    if let Err(error) = apply_lifecycle_effect(lifecycle, effect, callback) {
                        if let Effect::TrySuspend { epoch, .. } = *effect {
                            // Release the slot and let the bounded retry path handle call failure.
                            diagnostic(app, &error.to_string());
                            dispatch_completion(
                                app.clone(),
                                window,
                                SuspendCompletion {
                                    epoch,
                                    hresult: -1,
                                    success: false,
                                },
                            );
                            continue;
                        }
                        return Err(error.to_string());
                    }
                    if let Effect::Visibility { visible, .. } = *effect {
                        let target = app
                            .get_webview_window(label(window))
                            .ok_or("Window missing")?;
                        if visible {
                            target.show().map_err(|e| e.to_string())?;
                        } else {
                            target.hide().map_err(|e| e.to_string())?;
                        }
                        if window == WindowKind::Overlay {
                            app.state::<crate::commands::system::PerfRuntime>()
                                .set_overlay_active(
                                    app,
                                    app.state::<Arc<WinPlatform>>().ports.perf.as_ref(),
                                    visible,
                                )
                                .map_err(|error| error.message)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn run_effects(app: &tauri::AppHandle, ui: &mut UiRuntime, effects: Vec<Effect>) {
        if let Err(error) = execute(app, ui, effects) {
            fail_runtime(app, ui, error);
        }
    }
    fn fail_runtime(app: &tauri::AppHandle, ui: &mut UiRuntime, error: String) {
        if ui.failure.is_none() {
            diagnostic(app, &error);
            let message = format!("Window control failed. Restart the console.\n{error}");
            std::thread::spawn(move || crate::show_startup_error(&message));
            ui.failure = Some(error);
        }
    }
    fn dispatch_ack(app: tauri::AppHandle, window: WindowKind, epoch: u64) {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || {
            UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                let effects = ui.policy.suspend_ack(window, epoch);
                run_effects(&handle, &mut ui, effects);
            })
        }) {
            diagnostic(&app, &error.to_string());
        }
    }
    fn dispatch_completion(app: tauri::AppHandle, window: WindowKind, result: SuspendCompletion) {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || {
            UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                let effects = ui.policy.suspend_completed(window, result);
                run_effects(&handle, &mut ui, effects);
            })
        }) {
            diagnostic(&app, &error.to_string());
        }
    }
    fn running(app: &tauri::AppHandle) -> bool {
        app.state::<AppCoordinator>().snapshot().session.lifecycle
            == crate::dto::SessionLifecycle::Running
    }
    fn change_mode(
        app: &tauri::AppHandle,
        ui: &mut UiRuntime,
        mode: PresentationMode,
    ) -> Result<Commit, IpcError> {
        if let Some(error) = &ui.failure {
            return Err(failure(format!(
                "Window control failed; restart required: {error}"
            )));
        }
        if !ui.started {
            return Err(failure("Window controllers are not ready"));
        }
        if ui.policy.sleeping {
            return Err(failure("Window is preparing for sleep"));
        }
        if mode == PresentationMode::GameForeground && !running(app) {
            return Err(IpcError {
                code: ErrorCode::InvalidArgument,
                message: "No running game".into(),
                retryable: false,
            });
        }
        if mode == PresentationMode::GameForeground {
            let session = app.state::<AppCoordinator>().snapshot().session;
            let id = session
                .session_id
                .ok_or_else(|| failure("Running game has no session identity"))?;
            let result = app
                .state::<Arc<WinPlatform>>()
                .ports
                .sessions
                .focus(&shell_core::ids::SessionId(id));
            if !matches!(result, Ok(shell_core::ports::FocusResult::Focused)) {
                return Err(failure("Switch back to the running game manually"));
            }
        }
        let effects = ui.policy.set_mode(mode, running(app)).map_err(failure)?;
        ui.leases
            .retain(|lease| lease.kind != DisplayKind::Celebration);
        if let Err(error) = execute(app, ui, effects) {
            fail_runtime(app, ui, error.clone());
            return Err(failure(format!("Window transition failed: {error}")));
        }
        if mode == PresentationMode::Lobby {
            let main = app
                .get_webview_window("main")
                .ok_or_else(|| failure("Main window missing"))?;
            main.unminimize()
                .and_then(|_| main.set_focus())
                .map_err(|e| failure(e.to_string()))?;
        } else if mode == PresentationMode::OverlayInteractive {
            app.get_webview_window("overlay")
                .ok_or_else(|| failure("Overlay missing"))?
                .set_focus()
                .map_err(|e| failure(e.to_string()))?;
        }
        let commit = app.state::<AppCoordinator>().commit(
            |state| {
                state.snapshot.presentation_mode = mode;
                Ok(false)
            },
            |_| Ok(()),
            vec![],
        )?;
        deliver_display_intents(app, ui).map_err(failure)?;
        Ok(commit)
    }
    fn schedule_mode(app: tauri::AppHandle, mode: PresentationMode) -> Result<Commit, IpcError> {
        let (tx, rx) = mpsc::sync_channel(1);
        let handle = app.clone();
        app.run_on_main_thread(move || {
            let result = UI.with(|ui| change_mode(&handle, &mut ui.borrow_mut(), mode));
            let _ = tx.send(result);
        })
        .map_err(|e| failure(e.to_string()))?;
        rx.recv().map_err(|_| failure("Window thread stopped"))?
    }
    #[tauri::command]
    pub async fn presentation_set_mode(
        app: tauri::AppHandle,
        window: tauri::WebviewWindow,
        mode: PresentationMode,
    ) -> Result<Commit, IpcError> {
        validate_presentation_caller(window.label())?;
        schedule_mode(app, mode)
    }
    #[tauri::command]
    pub async fn presentation_dismiss_celebration(
        app: tauri::AppHandle,
        window: tauri::WebviewWindow,
    ) -> Result<Commit, IpcError> {
        validate_presentation_caller(window.label())?;
        with_ui(app, |app, ui| {
            finish_celebration(app, ui).map_err(|error| error.message)
        })
        .map_err(failure)
    }
    #[tauri::command]
    pub async fn debug_toggle_fullscreen(window: tauri::WebviewWindow) -> Result<(), IpcError> {
        if !cfg!(debug_assertions) || window.label() != "main" {
            return Err(IpcError {
                code: ErrorCode::AccessDenied,
                message: "Debug fullscreen is unavailable".into(),
                retryable: false,
            });
        }
        let fullscreen = window.is_fullscreen().map_err(|e| failure(e.to_string()))?;
        window
            .set_fullscreen(!fullscreen)
            .map_err(|e| failure(e.to_string()))
    }
    #[tauri::command]
    pub fn window_suspend_ack(
        app: tauri::AppHandle,
        window: tauri::WebviewWindow,
        epoch: u64,
    ) -> Result<Commit, IpcError> {
        let window = kind(window.label()).ok_or_else(|| failure("Unknown window"))?;
        dispatch_ack(app.clone(), window, epoch);
        Ok(Commit {
            rev: app.state::<AppCoordinator>().snapshot().rev,
        })
    }
    #[tauri::command]
    pub fn window_ready_ack(
        app: tauri::AppHandle,
        caller: tauri::WebviewWindow,
        window: WindowKind,
    ) -> Result<Commit, IpcError> {
        if kind(caller.label()) != Some(window) {
            return Err(IpcError {
                code: ErrorCode::AccessDenied,
                message: "Window identity mismatch".into(),
                retryable: false,
            });
        }
        let handle = app.clone();
        app.run_on_main_thread(move || {
            UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                let effects = ui.policy.window_ready(window);
                if checked_effects(&handle, &mut ui, effects).is_err() {
                    return;
                }
                if let Err(error) = deliver_display_intents(&handle, &mut ui) {
                    fail_runtime(&handle, &mut ui, error);
                }
            })
        })
        .map_err(|e| failure(e.to_string()))?;
        Ok(Commit {
            rev: app.state::<AppCoordinator>().snapshot().rev,
        })
    }
    pub fn request_navigation(
        app: tauri::AppHandle,
        target: NavigationTarget,
    ) -> Result<Commit, IpcError> {
        let (tx, rx) = mpsc::sync_channel(1);
        let handle = app.clone();
        app.run_on_main_thread(move || {
            let result = UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                let commit = change_mode(&handle, &mut ui, PresentationMode::Lobby)?;
                let effects = ui.policy.queue_navigation(target);
                execute(&handle, &mut ui, effects).map_err(failure)?;
                Ok(commit)
            });
            let _ = tx.send(result);
        })
        .map_err(|e| failure(e.to_string()))?;
        rx.recv().map_err(|_| failure("Window thread stopped"))?
    }
    pub fn initialize(app: &tauri::AppHandle) -> Result<(), String> {
        let thread_id = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        if *UI_THREAD.get_or_init(|| thread_id) != thread_id {
            return Err("Window initialization is not on the UI thread".into());
        }
        let perf_enabled = app
            .state::<AppCoordinator>()
            .snapshot()
            .settings
            .preferences
            .perf_overlay
            != "off";
        UI.with(|ui| {
            ui.borrow_mut().policy.set_perf_overlay(perf_enabled);
        });
        for window in [WindowKind::Main, WindowKind::Overlay] {
            let target = app
                .get_webview_window(label(window))
                .ok_or("Window missing")?;
            let handle = app.clone();
            target
                .with_webview(
                    move |webview| match WebView2Lifecycle::new(webview.controller()) {
                        Ok(lifecycle) => UI.with(|ui| {
                            let mut ui = ui.borrow_mut();
                            match window {
                                WindowKind::Main => ui.main = Some(lifecycle),
                                WindowKind::Overlay => ui.overlay = Some(lifecycle),
                            }
                            if !ui.started && ui.main.is_some() && ui.overlay.is_some() {
                                ui.started = true;
                                let effects = ui
                                    .policy
                                    .set_mode(PresentationMode::Lobby, false)
                                    .expect("lobby is valid");
                                run_effects(&handle, &mut ui, effects);
                            }
                        }),
                        Err(error) => UI.with(|ui| {
                            fail_runtime(&handle, &mut ui.borrow_mut(), error.to_string());
                        }),
                    },
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn update_passive_overlay(
        app: tauri::AppHandle,
        perf: bool,
        active: bool,
    ) -> Result<(), String> {
        let owner = UI_THREAD.get().ok_or("Window controllers are not ready")?;
        let on_ui = *owner == unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let handle = app.clone();
        dispatch_and_wait(
            on_ui,
            |job| app.run_on_main_thread(job).map_err(|e| e.to_string()),
            move || {
                UI.with(|ui| {
                    let mut ui = ui
                        .try_borrow_mut()
                        .map_err(|_| "Window update is already in progress".to_string())?;
                    if let Some(error) = &ui.failure {
                        return Err(format!("Window control failed; restart required: {error}"));
                    }
                    if !ui.started {
                        return Err("Window controllers are not ready".into());
                    }
                    let effects = if perf {
                        ui.policy.set_perf_overlay(active)
                    } else {
                        ui.policy.set_toast_overlay(active)
                    };
                    if let Err(error) = execute(&handle, &mut ui, effects) {
                        fail_runtime(&handle, &mut ui, error.clone());
                        return Err(error);
                    }
                    Ok(())
                })
            },
            UI_UPDATE_TIMEOUT,
        )
    }
    pub fn set_perf_overlay(app: tauri::AppHandle, active: bool) -> Result<(), String> {
        update_passive_overlay(app, true, active)
    }
    pub fn set_toast_overlay(app: tauri::AppHandle, active: bool) -> Result<(), String> {
        update_passive_overlay(app, false, active)
    }
    fn with_ui<T: Send + 'static>(
        app: tauri::AppHandle,
        work: impl FnOnce(&tauri::AppHandle, &mut UiRuntime) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let owner = UI_THREAD.get().ok_or("Window controllers are not ready")?;
        let on_ui = *owner == unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let handle = app.clone();
        dispatch_and_wait(
            on_ui,
            |job| app.run_on_main_thread(job).map_err(|e| e.to_string()),
            move || {
                UI.with(|ui| {
                    let mut ui = ui
                        .try_borrow_mut()
                        .map_err(|_| "Window update is already in progress".to_string())?;
                    if let Some(error) = &ui.failure {
                        return Err(format!("Window control failed; restart required: {error}"));
                    }
                    if !ui.started {
                        return Err("Window controllers are not ready".into());
                    }
                    work(&handle, &mut ui)
                })
            },
            UI_UPDATE_TIMEOUT,
        )
    }
    fn checked_effects(
        app: &tauri::AppHandle,
        ui: &mut UiRuntime,
        effects: Vec<Effect>,
    ) -> Result<(), String> {
        if let Err(error) = execute(app, ui, effects) {
            fail_runtime(app, ui, error.clone());
            return Err(error);
        }
        Ok(())
    }
    fn finish_celebration(app: &tauri::AppHandle, ui: &mut UiRuntime) -> Result<Commit, IpcError> {
        let Some(mut mode) = ui.policy.celebration_return else {
            return Ok(Commit {
                rev: app.state::<AppCoordinator>().snapshot().rev,
            });
        };
        if mode == PresentationMode::GameForeground && !running(app) {
            mode = PresentationMode::Lobby;
        }
        match change_mode(app, ui, mode) {
            Err(error) if mode == PresentationMode::GameForeground && ui.failure.is_none() => {
                if let Err(fallback) = change_mode(app, ui, PresentationMode::Lobby) {
                    diagnostic(app, &fallback.message);
                }
                Err(error)
            }
            result => result,
        }
    }
    fn display_allowed(
        kind: DisplayKind,
        payload: &serde_json::Value,
        preferences: &shell_core::settings::Preferences,
        game_active: bool,
    ) -> bool {
        let notice_kind = match kind {
            DisplayKind::Toast => payload
                .get("notice")
                .and_then(|notice| notice.get("kind"))
                .and_then(|kind| serde_json::from_value(kind.clone()).ok()),
            DisplayKind::Trophy | DisplayKind::Celebration => {
                Some(shell_core::notifications::NoticeKind::Trophy)
            }
        };
        notice_kind.is_some_and(|kind| {
            shell_core::notifications::toast_policy(preferences, kind, game_active)
        }) && (kind != DisplayKind::Celebration || preferences.platinum_celebrate)
    }
    fn allowed_now(app: &tauri::AppHandle, kind: DisplayKind, payload: &serde_json::Value) -> bool {
        app.state::<AppCoordinator>().read(|state| {
            display_allowed(
                kind,
                payload,
                &state.documents.settings.preferences,
                state.snapshot.session.session_id.is_some(),
            )
        })
    }
    fn discard_suppressed(app: &tauri::AppHandle, ui: &mut UiRuntime) -> Result<(), String> {
        ui.leases.retain(|lease| {
            if lease.delivered {
                return lease.delivered_to.is_some();
            }
            allowed_now(app, lease.kind, &lease.payload)
        });
        let toast = ui
            .leases
            .iter()
            .any(|lease| lease.kind == DisplayKind::Toast);
        let effects = ui.policy.set_toast_overlay(toast);
        checked_effects(app, ui, effects)?;
        sync_trophy_overlay(app, ui)?;
        let celebration = ui
            .leases
            .iter()
            .any(|lease| lease.kind == DisplayKind::Celebration);
        if !celebration && ui.policy.celebration_return.is_some() {
            finish_celebration(app, ui).map_err(|error| error.message)?;
        } else {
            let effects = ui
                .policy
                .set_celebration_pending(celebration && ui.policy.celebration_return.is_none());
            checked_effects(app, ui, effects)?;
        }
        Ok(())
    }
    fn deliver_display_intents(app: &tauri::AppHandle, ui: &mut UiRuntime) -> Result<(), String> {
        discard_suppressed(app, ui)?;
        let waiting_celebration = ui
            .leases
            .iter()
            .find(|lease| lease.kind == DisplayKind::Celebration && !lease.delivered);
        if let Some(lease) = waiting_celebration {
            if ui.policy.overlay.ready
                && ui.policy.overlay.visible
                && ui.policy.visible_target(WindowKind::Overlay)
                && allowed_now(app, lease.kind, &lease.payload)
            {
                if ui.policy.celebration_return.is_none() {
                    let effects = ui.policy.begin_celebration();
                    checked_effects(app, ui, effects)?;
                }
                let still_allowed = ui.leases.iter().any(|lease| {
                    lease.kind == DisplayKind::Celebration
                        && !lease.delivered
                        && allowed_now(app, lease.kind, &lease.payload)
                });
                if !still_allowed {
                    discard_suppressed(app, ui)?;
                } else if ui.policy.overlay.ready {
                    let focus = app
                        .get_webview_window("overlay")
                        .ok_or("Overlay missing".to_string())
                        .and_then(|window| window.set_focus().map_err(|e| e.to_string()));
                    if let Err(error) = focus {
                        if let Err(restore) = finish_celebration(app, ui) {
                            diagnostic(app, &restore.message);
                        }
                        return Err(error);
                    }
                }
            }
        }
        let trophy_target = ui.policy.trophy_target();
        for window in [WindowKind::Main, WindowKind::Overlay] {
            let state = match window {
                WindowKind::Main => &ui.policy.main,
                WindowKind::Overlay => &ui.policy.overlay,
            };
            if !state.ready || !state.visible || !ui.policy.visible_target(window) {
                continue;
            }
            let target = app
                .get_webview_window(label(window))
                .ok_or("Window missing")?;
            deliver_leases(
                &mut ui.leases,
                window,
                trophy_target,
                true,
                ui.policy.celebration_return.is_some(),
                |kind, payload| allowed_now(app, kind, payload),
                |event, payload| target.emit(event, payload).map_err(|e| e.to_string()),
            )?;
        }
        discard_suppressed(app, ui)
    }
    fn sync_trophy_overlay(app: &tauri::AppHandle, ui: &mut UiRuntime) -> Result<(), String> {
        let active = ui.leases.iter().any(|lease| {
            lease.kind == DisplayKind::Trophy
                && (!lease.delivered || lease.delivered_to == Some(WindowKind::Overlay))
        });
        let effects = ui.policy.set_trophy_overlay(active);
        checked_effects(app, ui, effects)
    }
    fn deliver_leases(
        leases: &mut [DisplayLease],
        window: WindowKind,
        trophy_target: WindowKind,
        ready: bool,
        celebration_active: bool,
        mut allowed: impl FnMut(DisplayKind, &serde_json::Value) -> bool,
        mut emit: impl FnMut(&str, &serde_json::Value) -> Result<(), String>,
    ) -> Result<(), String> {
        if !ready {
            return Ok(());
        }
        for lease in leases {
            let target = if lease.kind == DisplayKind::Trophy {
                trophy_target
            } else {
                WindowKind::Overlay
            };
            if !lease.delivered
                && target == window
                && (lease.kind != DisplayKind::Celebration || celebration_active)
            {
                if !allowed(lease.kind, &lease.payload) {
                    lease.delivered = true;
                    continue;
                }
                let event = match lease.kind {
                    DisplayKind::Toast => "notifications:pushed",
                    DisplayKind::Trophy | DisplayKind::Celebration => "trophies:unlocked",
                };
                emit(event, &lease.payload)?;
                lease.delivered = true;
                lease.delivered_to = Some(window);
            }
        }
        Ok(())
    }
    fn queue_display_intent(
        app: tauri::AppHandle,
        id: String,
        payload: serde_json::Value,
        kind: DisplayKind,
        duration_ms: u64,
    ) -> Result<(), String> {
        if id.is_empty() || !(1..=12_000).contains(&duration_ms) {
            return Err("Invalid display lease".into());
        }
        with_ui(app, move |app, ui| {
            if ui.policy.sleeping {
                return Err("Window is preparing for sleep".into());
            }
            if !allowed_now(app, kind, &payload) {
                return Ok(());
            }
            if ui
                .leases
                .iter()
                .any(|lease| lease.kind == kind && lease.id == id)
            {
                return Ok(());
            }
            if ui.leases.len() >= 32
                || (kind == DisplayKind::Celebration
                    && ui
                        .leases
                        .iter()
                        .any(|lease| lease.kind == DisplayKind::Celebration))
            {
                return Err("Display lease capacity reached".into());
            }
            let effects = match kind {
                DisplayKind::Toast => ui.policy.set_toast_overlay(true),
                DisplayKind::Trophy => ui.policy.set_trophy_overlay(true),
                DisplayKind::Celebration => ui.policy.set_celebration_pending(true),
            };
            checked_effects(app, ui, effects)?;
            ui.next_lease = ui
                .next_lease
                .checked_add(1)
                .ok_or("Display lease exhausted")?;
            let token = ui.next_lease;
            ui.leases.push(DisplayLease {
                id,
                token,
                kind,
                payload,
                delivered: false,
                delivered_to: None,
            });
            let timer_app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(duration_ms));
                let error_app = timer_app.clone();
                if let Err(error) = with_ui(timer_app, move |app, ui| {
                    let Some(index) = ui.leases.iter().position(|lease| lease.token == token)
                    else {
                        return Ok(());
                    };
                    let expired = ui.leases.remove(index);
                    match expired.kind {
                        DisplayKind::Toast
                            if !ui
                                .leases
                                .iter()
                                .any(|lease| lease.kind == DisplayKind::Toast) =>
                        {
                            let effects = ui.policy.set_toast_overlay(false);
                            checked_effects(app, ui, effects)?;
                        }
                        DisplayKind::Celebration => {
                            if ui.policy.celebration_return.is_some() {
                                finish_celebration(app, ui).map_err(|error| error.message)?;
                            } else {
                                let effects = ui.policy.set_celebration_pending(false);
                                checked_effects(app, ui, effects)?;
                            }
                        }
                        DisplayKind::Trophy => {
                            sync_trophy_overlay(app, ui)?;
                        }
                        _ => {}
                    }
                    Ok(())
                }) {
                    diagnostic(&error_app, &error);
                }
            });
            deliver_display_intents(app, ui)
        })
    }
    /// Queue a persisted, allowed Toast for the overlay; the caller supplies its event payload.
    pub fn show_toast(
        app: tauri::AppHandle,
        id: String,
        payload: serde_json::Value,
        duration_ms: u64,
    ) -> Result<(), String> {
        queue_display_intent(app, id, payload, DisplayKind::Toast, duration_ms)
    }
    /// Queue a non-platinum trophy delta for the current display target.
    pub fn show_trophy(
        app: tauri::AppHandle,
        id: String,
        payload: serde_json::Value,
    ) -> Result<(), String> {
        queue_display_intent(app, id, payload, DisplayKind::Trophy, 5_000)
    }
    /// Drop pending intents that no longer satisfy the current preferences or session.
    pub fn reconcile_display_preferences(app: tauri::AppHandle) -> Result<(), String> {
        with_ui(app, discard_suppressed)
    }
    /// Queue a permitted platinum event and restore the previous base mode after 11 seconds.
    pub fn show_celebration(
        app: tauri::AppHandle,
        id: String,
        payload: serde_json::Value,
    ) -> Result<(), String> {
        queue_display_intent(app, id, payload, DisplayKind::Celebration, 11_000)
    }
    /// Hide the overlay, wait for DWM composition, and return a token for restoration.
    pub fn begin_capture_mask(app: tauri::AppHandle) -> Result<u64, String> {
        let started = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let marker = started.clone();
        let result = with_ui(app.clone(), move |app, ui| {
            let (token, effects) = ui.policy.begin_capture().map_err(str::to_string)?;
            marker.store(token, Ordering::SeqCst);
            let epoch = ui.policy.epoch();
            let result = (|| {
                checked_effects(app, ui, vec![Effect::OverlayInteractive(false)])?;
                checked_effects(app, ui, effects)?;
                let hide = ui.policy.suspend_ack(WindowKind::Overlay, epoch);
                checked_effects(app, ui, hide)?;
                unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.map_err(|e| e.to_string())?;
                Ok(token)
            })();
            if result.is_err() {
                if let Some((_, effects)) = ui.policy.end_capture(token) {
                    let _ = checked_effects(app, ui, effects);
                }
            }
            result
        });
        if result.is_err() {
            // If execution timed out after starting, restore its exact mask once the UI
            // thread is available; a later capture has a different token.
            let handle = app.clone();
            if let Err(error) = app.run_on_main_thread(move || {
                let token = started.load(Ordering::SeqCst);
                if token == 0 {
                    return;
                }
                UI.with(|ui| {
                    let mut ui = ui.borrow_mut();
                    if let Some((_, effects)) = ui.policy.end_capture(token) {
                        run_effects(&handle, &mut ui, effects);
                    }
                });
            }) {
                diagnostic(&app, &error.to_string());
            }
        }
        result
    }
    /// Restore the current intent; an intervening transition prevents focus restoration.
    pub fn end_capture_mask(app: tauri::AppHandle, token: u64) -> Result<(), String> {
        with_ui(app, move |app, ui| {
            let (focus, effects) = ui.policy.end_capture(token).ok_or("Stale capture token")?;
            checked_effects(app, ui, effects)?;
            if focus {
                app.get_webview_window("overlay")
                    .ok_or("Overlay missing")?
                    .set_focus()
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }
    pub fn page_load(app: &tauri::AppHandle, window: &str, finished: bool) {
        let Some(window) = kind(window) else {
            return;
        };
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || {
            UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                if finished {
                    let effects = ui.policy.navigation_completed(window);
                    run_effects(&handle, &mut ui, effects);
                } else {
                    ui.policy.navigation_started(window);
                }
            })
        }) {
            diagnostic(app, &error.to_string());
        }
    }
    /// Called from a worker before invoking OS sleep; the UI thread must remain free for ACKs.
    pub fn prepare_for_sleep(app: tauri::AppHandle) -> Result<(), String> {
        if UI_THREAD.get().is_some_and(|id| {
            *id == unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
        }) {
            return Err("Sleep preparation must run outside the UI thread".into());
        }
        let started = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let marker = started.clone();
        let result = (|| {
            let epoch = with_ui(app.clone(), move |app, ui| {
                if ui.policy.sleeping {
                    return Err("Sleep preparation already active".into());
                }
                ui.sleep_generation = ui
                    .sleep_generation
                    .checked_add(1)
                    .ok_or("Sleep generation exhausted")?;
                marker.store(ui.sleep_generation, Ordering::SeqCst);
                ui.leases.clear();
                ui.policy.toast_overlay = false;
                ui.policy.trophy_overlay = false;
                ui.policy.celebration_pending = false;
                ui.policy.celebration_return = None;
                let effects = ui.policy.set_sleeping(true);
                let epoch = ui.policy.epoch();
                checked_effects(app, ui, effects)?;
                Ok(epoch)
            })?;
            std::thread::sleep(Duration::from_millis(SUSPEND_ACK_TIMEOUT_MS));
            with_ui(app.clone(), move |app, ui| {
                if !ui.policy.sleeping || ui.policy.epoch() != epoch {
                    return Err("Sleep window state changed during preparation".into());
                }
                for window in [WindowKind::Main, WindowKind::Overlay] {
                    let effects = ui.policy.suspend_ack(window, epoch);
                    checked_effects(app, ui, effects)?;
                }
                Ok(())
            })
        })();
        if result.is_err() {
            let handle = app.clone();
            if let Err(error) = app.run_on_main_thread(move || {
                let generation = started.load(Ordering::SeqCst);
                UI.with(|ui| {
                    let mut ui = ui.borrow_mut();
                    if generation != 0 && generation == ui.sleep_generation && ui.policy.sleeping {
                        let effects = ui.policy.set_sleeping(false);
                        run_effects(&handle, &mut ui, effects);
                    }
                });
            }) {
                diagnostic(&app, &error.to_string());
            }
        }
        result
    }
    pub fn resume_from_sleep(app: tauri::AppHandle) {
        let result = {
            let platform = app.state::<Arc<WinPlatform>>();
            let devices = platform
                .ports
                .gamepad
                .devices()
                .map_err(|_| "Unable to refresh controllers".to_string())
                .and_then(crate::device_views);
            let online = crate::network_online();
            if let Err(error) = &devices {
                diagnostic(&app, error);
            }
            if let Err(error) = &online {
                diagnostic(&app, error);
            }
            if let Err(error) = app.state::<AppCoordinator>().commit(
                |state| {
                    if let Ok(devices) = devices {
                        state.snapshot.controllers = devices;
                    }
                    if let Ok(online) = online {
                        state.snapshot.online = online;
                    }
                    Ok(false)
                },
                |_| Ok(()),
                vec![],
            ) {
                diagnostic(&app, &error.message);
            }
            with_ui(app.clone(), |app, ui| {
                ui.policy.sleeping = false;
                change_mode(app, ui, PresentationMode::Lobby).map_err(|error| error.message)
            })
        };
        match result {
            Ok(commit) => {
                let _ = app.emit("power:resumed", commit);
            }
            Err(error) => diagnostic(&app, &error),
        }
    }
    pub fn wake(app: tauri::AppHandle) {
        if let Err(error) = schedule_mode(app.clone(), PresentationMode::Lobby) {
            diagnostic(&app, &error.message);
        }
    }
    pub struct GlobalHotkeys {
        thread_id: u32,
    }
    impl Drop for GlobalHotkeys {
        fn drop(&mut self) {
            use windows::Win32::{
                Foundation::{LPARAM, WPARAM},
                UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT},
            };
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
    pub fn register_hotkeys(app: tauri::AppHandle) -> Result<(GlobalHotkeys, Vec<String>), String> {
        use windows::Win32::{
            System::Threading::GetCurrentThreadId,
            UI::{
                Input::KeyboardAndMouse::{
                    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_HOME,
                },
                WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
            },
        };
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let thread_id = unsafe { GetCurrentThreadId() };
            let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            let mut errors = Vec::new();
            if let Err(error) = unsafe { RegisterHotKey(None, 1, modifiers, u32::from(b'P')) } {
                errors.push(format!("Ctrl+Alt+P hotkey registration failed: {error}"));
            }
            if let Err(error) = unsafe { RegisterHotKey(None, 2, modifiers, u32::from(VK_HOME.0)) }
            {
                errors.push(format!("Ctrl+Alt+Home hotkey registration failed: {error}"));
            }
            if tx.send((thread_id, errors)).is_err() {
                let _ = unsafe { UnregisterHotKey(None, 1) };
                let _ = unsafe { UnregisterHotKey(None, 2) };
                return;
            }
            let mut message = MSG::default();
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                if message.message == WM_HOTKEY && (message.wParam.0 == 1 || message.wParam.0 == 2)
                {
                    if let Err(error) =
                        schedule_mode(app.clone(), PresentationMode::OverlayInteractive)
                    {
                        diagnostic(&app, &error.message);
                    }
                }
            }
            let _ = unsafe { UnregisterHotKey(None, 1) };
            let _ = unsafe { UnregisterHotKey(None, 2) };
        });
        rx.recv()
            .map_err(|_| "Hotkey worker failed to start".to_string())
            .map(|(thread_id, errors)| (GlobalHotkeys { thread_id }, errors))
    }

    pub fn action(app: &tauri::AppHandle, event: GamepadActionEvent) {
        let handle = app.clone();
        if let Err(error) = app.run_on_main_thread(move || {
            UI.with(|ui| {
                let mut ui = ui.borrow_mut();
                match ui.policy.route_action(event.action, event.phase) {
                    InputRoute::Window(window) => {
                        if let Ok(mut value) = serde_json::to_value(event) {
                            value["rev"] =
                                serde_json::json!(handle.state::<AppCoordinator>().snapshot().rev);
                            if let Some(target) = handle.get_webview_window(label(window)) {
                                let _ = target.emit("gamepad:action", value);
                            }
                        }
                    }
                    InputRoute::OpenOverlay => {
                        if let Err(error) =
                            change_mode(&handle, &mut ui, PresentationMode::OverlayInteractive)
                        {
                            diagnostic(&handle, &error.message);
                        }
                    }
                    InputRoute::Discard => {}
                }
            })
        }) {
            diagnostic(app, &error.to_string());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::AtomicBool;

        #[test]
        fn intents_wait_for_ready_and_are_delivered_once() {
            let mut leases = vec![
                DisplayLease {
                    id: "notice-1".into(),
                    token: 1,
                    kind: DisplayKind::Toast,
                    payload: serde_json::json!({"rev": 2}),
                    delivered: false,
                    delivered_to: None,
                },
                DisplayLease {
                    id: "platinum-1".into(),
                    token: 2,
                    kind: DisplayKind::Celebration,
                    payload: serde_json::json!({"rev": 3}),
                    delivered: false,
                    delivered_to: None,
                },
                DisplayLease {
                    id: "trophy-1".into(),
                    token: 3,
                    kind: DisplayKind::Trophy,
                    payload: serde_json::json!({"rev": 4}),
                    delivered: false,
                    delivered_to: None,
                },
            ];
            let mut events = Vec::new();
            deliver_leases(
                &mut leases,
                WindowKind::Main,
                WindowKind::Main,
                false,
                true,
                |_, _| true,
                |name, _| {
                    events.push(name.to_owned());
                    Ok(())
                },
            )
            .unwrap();
            assert!(events.is_empty());
            deliver_leases(
                &mut leases,
                WindowKind::Main,
                WindowKind::Main,
                true,
                true,
                |_, _| true,
                |name, _| {
                    events.push(name.to_owned());
                    Ok(())
                },
            )
            .unwrap();
            deliver_leases(
                &mut leases,
                WindowKind::Overlay,
                WindowKind::Main,
                true,
                true,
                |_, _| true,
                |name, _| {
                    events.push(name.to_owned());
                    Ok(())
                },
            )
            .unwrap();
            deliver_leases(
                &mut leases,
                WindowKind::Overlay,
                WindowKind::Overlay,
                true,
                true,
                |_, _| true,
                |name, _| {
                    events.push(name.to_owned());
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                events,
                [
                    "trophies:unlocked",
                    "notifications:pushed",
                    "trophies:unlocked"
                ]
            );
            assert_eq!(leases[2].delivered_to, Some(WindowKind::Main));
        }
        #[test]
        fn pending_trophy_follows_the_current_target_without_duplication() {
            let mut leases = vec![DisplayLease {
                id: "t".into(),
                token: 1,
                kind: DisplayKind::Trophy,
                payload: serde_json::json!({"platinum": false}),
                delivered: false,
                delivered_to: None,
            }];
            let mut count = 0;
            deliver_leases(
                &mut leases,
                WindowKind::Main,
                WindowKind::Main,
                false,
                true,
                |_, _| true,
                |_, _| {
                    count += 1;
                    Ok(())
                },
            )
            .unwrap();
            deliver_leases(
                &mut leases,
                WindowKind::Overlay,
                WindowKind::Overlay,
                true,
                true,
                |_, _| true,
                |name, _| {
                    assert_eq!(name, "trophies:unlocked");
                    count += 1;
                    Ok(())
                },
            )
            .unwrap();
            deliver_leases(
                &mut leases,
                WindowKind::Main,
                WindowKind::Main,
                true,
                true,
                |_, _| true,
                |_, _| {
                    count += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(count, 1);
            assert_eq!(leases[0].delivered_to, Some(WindowKind::Overlay));
        }

        #[test]
        fn delayed_intents_recheck_preferences_and_current_session_at_delivery() {
            let mut prefs = shell_core::settings::Preferences::default();
            let notice = serde_json::json!({"notice": {"kind": "trophy"}});
            let payload = serde_json::json!({"platinum": true});
            for kind in [
                DisplayKind::Toast,
                DisplayKind::Trophy,
                DisplayKind::Celebration,
            ] {
                let data = if kind == DisplayKind::Toast {
                    &notice
                } else {
                    &payload
                };
                assert!(display_allowed(kind, data, &prefs, false));
            }
            let mut leases: Vec<_> = [
                DisplayKind::Toast,
                DisplayKind::Trophy,
                DisplayKind::Celebration,
            ]
            .into_iter()
            .enumerate()
            .map(|(i, kind)| DisplayLease {
                id: i.to_string(),
                token: i as u64,
                kind,
                payload: if kind == DisplayKind::Toast {
                    notice.clone()
                } else {
                    payload.clone()
                },
                delivered: false,
                delivered_to: None,
            })
            .collect();
            // DND is enabled after enqueue; starting a session makes it effective.
            prefs.dnd = true;
            let mut emitted = 0;
            deliver_leases(
                &mut leases,
                WindowKind::Overlay,
                WindowKind::Overlay,
                true,
                true,
                |kind, value| display_allowed(kind, value, &prefs, true),
                |_, _| {
                    emitted += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(emitted, 0);
            assert!(leases
                .iter()
                .all(|lease| lease.delivered && lease.delivered_to.is_none()));
            assert!(display_allowed(
                DisplayKind::Trophy,
                &payload,
                &prefs,
                false
            ));
            prefs.dnd = false;
            prefs.notify_trophy = false;
            assert!(!display_allowed(DisplayKind::Toast, &notice, &prefs, false));
            assert!(!display_allowed(
                DisplayKind::Trophy,
                &payload,
                &prefs,
                false
            ));
            prefs.notify_trophy = true;
            prefs.platinum_celebrate = false;
            assert!(!display_allowed(
                DisplayKind::Celebration,
                &payload,
                &prefs,
                false
            ));
            assert!(display_allowed(
                DisplayKind::Trophy,
                &payload,
                &prefs,
                false
            ));
            prefs.notify_download = false;
            assert!(!display_allowed(
                DisplayKind::Toast,
                &serde_json::json!({"notice":{"kind":"download"}}),
                &prefs,
                false
            ));
        }

        #[test]
        fn window_update_returns_ui_execution_result_and_runs_inline_on_ui() {
            let error = dispatch_and_wait(
                true,
                |_| panic!("UI thread must not enqueue and wait on itself"),
                || Err::<(), _>("visibility failed".into()),
                Duration::from_millis(50),
            )
            .unwrap_err();
            assert_eq!(error, "visibility failed");
            let error = dispatch_and_wait(
                false,
                |job| {
                    std::thread::spawn(job);
                    Ok(())
                },
                || Err::<(), _>("sampler failed".into()),
                Duration::from_secs(1),
            )
            .unwrap_err();
            assert_eq!(error, "sampler failed");
        }

        #[test]
        fn timed_out_queued_window_update_cannot_run_later() {
            let (destination, queued) = mpsc::channel();
            let ran = Arc::new(AtomicBool::new(false));
            let flag = ran.clone();
            let error = dispatch_and_wait(
                false,
                move |job| {
                    destination.send(job).unwrap();
                    Ok(())
                },
                move || {
                    flag.store(true, Ordering::SeqCst);
                    Ok(())
                },
                Duration::from_millis(10),
            )
            .unwrap_err();
            assert_eq!(error, "Window update timed out before execution");
            queued.recv().unwrap()();
            assert!(!ran.load(Ordering::SeqCst));
        }
    }
}

pub use host::{
    action as handle_gamepad_action, initialize as initialize_windows, page_load,
    presentation_set_mode, resume_from_sleep, wake as wake_main, window_ready_ack,
    window_suspend_ack,
};
