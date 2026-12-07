//! Optional vendor sensors, loaded only from the trusted Windows system directory.
use std::{ffi::c_void, mem::size_of};
use windows::{
    core::{PCSTR, PCWSTR},
    Wdk::Graphics::Direct3D::{
        D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
        D3DKMT_ADAPTERADDRESS, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
        D3DKMT_QUERYADAPTERINFO, KMTQAITYPE_ADAPTERADDRESS,
    },
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        Graphics::{
            Dxgi::{
                CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
            },
            Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_PRIMARY_DEVICE},
        },
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
    },
};

#[derive(Debug, Default, Clone, Copy)]
pub struct GpuSensors {
    pub temperature_c: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u8>,
}
impl GpuSensors {
    fn available(self) -> bool {
        self.temperature_c.is_some()
            || self.power_w.is_some()
            || self.fan_rpm.is_some()
            || self.fan_percent.is_some()
    }
}
struct Library(HMODULE);
impl Library {
    fn load(name: &str) -> Option<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .ok()
            .map(Self)
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}
macro_rules! symbol {
    ($lib:expr, $name:literal, $ty:ty) => {{
        unsafe { GetProcAddress($lib.0, PCSTR(concat!($name, "\0").as_ptr())) }
            .map(|p| unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p) })
    }};
}

// ABI and sensor indices: AMD GPUOpen display-library/include/adl_structures.h
// and adl_defines.h (ADLPMLogDataOutput, AdapterInfo). ADL uses the C ABI.
#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    driver: [u8; 256],
    driver_ext: [u8; 256],
    pnp: [u8; 256],
    os_display: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sensor {
    supported: i32,
    value: i32,
}
#[repr(C)]
struct PmLog {
    size: i32,
    sensors: [Sensor; 256],
}
type AdlDestroy = unsafe extern "C" fn(*mut c_void) -> i32;
type AdlQuery = unsafe extern "C" fn(*mut c_void, i32, *mut PmLog) -> i32;
#[link(name = "msvcrt")]
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}
unsafe extern "C" fn adl_allocate(bytes: i32) -> *mut c_void {
    if bytes <= 0 {
        std::ptr::null_mut()
    } else {
        unsafe { malloc(bytes as usize) }
    }
}
struct Adl {
    context: *mut c_void,
    adapter: i32,
    query: AdlQuery,
    destroy: AdlDestroy,
    _library: Library,
}
fn primary_display_name() -> String {
    let mut display = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    for index in 0..64 {
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut display, 0) }.as_bool() {
            break;
        }
        if display.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE) {
            let end = display
                .DeviceName
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(display.DeviceName.len());
            return String::from_utf16_lossy(&display.DeviceName[..end]);
        }
    }
    String::new()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PciAddress {
    bus: u32,
    device: u32,
    function: u32,
}
#[derive(Debug)]
struct PrimaryGpu {
    vendor: u32,
    pci: PciAddress,
    display: String,
}
fn primary_gpu() -> Option<PrimaryGpu> {
    let display = primary_display_name();
    if display.is_empty() {
        return None;
    }
    let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok()?;
    let mut selected = None;
    for index in 0..256 {
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => return None,
        };
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        for index in 0..64 {
            let output = match unsafe { adapter.EnumOutputs(index) } {
                Ok(output) => output,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => return None,
            };
            let output = unsafe { output.GetDesc() }.ok()?;
            let end = output
                .DeviceName
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(output.DeviceName.len());
            if output.AttachedToDesktop.as_bool()
                && String::from_utf16_lossy(&output.DeviceName[..end])
                    .eq_ignore_ascii_case(&display)
            {
                if selected.is_some_and(|(luid, _)| luid != desc.AdapterLuid) {
                    return None;
                }
                selected = Some((desc.AdapterLuid, desc.VendorId));
            }
        }
    }
    let (luid, vendor) = selected?;
    let mut opened = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        ..Default::default()
    };
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut opened) }.0 < 0 {
        return None;
    }
    let mut address = D3DKMT_ADAPTERADDRESS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: opened.hAdapter,
        Type: KMTQAITYPE_ADAPTERADDRESS,
        pPrivateDriverData: (&mut address as *mut D3DKMT_ADAPTERADDRESS).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_ADAPTERADDRESS>() as u32,
    };
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    let closed = unsafe {
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: opened.hAdapter,
        })
    };
    if status.0 < 0 || closed.0 < 0 {
        return None;
    }
    Some(PrimaryGpu {
        vendor,
        pci: PciAddress {
            bus: address.BusNumber,
            device: address.DeviceNumber,
            function: address.FunctionNumber,
        },
        display,
    })
}
fn matching_index(
    target: PciAddress,
    candidates: impl IntoIterator<Item = (u32, PciAddress)>,
) -> Option<u32> {
    let mut matches = candidates
        .into_iter()
        .filter(|(_, address)| *address == target)
        .map(|(index, _)| index);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}
