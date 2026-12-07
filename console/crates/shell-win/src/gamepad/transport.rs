//! Determine HID bus from the actual device interface and its device-node ancestry.
use shell_core::ports::ControllerTransport;
use std::{ffi::CStr, mem::size_of};
use windows::{
    core::PCWSTR,
    Win32::Devices::{
        DeviceAndDriverInstallation::{
            CM_Get_DevNode_PropertyW, CM_Get_Parent, SetupDiCreateDeviceInfoList,
            SetupDiDestroyDeviceInfoList, SetupDiGetDeviceInterfaceDetailW,
            SetupDiOpenDeviceInterfaceW, CR_SUCCESS, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
            SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
        },
        Properties::{DEVPKEY_Device_EnumeratorName, DEVPROPTYPE, DEVPROP_TYPE_STRING},
    },
};

struct DeviceInfo(HDEVINFO);
impl Drop for DeviceInfo {
    fn drop(&mut self) {
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn query(path: &CStr) -> Result<ControllerTransport, String> {
    let text = path
        .to_str()
        .map_err(|_| "SDL device path is not UTF-8".to_owned())?;
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let set = DeviceInfo(
        unsafe { SetupDiCreateDeviceInfoList(None, None) }.map_err(|error| {
            format!(
                "Cannot create device information set (0x{:08X})",
                error.code().0 as u32
            )
        })?,
    );
    let mut interface = SP_DEVICE_INTERFACE_DATA {
        cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
        ..Default::default()
    };
    unsafe { SetupDiOpenDeviceInterfaceW(set.0, PCWSTR(wide.as_ptr()), 0, Some(&mut interface)) }
        .map_err(|error| {
        format!(
            "Cannot open HID device interface (0x{:08X})",
            error.code().0 as u32
        )
    })?;
    let mut needed = 0;
    let _ = unsafe {
        SetupDiGetDeviceInterfaceDetailW(set.0, &interface, None, 0, Some(&mut needed), None)
    };
    if needed < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 || needed > 65536 {
        return Err("HID interface detail has an invalid size".into());
    }
    let mut buffer = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    let detail = buffer
        .as_mut_ptr()
        .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    unsafe { (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
    let mut info = SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            set.0,
            &interface,
            Some(detail),
            needed,
            None,
            Some(&mut info),
        )
    }
    .map_err(|error| {
        format!(
            "Cannot query HID device node (0x{:08X})",
            error.code().0 as u32
        )
    })?;
    let mut node = info.DevInst;
    for _ in 0..32 {
        let mut property_type = DEVPROPTYPE::default();
        let mut data = [0u16; 512];
        let mut bytes = size_of::<[u16; 512]>() as u32;
        let status = unsafe {
            CM_Get_DevNode_PropertyW(
                node,
                &DEVPKEY_Device_EnumeratorName,
                &mut property_type,
                Some(data.as_mut_ptr().cast()),
                &mut bytes,
                0,
            )
        };
        if status != CR_SUCCESS {
            return Err(format!(
                "Cannot read HID bus metadata (configuration error {})",
                status.0
            ));
        }
        if property_type != DEVPROP_TYPE_STRING
            || bytes as usize > size_of::<[u16; 512]>()
            || !bytes.is_multiple_of(2)
        {
            return Err("HID bus metadata is invalid".into());
        }
        let end = data
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(data.len());
        let enumerator = String::from_utf16(&data[..end])
            .map_err(|_| "HID bus metadata is not UTF-16".to_owned())?;
        if enumerator.eq_ignore_ascii_case("USB") {
            return Ok(ControllerTransport::Usb);
        }
        if enumerator.eq_ignore_ascii_case("BTHENUM")
            || enumerator.eq_ignore_ascii_case("BTHLEDEVICE")
        {
            return Ok(ControllerTransport::Bluetooth);
        }
        let mut parent = 0;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            break;
        }
        node = parent;
    }
    Err("HID bus metadata does not identify USB or Bluetooth".into())
}
pub(super) fn transport(path: Option<&CStr>) -> (ControllerTransport, Option<String>) {
    match path.map(query) {
        Some(Ok(transport)) => (transport, None),
        Some(Err(reason)) => (ControllerTransport::Unknown, Some(reason)),
        None => (
            ControllerTransport::Unknown,
            Some("SDL did not provide a device interface path".into()),
        ),
    }
}
