use shell_core::ports::{BatteryLevel, ControllerBattery};
use std::{
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::XboxController::*;

pub(super) fn read(index: u32) -> Option<(u16, i16, i16, ControllerBattery)> {
    let mut state = XINPUT_STATE::default();
    if unsafe { XInputGetState(index, &mut state) } != 0 {
        return None;
    }
    let mut battery = XINPUT_BATTERY_INFORMATION::default();
    let battery = if unsafe {
        XInputGetBatteryInformation(index, BATTERY_DEVTYPE_GAMEPAD, &mut battery)
    } != 0
    {
        ControllerBattery::Unknown
    } else if battery.BatteryType == BATTERY_TYPE_WIRED {
        ControllerBattery::Level {
            level: BatteryLevel::Wired,
        }
    } else if battery.BatteryType == BATTERY_TYPE_ALKALINE
        || battery.BatteryType == BATTERY_TYPE_NIMH
    {
        match battery.BatteryLevel {
            BATTERY_LEVEL_EMPTY => ControllerBattery::Level {
                level: BatteryLevel::Empty,
            },
            BATTERY_LEVEL_LOW => ControllerBattery::Level {
                level: BatteryLevel::Low,
            },
            BATTERY_LEVEL_MEDIUM => ControllerBattery::Level {
                level: BatteryLevel::Medium,
            },
            BATTERY_LEVEL_FULL => ControllerBattery::Level {
                level: BatteryLevel::Full,
            },
            _ => ControllerBattery::Unknown,
        }
    } else {
        ControllerBattery::Unknown
    };
    Some((
        state.Gamepad.wButtons.0,
        state.Gamepad.sThumbLX,
        state.Gamepad.sThumbLY,
        battery,
    ))
}

fn set(index: u32, strength: u16) -> bool {
    let vibration = XINPUT_VIBRATION {
        wLeftMotorSpeed: strength,
        wRightMotorSpeed: strength,
    };
    unsafe { XInputSetState(index, &vibration) == 0 }
}

enum Command {
    Set(u32, u16, mpsc::SyncSender<bool>),
    Stop,
}
pub(super) struct Rumbler {
    tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}
impl Rumbler {
    pub fn new() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("xinput-rumble".into())
            .spawn(move || {
                let mut deadlines = [None::<Instant>; 4];
                loop {
                    let wait = deadlines
                        .iter()
                        .flatten()
                        .min()
                        .map(|end| end.saturating_duration_since(Instant::now()))
                        .unwrap_or(Duration::from_secs(60));
                    match rx.recv_timeout(wait) {
                        Ok(Command::Set(index, value, reply)) => {
                            let ok = set(index, value);
                            if ok {
                                deadlines[index as usize] = (value != 0)
                                    .then(|| Instant::now() + Duration::from_millis(250));
                            }
                            let _ = reply.send(ok);
                        }
                        Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    let now = Instant::now();
                    for (index, deadline) in deadlines.iter_mut().enumerate() {
                        if deadline.is_some_and(|end| now >= end) {
                            let _ = set(index as u32, 0);
                            *deadline = None;
                        }
                    }
                }
                for (index, deadline) in deadlines.iter().enumerate() {
                    if deadline.is_some() {
                        let _ = set(index as u32, 0);
                    }
                }
            })?;
        Ok(Self {
            tx,
            thread: Some(thread),
        })
    }
    pub fn set(&self, index: u32, value: u16) -> bool {
        let (reply, result) = mpsc::sync_channel(1);
        self.tx.send(Command::Set(index, value, reply)).is_ok() && result.recv().unwrap_or(false)
    }
}
impl Drop for Rumbler {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
