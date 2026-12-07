//! Native controller input; SDL and XInput are never active at the same time.
mod sdl;
mod transport;
mod xinput;

use shell_core::{
    error::{ErrorCode, PortError},
    ports::{
        ActionPhase, BatteryLevel, ControllerBattery, ControllerDevice, ControllerProfile,
        ControllerTransport, EventSink, GamepadAction, GamepadActionEvent, GamepadBackend,
        GamepadEvent, InputTarget, PortResult, Subscription,
    },
};
use std::{
    collections::HashSet,
    ffi::{c_void, CStr},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TrySendError},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const ACTIONS: [GamepadAction; 12] = [
    GamepadAction::Up,
    GamepadAction::Down,
    GamepadAction::Left,
    GamepadAction::Right,
    GamepadAction::Confirm,
    GamepadAction::Back,
    GamepadAction::Square,
    GamepadAction::Triangle,
    GamepadAction::Options,
    GamepadAction::L1,
    GamepadAction::R1,
    GamepadAction::Home,
];
fn error(code: ErrorCode, message: &str) -> PortError {
    PortError::new(code, message, false)
}
fn io(message: &str) -> PortError {
    error(ErrorCode::Io, message)
}

#[derive(Clone)]
pub struct NativeRoots {
    pub resource_root: PathBuf,
    pub executable_root: PathBuf,
}
impl NativeRoots {
    fn paths(&self) -> [PathBuf; 2] {
        [self.resource_root.clone(), self.executable_root.clone()]
    }
}

