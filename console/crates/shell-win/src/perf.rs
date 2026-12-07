//! On-demand system sampling. A game FPS source is never substituted with the shell's frames.
use crate::{
    display_audio::WinDisplay,
    etw_fps::{self, EtwFpsTracker, FrameMetrics},
    gpu_telemetry::{GpuSensors, GpuTelemetry},
};
use shell_core::{
    error::{ErrorCode, PortError},
    ids::SessionId,
    ports::{EventSink, PerfBackend, PerfLevel, PerfSample, PortResult, Subscription},
};
use std::{
    collections::HashMap,
    sync::{mpsc::TrySendError, Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::core::PCWSTR;
use windows::Win32::{
    Foundation::FILETIME,
    Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1},
    System::{
        Performance::{
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA,
            PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
            PDH_HQUERY, PDH_MORE_DATA,
        },
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

// PDH's per-process engine counters share the same physical-engine suffix.
// Sum processes for each engine, then select the busiest engine rather than
// adding independent engines and misrepresenting utilization above 100%.
fn busiest_engine(values: impl IntoIterator<Item = (String, f64)>) -> Option<(String, f32)> {
    let mut engines: HashMap<String, f64> = HashMap::new();
    for (name, value) in values {
        if !value.is_finite() || value < 0.0 {
            continue;
        }
        let Some((_, identity)) = name.split_once("_luid_") else {
            continue;
        };
        *engines.entry(identity.to_ascii_lowercase()).or_default() += value;
    }
    engines
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|(name, value)| (name, value.min(100.0) as f32))
}

struct GpuCounter {
    query: PDH_HQUERY,
    counter: Option<PDH_HCOUNTER>,
    memory: Option<PDH_HCOUNTER>,
    dedicated: HashMap<String, f32>,
}
fn dedicated_memory_by_adapter() -> HashMap<String, f32> {
    let mut totals = HashMap::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return totals;
    };
    for index in 0..256 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let key = format!(
            "0x{:08x}_0x{:08x}",
            desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
        );
        totals.insert(
            key,
            desc.DedicatedVideoMemory as f32 / (1024.0 * 1024.0 * 1024.0),
        );
    }
    totals
}
impl Drop for GpuCounter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
impl GpuCounter {
    fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut counter = PDH_HCOUNTER::default();
        let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
            .encode_utf16()
            .collect();
        let counter =
            (unsafe { PdhAddEnglishCounterW(query, PCWSTR(path.as_ptr()), 0, &mut counter) } == 0)
                .then_some(counter);
        let mut memory = PDH_HCOUNTER::default();
        let memory_path: Vec<u16> = "\\GPU Adapter Memory(*)\\Dedicated Usage\0"
            .encode_utf16()
            .collect();
        let memory =
            (unsafe { PdhAddEnglishCounterW(query, PCWSTR(memory_path.as_ptr()), 0, &mut memory) }
                == 0)
                .then_some(memory);
        if counter.is_none() && memory.is_none() {
            unsafe {
                PdhCloseQuery(query);
            }
            return None;
        }
        let result = Self {
            query,
            counter,
            memory,
            dedicated: dedicated_memory_by_adapter(),
        };
        if unsafe { PdhCollectQueryData(query) } != 0 {
            return None;
        }
        Some(result)
    }
    fn sample(&mut self) -> (Option<f32>, Option<f32>, Option<f32>) {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (None, None, None);
        }
        let engine = self.counter.and_then(read_counter).and_then(busiest_engine);
        let memory_values = self.memory.and_then(read_counter).unwrap_or_default();
        gpu_values(engine, memory_values, &self.dedicated)
    }
}
fn gpu_values(
    engine: Option<(String, f32)>,
    memory: Vec<(String, f64)>,
    totals: &HashMap<String, f32>,
) -> (Option<f32>, Option<f32>, Option<f32>) {
    let (percent, preferred) = match engine {
        Some((engine, percent)) => (
            Some(percent),
            engine
                .split_once("_eng_")
                .map(|(adapter, _)| format!("luid_{adapter}")),
        ),
        None => (None, None),
    };
    let preferred_total = preferred
        .as_deref()
        .and_then(|name| name.strip_prefix("luid_"))
        .and_then(|name| name.split_once("_phys_"))
        .and_then(|(luid, _)| totals.get(luid))
        .copied();
    let valid: Vec<_> = memory
        .into_iter()
        .filter(|(_, value)| value.is_finite() && *value >= 0.0)
        .collect();
    let chosen = match preferred {
        Some(name) => valid
            .into_iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(&name)),
        None if valid.len() == 1 => valid.into_iter().next(),
        None => None,
    };
    let Some((id, bytes)) = chosen else {
        return (percent, None, preferred_total);
    };
    let total = id
        .to_ascii_lowercase()
        .strip_prefix("luid_")
        .and_then(|name| name.split_once("_phys_"))
        .and_then(|(luid, _)| totals.get(luid))
        .copied();
    (
        percent,
        Some((bytes / (1024f64 * 1024.0 * 1024.0)) as f32),
        total,
    )
}
fn read_counter(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    let mut bytes = 0u32;
    let mut count = 0u32;
    if unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
    } != PDH_MORE_DATA
        || bytes == 0
        || bytes > 16 * 1024 * 1024
    {
        return None;
    }
    // usize backing guarantees native alignment for the returned structures.
    let mut buffer = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
    let ptr = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    if unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(ptr))
    } != 0
    {
        return None;
    }
    if (count as usize).checked_mul(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())?
        > bytes as usize
    {
        return None;
    }
    let items = unsafe { std::slice::from_raw_parts(ptr, count as usize) };
    Some(
        items
            .iter()
            .filter_map(|item| {
                if item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA
                    && item.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA
                {
                    return None;
                }
                Some((unsafe { item.szName.to_string() }.ok()?, unsafe {
                    item.FmtValue.Anonymous.doubleValue
                }))
            })
            .collect(),
    )
}

