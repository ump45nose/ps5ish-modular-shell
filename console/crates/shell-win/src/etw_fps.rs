//! Read-only Present telemetry. Timestamps are ETW QPC values, never shell redraws.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
};
use windows::{
    core::{GUID, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
            ERROR_NO_MORE_FILES, ERROR_SUCCESS, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        System::{
            Diagnostics::{Etw::*, ToolHelp::*},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const DXGKRNL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const SESSION: &str = "ModularShellConsolePresentTrace";
// Held across a complete probe and across startup/cleanup. True means startup
// (including OpenTrace) completed, never merely that startup was attempted.
static CONTROL: Mutex<bool> = Mutex::new(false);

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameMetrics {
    pub fps: Option<f32>,
    pub frame_time_ms: Option<f32>,
    pub fps_1_low: Option<f32>,
}

// Each point is a real Present. Remove expired points before deriving intervals;
// there are at most 240 frames and no stale interval from before the window.
fn frame_metrics(points: &VecDeque<i64>, now: i64, frequency: i64) -> FrameMetrics {
    if frequency <= 0 {
        return FrameMetrics::default();
    }
    let mut points: Vec<_> = points
        .iter()
        .copied()
        .filter(|t| *t > now - frequency && *t <= now)
        .collect();
    points.sort_unstable();
    points.dedup();
    let start = points.len().saturating_sub(240);
    let mut intervals: Vec<_> = points[start..]
        .windows(2)
        .map(|p| (p[1] - p[0]) as f64 * 1000.0 / frequency as f64)
        .collect();
    if intervals.is_empty() {
        return FrameMetrics::default();
    }
    let mean = intervals.iter().sum::<f64>() / intervals.len() as f64;
    intervals.sort_unstable_by(|a, b| b.total_cmp(a));
    let slow_count = intervals.len().div_ceil(100);
    let slow_mean = intervals[..slow_count].iter().sum::<f64>() / slow_count as f64;
    FrameMetrics {
        fps: Some((1000.0 / mean) as f32),
        frame_time_ms: Some(mean as f32),
        fps_1_low: Some((1000.0 / slow_mean) as f32),
    }
}

fn excluded_tree(root: u32, rows: &[(u32, u32)]) -> HashSet<u32> {
    let mut excluded = HashSet::from([root]);
    loop {
        let before = excluded.len();
        for &(pid, parent) in rows {
            if excluded.contains(&parent) {
                excluded.insert(pid);
            }
        }
        if excluded.len() == before {
            return excluded;
        }
    }
}

/// A failed snapshot excludes the foreground entirely: an unknown descendant
/// must not be reported as a game. Snapshot handles are closed on every path.
pub fn foreground_target() -> Vec<u32> {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut rows = Vec::new();
    let mut next = unsafe { Process32FirstW(snapshot, &mut entry) };
    while next.is_ok() {
        rows.push((entry.th32ProcessID, entry.th32ParentProcessID));
        next = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    let complete = next
        .as_ref()
        .err()
        .is_some_and(|error| error.code() == ERROR_NO_MORE_FILES.to_hresult());
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(snapshot) };
    if rows.is_empty() || !complete {
        return Vec::new();
    }
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    if pid == 0 || excluded_tree(std::process::id(), &rows).contains(&pid) {
        Vec::new()
    } else {
        vec![pid]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Source {
    Dxgi,
    Kernel,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct StreamId {
    source: Source,
    pid: u32,
    surface: u64,
}
#[derive(Default)]
struct Stream {
    points: VecDeque<i64>,
    window: Option<u64>,
}
struct Pending {
    timestamp: i64,
    swapchain: u64,
    window: Option<u64>,
}
#[derive(Default)]
struct Frames {
    targets: HashSet<u32>,
    streams: HashMap<StreamId, Stream>,
    pending: HashMap<(u32, u32), Pending>,
    kernel_layouts: HashMap<(u8, bool), Option<(usize, usize)>>,
}
impl Frames {
    fn targets(&mut self, targets: &[u32]) {
        let targets = targets
            .iter()
            .copied()
            .filter(|p| *p != 0 && *p != std::process::id())
            .collect();
        if self.targets != targets {
            self.targets = targets;
            self.streams.clear();
            self.pending.clear();
        }
    }
    fn record(&mut self, id: StreamId, window: Option<u64>, timestamp: i64) {
        if id.surface == 0 || (!self.streams.contains_key(&id) && self.streams.len() >= 256) {
            return;
        }
        let stream = self.streams.entry(id).or_default();
        if window.is_some() {
            stream.window = window;
        }
        stream.points.push_back(timestamp);
        while stream.points.len() > 240 {
            stream.points.pop_front();
        }
    }
    fn kernel_present(&mut self, pid: u32, thread: u32, window: u64, timestamp: i64) {
        if let Some(pending) = self.pending.get_mut(&(pid, thread)) {
            pending.window = Some(window);
        }
        self.record(
            StreamId {
                source: Source::Kernel,
                pid,
                surface: window,
            },
            Some(window),
            timestamp,
        );
    }
    fn metrics(&mut self, now: i64, frequency: i64, preferred_pid: Option<u32>) -> FrameMetrics {
        // A lost Stop must not let exited threads occupy the bounded table forever.
        self.pending
            .retain(|_, start| start.timestamp > now - frequency && start.timestamp <= now);
        self.streams.retain(|_, stream| {
            stream.points.retain(|t| *t > now - frequency && *t <= now);
            !stream.points.is_empty()
        });
        let candidates: Vec<_> = self
            .streams
            .iter()
            .filter_map(|(id, stream)| {
                let metrics = frame_metrics(&stream.points, now, frequency);
                metrics.fps.map(|_| (*id, stream, metrics))
            })
            .collect();
        candidates
            .iter()
            .filter(|(id, stream, _)| {
                // Runtime and kernel can describe one Present. Prefer the runtime only
                // when a same-thread kernel event linked it to this exact PID/window.
                id.source != Source::Kernel
                    || !candidates.iter().any(|(other, runtime, _)| {
                        other.source == Source::Dxgi
                            && other.pid == id.pid
                            && runtime.window.is_some()
                            && runtime.window == stream.window
                    })
            })
            .max_by_key(|(id, stream, _)| (preferred_pid == Some(id.pid), stream.points.len(), *id))
            .map(|(_, _, metrics)| *metrics)
            .unwrap_or_default()
    }
}

// Resolve the fixed scalar prefix once per event version/bitness. Unknown or
// variable layouts are left unavailable instead of merging unidentified windows.
fn kernel_window_layout(record: &EVENT_RECORD) -> Option<(usize, usize)> {
    let mut bytes = 0;
    if unsafe { TdhGetEventInformation(record, None, None, &mut bytes) } != 122
        || bytes as usize > 1024 * 1024
    {
        return None;
    }
    let mut buffer = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
    let info_ptr = buffer.as_mut_ptr().cast::<TRACE_EVENT_INFO>();
    if unsafe { TdhGetEventInformation(record, None, Some(info_ptr), &mut bytes) } != 0 {
        return None;
    }
    let info = unsafe { &*info_ptr };
    let count = info.TopLevelPropertyCount as usize;
    let properties_offset = std::mem::offset_of!(TRACE_EVENT_INFO, EventPropertyInfoArray);
    if count > 256
        || properties_offset
            .checked_add(count.checked_mul(std::mem::size_of::<EVENT_PROPERTY_INFO>())?)?
            > bytes as usize
    {
        return None;
    }
    let properties =
        unsafe { std::slice::from_raw_parts(info.EventPropertyInfoArray.as_ptr(), count) };
    let raw = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes as usize) };
    let mut offset = 0;
    for property in properties {
        if property.Flags.0 != 0 || unsafe { property.Anonymous2.count } != 1 {
            return None;
        }
        let kind = unsafe { property.Anonymous1.nonStructType.InType };
        let width = match kind {
            3 | 4 => 1,
            5 | 6 => 2,
            7 | 8 | 11 | 13 | 20 => 4,
            9 | 10 | 12 | 17 | 21 => 8,
            15 => 16,
            16 => {
                if record.EventHeader.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER as u16 != 0 {
                    4
                } else {
                    8
                }
            }
            _ => return None,
        };
        let name_bytes = raw.get(property.NameOffset as usize..)?;
        let name: Vec<u16> = name_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_ne_bytes([p[0], p[1]]))
            .take_while(|c| *c != 0)
            .collect();
        if String::from_utf16(&name).ok()?.eq("hWindow") {
            return matches!(width, 4 | 8).then_some((offset, width));
        }
        offset += width;
    }
    None
}
fn kernel_window(record: &EVENT_RECORD, frames: &mut Frames) -> Option<u64> {
    let key = (
        record.EventHeader.EventDescriptor.Version,
        record.EventHeader.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER as u16 != 0,
    );
    let (offset, width) = (*frames
        .kernel_layouts
        .entry(key)
        .or_insert_with(|| kernel_window_layout(record)))?;
    if record.UserData.is_null() || offset + width > usize::from(record.UserDataLength) {
        return None;
    }
    let value = unsafe { record.UserData.cast::<u8>().add(offset) };
    Some(if width == 8 {
        unsafe { std::ptr::read_unaligned(value.cast::<u64>()) }
    } else {
        u64::from(unsafe { std::ptr::read_unaligned(value.cast::<u32>()) })
    })
}
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let Some(record) = (unsafe { record.as_ref() }) else {
        return;
    };
    let provider = record.EventHeader.ProviderId;
    let id = record.EventHeader.EventDescriptor.Id;
    if !((provider == DXGI && matches!(id, 42 | 43)) || (provider == DXGKRNL && id == 184)) {
        return;
    }
    let Some(context) = (unsafe { record.UserContext.cast::<Mutex<Frames>>().as_ref() }) else {
        return;
    };
    let Ok(mut frames) = context.lock() else {
        return;
    };
    let pid = record.EventHeader.ProcessId;
    let thread = record.EventHeader.ThreadId;
    if !frames.targets.contains(&pid) {
        return;
    }
    let timestamp = record.EventHeader.TimeStamp;
    if provider == DXGI {
        if id == 42 && record.EventHeader.EventDescriptor.Version == 0 {
            frames.pending.remove(&(pid, thread));
            // DXGI Present_Start: SwapChain (u64), Flags (u32), SyncInterval (u32).
            if record.UserDataLength >= 16 && !record.UserData.is_null() {
                let flags = unsafe {
                    std::ptr::read_unaligned(record.UserData.cast::<u8>().add(8).cast::<u32>())
                };
                let swapchain = unsafe { std::ptr::read_unaligned(record.UserData.cast::<u64>()) };
                if flags & 1 == 0 && swapchain != 0 && frames.pending.len() < 1024 {
                    frames.pending.insert(
                        (pid, thread),
                        Pending {
                            timestamp,
                            swapchain,
                            window: None,
                        },
                    );
                }
            }
        } else if id == 43 {
            if let Some(start) = frames.pending.remove(&(pid, thread)) {
                if record.UserDataLength >= 4
                    && !record.UserData.is_null()
                    && unsafe { std::ptr::read_unaligned(record.UserData.cast::<i32>()) } == 0
                {
                    frames.record(
                        StreamId {
                            source: Source::Dxgi,
                            pid,
                            surface: start.swapchain,
                        },
                        start.window,
                        start.timestamp,
                    );
                }
            }
        }
    } else if let Some(window) = kernel_window(record, &mut frames) {
        frames.kernel_present(pid, thread, window, timestamp);
    }
}

#[repr(C)]
struct Properties {
    value: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}
impl Properties {
    fn new() -> Self {
        let mut result = Self {
            value: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 64],
        };
        for (slot, value) in result.name.iter_mut().zip(SESSION.encode_utf16()) {
            *slot = value;
        }
        result.value.Wnode.BufferSize = std::mem::size_of::<Self>() as u32;
        result.value.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        result.value.Wnode.ClientContext = 1; // QPC clock, with RAW_TIMESTAMP below.
        result.value.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        result.value.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        result.value.BufferSize = 64;
        result.value.MinimumBuffers = 4;
        result.value.MaximumBuffers = 32;
        result.value.FlushTimer = 1;
        result
    }
}
fn failure(code: u32) -> String {
    if code == ERROR_ACCESS_DENIED.0 {
        "ETW Present access denied; join Performance Log Users or run with trace privileges".into()
    } else {
        format!("ETW Present unavailable (Windows error {code})")
    }
}
// A named mutex distinguishes a live controller from an abandoned kernel session.
// HANDLE also keeps the controller thread-affine, as Windows mutex ownership is.
struct TraceOwner(HANDLE);
impl TraceOwner {
    fn acquire(name: &str) -> Result<Self, String> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(|e| format!("Cannot acquire ETW session ownership: {e}"))?;
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            status => {
                let error = if status == WAIT_TIMEOUT {
                    "Present trace is owned by another active controller".into()
                } else {
                    format!(
                        "Cannot acquire ETW session ownership: {}",
                        unsafe { GetLastError() }.0
                    )
                };
                let _ = unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }
}
impl Drop for TraceOwner {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.0) };
        let _ = unsafe { CloseHandle(self.0) };
    }
}
struct TraceSession {
    handle: Option<CONTROLTRACE_HANDLE>,
    _owner: TraceOwner,
}
impl TraceSession {
    fn stop(&mut self) -> Result<(), String> {
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };
        let mut props = Properties::new();
        let status = unsafe {
            ControlTraceW(
                handle,
                PCWSTR::null(),
                &mut props.value,
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if status == ERROR_SUCCESS || status.0 == 4201 {
            Ok(())
        } else {
            Err(format!("Cannot stop Present trace: {}", failure(status.0)))
        }
    }
}
impl Drop for TraceSession {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("shell-win: {error}");
        }
    }
}
fn start_session() -> Result<TraceSession, String> {
    let owner = TraceOwner::acquire(r"Global\ModularShellConsolePresentTraceOwner")?;
    let mut props = Properties::new();
    let name = PCWSTR(props.name.as_ptr());
    let mut handle = CONTROLTRACE_HANDLE::default();
    let mut status = unsafe { StartTraceW(&mut handle, name, &mut props.value) };
    if status == ERROR_ALREADY_EXISTS {
        // Only this application's fixed name is eligible for stale-session cleanup.
        unsafe {
            let _ = ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                name,
                &mut props.value,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
        props = Properties::new();
        status = unsafe { StartTraceW(&mut handle, PCWSTR(props.name.as_ptr()), &mut props.value) };
    }
    if status != ERROR_SUCCESS {
        return Err(failure(status.0));
    }
    let session = TraceSession {
        handle: Some(handle),
        _owner: owner,
    };
    for (provider, keyword, ids, count) in [
        (DXGI, 0x8000_0000_0000_0002, [42, 43], 2),
        (DXGKRNL, 0x4000_0000_0800_0001, [184, 0], 1),
    ] {
        #[repr(C)]
        struct EventIds {
            include: bool,
            reserved: u8,
            count: u16,
            ids: [u16; 2],
        }
        let filter = EventIds {
            include: true,
            reserved: 0,
            count,
            ids,
        };
        let mut descriptor = EVENT_FILTER_DESCRIPTOR {
            Ptr: (&filter as *const EventIds) as u64,
            Size: 4 + u32::from(count) * 2,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let parameters = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut descriptor,
            FilterDescCount: 1,
            ..Default::default()
        };
        let status = unsafe {
            EnableTraceEx2(
                handle,
                &provider,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                5,
                keyword,
                0,
                0,
                Some(&parameters),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(failure(status.0));
        }
    }
    Ok(session)
}

pub struct EtwFpsTracker {
    session: Option<TraceSession>,
    consumer: Option<PROCESSTRACE_HANDLE>,
    worker: Option<JoinHandle<()>>,
    frames: Arc<Mutex<Frames>>,
    status: Arc<AtomicU32>,
    frequency: i64,
}
impl EtwFpsTracker {
    pub fn start(targets: &[u32]) -> Result<Self, String> {
        let mut active = CONTROL.lock().map_err(|_| "ETW controller lock failed")?;
        Self::start_locked(targets, &mut active)
    }
    fn start_locked(targets: &[u32], active: &mut bool) -> Result<Self, String> {
        if *active {
            return Err("ETW Present tracker is already active".into());
        }
        let session = start_session()?;
        let frames = Arc::new(Mutex::new(Frames::default()));
        frames
            .lock()
            .map_err(|_| "ETW state lock failed")?
            .targets(targets);
        let worker_frames = frames.clone();
        let status = Arc::new(AtomicU32::new(0));
        let worker_status = status.clone();
        let (ready, receive) = std::sync::mpsc::sync_channel(1);
        let mut frequency = 0;
        unsafe { QueryPerformanceFrequency(&mut frequency) }.map_err(|e| e.to_string())?;
        let worker = thread::Builder::new()
            .name("shell-present-etw".into())
            .spawn(move || {
                let mut name: Vec<u16> = SESSION.encode_utf16().chain(Some(0)).collect();
                let mut logfile = EVENT_TRACE_LOGFILEW {
                    LoggerName: PWSTR(name.as_mut_ptr()),
                    Context: Arc::as_ptr(&worker_frames).cast_mut().cast(),
                    ..Default::default()
                };
                logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
                    | PROCESS_TRACE_MODE_EVENT_RECORD
                    | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
                logfile.Anonymous2.EventRecordCallback = Some(on_event);
                let trace = unsafe { OpenTraceW(&mut logfile) };
                if trace.Value == u64::MAX {
                    let error = unsafe { GetLastError() }.0;
                    let _ = ready.send(Err(failure(error)));
                    return;
                }
                if ready.send(Ok(trace)).is_err() {
                    let _ = unsafe { CloseTrace(trace) };
                    return;
                }
                let result = unsafe { ProcessTrace(&[trace], None, None) };
                worker_status.store(result.0, Ordering::Release);
            })
            .map_err(|e| format!("Cannot start ETW consumer: {e}"))?;
        let consumer = match receive
            .recv()
            .map_err(|_| "ETW consumer startup failed".to_owned())
            .and_then(|v| v)
        {
            Ok(trace) => trace,
            Err(error) => {
                drop(session);
                let _ = worker.join();
                return Err(error);
            }
        };
        *active = true;
        Ok(Self {
            session: Some(session),
            consumer: Some(consumer),
            worker: Some(worker),
            frames,
            status,
            frequency,
        })
    }
    pub fn sample(&mut self, targets: &[u32]) -> (FrameMetrics, Option<String>) {
        let code = self.status.load(Ordering::Acquire);
        if code != 0 {
            return (FrameMetrics::default(), Some(failure(code)));
        }
        let Ok(mut frames) = self.frames.lock() else {
            return (
                FrameMetrics::default(),
                Some("ETW state lock failed".into()),
            );
        };
        frames.targets(targets);
        let mut now = 0;
        if unsafe { QueryPerformanceCounter(&mut now) }.is_err() {
            return (
                FrameMetrics::default(),
                Some("ETW clock unavailable".into()),
            );
        }
        let mut foreground = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut foreground));
        }
        let metrics = frames.metrics(now, self.frequency, Some(foreground));
        let reason = metrics.fps.is_none().then(|| {
            if targets.is_empty() {
                "No eligible game or foreground process".into()
            } else {
                "Waiting for real Present events from the target process".into()
            }
        });
        (metrics, reason)
    }
    pub fn stop(&mut self) -> Result<(), String> {
        if self.session.is_none() && self.consumer.is_none() && self.worker.is_none() {
            return Ok(());
        }
        let mut active = CONTROL.lock().map_err(|_| "ETW controller lock failed")?;
        self.stop_locked(&mut active)
    }
    fn stop_locked(&mut self, active: &mut bool) -> Result<(), String> {
        // CloseTrace also unblocks the consumer if Windows refuses session cleanup.
        // Its context stays alive until join, and each consumer handle closes once.
        let stopped = self
            .session
            .take()
            .map(|mut session| session.stop())
            .unwrap_or(Ok(()));
        if let Some(trace) = self.consumer.take() {
            let _ = unsafe { CloseTrace(trace) };
        }
        let joined = self
            .worker
            .take()
            .map(|worker| worker.join())
            .transpose()
            .map_err(|_| "ETW consumer thread failed".to_owned());
        *active = false;
        stopped.and(joined.map(|_| ()))
    }
}
impl Drop for EtwFpsTracker {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("shell-win: {error}");
        }
    }
}