struct Worker {
    generation: u64,
    tx: Sender<Envelope>,
    thread: JoinHandle<()>,
    stopped: Arc<AtomicBool>,
}
#[derive(Default)]
struct Shared {
    generation: u64,
    worker: Option<Worker>,
}
pub struct WinGamepadBackend {
    roots: NativeRoots,
    enable_sdl_gamepad: bool,
    state: Arc<Mutex<Shared>>,
}
impl WinGamepadBackend {
    pub fn new(roots: NativeRoots) -> PortResult<Self> {
        Self::with_gamepad_enabled(roots, true)
    }
    pub fn with_gamepad_enabled(roots: NativeRoots, enable_sdl_gamepad: bool) -> PortResult<Self> {
        if !roots.resource_root.is_absolute() || !roots.executable_root.is_absolute() {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Native roots must be absolute",
            ));
        }
        Ok(Self {
            roots,
            enable_sdl_gamepad,
            state: Arc::new(Mutex::new(Shared::default())),
        })
    }
    fn command<T>(
        &self,
        build: impl FnOnce(mpsc::SyncSender<PortResult<T>>) -> Command,
    ) -> PortResult<T> {
        let (tx, rx) = mpsc::sync_channel(1);
        let canceled = Arc::new(Mutex::new(false));
        let state = self.state.lock().map_err(|_| io("Gamepad lock poisoned"))?;
        let worker = state
            .worker
            .as_ref()
            .ok_or_else(|| io("Gamepad backend is not running"))?;
        worker
            .tx
            .send(Envelope::Request(build(tx), canceled.clone()))
            .map_err(|_| io("Gamepad worker stopped"))?;
        drop(state);
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(result) => result,
            Err(_) => {
                let mut canceled = canceled
                    .lock()
                    .map_err(|_| io("Gamepad request lock poisoned"))?;
                match rx.try_recv() {
                    Ok(result) => result,
                    Err(_) => {
                        *canceled = true;
                        Err(io("Gamepad worker did not respond"))
                    }
                }
            }
        }
    }
}
fn stop(state: &mut Shared) -> PortResult<()> {
    if let Some(worker) = state.worker.take() {
        worker.stopped.store(true, Ordering::Release);
        let _ = worker.tx.send(Envelope::Stop);
        worker
            .thread
            .join()
            .map_err(|_| io("Gamepad worker failed"))?;
    }
    Ok(())
}
struct Handle {
    state: Arc<Mutex<Shared>>,
    generation: u64,
}
impl Subscription for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            if state
                .worker
                .as_ref()
                .is_some_and(|w| w.generation == self.generation)
            {
                let _ = stop(&mut state);
            }
        }
    }
}
impl GamepadBackend for WinGamepadBackend {
    fn start(&self, sink: EventSink<GamepadEvent>) -> PortResult<Box<dyn Subscription>> {
        let mut state = self.state.lock().map_err(|_| io("Gamepad lock poisoned"))?;
        stop(&mut state)?;
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let roots = self.roots.paths();
        let enable_sdl_gamepad = self.enable_sdl_gamepad;
        let stopped = Arc::new(AtomicBool::new(false));
        let emitter = Emitter {
            sink,
            stopped: stopped.clone(),
        };
        let thread = thread::Builder::new()
            .name("shell-gamepad".into())
            .spawn(move || run(roots, enable_sdl_gamepad, emitter, rx, ready_tx))
            .map_err(|_| io("Cannot start gamepad worker"))?;
        if ready_rx.recv_timeout(Duration::from_secs(5)).is_err() {
            stopped.store(true, Ordering::Release);
            let _ = tx.send(Envelope::Stop);
            let _ = thread.join();
            return Err(io("Gamepad worker failed to start"));
        }
        state.worker = Some(Worker {
            generation,
            tx,
            thread,
            stopped,
        });
        Ok(Box::new(Handle {
            state: self.state.clone(),
            generation,
        }))
    }
    fn set_input_target(&self, target: InputTarget) -> PortResult<()> {
        self.command(|reply| Command::Target(target, reply))
    }
    fn devices(&self) -> PortResult<Vec<ControllerDevice>> {
        self.command(Command::Devices)
    }
    fn rumble(&self, device_id: &str, strength: f32) -> PortResult<()> {
        if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Rumble strength must be between 0 and 1",
            ));
        }
        self.command(|reply| Command::Rumble(device_id.to_owned(), strength, reply))
    }
    fn apply_shell_profile(&self, profile: ControllerProfile) -> PortResult<()> {
        if !profile.deadzone.is_finite()
            || !(0.0..1.0).contains(&profile.deadzone)
            || !profile.rumble_strength.is_finite()
            || !(0.0..=1.0).contains(&profile.rumble_strength)
        {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Invalid controller profile",
            ));
        }
        self.command(|reply| Command::Profile(profile, reply))
    }
    fn stop(&self) -> PortResult<()> {
        let mut state = self.state.lock().map_err(|_| io("Gamepad lock poisoned"))?;
        stop(&mut state)
    }
}
struct Emitter {
    sink: EventSink<GamepadEvent>,
    stopped: Arc<AtomicBool>,
}
impl Emitter {
    fn send(&self, mut event: GamepadEvent) -> bool {
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return false;
            }
            match self.sink.try_send(event) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(value)) => {
                    event = value;
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}
enum Envelope {
    Stop,
    Request(Command, Arc<Mutex<bool>>),
}
enum Command {
    Target(InputTarget, mpsc::SyncSender<PortResult<()>>),
    Devices(mpsc::SyncSender<PortResult<Vec<ControllerDevice>>>),
    Rumble(String, f32, mpsc::SyncSender<PortResult<()>>),
    Profile(ControllerProfile, mpsc::SyncSender<PortResult<()>>),
    #[cfg(test)]
    TargetForTest(mpsc::SyncSender<PortResult<InputTarget>>),
}

