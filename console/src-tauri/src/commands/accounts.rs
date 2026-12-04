use super::{main_only, CommandPaths};
use crate::{
    coordinator::AppCoordinator,
    dto::{AccountProvider, AccountStatus, AccountView, Commit, InvalidatedDomain, Read},
    error::IpcError,
    media_proto::MediaRegistry,
};
use shell_core::{
    accounts::{self, AccountState, AccountStore, SteamWebOwnedGame},
    error::{CoreError, ErrorCode},
    ports::{AssetDescriptor, AssetKind},
    storage_io::save_document,
};
use shell_win::{dpapi::SecretVault, platform::WinPlatform};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
const PROVIDERS: [AccountProvider; 4] = [
    AccountProvider::Steam,
    AccountProvider::Psn,
    AccountProvider::Xbox,
    AccountProvider::Epic,
];

pub struct AccountRuntime {
    providers: std::collections::BTreeMap<AccountProvider, ProviderRuntime>,
    // AccountStore is one document: serialize its read/modify/write across providers.
    store_gate: Mutex<()>,
}
impl Default for AccountRuntime {
    fn default() -> Self {
        Self {
            providers: PROVIDERS
                .into_iter()
                .map(|p| (p, ProviderRuntime::default()))
                .collect(),
            store_gate: Mutex::new(()),
        }
    }
}
impl AccountRuntime {
    pub(crate) fn provider(&self, provider: AccountProvider) -> &ProviderRuntime {
        &self.providers[&provider]
    }
}
// Keep the established Steam path on its own provider state.
impl std::ops::Deref for AccountRuntime {
    type Target = ProviderRuntime;
    fn deref(&self) -> &ProviderRuntime {
        self.provider(AccountProvider::Steam)
    }
}
#[derive(Default)]
pub struct ProviderRuntime {
    gate: Mutex<()>,
    generation: AtomicU64,
    last_error: Mutex<Option<String>>,
    sync_work: Mutex<SyncWork>,
    avatar: Mutex<Option<(std::path::PathBuf, String)>>,
}
#[derive(Default)]
struct SyncWork {
    running: bool,
    pending: Option<u64>,
    active: Option<u64>,
}
fn error(code: ErrorCode, message: &'static str) -> IpcError {
    CoreError::new(code, message, false).into()
}
pub(crate) fn secret_key(provider: AccountProvider) -> &'static str {
    match provider {
        AccountProvider::Steam => "steam_login_secure",
        AccountProvider::Psn => "psn_auth_v1",
        AccountProvider::Xbox => "xbox_auth_v1",
        AccountProvider::Epic => "epic_auth_v1",
    }
}
fn account_event(
    coordinator: &AppCoordinator,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    let mut domains = vec![InvalidatedDomain::Accounts, InvalidatedDomain::Trophies];
    if matches!(provider, AccountProvider::Epic | AccountProvider::Xbox) {
        domains.push(InvalidatedDomain::Catalog);
    }
    coordinator.commit(|_| Ok(true), |_| Ok(()), domains)
}
fn save_account(
    app: &tauri::AppHandle,
    provider: AccountProvider,
    state: AccountState,
) -> Result<(), IpcError> {
    let runtime = app.state::<AccountRuntime>();
    let _guard = runtime
        .store_gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    AccountStore::new(platform.ports.storage.as_ref(), &paths.data_root).set(provider, state)?;
    Ok(())
}
fn event(coordinator: &AppCoordinator) -> Result<Commit, IpcError> {
    coordinator.commit(|_| Ok(true), |_| Ok(()), vec![InvalidatedDomain::Accounts])
}
fn other_sync_running(app: &tauri::AppHandle, provider: AccountProvider) -> bool {
    let runtimes = app.state::<AccountRuntime>();
    PROVIDERS.into_iter().filter(|p| *p != provider).any(|p| {
        let runtime = runtimes.provider(p);
        let generation = runtime.generation.load(Ordering::SeqCst);
        runtime.sync_work.lock().is_ok_and(|w| {
            w.running && (w.active == Some(generation) || w.pending == Some(generation))
        })
    })
}
fn update_revoked_progress(app: &tauri::AppHandle, provider: AccountProvider) {
    let running = other_sync_running(app, provider);
    app.state::<super::SyncProgressState>()
        .update_account(app, |s| {
            s.running = running;
            if !running {
                s.phase = Some("账号已断开".into());
                s.current_game = None;
                s.last_error = None;
            }
        });
}
fn account_status(connected: bool, local: bool) -> AccountStatus {
    if connected {
        AccountStatus::Connected
    } else if local {
        AccountStatus::LocalOnly
    } else {
        AccountStatus::Disconnected
    }
}

fn local_account(
    platform: &WinPlatform,
    id: Option<&str>,
) -> Result<Option<(String, String)>, IpcError> {
    let Some(root) = platform.ports.registry.steam_install_root()? else {
        return Ok(None);
    };
    match shell_core::scanners::read_local_accounts(platform.ports.storage.as_ref(), &root) {
        Ok(users) => Ok(users
            .into_iter()
            .find(|user| id.is_none_or(|id| user.steam_id64 == id))
            .map(|user| (user.steam_id64, user.persona_name))),
        Err(e) if e.code == ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn local_avatar(platform: &WinPlatform, id: &str) -> Option<AssetDescriptor> {
    if id.len() != 17 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let root = platform
        .ports
        .registry
        .steam_install_root()
        .ok()??
        .join("config/avatarcache");
    let fs = platform.ports.storage.as_ref();
    let path = fs.canonicalize(&root.join(format!("{id}.png"))).ok()?;
    let root = fs.canonicalize(&root).ok()?;
    if !path.starts_with(&root) || path == root {
        return None;
    }
    Some(AssetDescriptor {
        canonical_path: path,
        allowed_root: root,
        kind: AssetKind::TrophyIcon,
        mime: "image/png".into(),
    })
}

#[tauri::command]
pub async fn accounts_list(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<Read<Vec<AccountView>>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let vault = app.state::<Arc<SecretVault>>();
        let media = app.state::<Arc<MediaRegistry>>();
        let runtime = app.state::<AccountRuntime>();
        let configured = coordinator.read(|s| s.documents.settings.credentials.steam_id64.clone());
        let local_user = local_account(&platform, configured.as_deref())
            .ok()
            .flatten();
        let local = configured.or_else(|| local_user.as_ref().map(|v| v.0.clone()));
        let session = match vault.get("steam_login_secure")? {
            Some(value) => {
                let value = String::from_utf8(value)
                    .map_err(|_| error(ErrorCode::Corrupt, "Steam 会话无效"))?;
                Some(
                    accounts::parse_steam_login_secure(&value)
                        .ok_or_else(|| error(ErrorCode::Corrupt, "Steam 会话无效"))?,
                )
            }
            None => None,
        };
        let saved = AccountStore::new(platform.ports.storage.as_ref(), &paths.data_root)
            .get(AccountProvider::Steam)?
            .unwrap_or_default();
        let connected = session.as_ref().map(|(id, _)| id.clone());
        let status = account_status(connected.is_some(), local.is_some());
        let same = connected
            .as_ref()
            .is_some_and(|id| saved.account_id.as_ref() == Some(id));
        let mut registered_avatar = runtime
            .avatar
            .lock()
            .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
        let custom_avatar_path = paths.data_root.join("accounts/custom_avatar.png");
        let custom_avatar = (|| -> Option<String> {
            let root = platform
                .ports
                .storage
                .canonicalize(&paths.data_root.join("accounts"))
                .ok()?;
            let path = platform
                .ports
                .storage
                .canonicalize(&custom_avatar_path)
                .ok()?;
            let data_root = platform.ports.storage.canonicalize(&paths.data_root).ok()?;
            if !root.starts_with(data_root) || !path.starts_with(&root) || path == root {
                return None;
            }
            if let Some((cached_path, url)) = registered_avatar.as_ref() {
                if cached_path == &path {
                    return Some(url.clone());
                }
            }
            let url = media
                .register(AssetDescriptor {
                    canonical_path: path.clone(),
                    allowed_root: root,
                    kind: AssetKind::TrophyIcon,
                    mime: "image/png".into(),
                })
                .ok()?;
            if let Some((_, old)) = registered_avatar.replace((path, url.clone())) {
                let _ = media.revoke_by_id(&old);
            }
            Some(url)
        })();
        let has_custom_avatar = custom_avatar.is_some();
        let saved_avatar = if custom_avatar.is_none() && same {
            saved.avatar_file.as_ref().and_then(|file| {
                let root = platform
                    .ports
                    .storage
                    .canonicalize(&paths.data_root.join("cache/avatars"))
                    .ok()?;
                let path = platform.ports.storage.canonicalize(file).ok()?;
                let data_root = platform.ports.storage.canonicalize(&paths.data_root).ok()?;
                if !root.starts_with(data_root) || !path.starts_with(&root) {
                    return None;
                }
                let mime = match path.extension()?.to_str()? {
                    "jpg" => "image/jpeg",
                    "png" => "image/png",
                    "webp" => "image/webp",
                    _ => return None,
                };
                if let Some((cached_path, url)) = registered_avatar.as_ref() {
                    if cached_path == &path {
                        return Some(url.clone());
                    }
                }
                let url = media
                    .register(AssetDescriptor {
                        canonical_path: path.clone(),
                        allowed_root: root,
                        kind: AssetKind::TrophyIcon,
                        mime: mime.into(),
                    })
                    .ok()?;
                if let Some((_, old)) = registered_avatar.replace((path, url.clone())) {
                    let _ = media.revoke_by_id(&old);
                }
                Some(url)
            })
        } else {
            None
        };
        let current_id = connected.as_deref().or(local.as_deref());
        let avatar = custom_avatar.or(saved_avatar).or_else(|| {
            let descriptor = local_avatar(&platform, current_id?)?;
            if let Some((cached_path, url)) = registered_avatar.as_ref() {
                if cached_path == &descriptor.canonical_path {
                    return Some(url.clone());
                }
            }
            let path = descriptor.canonical_path.clone();
            let url = media.register(descriptor).ok()?;
            if let Some((_, old)) = registered_avatar.replace((path, url.clone())) {
                let _ = media.revoke_by_id(&old);
            }
            Some(url)
        });
        if avatar.is_none() {
            if let Some((_, old)) = registered_avatar.take() {
                let _ = media.revoke_by_id(&old);
            }
        }
        drop(registered_avatar);
        let steam = AccountView {
            provider: AccountProvider::Steam,
            status,
            account_id: connected.clone().or(local.clone()),
            display_name: (if same {
                saved.display_name.clone()
            } else {
                None
            })
            .or_else(|| {
                local_user
                    .filter(|v| Some(v.0.as_str()) == current_id)
                    .map(|v| v.1)
            }),
            avatar,
            has_custom_avatar,
            last_synced_at: if same {
                saved.last_synced_at.clone()
            } else {
                None
            },
            synced_games_count: if same { saved.synced_games_count } else { 0 },
            detail: runtime
                .last_error
                .lock()
                .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
                .clone(),
        };
        let mut data = vec![steam];
        for provider in PROVIDERS.into_iter().skip(1) {
            data.push(platform_account_view(&app, provider)?);
        }
        Ok(Read {
            rev: coordinator.snapshot().rev,
            data,
        })
    })
    .await
    .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steam_status_prefers_connected_then_local() {
        assert_eq!(account_status(true, true), AccountStatus::Connected);
        assert_eq!(account_status(true, false), AccountStatus::Connected);
        assert_eq!(account_status(false, true), AccountStatus::LocalOnly);
        assert_eq!(account_status(false, false), AccountStatus::Disconnected);
    }
}