pub fn probe_capability() -> Result<(), String> {
    probe_with(|| {})
}
fn probe_with(before_start: impl FnOnce()) -> Result<(), String> {
    let mut active = CONTROL.lock().map_err(|_| "ETW controller lock failed")?;
    if *active {
        return Ok(());
    }
    before_start();
    let mut tracker = EtwFpsTracker::start_locked(&[], &mut active)?;
    tracker.stop_locked(&mut active)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_mean_low_and_expiration() {
        let points = VecDeque::from([0, 10, 20, 30, 50]);
        let value = frame_metrics(&points, 50, 1000);
        assert_eq!(value.fps, Some(80.0));
        assert_eq!(value.frame_time_ms, Some(12.5));
        assert_eq!(value.fps_1_low, Some(50.0));
        assert!(frame_metrics(&points, 1050, 1000).fps.is_none());
        assert!(frame_metrics(&VecDeque::from([10]), 10, 1000).fps.is_none());
    }
    #[test]
    fn bounds_window_and_averages_slowest_one_percent() {
        let points: VecDeque<_> = (0..=240).map(|v| v * 2).chain([490, 510]).collect();
        let value = frame_metrics(&points, 510, 1000);
        // Last 240 points => 237 * 2ms + 10ms + 20ms, low = mean(20,10,2).
        assert!((value.frame_time_ms.unwrap() - 504.0 / 239.0).abs() < 0.001);
        assert!((value.fps_1_low.unwrap() - 93.75).abs() < 0.001);
    }
    #[test]
    fn excludes_own_full_descendant_tree_and_clears_target_history() {
        assert_eq!(
            excluded_tree(5, &[(8, 7), (7, 5), (99, 1)]),
            HashSet::from([5, 7, 8])
        );
        let mut frames = Frames::default();
        frames.targets(&[std::process::id(), 99]);
        assert!(!frames.targets.contains(&std::process::id()));
        frames.record(
            StreamId {
                source: Source::Dxgi,
                pid: 99,
                surface: 1,
            },
            None,
            10,
        );
        frames.targets(&[100]);
        assert!(frames.streams.is_empty());
    }
    #[test]
    fn present_callback_filters_target_test_and_failed_presents() {
        let context = Mutex::new(Frames::default());
        context.lock().unwrap().targets(&[99]);
        let mut data = [0u8; 16];
        let mut event = EVENT_RECORD {
            UserContext: (&context as *const Mutex<Frames>).cast_mut().cast(),
            UserData: data.as_mut_ptr().cast(),
            UserDataLength: 16,
            ..Default::default()
        };
        event.EventHeader.ProviderId = DXGI;
        event.EventHeader.ProcessId = 99;
        event.EventHeader.ThreadId = 10;
        let mut send = |id, time, value: u32| {
            event.EventHeader.EventDescriptor.Id = id;
            event.EventHeader.TimeStamp = time;
            data.fill(0);
            data[..8].copy_from_slice(&256u64.to_ne_bytes());
            let offset = if id == 42 { 8 } else { 0 };
            data[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
            unsafe {
                on_event(&mut event);
            }
        };
        send(42, 10, 1);
        send(43, 11, 0); // DXGI_PRESENT_TEST
        send(42, 20, 0);
        send(43, 21, 0x887a000a); // WAS_STILL_DRAWING
        send(42, 30, 0);
        send(43, 31, 0);
        assert_eq!(
            context.lock().unwrap().streams[&StreamId {
                source: Source::Dxgi,
                pid: 99,
                surface: 256
            }]
                .points,
            VecDeque::from([30])
        );
        event.EventHeader.ProcessId = 100;
        event.EventHeader.EventDescriptor.Id = 42;
        unsafe {
            on_event(&mut event);
        }
        assert!(context.lock().unwrap().pending.is_empty());
    }
    fn add_stream(
        frames: &mut Frames,
        source: Source,
        pid: u32,
        surface: u64,
        window: u64,
        points: impl Iterator<Item = i64>,
    ) {
        for time in points {
            frames.record(
                StreamId {
                    source,
                    pid,
                    surface,
                },
                Some(window),
                time,
            );
        }
    }
    fn emit_present(
        context: &Mutex<Frames>,
        source: Source,
        pid: u32,
        surface: u64,
        window: u64,
        time: i64,
    ) {
        let mut data = [0u8; 16];
        let mut event = EVENT_RECORD {
            UserContext: (context as *const Mutex<Frames>).cast_mut().cast(),
            UserData: data.as_mut_ptr().cast(),
            UserDataLength: 16,
            ..Default::default()
        };
        event.EventHeader.ProcessId = pid;
        event.EventHeader.ThreadId = surface as u32;
        event.EventHeader.TimeStamp = time;
        if source == Source::Dxgi {
            data[..8].copy_from_slice(&surface.to_ne_bytes());
            event.EventHeader.ProviderId = DXGI;
            event.EventHeader.EventDescriptor.Id = 42;
            unsafe {
                on_event(&mut event);
            }
        }
        // Fixture supplies a known schema; production discovers this once through TDH.
        context
            .lock()
            .unwrap()
            .kernel_layouts
            .insert((1, false), Some((0, 8)));
        data[..8].copy_from_slice(&window.to_ne_bytes());
        event.EventHeader.ProviderId = DXGKRNL;
        event.EventHeader.EventDescriptor.Id = 184;
        event.EventHeader.EventDescriptor.Version = 1;
        unsafe {
            on_event(&mut event);
        }
        if source == Source::Dxgi {
            data[..4].fill(0);
            event.UserDataLength = 4;
            event.EventHeader.ProviderId = DXGI;
            event.EventHeader.EventDescriptor.Id = 43;
            event.EventHeader.EventDescriptor.Version = 0;
            unsafe {
                on_event(&mut event);
            }
        }
    }
    #[test]
    fn two_sixty_hz_swapchains_never_become_120_fps() {
        let context = Mutex::new(Frames::default());
        context.lock().unwrap().targets(&[99]);
        for i in 0..60 {
            emit_present(&context, Source::Dxgi, 99, 1, 10, i * 20);
            emit_present(&context, Source::Dxgi, 99, 2, 20, i * 20 + 10);
        }
        assert_eq!(
            context.lock().unwrap().metrics(1200, 1200, Some(99)).fps,
            Some(60.0)
        );
    }
    #[test]
    fn helper_dxgi_does_not_hide_kernel_main_and_foreground_pid_wins() {
        let context = Mutex::new(Frames::default());
        context.lock().unwrap().targets(&[99, 100]);
        for i in 0..60 {
            emit_present(&context, Source::Kernel, 99, 10, 10, i * 20);
        }
        for time in [100, 200, 300] {
            emit_present(&context, Source::Dxgi, 100, 1, 20, time);
        }
        assert_eq!(
            context.lock().unwrap().metrics(1200, 1200, None).fps,
            Some(60.0)
        );
        assert_eq!(
            context.lock().unwrap().metrics(1200, 1200, Some(100)).fps,
            Some(12.0)
        );
    }
    #[test]
    fn missing_stops_expire_and_new_threads_can_present_again() {
        let context = Mutex::new(Frames::default());
        {
            let mut frames = context.lock().unwrap();
            frames.targets(&[99]);
            for thread in 0..1024 {
                frames.pending.insert(
                    (99, thread),
                    Pending {
                        timestamp: 0,
                        swapchain: u64::from(thread) + 1,
                        window: None,
                    },
                );
            }
        }
        emit_present(&context, Source::Dxgi, 99, 9999, 10, 10);
        let stream = StreamId {
            source: Source::Dxgi,
            pid: 99,
            surface: 9999,
        };
        assert!(!context.lock().unwrap().streams.contains_key(&stream));
        context.lock().unwrap().metrics(2000, 1000, None);
        assert!(context.lock().unwrap().pending.is_empty());
        emit_present(&context, Source::Dxgi, 99, 9999, 10, 2010);
        assert_eq!(
            context.lock().unwrap().streams[&stream].points,
            VecDeque::from([2010])
        );
    }
    #[test]
    fn provider_preference_applies_only_to_linked_window_and_each_pid_stays_separate() {
        let mut frames = Frames::default();
        add_stream(
            &mut frames,
            Source::Kernel,
            99,
            10,
            10,
            (0..60).map(|i| i * 20),
        );
        add_stream(
            &mut frames,
            Source::Dxgi,
            99,
            1,
            10,
            [100, 200, 300].into_iter(),
        );
        assert_eq!(frames.metrics(1200, 1200, None).fps, Some(12.0));
        add_stream(
            &mut frames,
            Source::Kernel,
            100,
            10,
            10,
            (0..60).map(|i| i * 20 + 10),
        );
        assert_eq!(frames.metrics(1200, 1200, None).fps, Some(60.0));
    }
    #[test]
    fn active_owner_cannot_be_stolen_by_another_controller() {
        let name = format!(r"Local\ModularShellPresentOwnerTest{}", std::process::id());
        let owner = TraceOwner::acquire(&name).unwrap();
        let other = name.clone();
        assert!(
            std::thread::spawn(move || TraceOwner::acquire(&other).is_err())
                .join()
                .unwrap()
        );
        drop(owner);
        assert!(TraceOwner::acquire(&name).is_ok());
    }
    #[test]
    fn denied_has_actionable_reason() {
        assert!(failure(5).contains("Performance Log Users"));
    }
    #[test]
    #[ignore = "reads the installed Windows kernel Present event metadata"]
    fn hardware_kernel_present_window_layout() {
        let mut event = EVENT_RECORD::default();
        event.EventHeader.ProviderId = DXGKRNL;
        event.EventHeader.EventDescriptor.Id = 184;
        event.EventHeader.EventDescriptor.Version = 1;
        event.EventHeader.EventDescriptor.Channel = 17;
        event.EventHeader.EventDescriptor.Task = 107;
        event.EventHeader.EventDescriptor.Keyword = 0x4000_0000_0800_0001;
        let (offset, width) =
            kernel_window_layout(&event).expect("kernel Present hWindow scalar layout");
        eprintln!("Kernel Present version 1 hWindow: offset={offset}, width={width}");
        assert!(offset < 256 && matches!(width, 4 | 8));
        let mut data = vec![0u8; offset + width];
        data[offset..offset + width].copy_from_slice(&0x1234u64.to_ne_bytes()[..width]);
        event.UserData = data.as_mut_ptr().cast();
        event.UserDataLength = data.len() as u16;
        assert_eq!(kernel_window(&event, &mut Frames::default()), Some(0x1234));
    }
    #[test]
    #[ignore = "starts concurrent read-only ETW probe and sampler on Windows"]
    fn hardware_probe_then_sampler_start_waits_and_succeeds() {
        let (entered, receive) = std::sync::mpsc::sync_channel(1);
        let (release, proceed) = std::sync::mpsc::sync_channel(1);
        let probe = std::thread::spawn(move || {
            probe_with(|| {
                entered.send(()).unwrap();
                proceed.recv().unwrap();
            })
        });
        receive.recv().unwrap();
        let (started, done) = std::sync::mpsc::sync_channel(1);
        let sampler = std::thread::spawn(move || {
            let mut tracker = EtwFpsTracker::start(&[])?;
            started.send(()).unwrap();
            tracker.stop()
        });
        assert!(done
            .recv_timeout(std::time::Duration::from_millis(50))
            .is_err());
        release.send(()).unwrap();
        probe.join().unwrap().unwrap();
        done.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        sampler.join().unwrap().unwrap();
    }
    #[test]
    #[ignore = "starts a read-only ETW session on this Windows machine"]
    fn hardware_trace_stops_and_drop_closes_session() {
        for explicit in [true, false] {
            let mut tracker = EtwFpsTracker::start(&[]).expect("ETW Present start");
            assert!(probe_capability().is_ok());
            assert!(EtwFpsTracker::start(&[]).is_err());
            let mut live = Properties::new();
            assert_eq!(
                unsafe {
                    ControlTraceW(
                        CONTROLTRACE_HANDLE::default(),
                        PCWSTR(live.name.as_ptr()),
                        &mut live.value,
                        EVENT_TRACE_CONTROL_QUERY,
                    )
                },
                ERROR_SUCCESS
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
            if explicit {
                tracker.stop().unwrap();
            }
            drop(tracker);
            let mut props = Properties::new();
            let status = unsafe {
                ControlTraceW(
                    CONTROLTRACE_HANDLE::default(),
                    PCWSTR(props.name.as_ptr()),
                    &mut props.value,
                    EVENT_TRACE_CONTROL_QUERY,
                )
            };
            eprintln!(
                "ETW {}: query after cleanup = {} (4201 means no session)",
                if explicit { "stop" } else { "drop" },
                status.0
            );
            assert_eq!(status.0, 4201);
        }
    }
}