#[derive(Default, Clone)]
struct Raw {
    buttons: [bool; 16],
    x: i16,
    y: i16,
}
fn xinput_raw(buttons: u16, x: i16, y: i16) -> Raw {
    let mut raw = Raw::default();
    for (index, mask) in [
        (0, 0x1000),
        (1, 0x2000),
        (2, 0x4000),
        (3, 0x8000),
        (4, 0x20),
        (6, 0x10),
        (9, 0x100),
        (10, 0x200),
        (11, 1),
        (12, 2),
        (13, 4),
        (14, 8),
    ] {
        raw.buttons[index] = buttons & mask != 0;
    }
    raw.x = x;
    raw.y = y.saturating_neg();
    raw
}
fn resync(sdl: Option<&sdl::Sdl>, devices: &mut [Device], profile: &ControllerProfile) {
    if let Some(sdl) = sdl {
        // Discard only input events generated for the previous target; preserve hotplug events.
        unsafe {
            (sdl.pump)();
            (sdl.flush)(0x650, 0x652);
        }
        for device in devices.iter_mut() {
            for (i, button) in device.raw.buttons.iter_mut().enumerate().take(15) {
                *button = unsafe { (sdl.button)(device.native, i as i32) } != 0;
            }
            device.raw.x = unsafe { (sdl.axis)(device.native, 0) };
            device.raw.y = unsafe { (sdl.axis)(device.native, 1) };
        }
    } else {
        for device in devices.iter_mut() {
            if let Some((buttons, x, y, _)) = xinput::read(device.id as u32) {
                device.raw = xinput_raw(buttons, x, y);
            }
        }
    }
    for device in devices {
        device.reset(profile);
    }
}
#[derive(Clone, Copy)]
struct Held {
    since: Instant,
    next: Instant,
}
struct Device {
    id: i32,
    native: *mut c_void,
    info: ControllerDevice,
    raw: Raw,
    held: [Option<Held>; 12],
    suppressed: [bool; 12],
}
impl Device {
    fn actions(&self, profile: &ControllerProfile) -> [bool; 12] {
        let b = &self.raw.buttons;
        let dz = profile.deadzone * 32767.0;
        let mut a = [
            b[11] || (self.raw.y as f32) < -dz,
            b[12] || (self.raw.y as f32) > dz,
            b[13] || (self.raw.x as f32) < -dz,
            b[14] || (self.raw.x as f32) > dz,
            b[0],
            b[1],
            b[2],
            b[3],
            b[6],
            b[9],
            b[10],
            b[5] || (b[4] && b[6]),
        ];
        if profile.swap_confirm_back {
            a.swap(4, 5);
        }
        a
    }
    fn reset(&mut self, profile: &ControllerProfile) {
        self.suppressed = self.actions(profile);
        self.held = [None; 12];
    }
    fn update(
        &mut self,
        profile: &ControllerProfile,
        target: InputTarget,
        now: Instant,
        sink: &Emitter,
    ) -> bool {
        let actions = self.actions(profile);
        for i in 0..12 {
            if self.suppressed[i] {
                if !actions[i] {
                    self.suppressed[i] = false;
                }
                continue;
            }
            let active = actions[i] && (target != InputTarget::GameOnly || i == 11);
            let event = match (active, self.held[i]) {
                (true, None) => {
                    self.held[i] = Some(Held {
                        since: now,
                        next: now + Duration::from_millis(350),
                    });
                    Some((ActionPhase::Press, 0))
                }
                (false, Some(held)) => {
                    self.held[i] = None;
                    Some((
                        ActionPhase::Release,
                        now.duration_since(held.since).as_millis() as u64,
                    ))
                }
                (true, Some(mut held)) if (i < 4 || i == 9 || i == 10) && now >= held.next => {
                    held.next = now + Duration::from_millis(100);
                    self.held[i] = Some(held);
                    Some((
                        ActionPhase::Repeat,
                        now.duration_since(held.since).as_millis() as u64,
                    ))
                }
                _ => None,
            };
            if let Some((phase, hold_ms)) = event {
                if !sink.send(GamepadEvent::Action(GamepadActionEvent {
                    device_id: self.info.device_id.clone(),
                    player_slot: self.info.player_slot,
                    action: ACTIONS[i],
                    phase,
                    hold_ms,
                })) {
                    return false;
                }
            }
        }
        true
    }
}
fn devices(devices: &[Device]) -> Vec<ControllerDevice> {
    devices.iter().map(|d| d.info.clone()).collect()
}
fn notify(devices: &[Device], sink: &Emitter) -> bool {
    sink.send(GamepadEvent::DevicesChanged(self::devices(devices)))
}
fn slot(devices: &[Device]) -> Option<u8> {
    (1..=4).find(|slot| devices.iter().all(|d| d.info.player_slot != *slot))
}
fn battery(level: i32) -> ControllerBattery {
    match level {
        0 => ControllerBattery::Level {
            level: BatteryLevel::Empty,
        },
        1 => ControllerBattery::Level {
            level: BatteryLevel::Low,
        },
        2 => ControllerBattery::Level {
            level: BatteryLevel::Medium,
        },
        3 => ControllerBattery::Level {
            level: BatteryLevel::Full,
        },
        4 => ControllerBattery::Level {
            level: BatteryLevel::Wired,
        },
        _ => ControllerBattery::Unknown,
    }
}
fn create(
    id: i32,
    native: *mut c_void,
    info: ControllerDevice,
    raw: Raw,
    profile: &ControllerProfile,
) -> Device {
    let mut d = Device {
        id,
        native,
        info,
        raw,
        held: [None; 12],
        suppressed: [false; 12],
    };
    d.reset(profile);
    d
}

