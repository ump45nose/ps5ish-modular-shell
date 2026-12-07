use modular_shell_console::{
    dto::{PresentationMode, WindowKind},
    window_orchestrator::{Effect, InputRoute, WindowOrchestrator},
};
use shell_core::ports::{ActionPhase, GamepadAction, SuspendCompletion};

fn has(e: &[Effect], want: Effect) -> bool {
    e.contains(&want)
}

#[test]
fn late_suspend_is_resumed_again_after_return_to_lobby() {
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.navigation_completed(WindowKind::Overlay);
    let e = p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    assert!(has(
        &e,
        Effect::PrepareSuspend {
            window: WindowKind::Main,
            epoch
        }
    ));
    let e = p.suspend_ack(WindowKind::Main, epoch);
    assert!(has(
        &e,
        Effect::TrySuspend {
            window: WindowKind::Main,
            epoch
        }
    ));
    let e = p.set_mode(PresentationMode::Lobby, true).unwrap();
    assert!(has(&e, Effect::Resume(WindowKind::Main)));
    let e = p.suspend_completed(
        WindowKind::Main,
        SuspendCompletion {
            epoch,
            hresult: 0,
            success: true,
        },
    );
    assert!(has(&e, Effect::Resume(WindowKind::Main)));
}

#[test]
fn stale_ack_and_navigation_rebuild_do_not_suspend_visible_window() {
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    p.navigation_started(WindowKind::Main);
    p.set_mode(PresentationMode::Lobby, true).unwrap();
    assert!(p.suspend_ack(WindowKind::Main, epoch).is_empty());
    assert!(!p
        .navigation_completed(WindowKind::Main)
        .iter()
        .any(|e| matches!(e, Effect::TrySuspend { .. })));
}

#[test]
fn hidden_windows_wait_for_ack_and_navigation_before_suspending() {
    let mut p = WindowOrchestrator::new();
    let e = p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    for window in [WindowKind::Main, WindowKind::Overlay] {
        assert!(has(&e, Effect::PrepareSuspend { window, epoch }));
        assert!(!p
            .suspend_ack(window, epoch)
            .iter()
            .any(|e| matches!(e, Effect::TrySuspend { .. })));
        assert!(has(
            &p.navigation_completed(window),
            Effect::TrySuspend { window, epoch }
        ));
    }
}

#[test]
fn failed_suspend_reports_and_retries_only_once() {
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    p.suspend_ack(WindowKind::Main, epoch);
    let failed = SuspendCompletion {
        epoch,
        hresult: 0,
        success: false,
    };
    let e = p.suspend_completed(WindowKind::Main, failed);
    assert!(e.iter().any(|e| matches!(e, Effect::Diagnostic { .. })));
    assert!(has(
        &e,
        Effect::TrySuspend {
            window: WindowKind::Main,
            epoch
        }
    ));
    assert!(!p
        .suspend_completed(WindowKind::Main, failed)
        .iter()
        .any(|e| matches!(e, Effect::TrySuspend { .. })));
}

#[test]
fn input_goes_to_one_window_or_wakes_overlay() {
    let mut p = WindowOrchestrator::new();
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Window(WindowKind::Main)
    );
    assert_eq!(
        p.route_action(GamepadAction::Home, ActionPhase::Press),
        InputRoute::OpenOverlay
    );
    assert!(p.set_mode(PresentationMode::GameForeground, false).is_err());
    let e = p.set_mode(PresentationMode::GameForeground, true).unwrap();
    assert!(has(
        &e,
        Effect::SetInputTarget(shell_core::ports::InputTarget::GameOnly)
    ));
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Discard
    );
    assert_eq!(
        p.route_action(GamepadAction::Home, ActionPhase::Press),
        InputRoute::OpenOverlay
    );
    assert_eq!(
        p.route_action(GamepadAction::Home, ActionPhase::Release),
        InputRoute::Discard
    );
    p.set_mode(PresentationMode::OverlayInteractive, true)
        .unwrap();
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Window(WindowKind::Overlay)
    );
}