fn token_owned(bytes: &[u8]) -> Result<Vec<SteamWebOwnedGame>, IpcError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| error(ErrorCode::Corrupt, "Steam 游戏列表无效"))?;
    let response = value
        .get("response")
        .and_then(|v| v.as_object())
        .ok_or_else(|| error(ErrorCode::Corrupt, "Steam 游戏列表无效"))?;
    let count = response
        .get("game_count")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| error(ErrorCode::Corrupt, "Steam 游戏列表无效"))?;
    let Some(games) = response.get("games").and_then(|v| v.as_array()) else {
        return if count == 0 {
            Ok(vec![])
        } else {
            Err(error(ErrorCode::Corrupt, "Steam 游戏列表无效"))
        };
    };
    if games.len() > 200_000 {
        return Err(error(ErrorCode::Corrupt, "Steam 游戏列表无效"));
    }
    Ok(games
        .iter()
        .filter_map(|g| {
            let app = g
                .get("appid")
                .and_then(|v| v.as_u64())
                .filter(|v| *v > 0 && *v <= u32::MAX as u64)?;
            let name = g
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())?;
            Some(SteamWebOwnedGame {
                app_id: app.to_string(),
                name: name.into(),
                playtime_seconds: g
                    .get("playtime_forever")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| v.checked_mul(60))
                    .filter(|v| *v <= 9_007_199_254_740_991),
                trophy_unlocked: None,
                trophy_total: None,
            })
        })
        .collect())
}
fn diagnose_steam_error(err: &shell_core::error::PortError) -> String {
    if err.code == ErrorCode::AccessDenied || err.message.contains("login required") {
        return "请点击重新扫码登录以获取 Steam 社区权限".into();
    }
    if err.message.contains("HTTP 401") || err.message.contains("HTTP 403") {
        return "Steam 登录授权失效（HTTP 401/403），请点击重新扫码登录".into();
    }
    if err.message.contains("HTTP 429") {
        return "Steam 接口请求过于频繁（HTTP 429），请稍后重试".into();
    }
    if err.message.contains("timed out") {
        return "请求超时（请检查网络连接或代理设置）".into();
    }
    if err.message.contains("connection failed") {
        return "网络连接失败（如使用代理请在网络设置配置软件代理端口）".into();
    }
    if let Some(code) = err
        .message
        .split("HTTP ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .filter(|code| code.bytes().all(|b| b.is_ascii_digit()))
    {
        return format!("Steam 接口返回异常（HTTP {code}）");
    }
    "Steam 接口请求失败，请检查网络或重新登录".into()
}

fn pick_best_diagnostic(reasons: &[String], profile_synced: bool) -> String {
    for keyword in [
        "重新扫码登录",
        "401/403",
        "429",
        "超时",
        "网络连接失败",
        "HTTP ",
    ] {
        if let Some(found) = reasons.iter().find(|r| r.contains(keyword)) {
            return if profile_synced {
                format!("Steam 个人资料已同步，云端游戏列表拉取失败：{found}")
            } else {
                format!("Steam 云端游戏列表拉取失败：{found}")
            };
        }
    }
    if let Some(first) = reasons.first() {
        return if profile_synced {
            format!("Steam 个人资料已同步，云端游戏列表拉取失败：{first}")
        } else {
            format!("Steam 云端游戏列表拉取失败：{first}")
        };
    }
    if profile_synced {
        "Steam 个人资料已同步，云端游戏列表拉取失败（请检查网络或重新扫码登录）".into()
    } else {
        "Steam 个人资料和云端游戏列表拉取失败（请检查网络或重新扫码登录）".into()
    }
}

fn sync(app: &tauri::AppHandle, generation: u64) -> Result<(), IpcError> {
    let runtime = app.state::<AccountRuntime>();
    let sync_state = app.state::<super::SyncProgressState>();
    sync_state.update_account(app, |s| {
        s.running = true;
        s.phase = Some("正在拉取 Steam 账号资料与云端游戏列表".into());
        s.current = 0;
        s.total = 0;
        s.succeeded = 0;
        s.failed = 0;
        s.current_game = None;
        s.last_error = None;
    });
    let vault = app.state::<Arc<SecretVault>>();
    let raw = vault
        .get("steam_login_secure")?
        .ok_or_else(|| error(ErrorCode::NotFound, "Steam 未登录"))?;
    let cookie =
        std::str::from_utf8(&raw).map_err(|_| error(ErrorCode::Corrupt, "Steam 会话无效"))?;
    let (id, token) = accounts::parse_steam_login_secure(cookie)
        .ok_or_else(|| error(ErrorCode::Corrupt, "Steam 会话无效"))?;
    let platform = app.state::<Arc<WinPlatform>>();
    let api = platform.ports.steam_api.as_ref();
    let mut failure_reasons: Vec<String> = Vec::new();
    let mut profile: Option<accounts::SteamProfileSummary> = None;
    let mut games: Option<Vec<SteamWebOwnedGame>> = None;
    let mut achievement_apps: Option<std::collections::BTreeSet<String>> = None;

    // 1. Primary: Steam Community games page (React SSR queryData) returns profile,
    // avatar hash, full owned games list (with Chinese titles) and achievement metadata
    // in a single reliable HTTPS request even when api.steampowered.com is unavailable.
    for attempt in 0..2 {
        match tauri::async_runtime::block_on(api.fetch_steam_games_xml(&id, cookie)) {
            Ok(bytes) => {
                if let Ok(ssr) = accounts::parse_steam_games_ssr(&bytes) {
                    if profile.is_none() {
                        profile = ssr.profile;
                    }
                    if !ssr.achievement_apps.is_empty() {
                        achievement_apps = Some(ssr.achievement_apps);
                    }
                    games = Some(ssr.games);
                    break;
                }
                if let Ok(list) = accounts::parse_steam_games_html(&bytes)
                    .or_else(|_| accounts::parse_steam_games_xml(&bytes))
                {
                    games = Some(list);
                    break;
                }
                if accounts::is_steam_login_page(&bytes) {
                    failure_reasons.push(
                        "Steam 社区页面返回登录页，请点击重新扫码登录以获取 Steam 社区权限".into(),
                    );
                    break;
                }
                failure_reasons
                    .push("Steam 社区游戏列表解析失败（请确认游戏详情可见或重新扫码登录）".into());
                break;
            }
            Err(e) => {
                if attempt == 0 && e.retryable {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    continue;
                }
                failure_reasons.push(diagnose_steam_error(&e));
                break;
            }
        }
    }

    // 2. Fallback: IPlayerService/GetOwnedGames/v1 via access_token
    if games.is_none() {
        games = match tauri::async_runtime::block_on(api.fetch_steam_owned_by_token(&id, &token)) {
            Ok(bytes) => match token_owned(&bytes) {
                Ok(list) => Some(list),
                Err(_) => {
                    failure_reasons.push("Steam Web API 返回游戏列表格式异常".into());
                    None
                }
            },
            Err(e) => {
                failure_reasons.push(diagnose_steam_error(&e));
                None
            }
        };
    }

    // 3. Fallback: store dynamicstore/userdata
    if games.is_none() {
        games = match tauri::async_runtime::block_on(
            api.fetch_steam_dynamicstore_userdata(&id, cookie),
        ) {
            Ok(bytes) => match accounts::parse_steam_dynamicstore_owned_ids(&bytes) {
                Ok(app_ids) if !app_ids.is_empty() => {
                    let known_titles: std::collections::HashMap<String, String> =
                        app.state::<AppCoordinator>().read(|state| {
                            state
                                .documents
                                .catalog
                                .facts
                                .values()
                                .filter(|f| f.platform == shell_core::ports::Platform::Steam)
                                .map(|f| (f.source_id.clone(), f.title.clone()))
                                .collect()
                        });
                    Some(
                        app_ids
                            .into_iter()
                            .map(|app_id| {
                                let name = known_titles
                                    .get(&app_id)
                                    .cloned()
                                    .unwrap_or_else(|| format!("Steam App {app_id}"));
                                SteamWebOwnedGame {
                                    app_id,
                                    name,
                                    playtime_seconds: None,
                                    trophy_unlocked: None,
                                    trophy_total: None,
                                }
                            })
                            .collect(),
                    )
                }
                Ok(_) => {
                    failure_reasons
                        .push("Steam 商店会话未返回已拥有游戏，请点击重新扫码登录".into());
                    None
                }
                Err(_) => {
                    failure_reasons.push("Steam 商店动态数据解析失败".into());
                    None
                }
            },
            Err(e) => {
                failure_reasons.push(diagnose_steam_error(&e));
                None
            }
        };
    }

    // 4. Profile fallback via /?xml=1 if SSR didn't include persona/avatar
    if profile.is_none() {
        match tauri::async_runtime::block_on(api.fetch_steam_profile_xml(&id, cookie)) {
            Ok(bytes) => profile = accounts::parse_steam_profile_xml(&bytes),
            Err(e) => failure_reasons.push(diagnose_steam_error(&e)),
        }
    }
    let profile_synced = profile.is_some();
    let avatar = profile
        .as_ref()
        .filter(|p| !p.avatar_url.is_empty())
        .and_then(|profile| {
            tauri::async_runtime::block_on(api.fetch_avatar(&id, &profile.avatar_url)).ok()
        });
    let local_name = local_account(&platform, Some(&id))
        .ok()
        .flatten()
        .map(|v| v.1);
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    if runtime.generation.load(Ordering::SeqCst) != generation
        || vault.get("steam_login_secure")?.as_deref() != Some(raw.as_slice())
        || app.state::<AppCoordinator>().read(|state| {
            state.documents.settings.credentials.steam_id64.as_deref() != Some(id.as_str())
        })
    {
        return Err(error(ErrorCode::StaleSession, "Steam 账号已变更"));
    }
    let paths = app.state::<CommandPaths>();
    let fs = platform.ports.storage.as_ref();
    let store = AccountStore::new(fs, &paths.data_root);
    let previous = store
        .get(AccountProvider::Steam)?
        .filter(|state| state.account_id.as_deref() == Some(&id))
        .unwrap_or_default();
    if let Some(games) = &games {
        let games_bytes = serde_json::to_vec(games)
            .map_err(|_| error(ErrorCode::Io, "无法序列化 Steam 游戏列表"))?;
        if games_bytes.len() > 8 * 1024 * 1024 {
            return Err(error(ErrorCode::InvalidArgument, "Steam 游戏列表过大"));
        }
        fs.replace_synced_atomic(
            &paths
                .data_root
                .join("accounts")
                .join(format!("steam_{id}_games.json")),
            &games_bytes,
        )?;
    }
    let mut state = AccountState {
        account_id: Some(id.clone()),
        display_name: profile
            .map(|p| p.display_name)
            .or(local_name)
            .or(previous.display_name),
        avatar_file: avatar.map(|a| a.canonical_path).or(previous.avatar_file),
        last_synced_at: previous.last_synced_at,
        synced_games_count: games
            .as_ref()
            .map_or(previous.synced_games_count, |games| games.len() as u64),
    };
    save_account(app, AccountProvider::Steam, state.clone())?;
    drop(_guard);
    if games.is_some() {
        super::library::refresh_account_library(app)?;
    }
    event(&app.state::<AppCoordinator>())?;

    let Some(games) = games else {
        let reason = pick_best_diagnostic(&failure_reasons, profile_synced);
        *runtime
            .last_error
            .lock()
            .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = Some(reason.clone());
        sync_state.update_account(app, |s| {
            s.running = other_sync_running(app, AccountProvider::Steam);
            s.phase = Some("同步失败".into());
            s.current_game = None;
            s.last_error = Some(reason);
        });
        event(&app.state::<AppCoordinator>())?;
        return Ok(());
    };
    let installed_apps: std::collections::BTreeSet<String> =
        app.state::<AppCoordinator>().read(|s| {
            s.documents
                .catalog
                .facts
                .values()
                .filter(|f| f.platform == shell_core::ports::Platform::Steam && f.installed)
                .map(|f| f.source_id.clone())
                .collect()
        });
    // Sync detailed per-achievement lists for locally installed Steam games AND any
    // uninstalled cloud game with unlocked achievements whose cache is missing or
    // out of sync with Steam SSR counts (repairs poisoned 0-unlock caches and fills
    // the Trophy Cabinet without refetching already-accurate caches).
    let trophy_targets: Vec<(SteamWebOwnedGame, bool)> = games
        .into_iter()
        .filter_map(|g| {
            let installed = installed_apps.contains(&g.app_id);
            let expected_unlocked = g.trophy_unlocked.unwrap_or(0);
            if !installed && expected_unlocked == 0 {
                return None;
            }
            if !achievement_apps
                .as_ref()
                .is_none_or(|set| set.contains(&g.app_id))
            {
                return None;
            }
            let cache_path = paths
                .data_root
                .join("trophies")
                .join(&id)
                .join(format!("{}.json", g.app_id));
            let cached_counts = shell_core::storage_io::load_document::<shell_core::trophies::TrophyCache>(
                fs,
                &cache_path,
                1,
            )
            .ok()
            .and_then(|doc| match doc {
                shell_core::storage_io::LoadedDocument::Loaded { value, .. }
                    if value.steam_id64 == id && value.app_id == g.app_id =>
                {
                    Some((
                        value.items.iter().filter(|i| i.unlocked).count() as u64,
                        value.items.len() as u64,
                    ))
                }
                _ => None,
            });
            let mismatched = match (cached_counts, g.trophy_unlocked) {
                (Some((cached_unl, cached_tot)), Some(ssr_unl)) => {
                    cached_tot == 0 || cached_unl != ssr_unl
                }
                (Some((_, cached_tot)), None) => cached_tot == 0,
                (None, _) => true,
            };
            if !installed && !mismatched {
                return None;
            }
            Some((g, mismatched))
        })
        .collect();
    let total = trophy_targets.len() as u32;
    sync_state.update_account(app, |s| {
        s.running = true;
        s.phase = Some("正在同步 Steam 游戏成就".into());
        s.current = 0;
        s.total = total;
        s.succeeded = 0;
        s.failed = 0;
        s.current_game = None;
        s.last_error = None;
    });
    let next = std::sync::atomic::AtomicUsize::new(0);
    let session_fs = SessionStorage {
        fs,
        runtime: runtime.provider(AccountProvider::Steam),
        generation,
        vault: &vault,
        raw: &raw,
    };
    let completed = AtomicU64::new(0);
    let succeeded = AtomicU64::new(0);
    let failures = AtomicU64::new(0);
    let auth_denied = std::sync::atomic::AtomicBool::new(false);
    let steam_root = platform.ports.registry.steam_install_root()?;
    let credentials = shell_core::ports::SteamCredentials {
        steam_id64: id.clone(),
        api_key: String::new(),
    };
    std::thread::scope(|scope| {
        for _ in 0..trophy_targets.len().min(2) {
            scope.spawn(|| loop {
                if runtime.generation.load(Ordering::SeqCst) != generation
                    || auth_denied.load(Ordering::Relaxed)
                {
                    break;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some((game, force_refresh)) = trophy_targets.get(index) else {
                    break;
                };
                let game_id = shell_core::ids::GameId(format!("steam:{}", game.app_id));
                let trophies = app.state::<super::trophies::TrophyRuntime>();
                let mut res = tauri::async_runtime::block_on(
                    trophies.0.get_game_with_session_expected(
                        &session_fs,
                        api,
                        platform.ports.clock.as_ref(),
                        &paths.data_root,
                        steam_root.as_deref(),
                        &credentials,
                        &game_id,
                        *force_refresh,
                        Some(cookie),
                        game.trophy_unlocked,
                    ),
                );
                for backoff_ms in [1500u64, 3000u64] {
                    match res {
                        Err(ref err)
                            if err.retryable
                                && runtime.generation.load(Ordering::SeqCst) == generation =>
                        {
                            std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                            res = tauri::async_runtime::block_on(
                                trophies.0.get_game_with_session_expected(
                                    &session_fs,
                                    api,
                                    platform.ports.clock.as_ref(),
                                    &paths.data_root,
                                    steam_root.as_deref(),
                                    &credentials,
                                    &game_id,
                                    *force_refresh,
                                    Some(cookie),
                                    game.trophy_unlocked,
                                ),
                            );
                        }
                        _ => break,
                    }
                }
                // Games without Steam achievements (NotFound) are normal, not sync failures.
                let ok = match res {
                    Ok((ref set, _))
                        if set.stale
                            && game.trophy_unlocked.is_some_and(|n| n > 0)
                            && set.cache.items.iter().all(|i| !i.unlocked) =>
                    {
                        auth_denied.store(true, Ordering::Relaxed);
                        false
                    }
                    Ok(_) => true,
                    Err(ref err) if err.code == ErrorCode::NotFound => true,
                    Err(ref err) if err.code == ErrorCode::AccessDenied => {
                        auth_denied.store(true, Ordering::Relaxed);
                        false
                    }
                    Err(_) => false,
                };
                if ok {
                    succeeded.fetch_add(1, Ordering::Relaxed);
                } else {
                    failures.fetch_add(1, Ordering::Relaxed);
                }
                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                let ok_count = succeeded.load(Ordering::Relaxed) as u32;
                let fail_count = failures.load(Ordering::Relaxed) as u32;
                sync_state.update_account(app, |s| {
                    s.current = done as u32;
                    s.succeeded = ok_count;
                    s.failed = fail_count;
                    s.current_game = Some(game.name.clone());
                });
                std::thread::sleep(std::time::Duration::from_millis(250));
            });
        }
    });
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    if runtime.generation.load(Ordering::SeqCst) != generation
        || vault.get("steam_login_secure")?.as_deref() != Some(raw.as_slice())
        || app
            .state::<AppCoordinator>()
            .read(|s| s.documents.settings.credentials.steam_id64.as_deref() != Some(id.as_str()))
    {
        return Err(error(ErrorCode::StaleSession, "Steam 账号已变更"));
    }
    state.last_synced_at = Some(chrono::Utc::now().to_rfc3339());
    save_account(app, AccountProvider::Steam, state)?;
    let fail_count = failures.load(Ordering::Relaxed);
    let ok_count = succeeded.load(Ordering::Relaxed);
    let partial_err = if auth_denied.load(Ordering::Relaxed) {
        Some("Steam 成就权限不足或登录已过期，请重新扫码登录并在 Steam 隐私中公开游戏详情".into())
    } else {
        (fail_count != 0).then(|| format!("部分 Steam 游戏的成就未能同步（{fail_count}/{total}）"))
    };
    *runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = partial_err.clone();
    drop(_guard);
    super::library::refresh_account_library(app)?;
    sync_state.update_account(app, |s| {
        s.running = other_sync_running(app, AccountProvider::Steam);
        s.phase = Some("同步完成".into());
        s.current = total;
        s.total = total;
        s.succeeded = ok_count as u32;
        s.failed = fail_count as u32;
        s.current_game = None;
        s.last_error = partial_err;
    });
    app.state::<AppCoordinator>().commit(
        |_| Ok(true),
        |_| Ok(()),
        vec![InvalidatedDomain::Accounts, InvalidatedDomain::Trophies],
    )?;
    Ok(())
}
fn spawn_sync(app: tauri::AppHandle, generation: u64) -> Result<(), IpcError> {
    spawn_provider_sync(app, AccountProvider::Steam, generation)
}

fn platform_diagnostic(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::AccessDenied => "平台授权已失效或无权访问，请重新登录",
        ErrorCode::Corrupt => "平台返回的数据无效，请稍后重试",
        ErrorCode::NotFound => "该平台暂无可用成就数据",
        ErrorCode::StaleSession => "账号已变更，请重新同步",
        _ => "平台请求失败，请检查网络或重新登录",
    }
}
fn platform_account_view(
    app: &tauri::AppHandle,
    provider: AccountProvider,
) -> Result<AccountView, IpcError> {
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let saved = AccountStore::new(platform.ports.storage.as_ref(), &paths.data_root)
        .get(provider)?
        .unwrap_or_default();
    let connected = app.state::<Arc<SecretVault>>().has(secret_key(provider))?;
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let detail = runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
        .clone();
    let avatar = saved.avatar_file.as_deref().and_then(|path| {
        let fs = platform.ports.storage.as_ref();
        let root = fs
            .canonicalize(&paths.data_root.join("cache/avatars"))
            .ok()?;
        let path = fs.canonicalize(path).ok()?;
        if !root.starts_with(fs.canonicalize(&paths.data_root).ok()?) || !path.starts_with(&root) {
            return None;
        }
        let mime = match path.extension()?.to_str()? {
            "png" => "image/png",
            "jpg" => "image/jpeg",
            "webp" => "image/webp",
            _ => return None,
        };
        let mut registered = runtime.avatar.lock().ok()?;
        if let Some((cached, url)) = registered.as_ref() {
            if cached == &path {
                return Some(url.clone());
            }
        }
        let url = app
            .state::<Arc<MediaRegistry>>()
            .register(AssetDescriptor {
                canonical_path: path.clone(),
                allowed_root: root,
                kind: AssetKind::TrophyIcon,
                mime: mime.into(),
            })
            .ok()?;
        if let Some((_, old)) = registered.replace((path, url.clone())) {
            let _ = app.state::<Arc<MediaRegistry>>().revoke_by_id(&old);
        }
        Some(url)
    });
    Ok(project_platform_account(
        provider, connected, saved, avatar, detail,
    ))
}
fn project_platform_account(
    provider: AccountProvider,
    connected: bool,
    saved: AccountState,
    avatar: Option<String>,
    detail: Option<String>,
) -> AccountView {
    AccountView {
        provider,
        status: account_status(connected, false),
        account_id: saved.account_id,
        display_name: saved.display_name,
        avatar,
        has_custom_avatar: false,
        last_synced_at: saved.last_synced_at,
        synced_games_count: saved.synced_games_count,
        detail,
    }
}
pub(crate) fn platform_games_path(
    root: &std::path::Path,
    provider: AccountProvider,
    account: &str,
) -> Result<std::path::PathBuf, IpcError> {
    shell_core::trophies::platform_cache_path(
        root,
        provider,
        account,
        &format!("{}:identity", shell_core::trophies::provider_key(provider)),
    )?;
    let key = shell_core::trophies::provider_key(provider);
    Ok(root.join("accounts").join(format!(
        "{key}_{account}_{}.json",
        if provider == AccountProvider::Psn {
            "titles"
        } else {
            "games"
        }
    )))
}
pub(crate) fn read_platform_games(
    fs: &dyn shell_core::ports::StorageFs,
    root: &std::path::Path,
    provider: AccountProvider,
    account: &str,
) -> Result<Vec<serde_json::Value>, IpcError> {
    match fs.read_limited(
        &platform_games_path(root, provider, account)?,
        8 * 1024 * 1024,
    ) {
        Ok(raw) => serde_json::from_slice::<Vec<serde_json::Value>>(&raw)
            .map_err(|_| error(ErrorCode::Corrupt, "平台游戏缓存无效")),
        Err(e) if e.code == ErrorCode::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}
fn ensure_current(
    runtime: &ProviderRuntime,
    generation: u64,
    vault: &SecretVault,
    provider: AccountProvider,
    raw: &[u8],
) -> Result<(), IpcError> {
    if runtime.generation.load(Ordering::SeqCst) != generation
        || vault.get(secret_key(provider))?.as_deref() != Some(raw)
    {
        return Err(error(ErrorCode::StaleSession, "账号已变更"));
    }
    Ok(())
}
// Caller holds this provider's gate so revocation and cache writes are ordered.
fn revoke_provider(
    runtime: &ProviderRuntime,
    vault: &SecretVault,
    provider: AccountProvider,
) -> Result<(), IpcError> {
    runtime.generation.fetch_add(1, Ordering::SeqCst);
    vault.remove(secret_key(provider))?;
    *runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = None;
    runtime
        .sync_work
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
        .pending = None;
    Ok(())
}
struct SessionStorage<'a> {
    fs: &'a dyn shell_core::ports::StorageFs,
    runtime: &'a ProviderRuntime,
    generation: u64,
    vault: &'a SecretVault,
    raw: &'a [u8],
}
impl SessionStorage<'_> {
    fn write<T>(&self, write: impl FnOnce() -> Result<T, CoreError>) -> Result<T, CoreError> {
        let _guard = self
            .runtime
            .gate
            .lock()
            .map_err(|_| CoreError::new(ErrorCode::Io, "Account state unavailable", false))?;
        ensure_current(
            self.runtime,
            self.generation,
            self.vault,
            AccountProvider::Steam,
            self.raw,
        )
        .map_err(|_| CoreError::new(ErrorCode::StaleSession, "Account changed", true))?;
        write()
    }
}
impl shell_core::ports::StorageFs for SessionStorage<'_> {
    fn read_limited(&self, path: &std::path::Path, limit: usize) -> Result<Vec<u8>, CoreError> {
        self.fs.read_limited(path, limit)
    }
    fn list_dir(
        &self,
        path: &std::path::Path,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<shell_core::ports::DirectoryPage, CoreError> {
        self.fs.list_dir(path, cursor, limit)
    }
    fn canonicalize(&self, path: &std::path::Path) -> Result<std::path::PathBuf, CoreError> {
        self.fs.canonicalize(path)
    }
    fn replace_synced_atomic(&self, path: &std::path::Path, bytes: &[u8]) -> Result<(), CoreError> {
        self.write(|| self.fs.replace_synced_atomic(path, bytes))
    }
    fn rename_same_volume(
        &self,
        from: &std::path::Path,
        to: &std::path::Path,
    ) -> Result<(), CoreError> {
        self.write(|| self.fs.rename_same_volume(from, to))
    }
    fn remove_file(&self, path: &std::path::Path) -> Result<(), CoreError> {
        self.write(|| self.fs.remove_file(path))
    }
    fn watch(
        &self,
        paths: &[std::path::PathBuf],
        sink: shell_core::ports::EventSink<shell_core::ports::FileChange>,
    ) -> Result<Box<dyn shell_core::ports::Subscription>, CoreError> {
        self.fs.watch(paths, sink)
    }
    fn open_media(
        &self,
        asset: &AssetDescriptor,
    ) -> Result<Box<dyn shell_core::ports::VerifiedMediaFile>, CoreError> {
        self.fs.open_media(asset)
    }
}
fn sync_platform(
    app: &tauri::AppHandle,
    provider: AccountProvider,
    generation: u64,
) -> Result<(), IpcError> {
    use shell_win::platform_accounts::PlatformAccountClient;
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let vault = app.state::<Arc<SecretVault>>();
    let raw = vault
        .get(secret_key(provider))?
        .ok_or_else(|| error(ErrorCode::NotFound, "平台账号未登录"))?;
    let session: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?;
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let fs = platform.ports.storage.as_ref();
    let progress = app.state::<super::SyncProgressState>();
    progress.update_account(app, |s| {
        s.running = true;
        s.phase = Some(format!(
            "正在同步 {} 账号",
            shell_core::trophies::provider_key(provider)
        ));
        s.current = 0;
        s.total = 0;
        s.succeeded = 0;
        s.failed = 0;
        s.last_error = None;
    });
    let client = PlatformAccountClient::new()?;
    let session = tauri::async_runtime::block_on(client.renew(provider, &session))?;
    let cached = if provider == AccountProvider::Epic {
        if let Some(account) = session["account_id"].as_str() {
            read_platform_games(fs, &paths.data_root, provider, account)?
        } else {
            vec![]
        }
    } else {
        vec![]
    };
    let library = tauri::async_runtime::block_on(client.library(provider, &session, &cached))?;
    let avatar = library.avatar_url.as_deref().and_then(|url| {
        tauri::async_runtime::block_on(client.image(fs, &paths.data_root, url, true)).ok()
    });
    let session_raw =
        serde_json::to_vec(&session).map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?;
    {
        let _guard = runtime
            .gate
            .lock()
            .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
        ensure_current(runtime, generation, &vault, provider, &raw)?;
        let games = serde_json::to_vec(&library.games)
            .map_err(|_| error(ErrorCode::Corrupt, "平台游戏缓存无效"))?;
        if games.len() > 8 * 1024 * 1024 {
            return Err(error(ErrorCode::Corrupt, "平台游戏缓存过大"));
        }
        fs.replace_synced_atomic(
            &platform_games_path(&paths.data_root, provider, &library.account_id)?,
            &games,
        )?;
        vault.set(secret_key(provider), &session_raw)?;
        save_account(
            app,
            provider,
            AccountState {
                account_id: Some(library.account_id.clone()),
                display_name: Some(library.display_name),
                avatar_file: avatar.map(|a| a.canonical_path),
                last_synced_at: None,
                synced_games_count: library.games.len() as u64,
            },
        )?;
    }
    account_event(&app.state::<AppCoordinator>(), provider)?;
    if matches!(provider, AccountProvider::Epic | AccountProvider::Xbox) {
        super::library::refresh_account_library(app)?;
    }
    let mut succeeded = 0;
    let mut failed = 0;
    for (index, game) in library.games.iter().enumerate() {
        if runtime.generation.load(Ordering::SeqCst) != generation {
            return Err(error(ErrorCode::StaleSession, "账号已变更"));
        }
        let mut result = tauri::async_runtime::block_on(client.trophies(
            provider,
            &session,
            &library.account_id,
            game,
        ));
        if matches!(result, Err(ref err) if err.retryable)
            && runtime.generation.load(Ordering::SeqCst) == generation
        {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            result = tauri::async_runtime::block_on(client.trophies(
                provider,
                &session,
                &library.account_id,
                game,
            ));
        }
        match result {
            Ok(cache) => {
                let _guard = runtime
                    .gate
                    .lock()
                    .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
                ensure_current(runtime, generation, &vault, provider, &session_raw)?;
                shell_core::trophies::save_platform_cache(fs, &paths.data_root, &cache)?;
                succeeded += 1;
            }
            // Games without online achievements (NotFound) are normal, not sync failures.
            Err(ref err) if err.code == ErrorCode::NotFound => succeeded += 1,
            Err(_) => failed += 1,
        }
        progress.update_account(app, |s| {
            s.current = (index + 1) as u32;
            s.total = library.games.len() as u32;
            s.succeeded = succeeded;
            s.failed = failed;
            s.current_game = game["title"].as_str().map(str::to_owned);
        });
    }
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    ensure_current(runtime, generation, &vault, provider, &session_raw)?;
    let detail = (failed > 0)
        .then(|| format!("云端游戏库已同步；{failed} 款游戏的在线成就不可用，保留已有离线缓存"));
    *runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = detail.clone();
    let mut saved = AccountStore::new(fs, &paths.data_root)
        .get(provider)?
        .unwrap_or_default();
    saved.last_synced_at = Some(chrono::Utc::now().to_rfc3339());
    save_account(app, provider, saved)?;
    progress.update_account(app, |s| {
        s.running = other_sync_running(app, provider);
        s.phase = Some("同步完成".into());
        s.current_game = None;
        s.last_error = detail;
    });
    account_event(&app.state::<AppCoordinator>(), provider)?;
    Ok(())
}
fn platform_sync_command(
    app: tauri::AppHandle,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    if !app.state::<Arc<SecretVault>>().has(secret_key(provider))? {
        return Err(error(ErrorCode::NotFound, "平台账号未登录"));
    }
    let generation = app
        .state::<AccountRuntime>()
        .provider(provider)
        .generation
        .load(Ordering::SeqCst);
    let commit = event(&app.state::<AppCoordinator>())?;
    spawn_provider_sync(app, provider, generation)?;
    Ok(commit)
}
fn platform_disconnect(
    app: &tauri::AppHandle,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    revoke_provider(runtime, &app.state::<Arc<SecretVault>>(), provider)?;
    update_revoked_progress(app, provider);
    if let Some(auth) = app.get_webview_window(&format!(
        "{}-auth",
        shell_core::trophies::provider_key(provider)
    )) {
        let _ = auth.clear_all_browsing_data();
        let _ = auth.close();
    }
    // Retain the recorded identity for offline trophies; connection truth is solely DPAPI.
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let saved = AccountStore::new(platform.ports.storage.as_ref(), &paths.data_root)
        .get(provider)?
        .unwrap_or_default();
    save_account(app, provider, saved)?;
    account_event(&app.state::<AppCoordinator>(), provider)?;
    drop(_guard);
    if matches!(provider, AccountProvider::Epic | AccountProvider::Xbox) {
        super::library::refresh_account_library(app)?;
    }
    Ok(Commit {
        rev: app.state::<AppCoordinator>().snapshot().rev,
    })
}
pub(crate) fn refresh_platform_trophies(
    app: &tauri::AppHandle,
    provider: AccountProvider,
    account: &str,
    game_id: &str,
) -> Result<shell_core::trophies::PlatformTrophyCache, IpcError> {
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let generation = runtime.generation.load(Ordering::SeqCst);
    let vault = app.state::<Arc<SecretVault>>();
    let raw = vault
        .get(secret_key(provider))?
        .ok_or_else(|| error(ErrorCode::NotFound, "平台账号未登录"))?;
    let session: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?;
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let fs = platform.ports.storage.as_ref();
    let source_id = game_id
        .split_once(':')
        .map(|(_, id)| id)
        .ok_or_else(|| error(ErrorCode::InvalidArgument, "游戏ID无效"))?;
    let game = read_platform_games(fs, &paths.data_root, provider, account)?
        .into_iter()
        .find(|g| g["source_id"] == source_id)
        .ok_or_else(|| error(ErrorCode::NotFound, "平台游戏缓存不存在"))?;
    let client = shell_win::platform_accounts::PlatformAccountClient::new()?;
    let session = tauri::async_runtime::block_on(client.renew(provider, &session))?;
    let cache =
        tauri::async_runtime::block_on(client.trophies(provider, &session, account, &game))?;
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    ensure_current(runtime, generation, &vault, provider, &raw)?;
    if AccountStore::new(fs, &paths.data_root)
        .get(provider)?
        .and_then(|s| s.account_id)
        .as_deref()
        != Some(account)
    {
        return Err(error(ErrorCode::StaleSession, "账号已变更"));
    }
    shell_core::trophies::save_platform_cache(fs, &paths.data_root, &cache)?;
    vault.set(
        secret_key(provider),
        &serde_json::to_vec(&session).map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?,
    )?;
    account_event(&app.state::<AppCoordinator>(), provider)?;
    Ok(cache)
}
fn platform_auth_navigation(provider: AccountProvider, url: &tauri::Url) -> bool {
    match provider {
        AccountProvider::Psn => crate::trusted_psn_auth_navigation(url),
        AccountProvider::Xbox => crate::trusted_xbox_auth_navigation(url),
        AccountProvider::Epic => crate::trusted_epic_auth_navigation(url),
        AccountProvider::Steam => crate::trusted_steam_auth_navigation(url),
    }
}
fn auth_result_page(provider: AccountProvider, url: &tauri::Url) -> bool {
    platform_auth_navigation(provider, url)
        && match provider {
            AccountProvider::Psn => {
                url.host_str() == Some("ca.account.sony.com") && url.path() == "/api/v1/ssocookie"
            }
            AccountProvider::Xbox => {
                url.host_str() == Some("login.live.com") && url.path() == "/oauth20_desktop.srf"
            }
            AccountProvider::Epic => {
                matches!(url.host_str(), Some("www.epicgames.com" | "epicgames.com"))
                    && url.path() == "/id/api/redirect"
            }
            _ => false,
        }
}
fn save_platform_login(
    runtime: &ProviderRuntime,
    generation: u64,
    window_open: bool,
    vault: &SecretVault,
    provider: AccountProvider,
    session: &[u8],
) -> Result<(), IpcError> {
    if runtime.generation.load(Ordering::SeqCst) != generation || !window_open {
        return Err(error(ErrorCode::StaleSession, "账号已变更或登录已取消"));
    }
    vault.set(secret_key(provider), session)?;
    Ok(())
}
fn platform_begin_login(
    app: &tauri::AppHandle,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    use sha2::{Digest, Sha256};
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    let label = format!("{}-auth", shell_core::trophies::provider_key(provider));
    if let Some(auth) = app.get_webview_window(&label) {
        auth.set_focus()
            .map_err(|_| error(ErrorCode::Io, "无法显示登录窗口"))?;
        return Ok(Commit {
            rev: app.state::<AppCoordinator>().snapshot().rev,
        });
    }
    let generation = runtime.generation.fetch_add(1, Ordering::SeqCst) + 1;
    *runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = None;
    let url=match provider {
        AccountProvider::Psn=>"https://web.np.playstation.com/api/session/v1/signin?redirect_uri=https%3A%2F%2Fwww.playstation.com%2F",
        AccountProvider::Xbox=>"https://login.live.com/oauth20_authorize.srf?client_id=000000004C12AE6F&redirect_uri=https://login.live.com/oauth20_desktop.srf&scope=service::user.auth.xboxlive.com::MBI_SSL&display=touch&response_type=token&locale=en",
        AccountProvider::Epic=>"https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode",
        _=>return Err(error(ErrorCode::InvalidArgument,"平台无效")),
    }.parse().map_err(|_|error(ErrorCode::InvalidArgument,"登录地址无效"))?;
    let proxy = shell_win::steam_http::effective_proxy()?;
    let proxy_hash = Sha256::digest(proxy.0.as_deref().unwrap_or("direct").as_bytes());
    let suffix: String = proxy_hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(format!(
            "登录 {} 账号",
            shell_core::trophies::provider_key(provider)
        ))
        .inner_size(520.0, 740.0)
        .center()
        .always_on_top(true)
        .incognito(true)
        .on_navigation(move |url| platform_auth_navigation(provider, url))
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .data_directory(
            app.state::<CommandPaths>()
                .data_root
                .join(format!("accounts/{label}-webview-{suffix}")),
        );
    if let Some(proxy) = proxy.0 {
        builder = builder.proxy_url(
            proxy
                .parse()
                .map_err(|_| error(ErrorCode::InvalidArgument, "代理配置无效"))?,
        );
    } else {
        builder = builder.additional_browser_args(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --no-proxy-server",
        );
    }
    let auth = builder
        .build()
        .map_err(|_| error(ErrorCode::Io, "无法打开平台登录页面"))?;
    drop(guard);
    let worker = app.clone();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
        let mut psn_redirected_to_sso = false;
        loop {
            let runtimes = worker.state::<AccountRuntime>();
            let runtime = runtimes.provider(provider);
            if runtime.generation.load(Ordering::SeqCst) != generation
                || worker.get_webview_window(&label).is_none()
            {
                break;
            }
            if std::time::Instant::now() >= deadline {
                if let Ok(mut last) = runtime.last_error.lock() {
                    *last = Some("登录等待超时，请重试".into());
                }
                let _ = auth.clear_all_browsing_data();
                let _ = auth.close();
                let _ = event(&worker.state::<AppCoordinator>());
                break;
            }
            // Never replay WebView cookies through reqwest before sign-in completes:
            // replaying Akamai _abck cookies from a non-browser TLS fingerprint poisons
            // the session and causes ca.account.sony.com POST /api/v1/ssocookie to 403.
            if provider == AccountProvider::Psn
                && !psn_redirected_to_sso
                && auth.url().ok().is_some_and(|u| {
                    matches!(
                        u.host_str(),
                        Some("www.playstation.com" | "my.playstation.com")
                    ) && !u.path().contains("/support")
                        && !u.path().contains("/legal")
                })
            {
                let sony: tauri::Url = "https://ca.account.sony.com/api/v1/ssocookie"
                    .parse()
                    .expect("constant URL");
                psn_redirected_to_sso = true;
                let _ = auth.navigate(sony);
            }
            let result=auth.url().ok().filter(|url|auth_result_page(provider,url)).and_then(|url| {
                if provider==AccountProvider::Xbox {return Some(url.to_string());}
                let (send,receive)=std::sync::mpsc::sync_channel(1);
                let script=if provider==AccountProvider::Psn {"location.origin==='https://ca.account.sony.com'&&location.pathname==='/api/v1/ssocookie'?document.body.innerText:null"} else {"['https://www.epicgames.com','https://epicgames.com'].includes(location.origin)&&location.pathname==='/id/api/redirect'?document.body.innerText:null"};
                auth.eval_with_callback(script,move |raw|{let _=send.try_send(raw);}).ok()?;
                let raw=receive.recv_timeout(std::time::Duration::from_secs(2)).ok()?;
                let text:Option<String>=serde_json::from_str(&raw).ok()?;
                text.filter(|s|s.len()<=8*1024*1024)
            });
            let parsed = result.and_then(|s| match provider {
                AccountProvider::Psn => accounts::parse_psn_npsso_json(s.as_bytes()).ok(),
                AccountProvider::Epic => accounts::parse_epic_redirect_code(s.as_bytes())
                    .ok()
                    .map(|code| serde_json::json!({"authorizationCode":code}).to_string()),
                AccountProvider::Xbox => accounts::parse_xbox_redirect_fragment(s.as_bytes())
                    .ok()
                    .map(|_| s),
                _ => None,
            });
            if let Some(input) = parsed {
                let outcome = (|| -> Result<(), IpcError> {
                    let client = shell_win::platform_accounts::PlatformAccountClient::new()?;
                    let session = tauri::async_runtime::block_on(client.login(provider, &input))?;
                    let _guard = runtime
                        .gate
                        .lock()
                        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
                    save_platform_login(
                        runtime,
                        generation,
                        worker.get_webview_window(&label).is_some(),
                        &worker.state::<Arc<SecretVault>>(),
                        provider,
                        &serde_json::to_vec(&session)
                            .map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?,
                    )?;
                    Ok(())
                })();
                let _ = auth.clear_all_browsing_data();
                let _ = auth.close();
                if let Err(err) = outcome {
                    if err.code != ErrorCode::StaleSession
                        && runtime.generation.load(Ordering::SeqCst) == generation
                    {
                        if let Ok(mut last) = runtime.last_error.lock() {
                            *last = Some(platform_diagnostic(err.code).into());
                        }
                    }
                } else {
                    let _ = spawn_provider_sync(worker.clone(), provider, generation);
                }
                let _ = event(&worker.state::<AppCoordinator>());
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
    });
    event(&app.state::<AppCoordinator>())
}
fn spawn_provider_sync(
    app: tauri::AppHandle,
    provider: AccountProvider,
    generation: u64,
) -> Result<(), IpcError> {
    let runtimes = app.state::<AccountRuntime>();
    let runtime = runtimes.provider(provider);
    let mut work = runtime
        .sync_work
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    work.pending = Some(generation);
    if work.running {
        return Ok(());
    }
    work.running = true;
    drop(work);
    std::thread::spawn(move || loop {
        let runtimes = app.state::<AccountRuntime>();
        let runtime = runtimes.provider(provider);
        let generation = {
            let Ok(mut work) = runtime.sync_work.lock() else {
                break;
            };
            match work.pending.take() {
                Some(generation) => {
                    work.active = Some(generation);
                    generation
                }
                None => {
                    work.running = false;
                    work.active = None;
                    drop(work);
                    let running = other_sync_running(&app, provider);
                    app.state::<super::SyncProgressState>()
                        .update_account(&app, |s| s.running = running);
                    break;
                }
            }
        };
        let result = if provider == AccountProvider::Steam {
            sync(&app, generation)
        } else {
            sync_platform(&app, provider, generation)
        };
        if let Err(err) = result {
            if runtime.generation.load(Ordering::SeqCst) == generation {
                let message = if provider != AccountProvider::Steam {
                    platform_diagnostic(err.code).to_owned()
                } else if err.message.trim().is_empty() {
                    "Steam 同步失败，请检查登录状态与网络".to_string()
                } else {
                    err.message.clone()
                };
                if let Ok(mut last_error) = runtime.last_error.lock() {
                    *last_error = Some(message.clone());
                }
                app.state::<super::SyncProgressState>()
                    .update_account(&app, |s| {
                        s.running = other_sync_running(&app, provider);
                        s.phase = Some("同步失败".into());
                        s.current_game = None;
                        s.last_error = Some(message.clone());
                    });
                let _ = app.emit(
                    "accounts:sync_failed",
                    serde_json::json!({"provider":provider,"message":message}),
                );
                let _ = event(&app.state::<AppCoordinator>());
            }
        }
    });
    Ok(())
}

