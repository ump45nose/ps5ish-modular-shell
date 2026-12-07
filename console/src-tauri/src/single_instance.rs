//! The mutex must be acquired before data-root access; the pipe only accepts the owning user.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::{
    ffi::c_void,
    io, ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1isize as Handle;
const PIPE: &str = r"\\.\pipe\ModularShell.Console.SingleInstance";
const MUTEX: &str = r"Local\ModularShell.Console.SingleInstance";
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attributes: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetLastError() -> u32;
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_size: u32,
        in_size: u32,
        timeout: u32,
        attributes: *const SecurityAttributes,
    ) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
    fn DisconnectNamedPipe(pipe: Handle) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}
#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        s: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}
fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}
fn server() -> io::Result<Handle> {
    let mut descriptor = ptr::null_mut();
    // OWNER RIGHTS restricts the DACL to the owner of the pipe object.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide("D:P(A;;GA;;;OW)").as_ptr(),
            1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attrs = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor,
        inherit: 0,
    };
    let pipe = unsafe { CreateNamedPipeW(wide(PIPE).as_ptr(), 3, 0x8, 1, 1, 1, 0, &attrs) };
    unsafe {
        LocalFree(descriptor);
    }
    if pipe == INVALID_HANDLE {
        Err(io::Error::last_os_error())
    } else {
        Ok(pipe)
    }
}
fn notify() -> io::Result<()> {
    let pipe = unsafe {
        CreateFileW(
            wide(PIPE).as_ptr(),
            0x4000_0000,
            0,
            ptr::null(),
            3,
            0,
            ptr::null_mut(),
        )
    };
    if pipe == INVALID_HANDLE {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        CloseHandle(pipe);
    }
    Ok(())
}
pub enum Instance {
    Primary(PrimaryInstance, mpsc::Receiver<()>),
    Secondary,
}
pub struct PrimaryInstance {
    mutex: Handle,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}
impl Drop for PrimaryInstance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // The server can be between ConnectNamedPipe calls when shutdown begins.
        while self.listener.as_ref().is_some_and(|t| !t.is_finished()) {
            let _ = notify();
            thread::sleep(Duration::from_millis(1));
        }
        if let Some(t) = self.listener.take() {
            let _ = t.join();
        }
        unsafe {
            CloseHandle(self.mutex);
        }
    }
}
pub fn acquire() -> io::Result<Instance> {
    let mutex = unsafe { CreateMutexW(ptr::null(), 0, wide(MUTEX).as_ptr()) };
    if mutex.is_null() {
        return Err(io::Error::last_os_error());
    }
    let existing = unsafe { GetLastError() } == 183;
    if existing {
        unsafe {
            CloseHandle(mutex);
        }
        let mut last = None;
        for _ in 0..200 {
            match notify() {
                Ok(()) => return Ok(Instance::Secondary),
                Err(e) => last = Some(e),
            }
            thread::sleep(Duration::from_millis(50));
        }
        return Err(last.expect("notification attempted"));
    }
    let pipe = match server() {
        Ok(v) => v,
        Err(e) => {
            unsafe {
                CloseHandle(mutex);
            }
            return Err(e);
        }
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    // Pass the numeric handle because raw Win32 handles are not Send.
    let raw = pipe as usize;
    let listener = thread::spawn(move || {
        let pipe = raw as Handle;
        while !flag.load(Ordering::Acquire) {
            let connected = unsafe { ConnectNamedPipe(pipe, ptr::null_mut()) } != 0
                || unsafe { GetLastError() } == 535;
            if connected {
                if !flag.load(Ordering::Acquire) {
                    let _ = tx.try_send(());
                }
                unsafe {
                    DisconnectNamedPipe(pipe);
                }
            } else {
                break;
            }
        }
        unsafe {
            CloseHandle(pipe);
        }
    });
    Ok(Instance::Primary(
        PrimaryInstance {
            mutex,
            stop,
            listener: Some(listener),
        },
        rx,
    ))
}
