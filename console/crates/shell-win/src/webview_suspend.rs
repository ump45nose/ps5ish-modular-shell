use shell_core::{
    error::{ErrorCode, PortError},
    ports::{PortResult, SuspendCompletion, VisibleMemoryLevel, WebviewLifecycle},
};
use std::cell::RefCell;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, ICoreWebView2TrySuspendCompletedHandler,
    ICoreWebView2TrySuspendCompletedHandler_Impl, ICoreWebView2_19, ICoreWebView2_3,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use windows::core::{implement, Interface, BOOL, HRESULT};

type SuspendCallback = Box<dyn FnOnce(SuspendCompletion)>;

#[implement(ICoreWebView2TrySuspendCompletedHandler)]
struct SuspendHandler {
    epoch: u64,
    completion: RefCell<Option<SuspendCallback>>,
}

impl ICoreWebView2TrySuspendCompletedHandler_Impl for SuspendHandler_Impl {
    fn Invoke(&self, hresult: HRESULT, success: BOOL) -> windows::core::Result<()> {
        if let Some(completion) = self.completion.borrow_mut().take() {
            completion(SuspendCompletion {
                epoch: self.epoch,
                hresult: hresult.0,
                success: success.as_bool(),
            });
        }
        Ok(())
    }
}

/// The controller and its interfaces remain on the creating UI thread.
pub struct WebView2Lifecycle {
    controller: ICoreWebView2Controller,
    suspend: ICoreWebView2_3,
    memory: Option<ICoreWebView2_19>,
}

fn com_error(operation: &str, error: windows::core::Error) -> PortError {
    PortError::new(
        ErrorCode::Io,
        format!(
            "{operation} failed (HRESULT 0x{:08X})",
            error.code().0 as u32
        ),
        false,
    )
}

impl WebView2Lifecycle {
    pub fn new(controller: ICoreWebView2Controller) -> PortResult<Self> {
        let webview =
            unsafe { controller.CoreWebView2() }.map_err(|e| com_error("Get WebView2", e))?;
        let suspend = webview
            .cast()
            .map_err(|e| com_error("Query WebView2 suspend", e))?;
        let memory = match webview.cast() {
            Ok(value) => Some(value),
            Err(error) if error.code() == windows::Win32::Foundation::E_NOINTERFACE => None,
            Err(error) => return Err(com_error("Query WebView2 memory target", error)),
        };
        Ok(Self {
            controller,
            suspend,
            memory,
        })
    }
}

impl WebviewLifecycle for WebView2Lifecycle {
    fn set_visible(&self, visible: bool) -> PortResult<()> {
        unsafe { self.controller.SetIsVisible(visible) }
            .map_err(|e| com_error("Set WebView2 visibility", e))
    }

    fn try_suspend(
        &self,
        epoch: u64,
        completion: Box<dyn FnOnce(SuspendCompletion)>,
    ) -> PortResult<()> {
        let handler: ICoreWebView2TrySuspendCompletedHandler = SuspendHandler {
            epoch,
            completion: RefCell::new(Some(completion)),
        }
        .into();
        unsafe { self.suspend.TrySuspend(&handler) }
            .map_err(|e| com_error("Try suspend WebView2", e))
    }

    fn resume(&self) -> PortResult<()> {
        unsafe { self.suspend.Resume() }.map_err(|e| com_error("Resume WebView2", e))
    }