pub(crate) fn start_automatic_sync(app: tauri::AppHandle) {
    // Run connected providers sequentially on startup so each platform reports clear
    // progress and per-provider diagnostics without clobbering SyncProgressState.
    std::thread::spawn(move || {
        for provider in PROVIDERS {
            if !app
                .state::<Arc<SecretVault>>()
                .has(secret_key(provider))
                .unwrap_or(false)
            {
                continue;
            }
            let runtime = app.state::<AccountRuntime>();
            let prov_rt = runtime.provider(provider);
            let generation = prov_rt.generation.load(Ordering::SeqCst);
            {
                let Ok(mut work) = prov_rt.sync_work.lock() else {
                    continue;
                };
                if work.running || work.pending.is_some() {
                    continue;
                }
                work.running = true;
                work.active = Some(generation);
            }
            let result = if provider == AccountProvider::Steam {
                sync(&app, generation)
            } else {
                sync_platform(&app, provider, generation)
            };
            if let Err(err) = result {
                if prov_rt.generation.load(Ordering::SeqCst) == generation {
                    let message = if provider != AccountProvider::Steam {
                        platform_diagnostic(err.code).to_owned()
                    } else if err.message.trim().is_empty() {
                        "Steam 同步失败，请检查登录状态与网络".to_string()
                    } else {
                        err.message.clone()
                    };
                    if let Ok(mut last_error) = prov_rt.last_error.lock() {
                        *last_error = Some(message.clone());
                    }
                    app.state::<super::SyncProgressState>()
                        .update_account(&app, |s| {
                            s.running = other_sync_running(&app, provider);
                            s.phase = Some("同步失败".into());
                            s.current_game = None;
                            s.last_error = Some(message.clone());
                        });
                    let _ = app.emit(
                        "accounts:sync_failed",
                        serde_json::json!({"provider":provider,"message":message}),
                    );
                    let _ = event(&app.state::<AppCoordinator>());
                }
            }
            let pending = if let Ok(mut work) = prov_rt.sync_work.lock() {
                work.running = false;
                work.active = None;
                work.pending.take()
            } else {
                None
            };
            if let Some(next_gen) = pending {
                let _ = spawn_provider_sync(app.clone(), provider, next_gen);
            }
        }
        let any_running = PROVIDERS.iter().any(|p| {
            app.state::<AccountRuntime>()
                .provider(*p)
                .sync_work
                .lock()
                .map(|w| w.running)
                .unwrap_or(false)
        });
        app.state::<super::SyncProgressState>()
            .update_account(&app, |s| s.running = any_running);
    });
}

