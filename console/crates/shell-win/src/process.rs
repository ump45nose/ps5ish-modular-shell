//! Controlled platform launch requests. A receipt does not establish a running session.
use shell_core::{
    error::{ErrorCode, PortError},
    ids::ProcessToken,
    ports::{
        ExternalLinkTarget, InstallPlan, LaunchReceipt, LaunchSpec, OsSettingsTarget,
        PlatformOverlay, PortResult, ProcessLauncher,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsStr,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    process::Command,
    sync::{Mutex, OnceLock},
    thread,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, FILETIME, HANDLE},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_LOCAL_SERVER,
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
            },
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
        UI::{
            Shell::{
                ApplicationActivationManager, IApplicationActivationManager, ShellExecuteW, AO_NONE,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

// Bounded hand-off of the pre-launch snapshot to the session consuming its receipt.
// Ambiguous or evicted receipts never authorize inferred process ownership.
type Baseline = HashMap<u32, Option<ProcessToken>>;
pub(crate) struct LaunchEvidence {
    pub baseline: Baseline,
    pub process: Option<OwnedHandle>,
}
fn baselines() -> &'static Mutex<VecDeque<(LaunchReceipt, LaunchEvidence)>> {
    static BASELINES: OnceLock<Mutex<VecDeque<(LaunchReceipt, LaunchEvidence)>>> = OnceLock::new();
    BASELINES.get_or_init(|| Mutex::new(VecDeque::new()))
}
pub(crate) fn take_baseline(receipt: &LaunchReceipt) -> Option<LaunchEvidence> {
    let mut queue = baselines().lock().ok()?;
    let positions: Vec<_> = queue
        .iter()
        .enumerate()
        .filter_map(|(i, (candidate, _))| (candidate == receipt).then_some(i))
        .collect();
    if positions.len() != 1 {
        return None;
    }
    queue.remove(positions[0]).map(|(_, baseline)| baseline)
}

#[derive(Default)]
pub struct WinProcessLauncher;

fn invalid(message: &'static str) -> PortError {
    PortError::new(ErrorCode::InvalidArgument, message, false)
}
fn unsupported(message: &'static str) -> PortError {
    PortError::new(ErrorCode::Unsupported, message, false)
}

fn steam_id(value: &str) -> PortResult<&str> {
    if value.is_empty()
        || !value.bytes().all(|b| b.is_ascii_digit())
        || !value.parse::<u32>().is_ok_and(|id| id != 0)
    {
        return Err(invalid("Invalid Steam app ID"));
    }
    Ok(value)
}
fn valid_epic_part(value: &str, allow_empty: bool) -> bool {
    (allow_empty || !value.is_empty())
        && value.len() <= 1024
        && !value.chars().any(|ch| ch.is_control() || ch == ':')
}
fn encode_component(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut result = String::new();
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            result.push(char::from(b));
        } else {
            result.push('%');
            result.push(char::from(HEX[(b >> 4) as usize]));
            result.push(char::from(HEX[(b & 15) as usize]));
        }
    }
    result
}
fn epic_launch_uri(namespace: &str, catalog: &str, app: &str) -> PortResult<String> {
    if !valid_epic_part(namespace, true)
        || !valid_epic_part(catalog, true)
        || !valid_epic_part(app, false)
        || namespace.is_empty() != catalog.is_empty()
    {
        return Err(invalid("Invalid Epic application identity"));
    }
    let identity = if namespace.is_empty() {
        app.to_owned()
    } else {
        format!("{namespace}:{catalog}:{app}")
    };
    Ok(format!(
        "com.epicgames.launcher://apps/{}?action=launch&silent=true",
        encode_component(&identity)
    ))
}
fn validate_aumid(aumid: &str) -> PortResult<()> {
    let Some((family, app)) = aumid.split_once('!') else {
        return Err(invalid("Invalid application user model ID"));
    };
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    if aumid.len() > 256 || !valid(family) || !valid(app) {
        return Err(invalid("Invalid application user model ID"));
    }
    Ok(())
}
fn product_id(value: &str) -> PortResult<&str> {
    if value.len() != 12 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid("Invalid Microsoft Store product ID"));
    }
    Ok(value)
}
fn wide(value: &OsStr) -> PortResult<Vec<u16>> {
    let mut result: Vec<u16> = value.encode_wide().collect();
    if result.contains(&0) {
        return Err(invalid("Launch target contains NUL"));
    }
    result.push(0);
    Ok(result)
}
fn on_shell_thread<T: Send + 'static>(
    task: impl FnOnce() -> PortResult<T> + Send + 'static,
) -> PortResult<T> {
    thread::Builder::new()
        .name("shell-open".to_owned())
        .spawn(move || {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                .ok()
                .map_err(|error| {
                    PortError::new(
                        ErrorCode::Io,
                        format!(
                            "Unable to initialize shell COM apartment (HRESULT 0x{:08X})",
                            error.code().0 as u32
                        ),
                        false,
                    )
                })?;
            struct ComGuard;
            impl Drop for ComGuard {
                fn drop(&mut self) {
                    unsafe { CoUninitialize() };
                }
            }
            let _guard = ComGuard;
            task()
        })
        .map_err(|_| {
            PortError::new(
                ErrorCode::Io,
                "Unable to create shell activation thread",
                true,
            )
        })?
        .join()
        .map_err(|_| PortError::new(ErrorCode::Io, "Shell activation thread failed", false))?
}
fn shell_open(target: &str) -> PortResult<()> {
    shell_open_os(OsStr::new(target))
}
pub(crate) fn shell_open_os(target: &OsStr) -> PortResult<()> {
    let target = wide(target)?;
    on_shell_thread(move || shell_execute(&target))
}
fn shell_execute(target: &[u16]) -> PortResult<()> {
    let value = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    }
    .0 as isize;
    if value > 32 {
        return Ok(());
    }
    let code = match value {
        2 | 3 | 31 => ErrorCode::NotFound,
        5 => ErrorCode::AccessDenied,
        26 => ErrorCode::FileBusy,
        _ => ErrorCode::Io,
    };
    Err(PortError::new(
        code,
        format!("Windows could not open the requested target ({value})"),
        false,
    ))
}
fn activation_identity_matches(expected: &str, family: &str, app_id: &str) -> bool {
    expected
        .split_once('!')
        .is_some_and(|(expected_family, _)| expected_family.eq_ignore_ascii_case(family))
        && expected.eq_ignore_ascii_case(app_id)
}
fn activation_token_allowed(
    token: &ProcessToken,
    baseline: &Baseline,
    activation_start: i64,
) -> bool {
    let previous = baseline.get(&token.pid);
    previous.is_some_and(|old| old.as_ref() == Some(token))
        || (previous.is_none()
            && token.created_at
                >= activation_start
                    .saturating_add(11_644_473_600_000)
                    .saturating_mul(10_000))
}
fn activate_aumid(aumid: String) -> PortResult<Option<(ProcessToken, OwnedHandle)>> {
    thread::spawn(move || {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| {
                PortError::new(
                    ErrorCode::Io,
                    "Unable to initialize application activation",
                    false,
                )
            })?;
        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _guard = ComGuard;
        let manager: IApplicationActivationManager =
            unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
                .map_err(|_| {
                PortError::new(
                    ErrorCode::Io,
                    "Unable to create application activation manager",
                    false,
                )
            })?;
        let name = wide(OsStr::new(&aumid))?;
        let pid =
            unsafe { manager.ActivateApplication(PCWSTR(name.as_ptr()), PCWSTR::null(), AO_NONE) }
                .map_err(|error| {
                    let value = error.code().0 as u32;
                    let code = match value {
                        0x80070005 => ErrorCode::AccessDenied,
                        0x80070002 | 0x80073CF1 => ErrorCode::NotFound,
                        _ => ErrorCode::Io,
                    };
                    PortError::new(
                        code,
                        format!("Application activation failed (HRESULT 0x{value:08X})"),
                        false,
                    )
                })?;
        // The returned PID may already have exited or been reused. Confirm the
        // live process package family and creation time on the same retained handle.
        use windows::Win32::{
            Foundation::ERROR_SUCCESS,
            Storage::Packaging::Appx::{GetApplicationUserModelId, GetPackageFamilyName},
            System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        let Ok(raw) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return Ok(None);
        };
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let mut size = 256u32;
        let mut family = vec![0u16; size as usize];
        if unsafe {
            GetPackageFamilyName(
                raw,
                &mut size,
                Some(windows::core::PWSTR(family.as_mut_ptr())),
            )
        } != ERROR_SUCCESS
        {
            return Ok(None);
        }
        let len = family.iter().position(|&c| c == 0).unwrap_or(family.len());
        let actual_family = String::from_utf16_lossy(&family[..len]);
        let mut app_size = 512u32;
        let mut app_id = vec![0u16; app_size as usize];
        if unsafe {
            GetApplicationUserModelId(
                raw,
                &mut app_size,
                Some(windows::core::PWSTR(app_id.as_mut_ptr())),
            )
        } != ERROR_SUCCESS
        {
            return Ok(None);
        }
        let len = app_id.iter().position(|&c| c == 0).unwrap_or(app_id.len());
        if !activation_identity_matches(
            &aumid,
            &actual_family,
            &String::from_utf16_lossy(&app_id[..len]),
        ) {
            return Ok(None);
        }
        let Some(token) = inspector::handle_identity(raw, pid) else {
            return Ok(None);
        };
        Ok(Some((token, handle)))
    })
    .join()
    .map_err(|_| PortError::new(ErrorCode::Io, "Application activation thread failed", false))?
}
// Native ProcessToken.created_at is the unmodified FILETIME creation timestamp,
// in 100 ns ticks since 1601 UTC. The inspector must use this identical unit.
// If the timestamp cannot be read, do not manufacture an identity.
fn process_token(child: &std::process::Child) -> Option<ProcessToken> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetProcessTimes(
            HANDLE(child.as_raw_handle()),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Some(ProcessToken {
        pid: child.id(),
        created_at: i64::try_from(ticks).ok()?,
    })
}
fn validate_local(
    executable: &Path,
    arguments: &[String],
    working_directory: Option<&Path>,
) -> PortResult<()> {
    if !executable.is_absolute()
        || !executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || executable.as_os_str().encode_wide().any(|c| c == 0)
    {
        return Err(invalid("Local executable must be an absolute EXE path"));
    }
    if working_directory
        .is_some_and(|path| !path.is_absolute() || path.as_os_str().encode_wide().any(|c| c == 0))
        || arguments.iter().any(|arg| arg.contains('\0'))
    {
        return Err(invalid(
            "Invalid local process arguments or working directory",
        ));
    }
    Ok(())
}
fn local_error(error: std::io::Error) -> PortError {
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => ErrorCode::NotFound,
        std::io::ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
        _ => ErrorCode::Io,
    };
    PortError::new(code, "Unable to start local executable", false)
}
impl ProcessLauncher for WinProcessLauncher {
    fn launch(&self, spec: LaunchSpec) -> PortResult<LaunchReceipt> {
        use shell_core::ports::ProcessInspector;
        let baseline: Baseline = WinProcessInspector
            .snapshot()?
            .into_iter()
            .map(|p| (p.pid, p.token))
            .collect();
        let mut launch_handle = None;
        let process = match spec {
            LaunchSpec::Steam { app_id } => {
                shell_open(&format!("steam://rungameid/{}", steam_id(&app_id)?))?;
                None
            }
            LaunchSpec::Epic {
                namespace,
                catalog_item_id,
                app_name,
            } => {
                shell_open(&epic_launch_uri(&namespace, &catalog_item_id, &app_name)?)?;
                None
            }
            LaunchSpec::Xbox { aumid } => {
                validate_aumid(&aumid)?;
                let activation_start = chrono::Utc::now().timestamp_millis();
                if let Some((token, handle)) = activate_aumid(aumid)? {
                    if activation_token_allowed(&token, &baseline, activation_start) {
                        launch_handle = Some(handle);
                        Some(token)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            LaunchSpec::Local {
                executable,
                arguments,
                working_directory,
            } => {
                validate_local(&executable, &arguments, working_directory.as_deref())?;
                let mut command = Command::new(&executable);
                command.args(&arguments);
                if let Some(directory) = working_directory {
                    command.current_dir(directory);
                }
                let child = command.spawn().map_err(local_error)?;
                let token = process_token(&child);
                if token.is_some() {
                    let mut duplicate = HANDLE::default();
                    let current = unsafe { GetCurrentProcess() };
                    if unsafe {
                        DuplicateHandle(
                            current,
                            HANDLE(child.as_raw_handle()),
                            current,
                            &mut duplicate,
                            0,
                            false,
                            DUPLICATE_SAME_ACCESS,
                        )
                    }
                    .is_ok()
                    {
                        launch_handle = Some(unsafe { OwnedHandle::from_raw_handle(duplicate.0) });
                    }
                }
                token
            }
        };
        let receipt = LaunchReceipt {
            accepted_at: chrono::Utc::now().timestamp_millis(),
            process,
        };
        let mut queue = baselines()
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Launch baseline lock poisoned", false))?;
        if queue.len() >= 16 {
            queue.pop_front();
        }
        queue.push_back((
            receipt.clone(),
            LaunchEvidence {
                baseline,
                process: launch_handle,
            },
        ));
        Ok(receipt)
    }
    fn open_platform_overlay(&self, kind: PlatformOverlay) -> PortResult<()> {
        shell_open(overlay_uri(kind)?)
    }
    fn open_os_settings(&self, target: OsSettingsTarget) -> PortResult<()> {
        shell_open(settings_uri(target))
    }
    fn open_external_url(&self, target: ExternalLinkTarget) -> PortResult<()> {
        shell_open(external_url(target))
    }
    fn open_installation(&self, plan: InstallPlan) -> PortResult<()> {
        match plan {
            InstallPlan::Steam { app_id } => {
                shell_open(&format!("steam://install/{}", steam_id(&app_id)?))
            }
            InstallPlan::Xbox { product_id: id } => shell_open(&format!(
                "ms-windows-store://pdp/?ProductId={}",
                product_id(&id)?
            )),
            InstallPlan::Epic { .. } => Err(unsupported(
                "A verified Epic installation entry is unavailable",
            )),
        }
    }
    fn open_steam_store(&self, app_id: &str) -> PortResult<()> {
        shell_open(&format!("steam://store/{}", steam_id(app_id)?))
    }
}

fn overlay_uri(kind: PlatformOverlay) -> PortResult<&'static str> {
    match kind {
        PlatformOverlay::GameBar => Ok("ms-gamebar:"),
        PlatformOverlay::Steam => Err(unsupported(
            "Open the Steam overlay in-game with Shift+Tab or the Guide button",
        )),
        PlatformOverlay::Epic | PlatformOverlay::Xbox => Err(unsupported(
            "A verified platform overlay activation API is unavailable",
        )),
    }
}

fn external_url(target: ExternalLinkTarget) -> &'static str {
    match target {
        ExternalLinkTarget::SteamgriddbApi => "https://www.steamgriddb.com/profile/preferences/api",
        ExternalLinkTarget::YtdlpReleases => "https://github.com/yt-dlp/yt-dlp/releases",
        ExternalLinkTarget::PsnSsoCookie => "https://ca.account.sony.com/api/v1/ssocookie",
    }
}
fn settings_uri(target: OsSettingsTarget) -> &'static str {
    match target {
        OsSettingsTarget::Display => "ms-settings:display",
        OsSettingsTarget::Graphics => "ms-settings:display-advancedgraphics",
        OsSettingsTarget::Sound => "ms-settings:sound",
        OsSettingsTarget::Network => "ms-settings:network-status",
        OsSettingsTarget::Wifi => "ms-settings:network-wifi",
        OsSettingsTarget::Bluetooth => "ms-settings:bluetooth",
        OsSettingsTarget::WindowsUpdate => "ms-settings:windowsupdate",
        OsSettingsTarget::Storage => "ms-settings:storagesense",
        OsSettingsTarget::Apps => "ms-settings:appsfeatures",
        OsSettingsTarget::Power => "ms-settings:powersleep",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_targets_have_fixed_urls_and_json_names() {
        for (target, name, url) in [
            (
                ExternalLinkTarget::SteamgriddbApi,
                "\"steamgriddb_api\"",
                "https://www.steamgriddb.com/profile/preferences/api",
            ),
            (
                ExternalLinkTarget::YtdlpReleases,
                "\"ytdlp_releases\"",
                "https://github.com/yt-dlp/yt-dlp/releases",
            ),
            (
                ExternalLinkTarget::PsnSsoCookie,
                "\"psn_ssocookie\"",
                "https://ca.account.sony.com/api/v1/ssocookie",
            ),
        ] {
            assert_eq!(serde_json::to_string(&target).unwrap(), name);
            assert_eq!(
                serde_json::from_str::<ExternalLinkTarget>(name).unwrap(),
                target
            );
            assert_eq!(external_url(target), url);
        }
        assert!(serde_json::from_str::<ExternalLinkTarget>("\"https://example.com\"").is_err());
    }
    #[test]
    fn settings_and_game_bar_use_whitelisted_uris() {
        for (target, uri) in [
            (OsSettingsTarget::Display, "ms-settings:display"),
            (
                OsSettingsTarget::Graphics,
                "ms-settings:display-advancedgraphics",
            ),
            (OsSettingsTarget::Sound, "ms-settings:sound"),
            (OsSettingsTarget::Network, "ms-settings:network-status"),
            (OsSettingsTarget::Wifi, "ms-settings:network-wifi"),
            (OsSettingsTarget::Bluetooth, "ms-settings:bluetooth"),
            (OsSettingsTarget::WindowsUpdate, "ms-settings:windowsupdate"),
            (OsSettingsTarget::Storage, "ms-settings:storagesense"),
            (OsSettingsTarget::Apps, "ms-settings:appsfeatures"),
            (OsSettingsTarget::Power, "ms-settings:powersleep"),
        ] {
            assert_eq!(settings_uri(target), uri);
        }
        assert_eq!(
            overlay_uri(PlatformOverlay::GameBar).unwrap(),
            "ms-gamebar:"
        );
    }

    #[test]
    fn steam_overlay_reports_in_game_controls() {
        let error = WinProcessLauncher
            .open_platform_overlay(PlatformOverlay::Steam)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(error.message.contains("Shift+Tab"));
        assert!(error.message.contains("Guide"));
    }
    #[test]
    fn protocol_identifiers_are_confined_to_the_requested_entry() {
        assert_eq!(steam_id("000620").unwrap(), "000620");
        for id in ["", "0", "1/../../run", "4294967296", "1?x=2"] {
            assert!(steam_id(id).is_err());
        }
        assert_eq!(
            epic_launch_uri("calluna", "abc123", "Calluna").unwrap(),
            "com.epicgames.launcher://apps/calluna%3Aabc123%3ACalluna?action=launch&silent=true"
        );
        assert_eq!(
            epic_launch_uri("", "", "a/b?x=1&evil=2").unwrap(),
            "com.epicgames.launcher://apps/a%2Fb%3Fx%3D1%26evil%3D2?action=launch&silent=true"
        );
        assert!(epic_launch_uri("namespace", "", "app").is_err());
        assert!(epic_launch_uri("", "", "\0").is_err());
        // The legacy launcher parses the decoded target using ':' separators;
        // allowing ':' inside fields would make different identities collide.
        for (namespace, catalog, app) in [
            ("a:b", "c", "d"),
            ("a", "b:c", "d"),
            ("a", "b", "c:d"),
            ("", "", "a:b:c"),
        ] {
            assert!(epic_launch_uri(namespace, catalog, app).is_err());
        }
        assert!(validate_aumid("Microsoft.Game_8wekyb3d8bbwe!Game").is_ok());
        for id in ["app", "family!app!other", "family!../app", "family!app?x=1"] {
            assert!(validate_aumid(id).is_err());
        }
        assert!(product_id("9WZDNCRFHVJL").is_ok());
        assert!(product_id("9WZDNCRFHVJL&other=1").is_err());
    }
    #[test]
    fn shell_activation_uses_sta_even_when_caller_is_mta() {
        use windows::Win32::System::Com::{
            CoGetApartmentType, APTTYPE, APTTYPEQUALIFIER, APTTYPE_MAINSTA, APTTYPE_MTA,
            APTTYPE_STA,
        };
        thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .unwrap();
            let get_apartment = || {
                let mut apartment = APTTYPE::default();
                let mut qualifier = APTTYPEQUALIFIER::default();
                unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }.unwrap();
                apartment
            };
            assert_eq!(get_apartment(), APTTYPE_MTA);
            let shell_apartment = on_shell_thread(move || Ok(get_apartment())).unwrap();
            assert!(shell_apartment == APTTYPE_STA || shell_apartment == APTTYPE_MAINSTA);
            let failure = on_shell_thread(|| Err::<(), _>(invalid("test failure"))).unwrap_err();
            assert_eq!(failure.code, ErrorCode::InvalidArgument);
            assert_eq!(get_apartment(), APTTYPE_MTA);
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }
    #[test]
    fn xbox_activation_requires_exact_aumid_and_safe_identity_time() {
        let expected = "Family_123!Game";
        assert!(activation_identity_matches(
            expected,
            "family_123",
            "Family_123!Game"
        ));
        assert!(!activation_identity_matches(
            expected,
            "Family_123",
            "Family_123!Other"
        ));
        assert!(!activation_identity_matches(
            expected,
            "Other_123",
            expected
        ));
        let start = 1_700_000_000_000i64;
        let token = ProcessToken {
            pid: 42,
            created_at: (start + 11_644_473_600_000) * 10_000,
        };
        assert!(activation_token_allowed(&token, &Baseline::new(), start));
        assert!(!activation_token_allowed(
            &token,
            &Baseline::new(),
            start + 1
        ));
        let unknown = Baseline::from([(42, None)]);
        assert!(!activation_token_allowed(&token, &unknown, start));
        let mut reused = token.clone();
        reused.created_at -= 10_000;
        assert!(!activation_token_allowed(
            &token,
            &Baseline::from([(42, Some(reused))]),
            start
        ));
        assert!(activation_token_allowed(
            &token,
            &Baseline::from([(42, Some(token.clone()))]),
            start
        ));
    }
    #[test]
    fn local_launch_rejects_shell_and_relative_paths() {
        assert!(validate_local(Path::new("foo.exe"), &[], None).is_err());
        assert!(validate_local(Path::new(r"C:\Games\test.cmd"), &[], None).is_err());
        assert!(validate_local(
            Path::new(r"C:\Games\test.exe"),
            &["bad\0argument".into()],
            None
        )
        .is_err());
        assert!(validate_local(
            Path::new(r"C:\Games\test.exe"),
            &[],
            Some(Path::new("relative"))
        )
        .is_err());
    }

