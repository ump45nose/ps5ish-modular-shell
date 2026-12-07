//! Enumerate the current user's package and launchable application metadata via WinRT.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{InstalledApp, InstalledAppsInspector, PortResult},
};
use std::{path::PathBuf, thread};
use windows::{
    core::HSTRING,
    Management::Deployment::PackageManager,
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, E_ACCESSDENIED},
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    },
};

#[derive(Default)]
pub struct WinInstalledAppsInspector;

fn winrt_error(operation: &str, error: windows::core::Error) -> PortError {
    let code = if error.code() == E_ACCESSDENIED {
        ErrorCode::AccessDenied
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
fn missing(error: &windows::core::Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
        || error.code() == ERROR_PATH_NOT_FOUND.to_hresult()
}
struct RuntimeGuard;
impl RuntimeGuard {
    fn initialize() -> PortResult<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .map_err(|error| winrt_error("Initialize WinRT", error))?;
        Ok(Self)
    }
}
impl Drop for RuntimeGuard {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn enumerate() -> PortResult<Vec<InstalledApp>> {
    let _runtime = RuntimeGuard::initialize()?;
    let manager =
        PackageManager::new().map_err(|error| winrt_error("Create package manager", error))?;
    let packages = manager
        .FindPackagesByUserSecurityId(&HSTRING::new())
        .map_err(|error| winrt_error("Enumerate current user packages", error))?;
    let iterator = packages
        .First()
        .map_err(|error| winrt_error("Start package enumeration", error))?;
    let mut result = Vec::new();
    while iterator
        .HasCurrent()
        .map_err(|error| winrt_error("Read package enumeration", error))?
    {
        let package = iterator
            .Current()
            .map_err(|error| winrt_error("Read package", error))?;
        let is_framework = package
            .IsFramework()
            .map_err(|error| winrt_error("Read package type", error))?;
        let is_resource = package
            .IsResourcePackage()
            .map_err(|error| winrt_error("Read package type", error))?;
        if !is_framework && !is_resource {
            let family = package
                .Id()
                .and_then(|id| id.FamilyName())
                .map_err(|error| winrt_error("Read package identity", error))?;
            let name = package
                .DisplayName()
                .map_err(|error| winrt_error("Read package name", error))?;
            let location = match package.InstalledLocation().and_then(|folder| folder.Path()) {
                Ok(path) if !path.is_empty() => Some(PathBuf::from(path.to_os_string())),
                Ok(_) => None,
                Err(error) if missing(&error) => None,
                Err(error) => return Err(winrt_error("Read package location", error)),
            };
            let entries = package
                .GetAppListEntriesAsync()
                .and_then(|operation| operation.join())
                .map_err(|error| winrt_error("Read package applications", error))?;
            let count = entries
                .Size()
                .map_err(|error| winrt_error("Read application count", error))?;
            let mut aumids = Vec::with_capacity(count as usize);
            for index in 0..count {
                let entry = entries
                    .GetAt(index)
                    .map_err(|error| winrt_error("Read application", error))?;
                let aumid = entry
                    .AppUserModelId()
                    .map_err(|error| winrt_error("Read application identity", error))?;
                let aumid = aumid.to_string_lossy();
                if aumid.is_empty() {
                    return Err(PortError::new(
                        ErrorCode::Corrupt,
                        "Package returned an empty application identity",
                        false,
                    ));
                }
                aumids.push(aumid);
            }
            aumids.sort_unstable();
            aumids.dedup();
            if !aumids.is_empty() {
                result.push(InstalledApp {
                    package_family: family.to_string_lossy(),
                    install_location: location,
                    display_name: name.to_string_lossy(),
                    aumids,
                });
            }
        }
        iterator
            .MoveNext()
            .map_err(|error| winrt_error("Advance package enumeration", error))?;
    }
    Ok(result)
}

impl InstalledAppsInspector for WinInstalledAppsInspector {
    fn list_current_user_apps(&self) -> PortResult<Vec<InstalledApp>> {
        thread::Builder::new()
            .name("shell-appx".into())
            .spawn(enumerate)
            .map_err(|error| {
                PortError::new(
                    ErrorCode::Io,
                    format!("Cannot start package enumeration: {error}"),
                    true,
                )
            })?
            .join()
            .map_err(|_| {
                PortError::new(ErrorCode::Io, "Package enumeration thread failed", false)
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a Windows profile with at least one launchable package"]
    fn current_user_packages_include_real_launchable_entries() {
        let packages = WinInstalledAppsInspector.list_current_user_apps().unwrap();
        assert!(packages
            .iter()
            .any(|package| !package.package_family.is_empty() && !package.aumids.is_empty()));
    }
    #[test]
    fn missing_and_access_denied_are_distinct() {
        assert!(missing(&windows::core::Error::from(
            ERROR_PATH_NOT_FOUND.to_hresult()
        )));
        assert!(!missing(&windows::core::Error::from(E_ACCESSDENIED)));
        assert_eq!(
            winrt_error("test", windows::core::Error::from(E_ACCESSDENIED)).code,
            ErrorCode::AccessDenied
        );
    }
}
