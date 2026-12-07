//! Windows audio and display controls with verified writes and rollback.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{AudioDevice, AudioState, PortResult},
};
use std::{ffi::c_void, thread};
use windows::{
    core::{IUnknown_Vtbl, Interface, GUID, HRESULT, PCWSTR, PWSTR},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED},
        Media::Audio::{
            eCommunications, eConsole, eMultimedia, eRender, ERole,
            Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator, IMMEndpoint,
            MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATEMASK_ALL, DEVICE_STATE_ACTIVE,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc, PROPVARIANT},
            CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
        },
    },
};

#[derive(Default)]
pub struct WinAudio;

fn com_error(operation: &str, error: windows::core::Error) -> PortError {
    let code = if error.code() == E_ACCESSDENIED {
        ErrorCode::AccessDenied
    } else if error.code() == ERROR_NOT_FOUND.to_hresult() {
        ErrorCode::NotFound
    } else {
        ErrorCode::Io
    };
    PortError::new(
        code,
        format!(
            "{operation} failed (HRESULT 0x{:08X})",
            error.code().0 as u32
        ),
        false,
    )
}

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}
struct Variant(PROPVARIANT);
impl Drop for Variant {
    fn drop(&mut self) {
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}
fn read_allocated_string(value: PWSTR) -> PortResult<String> {
    let result = unsafe { value.to_string() }.map_err(|_| {
        PortError::new(
            ErrorCode::Corrupt,
            "Audio device string is invalid UTF-16",
            false,
        )
    });
    unsafe { CoTaskMemFree(Some(value.0.cast::<c_void>())) };
    result
}
fn device_id(device: &IMMDevice) -> PortResult<String> {
    read_allocated_string(
        unsafe { device.GetId() }.map_err(|error| com_error("Read audio device ID", error))?,
    )
}
fn friendly_name(device: &IMMDevice) -> PortResult<String> {
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }
        .map_err(|error| com_error("Open audio device properties", error))?;
    let value = Variant(
        unsafe { store.GetValue(&PKEY_Device_FriendlyName) }
            .map_err(|error| com_error("Read audio device name", error))?,
    );
    let value = unsafe { PropVariantToStringAlloc(&value.0) }
        .map_err(|error| com_error("Convert audio device name", error))?;
    read_allocated_string(value)
}
fn with_enumerator<T: Send + 'static>(
    operation: impl FnOnce(&IMMDeviceEnumerator) -> PortResult<T> + Send + 'static,
) -> PortResult<T> {
    thread::Builder::new()
        .name("shell-audio".into())
        .spawn(move || {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .map_err(|error| com_error("Initialize audio COM", error))?;
            let _guard = ComGuard;
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .map_err(|error| com_error("Create audio enumerator", error))?;
            operation(&enumerator)
        })
        .map_err(|error| {
            PortError::new(
                ErrorCode::Io,
                format!("Cannot start audio query: {error}"),
                true,
            )
        })?
        .join()
        .map_err(|_| PortError::new(ErrorCode::Io, "Audio query thread failed", false))?
}

fn default_endpoint(enumerator: &IMMDeviceEnumerator) -> PortResult<IMMDevice> {
    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|error| com_error("Find default audio output", error))
}
fn endpoint_volume(device: &IMMDevice) -> PortResult<IAudioEndpointVolume> {
    unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|error| com_error("Open audio volume control", error))
}
fn optional_default<T>(value: PortResult<T>) -> PortResult<Option<T>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
fn current_state(enumerator: &IMMDeviceEnumerator) -> PortResult<AudioState> {
    let Some(device) = optional_default(default_endpoint(enumerator))? else {
        return Ok(AudioState {
            output_id: None,
            scalar: None,
        });
    };
    let id = device_id(&device)?;
    let volume = endpoint_volume(&device)?;
    let scalar = unsafe { volume.GetMasterVolumeLevelScalar() }
        .map_err(|error| com_error("Read master volume", error))?;
    Ok(AudioState {
        output_id: Some(id),
        scalar: Some(scalar),
    })
}

// Readback or endpoint failure after a successful write is still a failed
// transaction: restore the original value on the same endpoint and verify it.
fn update_volume(
    original: f32,
    requested: f32,
    write: impl Fn(f32) -> PortResult<()>,
    read: impl Fn() -> PortResult<f32>,
    confirm_endpoint: impl Fn() -> PortResult<()>,
) -> PortResult<f32> {
    if !original.is_finite() || !(0.0..=1.0).contains(&original) {
        return Err(PortError::new(
            ErrorCode::Corrupt,
            "Audio endpoint returned an invalid original volume",
            false,
        ));
    }
    let result = write(requested).and_then(|()| {
        let actual = read()?;
        if !actual.is_finite() || !(0.0..=1.0).contains(&actual) {
            return Err(PortError::new(
                ErrorCode::Corrupt,
                "Audio endpoint returned an invalid volume",
                false,
            ));
        }
        confirm_endpoint()?;
        Ok(actual)
    });
    match result {
        Ok(actual) => Ok(actual),
        Err(error) => {
            let restored = (|| {
                if read().ok().is_none_or(|actual| {
                    !actual.is_finite() || (actual - original).abs() > f32::EPSILON
                }) {
                    write(original)?;
                }
                let actual = read()?;
                if !actual.is_finite() || (actual - original).abs() > f32::EPSILON {
                    return Err(PortError::new(
                        ErrorCode::Io,
                        "Volume restore did not take effect",
                        true,
                    ));
                }
                Ok(())
            })();
            match restored {
                Ok(()) => Err(error),
                Err(restore) => Err(PortError::new(
                    error.code,
                    format!(
                        "{}; volume restore failed: {}",
                        error.message, restore.message
                    ),
                    error.retryable,
                )),
            }
        }
    }
}

pub const AUDIO_SWITCH_UNAVAILABLE: &str =
    "IPolicyConfig default audio output switching is unavailable on this Windows installation";

// IPolicyConfig's ten format/period/property methods precede SetDefaultEndpoint.
// Their slots are retained without exposing any format or policy mutation API.
windows::core::imp::define_interface!(
    IPolicyConfig,
    PolicyConfigVtbl,
    0xf8679f50_850a_41cf_9c72_430f290290c8
);
#[repr(C)]
pub struct PolicyConfigVtbl {
    base: IUnknown_Vtbl,
    format_period_property: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}
struct PolicyConfig(IPolicyConfig);
impl PolicyConfig {
    fn create() -> PortResult<Self> {
        const CLASS: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
        unsafe { CoCreateInstance::<_, IPolicyConfig>(&CLASS, None, CLSCTX_ALL) }
            .map(Self)
            .map_err(|e| com_error("Create IPolicyConfig audio output control", e))
    }
    fn set(&self, id: &str, role: usize) -> PortResult<()> {
        let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        let role = [eConsole, eMultimedia, eCommunications][role];
        let result = unsafe {
            (self.0.vtable().set_default_endpoint)(self.0.as_raw(), PCWSTR(wide.as_ptr()), role)
        };
        result
            .ok()
            .map_err(|e| com_error("Set default audio output", e))
    }
}
fn output_transaction(
    requested: &str,
    original: &[String; 3],
    write: impl Fn(&str, usize) -> PortResult<()>,
    read: impl Fn(usize) -> PortResult<String>,
    validate: impl FnOnce() -> PortResult<()>,
) -> PortResult<()> {
    validate()?;
    let confirm = |ids: &[String; 3]| -> PortResult<()> {
        for (role, id) in ids.iter().enumerate() {
            if read(role)? != *id {
                return Err(PortError::new(
                    ErrorCode::Io,
                    "Default audio output readback did not match",
                    true,
                ));
            }
        }
        Ok(())
    };
    let result = (|| {
        for role in 0..3 {
            write(requested, role)?;
        }
        confirm(&[
            requested.to_owned(),
            requested.to_owned(),
            requested.to_owned(),
        ])
    })();
    if let Err(error) = result {
        // Restore each original role, including roles after a partially failed write.
        let mut failures = Vec::new();
        for (role, id) in original.iter().enumerate() {
            if let Err(e) = write(id, role) {
                failures.push(e.message);
            }
        }
        if let Err(e) = confirm(original) {
            failures.push(e.message);
        }
        return if failures.is_empty() {
            Err(error)
        } else {
            Err(PortError::new(
                error.code,
                format!(
                    "{}; audio output rollback failed: {}",
                    error.message,
                    failures.join("; ")
                ),
                error.retryable,
            ))
        };
    }
    Ok(())
}
fn validate_output_id(id: &str) -> PortResult<()> {
    if id.trim().is_empty() || id.contains('\0') {
        return Err(PortError::new(
            ErrorCode::InvalidArgument,
            "Audio output device ID must be nonempty and contain no NUL",
            false,
        ));
    }
    Ok(())
}

