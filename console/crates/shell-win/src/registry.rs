//! Current-user registry reads used for launcher discovery and runtime evidence.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{PortResult, RegistryReader},
};
use std::{io, path::PathBuf};
use winreg::{
    enums::{HKEY_CURRENT_USER, REG_DWORD, REG_EXPAND_SZ, REG_SZ},
    RegKey, RegValue,
};

#[derive(Default)]
pub struct WinRegistryReader;

fn registry_error(error: io::Error) -> PortError {
    let code = match error.kind() {
        io::ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
        io::ErrorKind::InvalidData => ErrorCode::Corrupt,
        _ => ErrorCode::Io,
    };
    PortError::new(code, format!("Registry read failed: {error}"), false)
}

fn read_value(subkey: &str, name: &str) -> PortResult<Option<RegValue<'static>>> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    match user
        .open_subkey(subkey)
        .and_then(|key| key.get_raw_value(name))
    {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(registry_error(error)),
    }
}

fn as_string(value: &RegValue) -> PortResult<String> {
    if !matches!(value.vtype, REG_SZ | REG_EXPAND_SZ) {
        return Err(PortError::new(
            ErrorCode::Corrupt,
            "Registry value is not a string",
            false,
        ));
    }
    let (chunks, remainder) = value.bytes.as_ref().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(PortError::new(
            ErrorCode::Corrupt,
            "Registry string has an invalid length",
            false,
        ));
    }
    let mut units: Vec<u16> = chunks.iter().copied().map(u16::from_le_bytes).collect();
    while units.last() == Some(&0) {
        units.pop();
    }
    String::from_utf16(&units).map_err(|_| {
        PortError::new(
            ErrorCode::Corrupt,
            "Registry string contains invalid UTF-16",
            false,
        )
    })
}

fn as_u32(value: &RegValue) -> PortResult<u32> {
    match value.vtype {
        REG_DWORD => {
            let bytes: [u8; 4] = value.bytes.as_ref().try_into().map_err(|_| {
                PortError::new(
                    ErrorCode::Corrupt,
                    "Registry DWORD has an invalid length",
                    false,
                )
            })?;
            Ok(u32::from_le_bytes(bytes))
        }
        REG_SZ | REG_EXPAND_SZ => as_string(value)?.trim().parse().map_err(|_| {
            PortError::new(
                ErrorCode::Corrupt,
                "Registry value is not a decimal DWORD",
                false,
            )
        }),
        _ => Err(PortError::new(
            ErrorCode::Corrupt,
            "Registry value is not a DWORD or decimal string",
            false,
        )),
    }
}

impl RegistryReader for WinRegistryReader {
    fn read_hkcu_string(&self, subkey: &str, name: &str) -> PortResult<Option<String>> {
        read_value(subkey, name)?
            .as_ref()
            .map(as_string)
            .transpose()
    }
    fn read_hkcu_u32(&self, subkey: &str, name: &str) -> PortResult<Option<u32>> {
        read_value(subkey, name)?.as_ref().map(as_u32).transpose()
    }
    fn steam_install_root(&self) -> PortResult<Option<PathBuf>> {
        Ok(self
            .read_hkcu_string(r"Software\Valve\Steam", "SteamPath")?
            .map(PathBuf::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::types::ToRegValue;

    #[test]
    fn steam_running_accepts_dword_and_decimal_string() {
        assert_eq!(as_u32(&1234u32.to_reg_value()).unwrap(), 1234);
        assert_eq!(as_u32(&"1234".to_reg_value()).unwrap(), 1234);
        assert_eq!(
            as_u32(&"not a number".to_reg_value()).unwrap_err().code,
            ErrorCode::Corrupt
        );
        let broken = RegValue {
            bytes: vec![1, 2, 3].into(),
            vtype: REG_DWORD,
        };
        assert_eq!(as_u32(&broken).unwrap_err().code, ErrorCode::Corrupt);
    }

    #[test]
    fn absent_key_is_none() {
        let registry = WinRegistryReader;
        let missing = r"Software\ModularShell\nonexistent-registry-test";
        assert!(registry
            .read_hkcu_string(missing, "no-value")
            .unwrap()
            .is_none());
        assert!(registry
            .read_hkcu_u32(missing, "no-value")
            .unwrap()
            .is_none());
    }
}