#[tauri::command]
pub async fn accounts_import_avatar(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Read<bool>, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let Some(selected) = shell_win::capture::pick_image_file("选择用户头像")? else {
            return Ok(Read {
                rev: coordinator.snapshot().rev,
                data: false,
            });
        };
        use std::io::Read as _;
        let max_bytes = 12 * 1024 * 1024usize;
        let mut raw = Vec::new();
        std::fs::File::open(&selected)
            .map_err(|_| error(ErrorCode::Io, "无法打开所选头像文件"))?
            .take((max_bytes + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| error(ErrorCode::Io, "无法读取所选头像文件"))?;
        let png_bytes = shell_win::capture::encode_avatar_png(&raw)?;
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let media = app.state::<Arc<MediaRegistry>>();
        let runtime = app.state::<AccountRuntime>();
        let dest = paths.data_root.join("accounts/custom_avatar.png");
        platform
            .ports
            .storage
            .replace_synced_atomic(&dest, &png_bytes)?;
        if let Ok(mut guard) = runtime.avatar.lock() {
            if let Some((_, old)) = guard.take() {
                let _ = media.revoke_by_id(&old);
            }
        }
        let commit = event(&coordinator)?;
        Ok(Read {
            rev: commit.rev,
            data: true,
        })
    })
    .await
    .map_err(|_| error(ErrorCode::Io, "头像导入失败"))?
}