type StopSignal = Arc<(Mutex<bool>, Condvar)>;
struct Sampler {
    generation: u64,
    stop: StopSignal,
    thread: JoinHandle<PortResult<()>>,
}
#[derive(Default)]
struct State {
    generation: u64,
    sampler: Option<Sampler>,
}

pub type SessionPidResolver = Arc<dyn Fn(&SessionId) -> Vec<u32> + Send + Sync>;
#[derive(Default)]
pub struct WinPerfBackend {
    state: Arc<Mutex<State>>,
    session_resolver: Option<SessionPidResolver>,
}
impl WinPerfBackend {
    pub fn with_session_resolver(resolver: SessionPidResolver) -> Self {
        Self {
            session_resolver: Some(resolver),
            state: Arc::new(Mutex::new(State::default())),
        }
    }
}
impl Drop for WinPerfBackend {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            let _ = stop_sampler(&mut state);
        }
    }
}

fn stop_sampler(state: &mut State) -> PortResult<()> {
    if let Some(sampler) = state.sampler.take() {
        let (flag, wake) = &*sampler.stop;
        *flag
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Sampling stop lock poisoned", false))? =
            true;
        wake.notify_all();
        sampler
            .thread
            .join()
            .map_err(|_| PortError::new(ErrorCode::Io, "Sampling thread failed", false))??;
    }
    Ok(())
}

struct PerfSubscription {
    state: Arc<Mutex<State>>,
    generation: u64,
}
impl Subscription for PerfSubscription {}
impl Drop for PerfSubscription {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            if state
                .sampler
                .as_ref()
                .is_some_and(|sampler| sampler.generation == self.generation)
            {
                let _ = stop_sampler(&mut state);
            }
        }
    }
}