#[test]
fn passive_overlay_is_low_power_and_interactive_mode_restores_normal() {
    let mut p = WindowOrchestrator::new();
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let e = p.set_perf_overlay(true);
    assert!(has(&e, Effect::OverlayInteractive(false)));
    assert!(has(
        &e,
        Effect::Memory {
            window: WindowKind::Overlay,
            low: true
        }
    ));
    let e = p
        .set_mode(PresentationMode::OverlayInteractive, true)
        .unwrap();
    assert!(has(
        &e,
        Effect::Memory {
            window: WindowKind::Overlay,
            low: false
        }
    ));
    assert!(has(&e, Effect::OverlayInteractive(true)));
    assert!(!p.set_perf_overlay(false).iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));
}

#[test]
fn lifecycle_adapter_resumes_after_delayed_native_completion() {
    use modular_shell_console::window_orchestrator::apply_lifecycle_effect;
    use shell_core::ports::{PortResult, VisibleMemoryLevel, WebviewLifecycle};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    type Callback = Box<dyn FnOnce(SuspendCompletion)>;
    struct Native {
        suspended: Cell<bool>,
        callback: RefCell<Option<Callback>>,
    }
    impl WebviewLifecycle for Native {
        fn set_visible(&self, _: bool) -> PortResult<()> {
            Ok(())
        }
        fn try_suspend(&self, _: u64, callback: Callback) -> PortResult<()> {
            *self.callback.borrow_mut() = Some(callback);
            Ok(())
        }
        fn resume(&self) -> PortResult<()> {
            self.suspended.set(false);
            Ok(())
        }
        fn set_visible_memory_level(&self, _: VisibleMemoryLevel) -> PortResult<()> {
            Ok(())
        }
    }
    let native = Native {
        suspended: Cell::new(false),
        callback: RefCell::new(None),
    };
    let result = Rc::new(RefCell::new(None));
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    for effect in p.suspend_ack(WindowKind::Main, epoch) {
        let result = result.clone();
        apply_lifecycle_effect(
            &native,
            &effect,
            Box::new(move |r| *result.borrow_mut() = Some(r)),
        )
        .unwrap();
    }
    for effect in p.set_mode(PresentationMode::Lobby, true).unwrap() {
        if effect == Effect::Resume(WindowKind::Main) {
            apply_lifecycle_effect(&native, &effect, Box::new(|_| {})).unwrap();
        }
    }
    native.suspended.set(true);
    native.callback.borrow_mut().take().unwrap()(SuspendCompletion {
        epoch,
        hresult: 0,
        success: true,
    });
    for effect in p.suspend_completed(WindowKind::Main, result.borrow_mut().take().unwrap()) {
        apply_lifecycle_effect(&native, &effect, Box::new(|_| {})).unwrap();
    }
    assert!(!native.suspended.get());
}

#[test]
fn delayed_old_suspend_during_new_hide_wait_is_resumed_until_ack() {
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let old = p.epoch();
    p.suspend_ack(WindowKind::Main, old);
    p.set_mode(PresentationMode::Lobby, true).unwrap();
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let current = p.epoch();
    let effects = p.suspend_completed(
        WindowKind::Main,
        SuspendCompletion {
            epoch: old,
            hresult: 0,
            success: true,
        },
    );
    assert!(has(&effects, Effect::Resume(WindowKind::Main)));
    assert!(has(
        &p.suspend_ack(WindowKind::Main, current),
        Effect::TrySuspend {
            window: WindowKind::Main,
            epoch: current
        }
    ));
}