#[tauri::command]
pub async fn accounts_reset_avatar(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<AppCoordinator>();
        let platform = app.state::<Arc<WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let media = app.state::<Arc<MediaRegistry>>();
        let runtime = app.state::<AccountRuntime>();
        let dest = paths.data_root.join("accounts/custom_avatar.png");
        match platform.ports.storage.remove_file(&dest) {
            Ok(()) => {}
            Err(e) if e.code == ErrorCode::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        if let Ok(mut guard) = runtime.avatar.lock() {
            if let Some((_, old)) = guard.take() {
                let _ = media.revoke_by_id(&old);
            }
        }
        event(&coordinator)
    })
    .await
    .map_err(|_| error(ErrorCode::Io, "重置头像失败"))?
}

#[tauri::command]
pub async fn accounts_sync(
    app: tauri::AppHandle,
    window: WebviewWindow,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    if provider != AccountProvider::Steam {
        return platform_sync_command(app, provider);
    }
    tauri::async_runtime::spawn_blocking(move || {
        if !app.state::<Arc<SecretVault>>().has("steam_login_secure")? {
            return Err(error(ErrorCode::NotFound, "Steam 未登录"));
        }
        let generation = app
            .state::<AccountRuntime>()
            .generation
            .load(Ordering::SeqCst);
        let commit = event(&app.state::<AppCoordinator>())?;
        spawn_sync(app, generation)?;
        Ok(commit)
    })
    .await
    .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
}