fn filetime(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}
fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some((
        filetime(idle),
        filetime(kernel).checked_add(filetime(user))?,
    ))
}
fn cpu_percentage(first: Option<(u64, u64)>, second: Option<(u64, u64)>) -> Option<f32> {
    let ((idle_before, total_before), (idle_after, total_after)) = (first?, second?);
    let total = total_after.checked_sub(total_before)?;
    let idle = idle_after.checked_sub(idle_before)?;
    if total == 0 || idle > total {
        return None;
    }
    Some(((total - idle) as f64 * 100.0 / total as f64) as f32)
}
fn memory() -> Option<(f32, f32)> {
    let mut state = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut state) }.ok()?;
    let used = state.ullTotalPhys.checked_sub(state.ullAvailPhys)?;
    let gb = (1024u64 * 1024 * 1024) as f32;
    Some((used as f32 / gb, state.ullTotalPhys as f32 / gb))
}
fn run_sampler(
    level: PerfLevel,
    sink: EventSink<PerfSample>,
    stop: StopSignal,
    session_target: Option<SessionId>,
    resolver: Option<SessionPidResolver>,
) -> PortResult<()> {
    let targets = || match session_target.as_ref() {
        Some(id) => resolver
            .as_ref()
            .map(|resolve| resolve(id))
            .unwrap_or_default(),
        None => etw_fps::foreground_target(),
    };
    let (mut fps, fps_error) = match EtwFpsTracker::start(&targets()) {
        Ok(tracker) => (Some(tracker), None),
        Err(reason) => (None, Some(reason)),
    };
    let mut sensors = (level == PerfLevel::Detail)
        .then(GpuTelemetry::new)
        .flatten();
    let mut display_mode = None;
    let mut display_updated = None;
    let detailed = matches!(level, PerfLevel::Standard | PerfLevel::Detail);
    let mut previous = detailed.then(cpu_times).flatten();
    let mut gpu = detailed.then(GpuCounter::new).flatten();
    loop {
        let (flag, wake) = &*stop;
        let Ok(stopped) = flag.lock() else { break };
        let Ok((stopped, _)) =
            wake.wait_timeout_while(stopped, Duration::from_secs(1), |value| !*value)
        else {
            break;
        };
        if *stopped {
            break;
        }
        drop(stopped);
        let now = detailed.then(cpu_times).flatten();
        let cpu = cpu_percentage(previous, now);
        previous = now;
        let memory = detailed.then(memory).flatten();
        let gpu_sample = gpu
            .as_mut()
            .map(GpuCounter::sample)
            .unwrap_or((None, None, None));
        let (frames, reason) = fps
            .as_mut()
            .map(|tracker| tracker.sample(&targets()))
            .unwrap_or_else(|| (FrameMetrics::default(), fps_error.clone()));
        let sensors: GpuSensors = sensors
            .as_mut()
            .map(|driver| driver.sample())
            .unwrap_or_default();
        if level == PerfLevel::Detail
            && display_updated.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(5))
        {
            display_mode = WinDisplay.current_output_mode().ok();
            display_updated = Some(Instant::now());
        }
        let sample = PerfSample {
            level,
            fps: frames.fps,
            fps_unavailable_reason: reason,
            frame_time_ms: frames.frame_time_ms,
            fps_1_low: frames.fps_1_low,
            cpu_percent: if detailed { cpu } else { None },
            ram_used_gb: memory.map(|value| value.0),
            ram_total_gb: memory.map(|value| value.1),
            gpu_percent: gpu_sample.0,
            vram_used_gb: gpu_sample.1,
            vram_total_gb: gpu_sample.2,
            gpu_temp_c: sensors.temperature_c,
            gpu_power_w: sensors.power_w,
            gpu_fan_rpm: sensors.fan_rpm,
            gpu_fan_percent: sensors.fan_percent,
            display_mode: display_mode.clone(),
        };
        match sink.try_send(sample) {
            Ok(()) | Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => break,
        }
    }
    if let Some(mut tracker) = fps {
        tracker
            .stop()
            .map_err(|reason| PortError::new(ErrorCode::Io, reason, true))?;
    }
    Ok(())
}
impl PerfBackend for WinPerfBackend {
    fn set_level(
        &self,
        level: PerfLevel,
        session_target: Option<&SessionId>,
        sink: EventSink<PerfSample>,
    ) -> PortResult<Option<Box<dyn Subscription>>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Sampling state lock poisoned", false))?;
        stop_sampler(&mut state)?;
        if level == PerfLevel::Off {
            return Ok(None);
        }
        let generation = state
            .generation
            .checked_add(1)
            .ok_or_else(|| PortError::new(ErrorCode::Io, "Sampling generation exhausted", false))?;
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_stop = stop.clone();
        let session_target = session_target.cloned();
        let resolver = self.session_resolver.clone();
        let thread = thread::Builder::new()
            .name("shell-perf".into())
            .spawn(move || run_sampler(level, sink, thread_stop, session_target, resolver))
            .map_err(|error| {
                PortError::new(
                    ErrorCode::Io,
                    format!("Cannot start sampling: {error}"),
                    true,
                )
            })?;
        state.generation = generation;
        state.sampler = Some(Sampler {
            generation,
            stop,
            thread,
        });
        Ok(Some(Box::new(PerfSubscription {
            state: self.state.clone(),
            generation,
        })))
    }
    fn stop(&self) -> PortResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Sampling state lock poisoned", false))?;
        stop_sampler(&mut state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn reports_unknown_fps_and_stops_or_replaces_sampler() {
        let perf = WinPerfBackend::default();
        let (first_tx, first_rx) = sync_channel(1);
        let first = perf
            .set_level(
                PerfLevel::Fps,
                Some(&SessionId("inactive".into())),
                first_tx,
            )
            .unwrap()
            .unwrap();
        let sample = first_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(sample.fps.is_none() && sample.fps_unavailable_reason.is_some());
        let (second_tx, second_rx) = sync_channel(1);
        let second = perf
            .set_level(PerfLevel::Standard, None, second_tx)
            .unwrap()
            .unwrap();
        drop(first);
        let sample = second_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(sample.level, PerfLevel::Standard);
        assert!(sample.cpu_percent.is_some());
        assert!(sample.ram_used_gb.is_some() && sample.ram_total_gb.is_some());
        perf.stop().unwrap();
        assert!(perf.state.lock().unwrap().sampler.is_none());
        drop(second);
    }

    #[test]
    fn cpu_percentage_uses_two_samples() {
        assert_eq!(cpu_percentage(Some((50, 100)), Some((75, 200))), Some(75.0));
        assert_eq!(cpu_percentage(Some((50, 100)), Some((75, 100))), None);
    }

    #[test]
    fn engine_utilization_combines_processes_only_within_same_engine() {
        let value = busiest_engine([
            ("pid_1_luid_a_phys_0_eng_0".into(), 20.0),
            ("pid_2_luid_a_phys_0_eng_0".into(), 30.0),
            ("pid_1_luid_a_phys_0_eng_1".into(), 40.0),
            ("pid_3_luid_b_phys_0_eng_0".into(), f64::NAN),
        ]);
        assert_eq!(value.map(|(_, percent)| percent), Some(50.0));
        assert_eq!(busiest_engine([("bad".into(), 80.0)]), None);
        let tied = busiest_engine([
            ("pid_1_luid_a_phys_0_eng_0".into(), 0.0),
            ("pid_2_luid_b_phys_0_eng_0".into(), 0.0),
        ])
        .unwrap();
        assert_eq!(tied.0, "b_phys_0_eng_0");
    }

    #[test]
    fn gpu_memory_is_not_lost_when_only_one_adapter_counter_is_available() {
        let totals = HashMap::from([("adapter".to_owned(), 8.0)]);
        let values = vec![("luid_adapter_phys_0".to_owned(), 1024.0 * 1024.0 * 1024.0)];
        assert_eq!(
            gpu_values(None, values.clone(), &totals),
            (None, Some(1.0), Some(8.0))
        );
        let mut ambiguous = values;
        ambiguous.push(("luid_other_phys_0".into(), 0.0));
        assert_eq!(gpu_values(None, ambiguous, &totals), (None, None, None));
    }

    #[test]
    #[ignore = "requires Windows GPU performance counters"]
    fn reads_real_gpu_engine_counter() {
        let mut counter = GpuCounter::new().expect("GPU performance counter unavailable");
        std::thread::sleep(Duration::from_secs(1));
        let (value, memory, total) = counter.sample();
        let value = value.expect("GPU performance counter has no valid values");
        eprintln!(
            "GPU utilization: {value}%, dedicated usage: {memory:?} GiB, capacity: {total:?} GiB"
        );
        assert!((0.0..=100.0).contains(&value));
        assert!(memory.is_some_and(|value| value >= 0.0));
        assert!(total.is_some_and(|value| value >= 0.0));
    }
}