impl WinAudio {
    pub fn devices(&self) -> PortResult<Vec<AudioDevice>> {
        with_enumerator(|enumerator| {
            let default = match default_endpoint(enumerator) {
                Ok(device) => Some(device_id(&device)?),
                Err(error) if error.code == ErrorCode::NotFound => None,
                Err(error) => return Err(error),
            };
            let devices = unsafe {
                enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))
            }
            .map_err(|error| com_error("Enumerate audio outputs", error))?;
            let count = unsafe { devices.GetCount() }
                .map_err(|error| com_error("Read audio output count", error))?;
            let mut result = Vec::with_capacity(count as usize);
            for index in 0..count {
                let device = unsafe { devices.Item(index) }
                    .map_err(|error| com_error("Read audio output", error))?;
                let id = device_id(&device)?;
                let state = unsafe { device.GetState() }
                    .map_err(|error| com_error("Read audio output state", error))?;
                result.push(AudioDevice {
                    name: friendly_name(&device)?,
                    is_default: default.as_ref() == Some(&id),
                    device_id: id,
                    available: state == DEVICE_STATE_ACTIVE,
                });
            }
            Ok(result)
        })
    }
    pub fn state(&self) -> PortResult<AudioState> {
        with_enumerator(current_state)
    }
    pub fn set_volume(&self, scalar: f32) -> PortResult<AudioState> {
        if !scalar.is_finite() || !(0.0..=1.0).contains(&scalar) {
            return Err(PortError::new(
                ErrorCode::InvalidArgument,
                "Volume must be between zero and one",
                false,
            ));
        }
        with_enumerator(move |enumerator| {
            let device = default_endpoint(enumerator)?;
            let written_id = device_id(&device)?;
            let volume = endpoint_volume(&device)?;
            let original = unsafe { volume.GetMasterVolumeLevelScalar() }
                .map_err(|error| com_error("Read original master volume", error))?;
            let actual = update_volume(
                original,
                scalar,
                |value| {
                    unsafe { volume.SetMasterVolumeLevelScalar(value, std::ptr::null()) }
                        .map_err(|error| com_error("Set master volume", error))
                },
                || {
                    unsafe { volume.GetMasterVolumeLevelScalar() }
                        .map_err(|error| com_error("Read master volume", error))
                },
                || {
                    default_endpoint(enumerator)
                        .and_then(|device| device_id(&device))
                        .and_then(|id| {
                            if id == written_id {
                                Ok(())
                            } else {
                                Err(PortError::new(
                                    ErrorCode::Io,
                                    "Default audio output changed during volume write",
                                    true,
                                ))
                            }
                        })
                },
            )?;
            Ok(AudioState {
                output_id: Some(written_id),
                scalar: Some(actual),
            })
        })
    }
    pub fn is_output_switchable() -> bool {
        with_enumerator(|_| PolicyConfig::create().map(drop)).is_ok()
    }
    pub fn set_output(&self, id: &str) -> PortResult<AudioState> {
        validate_output_id(id)?;
        let id = id.to_owned();
        with_enumerator(move |enumerator| {
            // Capture all roles before writing; a missing original cannot be restored.
            let read = |role: usize| {
                let endpoint = unsafe {
                    enumerator.GetDefaultAudioEndpoint(
                        eRender,
                        [eConsole, eMultimedia, eCommunications][role],
                    )
                }
                .map_err(|e| com_error("Read default audio output", e))?;
                device_id(&endpoint)
            };
            let original = [read(0)?, read(1)?, read(2)?];
            let policy = PolicyConfig::create()?;
            output_transaction(
                &id,
                &original,
                |id, role| policy.set(id, role),
                read,
                || {
                    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
                    let endpoint = unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
                        .map_err(|e| com_error("Find requested audio output", e))?;
                    let flow = unsafe {
                        endpoint
                            .cast::<IMMEndpoint>()
                            .map_err(|e| com_error("Read audio endpoint type", e))?
                            .GetDataFlow()
                    }
                    .map_err(|e| com_error("Read audio endpoint data flow", e))?;
                    if flow != eRender {
                        return Err(PortError::new(
                            ErrorCode::InvalidArgument,
                            "Requested endpoint is not an audio output",
                            false,
                        ));
                    }
                    if unsafe { endpoint.GetState() }
                        .map_err(|e| com_error("Read requested audio output state", e))?
                        != DEVICE_STATE_ACTIVE
                    {
                        return Err(PortError::new(
                            ErrorCode::InvalidArgument,
                            "Requested audio output is offline or disabled",
                            false,
                        ));
                    }
                    Ok(())
                },
            )?;
            current_state(enumerator)
        })
    }
}

fn display_modes(gdi_name: &str, rotated: bool) -> PortResult<Vec<shell_core::ports::DisplayMode>> {
    use shell_core::ports::DisplayMode;
    use windows::Win32::Graphics::Dxgi::{Common::*, *};
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| com_error("Create display factory", e))?;
    for a in 0.. {
        let adapter = match unsafe { factory.EnumAdapters1(a) } {
            Ok(value) => value,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(com_error("Enumerate display adapters", error)),
        };
        for o in 0.. {
            let output = match unsafe { adapter.EnumOutputs(o) } {
                Ok(value) => value,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(com_error("Enumerate display outputs", error)),
            };
            let desc =
                unsafe { output.GetDesc() }.map_err(|e| com_error("Read display output", e))?;
            if !utf16_buffer(&desc.DeviceName).eq_ignore_ascii_case(gdi_name) {
                continue;
            }
            let mut count = 0;
            unsafe {
                output.GetDisplayModeList(
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_ENUM_MODES(0),
                    &mut count,
                    None,
                )
            }
            .map_err(|e| com_error("Count display modes", e))?;
            let mut modes = vec![DXGI_MODE_DESC::default(); count as usize];
            unsafe {
                output.GetDisplayModeList(
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_ENUM_MODES(0),
                    &mut count,
                    Some(modes.as_mut_ptr()),
                )
            }
            .map_err(|e| com_error("Read display modes", e))?;
            modes.truncate(count as usize);
            let mut result: Vec<DisplayMode> = Vec::new();
            for mode in modes {
                let rate = mode.RefreshRate;
                if mode.Width == 0
                    || mode.Height == 0
                    || rate.Numerator == 0
                    || rate.Denominator == 0
                {
                    continue;
                }
                let (width, height) = if rotated {
                    (mode.Height, mode.Width)
                } else {
                    (mode.Width, mode.Height)
                };
                let id = format!("{width}x{height}@{}/{}", rate.Numerator, rate.Denominator);
                if !result.iter().any(|m| m.id == id) {
                    result.push(DisplayMode {
                        id,
                        width,
                        height,
                        refresh_numerator: rate.Numerator,
                        refresh_denominator: rate.Denominator,
                    });
                }
            }
            return Ok(result);
        }
    }
    Err(PortError::new(
        ErrorCode::NotFound,
        "Display output was disconnected",
        true,
    ))
}

fn format_output_mode(
    width: u32,
    height: u32,
    numerator: u32,
    denominator: u32,
    hdr: bool,
) -> PortResult<String> {
    if width == 0 || height == 0 || numerator == 0 || denominator == 0 {
        return Err(PortError::new(
            ErrorCode::Io,
            "Current display mode is invalid",
            true,
        ));
    }
    let hz = f64::from(numerator) / f64::from(denominator);
    let hz = if numerator.is_multiple_of(denominator) {
        format!("{hz:.0}")
    } else {
        format!("{hz:.2}")
    };
    Ok(format!(
        "{width}×{height} · {hz}Hz{}",
        if hdr { " · HDR" } else { "" }
    ))
}

/// Read-only active display paths from the Windows display configuration API.
#[derive(Default)]
pub struct WinDisplay;