#[tauri::command]
pub async fn accounts_disconnect(
    app: tauri::AppHandle,
    window: WebviewWindow,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    if provider != AccountProvider::Steam {
        return platform_disconnect(&app, provider);
    }
    let runtime = app.state::<AccountRuntime>();
    let _guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    revoke_provider(&runtime, &app.state::<Arc<SecretVault>>(), provider)?;
    update_revoked_progress(&app, provider);
    if let Some(auth) = app.get_webview_window("steam-auth") {
        let _ = auth.clear_all_browsing_data();
        let _ = auth.close();
    }
    if let Some((_, url)) = runtime
        .avatar
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?
        .take()
    {
        let _ = app.state::<Arc<MediaRegistry>>().revoke_by_id(&url);
    }
    let platform = app.state::<Arc<WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let _store_guard = runtime
        .store_gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    AccountStore::new(platform.ports.storage.as_ref(), &paths.data_root)
        .remove(AccountProvider::Steam)?;
    event(&app.state::<AppCoordinator>())
}

#[tauri::command]
pub async fn accounts_submit_psn_npsso(
    app: tauri::AppHandle,
    window: WebviewWindow,
    input: String,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    let npsso = accounts::parse_psn_npsso_input(input.as_bytes()).map_err(|_| {
        error(
            ErrorCode::InvalidArgument,
            "NPSSO 格式无效：请粘贴 ca.account.sony.com/api/v1/ssocookie 返回的完整内容或 64 位 npsso 令牌",
        )
    })?;
    tauri::async_runtime::spawn_blocking(move || {
        let client = shell_win::platform_accounts::PlatformAccountClient::new()?;
        let session = tauri::async_runtime::block_on(client.login(AccountProvider::Psn, &npsso))
            .map_err(|err| {
                let message = match err.code {
                    ErrorCode::AccessDenied => {
                        "NPSSO 令牌无效或已过期，请先在系统浏览器登录 playstation.com 后重新打开 ssocookie 页面复制"
                    }
                    _ => platform_diagnostic(err.code),
                };
                error(err.code, message)
            })?;
        let session_bytes = serde_json::to_vec(&session)
            .map_err(|_| error(ErrorCode::Corrupt, "平台授权数据无效"))?;
        let runtimes = app.state::<AccountRuntime>();
        let runtime = runtimes.provider(AccountProvider::Psn);
        let generation = {
            let _guard = runtime
                .gate
                .lock()
                .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
            let generation = runtime.generation.fetch_add(1, Ordering::SeqCst) + 1;
            app.state::<Arc<SecretVault>>()
                .set(secret_key(AccountProvider::Psn), &session_bytes)?;
            if let Ok(mut last) = runtime.last_error.lock() {
                *last = None;
            }
            generation
        };
        if let Some(auth) = app.get_webview_window("psn-auth") {
            let _ = auth.clear_all_browsing_data();
            let _ = auth.close();
        }
        let commit = event(&app.state::<AppCoordinator>())?;
        let _ = spawn_provider_sync(app.clone(), AccountProvider::Psn, generation);
        Ok(commit)
    })
    .await
    .map_err(|_| error(ErrorCode::Io, "PSN 令牌登录失败"))?
}

