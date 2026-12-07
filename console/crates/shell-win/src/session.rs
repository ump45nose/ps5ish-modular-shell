//! Session ownership and lifecycle. Process identities are never exposed to the UI.
use crate::{
    process::{inspector::handle_identity, take_baseline, WinProcessInspector},
    registry::WinRegistryReader,
};
use shell_core::{
    error::{ErrorCode, PortError},
    ids::{GameWindowToken, ProcessToken, SessionId},
    ports::{
        EventSink, FocusResult, LaunchReceipt, Platform, PortResult, ProcessInfo, ProcessInspector,
        RegistryReader, RunningInterval, SessionBackend, SessionCompletion, SessionEvent,
        SessionLifecycle, SessionUpdate, Subscription, TrackingSpec,
    },
};
use std::{
    collections::{HashMap, HashSet},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Sender},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT, WPARAM},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    System::{
        Com::CoTaskMemFree,
        SystemInformation::{GetSystemDirectoryW, GetTickCount64, GetWindowsDirectoryW},
        Threading::{
            GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_TERMINATE,
        },
        WindowsProgramming::QueryUnbiasedInterruptTime,
    },
    UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86,
        SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, PostMessageW, SetForegroundWindow, GWL_EXSTYLE, GW_OWNER, WM_CLOSE,
        WS_EX_TOOLWINDOW,
    },
};