#[test]
fn navigation_rebuild_failure_gets_only_one_deferred_retry() {
    let mut p = WindowOrchestrator::new();
    p.navigation_completed(WindowKind::Main);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    let epoch = p.epoch();
    p.suspend_ack(WindowKind::Main, epoch);
    p.navigation_started(WindowKind::Main);
    let failed = SuspendCompletion {
        epoch,
        hresult: -1,
        success: false,
    };
    assert!(!p
        .suspend_completed(WindowKind::Main, failed)
        .iter()
        .any(|e| matches!(e, Effect::TrySuspend { .. })));
    assert!(has(
        &p.navigation_completed(WindowKind::Main),
        Effect::TrySuspend {
            window: WindowKind::Main,
            epoch
        }
    ));
    assert!(!p
        .suspend_completed(WindowKind::Main, failed)
        .iter()
        .any(|e| matches!(e, Effect::TrySuspend { .. })));
}

#[test]
fn navigation_waits_for_restored_main_snapshot_ack_and_is_delivered_once() {
    use modular_shell_console::dto::{NavigationTarget, Screen};
    let mut p = WindowOrchestrator::new();
    p.window_ready(WindowKind::Main);
    p.set_mode(PresentationMode::OverlayInteractive, false)
        .unwrap();
    let epoch = p.epoch();
    p.suspend_ack(WindowKind::Main, epoch);
    let target = NavigationTarget {
        screen: Screen::Library,
        game_id: None,
    };
    assert!(p.queue_navigation(target.clone()).is_empty());
    p.set_mode(PresentationMode::Lobby, false).unwrap();
    assert!(p.window_ready(WindowKind::Overlay).is_empty());
    let effects = p.window_ready(WindowKind::Main);
    assert!(
        matches!(&effects[..], [Effect::NavigationRequested { target: t, .. }] if *t == target)
    );
    assert!(p.window_ready(WindowKind::Main).is_empty());
}

#[test]
fn leaving_visible_low_power_restores_normal_before_resume() {
    let mut p = WindowOrchestrator::new();
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    p.set_perf_overlay(true);
    let effects = p
        .set_mode(PresentationMode::OverlayInteractive, true)
        .unwrap();
    let normal = effects
        .iter()
        .position(|e| {
            *e == Effect::Memory {
                window: WindowKind::Overlay,
                low: false,
            }
        })
        .unwrap();
    let resume = effects
        .iter()
        .position(|e| *e == Effect::Resume(WindowKind::Overlay))
        .unwrap();
    assert!(normal < resume);
}

#[test]
fn presentation_mode_rejects_unknown_window_labels() {
    use modular_shell_console::window_orchestrator::validate_presentation_caller;
    use shell_core::error::ErrorCode;
    assert!(validate_presentation_caller("main").is_ok());
    assert!(validate_presentation_caller("overlay").is_ok());
    assert_eq!(
        validate_presentation_caller("other").unwrap_err().code,
        ErrorCode::AccessDenied
    );
}

#[test]
fn passive_overlay_combines_perf_and_toast_without_hiding_interactive_overlay() {
    let mut p = WindowOrchestrator::new();
    assert!(p.set_perf_overlay(true).is_empty()); // Performance does not wake Lobby.
    let lobby_toast = p.set_toast_overlay(true);
    assert!(has(&lobby_toast, Effect::OverlayInteractive(false)));
    assert!(p.set_toast_overlay(false).iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));

    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    assert!(p.set_toast_overlay(true).is_empty()); // Already visible for performance.
    assert!(p.set_perf_overlay(false).is_empty()); // Toast still holds visibility.
    assert!(p.set_toast_overlay(false).iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));

    p.set_mode(PresentationMode::OverlayInteractive, true)
        .unwrap();
    assert!(p.set_toast_overlay(true).is_empty());
    assert!(p.set_toast_overlay(false).is_empty());
    assert_eq!(p.mode(), PresentationMode::OverlayInteractive);
}

