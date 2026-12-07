use shell_core::{
    error::{ErrorCode, PortError},
    ports::{PortResult, WindowPlatform},
};
use std::{marker::PhantomData, rc::Rc};
use windows::Win32::{
    Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, HWND},
    Graphics::Dwm::DwmFlush,
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, SetWindowLongPtrW, SetWindowPos,
        GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        SWP_NOZORDER, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    },
};

/// A host-owned HWND, used only on the window's UI thread.
pub struct WinWindowPlatform {
    hwnd: HWND,
    _ui_thread: PhantomData<Rc<()>>,
}

fn last_error(operation: &str) -> PortError {
    let code = unsafe { GetLastError() }.0;
    PortError::new(
        ErrorCode::Io,
        format!("{operation} failed (Win32 {code})"),
        false,
    )
}

impl WinWindowPlatform {
    pub fn new(hwnd: HWND) -> PortResult<Self> {
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
            || unsafe { GetWindowThreadProcessId(hwnd, None) } != unsafe { GetCurrentThreadId() }
        {
            return Err(PortError::new(
                ErrorCode::InvalidArgument,
                "Window must belong to the current UI thread",
                false,
            ));
        }
        Ok(Self {
            hwnd,
            _ui_thread: PhantomData,
        })
    }
}

impl WindowPlatform for WinWindowPlatform {
    fn set_overlay_interactive(&self, interactive: bool) -> PortResult<()> {
        unsafe { SetLastError(ERROR_SUCCESS) };
        let original = unsafe { GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) };
        if original == 0 && unsafe { GetLastError() } != ERROR_SUCCESS {
            return Err(last_error("Read overlay style"));
        }
        let bits = (WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) as isize;
        let updated = if interactive {
            original & !bits
        } else {
            original | bits
        };
        unsafe { SetLastError(ERROR_SUCCESS) };
        let previous = unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, updated) };
        if previous == 0 && unsafe { GetLastError() } != ERROR_SUCCESS {
            return Err(last_error("Set overlay style"));
        }
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED
                    | SWP_NOACTIVATE
                    | SWP_NOMOVE
                    | SWP_NOOWNERZORDER
                    | SWP_NOSIZE
                    | SWP_NOZORDER,
            )
        }
        .map_err(|e| {
            PortError::new(
                ErrorCode::Io,
                format!(
                    "Apply overlay style failed (HRESULT 0x{:08X})",
                    e.code().0 as u32
                ),
                false,
            )
        })
    }

    fn composition_barrier(&self) -> PortResult<()> {
        unsafe { DwmFlush() }.map_err(|e| {
            PortError::new(
                ErrorCode::Io,
                format!("DWM flush failed (HRESULT 0x{:08X})", e.code().0 as u32),
                false,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        core::w,
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetForegroundWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
            WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
        },
    };

    #[test]
    fn native_window_switches_overlay_styles() {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("shell test"),
                WINDOW_STYLE(0),
                0,
                0,
                40,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let window = WinWindowPlatform::new(hwnd).unwrap();
        window.set_overlay_interactive(false).unwrap();
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(style & WS_EX_TRANSPARENT.0, 0);
        assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
        window.set_overlay_interactive(true).unwrap();
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(style & (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0), 0);
        window.composition_barrier().unwrap();
        unsafe { DestroyWindow(hwnd).unwrap() };
    }

    #[test]
    #[ignore = "requires an interactive desktop with a stable foreground window"]
    fn visible_overlay_style_switch_does_not_activate_it() {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("shell focus test"),
                WS_POPUP | WS_VISIBLE,
                -32000,
                -32000,
                40,
                40,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let foreground = unsafe { GetForegroundWindow() };
        let window = WinWindowPlatform::new(hwnd).unwrap();
        window.set_overlay_interactive(false).unwrap();
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        window.set_overlay_interactive(true).unwrap();
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        unsafe { DestroyWindow(hwnd).unwrap() };
    }
}