    fn set_visible_memory_level(&self, level: VisibleMemoryLevel) -> PortResult<()> {
        let memory = self.memory.as_ref().ok_or_else(|| {
            PortError::new(
                ErrorCode::Unsupported,
                "WebView2 memory target is unavailable",
                false,
            )
        })?;
        let level = match level {
            VisibleMemoryLevel::Normal => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
            VisibleMemoryLevel::Low => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        unsafe { memory.SetMemoryUsageTargetLevel(level) }
            .map_err(|e| com_error("Set WebView2 memory target", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn completion_preserves_epoch_hresult_and_failure() {
        let value = Rc::new(RefCell::new(None));
        let result = value.clone();
        let handler: ICoreWebView2TrySuspendCompletedHandler = SuspendHandler {
            epoch: 42,
            completion: RefCell::new(Some(Box::new(move |event| {
                *result.borrow_mut() = Some(event)
            }))),
        }
        .into();
        unsafe { handler.Invoke(HRESULT(1), false).unwrap() };
        assert_eq!(
            *value.borrow(),
            Some(SuspendCompletion {
                epoch: 42,
                hresult: 1,
                success: false
            })
        );
        unsafe { handler.Invoke(HRESULT(0), true).unwrap() };
        assert!(!value.borrow().unwrap().success);
    }

    #[test]
    #[ignore = "requires a desktop and installed WebView2 Runtime"]
    fn real_webview_suspend_resume_and_memory_level() {
        use std::sync::mpsc;
        use webview2_com::{
            CreateCoreWebView2ControllerCompletedHandler,
            CreateCoreWebView2EnvironmentCompletedHandler,
            Microsoft::Web::WebView2::Win32::CreateCoreWebView2Environment,
            NavigationCompletedEventHandler,
        };
        use windows::{
            core::{w, BOOL},
            Win32::{
                Foundation::HWND,
                System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
                },
            },
        };

        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let hwnd: HWND = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("webview test"),
                WINDOW_STYLE(0),
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(|handler| unsafe {
                CreateCoreWebView2Environment(&handler).map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, environment| {
                result?;
                tx.send(environment.unwrap()).unwrap();
                Ok(())
            }),
        )
        .unwrap();
        let environment = rx.recv().unwrap();
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                environment
                    .CreateCoreWebView2Controller(hwnd, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |result, controller| {
                result?;
                tx.send(controller.unwrap()).unwrap();
                Ok(())
            }),
        )
        .unwrap();
        let controller = rx.recv().unwrap();
        let webview = unsafe { controller.CoreWebView2() }.unwrap();
        let (tx, rx) = mpsc::channel();
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            let mut success = BOOL::default();
            unsafe { args.unwrap().IsSuccess(&mut success)? };
            tx.send(success.as_bool()).unwrap();
            Ok(())
        }));
        let mut token = 0;
        unsafe {
            webview
                .add_NavigationCompleted(&handler, &mut token)
                .unwrap();
            webview
                .NavigateToString(w!("<html><body>shell test</body></html>"))
                .unwrap();
        }
        assert!(webview2_com::wait_with_pump(rx).unwrap());
        let adapter = WebView2Lifecycle::new(controller.clone()).unwrap();
        adapter.set_visible(true).unwrap();
        adapter
            .set_visible_memory_level(VisibleMemoryLevel::Low)
            .unwrap();
        adapter
            .set_visible_memory_level(VisibleMemoryLevel::Normal)
            .unwrap();
        adapter.set_visible(false).unwrap();
        let (tx, rx) = mpsc::channel();
        adapter
            .try_suspend(7, Box::new(move |value| tx.send(value).unwrap()))
            .unwrap();
        let event = webview2_com::wait_with_pump(rx).unwrap();
        assert_eq!(
            event,
            SuspendCompletion {
                epoch: 7,
                hresult: 0,
                success: true
            }
        );
        let mut suspended = BOOL::default();
        unsafe { adapter.suspend.IsSuspended(&mut suspended).unwrap() };
        assert!(suspended.as_bool());
        adapter.resume().unwrap();
        unsafe { adapter.suspend.IsSuspended(&mut suspended).unwrap() };
        assert!(!suspended.as_bool());
        unsafe {
            webview.remove_NavigationCompleted(token).unwrap();
            controller.Close().unwrap();
        }
        drop(adapter);
        drop(webview);
        drop(controller);
        drop(handler);
        unsafe {
            DestroyWindow(hwnd).unwrap();
            CoUninitialize();
        }
    }
}