impl WinDisplay {
    /// Lightweight current primary-output read, without enumerating supported modes.
    pub fn current_output_mode(&self) -> PortResult<String> {
        use windows::Win32::{
            Devices::Display::*,
            Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        };
        for _ in 0..4 {
            let (mut path_count, mut mode_count) = (0, 0);
            let status = unsafe {
                GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            };
            if status != ERROR_SUCCESS {
                return Err(display_failure("Size current display mode", status.0));
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let status = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut path_count,
                    paths.as_mut_ptr(),
                    &mut mode_count,
                    modes.as_mut_ptr(),
                    None,
                )
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if status != ERROR_SUCCESS {
                return Err(display_failure("Read current display mode", status.0));
            }
            paths.truncate(path_count as usize);
            modes.truncate(mode_count as usize);
            for path in paths {
                let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
                let Some(mode) = modes
                    .get(index)
                    .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
                else {
                    continue;
                };
                let source = unsafe { mode.Anonymous.sourceMode };
                if source.position.x != 0 || source.position.y != 0 {
                    continue;
                }
                let mut hdr = AdvancedColorInfo2 {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(15),
                        size: std::mem::size_of::<AdvancedColorInfo2>() as u32,
                        adapterId: path.targetInfo.adapterId,
                        id: path.targetInfo.id,
                    },
                    ..Default::default()
                };
                let hdr_enabled = unsafe { DisplayConfigGetDeviceInfo(&mut hdr.header) } == 0
                    && hdr.active_color_mode == 2;
                return format_output_mode(
                    source.width,
                    source.height,
                    path.targetInfo.refreshRate.Numerator,
                    path.targetInfo.refreshRate.Denominator,
                    hdr_enabled,
                );
            }
            return Err(PortError::new(
                ErrorCode::NotFound,
                "Primary display output is unavailable",
                true,
            ));
        }
        Err(PortError::new(
            ErrorCode::Io,
            "Display topology changed repeatedly",
            true,
        ))
    }
    pub fn capabilities(&self) -> PortResult<shell_core::ports::DisplayCapabilities> {
        use shell_core::ports::{
            DisplayCapabilities, DisplayDevice, DisplayMode, DisplayState, SystemCapabilities,
        };
        use windows::Win32::{
            Devices::Display::*,
            Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        };
        for _ in 0..4 {
            let (mut pc, mut mc) = (0, 0);
            let status =
                unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut pc, &mut mc) };
            if status != ERROR_SUCCESS {
                return Err(display_failure("Size display paths", status.0));
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); pc as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mc as usize];
            let status = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut pc,
                    paths.as_mut_ptr(),
                    &mut mc,
                    modes.as_mut_ptr(),
                    None,
                )
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if status != ERROR_SUCCESS {
                return Err(display_failure("Query display paths", status.0));
            }
            paths.truncate(pc as usize);
            modes.truncate(mc as usize);
            let mut displays = Vec::new();
            let mut current = Vec::new();
            let mut hdr_supported = false;
            let mut hdr_writable = false;
            for path in paths {
                let adapter = path.targetInfo.adapterId;
                let target = path.targetInfo.id;
                let id = format!(
                    "{:08x}:{:08x}:{}",
                    adapter.HighPart, adapter.LowPart, target
                );
                let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                        size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                        adapterId: adapter,
                        id: target,
                    },
                    ..Default::default()
                };
                let status = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
                if status != 0 {
                    return Err(display_failure("Query display name", status as u32));
                }
                let key = utf16_buffer(&name.monitorDevicePath);
                let key = if key.is_empty() { id.clone() } else { key };
                let title = utf16_buffer(&name.monitorFriendlyDeviceName);
                let title = if title.is_empty() { key.clone() } else { title };
                let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
                let source = modes
                    .get(index)
                    .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
                    .ok_or_else(|| {
                        PortError::new(ErrorCode::Io, "Active display mode unavailable", true)
                    })?;
                let source = unsafe { source.Anonymous.sourceMode };
                let rate = path.targetInfo.refreshRate;
                if rate.Numerator == 0 || rate.Denominator == 0 {
                    return Err(PortError::new(
                        ErrorCode::Io,
                        "Active display refresh rate unavailable",
                        true,
                    ));
                }
                let mode_id = format!(
                    "{}x{}@{}/{}",
                    source.width, source.height, rate.Numerator, rate.Denominator
                );
                let mode = DisplayMode {
                    id: mode_id.clone(),
                    width: source.width,
                    height: source.height,
                    refresh_numerator: rate.Numerator,
                    refresh_denominator: rate.Denominator,
                };
                // Legacy Advanced Color can mean WCG alone. The newer header
                // reports HDR separately and is the only one safe to project as HDR.
                let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                        size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                        adapterId: path.sourceInfo.adapterId,
                        id: path.sourceInfo.id,
                    },
                    ..Default::default()
                };
                let status = unsafe { DisplayConfigGetDeviceInfo(&mut source_name.header) };
                if status != 0 {
                    return Err(display_failure("Query display source name", status as u32));
                }
                let rotated = path.targetInfo.rotation == DISPLAYCONFIG_ROTATION_ROTATE90
                    || path.targetInfo.rotation == DISPLAYCONFIG_ROTATION_ROTATE270;
                let mut available_modes =
                    display_modes(&utf16_buffer(&source_name.viewGdiDeviceName), rotated)?;
                if !available_modes.iter().any(|m| m.id == mode.id) {
                    available_modes.push(mode);
                }
                let mut hdr = AdvancedColorInfo2 {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(15),
                        size: std::mem::size_of::<AdvancedColorInfo2>() as u32,
                        adapterId: adapter,
                        id: target,
                    },
                    ..Default::default()
                };
                let status = unsafe { DisplayConfigGetDeviceInfo(&mut hdr.header) };
                let flags = (status == 0).then_some(hdr.flags);
                hdr_supported |= flags.is_some_and(|v| v & 16 != 0);
                hdr_writable |= flags.is_some_and(|v| v & 16 != 0 && v & 8 == 0);
                displays.push(DisplayDevice {
                    id: id.clone(),
                    display_key: key.clone(),
                    name: title,
                    modes: available_modes,
                });
                current.push(DisplayState {
                    display_id: id,
                    display_key: key,
                    mode_id,
                    hdr_enabled: flags.map(|_| hdr.active_color_mode == 2),
                });
            }
            let mut reasons = std::collections::BTreeMap::new();

            if !hdr_writable {
                reasons.insert(
                    "hdr".into(),
                    "HDR is unavailable or disabled by system policy".into(),
                );
            }
            reasons.insert("vrr".into(), "Windows has no verified VRR write API".into());
            let audio_output_switchable = WinAudio::is_output_switchable();
            if !audio_output_switchable {
                reasons.insert("audioOutput".into(), AUDIO_SWITCH_UNAVAILABLE.into());
                reasons.insert(
                    "audio_output_switchable".into(),
                    AUDIO_SWITCH_UNAVAILABLE.into(),
                );
            }
            let fps = crate::etw_fps::probe_capability();
            let fps_available = fps.is_ok();
            if let Err(reason) = fps {
                reasons.insert("fps".into(), reason);
            }
            return Ok(DisplayCapabilities {
                capabilities: SystemCapabilities {
                    hdr_supported,
                    hdr_writable,
                    vrr_writable: false,
                    audio_output_switchable,
                    fps_available,
                    reasons,
                },
                displays,
                current,
            });
        }
        Err(PortError::new(
            ErrorCode::Io,
            "Display topology changed repeatedly",
            true,
        ))
    }
}

// Layout follows Microsoft wingdi.h. These structures are newer than the
// generated bindings in windows 0.62.2. Unsupported OS versions return unknown.
#[repr(C)]
#[derive(Default)]
struct AdvancedColorInfo2 {
    header: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}
#[repr(C)]
struct SetHdrState {
    header: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
}

static DISPLAY_APPLY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn set_hdr_value(display_id: &str, enabled: bool) -> PortResult<()> {
    use windows::Win32::{Devices::Display::*, Foundation::LUID};
    let mut parts = display_id.split(':');
    let parse_hex = |part: Option<&str>| part.and_then(|s| u32::from_str_radix(s, 16).ok());
    let high = parse_hex(parts.next());
    let low = parse_hex(parts.next());
    let target = parts.next().and_then(|s| s.parse::<u32>().ok());
    let (Some(high), Some(low), Some(id), None) = (high, low, target, parts.next()) else {
        return Err(PortError::new(
            ErrorCode::InvalidArgument,
            "Invalid display ID",
            false,
        ));
    };
    let hdr = SetHdrState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(16),
            size: std::mem::size_of::<SetHdrState>() as u32,
            adapterId: LUID {
                HighPart: high as i32,
                LowPart: low,
            },
            id,
        },
        flags: u32::from(enabled),
    };
    let status = unsafe { DisplayConfigSetDeviceInfo(&hdr.header) };
    if status == 0 {
        Ok(())
    } else {
        Err(display_failure("Set display HDR", status as u32))
    }
}

fn hdr_user_preference(display_id: &str) -> PortResult<bool> {
    use windows::Win32::{Devices::Display::*, Foundation::LUID};
    let mut parts = display_id.split(':');
    let hex = |part: Option<&str>| part.and_then(|s| u32::from_str_radix(s, 16).ok());
    let (Some(high), Some(low), Some(id), None) = (
        hex(parts.next()),
        hex(parts.next()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next(),
    ) else {
        return Err(PortError::new(
            ErrorCode::InvalidArgument,
            "Invalid display ID",
            false,
        ));
    };
    let mut info = AdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(15),
            size: std::mem::size_of::<AdvancedColorInfo2>() as u32,
            adapterId: LUID {
                HighPart: high as i32,
                LowPart: low,
            },
            id,
        },
        ..Default::default()
    };
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
    if status != 0 {
        return Err(display_failure("Read HDR preference", status as u32));
    }
    if info.flags & 16 == 0 {
        return Err(PortError::new(
            ErrorCode::Unsupported,
            "Display does not support HDR",
            false,
        ));
    }
    Ok(info.flags & 32 != 0)
}

fn mode_equal(a: &shell_core::ports::DisplayMode, b: &shell_core::ports::DisplayMode) -> bool {
    a.width == b.width
        && a.height == b.height
        && u64::from(a.refresh_numerator) * u64::from(b.refresh_denominator)
            == u64::from(b.refresh_numerator) * u64::from(a.refresh_denominator)
}