#[tauri::command]
pub async fn accounts_begin_login(
    app: tauri::AppHandle,
    window: WebviewWindow,
    provider: AccountProvider,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    if provider != AccountProvider::Steam {
        return platform_begin_login(&app, provider);
    }
    let runtime = app.state::<AccountRuntime>();
    let guard = runtime
        .gate
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))?;
    if let Some(auth) = app.get_webview_window("steam-auth") {
        auth.set_focus()
            .map_err(|_| error(ErrorCode::Io, "无法显示 Steam 登录窗口"))?;
        return Ok(Commit {
            rev: app.state::<AppCoordinator>().snapshot().rev,
        });
    }
    let generation = runtime.generation.fetch_add(1, Ordering::SeqCst) + 1;
    *runtime
        .last_error
        .lock()
        .map_err(|_| error(ErrorCode::Io, "账号状态不可用"))? = None;
    let url = "https://steamcommunity.com/login/home/?goto=my/games/"
        .parse()
        .map_err(|_| error(ErrorCode::Io, "无法打开 Steam 登录页面"))?;
    use sha2::{Digest, Sha256};
    let proxy = shell_win::steam_http::effective_proxy()?;
    let hash = Sha256::digest(proxy.0.as_deref().unwrap_or("direct").as_bytes());
    let suffix: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    let mut builder = WebviewWindowBuilder::new(&app, "steam-auth", WebviewUrl::External(url))
        .always_on_top(true)
        .title("登录 Steam 账号（支持手机扫码）")
        .inner_size(520.0, 740.0)
        .center()
        .on_navigation(crate::trusted_steam_auth_navigation)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .incognito(true)
        .data_directory(
            app.state::<CommandPaths>()
                .data_root
                .join(format!("accounts/steam-webview-{suffix}")),
        );
    if let Some(proxy) = proxy.0 {
        builder = builder.proxy_url(
            proxy
                .parse()
                .map_err(|_| error(ErrorCode::InvalidArgument, "Invalid proxy URL"))?,
        );
    } else {
        builder = builder.additional_browser_args(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --no-proxy-server",
        );
    }
    let auth = builder
        .build()
        .map_err(|_| error(ErrorCode::Io, "Cannot open Steam login"))?;
    drop(guard);
    let worker = app.clone();
    std::thread::spawn(move || {
        let community_url: tauri::Url = "https://steamcommunity.com"
            .parse()
            .expect("valid community URL");
        let store_url: tauri::Url = "https://store.steampowered.com"
            .parse()
            .expect("valid store URL");
        let extract = |url: &tauri::Url| -> Option<(String, String)> {
            auth.cookies_for_url(url.clone())
                .ok()?
                .into_iter()
                .find_map(|cookie| {
                    if cookie.name() == "steamLoginSecure" {
                        accounts::parse_steam_login_secure(cookie.value())
                            .map(|(id, _)| (id, cookie.value().to_owned()))
                    } else {
                        None
                    }
                })
        };
        let mut store_fallback_polls = 0u32;
        loop {
            if worker
                .state::<AccountRuntime>()
                .generation
                .load(Ordering::SeqCst)
                != generation
                || worker.get_webview_window("steam-auth").is_none()
            {
                break;
            }
            let found = extract(&community_url).or_else(|| {
                let store_cookie = extract(&store_url)?;
                store_fallback_polls += 1;
                (store_fallback_polls >= 6).then_some(store_cookie)
            });
            if let Some((id, cookie)) = found {
                let runtime = worker.state::<AccountRuntime>();
                let Ok(_guard) = runtime.gate.lock() else {
                    break;
                };
                if runtime.generation.load(Ordering::SeqCst) != generation
                    || worker.get_webview_window("steam-auth").is_none()
                {
                    break;
                }
                let vault = worker.state::<Arc<SecretVault>>();
                let result = (|| -> Result<(), IpcError> {
                    let previous = vault.get("steam_login_secure")?;
                    vault.set("steam_login_secure", cookie.as_bytes())?;
                    let coordinator = worker.state::<AppCoordinator>();
                    let platform = worker.state::<Arc<WinPlatform>>();
                    let paths = worker.state::<CommandPaths>();
                    let result = coordinator.commit(
                        |state| {
                            if state.documents.settings.credentials.steam_id64.as_deref()
                                != Some(id.as_str())
                            {
                                super::settings::clear_steam_trophy_projections(state);
                            }
                            state.documents.settings.credentials.steam_id64 = Some(id);
                            Ok(true)
                        },
                        |state| {
                            save_document(
                                platform.ports.storage.as_ref(),
                                &paths.data_root.join("settings.json"),
                                &state.documents.settings,
                            )?;
                            Ok(())
                        },
                        vec![InvalidatedDomain::Accounts],
                    );
                    if let Err(failure) = result {
                        match previous {
                            Some(secret) => vault.set("steam_login_secure", &secret)?,
                            None => vault.remove("steam_login_secure")?,
                        }
                        return Err(failure);
                    }
                    Ok(())
                })();
                let _ = auth.clear_all_browsing_data();
                let _ = auth.close();
                match result {
                    Ok(()) => {
                        let _ = spawn_sync(worker.clone(), generation);
                    }
                    Err(err) => {
                        if let Ok(mut last_error) = runtime.last_error.lock() {
                            *last_error = Some("Steam 登录保存失败".into());
                        }
                        let _ = worker.emit("accounts:sync_failed", err);
                        let _ = event(&worker.state::<AppCoordinator>());
                    }
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
    });
    event(&app.state::<AppCoordinator>())
}

#[cfg(test)]
mod token_owned_tests {
    use super::*;
    #[test]
    fn ignores_count_mismatch_and_invalid_games() {
        let games = token_owned(
            br#"{"response":{"game_count":3,"games":[{"appid":1,"name":"Game"},{"appid":2}]}}"#,
        )
        .unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].app_id, "1");
    }
    #[test]
    fn diagnoses_steam_errors_without_leaking_raw_details() {
        use shell_core::error::PortError;
        assert!(diagnose_steam_error(&PortError::new(
            ErrorCode::Network,
            "Steam request timed out",
            true
        ))
        .contains("超时"));
        assert!(diagnose_steam_error(&PortError::new(
            ErrorCode::Network,
            "Steam request returned HTTP 401",
            false
        ))
        .contains("401/403"));
        assert!(diagnose_steam_error(&PortError::new(
            ErrorCode::AccessDenied,
            "Steam community login required",
            false
        ))
        .contains("重新扫码登录"));
        let msg = pick_best_diagnostic(
            &[
                "请求超时（请检查网络连接或代理设置）".into(),
                "Steam 社区页面返回登录页，请点击重新扫码登录以获取 Steam 社区权限".into(),
            ],
            true,
        );
        assert!(msg.contains("重新扫码登录"));
    }
}