impl Adl {
    fn new(target: &PrimaryGpu) -> Option<Self> {
        let library = Library::load("atiadlxx.dll")?;
        type Create = unsafe extern "C" fn(
            unsafe extern "C" fn(i32) -> *mut c_void,
            i32,
            *mut *mut c_void,
        ) -> i32;
        type Count = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
        type Info = unsafe extern "C" fn(*mut c_void, *mut AdapterInfo, i32) -> i32;
        type Active = unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> i32;
        let create = symbol!(library, "ADL2_Main_Control_Create", Create)?;
        let destroy = symbol!(library, "ADL2_Main_Control_Destroy", AdlDestroy)?;
        let count = symbol!(library, "ADL2_Adapter_NumberOfAdapters_Get", Count)?;
        let info = symbol!(library, "ADL2_Adapter_AdapterInfo_Get", Info)?;
        let query = symbol!(library, "ADL2_New_QueryPMLogData_Get", AdlQuery)?;
        let active = symbol!(library, "ADL2_Adapter_Active_Get", Active)?;
        let mut context = std::ptr::null_mut();
        let status = unsafe { create(adl_allocate, 1, &mut context) };
        if status != 0 || context.is_null() {
            if !context.is_null() {
                unsafe {
                    destroy(context);
                }
            }
            return None;
        }
        let mut driver = Self {
            context,
            adapter: -1,
            query,
            destroy,
            _library: library,
        };
        let mut number = 0;
        if unsafe { count(context, &mut number) } != 0 || !(1..=256).contains(&number) {
            return None;
        }
        let mut adapters: Vec<AdapterInfo> = (0..number)
            .map(|_| {
                let mut row: AdapterInfo = unsafe { std::mem::zeroed() };
                row.size = size_of::<AdapterInfo>() as i32;
                row
            })
            .collect();
        if unsafe {
            info(
                context,
                adapters.as_mut_ptr(),
                (adapters.len() * size_of::<AdapterInfo>()) as i32,
            )
        } != 0
        {
            return None;
        }
        let candidates = adapters.iter().filter_map(|adapter| {
            let mut enabled = 0;
            let end = adapter
                .display
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(adapter.display.len());
            if adapter.present == 0
                || ![1002, 0x1002].contains(&adapter.vendor)
                || !String::from_utf8_lossy(&adapter.display[..end])
                    .eq_ignore_ascii_case(&target.display)
                || unsafe { active(context, adapter.index, &mut enabled) } != 0
                || enabled == 0
            {
                return None;
            }
            Some((
                u32::try_from(adapter.index).ok()?,
                PciAddress {
                    bus: u32::try_from(adapter.bus).ok()?,
                    device: u32::try_from(adapter.device).ok()?,
                    function: u32::try_from(adapter.function).ok()?,
                },
            ))
        });
        driver.adapter = matching_index(target.pci, candidates)? as i32;
        driver.sample().available().then_some(driver)
    }
    fn sample(&self) -> GpuSensors {
        let mut data = PmLog {
            size: size_of::<PmLog>() as i32,
            sensors: [Sensor::default(); 256],
        };
        if unsafe { (self.query)(self.context, self.adapter, &mut data) } != 0 {
            return GpuSensors::default();
        }
        let sensor = |index: usize, max: i32| {
            let value = data.sensors[index];
            (value.supported != 0 && (0..=max).contains(&value.value)).then_some(value.value)
        };
        GpuSensors {
            temperature_c: sensor(8, 150).map(|v| v as f32),
            power_w: sensor(73, 2000)
                .or_else(|| sensor(23, 2000))
                .map(|v| v as f32),
            fan_rpm: sensor(14, 30000).map(|v| v as u32),
            fan_percent: sensor(15, 100).map(|v| v as u8),
        }
    }
}
impl Drop for Adl {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.context);
        }
    }
}