#[derive(Clone)]
struct DisplayTopology {
    paths: Vec<windows::Win32::Devices::Display::DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<windows::Win32::Devices::Display::DISPLAYCONFIG_MODE_INFO>,
}
fn query_topology() -> PortResult<DisplayTopology> {
    use windows::Win32::{
        Devices::Display::*,
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    };
    for _ in 0..4 {
        let (mut pc, mut mc) = (0, 0);
        let rc = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut pc, &mut mc) };
        if rc != ERROR_SUCCESS {
            return Err(display_failure("Size display configuration", rc.0));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); pc as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mc as usize];
        let rc = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut pc,
                paths.as_mut_ptr(),
                &mut mc,
                modes.as_mut_ptr(),
                None,
            )
        };
        if rc == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(display_failure("Query display configuration", rc.0));
        }
        paths.truncate(pc as usize);
        modes.truncate(mc as usize);
        return Ok(DisplayTopology { paths, modes });
    }
    Err(PortError::new(
        ErrorCode::Io,
        "Display topology changed repeatedly",
        true,
    ))
}
fn path_id(path: &windows::Win32::Devices::Display::DISPLAYCONFIG_PATH_INFO) -> String {
    format!(
        "{:08x}:{:08x}:{}",
        path.targetInfo.adapterId.HighPart, path.targetInfo.adapterId.LowPart, path.targetInfo.id
    )
}
fn same_topology(a: &DisplayTopology, b: &DisplayTopology) -> bool {
    a.paths.len() == b.paths.len()
        && a.paths.iter().zip(&b.paths).all(|(a, b)| {
            a.sourceInfo.adapterId == b.sourceInfo.adapterId
                && a.sourceInfo.id == b.sourceInfo.id
                && a.targetInfo.adapterId == b.targetInfo.adapterId
                && a.targetInfo.id == b.targetInfo.id
                && a.flags == b.flags
        })
}
fn same_path(a: &DisplayTopology, b: &DisplayTopology, index: usize) -> bool {
    use windows::Win32::Devices::Display::*;
    let (Some(a_path), Some(b_path)) = (a.paths.get(index), b.paths.get(index)) else {
        return false;
    };
    let (a_target, b_target) = (a_path.targetInfo, b_path.targetInfo);
    if a_target.outputTechnology != b_target.outputTechnology
        || a_target.rotation != b_target.rotation
        || a_target.scaling != b_target.scaling
        || a_target.refreshRate != b_target.refreshRate
        || a_target.scanLineOrdering != b_target.scanLineOrdering
        || a_target.targetAvailable != b_target.targetAvailable
    {
        return false;
    }
    let source = |topology: &DisplayTopology, path: &DISPLAYCONFIG_PATH_INFO| {
        let index = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
        topology
            .modes
            .get(index)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            .map(|m| unsafe { m.Anonymous.sourceMode })
    };
    if source(a, a_path)
        .zip(source(b, b_path))
        .is_none_or(|(x, y)| x != y)
    {
        return false;
    }
    let target = |topology: &DisplayTopology, path: &DISPLAYCONFIG_PATH_INFO| {
        let index = unsafe { path.targetInfo.Anonymous.modeInfoIdx } as usize;
        topology
            .modes
            .get(index)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET)
            .map(|m| unsafe { m.Anonymous.targetMode.targetVideoSignalInfo })
    };
    match (target(a, a_path), target(b, b_path)) {
        (Some(x), Some(y)) => {
            x.pixelRate == y.pixelRate
                && x.hSyncFreq == y.hSyncFreq
                && x.vSyncFreq == y.vSyncFreq
                && x.activeSize == y.activeSize
                && x.totalSize == y.totalSize
                && unsafe { x.Anonymous.videoStandard == y.Anonymous.videoStandard }
                && x.scanLineOrdering == y.scanLineOrdering
        }
        (None, None) => true,
        _ => false,
    }
}
fn matches_except(a: &DisplayTopology, b: &DisplayTopology, except: Option<usize>) -> bool {
    same_topology(a, b) && (0..a.paths.len()).all(|i| except == Some(i) || same_path(a, b, i))
}
fn target_path_stable(a: &DisplayTopology, b: &DisplayTopology, i: usize) -> bool {
    use windows::Win32::Devices::Display::*;
    let (Some(x), Some(y)) = (a.paths.get(i), b.paths.get(i)) else {
        return false;
    };
    if x.targetInfo.outputTechnology != y.targetInfo.outputTechnology
        || x.targetInfo.rotation != y.targetInfo.rotation
        || x.targetInfo.scaling != y.targetInfo.scaling
        || x.targetInfo.targetAvailable != y.targetInfo.targetAvailable
    {
        return false;
    }
    let source = |topology: &DisplayTopology, path: &DISPLAYCONFIG_PATH_INFO| {
        topology
            .modes
            .get(unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            .map(|m| unsafe { m.Anonymous.sourceMode })
    };
    source(a, x)
        .zip(source(b, y))
        .is_some_and(|(x, y)| x.position == y.position && x.pixelFormat == y.pixelFormat)
}
fn restore_topology(original: &DisplayTopology) -> PortResult<()> {
    use windows::Win32::Devices::Display::*;
    let current = query_topology()?;
    if matches_except(original, &current, None) {
        return Ok(());
    }
    if !same_topology(original, &current) {
        return Err(PortError::new(
            ErrorCode::Io,
            "Display topology changed; refusing to overwrite a different topology",
            true,
        ));
    }
    let flags = SDC_USE_SUPPLIED_DISPLAY_CONFIG;
    let valid = unsafe {
        SetDisplayConfig(
            Some(&original.paths),
            Some(&original.modes),
            flags | SDC_VALIDATE,
        )
    };
    if valid != 0 {
        return Err(display_failure(
            "Validate original display topology",
            valid as u32,
        ));
    }
    let rc = unsafe {
        SetDisplayConfig(
            Some(&original.paths),
            Some(&original.modes),
            flags | SDC_APPLY | SDC_SAVE_TO_DATABASE,
        )
    };
    if rc != 0 {
        return Err(display_failure(
            "Restore original display topology",
            rc as u32,
        ));
    }
    if !matches_except(original, &query_topology()?, None) {
        return Err(PortError::new(
            ErrorCode::Io,
            "Original display topology could not be verified",
            true,
        ));
    }
    Ok(())
}
fn change_display_mode(
    display_id: &str,
    requested: &shell_core::ports::DisplayMode,
) -> PortResult<DisplayTopology> {
    use windows::Win32::Devices::Display::*;
    let original = query_topology()?;
    let mut modified = original.clone();
    let index = modified
        .paths
        .iter()
        .position(|p| path_id(p) == display_id)
        .ok_or_else(|| PortError::new(ErrorCode::NotFound, "Display disconnected", true))?;
    let source = modified.paths[index].sourceInfo;
    if modified.paths.iter().enumerate().any(|(i, p)| {
        i != index && p.sourceInfo.adapterId == source.adapterId && p.sourceInfo.id == source.id
    }) {
        return Err(PortError::new(
            ErrorCode::Unsupported,
            "Changing a cloned display would affect other displays",
            false,
        ));
    }
    let mode_index = unsafe { source.Anonymous.modeInfoIdx } as usize;
    let source_mode = modified
        .modes
        .get_mut(mode_index)
        .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
        .ok_or_else(|| PortError::new(ErrorCode::Io, "Display source mode unavailable", true))?;
    let mut value = unsafe { source_mode.Anonymous.sourceMode };
    value.width = requested.width;
    value.height = requested.height;
    source_mode.Anonymous.sourceMode = value;
    modified.paths[index].targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
        Numerator: requested.refresh_numerator,
        Denominator: requested.refresh_denominator,
    };
    modified.paths[index].targetInfo.Anonymous.modeInfoIdx = u32::MAX;
    // Omitting SDC_ALLOW_CHANGES prevents Windows from silently altering supplied modes.
    let flags = SDC_USE_SUPPLIED_DISPLAY_CONFIG;
    let rc = unsafe {
        SetDisplayConfig(
            Some(&modified.paths),
            Some(&modified.modes),
            flags | SDC_VALIDATE,
        )
    };
    if rc != 0 {
        return Err(display_failure("Validate display mode", rc as u32));
    }
    if !matches_except(&original, &query_topology()?, None) {
        return Err(PortError::new(
            ErrorCode::Io,
            "Display topology changed before mode write",
            true,
        ));
    }
    let rc = unsafe {
        SetDisplayConfig(
            Some(&modified.paths),
            Some(&modified.modes),
            flags | SDC_APPLY | SDC_SAVE_TO_DATABASE,
        )
    };
    let action = if rc != 0 {
        Err(display_failure("Apply display mode", rc as u32))
    } else {
        query_topology().and_then(|current| {
            if matches_except(&original, &current, Some(index))
                && target_path_stable(&original, &current, index)
            {
                Ok(())
            } else {
                Err(PortError::new(
                    ErrorCode::Io,
                    "Another display changed during mode write",
                    true,
                ))
            }
        })
    };
    match action {
        Ok(()) => Ok(original),
        Err(error) => match restore_topology(&original) {
            Ok(()) => Err(error),
            Err(restore) => Err(PortError::new(
                error.code,
                format!("{}; restore failed: {}", error.message, restore.message),
                error.retryable,
            )),
        },
    }
}