unsafe fn add_sdl(
    sdl: &sdl::Sdl,
    index: i32,
    devices: &mut Vec<Device>,
    excess: &mut HashSet<i32>,
    profile: &ControllerProfile,
    sink: &Emitter,
) -> bool {
    if unsafe { (sdl.is_controller)(index) } == 0 {
        return true;
    }
    let native = unsafe { (sdl.open)(index) };
    if native.is_null() {
        return true;
    }
    let joystick = unsafe { (sdl.joystick)(native) };
    if joystick.is_null() {
        unsafe { (sdl.close)(native) };
        return true;
    }
    let id = unsafe { (sdl.instance_id)(joystick) };
    if id < 0
        || devices.iter().any(|d| d.id == id)
        || (excess.contains(&id) && slot(devices).is_none())
    {
        unsafe { (sdl.close)(native) };
        return true;
    }
    let Some(player_slot) = slot(devices) else {
        unsafe { (sdl.close)(native) };
        excess.insert(id);
        return sink.send(GamepadEvent::Diagnostic(
            "A fifth controller is connected; no player slot is available".into(),
        ));
    };
    excess.remove(&id);
    let text = unsafe { (sdl.name)(native) };
    let name = if text.is_null() {
        "Controller".to_owned()
    } else {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    };
    let path = sdl.path.map(|get| unsafe { get(joystick) }).and_then(|p| {
        if p.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(p) })
        }
    });
    let (transport, transport_diagnostic) = transport::transport(path);
    let battery = sdl.battery.map_or(ControllerBattery::Unknown, |get| {
        battery(unsafe { get(joystick) })
    });
    let mut raw = Raw::default();
    for (i, button) in raw.buttons.iter_mut().enumerate().take(15) {
        *button = unsafe { (sdl.button)(native, i as i32) } != 0;
    }
    raw.x = unsafe { (sdl.axis)(native, 0) };
    raw.y = unsafe { (sdl.axis)(native, 1) };
    devices.push(create(
        id,
        native,
        ControllerDevice {
            device_id: format!("sdl:{id}"),
            player_slot,
            name,
            transport,
            transport_diagnostic,
            battery,
            connected: true,
        },
        raw,
        profile,
    ));
    notify(devices, sink)
}

