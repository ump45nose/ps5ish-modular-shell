//! Media plugin runtime. Network and process errors never include credentials or URLs.
use crate::{dpapi::SecretVault, steam_http};
use reqwest::{redirect::Policy, Client, Url};
use shell_core::{
    error::{ErrorCode, PortError},
    plugins::{
        self, MediaLaunchPhase, MediaLaunchSnapshot, MediaMagic, PluginConfigEntry, PluginManifest,
        PluginStateDoc, PluginView,
    },
    ports::{PortResult, StorageFs},
    storage_io::{load_document, save_document, LoadedDocument},
};
use std::{
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
use windows::core::BOOL;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    },
    System::Threading::{
        AttachThreadInput, GetCurrentThreadId, GetExitCodeProcess, OpenProcess,
        QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow,
        GetWindowLongW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
        ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOW, WS_EX_TOOLWINDOW,
    },
};

static STATE_LOCK: Mutex<()> = Mutex::new(());
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static ACTIVE_JOBS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

struct ChildJob(HANDLE);
impl ChildJob {
    fn new() -> Option<Self> {
        let handle = unsafe { CreateJobObjectW(None, None).ok()? };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_ok()
        };
        if !ok {
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        ACTIVE_JOBS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle.0 as usize);
        Some(Self(handle))
    }
    fn assign(&self, child: &Child) -> bool {
        unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())).is_ok() }
    }
    fn terminate(&self) {
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}
impl Drop for ChildJob {
    fn drop(&mut self) {
        let raw = self.0 .0 as usize;
        {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = jobs.iter().position(|&h| h == raw) {
                jobs.swap_remove(pos);
            }
        }
        let _ = unsafe { CloseHandle(self.0) };
    }
}