impl WinDisplay {
    pub fn apply(
        &self,
        request: shell_core::ports::DisplayRequest,
    ) -> PortResult<shell_core::ports::DisplayApplyResult> {
        use shell_core::ports::{DisplayApplyResult, DisplayField};
        let _guard = DISPLAY_APPLY_LOCK
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Display lock poisoned", false))?;
        let snapshot = self.capabilities()?;
        let original = snapshot
            .current
            .into_iter()
            .find(|s| s.display_id == request.display_id)
            .ok_or_else(|| PortError::new(ErrorCode::NotFound, "Display no longer exists", true))?;
        let device = snapshot
            .displays
            .into_iter()
            .find(|d| d.id == request.display_id)
            .ok_or_else(|| PortError::new(ErrorCode::NotFound, "Display no longer exists", true))?;
        let old_mode = device
            .modes
            .iter()
            .find(|m| m.id == original.mode_id)
            .ok_or_else(|| PortError::new(ErrorCode::Io, "Original mode missing", true))?;
        let selected = match request.mode_id.as_ref() {
            Some(id) => device.modes.iter().find(|m| &m.id == id).ok_or_else(|| {
                PortError::new(
                    ErrorCode::InvalidArgument,
                    "Display mode is not available",
                    false,
                )
            })?,
            None => old_mode,
        };
        if request.hdr.is_some() && original.hdr_enabled.is_none() {
            return Err(PortError::new(
                ErrorCode::Unsupported,
                "Display HDR state is unavailable",
                false,
            ));
        }
        let old_hdr_preference = request
            .hdr
            .map(|_| hdr_user_preference(&request.display_id))
            .transpose()?;
        let hdr_changed = request
            .hdr
            .zip(old_hdr_preference)
            .is_some_and(|(requested, previous)| requested != previous);
        let mode_changed = !mode_equal(old_mode, selected);
        let mut applied_fields = Vec::new();
        let old_topology = if mode_changed {
            let topology = change_display_mode(&request.display_id, selected)?;
            applied_fields.push(DisplayField::Mode);
            Some(topology)
        } else if hdr_changed {
            Some(query_topology()?)
        } else {
            None
        };
        let action = (|| {
            if hdr_changed {
                set_hdr_value(&request.display_id, request.hdr.unwrap())?;
                applied_fields.push(DisplayField::Hdr);
            }
            let snapshot = self.capabilities()?;
            let current = snapshot
                .current
                .into_iter()
                .find(|s| s.display_id == request.display_id)
                .ok_or_else(|| {
                    PortError::new(
                        ErrorCode::NotFound,
                        "Display disconnected after write",
                        true,
                    )
                })?;
            let device = snapshot
                .displays
                .into_iter()
                .find(|d| d.id == request.display_id)
                .ok_or_else(|| {
                    PortError::new(
                        ErrorCode::NotFound,
                        "Display disconnected after write",
                        true,
                    )
                })?;
            let current_mode = device
                .modes
                .iter()
                .find(|m| m.id == current.mode_id)
                .ok_or_else(|| {
                    PortError::new(ErrorCode::Io, "Current display mode unavailable", true)
                })?;
            let hdr_matches = match request.hdr {
                Some(requested) => {
                    hdr_user_preference(&request.display_id)? == requested
                        && current.hdr_enabled == Some(requested)
                }
                None => true,
            };
            if !mode_equal(current_mode, selected) || !hdr_matches {
                return Err(PortError::new(
                    ErrorCode::Io,
                    "Display settings did not match the request",
                    true,
                ));
            }
            Ok(current)
        })();
        match action {
            Ok(current) => Ok(DisplayApplyResult {
                original,
                current,
                applied_fields,
            }),
            Err(error) => {
                let mut failures = Vec::new();
                // Restore the original topology first: the temporary mode may
                // be incompatible with the original HDR preference.
                if let Some(topology) = old_topology.as_ref() {
                    if restore_topology(topology).is_err() {
                        failures.push("display topology");
                    }
                }
                if hdr_changed {
                    let old = old_hdr_preference.unwrap();
                    if set_hdr_value(&request.display_id, old).is_err()
                        || hdr_user_preference(&request.display_id).ok() != Some(old)
                        || self
                            .capabilities()
                            .ok()
                            .and_then(|caps| {
                                caps.current
                                    .into_iter()
                                    .find(|s| s.display_id == request.display_id)
                            })
                            .and_then(|s| s.hdr_enabled)
                            != original.hdr_enabled
                    {
                        failures.push("HDR");
                    }
                    if let Some(topology) = old_topology.as_ref() {
                        let restored = query_topology()
                            .is_ok_and(|current| matches_except(topology, &current, None));
                        if !restored && !failures.contains(&"display topology") {
                            failures.push("display topology");
                        }
                    }
                }
                if failures.is_empty() {
                    Err(error)
                } else {
                    Err(PortError::new(
                        error.code,
                        format!(
                            "{}; failed to restore {}",
                            error.message,
                            failures.join(" and ")
                        ),
                        error.retryable,
                    ))
                }
            }
        }
    }
}

fn display_failure(operation: &str, status: u32) -> PortError {
    PortError::new(
        if status == 5 {
            ErrorCode::AccessDenied
        } else {
            ErrorCode::Io
        },
        format!("{operation} failed (Win32 {status})"),
        false,
    )
}
fn utf16_buffer(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|&c| c == 0).unwrap_or(value.len())])
}

/// System control and native event subscription.
pub struct WinSystemControl {
    diagnostic_log: std::sync::Arc<std::sync::Mutex<std::fs::File>>,
}
impl WinSystemControl {
    pub(crate) fn with_diagnostic_log(file: std::fs::File) -> Self {
        Self {
            diagnostic_log: std::sync::Arc::new(std::sync::Mutex::new(file)),
        }
    }
}

impl shell_core::ports::SystemControl for WinSystemControl {
    fn capabilities(&self) -> PortResult<shell_core::ports::SystemCapabilities> {
        Ok(WinDisplay.capabilities()?.capabilities)
    }
    fn display_capabilities(&self) -> PortResult<shell_core::ports::DisplayCapabilities> {
        WinDisplay.capabilities()
    }
    fn display_state(&self) -> PortResult<Vec<shell_core::ports::DisplayState>> {
        Ok(WinDisplay.capabilities()?.current)
    }
    fn apply_display(
        &self,
        request: shell_core::ports::DisplayRequest,
    ) -> PortResult<shell_core::ports::DisplayApplyResult> {
        WinDisplay.apply(request)
    }
    fn audio_devices(&self) -> PortResult<Vec<AudioDevice>> {
        WinAudio.devices()
    }
    fn audio_state(&self) -> PortResult<AudioState> {
        WinAudio.state()
    }
    fn set_audio_output(&self, id: &str) -> PortResult<AudioState> {
        WinAudio.set_output(id)
    }
    fn set_volume(&self, scalar: f32) -> PortResult<AudioState> {
        WinAudio.set_volume(scalar)
    }
    fn power(&self, kind: shell_core::ports::PowerKind) -> PortResult<()> {
        crate::power::request_power(kind)
    }
    fn subscribe(
        &self,
        sink: shell_core::ports::EventSink<shell_core::ports::SystemEvent>,
    ) -> PortResult<Box<dyn shell_core::ports::Subscription>> {
        system_events::start(sink, Some(self.diagnostic_log.clone()))
    }
}

