//! Standard-user power requests with scoped token privilege changes.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{PortResult, PowerKind},
};
use std::sync::Mutex;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_NOT_ALL_ASSIGNED,
            ERROR_SUCCESS, HANDLE, LUID,
        },
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            Power::{IsPwrSuspendAllowed, SetSuspendState},
            Shutdown::{
                InitiateSystemShutdownExW, SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
};

static PRIVILEGE_LOCK: Mutex<()> = Mutex::new(());

fn win32_error(operation: &str, code: u32) -> PortError {
    let kind = if code == ERROR_ACCESS_DENIED.0 || code == ERROR_NOT_ALL_ASSIGNED.0 {
        ErrorCode::AccessDenied
    } else {
        ErrorCode::Io
    };
    PortError::new(kind, format!("{operation} failed (Win32 {code})"), false)
}

struct Token(HANDLE);
impl Drop for Token {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct EnabledPrivilege {
    token: Token,
    previous: TOKEN_PRIVILEGES,
    restored: bool,
}
impl EnabledPrivilege {
    fn restore(&mut self) -> PortResult<()> {
        unsafe { SetLastError(ERROR_SUCCESS) };
        unsafe { AdjustTokenPrivileges(self.token.0, false, Some(&self.previous), 0, None, None) }
            .map_err(|error| {
                win32_error("Restore shutdown privilege", error.code().0 as u32 & 0xffff)
            })?;
        let last = unsafe { GetLastError() };
        if last == ERROR_NOT_ALL_ASSIGNED {
            return Err(win32_error("Restore shutdown privilege", last.0));
        }
        self.restored = true;
        Ok(())
    }
}
impl Drop for EnabledPrivilege {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.restore();
        }
    }
}

fn with_shutdown_privilege<T>(operation: impl FnOnce() -> PortResult<T>) -> PortResult<T> {
    let _lock = PRIVILEGE_LOCK
        .lock()
        .map_err(|_| PortError::new(ErrorCode::Io, "Power privilege lock poisoned", false))?;
    let mut handle = HANDLE::default();
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut handle,
        )
    }
    .map_err(|error| win32_error("Open power token", error.code().0 as u32 & 0xffff))?;
    let token = Token(handle);
    let mut luid = LUID::default();
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid) }
        .map_err(|error| win32_error("Find shutdown privilege", error.code().0 as u32 & 0xffff))?;
    let enable = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    let mut previous = TOKEN_PRIVILEGES::default();
    let mut previous_len = 0;
    unsafe { SetLastError(ERROR_SUCCESS) };
    unsafe {
        AdjustTokenPrivileges(
            token.0,
            false,
            Some(&enable),
            std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
            Some(&mut previous),
            Some(&mut previous_len),
        )
    }
    .map_err(|error| win32_error("Enable shutdown privilege", error.code().0 as u32 & 0xffff))?;
    let last = unsafe { GetLastError() };
    if last == ERROR_NOT_ALL_ASSIGNED {
        return Err(win32_error("Enable shutdown privilege", last.0));
    }
    let mut privilege = EnabledPrivilege {
        token,
        previous,
        restored: false,
    };
    let result = operation();
    match (result, privilege.restore()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(operation), Ok(())) => Err(operation),
        (Ok(_), Err(restore)) => Err(restore),
        (Err(operation), Err(restore)) => Err(PortError::new(
            restore.code,
            format!("{}; {}", operation.message, restore.message),
            false,
        )),
    }
}

/// Requests an OS action; caller owns user confirmation and activity policy.
pub fn request_power(kind: PowerKind) -> PortResult<()> {
    match kind {
        PowerKind::Sleep => {
            if !unsafe { IsPwrSuspendAllowed() } {
                return Err(PortError::new(
                    ErrorCode::Unsupported,
                    "Windows sleep is unavailable",
                    false,
                ));
            }
            with_shutdown_privilege(|| {
                if unsafe { SetSuspendState(false, false, false) } {
                    Ok(())
                } else {
                    Err(win32_error("Suspend system", unsafe { GetLastError() }.0))
                }
            })
        }
        PowerKind::Shutdown | PowerKind::Restart => with_shutdown_privilege(|| {
            unsafe {
                InitiateSystemShutdownExW(
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                    false,
                    kind == PowerKind::Restart,
                    SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER,
                )
            }
            .map_err(|error| win32_error("Request system shutdown", error.code().0 as u32 & 0xffff))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::{GetTokenInformation, TokenPrivileges};

    fn current_shutdown_attributes() -> Option<u32> {
        let mut handle = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle).unwrap() };
        let token = Token(handle);
        let mut size = 0u32;
        let _ = unsafe { GetTokenInformation(token.0, TokenPrivileges, None, 0, &mut size) };
        let mut words = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        unsafe {
            GetTokenInformation(
                token.0,
                TokenPrivileges,
                Some(words.as_mut_ptr().cast()),
                size,
                &mut size,
            )
            .unwrap();
        }
        let privileges = words.as_ptr().cast::<TOKEN_PRIVILEGES>();
        let count = unsafe { (*privileges).PrivilegeCount } as usize;
        let offset = std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges);
        assert!(count <= (size as usize - offset) / std::mem::size_of::<LUID_AND_ATTRIBUTES>());
        let entries = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*privileges).Privileges).cast::<LUID_AND_ATTRIBUTES>(),
                count,
            )
        };
        let mut expected = LUID::default();
        unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut expected).unwrap() };
        entries
            .iter()
            .find(|entry| {
                entry.Luid.LowPart == expected.LowPart && entry.Luid.HighPart == expected.HighPart
            })
            .map(|entry| entry.Attributes.0)
    }

    #[test]
    fn privilege_is_enabled_only_around_the_operation() {
        let before = current_shutdown_attributes();
        let result: PortResult<()> = with_shutdown_privilege(|| {
            assert_ne!(
                current_shutdown_attributes().unwrap() & SE_PRIVILEGE_ENABLED.0,
                0
            );
            Err(PortError::new(ErrorCode::Io, "Simulated failure", false))
        });
        if before.is_none() {
            assert_eq!(result.unwrap_err().code, ErrorCode::AccessDenied);
        } else {
            assert_eq!(result.unwrap_err().message, "Simulated failure");
        }
        assert_eq!(current_shutdown_attributes(), before);
    }
}