fn err(code: ErrorCode, message: &'static str) -> PortError {
    PortError::new(code, message, false)
}
fn norm(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}
fn shared_root(path: &Path) -> bool {
    if !path.is_absolute() {
        return true;
    }
    let n = norm(path);
    if n.len() <= 2 || n.starts_with(r"\\") && n.matches('\\').count() <= 3 {
        return true;
    }
    static SYSTEM_ROOTS: OnceLock<Vec<String>> = OnceLock::new();
    SYSTEM_ROOTS
        .get_or_init(|| {
            let mut paths = Vec::new();
            let mut buffer = vec![0u16; 32768];
            let len = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
            if len > 0 && len < buffer.len() {
                let windows = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
                paths.push(norm(&windows));
                paths.push(norm(&windows.join("SysWOW64")));
            }
            let len = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
            if len > 0 && len < buffer.len() {
                paths.push(norm(Path::new(&String::from_utf16_lossy(&buffer[..len]))));
            }
            for id in [
                &FOLDERID_ProgramFiles,
                &FOLDERID_ProgramFilesX64,
                &FOLDERID_ProgramFilesX86,
            ] {
                if let Ok(raw) = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) } {
                    let value = unsafe { raw.to_string() }.ok();
                    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
                    if let Some(value) = value {
                        paths.push(norm(Path::new(&value)));
                    }
                }
            }
            paths
        })
        .contains(&n)
}
fn excluded(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "steam.exe"
            | "steamservice.exe"
            | "steamwebhelper.exe"
            | "epicgameslauncher.exe"
            | "explorer.exe"
            | "svchost.exe"
            | "services.exe"
            | "eac_launcher.exe"
            | "easyanticheat.exe"
            | "easyanticheat_eos.exe"
            | "beservice.exe"
            | "battleye.exe"
            | "vgc.exe"
    ) || {
        let normalized: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        normalized.contains("anticheat")
            || normalized.contains("battleye")
            || normalized.starts_with("beservice")
            || normalized.starts_with("easyanticheat")
    }
}
// Service identities are queried immediately before force-close; an incomplete
// or denied enumeration is an error, never permission to terminate.
fn service_pids() -> PortResult<HashSet<u32>> {
    use windows::{core::PCWSTR, Win32::System::Services::*};
    let raw =
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }
            .map_err(|_| {
                err(
                    ErrorCode::AccessDenied,
                    "Cannot enumerate service processes safely",
                )
            })?;
    struct ServiceManager(SC_HANDLE);
    impl Drop for ServiceManager {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
    let manager = ServiceManager(raw);
    let mut storage = vec![0usize; 262_144 / std::mem::size_of::<usize>()];
    let mut resume = 0u32;
    let mut pids = HashSet::new();
    loop {
        let mut needed = 0;
        let mut count = 0;
        let before = resume;
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                storage.as_mut_ptr().cast::<u8>(),
                storage.len() * std::mem::size_of::<usize>(),
            )
        };
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        let limit = storage.len() * std::mem::size_of::<usize>();
        if count as usize > limit / std::mem::size_of::<ENUM_SERVICE_STATUS_PROCESSW>() {
            return Err(err(
                ErrorCode::Io,
                "Service enumeration returned invalid data",
            ));
        }
        let entries = unsafe {
            std::slice::from_raw_parts(
                storage.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        pids.extend(
            entries
                .iter()
                .map(|entry| entry.ServiceStatusProcess.dwProcessId)
                .filter(|pid| *pid != 0),
        );
        match result {
            Ok(()) => return Ok(pids),
            Err(error) if error.code().0 as u32 == 0x800700ea && count > 0 && resume != before => {}
            Err(_) => {
                return Err(err(
                    ErrorCode::Io,
                    "Cannot enumerate all service processes safely",
                ))
            }
        }
    }
}
fn path_matches(path: &Path, expected: Option<&Path>, root: Option<&Path>) -> bool {
    let n = norm(path);
    expected.is_some_and(|e| norm(e) == n)
        || root.filter(|p| !shared_root(p)).is_some_and(|p| {
            let prefix = format!("{}\\", norm(p));
            n.starts_with(&prefix)
        })
}
fn is_launcher(path: &Path) -> bool {
    path.file_stem().is_some_and(|name| {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .contains("launcher")
    })
}
fn ordinary_auxiliary(path: &Path) -> bool {
    if excluded(path) || is_launcher(path) {
        return true;
    }
    let name: String = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    [
        "crash",
        "reporter",
        "installer",
        "uninstall",
        "unins",
        "setup",
        "updater",
    ]
    .iter()
    .any(|part| name.contains(part))
}
fn trusted_install_root(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute()
        || path
            .components()
            .any(|p| matches!(p, std::path::Component::ParentDir))
        || shared_root(path)
        || is_windows_process(path)
    {
        return None;
    }
    let root = std::fs::canonicalize(path).ok()?;
    if !root.is_dir() || shared_root(&root) || is_windows_process(&root) {
        return None;
    }
    Some(root)
}
fn executable_in_root(exe: &Path, root: &Path, supplied_root: &Path) -> bool {
    if !exe.is_absolute() || ordinary_auxiliary(exe) {
        return false;
    }
    let name = norm(exe);
    if ![root, supplied_root]
        .iter()
        .any(|base| name.starts_with(&format!("{}\\", norm(base))))
    {
        return false;
    }
    std::fs::canonicalize(exe)
        .ok()
        .is_some_and(|actual| norm(&actual).starts_with(&format!("{}\\", norm(root))))
}
fn is_windows_process(path: &Path) -> bool {
    let mut buffer = vec![0u16; 32768];
    let len = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
    if len == 0 || len >= buffer.len() {
        return true;
    }
    let root = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
    let prefix = format!("{}\\", norm(&root));
    norm(path).starts_with(&prefix)
}
fn created_after(token: &ProcessToken, utc_ms: i64) -> bool {
    // FILETIME ticks since 1601.
    let threshold = utc_ms
        .saturating_add(11_644_473_600_000)
        .saturating_mul(10_000);
    token.created_at >= threshold
}
struct State {
    spec: TrackingSpec,
    verified_receipt: Option<ProcessToken>,
    path_evidence: Option<ProcessToken>,
    ever_running: bool,
    uri_eligible: bool,
    ordinary_root: Option<PathBuf>,
    ordinary_token: Option<ProcessToken>,
    lifecycle: SessionLifecycle,
    owned: HashSet<ProcessToken>,
    killable: HashSet<ProcessToken>,
    game_processes: HashSet<ProcessToken>,
    launchers: HashSet<ProcessToken>,
    baseline: Option<HashMap<u32, Option<ProcessToken>>>,
    parents: HashMap<ProcessToken, OwnedHandle>,
    window: Option<GameWindowToken>,
    running_since: Option<i64>,
    transition_since: Option<i64>,
    intervals: Vec<RunningInterval>,
    misses: u32,
    last_seen: i64,
    last_tick: u64,
    last_unbiased: u64,
    completed: bool,
}
impl State {
    fn new(spec: TrackingSpec, receipt: LaunchReceipt) -> Self {
        let evidence = take_baseline(&receipt);
        let mut parents = HashMap::new();
        let mut verified_receipt = None;
        let mut baseline = None;
        if let Some(evidence) = evidence {
            baseline = Some(evidence.baseline);
            if let (Some(token), Some(handle)) = (&receipt.process, evidence.process) {
                if handle_identity(HANDLE(handle.as_raw_handle()), token.pid).as_ref()
                    == Some(token)
                {
                    parents.insert(token.clone(), handle);
                    verified_receipt = Some(token.clone());
                }
            }
        }
        let uri_eligible = matches!(spec.platform, Platform::Steam | Platform::Epic)
            && receipt.process.is_none()
            && baseline.is_some();
        let ordinary_root = if uri_eligible {
            spec.install_root.as_deref().and_then(trusted_install_root)
        } else {
            None
        };
        Self {
            spec,
            baseline,
            verified_receipt,
            path_evidence: None,
            ever_running: false,
            uri_eligible,
            ordinary_root,
            ordinary_token: None,
            lifecycle: SessionLifecycle::Launching,
            owned: HashSet::new(),
            killable: HashSet::new(),
            game_processes: HashSet::new(),
            launchers: HashSet::new(),
            parents,
            window: None,
            running_since: None,
            transition_since: None,
            intervals: Vec::new(),
            misses: 0,
            last_seen: 0,
            last_tick: 0,
            last_unbiased: 0,
            completed: false,
        }
    }
    fn end_interval(&mut self, end: i64) {
        if let Some(start) = self.running_since.take() {
            if end > start {
                self.intervals.push(RunningInterval { start, end });
            }
        }
    }
    fn is_new(&self, token: &ProcessToken) -> bool {
        if !created_after(token, self.spec.launch_started_at) {
            return false;
        }
        let Some(baseline) = &self.baseline else {
            return false;
        };
        match baseline.get(&token.pid) {
            None => true,
            Some(Some(previous)) => previous != token,
            Some(None) => false,
        }
    }
    fn ordinary_fresh(&self, token: &ProcessToken) -> bool {
        if !created_after(token, self.spec.launch_started_at.saturating_sub(2_000)) {
            return false;
        }
        match self
            .baseline
            .as_ref()
            .and_then(|baseline| baseline.get(&token.pid))
        {
            None => self.baseline.is_some(),
            Some(Some(previous)) => previous != token,
            Some(None) => false,
        }
    }
    fn ordinary_process(&self, row: &ProcessInfo) -> bool {
        let (Some(root), Some(supplied), Some(token), Some(exe)) = (
            &self.ordinary_root,
            &self.spec.install_root,
            &row.token,
            &row.executable,
        ) else {
            return false;
        };
        self.uri_eligible && self.ordinary_fresh(token) && executable_in_root(exe, root, supplied)
    }
    fn ordinary_gate(&self, steam_match: bool) -> bool {
        self.uri_eligible
            && (self.spec.platform == Platform::Epic
                || (self.spec.platform == Platform::Steam && steam_match))
    }
    fn choose_ordinary(
        &mut self,
        rows: &[ProcessInfo],
        select: impl Fn(&HashSet<ProcessToken>) -> WindowChoice,
    ) -> Option<GameWindowToken> {
        if !self.uri_eligible {
            return None;
        }
        let eligible: Vec<_> = rows
            .iter()
            .filter(|row| {
                self.ordinary_process(row)
                    && self
                        .ordinary_token
                        .as_ref()
                        .is_none_or(|token| row.token.as_ref() == Some(token))
            })
            .collect();
        let preferred: HashSet<_> = eligible
            .iter()
            .filter_map(|row| {
                let expected = self.spec.expected_executable.as_deref()?;
                (norm(row.executable.as_deref()?) == norm(expected))
                    .then(|| row.token.clone())
                    .flatten()
            })
            .collect();
        let all: HashSet<_> = eligible
            .iter()
            .filter_map(|row| row.token.clone())
            .collect();
        let choice = if preferred.is_empty() {
            select(&all)
        } else {
            match select(&preferred) {
                WindowChoice::Missing => select(&all),
                other => other,
            }
        };
        match choice {
            WindowChoice::One(window) => {
                self.ordinary_token = Some(window.process.clone());
                Some(window)
            }
            WindowChoice::Missing | WindowChoice::Ambiguous => None,
        }
    }
    fn ordinary_live(&self, rows: &[ProcessInfo]) -> bool {
        self.ordinary_token.as_ref().is_some_and(|token| {
            rows.iter()
                .any(|row| row.token.as_ref() == Some(token) && self.ordinary_process(row))
        })
    }
    fn window_authorized(&self, window: &GameWindowToken) -> PortResult<bool> {
        if !WinProcessInspector.validate_window(window)?
            || !matches!(window_choice(&HashSet::from([window.process.clone()])), WindowChoice::One(ref current) if current == window)
        {
            return Ok(false);
        }
        if self.game_processes.contains(&window.process) {
            return Ok(true);
        }
        if self.ordinary_token.as_ref() != Some(&window.process) {
            return Ok(false);
        }
        if self.spec.platform == Platform::Steam && !steam_presence(&self.spec)?.1 {
            return Ok(false);
        }
        Ok(WinProcessInspector
            .snapshot()?
            .iter()
            .any(|row| row.token.as_ref() == Some(&window.process) && self.ordinary_process(row)))
    }
    fn remember_parent(&mut self, token: &ProcessToken) {
        if self.parents.contains_key(token) || self.parents.len() >= 256 {
            return;
        }
        if let Ok(handle) =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, token.pid) }
        {
            if handle_identity(handle, token.pid).as_ref() == Some(token) {
                self.parents.insert(token.clone(), unsafe {
                    OwnedHandle::from_raw_handle(handle.0)
                });
            } else {
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }
    fn verified_parent(&self, pid: u32, child: &ProcessToken) -> bool {
        self.parents.iter().any(|(parent, handle)| {
            if parent.pid != pid || parent.created_at > child.created_at {
                return false;
            }
            let (mut created, mut exited, mut kernel, mut user) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            let raw = HANDLE(handle.as_raw_handle());
            if unsafe { GetProcessTimes(raw, &mut created, &mut exited, &mut kernel, &mut user) }
                .is_err()
            {
                return false;
            }
            let exit =
                ((u64::from(exited.dwHighDateTime) << 32) | u64::from(exited.dwLowDateTime)) as i64;
            exit == 0 || child.created_at <= exit
        })
    }
    fn matches_game_path(&self, exe: &Path) -> bool {
        match self.spec.expected_executable.as_deref() {
            Some(expected) => norm(exe) == norm(expected),
            None => path_matches(exe, None, self.spec.install_root.as_deref()),
        }
    }
    fn update_ownership(&mut self, rows: &[ProcessInfo]) {
        let live: HashSet<_> = rows.iter().filter_map(|p| p.token.clone()).collect();
        self.owned.retain(|t| live.contains(t));
        self.killable.retain(|t| live.contains(t));
        self.game_processes.retain(|t| live.contains(t));
        self.launchers.retain(|t| live.contains(t));
        if !self.ever_running && self.path_evidence.is_none() {
            let candidates: Vec<_> = rows
                .iter()
                .filter_map(|p| {
                    let token = p.token.as_ref()?;
                    let exe = p.executable.as_ref()?;
                    (self.is_new(token)
                        && !excluded(exe)
                        && !is_launcher(exe)
                        && self.matches_game_path(exe))
                    .then_some(token.clone())
                })
                .collect();
            if candidates.len() == 1 {
                self.path_evidence = candidates.into_iter().next();
            }
        }
        // Repeat to handle multi-level handoffs observed in one process snapshot.
        loop {
            let mut changed = false;
            for p in rows {
                let Some(token) = &p.token else { continue };
                let Some(exe) = &p.executable else { continue };
                if excluded(exe) || self.owned.contains(token) {
                    continue;
                }
                let receipt = self.verified_receipt.as_ref() == Some(token);
                let child = self.is_new(token)
                    && p.parent_pid
                        .is_some_and(|pid| self.verified_parent(pid, token))
                    && !is_windows_process(exe);
                if receipt || child {
                    self.owned.insert(token.clone());
                    // A descendant can be an anti-cheat or other helper. Only
                    // the launch receipt or explicitly identified EXE grants termination.
                    if receipt
                        || (child
                            && self
                                .spec
                                .expected_executable
                                .as_ref()
                                .is_some_and(|expected| norm(expected) == norm(exe)))
                    {
                        self.killable.insert(token.clone());
                    }
                    if self
                        .spec
                        .expected_executable
                        .as_ref()
                        .is_some_and(|expected| norm(expected) == norm(exe))
                        || (receipt && self.spec.platform == Platform::Xbox)
                    {
                        self.game_processes.insert(token.clone());
                    }
                    self.remember_parent(token);
                    if is_launcher(exe) {
                        self.launchers.insert(token.clone());
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    fn window_candidates(&self) -> HashSet<ProcessToken> {
        self.game_processes
            .difference(&self.launchers)
            .cloned()
            .collect()
    }
    fn non_steam_running(&self, rows: &[ProcessInfo]) -> bool {
        self.game_processes
            .iter()
            .any(|t| !self.launchers.contains(t))
            || self.path_evidence.as_ref().is_some_and(|evidence| {
                rows.iter().any(|process| {
                    let same_identity = process.token.as_ref() == Some(evidence);
                    let unreadable_same_pid = process.token.is_none()
                        && process.pid == evidence.pid
                        && self.lifecycle == SessionLifecycle::Running;
                    (same_identity || unreadable_same_pid)
                        && process.executable.as_ref().is_some_and(|exe| {
                            !excluded(exe) && !is_launcher(exe) && self.matches_game_path(exe)
                        })
                })
            })
    }
    fn observe_with_transition(&mut self, now: i64, alive: bool) -> bool {
        if !alive
            && self.spec.platform != Platform::Steam
            && !self.launchers.is_empty()
            && self.lifecycle != SessionLifecycle::LauncherTransition
        {
            if self.lifecycle == SessionLifecycle::Running {
                let last = self.last_seen;
                self.end_interval(last);
                self.transition_since = Some(now);
            }
            self.lifecycle = SessionLifecycle::LauncherTransition;
        }
        self.observe(now, alive)
    }
    fn observe(&mut self, now: i64, alive: bool) -> bool {
        if alive {
            self.misses = 0;
            self.last_seen = now;
            if self.running_since.is_none() {
                self.running_since = Some(now);
            }
            self.lifecycle = SessionLifecycle::Running;
            self.ever_running = true;
            self.transition_since = None;
            return false;
        }
        self.window = None;
        if self.lifecycle == SessionLifecycle::Running {
            self.misses += 1;
            let done = if self.spec.platform == Platform::Steam {
                self.misses >= 2
            } else {
                self.misses >= 3 && now.saturating_sub(self.last_seen) >= 3_000
            };
            if done {
                self.end_interval(self.last_seen);
                self.completed = true;
                return true;
            }
        } else {
            let grace = if self.lifecycle == SessionLifecycle::LauncherTransition
                || matches!(
                    self.spec.platform,
                    Platform::Steam | Platform::Epic | Platform::Xbox
                ) {
                90_000
            } else {
                45_000
            };
            let start = self.transition_since.unwrap_or(self.spec.launch_started_at);
            if now.saturating_sub(start) >= grace {
                self.lifecycle = SessionLifecycle::Failed;
                self.completed = true;
                return true;
            }
        }
        false
    }
    fn update(&self, error: Option<PortError>) -> SessionUpdate {
        SessionUpdate {
            session_id: self.spec.session_id.clone(),
            lifecycle: self.lifecycle,
            running_since: self.running_since,
            can_focus: self.window.is_some(),
            can_close: self.window.is_some(),
            can_force_close: !self.killable.is_empty(),
            error,
            focus_loss_reason: None,
        }
    }
    fn completion(&self) -> SessionCompletion {
        SessionCompletion {
            session_id: self.spec.session_id.clone(),
            intervals: self.intervals.clone(),
        }
    }
}
enum WindowChoice {
    Missing,
    One(GameWindowToken),
    Ambiguous,
}
struct WindowCandidates<'a> {
    owned: &'a HashSet<ProcessToken>,
    candidate: Option<GameWindowToken>,
    ambiguous: bool,
}
fn main_window(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool()
        || unsafe { IsIconic(hwnd) }.as_bool()
        || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok()
        || (unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0) != 0
    {
        return false;
    }
    let mut cloaked = 0u32;
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    }
    .is_err()
        || cloaked != 0
    {
        return false;
    }
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
        && rect.right > rect.left
        && rect.bottom > rect.top
}
unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let state = unsafe { &mut *(data.0 as *mut WindowCandidates<'_>) };
    if !main_window(hwnd) {
        return BOOL(1);
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if let Some(token) = state.owned.iter().find(|t| t.pid == pid) {
        let candidate = GameWindowToken {
            handle: hwnd.0 as usize,
            process: token.clone(),
        };
        if WinProcessInspector
            .validate_window(&candidate)
            .unwrap_or(false)
        {
            if state.candidate.is_some() {
                state.ambiguous = true;
                return BOOL(0);
            }
            state.candidate = Some(candidate);
        }
    }
    BOOL(1)
}
fn window_choice(owned: &HashSet<ProcessToken>) -> WindowChoice {
    let mut state = WindowCandidates {
        owned,
        candidate: None,
        ambiguous: false,
    };
    let result = unsafe { EnumWindows(Some(find_window), LPARAM(&mut state as *mut _ as isize)) };
    if state.ambiguous {
        WindowChoice::Ambiguous
    } else if result.is_err() {
        WindowChoice::Missing
    } else {
        match state.candidate {
            Some(window) => WindowChoice::One(window),
            None => WindowChoice::Missing,
        }
    }
}
fn window_for(owned: &HashSet<ProcessToken>) -> Option<GameWindowToken> {
    match window_choice(owned) {
        WindowChoice::One(window) => Some(window),
        _ => None,
    }
}
fn steam_presence(spec: &TrackingSpec) -> PortResult<(bool, bool)> {
    steam_presence_from(spec, &WinRegistryReader)
}
fn steam_presence_from(
    spec: &TrackingSpec,
    registry: &dyn RegistryReader,
) -> PortResult<(bool, bool)> {
    let app_id: u32 = spec
        .game_id
        .0
        .strip_prefix("steam:")
        .and_then(|s| s.parse().ok())
        .filter(|id| *id != 0)
        .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid Steam game ID"))?;
    let active = registry.read_hkcu_u32(r"Software\Valve\Steam", "RunningAppID")?;
    let matched = active == Some(app_id);
    if matched {
        return Ok((true, true));
    }
    let running =
        registry.read_hkcu_u32(&format!(r"Software\Valve\Steam\Apps\{app_id}"), "Running")?;
    Ok((running.is_some_and(|v| v != 0), false))
}
fn unbiased_ms() -> Option<u64> {
    let mut value = 0;
    unsafe { QueryUnbiasedInterruptTime(&mut value) }
        .as_bool()
        .then_some(value / 10_000)
}
struct Job {
    state: Arc<Mutex<State>>,
    stop: Sender<()>,
    join: Option<JoinHandle<()>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
struct SessionSubscription {
    job: Arc<Mutex<Option<Job>>>,
    state: Arc<Mutex<State>>,
}
impl Subscription for SessionSubscription {}
impl Drop for SessionSubscription {
    fn drop(&mut self) {
        if let Ok(mut job) = self.job.lock() {
            if job
                .as_ref()
                .is_some_and(|j| Arc::ptr_eq(&j.state, &self.state))
            {
                job.take();
            }
        }
    }
}
#[derive(Default)]
pub struct WinSessionTracker {
    job: Arc<Mutex<Option<Job>>>,
}
impl WinSessionTracker {
    /// Already attributed live processes only; stale sessions never use foreground fallback.
    pub fn owned_process_ids(&self, session_id: &SessionId) -> Vec<u32> {
        let Ok(job) = self.job.lock() else {
            return Vec::new();
        };
        let Some(job) = job.as_ref() else {
            return Vec::new();
        };
        let Ok(state) = job.state.lock() else {
            return Vec::new();
        };
        if &state.spec.session_id != session_id || state.completed {
            return Vec::new();
        }
        state
            .owned
            .iter()
            .filter(|token| {
                let Ok(handle) =
                    (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, token.pid) })
                else {
                    return false;
                };
                let valid = handle_identity(handle, token.pid).as_ref() == Some(*token);
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
                valid
            })
            .map(|token| token.pid)
            .collect()
    }
    /// Returns a currently owned window after revalidating its native identity.
    pub fn capture_target(
        &self,
        session_id: &SessionId,
    ) -> PortResult<(shell_core::ids::GameId, GameWindowToken)> {
        let job = self
            .job
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        let state = job
            .as_ref()
            .ok_or_else(|| err(ErrorCode::StaleSession, "Session is no longer tracked"))?
            .state
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        if &state.spec.session_id != session_id || state.completed {
            return Err(err(ErrorCode::StaleSession, "Session is no longer active"));
        }
        let window = state
            .window
            .as_ref()
            .ok_or_else(|| err(ErrorCode::OwnershipUnknown, "No confirmed game window"))?;
        if !state.window_authorized(window)? {
            return Err(err(
                ErrorCode::OwnershipUnknown,
                "Game window is no longer confirmed",
            ));
        }
        Ok((state.spec.game_id.clone(), window.clone()))
    }
}
impl SessionBackend for WinSessionTracker {
    fn begin(
        &self,
        spec: TrackingSpec,
        receipt: LaunchReceipt,
        sink: EventSink<SessionEvent>,
    ) -> PortResult<Box<dyn Subscription>> {
        let mut job = self
            .job
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        if job.is_some() {
            return Err(err(
                ErrorCode::InvalidArgument,
                "A session is already tracked",
            ));
        }
        if spec.session_id.0.is_empty() || spec.game_id.0.is_empty() {
            return Err(err(
                ErrorCode::InvalidArgument,
                "Session and game IDs are required",
            ));
        }
        let state = Arc::new(Mutex::new(State::new(spec, receipt)));
        let worker_state = state.clone();
        let (stop, receive) = mpsc::channel();
        let join = thread::Builder::new()
            .name("session-tracker".into())
            .spawn(move || loop {
                let now = chrono::Utc::now().timestamp_millis();
                let rows = WinProcessInspector.snapshot();
                let mut s = match worker_state.lock() {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let mut problem = None;
                let mut completed = false;
                match rows {
                    Err(e) => problem = Some(e),
                    Ok(rows) => {
                        s.update_ownership(&rows);
                        let observed = if s.spec.platform == Platform::Steam {
                            steam_presence(&s.spec)
                        } else {
                            Ok((s.non_steam_running(&rows), false))
                        };
                        match observed {
                            Err(e) => {
                                s.window = None;
                                problem = Some(e);
                            }
                            Ok((observed, steam_match)) => {
                                let allow_ordinary = s.ordinary_gate(steam_match);
                                let strong_candidates = s.window_candidates();
                                let strong_window = window_for(&strong_candidates);
                                let ordinary_window =
                                    if allow_ordinary && strong_candidates.is_empty() {
                                        s.choose_ordinary(&rows, window_choice)
                                    } else {
                                        None
                                    };
                                let alive = observed
                                    || (s.spec.platform == Platform::Epic
                                        && (ordinary_window.is_some() || s.ordinary_live(&rows)));
                                let tick = unsafe { GetTickCount64() };
                                if let Some(unbiased) = unbiased_ms() {
                                    if s.last_tick != 0
                                        && tick.saturating_sub(s.last_tick)
                                            > unbiased
                                                .saturating_sub(s.last_unbiased)
                                                .saturating_add(1000)
                                    {
                                        let last_seen = s.last_seen;
                                        s.end_interval(last_seen);
                                    }
                                    s.last_tick = tick;
                                    s.last_unbiased = unbiased;
                                }
                                completed = s.observe_with_transition(now, alive);
                                if alive {
                                    s.window = strong_window.or(ordinary_window);
                                }
                            }
                        }
                    }
                }
                let _ = sink.try_send(SessionEvent::Update(s.update(problem)));
                let completion = completed.then(|| s.completion());
                drop(s);
                if let Some(completion) = completion {
                    let mut event = SessionEvent::Completed(completion);
                    loop {
                        match sink.try_send(event) {
                            Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => break,
                            Err(mpsc::TrySendError::Full(returned)) => event = returned,
                        }
                        if receive.recv_timeout(Duration::from_millis(100)).is_ok() {
                            break;
                        }
                    }
                    break;
                }
                if receive.recv_timeout(Duration::from_secs(1)).is_ok() {
                    break;
                }
            })
            .map_err(|_| err(ErrorCode::Io, "Unable to create session tracker thread"))?;
        *job = Some(Job {
            state: state.clone(),
            stop,
            join: Some(join),
        });
        Ok(Box::new(SessionSubscription {
            job: self.job.clone(),
            state,
        }))
    }
    fn focus(&self, session_id: &SessionId) -> PortResult<FocusResult> {
        let job = self
            .job
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        let state = job
            .as_ref()
            .ok_or_else(|| err(ErrorCode::StaleSession, "Session is no longer tracked"))?
            .state
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        if &state.spec.session_id != session_id || state.completed {
            return Err(err(ErrorCode::StaleSession, "Session is no longer active"));
        }
        let window = state
            .window
            .as_ref()
            .ok_or_else(|| err(ErrorCode::OwnershipUnknown, "No confirmed game window"))?;
        if !state.window_authorized(window)? {
            return Err(err(
                ErrorCode::OwnershipUnknown,
                "Game window is no longer confirmed",
            ));
        }
        Ok(
            if unsafe { SetForegroundWindow(HWND(window.handle as *mut _)) }.as_bool() {
                FocusResult::Focused
            } else {
                FocusResult::FocusRequired
            },
        )
    }
    fn close(&self, session_id: &SessionId, force: bool) -> PortResult<()> {
        let job = self
            .job
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        let state = job
            .as_ref()
            .ok_or_else(|| err(ErrorCode::StaleSession, "Session is no longer tracked"))?
            .state
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        if &state.spec.session_id != session_id || state.completed {
            return Err(err(ErrorCode::StaleSession, "Session is no longer active"));
        }
        if !force {
            let window = state
                .window
                .as_ref()
                .ok_or_else(|| err(ErrorCode::OwnershipUnknown, "No confirmed game window"))?;
            if !state.window_authorized(window)? {
                return Err(err(
                    ErrorCode::OwnershipUnknown,
                    "Game window is no longer confirmed",
                ));
            }
            unsafe {
                PostMessageW(
                    Some(HWND(window.handle as *mut _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                )
            }
            .map_err(|_| {
                err(
                    ErrorCode::AccessDenied,
                    "Windows refused to close the game window",
                )
            })?;
            return Ok(());
        }
        if state.killable.is_empty() {
            return Err(err(
                ErrorCode::OwnershipUnknown,
                "No confirmed process may be terminated",
            ));
        }
        let services = service_pids()?;
        if state
            .killable
            .iter()
            .any(|token| services.contains(&token.pid))
        {
            return Err(err(
                ErrorCode::AccessDenied,
                "Service processes cannot be force closed",
            ));
        }
        for token in &state.killable {
            let h = unsafe {
                OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    token.pid,
                )
            }
            .map_err(|_| {
                err(
                    ErrorCode::AccessDenied,
                    "Cannot open a confirmed game process for termination",
                )
            })?;
            struct Guard(HANDLE);
            impl Drop for Guard {
                fn drop(&mut self) {
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
            let guard = Guard(h);
            if handle_identity(guard.0, token.pid).as_ref() != Some(token) {
                return Err(err(
                    ErrorCode::OwnershipUnknown,
                    "Process identity changed before termination",
                ));
            }
            unsafe { TerminateProcess(guard.0, 1) }.map_err(|_| {
                err(
                    ErrorCode::AccessDenied,
                    "Windows refused to terminate a game process",
                )
            })?;
        }
        Ok(())
    }
    fn stop_tracking(&self, session_id: &SessionId) -> PortResult<SessionCompletion> {
        let mut slot = self
            .job
            .lock()
            .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
        let job = slot
            .as_ref()
            .ok_or_else(|| err(ErrorCode::StaleSession, "Session is no longer tracked"))?;
        let completion = {
            let mut s = job
                .state
                .lock()
                .map_err(|_| err(ErrorCode::Io, "Session lock poisoned"))?;
            if &s.spec.session_id != session_id {
                return Err(err(ErrorCode::StaleSession, "Session is no longer tracked"));
            }
            let last = s.last_seen;
            s.end_interval(last);
            s.completed = true;
            s.completion()
        };
        slot.take();
        Ok(completion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::ids::GameId;
    fn spec(platform: Platform) -> TrackingSpec {
        TrackingSpec {
            session_id: SessionId("session".into()),
            game_id: GameId(
                if platform == Platform::Steam {
                    "steam:123"
                } else {
                    "local:id"
                }
                .into(),
            ),
            launch_started_at: 1_700_000_000_000,
            expected_executable: Some(PathBuf::from(r"C:\Games\Game\game.exe")),
            install_root: Some(PathBuf::from(r"C:\Games\Game")),
            platform,
        }
    }
    fn state(platform: Platform) -> State {
        let spec = spec(platform);
        let mut state = State::new(
            spec.clone(),
            LaunchReceipt {
                accepted_at: spec.launch_started_at,
                process: None,
            },
        );
        state.baseline = Some(HashMap::new());
        state
    }
    fn token(pid: u32, ms: i64) -> ProcessToken {
        ProcessToken {
            pid,
            created_at: (ms + 11_644_473_600_000) * 10_000,
        }
    }
    fn row(pid: u32, ms: i64, path: &str) -> ProcessInfo {
        ProcessInfo {
            pid,
            token: Some(token(pid, ms)),
            parent_pid: None,
            executable: Some(PathBuf::from(path)),
        }
    }
    #[test]
    fn paths_use_directory_boundaries_and_reject_shared_system_roots() {
        assert!(path_matches(
            Path::new(r"C:\Games\Game\bin\game.exe"),
            None,
            Some(Path::new(r"C:\Games\Game"))
        ));
        assert!(!path_matches(
            Path::new(r"C:\Games\GameOther\game.exe"),
            None,
            Some(Path::new(r"C:\Games\Game"))
        ));
        assert!(shared_root(Path::new(r"C:\")));
        let mut buf = vec![0u16; 32768];
        let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
        let windows = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        assert!(shared_root(&windows));
        assert!(shared_root(&windows.join("System32")));
        assert!(shared_root(&windows.join("SysWOW64")));
        assert!(!path_matches(
            &windows.join("System32").join("cmd.exe"),
            None,
            Some(&windows.join("System32"))
        ));
    }
    #[test]
    fn baseline_pid_reuse_unknown_and_shared_clients_do_not_grant_control() {
        let mut s = state(Platform::Local);
        let t = s.spec.launch_started_at;
        let rows = vec![
            row(1, t - 1000, r"C:\Games\Game\game.exe"),
            row(2, t + 1000, r"C:\Games\GameOther\game.exe"),
            row(3, t + 1000, r"C:\Games\Game\steam.exe"),
            row(4, t + 1000, r"C:\Games\Game\game.exe"),
            ProcessInfo {
                pid: 5,
                token: None,
                parent_pid: None,
                executable: None,
            },
        ];
        s.update_ownership(&rows);
        assert!(s.owned.is_empty());
        s.update_ownership(&[row(4, t - 2000, r"C:\Games\Game\game.exe")]);
        assert!(s.owned.is_empty());
    }
    #[test]
    fn baseline_rejects_existing_and_unknown_identities_but_allows_reuse() {
        let mut s = state(Platform::Local);
        let t = s.spec.launch_started_at;
        let prior = token(10, t + 1);
        s.baseline = Some(HashMap::from([(10, Some(prior.clone())), (11, None)]));
        let existing = row(10, t + 1, r"C:\Games\Game\game.exe");
        let unknown = row(11, t + 2, r"C:\Games\Game\game.exe");
        s.update_ownership(&[existing, unknown]);
        assert!(s.owned.is_empty());
        let reused = row(10, t + 3, r"C:\Games\Game\game.exe");
        s.update_ownership(&[reused]);
        assert!(!s.owned.contains(&token(10, t + 3)));
    }
    #[test]
    fn failure_grace_and_exit_debounce_settle_only_confirmed_running() {
        let mut local = state(Platform::Local);
        let t = local.spec.launch_started_at;
        assert!(!local.observe(t + 44_999, false));
        assert!(local.observe(t + 45_000, false));
        assert_eq!(local.lifecycle, SessionLifecycle::Failed);
        assert!(local.completion().intervals.is_empty());
        let mut steam = state(Platform::Steam);
        let t = steam.spec.launch_started_at;
        assert!(!steam.observe(t + 89_999, false));
        assert!(steam.observe(t + 90_000, false));
        let mut local = state(Platform::Local);
        assert!(!local.observe(t, true));
        assert!(!local.observe(t + 1000, true));
        assert!(!local.observe(t + 2000, false));
        assert!(!local.observe(t + 3000, false));
        assert!(local.observe(t + 4000, false));
        assert_eq!(
            local.completion().intervals,
            vec![RunningInterval {
                start: t,
                end: t + 1000
            }]
        );
        let mut steam = state(Platform::Steam);
        assert!(!steam.observe(t, true));
        assert!(!steam.observe(t + 1000, false));
        assert!(steam.observe(t + 2000, false));
    }
    #[test]
    fn stale_session_cannot_control_or_capture() {
        let tracker = WinSessionTracker::default();
        let id = SessionId("missing".into());
        assert_eq!(
            tracker.close(&id, true).unwrap_err().code,
            ErrorCode::StaleSession
        );
        assert_eq!(
            tracker.focus(&id).unwrap_err().code,
            ErrorCode::StaleSession
        );
        assert_eq!(
            tracker.capture_target(&id).unwrap_err().code,
            ErrorCode::StaleSession
        );
    }
    #[test]
    fn real_child_running_exit_and_settlement() {
        use crate::process::WinProcessLauncher;
        use shell_core::ports::{LaunchSpec, ProcessLauncher};
        let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let started = chrono::Utc::now().timestamp_millis();
        let receipt = WinProcessLauncher
            .launch(LaunchSpec::Local {
                executable: exe.clone(),
                arguments: vec![
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-Command".into(),
                    "Start-Sleep -Milliseconds 3200".into(),
                ],
                working_directory: None,
            })
            .unwrap();
        let tracker = WinSessionTracker::default();
        let id = SessionId("real-child".into());
        let (sink, rx) = mpsc::sync_channel(32);
        let sub = tracker
            .begin(
                TrackingSpec {
                    session_id: id.clone(),
                    game_id: GameId("local:real-child".into()),
                    launch_started_at: started,
                    expected_executable: Some(exe),
                    install_root: None,
                    platform: Platform::Local,
                },
                receipt,
                sink,
            )
            .unwrap();
        let mut running = false;
        let mut completion = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(12);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(SessionEvent::Update(update)) => {
                    running |= update.lifecycle == SessionLifecycle::Running
                }
                Ok(SessionEvent::Completed(value)) => {
                    completion = Some(value);
                    break;
                }
                Err(_) => {}
            }
        }
        assert!(running, "child was never observed running");
        let result = completion.expect("child exit did not settle");
        assert_eq!(result.session_id, id);
        assert_eq!(result.intervals.len(), 1);
        assert!(result.intervals[0].end > result.intervals[0].start);
        assert_eq!(
            tracker.stop_tracking(&id).unwrap().intervals,
            result.intervals
        );
        drop(sub);
    }
    #[test]
    fn launcher_handoff_across_directories_ignores_unrelated_new_process() {
        use crate::process::WinProcessLauncher;
        use shell_core::ports::{LaunchSpec, ProcessLauncher};
        use std::{fs, process::Command};
        let root = std::env::temp_dir().join(format!(
            "shell-session-handoff-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let launcher_dir = root.join("launcher");
        let game_dir = root.join("other");
        fs::create_dir_all(&launcher_dir).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        let source = root.join("helper.rs");
        let launcher = launcher_dir.join("launcher.exe");
        let game = game_dir.join("game.exe");
        fs::write(
            &source,
            r#"fn main() {
            let mut args = std::env::args().skip(1);
            let mode = args.next().unwrap();
            if mode == "child" { std::thread::sleep(std::time::Duration::from_millis(4500)); }
            else {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                std::process::Command::new(mode).arg("child").spawn().unwrap();
            }
        }"#,
        )
        .unwrap();
        let rustc = PathBuf::from(env!("CARGO")).with_file_name("rustc.exe");
        assert!(Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&launcher)
            .status()
            .unwrap()
            .success());
        fs::copy(&launcher, &game).unwrap();
        let started = chrono::Utc::now().timestamp_millis();
        let receipt = WinProcessLauncher
            .launch(LaunchSpec::Local {
                executable: launcher.clone(),
                arguments: vec![game.to_string_lossy().into_owned()],
                working_directory: None,
            })
            .unwrap();
        let mut outsider = Command::new(&launcher).arg("child").spawn().unwrap();
        let outsider_id = outsider.id();
        let tracker = WinSessionTracker::default();
        let id = SessionId("handoff".into());
        let (sink, rx) = mpsc::sync_channel(32);
        let sub = tracker
            .begin(
                TrackingSpec {
                    session_id: id.clone(),
                    game_id: GameId("local:handoff".into()),
                    launch_started_at: started,
                    expected_executable: Some(game.clone()),
                    install_root: Some(launcher_dir),
                    platform: Platform::Local,
                },
                receipt,
                sink,
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut transition = false;
        let mut running = false;
        let mut completed = false;
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(SessionEvent::Update(update)) => {
                    transition |= update.lifecycle == SessionLifecycle::LauncherTransition;
                    running |= update.lifecycle == SessionLifecycle::Running;
                    let job = tracker.job.lock().unwrap();
                    let state = job.as_ref().unwrap().state.lock().unwrap();
                    assert!(!state.owned.iter().any(|t| t.pid == outsider_id));
                }
                Ok(SessionEvent::Completed(value)) => {
                    assert_eq!(value.intervals.len(), 1);
                    completed = true;
                    break;
                }
                Err(_) => {}
            }
        }
        outsider.wait().unwrap();
        assert!(transition, "launcher transition not observed");
        assert!(running, "cross-directory child not observed");
        assert!(completed, "session did not complete");
        tracker.stop_tracking(&id).unwrap();
        drop(sub);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn fast_launcher_exit_before_first_snapshot_keeps_verified_child() {
        use crate::process::WinProcessLauncher;
        use shell_core::ports::{LaunchSpec, ProcessLauncher};
        use std::{fs, process::Command};
        let root = std::env::temp_dir().join(format!(
            "shell-fast-handoff-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir_all(root.join("a")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        let source = root.join("helper.rs");
        let launcher = root.join("a").join("launcher.exe");
        let game = root.join("b").join("game.exe");
        fs::write(
            &source,
            r#"fn main() {
            let arg = std::env::args().nth(1).unwrap();
            if arg == "child" { std::thread::sleep(std::time::Duration::from_secs(4)); }
            else { std::process::Command::new(arg).arg("child").spawn().unwrap(); }
        }"#,
        )
        .unwrap();
        let rustc = PathBuf::from(env!("CARGO")).with_file_name("rustc.exe");
        assert!(Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&launcher)
            .status()
            .unwrap()
            .success());
        fs::copy(&launcher, &game).unwrap();
        let started = chrono::Utc::now().timestamp_millis();
        let receipt = WinProcessLauncher
            .launch(LaunchSpec::Local {
                executable: launcher.clone(),
                arguments: vec![game.to_string_lossy().into_owned()],
                working_directory: None,
            })
            .unwrap();
        let launcher_token = receipt.process.clone().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let rows = WinProcessInspector.snapshot().unwrap();
            if !rows
                .iter()
                .any(|p| p.token.as_ref() == Some(&launcher_token))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fast launcher did not exit"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let tracker = WinSessionTracker::default();
        let id = SessionId("fast-handoff".into());
        let (sink, rx) = mpsc::sync_channel(32);
        let sub = tracker
            .begin(
                TrackingSpec {
                    session_id: id.clone(),
                    game_id: GameId("local:fast".into()),
                    launch_started_at: started,
                    expected_executable: Some(game.clone()),
                    install_root: Some(root.join("a")),
                    platform: Platform::Local,
                },
                receipt,
                sink,
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut running = false;
        let mut completed = false;
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(SessionEvent::Update(update))
                    if update.lifecycle == SessionLifecycle::Running =>
                {
                    running = true;
                    // This child matches the explicitly supplied game executable.
                }
                Ok(SessionEvent::Completed(value)) => {
                    assert_eq!(value.intervals.len(), 1);
                    completed = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(running, "child not recognized after fast launcher exited");
        assert!(completed, "fast handoff did not settle");
        tracker.stop_tracking(&id).unwrap();
        drop(sub);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn epic_and_xbox_path_evidence_does_not_grant_control() {
        for platform in [Platform::Epic, Platform::Xbox] {
            let mut s = state(platform);
            let t = s.spec.launch_started_at;
            let row = row(902, t + 100, r"C:\Games\Game\game.exe");
            s.update_ownership(std::slice::from_ref(&row));
            assert!(s.non_steam_running(&[row]));
            assert!(s.owned.is_empty());
            assert!(s.killable.is_empty());
        }
    }
    #[test]
    fn running_to_launcher_transition_uses_bounded_handoff_without_counting_gap() {
        let mut s = state(Platform::Epic);
        let t = s.spec.launch_started_at;
        assert!(!s.observe_with_transition(t, true));
        assert!(!s.observe_with_transition(t + 1000, true));
        s.launchers.insert(token(42, t));
        assert!(!s.observe_with_transition(t + 2000, false));
        assert_eq!(s.lifecycle, SessionLifecycle::LauncherTransition);
        assert!(!s.observe_with_transition(t + 10_000, false));
        assert!(!s.observe_with_transition(t + 11_000, true));
        assert_eq!(s.lifecycle, SessionLifecycle::Running);
        assert_eq!(
            s.intervals,
            vec![RunningInterval {
                start: t,
                end: t + 1000
            }]
        );
        assert_eq!(s.running_since, Some(t + 11_000));
    }
    #[test]
    fn forged_receipt_and_unverified_child_never_authorize_control() {
        let spec = spec(Platform::Local);
        let t = spec.launch_started_at;
        let forged = token(230, t + 100);
        let mut s = State::new(
            spec,
            LaunchReceipt {
                accepted_at: t,
                process: Some(forged.clone()),
            },
        );
        s.update_ownership(&[row(230, t + 100, r"C:\Games\Game\game.exe")]);
        assert!(s.verified_receipt.is_none());
        assert!(s.owned.is_empty());
        assert!(s.killable.is_empty());
        let helper = token(231, t + 200);
        s.owned.insert(helper.clone());
        assert!(!s.window_candidates().contains(&helper));
    }
    #[test]
    fn later_independent_same_exe_does_not_extend_running() {
        let mut s = state(Platform::Epic);
        let t = s.spec.launch_started_at;
        let first = row(230, t + 100, r"C:\Games\Game\game.exe");
        s.update_ownership(std::slice::from_ref(&first));
        assert!(s.non_steam_running(std::slice::from_ref(&first)));
        assert!(!s.observe(t + 1000, true));
        let independent = row(231, t + 2000, r"C:\Games\Game\game.exe");
        s.update_ownership(std::slice::from_ref(&independent));
        assert!(!s.non_steam_running(std::slice::from_ref(&independent)));
        assert!(!s.observe(t + 2000, false));
        assert!(!s.observe(t + 3000, false));
        assert!(s.observe(t + 4000, false));
        assert!(s.killable.is_empty());
    }
    #[test]
    fn bootstrap_and_unknown_child_cannot_supply_game_window_or_running() {
        let mut s = state(Platform::Local);
        let t = s.spec.launch_started_at;
        let receipt = token(230, t + 100);
        s.verified_receipt = Some(receipt.clone());
        let bootstrap = row(230, t + 100, r"C:\Games\Game\bootstrap.exe");
        s.update_ownership(std::slice::from_ref(&bootstrap));
        assert!(s.owned.contains(&receipt));
        assert!(!s.window_candidates().contains(&receipt));
        assert!(!s.non_steam_running(std::slice::from_ref(&bootstrap)));
        let helper = token(231, t + 200);
        s.owned.insert(helper.clone());
        assert!(!s.window_candidates().contains(&helper));
        assert!(!s.non_steam_running(&[]));
    }
    struct UriFixture {
        root: PathBuf,
        state: State,
        start: i64,
    }
    impl UriFixture {
        fn new(platform: Platform) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "shell-uri-evidence-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(root.join("bin")).unwrap();
            for name in [
                "game.exe",
                "other.exe",
                "crash-reporter.exe",
                "setup.exe",
                "launcher.exe",
            ] {
                std::fs::write(root.join("bin").join(name), []).unwrap();
            }
            let mut spec = spec(platform);
            spec.install_root = Some(root.clone());
            spec.expected_executable = Some(root.join("missing-launcher.exe"));
            let start = spec.launch_started_at;
            let mut state = State::new(
                spec,
                LaunchReceipt {
                    accepted_at: start,
                    process: None,
                },
            );
            state.baseline = Some(HashMap::new());
            state.uri_eligible = true;
            state.ordinary_root = trusted_install_root(&root);
            Self { root, state, start }
        }
        fn row(&self, pid: u32, millis: i64, name: &str) -> ProcessInfo {
            ProcessInfo {
                pid,
                token: Some(token(pid, millis)),
                parent_pid: None,
                executable: Some(self.root.join("bin").join(name)),
            }
        }
    }
    impl Drop for UriFixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }
    fn simulated_windows(tokens: &HashSet<ProcessToken>) -> WindowChoice {
        match tokens.len() {
            0 => WindowChoice::Missing,
            1 => WindowChoice::One(GameWindowToken {
                handle: 123,
                process: tokens.iter().next().unwrap().clone(),
            }),
            _ => WindowChoice::Ambiguous,
        }
    }
    #[test]
    fn uri_ordinary_control_uses_root_and_unique_window_not_force_rights() {
        for platform in [Platform::Steam, Platform::Epic] {
            let mut fixture = UriFixture::new(platform);
            let row = fixture.row(200, fixture.start - 1_500, "game.exe");
            assert!(fixture.state.ordinary_process(&row));
            let chosen = fixture
                .state
                .choose_ordinary(std::slice::from_ref(&row), simulated_windows)
                .unwrap();
            assert_eq!(chosen.process, row.token.unwrap());
            fixture.state.window = Some(chosen);
            let update = fixture.state.update(None);
            assert!(update.can_focus && update.can_close);
            assert!(!update.can_force_close && fixture.state.killable.is_empty());
            let state = std::mem::replace(&mut fixture.state, state(platform));
            let tracker = WinSessionTracker::default();
            let (stop, _receive) = mpsc::channel();
            *tracker.job.lock().unwrap() = Some(Job {
                state: Arc::new(Mutex::new(state)),
                stop,
                join: None,
            });
            assert_eq!(
                tracker
                    .close(&SessionId("session".into()), true)
                    .unwrap_err()
                    .code,
                ErrorCode::OwnershipUnknown
            );
        }
    }
    #[test]
    fn uri_rejects_baseline_stale_unavailable_auxiliary_and_external() {
        let mut f = UriFixture::new(Platform::Epic);
        let current = f.row(201, f.start + 1, "game.exe");
        f.state
            .baseline
            .as_mut()
            .unwrap()
            .insert(201, current.token.clone());
        assert!(!f.state.ordinary_process(&current));
        f.state.baseline.as_mut().unwrap().insert(201, None);
        assert!(!f.state.ordinary_process(&current));
        f.state.baseline.as_mut().unwrap().remove(&201);
        assert!(f
            .state
            .ordinary_process(&f.row(202, f.start - 2_000, "game.exe")));
        assert!(!f
            .state
            .ordinary_process(&f.row(202, f.start - 2_001, "game.exe")));
        for name in ["crash-reporter.exe", "setup.exe", "launcher.exe"] {
            assert!(!f.state.ordinary_process(&f.row(203, f.start, name)));
        }
        let mut external = f.row(204, f.start, "game.exe");
        external.executable = Some(f.root.with_extension("other").join("bin").join("game.exe"));
        assert!(!f.state.ordinary_process(&external));
        let mut unknown = current.clone();
        unknown.token = None;
        assert!(!f.state.ordinary_process(&unknown));
        f.state.ordinary_root = None;
        assert!(!f.state.ordinary_process(&current));
        assert!(trusted_install_root(Path::new(r"C:\")).is_none());
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(trusted_install_root(&windows).is_none());
        assert!(trusted_install_root(&windows.join("System32")).is_none());
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            assert!(trusted_install_root(Path::new(&program_files)).is_none());
        }
    }
    #[test]
    fn uri_window_ambiguity_and_expected_hint_are_handled_conservatively() {
        let mut f = UriFixture::new(Platform::Epic);
        let a = f.row(301, f.start, "game.exe");
        let b = f.row(302, f.start, "other.exe");
        assert!(f
            .state
            .choose_ordinary(&[a.clone(), b.clone()], simulated_windows)
            .is_none());
        f.state.spec.expected_executable = a.executable.clone();
        let chosen = f
            .state
            .choose_ordinary(&[a.clone(), b.clone()], simulated_windows)
            .unwrap();
        assert_eq!(Some(chosen.process), a.token);
        // Once confirmed, a different process cannot inherit this ordinary identity.
        assert!(f.state.choose_ordinary(&[b], simulated_windows).is_none());
        assert!(f.state.killable.is_empty());
    }
    struct SteamRegistry {
        active: Option<u32>,
        running: Option<u32>,
    }
    impl RegistryReader for SteamRegistry {
        fn read_hkcu_string(&self, _: &str, _: &str) -> PortResult<Option<String>> {
            Ok(None)
        }
        fn read_hkcu_u32(&self, _: &str, name: &str) -> PortResult<Option<u32>> {
            Ok(if name == "RunningAppID" {
                self.active
            } else {
                self.running
            })
        }
        fn steam_install_root(&self) -> PortResult<Option<PathBuf>> {
            Ok(None)
        }
    }
    #[test]
    fn steam_app_running_alone_never_satisfies_ordinary_control_gate() {
        let spec = spec(Platform::Steam);
        let mut fixture = UriFixture::new(Platform::Steam);
        assert!(fixture.state.ordinary_gate(true));
        assert!(!fixture.state.ordinary_gate(false));
        fixture.state.uri_eligible = false;
        assert!(!fixture.state.ordinary_gate(true));
        assert_eq!(
            steam_presence_from(
                &spec,
                &SteamRegistry {
                    active: Some(123),
                    running: Some(0)
                }
            )
            .unwrap(),
            (true, true)
        );
        assert_eq!(
            steam_presence_from(
                &spec,
                &SteamRegistry {
                    active: Some(999),
                    running: Some(1)
                }
            )
            .unwrap(),
            (true, false)
        );
        assert_eq!(
            steam_presence_from(
                &spec,
                &SteamRegistry {
                    active: None,
                    running: Some(0)
                }
            )
            .unwrap(),
            (false, false)
        );
    }
    #[test]
    fn service_and_anticheat_exclusions_are_conservative() {
        assert!(excluded(Path::new(r"C:\game\BEService_x64.exe")));
        assert!(excluded(Path::new(r"C:\game\anti-cheat-service.exe")));
        assert!(excluded(Path::new(r"C:\game\EasyAntiCheat_EOS.exe")));
        let services = service_pids().unwrap();
        assert!(!services.contains(&std::process::id()));
        assert!(!services.is_empty());
    }
    #[test]
    fn multiple_real_top_level_windows_are_not_guessed() {
        use windows::{
            core::w,
            Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_VISIBLE,
            },
        };
        let process = WinProcessInspector
            .snapshot()
            .unwrap()
            .into_iter()
            .find(|p| p.pid == std::process::id())
            .and_then(|p| p.token)
            .unwrap();
        let owned = HashSet::from([process]);
        let create = |extra: WINDOW_EX_STYLE| {
            unsafe {
                CreateWindowExW(
                    extra | WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    w!("test"),
                    WINDOW_STYLE(WS_VISIBLE.0),
                    -32000,
                    -32000,
                    300,
                    200,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap()
        };
        let main = create(WINDOW_EX_STYLE(0));
        let tool = create(WS_EX_TOOLWINDOW);
        assert_eq!(window_for(&owned).unwrap().handle, main.0 as usize);
        let other = create(WINDOW_EX_STYLE(0));
        assert!(window_for(&owned).is_none());
        unsafe {
            DestroyWindow(other).unwrap();
            DestroyWindow(tool).unwrap();
            DestroyWindow(main).unwrap();
        }
    }
}