#[test]
fn celebration_preserves_base_visibility_and_restores_the_previous_mode() {
    let mut p = WindowOrchestrator::new();
    let effects = p.begin_celebration();
    assert!(has(&effects, Effect::OverlayInteractive(true)));
    assert!(has(
        &effects,
        Effect::Visibility {
            window: WindowKind::Main,
            visible: true
        }
    ));
    assert_eq!(
        p.route_action(GamepadAction::Back, ActionPhase::Press),
        InputRoute::Window(WindowKind::Overlay)
    );
    let (mode, _) = p.dismiss_celebration().unwrap();
    assert_eq!(mode, PresentationMode::Lobby);
    p.set_mode(PresentationMode::GameForeground, true).unwrap();
    p.set_mode(PresentationMode::OverlayInteractive, true)
        .unwrap();
    p.begin_celebration();
    assert_eq!(
        p.dismiss_celebration().unwrap().0,
        PresentationMode::GameForeground
    );
}

#[test]
fn pending_celebration_resumes_passively_without_taking_input() {
    let mut p = WindowOrchestrator::new();
    let effects = p.set_celebration_pending(true);
    assert!(has(&effects, Effect::OverlayInteractive(false)));
    assert!(!has(&effects, Effect::OverlayInteractive(true)));
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Window(WindowKind::Main)
    );
    let effects = p.set_celebration_pending(false);
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));
}

#[test]
fn capture_mask_restores_only_current_intent_and_does_not_refocus_after_transition() {
    let mut p = WindowOrchestrator::new();
    p.set_mode(PresentationMode::OverlayInteractive, false)
        .unwrap();
    let (token, effects) = p.begin_capture().unwrap();
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Discard
    );
    assert!(p.begin_capture().is_err());
    p.set_mode(PresentationMode::Lobby, false).unwrap();
    let (focus, effects) = p.end_capture(token).unwrap();
    assert!(!focus);
    assert!(!effects.contains(&Effect::Visibility {
        window: WindowKind::Overlay,
        visible: true
    }));
    assert!(p.end_capture(token).is_none());
}

#[test]
fn sleep_hides_both_windows_and_discards_input_until_resumed() {
    let mut p = WindowOrchestrator::new();
    p.set_mode(PresentationMode::OverlayInteractive, false)
        .unwrap();
    let effects = p.set_sleeping(true);
    assert!(effects.contains(&Effect::SetInputTarget(
        shell_core::ports::InputTarget::GameOnly
    )));
    for window in [WindowKind::Main, WindowKind::Overlay] {
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::PrepareSuspend { window: w, .. } if *w == window)));
    }
    assert_eq!(
        p.route_action(GamepadAction::Home, ActionPhase::Press),
        InputRoute::Discard
    );
    assert!(p.begin_capture().is_err());
    let effects = p.set_sleeping(false);
    assert!(has(&effects, Effect::Resume(WindowKind::Overlay)));
}

#[test]
fn ordinary_trophy_targets_current_window_and_wakes_only_passive_overlay() {
    let mut p = WindowOrchestrator::new();
    assert_eq!(p.trophy_target(), WindowKind::Main);
    assert!(p.set_trophy_overlay(true).is_empty());
    let effects = p.set_mode(PresentationMode::GameForeground, true).unwrap();
    assert_eq!(p.trophy_target(), WindowKind::Overlay);
    assert!(has(&effects, Effect::OverlayInteractive(false)));
    assert!(has(
        &effects,
        Effect::Visibility {
            window: WindowKind::Overlay,
            visible: true
        }
    ));
    assert!(has(
        &effects,
        Effect::Memory {
            window: WindowKind::Overlay,
            low: true
        }
    ));
    assert_eq!(
        p.route_action(GamepadAction::Up, ActionPhase::Press),
        InputRoute::Discard
    );
    p.set_toast_overlay(true);
    assert!(p.set_trophy_overlay(false).is_empty());
    assert!(p.set_toast_overlay(false).iter().any(|e| matches!(
        e,
        Effect::PrepareSuspend {
            window: WindowKind::Overlay,
            ..
        }
    )));
    p.set_mode(PresentationMode::Lobby, true).unwrap();
    p.begin_celebration();
    assert_eq!(p.trophy_target(), WindowKind::Overlay);
}
