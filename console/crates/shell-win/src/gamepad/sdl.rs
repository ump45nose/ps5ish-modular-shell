//! SDL 2.32.4 dynamic ABI. All handles and this library stay on one input thread.
use std::{
    ffi::{c_char, c_int, c_void, CString},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    core::{PCSTR, PCWSTR},
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        },
    },
};

#[repr(C)]
#[derive(Default)]
pub(super) struct Version {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

#[repr(C, align(8))]
pub(super) struct Event {
    pub bytes: [u8; 56],
}
impl Default for Event {
    fn default() -> Self {
        Self { bytes: [0; 56] }
    }
}
impl Event {
    pub fn kind(&self) -> u32 {
        u32::from_ne_bytes(self.bytes[..4].try_into().unwrap())
    }
    pub fn which(&self) -> i32 {
        i32::from_ne_bytes(self.bytes[8..12].try_into().unwrap())
    }
    pub fn index(&self) -> usize {
        self.bytes[12] as usize
    }
    pub fn value(&self) -> i16 {
        i16::from_ne_bytes(self.bytes[16..18].try_into().unwrap())
    }
    pub fn button_down(&self) -> bool {
        self.bytes[13] != 0
    }
}

type Hint = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
type Init = unsafe extern "C" fn(u32) -> c_int;
type Quit = unsafe extern "C" fn();
type GetVersion = unsafe extern "C" fn(*mut Version);
type WaitEvent = unsafe extern "C" fn(*mut Event, c_int) -> c_int;
type PumpEvents = unsafe extern "C" fn();
type FlushEvents = unsafe extern "C" fn(u32, u32);
#[cfg(test)]
type PushEvent = unsafe extern "C" fn(*mut Event) -> c_int;
type Num = unsafe extern "C" fn() -> c_int;
type IsController = unsafe extern "C" fn(c_int) -> c_int;
type Open = unsafe extern "C" fn(c_int) -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type GetJoystick = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type InstanceId = unsafe extern "C" fn(*mut c_void) -> i32;
type Button = unsafe extern "C" fn(*mut c_void, c_int) -> u8;
type Axis = unsafe extern "C" fn(*mut c_void, c_int) -> i16;
type Name = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type PathFn = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type Battery = unsafe extern "C" fn(*mut c_void) -> c_int;
type Rumble = unsafe extern "C" fn(*mut c_void, u16, u16, u32) -> c_int;

struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

pub(super) struct Sdl {
    _module: Module,
    quit: Quit,
    pub wait: WaitEvent,
    pub pump: PumpEvents,
    pub flush: FlushEvents,
    #[cfg(test)]
    pub push: PushEvent,
    pub num: Num,
    pub is_controller: IsController,
    pub open: Open,
    pub close: Close,
    pub joystick: GetJoystick,
    pub instance_id: InstanceId,
    pub button: Button,
    pub axis: Axis,
    pub name: Name,
    pub path: Option<PathFn>,
    pub battery: Option<Battery>,
    pub rumble: Option<Rumble>,
}
impl Drop for Sdl {
    fn drop(&mut self) {
        unsafe { (self.quit)() };
    }
}

fn candidates(root: &Path) -> Vec<PathBuf> {
    [
        root.join("runtimes/win-x64/native/SDL2.dll"),
        root.join("SDL2.dll"),
    ]
    .into()
}
pub(super) fn find_library(roots: &[PathBuf; 2]) -> Result<PathBuf, String> {
    for root in roots {
        if !root.is_absolute() {
            return Err("SDL native root must be absolute".into());
        }
        let Ok(canonical_root) = root.canonicalize() else {
            continue;
        };
        for candidate in candidates(&canonical_root) {
            let Ok(path) = candidate.canonicalize() else {
                continue;
            };
            if path.starts_with(&canonical_root) && path.is_file() {
                return Ok(path);
            }
        }
    }
    Err("SDL2.dll was not found in the controlled native roots".into())
}
impl Sdl {
    pub fn load(roots: &[PathBuf; 2]) -> Result<Self, String> {
        let path = find_library(roots)?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let module = Module(
            unsafe {
                LoadLibraryExW(
                    PCWSTR(wide.as_ptr()),
                    None,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            }
            .map_err(|error| {
                format!(
                    "Cannot load SDL2.dll (HRESULT 0x{:08X})",
                    error.code().0 as u32
                )
            })?,
        );
        macro_rules! required {
            ($name:literal, $ty:ty) => {{
                let name = concat!($name, "\0");
                let function = unsafe { GetProcAddress(module.0, PCSTR(name.as_ptr())) }
                    .ok_or_else(|| format!("SDL2.dll is missing {}", $name))?;
                unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(function)
                }
            }};
        }
        macro_rules! optional {
            ($name:literal, $ty:ty) => {{
                let name = concat!($name, "\0");
                unsafe { GetProcAddress(module.0, PCSTR(name.as_ptr())) }.map(|function| unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(function)
                })
            }};
        }
        let version_fn = required!("SDL_GetVersion", GetVersion);
        let mut version = Version::default();
        unsafe { version_fn(&mut version) };
        if (version.major, version.minor, version.patch) != (2, 32, 4) {
            return Err(format!(
                "Unsupported SDL version {}.{}.{}",
                version.major, version.minor, version.patch
            ));
        }
        let hint = required!("SDL_SetHint", Hint);
        let init = required!("SDL_Init", Init);
        let quit = required!("SDL_Quit", Quit);
        let wait = required!("SDL_WaitEventTimeout", WaitEvent);
        let pump = required!("SDL_PumpEvents", PumpEvents);
        let flush = required!("SDL_FlushEvents", FlushEvents);
        #[cfg(test)]
        let push = required!("SDL_PushEvent", PushEvent);
        let num = required!("SDL_NumJoysticks", Num);
        let is_controller = required!("SDL_IsGameController", IsController);
        let open = required!("SDL_GameControllerOpen", Open);
        let close = required!("SDL_GameControllerClose", Close);
        let joystick = required!("SDL_GameControllerGetJoystick", GetJoystick);
        let instance_id = required!("SDL_JoystickInstanceID", InstanceId);
        let button = required!("SDL_GameControllerGetButton", Button);
        let axis = required!("SDL_GameControllerGetAxis", Axis);
        let name = required!("SDL_GameControllerName", Name);
        let path = optional!("SDL_JoystickPath", PathFn);
        let battery = optional!("SDL_JoystickCurrentPowerLevel", Battery);
        let rumble = optional!("SDL_GameControllerRumble", Rumble);
        for name in [
            "SDL_JOYSTICK_HIDAPI",
            "SDL_JOYSTICK_HIDAPI_PS5",
            "SDL_JOYSTICK_HIDAPI_PS4",
            "SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS",
        ] {
            let name = CString::new(name).expect("fixed SDL hint");
            unsafe { hint(name.as_ptr(), c"1".as_ptr()) };
        }
        if unsafe { init(0x0000_2000) } != 0 {
            unsafe { quit() };
            return Err("SDL game controller initialization failed".into());
        }
        Ok(Self {
            _module: module,
            quit,
            wait,
            pump,
            flush,
            #[cfg(test)]
            push,
            num,
            is_controller,
            open,
            close,
            joystick,
            instance_id,
            button,
            axis,
            name,
            path,
            battery,
            rumble,
        })
    }
}