type NvValue = unsafe extern "C" fn(*mut c_void, *mut u32) -> u32;
type NvTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
type NvShutdown = unsafe extern "C" fn() -> u32;
struct Nvml {
    device: *mut c_void,
    temperature: NvTemperature,
    power: NvValue,
    fan: NvValue,
    shutdown: NvShutdown,
    _library: Library,
}
// nvmlPciInfo_t v3 from NVIDIA's nvml.h; busId includes the PCI function.
#[repr(C)]
#[derive(Default)]
struct NvPciInfo {
    legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_subsystem_id: u32,
    bus_id: [u8; 32],
}
fn parse_pci_bus_id(id: &str) -> Option<PciAddress> {
    let (domain_bus, device_function) = id.rsplit_once(':')?;
    let (domain, bus) = domain_bus.rsplit_once(':')?;
    u32::from_str_radix(domain, 16).ok()?;
    let (device, function) = device_function.split_once('.')?;
    Some(PciAddress {
        bus: u32::from_str_radix(bus, 16).ok()?,
        device: u32::from_str_radix(device, 16).ok()?,
        function: u32::from_str_radix(function, 16).ok()?,
    })
}
impl Nvml {
    fn new(target: &PrimaryGpu) -> Option<Self> {
        let library = Library::load("nvml.dll")?;
        type Init = unsafe extern "C" fn() -> u32;
        type Handle = unsafe extern "C" fn(u32, *mut *mut c_void) -> u32;
        type Count = unsafe extern "C" fn(*mut u32) -> u32;
        type Pci = unsafe extern "C" fn(*mut c_void, *mut NvPciInfo) -> u32;
        let init = symbol!(library, "nvmlInit_v2", Init)?;
        let handle = symbol!(library, "nvmlDeviceGetHandleByIndex_v2", Handle)?;
        let count = symbol!(library, "nvmlDeviceGetCount_v2", Count)?;
        let pci = symbol!(library, "nvmlDeviceGetPciInfo_v3", Pci)?;
        let temperature = symbol!(library, "nvmlDeviceGetTemperature", NvTemperature)?;
        let power = symbol!(library, "nvmlDeviceGetPowerUsage", NvValue)?;
        let fan = symbol!(library, "nvmlDeviceGetFanSpeed", NvValue)?;
        let shutdown = symbol!(library, "nvmlShutdown", NvShutdown)?;
        if unsafe { init() } != 0 {
            return None;
        }
        let mut driver = Self {
            device: std::ptr::null_mut(),
            temperature,
            power,
            fan,
            shutdown,
            _library: library,
        };
        let mut number = 0;
        if unsafe { count(&mut number) } != 0 || !(1..=256).contains(&number) {
            return None;
        }
        let mut devices = Vec::new();
        let mut candidates = Vec::new();
        for index in 0..number {
            let mut device = std::ptr::null_mut();
            if unsafe { handle(index, &mut device) } != 0 {
                return None;
            }
            let mut info = NvPciInfo::default();
            if unsafe { pci(device, &mut info) } != 0 {
                return None;
            }
            let end = info.bus_id.iter().position(|c| *c == 0)?;
            let address = parse_pci_bus_id(std::str::from_utf8(&info.bus_id[..end]).ok()?)?;
            devices.push(device);
            candidates.push((index, address));
        }
        let index = matching_index(target.pci, candidates)?;
        driver.device = devices[index as usize];
        driver.sample().available().then_some(driver)
    }
    fn sample(&self) -> GpuSensors {
        let mut temp = 0;
        let temperature_c = (unsafe { (self.temperature)(self.device, 0, &mut temp) } == 0
            && temp <= 150)
            .then_some(temp as f32);
        let mut power = 0;
        let power_w = (unsafe { (self.power)(self.device, &mut power) } == 0 && power <= 2_000_000)
            .then_some(power as f32 / 1000.0);
        let mut fan = 0;
        let fan_percent =
            (unsafe { (self.fan)(self.device, &mut fan) } == 0 && fan <= 100).then_some(fan as u8);
        GpuSensors {
            temperature_c,
            power_w,
            fan_percent,
            fan_rpm: None,
        }
    }
}
impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}

enum Driver {
    Amd(Adl),
    Nvidia(Nvml),
}
pub struct GpuTelemetry(Driver);
impl GpuTelemetry {
    pub fn new() -> Option<Self> {
        let target = primary_gpu()?;
        match target.vendor {
            0x1002 => Adl::new(&target).map(Driver::Amd),
            0x10de => Nvml::new(&target).map(Driver::Nvidia),
            _ => None,
        }
        .map(Self)
    }
    pub fn sample(&self) -> GpuSensors {
        match &self.0 {
            Driver::Amd(driver) => driver.sample(),
            Driver::Nvidia(driver) => driver.sample(),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amd_abi_matches_published_c_structures() {
        assert_eq!(size_of::<AdapterInfo>(), 1572);
        assert_eq!(size_of::<PmLog>(), 2052);
        assert_eq!(size_of::<NvPciInfo>(), 68);
        assert_eq!(size_of::<D3DKMT_ADAPTERADDRESS>(), 12);
    }
    #[test]
    fn pci_identity_selects_nonzero_index_and_rejects_ambiguity() {
        let main = PciAddress {
            bus: 3,
            device: 0,
            function: 0,
        };
        let other = PciAddress {
            bus: 1,
            device: 0,
            function: 0,
        };
        assert_eq!(matching_index(main, [(0, other), (1, main)]), Some(1));
        assert_eq!(matching_index(main, [(0, other)]), None);
        assert_eq!(matching_index(main, [(0, main), (1, main)]), None);
        assert_eq!(parse_pci_bus_id("00000000:03:00.0"), Some(main));
        assert!(parse_pci_bus_id("unknown").is_none());
    }
    #[test]
    #[ignore = "reads this machine's vendor GPU driver sensors"]
    fn hardware_vendor_gpu_sensors() {
        eprintln!("Windows primary DXGI GPU identity: {:?}", primary_gpu());
        let driver = GpuTelemetry::new().expect("AMD ADL2 or NVIDIA NVML sensors unavailable");
        let sample = driver.sample();
        eprintln!("GPU vendor sensors: {sample:?}");
        assert!(sample
            .temperature_c
            .is_some_and(|v| (25.0..=100.0).contains(&v)));
        assert!(sample.power_w.is_some_and(|v| v >= 0.0));
        assert!(sample.fan_rpm.is_some() || sample.fan_percent.is_some());
    }
}