mod system_events {
    use super::{com_error, display_failure, ComGuard};
    use shell_core::{
        error::{ErrorCode, PortError},
        ports::{EventSink, PortResult, Subscription, SystemEvent},
    };
    use std::{
        ffi::c_void,
        io::Write,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc, Arc, Condvar, Mutex, OnceLock,
        },
        thread::{self, JoinHandle},
        time::Duration,
    };
    use windows::{
        core::{implement, w, PCWSTR},
        Win32::{
            Foundation::{
                ERROR_SUCCESS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, PROPERTYKEY, WAIT_FAILED,
                WAIT_OBJECT_0, WPARAM,
            },
            Media::Audio::{
                eRender, EDataFlow, ERole,
                Endpoints::{
                    IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                    IAudioEndpointVolumeCallback_Impl,
                },
                IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
                MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
            },
            NetworkManagement::IpHelper::{
                CancelMibChangeNotify2, NotifyIpInterfaceChange, MIB_IPINTERFACE_ROW,
                MIB_NOTIFICATION_TYPE,
            },
            Networking::WinSock::AF_UNSPEC,
            System::{
                Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
                LibraryLoader::GetModuleHandleW,
                Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE},
            },
            UI::{
                Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
                WindowsAndMessaging::*,
            },
        },
    };

    type DiagnosticLog = Option<Arc<Mutex<std::fs::File>>>;

    fn retry_unregister(mut operation: impl FnMut() -> PortResult<()>) -> PortResult<()> {
        let mut last = None;
        for _ in 0..3 {
            match operation() {
                Ok(()) => return Ok(()),
                Err(error) => last = Some(error),
            }
        }
        Err(last.expect("unregister attempts"))
    }
    // Callback registrations that fail to unregister retain their original
    // context. Diagnostics contain only a fixed operation category.
    #[derive(Clone, Copy)]
    enum CleanupFault {
        Network,
        AudioDevices,
        AudioVolume,
        SubscriptionThread,
    }
    fn write_cleanup_log(mut output: impl Write, fault: CleanupFault) -> std::io::Result<()> {
        let category = match fault {
            CleanupFault::Network => "network",
            CleanupFault::AudioDevices => "audio-devices",
            CleanupFault::AudioVolume => "audio-volume",
            CleanupFault::SubscriptionThread => "subscription-thread",
        };
        writeln!(
            output,
            "shell-win: system notification cleanup failed ({category}); callback disabled"
        )
    }
    fn cleanup_diagnostic(fault: CleanupFault, log: &DiagnosticLog) {
        if let Some(file) = log {
            if let Ok(mut file) = file.lock() {
                if write_cleanup_log(&mut *file, fault)
                    .and_then(|_| file.flush())
                    .is_ok()
                {
                    return;
                }
            }
        }
        let _ = write_cleanup_log(std::io::stderr().lock(), fault);
    }
    fn retain_on_failure<T>(
        result: PortResult<()>,
        resources: T,
        fault: CleanupFault,
        log: &DiagnosticLog,
    ) -> PortResult<()> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                std::mem::forget(resources);
                cleanup_diagnostic(fault, log);
                Err(error)
            }
        }
    }
    fn combine_cleanup(first: PortResult<()>, second: PortResult<()>) -> PortResult<()> {
        match (first, second) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Err(error), Err(other)) => Err(PortError::new(
                error.code,
                format!("{}; {}", error.message, other.message),
                error.retryable,
            )),
        }
    }
    struct Context {
        sink: Arc<Emitter>,
        last_input: u32,
        rebind_pending: Arc<AtomicBool>,
        enumerator: Option<IMMDeviceEnumerator>,
        volume: Option<IAudioEndpointVolume>,
        volume_callback: Option<IAudioEndpointVolumeCallback>,
    }
    impl Context {
        fn rebind_volume(&mut self) -> PortResult<()> {
            if let (Some(volume), Some(callback)) =
                (self.volume.as_ref(), self.volume_callback.as_ref())
            {
                retry_unregister(|| {
                    unsafe { volume.UnregisterControlChangeNotify(callback) }
                        .map_err(|e| com_error("Unregister volume events", e))
                })?;
                self.volume = None;
            }
            let Some(enumerator) = &self.enumerator else {
                return Ok(());
            };
            let device = match super::default_endpoint(enumerator) {
                Ok(device) => device,
                Err(error) if error.code == ErrorCode::NotFound => return Ok(()),
                Err(error) => return Err(error),
            };
            let volume = super::endpoint_volume(&device)?;
            let callback = self
                .volume_callback
                .as_ref()
                .expect("volume callback initialized");
            unsafe { volume.RegisterControlChangeNotify(callback) }
                .map_err(|e| com_error("Register volume events", e))?;
            self.volume = Some(volume);
            Ok(())
        }
    }
    #[implement(IAudioEndpointVolumeCallback)]
    struct VolumeEvents {
        sink: Arc<Emitter>,
    }
    impl IAudioEndpointVolumeCallback_Impl for VolumeEvents_Impl {
        fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
            emit(&self.sink, SystemEvent::AudioChanged);
            Ok(())
        }
    }
    // A bounded bitset coalesces state notifications without losing Wake when
    // a slow receiver fills the bounded channel. Native callbacks never block.
    struct Emitter {
        state: Mutex<(u8, bool)>,
        changed: Condvar,
    }
    impl Emitter {
        fn disable(&self) {
            if let Ok(mut state) = self.state.lock() {
                state.1 = true;
                self.changed.notify_all();
            }
        }
    }
    fn event_bit(event: &SystemEvent) -> u8 {
        match event {
            SystemEvent::Wake => 1,
            SystemEvent::NetworkChanged => 2,
            SystemEvent::UserActivity => 4,
            SystemEvent::DisplayChanged => 8,
            SystemEvent::AudioChanged => 16,
        }
    }
    fn event_for(bit: u8) -> SystemEvent {
        match bit {
            1 => SystemEvent::Wake,
            2 => SystemEvent::NetworkChanged,
            4 => SystemEvent::UserActivity,
            8 => SystemEvent::DisplayChanged,
            _ => SystemEvent::AudioChanged,
        }
    }
    fn emit(sink: &Emitter, event: SystemEvent) {
        if let Ok(mut state) = sink.state.lock() {
            if !state.1 {
                state.0 |= event_bit(&event);
                sink.changed.notify_one();
            }
        }
    }
    struct Dispatcher {
        emitter: Arc<Emitter>,
        thread: Option<JoinHandle<()>>,
    }
    impl Dispatcher {
        fn start(sink: EventSink<SystemEvent>) -> PortResult<Self> {
            let emitter = Arc::new(Emitter {
                state: Mutex::new((0, false)),
                changed: Condvar::new(),
            });
            let worker = emitter.clone();
            let thread = thread::Builder::new()
                .name("shell-system-delivery".into())
                .spawn(move || {
                    let mut state = match worker.state.lock() {
                        Ok(s) => s,
                        Err(_) => return,
                    };
                    loop {
                        while state.0 == 0 && !state.1 {
                            state = match worker.changed.wait(state) {
                                Ok(s) => s,
                                Err(_) => return,
                            };
                        }
                        if state.1 {
                            break;
                        }
                        let bit = 1 << state.0.trailing_zeros();
                        state.0 &= !bit;
                        drop(state);
                        let result = sink.try_send(event_for(bit));
                        state = match worker.state.lock() {
                            Ok(s) => s,
                            Err(_) => return,
                        };
                        match result {
                            Ok(()) => {}
                            Err(mpsc::TrySendError::Disconnected(_)) => break,
                            Err(mpsc::TrySendError::Full(_)) => {
                                state.0 |= bit;
                                state = match worker
                                    .changed
                                    .wait_timeout(state, Duration::from_millis(50))
                                {
                                    Ok((s, _)) => s,
                                    Err(_) => return,
                                };
                            }
                        }
                    }
                })
                .map_err(|_| {
                    PortError::new(ErrorCode::Io, "Cannot start system event delivery", true)
                })?;
            Ok(Self {
                emitter,
                thread: Some(thread),
            })
        }
    }
    impl Drop for Dispatcher {
        fn drop(&mut self) {
            self.emitter.disable();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
    fn request_rebind(pending: &AtomicBool, notify: impl FnOnce()) {
        pending.store(true, Ordering::Release);
        notify();
    }
    #[implement(IMMNotificationClient)]
    struct AudioEvents {
        sink: Arc<Emitter>,
        hwnd: Arc<Mutex<Option<isize>>>,
        rebind_pending: Arc<AtomicBool>,
    }
    impl IMMNotificationClient_Impl for AudioEvents_Impl {
        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
            emit(&self.sink, SystemEvent::AudioChanged);
            Ok(())
        }
        fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
            emit(&self.sink, SystemEvent::AudioChanged);
            Ok(())
        }
        fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
            emit(&self.sink, SystemEvent::AudioChanged);
            Ok(())
        }
        fn OnDefaultDeviceChanged(
            &self,
            flow: EDataFlow,
            _: ERole,
            _: &PCWSTR,
        ) -> windows::core::Result<()> {
            if flow == eRender {
                emit(&self.sink, SystemEvent::AudioChanged);
                request_rebind(&self.rebind_pending, || {
                    if let Ok(hwnd) = self.hwnd.lock() {
                        if let Some(hwnd) = *hwnd {
                            let _ = unsafe {
                                PostMessageW(
                                    Some(HWND(hwnd as *mut c_void)),
                                    WM_APP,
                                    WPARAM(0),
                                    LPARAM(0),
                                )
                            };
                        }
                    }
                });
            }
            Ok(())
        }
        fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
            emit(&self.sink, SystemEvent::AudioChanged);
            Ok(())
        }
    }
    unsafe extern "system" fn network(
        context: *const c_void,
        _: *const MIB_IPINTERFACE_ROW,
        _: MIB_NOTIFICATION_TYPE,
    ) {
        if !context.is_null() {
            emit(
                unsafe { &*(context as *const Arc<Emitter>) },
                SystemEvent::NetworkChanged,
            );
        }
    }
    fn last_input() -> Option<u32> {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        unsafe { GetLastInputInfo(&mut info) }
            .as_bool()
            .then_some(info.dwTime)
    }
    unsafe extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let context = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Context;
        if !context.is_null() {
            let context = unsafe { &mut *context };
            match message {
                WM_POWERBROADCAST if w.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
                    emit(&context.sink, SystemEvent::Wake)
                }
                WM_DISPLAYCHANGE => emit(&context.sink, SystemEvent::DisplayChanged),
                WM_APP | WM_TIMER => {
                    if context.rebind_pending.swap(false, Ordering::AcqRel)
                        && context.rebind_volume().is_err()
                    {
                        context.rebind_pending.store(true, Ordering::Release);
                    }
                    if message == WM_TIMER {
                        if let Some(current) = last_input() {
                            if current != context.last_input {
                                context.last_input = current;
                                emit(&context.sink, SystemEvent::UserActivity);
                            }
                        }
                    }
                }
                WM_CLOSE => {
                    unsafe { PostQuitMessage(0) };
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        unsafe { DefWindowProcW(hwnd, message, w, l) }
    }
    static CLASS: OnceLock<bool> = OnceLock::new();
    struct Handle {
        stop: OwnedHandle,
        thread: Option<JoinHandle<()>>,
    }
    impl Subscription for Handle {}
    impl Drop for Handle {
        fn drop(&mut self) {
            let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
    pub fn start(
        sink: EventSink<SystemEvent>,
        log: DiagnosticLog,
    ) -> PortResult<Box<dyn Subscription>> {
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(|e| com_error("Create event stop signal", e))?;
        let stop = unsafe { OwnedHandle::from_raw_handle(event.0) };
        let event_value = event.0 as isize;
        let thread = thread::Builder::new()
            .name("shell-system-events".into())
            .spawn(move || {
                if let Err(error) = run(sink, &ready_tx, HANDLE(event_value as *mut c_void), &log) {
                    if ready_tx.send(Err(error)).is_err() {
                        cleanup_diagnostic(CleanupFault::SubscriptionThread, &log);
                    }
                }
            })
            .map_err(|error| {
                PortError::new(
                    ErrorCode::Io,
                    format!("Cannot start system events: {error}"),
                    true,
                )
            })?;
        match ready_rx.recv() {
            Ok(Ok(_hwnd)) => Ok(Box::new(Handle {
                stop,
                thread: Some(thread),
            })),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                Err(PortError::new(
                    ErrorCode::Io,
                    "System events thread stopped",
                    false,
                ))
            }
        }
    }
    fn run(
        sink: EventSink<SystemEvent>,
        ready: &mpsc::SyncSender<PortResult<isize>>,
        stop: HANDLE,
        log: &DiagnosticLog,
    ) -> PortResult<()> {
        let dispatcher = Dispatcher::start(sink)?;
        let sink = dispatcher.emitter.clone();
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|e| com_error("Initialize event COM", e))?;
        let _com = ComGuard;
        let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
            .map_err(|e| com_error("Get event module", e))?;
        let instance = HINSTANCE(module.0);
        let registered = CLASS.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: w!("ShellSystemEvents"),
                lpfnWndProc: Some(window),
                ..Default::default()
            }) != 0
        });
        if !registered {
            return Err(PortError::new(
                ErrorCode::Io,
                "Register event window failed",
                false,
            ));
        }
        let mut context = Box::new(Context {
            sink: sink.clone(),
            last_input: last_input()
                .ok_or_else(|| PortError::new(ErrorCode::Io, "Read user activity failed", false))?,
            rebind_pending: Arc::new(AtomicBool::new(false)),
            enumerator: None,
            volume: None,
            volume_callback: None,
        });
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("ShellSystemEvents"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|e| com_error("Create event window", e))?;
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                (&mut *context as *mut Context) as isize,
            );
        }
        let callback_window = Arc::new(Mutex::new(Some(hwnd.0 as isize)));
        let result = (|| {
            if unsafe { SetTimer(Some(hwnd), 1, 1000, None) } == 0 {
                return Err(PortError::new(
                    ErrorCode::Io,
                    "Start activity timer failed",
                    false,
                ));
            }
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .map_err(|e| com_error("Create event audio enumerator", e))?;
            let network_sink = Box::new(sink.clone());
            let volume_callback: IAudioEndpointVolumeCallback =
                VolumeEvents { sink: sink.clone() }.into();
            context.enumerator = Some(enumerator.clone());
            context.volume_callback = Some(volume_callback);
            context.rebind_volume()?;
            let audio: IMMNotificationClient = AudioEvents {
                sink,
                hwnd: callback_window.clone(),
                rebind_pending: context.rebind_pending.clone(),
            }
            .into();
            unsafe { enumerator.RegisterEndpointNotificationCallback(&audio) }
                .map_err(|e| com_error("Register audio events", e))?;
            let mut notification = HANDLE::default();
            let status = unsafe {
                NotifyIpInterfaceChange(
                    AF_UNSPEC,
                    Some(network),
                    Some((&*network_sink as *const Arc<Emitter>).cast()),
                    false,
                    &mut notification,
                )
            };
            if status != ERROR_SUCCESS {
                dispatcher.emitter.disable();
                if let Ok(mut target) = callback_window.lock() {
                    *target = None;
                }
                let unregister = retry_unregister(|| {
                    unsafe { enumerator.UnregisterEndpointNotificationCallback(&audio) }
                        .map_err(|e| com_error("Stop audio events", e))
                });
                let unregister = retain_on_failure(
                    unregister,
                    (enumerator.clone(), audio),
                    CleanupFault::AudioDevices,
                    log,
                );
                return combine_cleanup(
                    Err(display_failure("Register network events", status.0)),
                    unregister,
                );
            }
            let _ = ready.send(Ok(hwnd.0 as isize));
            let mut message = MSG::default();
            'messages: loop {
                let status = unsafe {
                    MsgWaitForMultipleObjectsEx(
                        Some(&[stop]),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    )
                };
                if status == WAIT_OBJECT_0 {
                    break;
                }
                if status == WAIT_FAILED {
                    break;
                }
                while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                    if message.message == WM_QUIT
                        || unsafe { WaitForSingleObject(stop, 0) } == WAIT_OBJECT_0
                    {
                        break 'messages;
                    }
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
            dispatcher.emitter.disable();
            if let Ok(mut target) = callback_window.lock() {
                *target = None;
            }
            let network = retry_unregister(|| {
                let status = unsafe { CancelMibChangeNotify2(notification) };
                if status == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(display_failure("Stop network events", status.0))
                }
            });
            let network = retain_on_failure(network, network_sink, CleanupFault::Network, log);
            let audio_result = retry_unregister(|| {
                unsafe { enumerator.UnregisterEndpointNotificationCallback(&audio) }
                    .map_err(|e| com_error("Stop audio events", e))
            });
            // IMMDeviceEnumerator does not AddRef the callback; on persistent
            // failure both interfaces must remain live for the process lifetime.
            let audio_result = retain_on_failure(
                audio_result,
                (enumerator.clone(), audio),
                CleanupFault::AudioDevices,
                log,
            );
            combine_cleanup(network, audio_result)
        })();
        dispatcher.emitter.disable();
        let volume_cleanup = if let (Some(volume), Some(callback)) =
            (context.volume.take(), context.volume_callback.take())
        {
            let result = retry_unregister(|| {
                unsafe { volume.UnregisterControlChangeNotify(&callback) }
                    .map_err(|e| com_error("Stop volume events", e))
            });
            retain_on_failure(result, (volume, callback), CleanupFault::AudioVolume, log)
        } else {
            Ok(())
        };
        let _ = unsafe { KillTimer(Some(hwnd), 1) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        let _ = unsafe { DestroyWindow(hwnd) };
        combine_cleanup(result, volume_cleanup)
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Duration;
        #[test]
        fn cleanup_log_uses_only_fixed_category() {
            let mut log = Vec::new();
            write_cleanup_log(&mut log, CleanupFault::AudioDevices).unwrap();
            assert_eq!(
                String::from_utf8(log).unwrap(),
                "shell-win: system notification cleanup failed (audio-devices); callback disabled\n"
            );
        }
        #[test]
        fn cleanup_fault_is_persisted_without_sensitive_error_text() {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("shell-system-log-{}-{nonce}", std::process::id()));
            let file = std::fs::OpenOptions::new()
                .append(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            let log = Some(Arc::new(Mutex::new(file)));
            let error = PortError::new(ErrorCode::Io, "sensitive device path", false);
            assert!(retain_on_failure(Err(error), (), CleanupFault::AudioDevices, &log).is_err());
            drop(log);
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains("audio-devices"));
            assert!(!text.contains("sensitive device path"));
            std::fs::remove_file(path).unwrap();
        }
        #[test]
        fn failed_unregister_disables_delivery_and_keeps_callback_context() {
            use std::sync::atomic::{AtomicUsize, Ordering};
            struct Resource(Arc<AtomicUsize>);
            impl Drop for Resource {
                fn drop(&mut self) {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
            let (sink, receiver) = mpsc::sync_channel(1);
            let dispatcher = Dispatcher::start(sink).unwrap();
            let emitter = dispatcher.emitter.clone();
            emitter.disable();
            let dropped = Arc::new(AtomicUsize::new(0));
            let err = PortError::new(ErrorCode::Io, "sensitive device path", false);
            assert!(retain_on_failure(
                Err(err),
                Resource(dropped.clone()),
                CleanupFault::AudioDevices,
                &None,
            )
            .is_err());
            assert_eq!(dropped.load(Ordering::SeqCst), 0);
            emit(&emitter, SystemEvent::AudioChanged);
            assert!(receiver.recv_timeout(Duration::from_millis(100)).is_err());
            drop(dispatcher);
        }
        #[test]
        fn successful_unregister_releases_callback_context() {
            use std::sync::atomic::{AtomicUsize, Ordering};
            struct Resource(Arc<AtomicUsize>);
            impl Drop for Resource {
                fn drop(&mut self) {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
            let dropped = Arc::new(AtomicUsize::new(0));
            retain_on_failure(
                Ok(()),
                Resource(dropped.clone()),
                CleanupFault::AudioDevices,
                &None,
            )
            .unwrap();
            assert_eq!(dropped.load(Ordering::SeqCst), 1);
        }
        #[test]
        fn failed_wake_post_preserves_rebind_request() {
            let pending = AtomicBool::new(false);
            request_rebind(&pending, || {
                let _failure: Result<(), ()> = Err(());
            });
            assert!(pending.load(Ordering::Acquire));
        }
        #[test]
        fn unregister_retries_and_reports_permanent_failure() {
            let mut calls = 0;
            assert!(retry_unregister(|| {
                calls += 1;
                if calls < 3 {
                    Err(PortError::new(ErrorCode::Io, "temporary", true))
                } else {
                    Ok(())
                }
            })
            .is_ok());
            assert_eq!(calls, 3);
            calls = 0;
            let failure = retry_unregister(|| {
                calls += 1;
                Err(PortError::new(ErrorCode::Io, "permanent", false))
            })
            .unwrap_err();
            assert_eq!(calls, 3);
            assert_eq!(failure.message, "permanent");
        }
        #[test]
        fn window_events_are_delivered_and_thread_stops() {
            let (sink, events) = mpsc::sync_channel(8);
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap();
            let stop = unsafe { OwnedHandle::from_raw_handle(event.0) };
            let event_value = event.0 as isize;
            let worker = thread::spawn(move || {
                run(sink, &ready_tx, HANDLE(event_value as *mut c_void), &None)
            });
            let hwnd = HWND(
                ready_rx
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .unwrap() as *mut c_void,
            );
            unsafe {
                PostMessageW(Some(hwnd), WM_DISPLAYCHANGE, WPARAM(0), LPARAM(0)).unwrap();
            }
            assert!(matches!(
                events.recv_timeout(Duration::from_secs(5)).unwrap(),
                SystemEvent::DisplayChanged
            ));
            unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_POWERBROADCAST,
                    WPARAM(PBT_APMRESUMEAUTOMATIC as usize),
                    LPARAM(0),
                )
                .unwrap();
            }
            assert!(matches!(
                events.recv_timeout(Duration::from_secs(5)).unwrap(),
                SystemEvent::Wake
            ));
            unsafe {
                PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
            }
            worker.join().unwrap().unwrap();
            drop(stop);
        }
        #[test]
        fn full_channel_retains_wake_and_stop_is_not_blocked() {
            let (sink, receiver) = mpsc::sync_channel(1);
            sink.send(SystemEvent::AudioChanged).unwrap();
            let dispatcher = Dispatcher::start(sink).unwrap();
            emit(&dispatcher.emitter, SystemEvent::Wake);
            emit(&dispatcher.emitter, SystemEvent::DisplayChanged);
            assert!(matches!(
                receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
                SystemEvent::AudioChanged
            ));
            let first = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
            let second = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(
                (&first, &second),
                (SystemEvent::Wake, SystemEvent::DisplayChanged)
                    | (SystemEvent::DisplayChanged, SystemEvent::Wake)
            ));
            drop(dispatcher);
            let (sink, _receiver) = mpsc::sync_channel(1);
            sink.send(SystemEvent::AudioChanged).unwrap();
            let dispatcher = Dispatcher::start(sink).unwrap();
            emit(&dispatcher.emitter, SystemEvent::Wake);
            let started = std::time::Instant::now();
            drop(dispatcher);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
        #[test]
        fn system_subscription_stops_with_full_receiver() {
            let (sink, _receiver) = mpsc::sync_channel(1);
            sink.send(SystemEvent::AudioChanged).unwrap();
            let sub = start(sink, None).unwrap();
            let started = std::time::Instant::now();
            drop(sub);
            assert!(started.elapsed() < Duration::from_secs(5));
        }
        #[test]
        fn network_callback_delivers_event() {
            let (sink, receiver) = mpsc::sync_channel(1);
            let dispatcher = Dispatcher::start(sink).unwrap();
            let emitter = dispatcher.emitter.clone();
            unsafe {
                network(
                    (&emitter as *const Arc<Emitter>).cast(),
                    std::ptr::null(),
                    MIB_NOTIFICATION_TYPE(0),
                );
            }
            assert!(matches!(
                receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
                SystemEvent::NetworkChanged
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_default_endpoint_uses_verified_current_interface_slot() {
        assert_eq!(
            IPolicyConfig::IID,
            GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8)
        );
        assert_eq!(
            std::mem::offset_of!(PolicyConfigVtbl, set_default_endpoint),
            13 * std::mem::size_of::<usize>()
        );
    }
    #[test]
    fn output_transaction_restores_all_roles_after_partial_write_or_mismatch() {
        use std::cell::{Cell, RefCell};
        for partial_failure in [true, false] {
            let original = ["console".into(), "media".into(), "chat".into()];
            let state = RefCell::new(original.clone());
            let mismatch = Cell::new(!partial_failure);
            let result = output_transaction(
                "new",
                &original,
                |id, role| {
                    if partial_failure && id == "new" && role == 1 {
                        return Err(PortError::new(ErrorCode::Io, "write failed", false));
                    }
                    state.borrow_mut()[role] = id.to_owned();
                    Ok(())
                },
                |role| {
                    if mismatch.replace(false) {
                        return Ok("unexpected".into());
                    }
                    Ok(state.borrow()[role].clone())
                },
                || Ok(()),
            );
            assert!(result.is_err());
            assert_eq!(*state.borrow(), original);
        }
    }
    #[test]
    fn output_transaction_rejects_offline_endpoint_before_any_write() {
        use std::cell::Cell;
        let writes = Cell::new(0);
        let original = ["a".into(), "b".into(), "c".into()];
        let result = output_transaction(
            "offline",
            &original,
            |_, _| {
                writes.set(writes.get() + 1);
                Ok(())
            },
            |_| Ok("a".into()),
            || Err(PortError::new(ErrorCode::InvalidArgument, "offline", false)),
        );
        assert_eq!(result.unwrap_err().code, ErrorCode::InvalidArgument);
        assert_eq!(writes.get(), 0);
        for id in ["", "   ", "bad\0id"] {
            assert!(validate_output_id(id).is_err());
        }
    }
    #[test]
    fn output_transaction_reports_rollback_failure() {
        let original = ["a".into(), "b".into(), "c".into()];
        let result = output_transaction(
            "new",
            &original,
            |id, _| {
                if id != "new" {
                    return Err(PortError::new(ErrorCode::Io, "restore refused", false));
                }
                Ok(())
            },
            |_| Ok("unexpected".into()),
            || Ok(()),
        );
        assert!(result.unwrap_err().message.contains("rollback failed"));
    }
    #[test]
    fn formats_current_mode_and_fractional_refresh() {
        assert_eq!(
            format_output_mode(3840, 2160, 120, 1, true).unwrap(),
            "3840×2160 · 120Hz · HDR"
        );
        assert_eq!(
            format_output_mode(1920, 1080, 60000, 1001, false).unwrap(),
            "1920×1080 · 59.94Hz"
        );
        assert!(format_output_mode(1920, 1080, 0, 1, false).is_err());
    }
    #[test]
    #[ignore = "read-only IPolicyConfig and current audio endpoint probe"]
    fn hardware_audio_output_switch_capability_and_invalid_id() {
        assert!(
            WinAudio::is_output_switchable(),
            "IPolicyConfig unavailable"
        );
        let before = WinAudio.state().unwrap();
        assert!(WinAudio
            .set_output("ModularShell-invalid-device-no-write")
            .is_err());
        let after = WinAudio.state().unwrap();
        assert_eq!(before, after);
        eprintln!("IPolicyConfig available; invalid device rejected; default endpoint unchanged; current output mode: {:?}", WinDisplay.current_output_mode());
    }

    #[test]
    fn volume_restores_after_readback_or_endpoint_failure() {
        use std::cell::Cell;
        for fail_readback in [true, false] {
            let value = Cell::new(0.25_f32);
            let fail = Cell::new(fail_readback);
            let result = update_volume(
                0.25,
                0.75,
                |v| {
                    value.set(v);
                    Ok(())
                },
                || {
                    if fail.replace(false) {
                        Err(PortError::new(ErrorCode::Io, "read failed", false))
                    } else {
                        Ok(value.get())
                    }
                },
                || Err(PortError::new(ErrorCode::Io, "endpoint changed", false)),
            );
            assert!(result.is_err());
            assert_eq!(value.get(), 0.25);
        }
    }
    #[test]
    fn volume_restore_failure_is_reported() {
        use std::cell::Cell;
        let value = Cell::new(0.25_f32);
        let result = update_volume(
            0.25,
            0.75,
            |v| {
                if v == 0.25 {
                    Err(PortError::new(ErrorCode::Io, "restore refused", false))
                } else {
                    value.set(v);
                    Ok(())
                }
            },
            || Ok(value.get()),
            || Err(PortError::new(ErrorCode::Io, "endpoint changed", false)),
        );
        assert!(result.unwrap_err().message.contains("restore failed"));
    }
    #[test]
    fn compares_full_topology_and_ignores_only_requested_mode() {
        use windows::Win32::Devices::Display::*;
        let make = |id: u32| {
            let mut path = DISPLAYCONFIG_PATH_INFO::default();
            path.sourceInfo.id = id;
            path.targetInfo.id = id;
            path.sourceInfo.Anonymous.modeInfoIdx = id;
            path.targetInfo.Anonymous.modeInfoIdx = u32::MAX;
            path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            };
            path
        };
        let make_mode = || DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                    width: 1920,
                    height: 1080,
                    ..Default::default()
                },
            },
            ..Default::default()
        };
        let before = DisplayTopology {
            paths: vec![make(0), make(1)],
            modes: vec![make_mode(), make_mode()],
        };
        let mut after = before.clone();
        let mut changed = unsafe { after.modes[1].Anonymous.sourceMode };
        changed.width = 1280;
        after.modes[1].Anonymous.sourceMode = changed;
        assert!(!matches_except(&before, &after, None));
        assert!(matches_except(&before, &after, Some(1)));
        assert!(target_path_stable(&before, &after, 1));
        let mut other = unsafe { after.modes[0].Anonymous.sourceMode };
        other.position.x += 1;
        after.modes[0].Anonymous.sourceMode = other;
        assert!(!matches_except(&before, &after, Some(1)));
        after.paths[0].targetInfo.id = 10;
        assert!(!same_topology(&before, &after));
    }
    #[test]
    fn hdr_layout_and_fractional_mode_comparison() {
        assert_eq!(std::mem::size_of::<AdvancedColorInfo2>(), 36);
        assert_eq!(std::mem::size_of::<SetHdrState>(), 24);
        let a = shell_core::ports::DisplayMode {
            id: "a".into(),
            width: 1920,
            height: 1080,
            refresh_numerator: 60000,
            refresh_denominator: 1001,
        };
        let mut b = a.clone();
        b.refresh_numerator *= 2;
        b.refresh_denominator *= 2;
        assert!(mode_equal(&a, &b));
        b.refresh_denominator = 2000;
        assert!(!mode_equal(&a, &b));
    }
    #[test]
    fn missing_default_is_distinct_from_other_audio_errors() {
        let missing: PortResult<()> = Err(PortError::new(ErrorCode::NotFound, "missing", false));
        assert!(optional_default(missing).unwrap().is_none());
        let denied: PortResult<()> = Err(PortError::new(ErrorCode::AccessDenied, "denied", false));
        assert_eq!(
            optional_default(denied).unwrap_err().code,
            ErrorCode::AccessDenied
        );
    }
    #[test]
    #[ignore = "requires an active Windows display"]
    fn reads_current_real_display_configuration() {
        let display = WinDisplay.capabilities().unwrap();
        assert!(!display.displays.is_empty());
        for state in display.current {
            let device = display
                .displays
                .iter()
                .find(|d| d.id == state.display_id)
                .unwrap();
            assert!(device.modes.iter().any(|m| m.id == state.mode_id
                && m.refresh_numerator > 0
                && m.refresh_denominator > 0));
        }
    }
    #[test]
    fn invalid_volume_and_output_switch_do_not_change_system_settings() {
        let audio = WinAudio;
        assert_eq!(
            audio.set_volume(f32::NAN).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(
            audio.set_volume(1.1).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(
            audio.set_output("").unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
    #[test]
    #[ignore = "requires a Windows audio output"]
    fn current_user_can_read_real_audio_devices_and_volume() {
        let audio = WinAudio;
        let state = audio.state().unwrap();
        let devices = audio.devices().unwrap();
        assert!(state
            .scalar
            .is_some_and(|scalar| (0.0..=1.0).contains(&scalar)));
        assert!(
            devices
                .iter()
                .any(|device| device.is_default
                    && Some(&device.device_id) == state.output_id.as_ref())
        );
    }
}