fn run(
    roots: [PathBuf; 2],
    enable_sdl_gamepad: bool,
    sink: Emitter,
    rx: Receiver<Envelope>,
    ready: mpsc::SyncSender<()>,
) {
    let loaded = if enable_sdl_gamepad {
        sdl::Sdl::load(&roots)
    } else {
        Err("SDL disabled".into())
    };
    let _ = ready.send(());
    let sdl = match loaded {
        Ok(sdl) => Some(sdl),
        Err(reason) => {
            if !sink.send(GamepadEvent::Diagnostic(format!(
                "SDL unavailable; using XInput: {reason}"
            ))) {
                return;
            }
            None
        }
    };
    let mut profile = ControllerProfile {
        swap_confirm_back: false,
        deadzone: 0.25,
        rumble_strength: 1.0,
    };
    let mut target = InputTarget::Main;
    let mut devices = Vec::<Device>::new();
    let mut excess = HashSet::new();
    let mut alive = true;
    if let Some(sdl) = &sdl {
        for i in 0..unsafe { (sdl.num)() }.max(0) {
            if !unsafe { add_sdl(sdl, i, &mut devices, &mut excess, &profile, &sink) } {
                alive = false;
                break;
            }
        }
    }
    let mut next_xinput = Instant::now();
    let mut next_battery = Instant::now() + Duration::from_secs(5);
    let rumbler = if sdl.is_none() {
        xinput::Rumbler::new().ok()
    } else {
        None
    };
    while alive {
        while let Ok(envelope) = rx.try_recv() {
            let (command, canceled) = match envelope {
                Envelope::Stop => {
                    alive = false;
                    break;
                }
                Envelope::Request(command, canceled) => (command, canceled),
            };
            let Ok(canceled) = canceled.lock() else {
                continue;
            };
            if *canceled {
                continue;
            }
            match command {
                Command::Target(value, reply) => {
                    target = value;
                    resync(sdl.as_ref(), &mut devices, &profile);
                    let _ = reply.send(Ok(()));
                }
                Command::Profile(value, reply) => {
                    profile = value;
                    resync(sdl.as_ref(), &mut devices, &profile);
                    let _ = reply.send(Ok(()));
                }
                Command::Devices(reply) => {
                    let _ = reply.send(Ok(self::devices(&devices)));
                }
                #[cfg(test)]
                Command::TargetForTest(reply) => {
                    let _ = reply.send(Ok(target));
                }
                Command::Rumble(id, strength, reply) => {
                    let result = match devices.iter_mut().find(|d| d.info.device_id == id) {
                        None => Err(error(ErrorCode::NotFound, "Controller is not connected")),
                        Some(device) => {
                            let value =
                                (strength * profile.rumble_strength * 65535.0).round() as u16;
                            if let Some(sdl) = &sdl {
                                match sdl.rumble {
                                    None => Err(error(
                                        ErrorCode::Unsupported,
                                        "SDL rumble is unavailable",
                                    )),
                                    Some(rumble)
                                        if unsafe { rumble(device.native, value, value, 250) }
                                            == 0 =>
                                    {
                                        Ok(())
                                    }
                                    _ => Err(io("Controller rumble failed")),
                                }
                            } else if rumbler
                                .as_ref()
                                .is_some_and(|r| r.set(device.id as u32, value))
                            {
                                Ok(())
                            } else {
                                Err(io("Controller rumble failed"))
                            }
                        }
                    };
                    let _ = reply.send(result);
                }
            }
        }
        if !alive {
            break;
        }
        let now = Instant::now();
        if let Some(sdl) = &sdl {
            let mut event = sdl::Event::default();
            if unsafe { (sdl.wait)(&mut event, 50) } != 0 {
                match event.kind() {
                    0x653 => {
                        alive = unsafe {
                            add_sdl(
                                sdl,
                                event.which(),
                                &mut devices,
                                &mut excess,
                                &profile,
                                &sink,
                            )
                        };
                    }
                    0x654 => {
                        excess.remove(&event.which());
                        if let Some(index) = devices.iter().position(|d| d.id == event.which()) {
                            let device = devices.remove(index);
                            unsafe { (sdl.close)(device.native) };
                            alive = notify(&devices, &sink);
                            if alive && !excess.is_empty() {
                                for index in 0..unsafe { (sdl.num)() }.max(0) {
                                    if !unsafe {
                                        add_sdl(
                                            sdl,
                                            index,
                                            &mut devices,
                                            &mut excess,
                                            &profile,
                                            &sink,
                                        )
                                    } {
                                        alive = false;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    0x650..=0x652 => {
                        if let Some(device) = devices.iter_mut().find(|d| d.id == event.which()) {
                            match event.kind() {
                                0x650 if event.index() == 0 => device.raw.x = event.value(),
                                0x650 if event.index() == 1 => device.raw.y = event.value(),
                                0x651 | 0x652 if event.index() < device.raw.buttons.len() => {
                                    device.raw.buttons[event.index()] = event.button_down()
                                }
                                _ => {}
                            }
                            alive = device.update(&profile, target, Instant::now(), &sink);
                        }
                    }
                    _ => {}
                }
            }
            if now >= next_battery {
                next_battery = now + Duration::from_secs(5);
                let mut changed = false;
                if let Some(read) = sdl.battery {
                    for device in &mut devices {
                        let joystick = unsafe { (sdl.joystick)(device.native) };
                        if !joystick.is_null() {
                            let value = battery(unsafe { read(joystick) });
                            changed |= device.info.battery != value;
                            device.info.battery = value;
                        }
                    }
                }
                if changed && !notify(&devices, &sink) {
                    alive = false;
                }
            }
        } else {
            if now >= next_xinput {
                next_xinput = now + Duration::from_millis(100);
                for index in 0..4 {
                    match (
                        xinput::read(index),
                        devices.iter().position(|d| d.id == index as i32),
                    ) {
                        (Some((buttons, x, y, battery)), pos) => {
                            let raw = xinput_raw(buttons, x, y);
                            if let Some(pos) = pos {
                                let d = &mut devices[pos];
                                d.raw = raw;
                                let changed = d.info.battery != battery;
                                d.info.battery = battery;
                                if !d.update(&profile, target, now, &sink)
                                    || (changed && !notify(&devices, &sink))
                                {
                                    alive = false;
                                    break;
                                }
                            } else if let Some(player_slot) = slot(&devices) {
                                devices.push(create(
                                    index as i32,
                                    std::ptr::null_mut(),
                                    ControllerDevice {
                                        device_id: format!("xinput:{index}"),
                                        player_slot,
                                        name: format!("XInput controller {}", index + 1),
                                        transport: ControllerTransport::Xinput,
                                        transport_diagnostic: None,
                                        battery,
                                        connected: true,
                                    },
                                    raw,
                                    &profile,
                                ));
                                if !notify(&devices, &sink) {
                                    alive = false;
                                    break;
                                }
                            }
                        }
                        (None, Some(pos)) => {
                            if let Some(rumbler) = &rumbler {
                                let _ = rumbler.set(index, 0);
                            }
                            devices.remove(pos);
                            if !notify(&devices, &sink) {
                                alive = false;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        let now = Instant::now();
        for device in &mut devices {
            if !device.update(&profile, target, now, &sink) {
                alive = false;
                break;
            }
        }
    }
    for device in devices {
        if let Some(sdl) = &sdl {
            unsafe { (sdl.close)(device.native) };
        } else {
            if let Some(rumbler) = &rumbler {
                let _ = rumbler.set(device.id as u32, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile() -> ControllerProfile {
        ControllerProfile {
            swap_confirm_back: false,
            deadzone: 0.25,
            rumble_strength: 1.0,
        }
    }
    fn device(slot: u8) -> Device {
        create(
            slot as i32,
            std::ptr::null_mut(),
            ControllerDevice {
                device_id: slot.to_string(),
                player_slot: slot,
                name: String::new(),
                transport: ControllerTransport::Unknown,
                transport_diagnostic: None,
                battery: ControllerBattery::Unknown,
                connected: true,
            },
            Raw::default(),
            &profile(),
        )
    }
    #[test]
    fn slots_are_independent_and_reused() {
        let mut d = vec![device(1), device(2), device(3), device(4)];
        assert_eq!(slot(&d), None);
        d.remove(1);
        assert_eq!(slot(&d), Some(2));
        assert_eq!(d[1].info.player_slot, 3);
    }
    #[test]
    fn target_change_suppresses_held_and_repeats_are_per_device() {
        let (tx, rx) = mpsc::sync_channel(20);
        let tx = Emitter {
            sink: tx,
            stopped: Arc::new(AtomicBool::new(false)),
        };
        let now = Instant::now();
        let mut d = device(1);
        d.raw.buttons[11] = true;
        assert!(d.update(&profile(), InputTarget::Main, now, &tx));
        assert!(matches!(
            rx.recv().unwrap(),
            GamepadEvent::Action(GamepadActionEvent {
                phase: ActionPhase::Press,
                ..
            })
        ));
        assert!(d.update(
            &profile(),
            InputTarget::Main,
            now + Duration::from_millis(350),
            &tx
        ));
        assert!(matches!(
            rx.recv().unwrap(),
            GamepadEvent::Action(GamepadActionEvent {
                phase: ActionPhase::Repeat,
                hold_ms: 350,
                ..
            })
        ));
        d.reset(&profile());
        assert!(d.update(
            &profile(),
            InputTarget::Overlay,
            now + Duration::from_millis(500),
            &tx
        ));
        assert!(rx.try_recv().is_err());
        d.raw.buttons[11] = false;
        d.update(
            &profile(),
            InputTarget::Overlay,
            now + Duration::from_millis(510),
            &tx,
        );
        d.raw.buttons[11] = true;
        d.update(
            &profile(),
            InputTarget::Overlay,
            now + Duration::from_millis(520),
            &tx,
        );
        assert!(matches!(
            rx.recv().unwrap(),
            GamepadEvent::Action(GamepadActionEvent {
                phase: ActionPhase::Press,
                ..
            })
        ));
    }
    #[test]
    fn game_only_chord_fires_once() {
        let (tx, rx) = mpsc::sync_channel(20);
        let tx = Emitter {
            sink: tx,
            stopped: Arc::new(AtomicBool::new(false)),
        };
        let mut d = device(1);
        let now = Instant::now();
        d.raw.buttons[4] = true;
        d.raw.buttons[6] = true;
        d.raw.buttons[0] = true;
        d.update(&profile(), InputTarget::GameOnly, now, &tx);
        d.update(
            &profile(),
            InputTarget::GameOnly,
            now + Duration::from_secs(1),
            &tx,
        );
        assert!(matches!(
            rx.recv().unwrap(),
            GamepadEvent::Action(GamepadActionEvent {
                action: GamepadAction::Home,
                phase: ActionPhase::Press,
                ..
            })
        ));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn disabled_sdl_selects_xinput_without_loading() {
        let root = std::env::temp_dir();
        let backend = WinGamepadBackend::with_gamepad_enabled(
            NativeRoots {
                resource_root: root.clone(),
                executable_root: root,
            },
            false,
        )
        .unwrap();
        let (tx, rx) = mpsc::sync_channel(32);
        let handle = backend.start(tx).unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), GamepadEvent::Diagnostic(message) if message.contains("SDL disabled") && message.contains("using XInput"))
        );
        assert!(backend
            .devices()
            .unwrap()
            .iter()
            .all(|device| device.transport == ControllerTransport::Xinput));
        drop(handle);
    }
    #[test]
    fn missing_sdl_selects_xinput_and_stops_cleanly() {
        let missing = std::env::temp_dir().join("shell-test-no-sdl-6780c909");
        let backend = WinGamepadBackend::new(NativeRoots {
            resource_root: missing.clone(),
            executable_root: missing,
        })
        .unwrap();
        let (tx, rx) = mpsc::sync_channel(32);
        let handle = backend.start(tx).unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), GamepadEvent::Diagnostic(message) if message.contains("using XInput"))
        );
        assert!(backend
            .devices()
            .unwrap()
            .iter()
            .all(|device| device.transport == ControllerTransport::Xinput));
        drop(handle);
        assert!(backend.devices().is_err());
    }
    #[test]
    fn full_queue_waits_for_consumer_and_stop_cancels_wait() {
        let (tx, rx) = mpsc::sync_channel(1);
        let stopped = Arc::new(AtomicBool::new(false));
        let emitter = Emitter {
            sink: tx,
            stopped: stopped.clone(),
        };
        assert!(emitter.send(GamepadEvent::Diagnostic("first".into())));
        let worker = thread::spawn(move || {
            assert!(emitter.send(GamepadEvent::Diagnostic("second".into())));
            emitter.send(GamepadEvent::Diagnostic("third".into()))
        });
        assert!(matches!(rx.recv().unwrap(), GamepadEvent::Diagnostic(value) if value == "first"));
        assert!(matches!(rx.recv().unwrap(), GamepadEvent::Diagnostic(value) if value == "second"));
        // The third event may be queued now; saturate again and exercise cancellation separately.
        assert!(worker.join().unwrap());
        let (tx, _rx) = mpsc::sync_channel(0);
        let emitter = Emitter {
            sink: tx,
            stopped: stopped.clone(),
        };
        let waiter =
            thread::spawn(move || emitter.send(GamepadEvent::Diagnostic("blocked".into())));
        thread::sleep(Duration::from_millis(30));
        stopped.store(true, Ordering::Release);
        assert!(!waiter.join().unwrap());
    }
    #[test]
    fn timed_out_target_does_not_run_after_sink_recovers() {
        let missing = std::env::temp_dir().join("shell-test-no-sdl-6780c909");
        let backend = WinGamepadBackend::new(NativeRoots {
            resource_root: missing.clone(),
            executable_root: missing,
        })
        .unwrap();
        let (tx, rx) = mpsc::sync_channel(0);
        let handle = backend.start(tx).unwrap();
        assert!(backend.set_input_target(InputTarget::Overlay).is_err());
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            GamepadEvent::Diagnostic(_)
        ));
        assert_eq!(
            backend.command(Command::TargetForTest).unwrap(),
            InputTarget::Main
        );
        drop(handle);
    }
    #[test]
    #[ignore = "requires the separately restored SDL 2.32.4 DLL"]
    fn real_sdl_binds_all_required_and_optional_symbols() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.spec/runs/stage-2/sdl-runtime");
        let sdl = sdl::Sdl::load(&[root.clone(), root]).unwrap();
        assert!(sdl.path.is_some());
        assert!(sdl.battery.is_some());
        assert!(sdl.rumble.is_some());
        let mut old_input = sdl::Event::default();
        old_input.bytes[..4].copy_from_slice(&0x651u32.to_ne_bytes());
        assert_eq!(unsafe { (sdl.push)(&mut old_input) }, 1);
        resync(Some(&sdl), &mut [], &profile());
        let mut marker = sdl::Event::default();
        marker.bytes[..4].copy_from_slice(&0x8000u32.to_ne_bytes());
        assert_eq!(unsafe { (sdl.push)(&mut marker) }, 1);
        loop {
            let mut event = sdl::Event::default();
            assert_eq!(unsafe { (sdl.wait)(&mut event, 100) }, 1);
            assert_ne!(
                event.kind(),
                0x651,
                "stale input survived target resynchronization"
            );
            if event.kind() == 0x8000 {
                break;
            }
        }
    }
}