const MIB: usize = 1024 * 1024;
const NO_WINDOW: u32 = 0x08000000;
fn err(code: ErrorCode, msg: &'static str) -> PortError {
    PortError::new(code, msg, false)
}
fn state_path(root: &Path) -> PathBuf {
    root.join("plugins/state.json")
}
fn load_state(fs: &dyn StorageFs, root: &Path) -> PortResult<PluginStateDoc> {
    match load_document(fs, &state_path(root), 1)? {
        LoadedDocument::Missing => Ok(PluginStateDoc::default()),
        LoadedDocument::Loaded { value, .. } => Ok(value),
    }
}
fn save_state(fs: &dyn StorageFs, root: &Path, state: &PluginStateDoc) -> PortResult<()> {
    save_document(fs, &state_path(root), state)
}
fn secret_key(id: &str) -> String {
    format!("plugin:{id}:api_key")
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}
fn known(id: &str) -> bool {
    matches!(
        id,
        "steamgriddb" | "ytdlp-trailer" | "theme-bgm" | "embyview" | "emby-web"
    )
}
fn view(
    fs: &dyn StorageFs,
    root: &Path,
    m: PluginManifest,
    entry: PluginConfigEntry,
) -> PortResult<PluginView> {
    let key = SecretVault::get_from(fs, root, &secret_key(&m.id))?;
    let has_key = key.as_ref().is_some_and(|x| !x.is_empty());
    let resolved = match m.id.as_str() {
        "embyview" => PluginRuntime::detect_embyview(entry.binary_path.as_deref()),
        "ytdlp-trailer" | "theme-bgm" => {
            PluginRuntime::detect_ytdlp(entry.binary_path.as_deref(), root)
        }
        _ => None,
    };
    let reason = if !known(&m.id) {
        Some("Unsupported plugin".to_string())
    } else if m.requires_api_key && !has_key {
        Some("API key required".to_string())
    } else if m.id == "embyview" && resolved.is_none() {
        Some("EmbyView not found".to_string())
    } else if m.id == "emby-web"
        && entry
            .service_url
            .as_deref()
            .and_then(valid_service_url)
            .is_none()
    {
        Some("Service URL required".to_string())
    } else if m.id == "ytdlp-trailer" && resolved.is_none() {
        Some("yt-dlp not found".to_string())
    } else {
        None
    };
    let mask = key
        .as_ref()
        .map(|v| plugins::mask_secret(&String::from_utf8_lossy(v)));
    Ok(PluginView {
        id: m.id,
        name: m.name,
        description: m.description,
        version: m.version,
        capabilities: m.capabilities,
        enabled: entry.enabled,
        available: reason.is_none(),
        availability_reason: reason,
        requires_api_key: m.requires_api_key,
        has_api_key: has_key,
        api_key_mask: mask,
        binary_path: entry.binary_path,
        resolved_binary_path: resolved.map(|p| p.to_string_lossy().into_owned()),
        service_url: entry.service_url,
        last_opened_at: entry.last_opened_at,
        accent_color: m.accent_color,
        icon: m.icon,
        category: m.category,
        order: m.order,
        last_error: entry.last_error,
    })
}
fn find_manifest(fs: &dyn StorageFs, dirs: &[PathBuf], id: &str) -> PortResult<PluginManifest> {
    plugins::discover_manifests(fs, dirs)
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| err(ErrorCode::NotFound, "Plugin not found"))
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExistingGameMedia {
    pub has_official_cover: bool,
    pub has_hero: bool,
    pub has_logo: bool,
    pub has_trailer: bool,
    pub has_theme: bool,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MediaSyncOutcome {
    pub updated: bool,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PluginSyncReport {
    pub updated: bool,
    pub state_changed: bool,
    pub last_error: Option<String>,
}
pub struct PluginRuntime;
impl PluginRuntime {
    pub fn request_shutdown() {
        SHUTDOWN.store(true, Ordering::Release);
        let jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        for &raw in jobs.iter() {
            let _ = unsafe { TerminateJobObject(HANDLE(raw as *mut _), 1) };
        }
    }
    pub fn is_shutting_down() -> bool {
        SHUTDOWN.load(Ordering::Acquire)
    }
    pub fn detect_ytdlp(configured: Option<&str>, data_root: &Path) -> Option<PathBuf> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self::detect_ytdlp_at(configured, data_root, exe_dir.as_deref())
    }
    fn detect_ytdlp_at(
        configured: Option<&str>,
        data_root: &Path,
        exe_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        configured
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .into_iter()
            .chain(exe_dir.map(|d| d.join("tools/yt-dlp.exe")))
            .chain(std::iter::once(data_root.join("tools/yt-dlp.exe")))
            .chain(cfg!(debug_assertions).then(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/bundle-resources/tools/yt-dlp.exe")
            }))
            .chain(std::env::var_os("PATH").into_iter().flat_map(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("yt-dlp.exe"))
                    .collect::<Vec<_>>()
            }))
            .find(|p| p.is_file())
    }
    pub fn list_views(
        fs: &dyn StorageFs,
        plugin_dirs: &[PathBuf],
        data_root: &Path,
    ) -> PortResult<Vec<PluginView>> {
        let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
        let state = load_state(fs, data_root)?;
        plugins::discover_manifests(fs, plugin_dirs)
            .into_iter()
            .map(|m| {
                let e = state
                    .entries
                    .get(&m.id)
                    .cloned()
                    .unwrap_or_else(|| m.initial_config());
                view(fs, data_root, m, e)
            })
            .collect()
    }
    pub fn set_enabled(
        fs: &dyn StorageFs,
        dirs: &[PathBuf],
        root: &Path,
        id: &str,
        enabled: bool,
    ) -> PortResult<PluginView> {
        let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
        let m = find_manifest(fs, dirs, id)?;
        let mut state = load_state(fs, root)?;
        let entry = state
            .entries
            .entry(id.to_owned())
            .or_insert_with(|| m.initial_config());
        entry.enabled = enabled;
        entry.last_error = None;
        let result = view(fs, root, m, entry.clone())?;
        save_state(fs, root, &state)?;
        Ok(result)
    }
    pub fn update_config(
        fs: &dyn StorageFs,
        dirs: &[PathBuf],
        root: &Path,
        id: &str,
        api_key_change: Option<Option<String>>,
        binary_path_change: Option<Option<String>>,
        service_url_change: Option<Option<String>>,
    ) -> PortResult<PluginView> {
        let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
        let m = find_manifest(fs, dirs, id)?;
        let mut state = load_state(fs, root)?;
        let service_url_change = match service_url_change {
            Some(Some(value)) if !value.trim().is_empty() => Some(Some(
                valid_service_url(value.trim())
                    .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid service URL"))?
                    .to_string(),
            )),
            Some(_) => Some(None),
            None => None,
        };
        if let Some(change) = api_key_change {
            SecretVault::update_from(
                fs,
                root,
                &secret_key(id),
                change
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .map(str::as_bytes),
            )?;
        }
        let entry = state
            .entries
            .entry(id.to_owned())
            .or_insert_with(|| m.initial_config());
        if let Some(change) = binary_path_change {
            entry.binary_path = change.filter(|v| !v.trim().is_empty());
        }
        if let Some(change) = service_url_change {
            entry.service_url = change;
        }
        entry.last_error = None;
        let result = view(fs, root, m, entry.clone())?;
        save_state(fs, root, &state)?;
        Ok(result)
    }
    pub fn record_opened(
        fs: &dyn StorageFs,
        dirs: &[PathBuf],
        root: &Path,
        id: &str,
    ) -> PortResult<()> {
        let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
        let m = find_manifest(fs, dirs, id)?;
        let mut state = load_state(fs, root)?;
        let entry = state
            .entries
            .entry(id.to_owned())
            .or_insert_with(|| m.initial_config());
        entry.last_opened_at = Some(chrono::Utc::now().to_rfc3339());
        save_state(fs, root, &state)
    }
    pub fn open_web(url: &str) -> PortResult<()> {
        let url = valid_service_url(url)
            .ok_or_else(|| err(ErrorCode::InvalidArgument, "Invalid service URL"))?;
        crate::process::shell_open_os(std::ffi::OsStr::new(url.as_str()))
    }
    pub fn detect_embyview(configured: Option<&str>) -> Option<PathBuf> {
        use winreg::{
            enums::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
            },
            RegKey,
        };
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let registry = || {
            [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().flat_map(|hive| {
            [KEY_READ | KEY_WOW64_64KEY, KEY_READ | KEY_WOW64_32KEY].into_iter().filter_map(move |flags| {
                let key = RegKey::predef(hive).open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\App Paths\EmbyView.exe", flags).ok()?;
                let value: String = key.get_value("").ok()?;
                Some(PathBuf::from(value.trim().trim_matches('"')))
            })
        })
        };
        detect_embyview_at(configured, local.as_deref(), registry)
    }
    pub fn sync_official_media(
        fs: &dyn StorageFs,
        root: &Path,
        app_id: &str,
        cache: Option<&[u8]>,
        existing: ExistingGameMedia,
    ) -> MediaSyncOutcome {
        if !valid_id(app_id) {
            return MediaSyncOutcome::default();
        }
        let updated = std::thread::scope(|scope| {
            scope
                .spawn(|| run_async(async { official(fs, root, app_id, cache, existing).await }))
                .join()
                .ok()
                .and_then(Result::ok)
                .unwrap_or(false)
        });
        MediaSyncOutcome { updated }
    }
    pub fn run_enabled_plugins(
        fs: &dyn StorageFs,
        dirs: &[PathBuf],
        root: &Path,
        app_id: &str,
        title: &str,
        existing: ExistingGameMedia,
    ) -> PluginSyncReport {
        Self::run_with(fs, dirs, root, app_id, |v, written| {
            std::thread::scope(|s| {
                s.spawn(|| {
                    run_async(async {
                        run_plugin(fs, root, app_id, title, v, existing, written).await
                    })
                })
                .join()
                .unwrap_or_else(|_| Err(err(ErrorCode::Io, "Plugin execution failed")))
            })
        })
    }
    fn run_with(
        fs: &dyn StorageFs,
        dirs: &[PathBuf],
        root: &Path,
        app_id: &str,
        mut execute: impl FnMut(&PluginView, &mut bool) -> PortResult<bool>,
    ) -> PluginSyncReport {
        if !valid_id(app_id) {
            return PluginSyncReport::default();
        }
        let Ok(views) = Self::list_views(fs, dirs, root) else {
            return PluginSyncReport::default();
        };
        let mut report = PluginSyncReport::default();
        for id in ["steamgriddb", "ytdlp-trailer", "theme-bgm"] {
            let Some(v) = views
                .iter()
                .find(|v| v.id == id && v.enabled && v.available)
            else {
                continue;
            };
            let mut written = false;
            let result = execute(v, &mut written);
            report.updated |= written;
            let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
            let Ok(mut state) = load_state(fs, root) else {
                continue;
            };
            let entry = state.entries.entry(id.to_owned()).or_default();
            // Do not overwrite a status for a configuration changed during the request.
            if !entry.enabled || entry.binary_path != v.binary_path {
                continue;
            }
            let old = entry.last_error.clone();
            match result {
                Ok(updated) => {
                    report.updated |= updated;
                    entry.last_error = None;
                }
                Err(e) if e.code == ErrorCode::Network => {
                    let msg = if e.message.contains("timed out") {
                        "请求超时（请检查网络连接或代理设置）".to_string()
                    } else {
                        "网络连接失败（如使用代理请在网络设置配置软件代理端口）".to_string()
                    };
                    report.last_error = Some(msg.clone());
                    entry.last_error = Some(msg);
                }
                Err(e) => {
                    report.last_error = Some(e.message.clone());
                    entry.last_error = Some(e.message);
                }
            }
            if old != entry.last_error && save_state(fs, root, &state).is_ok() {
                report.state_changed = true;
            }
        }
        report
    }
}
fn run_async<T>(future: impl std::future::Future<Output = PortResult<T>>) -> PortResult<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| err(ErrorCode::Io, "Unable to start plugin runtime"))?
        .block_on(future)
}
fn client() -> PortResult<Client> {
    let proxy = steam_http::effective_proxy()?;
    let mut b = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .no_proxy();
    if let Some(p) = proxy.0 {
        b = b.proxy(reqwest::Proxy::all(p).map_err(|_| {
            err(
                ErrorCode::InvalidArgument,
                "Invalid system proxy configuration",
            )
        })?);
    }
    b.build().map_err(|_| {
        err(
            ErrorCode::Network,
            "Unable to initialize plugin HTTP client",
        )
    })
}
async fn download(client: &Client, url: &str, limit: usize, timeout: u64) -> PortResult<Vec<u8>> {
    let u =
        Url::parse(url).map_err(|_| err(ErrorCode::InvalidArgument, "Invalid media address"))?;
    if u.scheme() != "https"
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err(err(ErrorCode::InvalidArgument, "Invalid media address"));
    }
    steam_http::bounded_response(client.get(u).timeout(Duration::from_secs(timeout)), limit)
        .await
        .map_err(|e| {
            if e.code == ErrorCode::InvalidArgument && e.message.contains("size limit") {
                if limit >= 24 * MIB {
                    err(ErrorCode::InvalidArgument, "单张图片超过 24MB 限制")
                } else {
                    err(ErrorCode::InvalidArgument, "下载内容超过大小限制")
                }
            } else {
                e
            }
        })
}
fn write_media(
    fs: &dyn StorageFs,
    dir: &Path,
    name: &str,
    bytes: &[u8],
    magic: MediaMagic,
) -> PortResult<()> {
    let ext = plugins::validate_media_magic(bytes, magic)
        .ok_or_else(|| err(ErrorCode::Corrupt, "Invalid media content"))?;
    fs.replace_synced_atomic(&dir.join(format!("{name}.{ext}")), bytes)?;
    if matches!(magic, MediaMagic::Image) {
        for other in ["jpg", "png", "webp"] {
            if other != ext {
                match fs.remove_file(&dir.join(format!("{name}.{other}"))) {
                    Ok(()) => (),
                    Err(e) if e.code == ErrorCode::NotFound => (),
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(())
}
fn exists(dir: &Path, name: &str, extensions: &[&str]) -> bool {
    extensions
        .iter()
        .any(|e| dir.join(format!("{name}.{e}")).is_file())
}
fn has_healthy_cover(fs: &dyn StorageFs, dir: &Path) -> bool {
    for ext in ["jpg", "png", "webp"] {
        let path = dir.join(format!("cover.{ext}"));
        if path.is_file() {
            if let Ok(bytes) = fs.read_limited(&path, 256 * 1024) {
                return plugins::is_valid_portrait_cover(&bytes);
            }
            return false;
        }
    }
    false
}
async fn try_images(
    client: &Client,
    fs: &dyn StorageFs,
    dir: &Path,
    name: &str,
    urls: &[String],
    limit: usize,
) -> bool {
    for url in urls {
        if let Ok(bytes) = download(client, url, limit, 25).await {
            if write_media(fs, dir, name, &bytes, MediaMagic::Image).is_ok() {
                return true;
            }
        }
    }
    false
}
async fn try_cover_images(
    client: &Client,
    fs: &dyn StorageFs,
    dir: &Path,
    name: &str,
    urls: &[String],
    limit: usize,
) -> bool {
    for url in urls {
        if let Ok(bytes) = download(client, url, limit, 25).await {
            if plugins::is_valid_portrait_cover(&bytes)
                && write_media(fs, dir, name, &bytes, MediaMagic::Image).is_ok()
            {
                return true;
            }
        }
    }
    false
}
async fn official(
    fs: &dyn StorageFs,
    root: &Path,
    id: &str,
    cache: Option<&[u8]>,
    existing: ExistingGameMedia,
) -> PortResult<bool> {
    let dir = root.join("game-media").join(id);
    let json: serde_json::Value = cache
        .and_then(|b| serde_json::from_slice(b).ok())
        .unwrap_or_default();
    let media = &json["media"];
    let need_hero = !existing.has_hero && !exists(&dir, "hero", &["jpg", "png", "webp"]);
    let official_cover_ok = ["jpg", "png", "webp"].iter().any(|ext| {
        let p = dir.join(format!("cover_official.{ext}"));
        p.is_file()
            && fs
                .read_limited(&p, 256 * 1024)
                .ok()
                .is_some_and(|b| plugins::is_valid_portrait_cover(&b))
    });
    let need_cover = !existing.has_official_cover && !official_cover_ok;
    let need_logo = !existing.has_logo && !exists(&dir, "logo", &["jpg", "png", "webp"]);
    let wp_dir = dir.join("wallpapers");
    let screenshot_urls: Vec<&str> = media["screenshots"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).take(8).collect())
        .unwrap_or_default();
    let target_wp_count = screenshot_urls.len().min(4);
    let need_screenshots = (0..target_wp_count).any(|slot| {
        !exists(
            &wp_dir,
            &format!("steam_{:02}", slot + 1),
            &["jpg", "png", "webp"],
        )
    });
    let need_trailer = !existing.has_trailer
        && !exists(&dir, "trailer", &["mp4", "m3u8"])
        && media["trailer"].as_str().is_some();
    if !need_hero && !need_cover && !need_logo && !need_screenshots && !need_trailer {
        return Ok(false);
    }

    let client = client()?;
    let base = format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}");
    let mut updated = false;
    if need_hero {
        let mut heroes = vec![
            format!("{base}/library_hero_2x.jpg"),
            format!("{base}/library_hero.jpg"),
        ];
        for item in [
            media["background_raw"].as_str(),
            media["screenshots"][0].as_str(),
        ]
        .into_iter()
        .flatten()
        {
            heroes.push(item.to_owned());
        }
        updated |= try_images(&client, fs, &dir, "hero", &heroes, 24 * MIB).await;
    }
    if need_cover {
        let urls = vec![
            format!("{base}/library_600x900_2x.jpg"),
            format!("{base}/library_600x900.jpg"),
            format!("{base}/library_capsule_2x.jpg"),
        ];
        updated |= try_cover_images(&client, fs, &dir, "cover_official", &urls, 24 * MIB).await;
    }
    if need_logo {
        updated |= try_images(
            &client,
            fs,
            &dir,
            "logo",
            &[format!("{base}/logo_2x.png"), format!("{base}/logo.png")],
            24 * MIB,
        )
        .await;
    }
    if need_screenshots {
        let mut slot = 0usize;
        for url in screenshot_urls {
            if slot >= 4 {
                break;
            }
            let name = format!("steam_{:02}", slot + 1);
            if exists(&wp_dir, &name, &["jpg", "png", "webp"]) {
                slot += 1;
                continue;
            }
            if let Ok(bytes) = download(&client, url, 24 * MIB, 25).await {
                if write_media(fs, &wp_dir, &name, &bytes, MediaMagic::Image).is_ok() {
                    updated = true;
                    slot += 1;
                }
            }
        }
    }
    if need_trailer {
        if let Some(url) = media["trailer"].as_str().filter(|u| {
            u.split('?')
                .next()
                .is_some_and(|p| p.to_ascii_lowercase().ends_with(".mp4"))
        }) {
            if let Ok(bytes) = download(&client, url, 64 * MIB, 45).await {
                updated |= write_media(fs, &dir, "trailer", &bytes, MediaMagic::Mp4).is_ok();
            }
        } else if let Some(url) = media["trailer"].as_str().filter(|u| {
            Url::parse(u).is_ok_and(|u| {
                u.scheme() == "https"
                    && matches!(
                        u.host_str(),
                        Some(
                            "video.akamai.steamstatic.com"
                                | "video.fastly.steamstatic.com"
                                | "video.cloudflare.steamstatic.com"
                        )
                    )
                    && u.path().to_ascii_lowercase().ends_with(".m3u8")
            })
        }) {
            let configured = {
                let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
                load_state(fs, root).ok().and_then(|state| {
                    state
                        .entries
                        .get("ytdlp-trailer")
                        .and_then(|entry| entry.binary_path.clone())
                })
            };
            if let Some(exe) = PluginRuntime::detect_ytdlp(configured.as_deref(), root) {
                updated |= ytdlp_download(fs, &dir, &exe, url, false, true).unwrap_or(false);
            }
        }
    }
    Ok(updated)
}
async fn run_plugin(
    fs: &dyn StorageFs,
    root: &Path,
    id: &str,
    title: &str,
    view: &PluginView,
    existing: ExistingGameMedia,
    written: &mut bool,
) -> PortResult<bool> {
    let dir = root.join("game-media").join(id);
    match view.id.as_str() {
        "steamgriddb" => {
            let wp_dir = dir.join("wallpapers");
            let need_heroes = !exists(&wp_dir, "sgdb_01", &["jpg", "png", "webp"])
                || !exists(&dir, "hero", &["jpg", "png", "webp"]);
            let need_logo = !existing.has_logo && !exists(&dir, "logo", &["jpg", "png", "webp"]);
            let official_cover_exists = exists(&dir, "cover_official", &["jpg", "png", "webp"]);
            let need_cover = !existing.has_official_cover
                && !official_cover_exists
                && !has_healthy_cover(fs, &dir);
            if !need_heroes && !need_logo && !need_cover {
                return Ok(false);
            }

            let client = client()?;
            let key = {
                let _lock = STATE_LOCK.lock().expect("plugin state lock poisoned");
                SecretVault::get_from(fs, root, &secret_key(&view.id))?
            }
            .ok_or_else(|| err(ErrorCode::InvalidArgument, "API key required"))?;
            let key =
                String::from_utf8(key).map_err(|_| err(ErrorCode::Corrupt, "Invalid API key"))?;
            let base = "https://www.steamgriddb.com/api/v2";
            let request = client
                .get(format!("{base}/games/steam/{id}"))
                .bearer_auth(&key);
            let bytes = match steam_http::bounded_response(request, 8 * MIB).await {
                Ok(bytes) => bytes,
                Err(e) if e.message.contains("HTTP 404") => return Ok(false),
                Err(e) if e.message.contains("HTTP 401") || e.message.contains("HTTP 403") => {
                    return Err(err(
                        ErrorCode::AccessDenied,
                        "SteamGridDB API Key 无效或已失效",
                    ));
                }
                Err(e) => return Err(e),
            };
            let data: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|_| err(ErrorCode::Corrupt, "Invalid plugin response"))?;
            let Some(game) = data.pointer("/data/id").and_then(|v| v.as_u64()) else {
                return Ok(false);
            };
            let mut updated = false;
            let mut any_api_ok = false;
            let mut last_err: Option<PortError> = None;

            // 1. Heroes -> up to 4 wallpapers in wallpapers/sgdb_01..sgdb_04 + hero.*
            if need_heroes {
                match steam_http::bounded_response(
                    client
                        .get(format!(
                            "{base}/heroes/game/{game}?nsfw=false&humor=false&epilepsy=false&types=static"
                        ))
                        .bearer_auth(&key),
                    8 * MIB,
                )
                .await
                {
                    Ok(bytes) => {
                        any_api_ok = true;
                        let urls = plugins::pick_steamgriddb_urls(&bytes, "heroes", 8);
                        let mut saved = 0usize;
                        for url in urls {
                            if saved >= 4 {
                                break;
                            }
                            let slot = format!("sgdb_{:02}", saved + 1);
                            if exists(&wp_dir, &slot, &["jpg", "png", "webp"])
                                && (saved > 0 || exists(&dir, "hero", &["jpg", "png", "webp"]))
                            {
                                saved += 1;
                                continue;
                            }
                            match download(&client, &url, 24 * MIB, 25).await {
                                Ok(img) => {
                                    if write_media(fs, &wp_dir, &slot, &img, MediaMagic::Image)
                                        .is_ok()
                                    {
                                        if saved == 0
                                            && write_media(
                                                fs,
                                                &dir,
                                                "hero",
                                                &img,
                                                MediaMagic::Image,
                                            )
                                            .is_ok()
                                        {
                                            *written = true;
                                        }
                                        saved += 1;
                                        updated = true;
                                        *written = true;
                                    }
                                }
                                Err(e) => {
                                    last_err = Some(e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }

            // 2. Logos -> best valid static logo (only when missing locally)
            if need_logo {
                match steam_http::bounded_response(
                    client
                        .get(format!(
                            "{base}/logos/game/{game}?nsfw=false&humor=false&epilepsy=false&types=static"
                        ))
                        .bearer_auth(&key),
                    8 * MIB,
                )
                .await
                {
                    Ok(bytes) => {
                        any_api_ok = true;
                        let urls = plugins::pick_steamgriddb_urls(&bytes, "logos", 4);
                        for url in urls {
                            match download(&client, &url, 24 * MIB, 25).await {
                                Ok(img) => {
                                    if write_media(fs, &dir, "logo", &img, MediaMagic::Image)
                                        .is_ok()
                                    {
                                        updated = true;
                                        *written = true;
                                        break;
                                    }
                                }
                                Err(e) => {
                                    last_err = Some(e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }

            // 3. Grids (cover) -> fallback ONLY when no official Steam portrait cover exists
            if need_cover {
                match steam_http::bounded_response(
                    client
                        .get(format!(
                            "{base}/grids/game/{game}?dimensions=600x900&styles=alternate,material,white_logo,no_logo&types=static&nsfw=false&humor=false&epilepsy=false"
                        ))
                        .bearer_auth(&key),
                    8 * MIB,
                )
                .await
                {
                    Ok(bytes) => {
                        any_api_ok = true;
                        let urls = plugins::pick_steamgriddb_urls(&bytes, "grids", 6);
                        for url in urls {
                            match download(&client, &url, 24 * MIB, 25).await {
                                Ok(img) => {
                                    if plugins::is_valid_portrait_cover(&img)
                                        && write_media(fs, &dir, "cover", &img, MediaMagic::Image)
                                            .is_ok()
                                    {
                                        updated = true;
                                        *written = true;
                                        break;
                                    }
                                }
                                Err(e) => {
                                    last_err = Some(e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }

            if !any_api_ok {
                if let Some(e) = last_err {
                    return Err(e);
                }
            }
            Ok(updated)
        }
        "ytdlp-trailer" => {
            if existing.has_trailer || exists(&dir, "trailer", &["mp4", "m3u8"]) {
                return Ok(false);
            }
            let exe = PluginRuntime::detect_ytdlp(view.binary_path.as_deref(), root)
                .ok_or_else(|| err(ErrorCode::NotFound, "yt-dlp not found"))?;
            ytdlp(fs, &dir, &exe, title, false)
        }
        "theme-bgm" => {
            if existing.has_theme || exists(&dir, "theme", &["mp3", "m4a"]) {
                return Ok(false);
            }
            let exe = PluginRuntime::detect_ytdlp(view.binary_path.as_deref(), root).ok_or_else(
                || {
                    err(
                        ErrorCode::NotFound,
                        "Theme not found and yt-dlp unavailable",
                    )
                },
            )?;
            ytdlp(fs, &dir, &exe, title, true)
        }
        _ => Err(err(ErrorCode::Unsupported, "Unsupported plugin")),
    }
}
fn ytdlp_args(
    title: &str,
    audio: bool,
    output: &Path,
    proxy: Option<&str>,
) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = [
        "--no-playlist",
        "--max-filesize",
        if audio { "20M" } else { "160M" },
        "--concurrent-fragments",
        "8",
        "--socket-timeout",
        "15",
        "--retries",
        "2",
        "--fragment-retries",
        "2",
        "--match-filter",
        "duration < 480",
        "--max-downloads",
        "1",
        "--no-progress",
        "--no-warnings",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if audio {
        if has_ffmpeg() {
            args.extend(["-x", "--audio-format", "mp3"].into_iter().map(Into::into));
        } else {
            args.extend(["-f", "bestaudio[ext=m4a]"].into_iter().map(Into::into));
        }
    } else {
        args.extend(
            [
                "--merge-output-format",
                "mp4",
                "-f",
                "bestvideo[height<=1080][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=1080]+bestaudio/best[height<=1080][ext=mp4]/best[height<=1080]/best",
            ]
            .into_iter()
            .map(Into::into),
        );
    }
    if let Some(proxy) = proxy {
        args.push("--proxy".into());
        args.push(proxy.into());
    }
    args.push("-o".into());
    args.push(output.as_os_str().to_owned());
    args.push("--".into());
    args.push(
        format!(
            "ytsearch5:{title} {}",
            if audio {
                "main theme ost"
            } else {
                "official trailer"
            }
        )
        .into(),
    );
    args
}
fn has_ffmpeg() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("ffmpeg.exe").is_file()))
}
fn ytdlp(fs: &dyn StorageFs, dir: &Path, exe: &Path, title: &str, audio: bool) -> PortResult<bool> {
    ytdlp_download(fs, dir, exe, title, audio, false)
}
fn ytdlp_download(
    fs: &dyn StorageFs,
    dir: &Path,
    exe: &Path,
    title: &str,
    audio: bool,
    official: bool,
) -> PortResult<bool> {
    if SHUTDOWN.load(Ordering::Acquire) {
        return Err(err(ErrorCode::Io, "应用正在退出"));
    }
    let tmp = std::env::temp_dir().join(format!(
        "shell-plugin-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir(&tmp)
        .map_err(|_| err(ErrorCode::Io, "Unable to create plugin temporary directory"))?;
    let result = (|| {
        let out = tmp.join("media.%(ext)s");
        let proxy = steam_http::effective_proxy()?;
        let mut args = ytdlp_args(title, audio, &out, proxy.0.as_deref());
        if official {
            if let Some(pos) = args.iter().position(|a| a == "--match-filter") {
                args.drain(pos..=pos + 1);
            }
            if let Some(pos) = args.iter().position(|a| a == "--max-downloads") {
                args.drain(pos..=pos + 1);
            }
            if let Some(format) = args.iter().position(|a| a == "-f") {
                args[format + 1] =
                    "bestvideo[height<=1080]+bestaudio/best[height<=1080]/best".into();
            }
            if let Some(pos) = args.iter().position(|a| a == "--max-filesize") {
                args[pos + 1] = "120M".into();
            }
            *args.last_mut().expect("video URL") = title.into();
        }
        let job = ChildJob::new();
        let mut child = Command::new(exe)
            .args(args)
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| err(ErrorCode::Io, "无法启动 yt-dlp，请检查程序路径"))?;
        if let Some(job) = job.as_ref() {
            let _ = job.assign(&child);
        }
        if SHUTDOWN.load(Ordering::Acquire) {
            if let Some(job) = job.as_ref() {
                job.terminate();
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(err(ErrorCode::Io, "应用正在退出"));
        }
        let start = Instant::now();
        loop {
            if let Some(status) = child
                .try_wait()
                .map_err(|_| err(ErrorCode::Io, "无法监控 yt-dlp 进程"))?
            {
                // yt-dlp exits with code 101 (MaxDownloadsReached) once --max-downloads 1 succeeds.
                if !status.success() && status.code() != Some(101) {
                    return Err(err(
                        ErrorCode::Io,
                        "下载失败：网络连接失败（如使用代理请在网络设置配置软件代理端口）",
                    ));
                }
                break;
            }
            if SHUTDOWN.load(Ordering::Acquire) {
                if let Some(job) = job.as_ref() {
                    job.terminate();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(ErrorCode::Io, "应用正在退出"));
            }
            if start.elapsed() >= Duration::from_secs(if audio { 90 } else { 150 }) {
                if let Some(job) = job.as_ref() {
                    job.terminate();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(ErrorCode::Io, "yt-dlp 下载超时，请检查网络连接"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let mp3 = audio && has_ffmpeg();
        let expected_names: &[&str] = if mp3 {
            &["media.mp3", "media.m4a"]
        } else if audio {
            &["media.m4a", "media.mp3"]
        } else {
            &["media.mp4"]
        };
        let Some(file) = expected_names
            .iter()
            .map(|name| tmp.join(name))
            .find(|path| path.is_file())
        else {
            // yt-dlp succeeded without producing a file (all search candidates skipped by duration/size filter).
            return Ok(false);
        };
        let is_mp3 = file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        let limit = if audio {
            20 * MIB
        } else if official {
            120 * MIB
        } else {
            160 * MIB
        };
        use std::io::Read;
        let mut data = Vec::new();
        std::fs::File::open(&file)
            .map_err(|_| err(ErrorCode::Io, "读取 yt-dlp 输出文件失败"))?
            .take((limit + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| err(ErrorCode::Io, "读取 yt-dlp 输出文件失败"))?;
        if data.len() > limit {
            return Err(err(
                ErrorCode::InvalidArgument,
                "Downloaded media exceeds size limit",
            ));
        }
        if audio && !is_mp3 {
            if plugins::validate_media_magic(&data, MediaMagic::Mp4).is_none() {
                return Err(err(ErrorCode::Corrupt, "音频文件格式无效"));
            }
            fs.replace_synced_atomic(&dir.join("theme.m4a"), &data)?;
            match fs.remove_file(&dir.join("theme.mp3")) {
                Ok(()) => (),
                Err(e) if e.code == ErrorCode::NotFound => (),
                Err(e) => return Err(e),
            }
            return Ok(true);
        }
        write_media(
            fs,
            dir,
            if audio { "theme" } else { "trailer" },
            &data,
            if is_mp3 {
                MediaMagic::Mp3
            } else {
                MediaMagic::Mp4
            },
        )?;
        if is_mp3 {
            match fs.remove_file(&dir.join("theme.m4a")) {
                Ok(()) => (),
                Err(e) if e.code == ErrorCode::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    })();
    let _ = std::fs::remove_dir_all(tmp);
    result
}
#[cfg(test)]
mod runtime_tests {
    use super::*;
    use crate::fs::WinStorageFs;
    #[test]
    fn invalid_config_falls_back_to_executable_tools() {
        let (root, fs, _) = fixture();
        let tools = root.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let bundled = tools.join("yt-dlp.exe");
        std::fs::write(&bundled, b"fixture").unwrap();
        assert_eq!(
            PluginRuntime::detect_ytdlp_at(
                Some("Z:/missing/yt-dep.exe"),
                &root.join("data"),
                Some(&root)
            ),
            Some(bundled)
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    fn fixture() -> (PathBuf, WinStorageFs, Vec<PathBuf>) {
        let root = std::env::temp_dir().join(format!(
            "plugins-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dirs = vec![root.join("manifests")];
        std::fs::create_dir_all(dirs[0].join("steamgriddb")).unwrap();
        std::fs::write(dirs[0].join("steamgriddb/plugin.json"), r#"{"id":"steamgriddb","name":"Grid","description":"","version":"1","capabilities":["artwork_4k"],"requiresApiKey":true}"#).unwrap();
        let fs = WinStorageFs::new(root.clone()).unwrap();
        (root, fs, dirs)
    }
    #[test]
    fn configuration_preserves_sets_and_removes_encrypted_key() {
        let (root, fs, dirs) = fixture();
        let v = PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "steamgriddb",
            Some(Some("supersecret".into())),
            Some(Some("C:/test.exe".into())),
            None,
        )
        .unwrap();
        assert!(v.has_api_key && v.available);
        assert_eq!(v.api_key_mask.as_deref(), Some("****cret"));
        let state = std::fs::read(root.join("plugins/state.json")).unwrap();
        assert!(!state.windows(11).any(|w| w == b"supersecret"));
        let vault = std::fs::read(root.join("accounts/vault.bin")).unwrap();
        assert!(!vault.windows(11).any(|w| w == b"supersecret"));
        let v =
            PluginRuntime::update_config(&fs, &dirs, &root, "steamgriddb", None, Some(None), None)
                .unwrap();
        assert!(v.has_api_key);
        assert_eq!(v.binary_path, None);
        let v =
            PluginRuntime::update_config(&fs, &dirs, &root, "steamgriddb", Some(None), None, None)
                .unwrap();
        assert!(!v.has_api_key && !v.available);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn enabling_persists_and_missing_plugin_fails() {
        let (root, fs, dirs) = fixture();
        assert!(
            PluginRuntime::set_enabled(&fs, &dirs, &root, "steamgriddb", true)
                .unwrap()
                .enabled
        );
        assert!(PluginRuntime::list_views(&fs, &dirs, &root).unwrap()[0].enabled);
        assert!(
            !PluginRuntime::set_enabled(&fs, &dirs, &root, "steamgriddb", false)
                .unwrap()
                .enabled
        );
        assert!(PluginRuntime::set_enabled(&fs, &dirs, &root, "unknown", true).is_err());
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn list_and_enable_do_not_wait_for_media_network_work() {
        let (root, fs, dirs) = fixture();
        PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "steamgriddb",
            Some(Some("key".into())),
            None,
            None,
        )
        .unwrap();
        PluginRuntime::set_enabled(&fs, &dirs, &root, "steamgriddb", true).unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let (worker_fs, worker_dirs, worker_root) = (&fs, &dirs, &root);
            let worker = scope.spawn(move || {
                PluginRuntime::run_with(worker_fs, worker_dirs, worker_root, "1", |_, _| {
                    started_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    Err(err(ErrorCode::Network, "old error"))
                })
            });
            started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            let (check_fs, check_dirs, check_root) = (&fs, &dirs, &root);
            scope.spawn(move || {
                let views = PluginRuntime::list_views(check_fs, check_dirs, check_root).unwrap();
                let view = PluginRuntime::set_enabled(
                    check_fs,
                    check_dirs,
                    check_root,
                    "steamgriddb",
                    false,
                )
                .unwrap();
                done_tx.send((views, view)).unwrap();
            });
            let result = done_rx.recv_timeout(Duration::from_secs(3));
            release_tx.send(()).unwrap();
            let (views, view) = result.expect("configuration blocked behind network work");
            assert!(views[0].enabled);
            assert!(!view.enabled);
            worker.join().unwrap();
            let view = PluginRuntime::list_views(&fs, &dirs, &root)
                .unwrap()
                .remove(0);
            assert!(!view.enabled && view.last_error.is_none());
        });
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn media_plugins_default_to_enabled_and_preserve_explicit_disable() {
        let (root, fs, dirs) = fixture();
        for (id, manifest) in [
            (
                "embyview",
                include_str!("../../../plugins/embyview/plugin.json"),
            ),
            (
                "emby-web",
                include_str!("../../../plugins/emby-web/plugin.json"),
            ),
        ] {
            std::fs::create_dir_all(dirs[0].join(id)).unwrap();
            std::fs::write(dirs[0].join(id).join("plugin.json"), manifest).unwrap();
        }
        let views = PluginRuntime::list_views(&fs, &dirs, &root).unwrap();
        assert!(views
            .iter()
            .filter(|v| v.id.starts_with("emby"))
            .all(|v| v.enabled));
        let config = PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "emby-web",
            None,
            None,
            Some(Some("https://example.invalid:8920/web/".into())),
        )
        .unwrap();
        assert!(config.enabled && config.available);
        assert!(PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "emby-web",
            None,
            None,
            Some(Some("file:///foo".into()))
        )
        .is_err());
        PluginRuntime::record_opened(&fs, &dirs, &root, "emby-web").unwrap();
        let config =
            PluginRuntime::update_config(&fs, &dirs, &root, "emby-web", None, None, None).unwrap();
        assert!(config
            .last_opened_at
            .as_deref()
            .is_some_and(|v| chrono::DateTime::parse_from_rfc3339(v).is_ok()));
        assert!(config.service_url.is_some());
        let config = PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "emby-web",
            None,
            None,
            Some(Some(" ".into())),
        )
        .unwrap();
        assert!(config.service_url.is_none() && !config.available);
        PluginRuntime::set_enabled(&fs, &dirs, &root, "embyview", false).unwrap();
        let config = PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "embyview",
            None,
            Some(Some("Z:/missing.exe".into())),
            None,
        )
        .unwrap();
        assert!(!config.enabled);
        assert!(
            !PluginRuntime::list_views(&fs, &dirs, &root)
                .unwrap()
                .into_iter()
                .find(|v| v.id == "embyview")
                .unwrap()
                .enabled
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn detect_embyview_priorities_and_fallback() {
        let (root, fs, _) = fixture();
        let manual = root.join("manual.exe");
        let local = root.join("Programs/EmbyView/EmbyView.exe");
        let registry = root.join("registered.exe");
        std::fs::create_dir_all(local.parent().unwrap()).unwrap();
        for p in [&manual, &local, &registry] {
            std::fs::write(p, b"fixture").unwrap();
        }
        let find = || {
            detect_embyview_at(manual.to_str(), Some(&root), || {
                [root.join("missing.exe"), registry.clone()].into_iter()
            })
        };
        assert_eq!(find(), Some(manual.clone()));
        std::fs::remove_file(&manual).unwrap();
        assert_eq!(find(), Some(local.clone()));
        std::fs::remove_file(&local).unwrap();
        assert_eq!(find(), Some(registry.clone()));
        std::fs::remove_file(&registry).unwrap();
        assert_eq!(find(), None);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn media_lifecycle_all_transitions() {
        use MediaLaunchPhase::*;
        let now = Instant::now();
        let mut state = MediaLifecycle::default();
        state.start(NotFound, false, now);
        assert_eq!(state.snapshot.phase, NotFound);
        assert!(!state.snapshot.spawned_by_us);
        assert!(state.ack_exit());
        assert_eq!(state.snapshot.phase, Idle);
        state.start(Launching, true, now);
        assert!(!state.observe(now + Duration::from_secs(14), false, None));
        assert!(state.observe(now + MEDIA_TIMEOUT, false, None));
        assert_eq!(state.snapshot.phase, Unresponsive);
        assert!(state.wait_more(now + MEDIA_TIMEOUT));
        assert_eq!(state.snapshot.phase, Launching);
        assert!(!state.observe(now + MEDIA_TIMEOUT + Duration::from_secs(14), false, None));
        assert!(state.observe(now + MEDIA_TIMEOUT + Duration::from_secs(14), true, None));
        assert_eq!(state.snapshot.phase, Running);
        assert!(state.observe(now + MEDIA_TIMEOUT, false, Some(0)));
        assert_eq!(state.snapshot.phase, Exited);
        assert_eq!(state.snapshot.exit_code, Some(0));
        state.settle_exit();
        assert_eq!(state.snapshot.phase, Idle);
        state.start(Running, false, now);
        state
            .cancel(|| panic!("must not terminate an existing process"))
            .unwrap();
        assert_eq!(state.snapshot.phase, Idle);
        state.start(Launching, true, now);
        let mut killed = false;
        state
            .cancel(|| {
                killed = true;
                Ok(())
            })
            .unwrap();
        assert!(killed);
        assert_eq!(state.snapshot.phase, Idle);
        state.start(Launching, true, now);
        assert!(state.observe(now, false, Some(42)));
        assert_eq!(state.snapshot.phase, Crashed);
        assert_eq!(state.snapshot.exit_code, Some(42));
        assert_eq!(
            serde_json::to_value(&state.snapshot).unwrap(),
            serde_json::json!({"phase":"crashed","pluginId":"embyview","spawnedByUs":true,"exitCode":42})
        );
        state.settle_exit();
        assert_eq!(state.snapshot.phase, Crashed);
        assert!(state.ack_exit());
        assert_eq!(state.snapshot.phase, Idle);
    }
    #[test]
    fn ytdlp_arguments_keep_untrusted_title_in_one_argument() {
        let title = "game & calc.exe \" --proxy evil";
        for audio in [false, true] {
            let args = ytdlp_args(
                title,
                audio,
                Path::new("C:/tmp/media.%(ext)s"),
                Some("http://localhost:1234"),
            );
            assert_eq!(args[args.len() - 2], "--");
            let query = args.last().unwrap().to_string_lossy();
            assert!(query.starts_with("ytsearch5:"));
            assert!(query.contains(title));
            assert!(args
                .windows(2)
                .any(|w| w[0] == "--max-downloads" && w[1] == "1"));
            assert_eq!(args.iter().filter(|v| *v == "--proxy").count(), 1);
            assert!(args
                .windows(2)
                .any(|w| w[0] == "--proxy" && w[1] == "http://localhost:1234"));
            assert!(!ytdlp_args(title, audio, Path::new("out"), None)
                .iter()
                .any(|v| v == "--proxy"));
            assert!(args.iter().any(|v| v == if audio { "20M" } else { "160M" }));
        }
    }
    #[test]
    fn child_job_terminates_assigned_process_tree() {
        let job = ChildJob::new().expect("job object created");
        let mut child = Command::new("cmd.exe")
            .args(["/C", "ping -n 30 127.0.0.1 >nul"])
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn child");
        assert!(job.assign(&child));
        assert!(child.try_wait().unwrap().is_none());
        job.terminate();
        let status = child.wait().expect("wait terminated child");
        assert!(!status.success());
        drop(job);
    }
    #[test]
    fn official_and_plugins_skip_when_media_already_exists() {
        let (root, fs, dirs) = fixture();
        std::fs::create_dir_all(dirs[0].join("ytdlp-trailer")).unwrap();
        std::fs::write(
            dirs[0].join("ytdlp-trailer/plugin.json"),
            r#"{"id":"ytdlp-trailer","name":"Trailer","description":"","version":"1","capabilities":["trailer_4k"],"requiresApiKey":false}"#,
        )
        .unwrap();
        std::fs::create_dir_all(dirs[0].join("theme-bgm")).unwrap();
        std::fs::write(
            dirs[0].join("theme-bgm/plugin.json"),
            r#"{"id":"theme-bgm","name":"Theme","description":"","version":"1","capabilities":["theme_bgm"],"requiresApiKey":false}"#,
        )
        .unwrap();
        let fake_ytdlp = root.join("tools").join("yt-dlp.exe");
        std::fs::create_dir_all(fake_ytdlp.parent().unwrap()).unwrap();
        std::fs::write(&fake_ytdlp, b"not-a-real-exe").unwrap();

        let game_dir = root.join("game-media").join("2807960");
        let wp_dir = game_dir.join("wallpapers");
        std::fs::create_dir_all(&wp_dir).unwrap();
        std::fs::write(game_dir.join("hero.jpg"), b"hero").unwrap();
        std::fs::write(game_dir.join("logo.png"), b"logo").unwrap();
        std::fs::write(game_dir.join("cover_official.jpg"), b"cover").unwrap();
        std::fs::write(game_dir.join("trailer.mp4"), b"mp4").unwrap();
        std::fs::write(game_dir.join("theme.mp3"), b"mp3").unwrap();
        std::fs::write(wp_dir.join("sgdb_01.jpg"), b"sgdb").unwrap();
        std::fs::write(wp_dir.join("steam_01.jpg"), b"steam").unwrap();

        PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "steamgriddb",
            Some(Some("invalid-key-must-not-be-called".into())),
            None,
            None,
        )
        .unwrap();
        PluginRuntime::update_config(
            &fs,
            &dirs,
            &root,
            "ytdlp-trailer",
            None,
            Some(Some(fake_ytdlp.to_string_lossy().into_owned())),
            None,
        )
        .unwrap();
        PluginRuntime::set_enabled(&fs, &dirs, &root, "steamgriddb", true).unwrap();
        PluginRuntime::set_enabled(&fs, &dirs, &root, "ytdlp-trailer", true).unwrap();
        PluginRuntime::set_enabled(&fs, &dirs, &root, "theme-bgm", true).unwrap();

        let existing = ExistingGameMedia {
            has_official_cover: true,
            has_hero: true,
            has_logo: true,
            has_trailer: false,
            has_theme: false,
        };
        let cache = br#"{"media":{"screenshots":["https://invalid.local/1.jpg"],"trailer":"https://invalid.local/t.mp4"}}"#;
        let official =
            PluginRuntime::sync_official_media(&fs, &root, "2807960", Some(cache), existing);
        assert!(!official.updated);

        let report = PluginRuntime::run_enabled_plugins(
            &fs,
            &dirs,
            &root,
            "2807960",
            "Battlefield 6",
            existing,
        );
        assert!(!report.updated);
        assert!(report.last_error.is_none());

        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn valid_service_url(value: &str) -> Option<Url> {
    if !(value.starts_with("http://") || value.starts_with("https://"))
        || value.chars().any(char::is_whitespace)
    {
        return None;
    }
    let authority = value.split_once("://")?.1.split(['/', '?', '#']).next()?;
    if authority.is_empty() || value.contains('\\') || value.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(value).ok()?;
    url.host_str()?;
    Some(url)
}

fn detect_embyview_at<I: Iterator<Item = PathBuf>>(
    configured: Option<&str>,
    local_app_data: Option<&Path>,
    registry: impl FnOnce() -> I,
) -> Option<PathBuf> {
    configured
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .into_iter()
        .chain(local_app_data.map(|d| d.join("Programs/EmbyView/EmbyView.exe")))
        .find(|p| p.is_file())
        .or_else(|| registry().find(|p| p.is_file()))
}

const MEDIA_TIMEOUT: Duration = Duration::from_secs(15);
#[derive(Default)]
struct MediaLifecycle {
    snapshot: MediaLaunchSnapshot,
    deadline: Option<Instant>,
}
impl MediaLifecycle {
    fn start(&mut self, phase: MediaLaunchPhase, spawned: bool, now: Instant) {
        self.snapshot = MediaLaunchSnapshot {
            phase,
            plugin_id: Some("embyview".into()),
            spawned_by_us: spawned,
            exit_code: None,
        };
        self.deadline = (phase == MediaLaunchPhase::Launching).then_some(now + MEDIA_TIMEOUT);
    }
    fn observe(&mut self, now: Instant, visible: bool, exit: Option<u32>) -> bool {
        use MediaLaunchPhase::*;
        if let Some(code) = exit {
            self.snapshot.exit_code = Some(code);
            self.snapshot.phase = if code == 0 { Exited } else { Crashed };
        } else if self.snapshot.phase == Launching {
            if visible {
                self.snapshot.phase = Running;
            } else if self.deadline.is_some_and(|d| now >= d) {
                self.snapshot.phase = Unresponsive;
            } else {
                return false;
            }
        } else {
            return false;
        }
        self.deadline = None;
        true
    }
    fn wait_more(&mut self, now: Instant) -> bool {
        if self.snapshot.phase != MediaLaunchPhase::Unresponsive {
            return false;
        }
        self.snapshot.phase = MediaLaunchPhase::Launching;
        self.deadline = Some(now + MEDIA_TIMEOUT);
        true
    }
    fn settle_exit(&mut self) {
        if self.snapshot.phase == MediaLaunchPhase::Exited {
            *self = Self::default();
        }
    }
    fn ack_exit(&mut self) -> bool {
        if matches!(
            self.snapshot.phase,
            MediaLaunchPhase::NotFound | MediaLaunchPhase::Crashed
        ) {
            *self = Self::default();
            true
        } else {
            false
        }
    }
    fn cancel(&mut self, terminate: impl FnOnce() -> PortResult<()>) -> PortResult<()> {
        if self.snapshot.spawned_by_us {
            terminate()?;
        }
        *self = Self::default();
        Ok(())
    }
}
enum MediaProcess {
    Child(Child),
    Existing { pid: u32, handle: OwnedHandle },
}
impl MediaProcess {
    fn pid(&self) -> u32 {
        match self {
            Self::Child(c) => c.id(),
            Self::Existing { pid, .. } => *pid,
        }
    }
    fn handle(&self) -> HANDLE {
        HANDLE(match self {
            Self::Child(c) => c.as_raw_handle(),
            Self::Existing { handle, .. } => handle.as_raw_handle(),
        })
    }
    fn exit_code(&self) -> Option<u32> {
        if unsafe { WaitForSingleObject(self.handle(), 0) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 1;
        let _ = unsafe { GetExitCodeProcess(self.handle(), &mut code) };
        Some(code)
    }
    fn terminate(&mut self) -> PortResult<()> {
        if let Self::Child(child) = self {
            if child
                .try_wait()
                .map_err(|_| err(ErrorCode::Io, "Unable to monitor EmbyView"))?
                .is_none()
            {
                child
                    .kill()
                    .map_err(|_| err(ErrorCode::Io, "Unable to terminate EmbyView"))?;
                child
                    .wait()
                    .map_err(|_| err(ErrorCode::Io, "Unable to wait for EmbyView"))?;
            }
        }
        Ok(())
    }
}
fn visible_windows() -> Vec<(u32, usize)> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool()
            || unsafe { IsIconic(hwnd) }.as_bool()
            || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok()
            || (unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0) != 0
        {
            return BOOL(1);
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
            return BOOL(1);
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let windows = unsafe { &mut *(data.0 as *mut Vec<(u32, usize)>) };
        windows.push((pid, hwnd.0 as usize));
        BOOL(1)
    }
    let mut windows = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize)) };
    windows
}
fn existing_instance(path: &Path) -> Option<(MediaProcess, usize)> {
    let requested = path.canonicalize().ok()?;
    for (pid, hwnd) in visible_windows() {
        // SYNCHRONIZE (0x100000) is required for waiting on the opened process.
        let Ok(raw) = (unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_ACCESS_RIGHTS(0x100000),
                false,
                pid,
            )
        }) else {
            continue;
        };
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(
                raw,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .is_err()
        {
            continue;
        }
        let actual = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize]));
        if actual.canonicalize().ok().is_some_and(|p| {
            p.to_string_lossy()
                .eq_ignore_ascii_case(&requested.to_string_lossy())
        }) {
            let process = MediaProcess::Existing { pid, handle };
            if process.exit_code().is_none() {
                return Some((process, hwnd));
            }
        }
    }
    None
}
fn foreground(hwnd: usize, restore: bool) {
    if hwnd == 0 {
        return;
    }
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        let current_tid = GetCurrentThreadId();
        let target_tid = GetWindowThreadProcessId(hwnd, None);
        let fg_hwnd = GetForegroundWindow();
        let fg_tid = if !fg_hwnd.0.is_null() {
            GetWindowThreadProcessId(fg_hwnd, None)
        } else {
            0
        };
        let attached_fg = fg_tid != 0
            && fg_tid != current_tid
            && AttachThreadInput(current_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != current_tid
            && target_tid != fg_tid
            && AttachThreadInput(current_tid, target_tid, true).as_bool();
        if restore && IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached_target {
            let _ = AttachThreadInput(current_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(current_tid, fg_tid, false);
        }
    }
}
#[derive(Default)]
struct MediaRuntime {
    lifecycle: MediaLifecycle,
    process: Option<MediaProcess>,
    active_hwnd: Option<usize>,
    generation: u64,
}
static MEDIA: Mutex<MediaRuntime> = Mutex::new(MediaRuntime {
    lifecycle: MediaLifecycle {
        snapshot: MediaLaunchSnapshot {
            phase: MediaLaunchPhase::Idle,
            plugin_id: None,
            spawned_by_us: false,
            exit_code: None,
        },
        deadline: None,
    },
    process: None,
    active_hwnd: None,
    generation: 0,
});

impl PluginRuntime {
    pub fn foreground_window(hwnd: usize, restore: bool) {
        foreground(hwnd, restore);
    }
    pub fn focus_active_media_window() -> bool {
        let (is_running, pid, cached_hwnd) = {
            let state = MEDIA.lock().expect("media state lock");
            (
                state.lifecycle.snapshot.phase == MediaLaunchPhase::Running,
                state.process.as_ref().map(MediaProcess::pid),
                state.active_hwnd,
            )
        };
        if !is_running {
            return false;
        }
        let target_hwnd = pid
            .and_then(|target_pid| {
                visible_windows()
                    .into_iter()
                    .find(|(p, _)| *p == target_pid)
                    .map(|(_, hwnd)| hwnd)
            })
            .or(cached_hwnd);
        let Some(hwnd) = target_hwnd else {
            return false;
        };
        if let Some(pid) = pid {
            let _ = unsafe { AllowSetForegroundWindow(pid) };
        }
        foreground(hwnd, true);
        true
    }
    pub fn media_state() -> MediaLaunchSnapshot {
        MEDIA
            .lock()
            .expect("media state lock")
            .lifecycle
            .snapshot
            .clone()
    }
    pub fn media_launch(
        path: Option<&Path>,
        main_hwnd: usize,
        emit: impl Fn(MediaLaunchSnapshot) + Send + 'static,
    ) -> PortResult<MediaLaunchSnapshot> {
        let (snapshot, generation) = {
            let mut state = MEDIA.lock().expect("media state lock");
            if state.process.is_some() {
                return Err(err(ErrorCode::FileBusy, "Media plugin already active"));
            }
            let now = Instant::now();
            let Some(path) = path else {
                state
                    .lifecycle
                    .start(MediaLaunchPhase::NotFound, false, now);
                let snapshot = state.lifecycle.snapshot.clone();
                drop(state);
                emit(snapshot.clone());
                return Ok(snapshot);
            };
            let (process, phase, spawned, active_hwnd) =
                if let Some((process, hwnd)) = existing_instance(path) {
                    let _ = unsafe { AllowSetForegroundWindow(process.pid()) };
                    foreground(hwnd, false);
                    (process, MediaLaunchPhase::Running, false, Some(hwnd))
                } else {
                    let mut command = Command::new(path);
                    command.arg("--launcher=SOFALUD");
                    if let Some(parent) = path.parent() {
                        command.current_dir(parent);
                    }
                    let child = command
                        .spawn()
                        .map_err(|_| err(ErrorCode::Io, "Unable to launch EmbyView"))?;
                    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
                    (
                        MediaProcess::Child(child),
                        MediaLaunchPhase::Launching,
                        true,
                        None,
                    )
                };
            state.lifecycle.start(phase, spawned, Instant::now());
            state.process = Some(process);
            state.active_hwnd = active_hwnd;
            state.generation += 1;
            (state.lifecycle.snapshot.clone(), state.generation)
        };
        emit(snapshot.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            let action = {
                let mut state = MEDIA.lock().expect("media state lock");
                if state.generation != generation {
                    break;
                }
                let Some(process) = state.process.as_ref() else {
                    break;
                };
                let exit = process.exit_code();
                let window = if exit.is_none()
                    && state.lifecycle.snapshot.phase == MediaLaunchPhase::Launching
                {
                    visible_windows()
                        .into_iter()
                        .find(|(pid, _)| *pid == process.pid())
                        .map(|(_, hwnd)| hwnd)
                } else {
                    None
                };
                if state
                    .lifecycle
                    .observe(Instant::now(), window.is_some(), exit)
                {
                    if let Some(hwnd) = window {
                        state.active_hwnd = Some(hwnd);
                    }
                    if exit.is_some() {
                        state.process = None;
                        state.active_hwnd = None;
                    }
                    let snapshot = state.lifecycle.snapshot.clone();
                    state.lifecycle.settle_exit();
                    Some((snapshot, window, exit.is_some()))
                } else {
                    None
                }
            };
            if let Some((snapshot, window, exited)) = action {
                if let Some(hwnd) = window {
                    foreground(hwnd, false);
                }
                if exited {
                    foreground(main_hwnd, true);
                }
                emit(snapshot);
                if exited {
                    break;
                }
            }
        });
        Ok(snapshot)
    }
    pub fn media_wait_more(
        emit: impl FnOnce(MediaLaunchSnapshot),
    ) -> PortResult<MediaLaunchSnapshot> {
        let snapshot = {
            let mut state = MEDIA.lock().expect("media state lock");
            if !state.lifecycle.wait_more(Instant::now()) {
                return Err(err(
                    ErrorCode::InvalidArgument,
                    "Media plugin is not waiting",
                ));
            }
            state.lifecycle.snapshot.clone()
        };
        emit(snapshot.clone());
        Ok(snapshot)
    }
    pub fn media_cancel(
        main_hwnd: usize,
        emit: impl FnOnce(MediaLaunchSnapshot),
    ) -> PortResult<MediaLaunchSnapshot> {
        let snapshot = {
            let mut state = MEDIA.lock().expect("media state lock");
            let MediaRuntime {
                lifecycle,
                process,
                active_hwnd,
                generation,
            } = &mut *state;
            lifecycle.cancel(|| match process.as_mut() {
                Some(process) => process.terminate(),
                None => Ok(()),
            })?;
            *process = None;
            *active_hwnd = None;
            *generation += 1;
            lifecycle.snapshot.clone()
        };
        foreground(main_hwnd, true);
        emit(snapshot.clone());
        Ok(snapshot)
    }
    pub fn media_ack_exit(
        emit: impl FnOnce(MediaLaunchSnapshot),
    ) -> PortResult<MediaLaunchSnapshot> {
        let (changed, snapshot) = {
            let mut state = MEDIA.lock().expect("media state lock");
            let changed = state.lifecycle.ack_exit();
            (changed, state.lifecycle.snapshot.clone())
        };
        if changed {
            emit(snapshot.clone());
        }
        Ok(snapshot)
    }
}