    #[test]
    fn local_launch_passes_arguments_without_shell_interpretation() {
        use std::{
            fs,
            time::{Duration, Instant},
        };
        let directory = std::env::temp_dir().join(format!(
            "shell-launch-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&directory).unwrap();
        let source = directory.join("child.rs");
        let executable = directory.join("child.exe");
        let output = directory.join("arguments.txt");
        fs::write(
            &source,
            r#"fn main() {
            let mut args = std::env::args().skip(1);
            let path = args.next().unwrap();
            let remaining: Vec<_> = args.collect();
            let temp = format!("{}.tmp", path);
            std::fs::write(&temp, format!("{:?}", remaining)).unwrap();
            std::fs::rename(temp, path).unwrap();
        }"#,
        )
        .unwrap();
        let rustc = std::path::PathBuf::from(env!("CARGO")).with_file_name("rustc.exe");
        assert!(Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .unwrap()
            .success());
        let expected = vec![
            "space here",
            "quote\"here",
            "trailing\\",
            "",
            "&|%PATH%",
            "中文",
        ];
        let mut arguments = vec![output.to_str().unwrap().to_owned()];
        arguments.extend(expected.iter().map(|s| (*s).to_owned()));
        let receipt = WinProcessLauncher
            .launch(LaunchSpec::Local {
                executable: executable.clone(),
                arguments,
                working_directory: Some(directory.clone()),
            })
            .unwrap();
        assert!(receipt.process.is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        let actual = loop {
            if let Ok(data) = fs::read_to_string(&output) {
                if !data.is_empty() {
                    break data;
                }
            }
            assert!(
                Instant::now() < deadline,
                "child did not write its arguments"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(actual, format!("{:?}", expected));
        fs::remove_file(&source).unwrap();
        fs::remove_file(&output).unwrap();
        loop {
            if fs::remove_file(&executable).is_ok() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "child executable remained in use"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let debug_symbols = directory.join("child.pdb");
        if debug_symbols.exists() {
            fs::remove_file(debug_symbols).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }
}

pub(crate) mod inspector {
    use shell_core::{
        error::{ErrorCode, PortError},
        ids::{GameWindowToken, ProcessToken},
        ports::{ForegroundWindow, PortResult, ProcessInfo, ProcessInspector},
    };
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::{CloseHandle, FILETIME, HANDLE, HWND},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                    TH32CS_SNAPPROCESS,
                },
                SystemInformation::GetSystemTimePreciseAsFileTime,
                Threading::{
                    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
            UI::WindowsAndMessaging::{
                GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
            },
        },
    };
    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    fn error(message: &'static str, error: windows::core::Error) -> PortError {
        let code = if error.code().0 as u32 == 0x80070005 {
            ErrorCode::AccessDenied
        } else {
            ErrorCode::Io
        };
        PortError::new(
            code,
            format!("{message} (HRESULT 0x{:08X})", error.code().0 as u32),
            false,
        )
    }
    pub(crate) fn handle_identity(handle: HANDLE, pid: u32) -> Option<ProcessToken> {
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()?;
        let time = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        Some(ProcessToken {
            pid,
            created_at: i64::try_from(time).ok()?,
        })
    }
    pub(super) fn identity(pid: u32) -> Option<ProcessToken> {
        let handle = OwnedHandle(
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?,
        );
        handle_identity(handle.0, pid)
    }
    fn process_info(pid: u32, parent_pid: u32) -> ProcessInfo {
        let mut info = ProcessInfo {
            pid,
            token: None,
            parent_pid: (parent_pid != 0).then_some(parent_pid),
            executable: None,
        };
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return info;
        };
        let handle = OwnedHandle(handle);
        info.token = handle_identity(handle.0, pid);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .is_ok()
        {
            info.executable = Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
        }
        info
    }
    #[derive(Default)]
    pub struct WinProcessInspector;
    impl ProcessInspector for WinProcessInspector {
        fn snapshot(&self) -> PortResult<Vec<ProcessInfo>> {
            // A PID may be reused between the snapshot and opening its process.
            // Do not attach post-snapshot identities to an older parent entry.
            let start = unsafe { GetSystemTimePreciseAsFileTime() };
            let start =
                ((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime)) as i64;
            let snapshot = OwnedHandle(
                unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
                    .map_err(|e| error("Unable to enumerate processes", e))?,
            );
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut rows = Vec::new();
            let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
            loop {
                if let Err(e) = next {
                    if e.code().0 as u32 == 0x80070012 {
                        break;
                    }
                    return Err(error("Unable to enumerate processes", e));
                }
                let mut info = process_info(entry.th32ProcessID, entry.th32ParentProcessID);
                if info
                    .token
                    .as_ref()
                    .is_some_and(|token| token.created_at > start)
                {
                    info.token = None;
                    info.executable = None;
                }
                rows.push(info);
                next = unsafe { Process32NextW(snapshot.0, &mut entry) };
            }
            Ok(rows)
        }
        fn foreground_window(&self) -> PortResult<Option<ForegroundWindow>> {
            let hwnd = unsafe { GetForegroundWindow() };
            if hwnd.0.is_null() {
                return Ok(None);
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let Some(process) = identity(pid) else {
                return Ok(None);
            };
            let token = GameWindowToken {
                handle: hwnd.0 as usize,
                process,
            };
            if !self.validate_window(&token)? {
                return Ok(None);
            }
            let mut title = vec![0u16; 32768];
            let len = unsafe { GetWindowTextW(hwnd, &mut title) }.max(0) as usize;
            Ok(Some(ForegroundWindow {
                token,
                title: (len > 0).then(|| String::from_utf16_lossy(&title[..len])),
            }))
        }
        fn validate_window(&self, token: &GameWindowToken) -> PortResult<bool> {
            let hwnd = HWND(token.handle as *mut _);
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                return Ok(false);
            }
            let mut pid = 0;
            if unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) } == 0
                || pid != token.process.pid
            {
                return Ok(false);
            }
            Ok(identity(pid).as_ref() == Some(&token.process))
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn real_snapshot_has_current_process_identity_and_executable() {
            let rows = WinProcessInspector.snapshot().unwrap();
            let current = rows.iter().find(|x| x.pid == std::process::id()).unwrap();
            assert_eq!(current.token, identity(current.pid));
            assert!(current.token.is_some());
            assert_eq!(
                current.executable.as_ref().unwrap(),
                &std::env::current_exe().unwrap()
            );
        }
        #[test]
        fn changed_creation_time_invalidates_real_foreground_window() {
            if let Some(window) = WinProcessInspector.foreground_window().unwrap() {
                assert!(WinProcessInspector.validate_window(&window.token).unwrap());
                let mut stale = window.token;
                stale.process.created_at ^= 1;
                assert!(!WinProcessInspector.validate_window(&stale).unwrap());
            }
        }
        #[test]
        fn invalid_window_tokens_are_rejected() {
            let token = GameWindowToken {
                handle: 0,
                process: identity(std::process::id()).unwrap(),
            };
            assert!(!WinProcessInspector.validate_window(&token).unwrap());
        }
    }
}
pub use inspector::WinProcessInspector;