#[cfg(test)]
mod platform_account_tests {
    use super::*;
    use shell_core::ports::StorageFs;
    #[test]
    fn login_commit_rejects_closed_window_even_if_generation_unchanged() {
        let root = std::env::temp_dir().join(format!(
            "login-cancel-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = Arc::new(shell_win::fs::WinStorageFs::new(root.clone()).unwrap());
        let vault = SecretVault::new(fs.clone(), root.clone());
        let provider = AccountProvider::Epic;
        let runtime = ProviderRuntime::default();
        runtime.sync_work.lock().unwrap().pending = Some(9);
        assert!(save_platform_login(&runtime, 0, true, &vault, provider, b"original").is_ok());
        let closed =
            save_platform_login(&runtime, 0, false, &vault, provider, b"closed-window-token");
        assert_eq!(
            vault.get(secret_key(provider)).unwrap().unwrap(),
            b"original"
        );
        assert_eq!(runtime.sync_work.lock().unwrap().pending, Some(9));
        runtime.generation.store(1, Ordering::SeqCst);
        let superseded =
            save_platform_login(&runtime, 0, true, &vault, provider, b"superseded-token");
        assert_eq!((closed.is_err(), superseded.is_err()), (true, true));
        assert_eq!(
            vault.get(secret_key(provider)).unwrap().unwrap(),
            b"original"
        );
        drop(vault);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn list_projects_four_real_provider_states_and_safe_diagnostics() {
        let views: Vec<_> = PROVIDERS
            .into_iter()
            .enumerate()
            .map(|(i, provider)| {
                project_platform_account(
                    provider,
                    i % 2 == 0,
                    AccountState::default(),
                    None,
                    Some(platform_diagnostic(ErrorCode::AccessDenied).into()),
                )
            })
            .collect();
        assert_eq!(views.len(), 4);
        assert_eq!(
            views.iter().map(|v| v.provider).collect::<Vec<_>>(),
            PROVIDERS
        );
        for (i, view) in views.iter().enumerate() {
            assert_eq!(
                view.status,
                if i % 2 == 0 {
                    AccountStatus::Connected
                } else {
                    AccountStatus::Disconnected
                }
            );
            assert!(!serde_json::to_string(view).unwrap().contains("coming_soon"));
            assert!(!view.detail.as_deref().unwrap().contains("https://"));
        }
        let runtime = AccountRuntime::default();
        assert_eq!(runtime.providers.len(), 4);
        runtime
            .provider(AccountProvider::Psn)
            .generation
            .store(7, Ordering::SeqCst);
        assert_eq!(
            runtime
                .provider(AccountProvider::Xbox)
                .generation
                .load(Ordering::SeqCst),
            0
        );
    }
    #[test]
    fn disconnect_revokes_only_its_dpapi_secret_and_blocks_old_writes() {
        let root = std::env::temp_dir().join(format!(
            "platform-revoke-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = Arc::new(shell_win::fs::WinStorageFs::new(root.clone()).unwrap());
        let vault = SecretVault::new(fs.clone(), root.clone());
        let runtime = AccountRuntime::default();
        for provider in PROVIDERS {
            vault.set(secret_key(provider), b"secret-session").unwrap();
            *runtime.provider(provider).last_error.lock().unwrap() = Some("old error".into());
        }
        let xbox = runtime.provider(AccountProvider::Xbox);
        {
            let _guard = xbox.gate.lock().unwrap();
            revoke_provider(xbox, &vault, AccountProvider::Xbox).unwrap();
        }
        assert!(!vault.has(secret_key(AccountProvider::Xbox)).unwrap());
        assert!(xbox.last_error.lock().unwrap().is_none());
        assert_eq!(
            ensure_current(xbox, 0, &vault, AccountProvider::Xbox, b"secret-session")
                .unwrap_err()
                .code,
            ErrorCode::StaleSession
        );
        for provider in [
            AccountProvider::Steam,
            AccountProvider::Psn,
            AccountProvider::Epic,
        ] {
            assert_eq!(
                vault.get(secret_key(provider)).unwrap().unwrap(),
                b"secret-session"
            );
            assert_eq!(
                runtime.provider(provider).generation.load(Ordering::SeqCst),
                0
            );
            assert!(runtime
                .provider(provider)
                .last_error
                .lock()
                .unwrap()
                .is_some());
        }
        let guarded = SessionStorage {
            fs: fs.as_ref(),
            runtime: runtime.provider(AccountProvider::Steam),
            generation: 0,
            vault: &vault,
            raw: b"secret-session",
        };
        let path = root.join("trophies/test.json");
        guarded.replace_synced_atomic(&path, b"before").unwrap();
        {
            let steam = runtime.provider(AccountProvider::Steam);
            let _guard = steam.gate.lock().unwrap();
            revoke_provider(steam, &vault, AccountProvider::Steam).unwrap();
        }
        assert_eq!(
            guarded
                .replace_synced_atomic(&path, b"after")
                .unwrap_err()
                .code,
            ErrorCode::StaleSession
        );
        assert_eq!(fs.read_limited(&path, 100).unwrap(), b"before");
        vault
            .set(secret_key(AccountProvider::Steam), b"new-session")
            .unwrap();
        assert!(guarded.replace_synced_atomic(&path, b"after").is_err());
        assert!(!std::fs::read(root.join("accounts/vault.bin"))
            .unwrap()
            .windows(b"new-session".len())
            .any(|w| w == b"new-session"));
        drop(vault);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn login_result_paths_are_exact_and_provider_scoped() {
        for (provider, url) in [
            (
                AccountProvider::Psn,
                "https://ca.account.sony.com/api/v1/ssocookie",
            ),
            (
                AccountProvider::Xbox,
                "https://login.live.com/oauth20_desktop.srf#access_token=example",
            ),
            (
                AccountProvider::Epic,
                "https://www.epicgames.com/id/api/redirect",
            ),
        ] {
            assert!(auth_result_page(provider, &url.parse().unwrap()));
            assert!(!auth_result_page(
                provider,
                &format!("{}/evil", url.split('#').next().unwrap())
                    .parse()
                    .unwrap()
            ));
            assert!(!auth_result_page(
                provider,
                &url.replacen("https://", "http://", 1).parse().unwrap()
            ));
        }
        assert!(!platform_diagnostic(ErrorCode::Network).contains("example"));
    }
}
