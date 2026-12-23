use super::{game_access, invalid, CommandPaths};
use crate::{coordinator::AppCoordinator, dto, error::IpcError, media_proto::MediaRegistry};
use shell_core::{
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::SteamCredentials,
    trophies::{self, TrophyService, TrophySource},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};
use tauri::{Manager, State, WebviewWindow};

#[derive(Default)]
pub struct TrophyRuntime(pub TrophyService, Arc<Mutex<BTreeSet<String>>>);
fn time(ms: i64) -> Result<String, IpcError> {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|v| v.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .ok_or_else(invalid)
}
fn project(item: &trophies::TrophyItem, icon: Option<String>) -> Result<dto::TrophyView, IpcError> {
    Ok(dto::TrophyView {
        api_name: item.api_name.clone(),
        name: item.name.clone(),
        description: item.description.clone(),
        tier: item.tier,
        hidden: item.hidden,
        unlocked: item.unlocked,
        unlocked_at: item.unlocked_at.map(time).transpose()?,
        global_percent: item.global_percent,
        icon,
    })
}
struct TrophyQuery {
    game_id: String,
    refresh: bool,
}
fn game_provider(id: &str) -> Result<dto::AccountProvider, IpcError> {
    match id.split_once(':').map(|v| v.0) {
        Some("psn") => Ok(dto::AccountProvider::Psn),
        Some("xbox") => Ok(dto::AccountProvider::Xbox),
        Some("epic") => Ok(dto::AccountProvider::Epic),
        _ => Err(invalid()),
    }
}
fn platform_cover(
    fs: &dyn shell_core::ports::StorageFs,
    root: &std::path::Path,
    media: &MediaRegistry,
    url: Option<&str>,
) -> Option<String> {
    shell_win::platform_accounts::cached_image(fs, root, url?, false)
        .ok()
        .flatten()
        .and_then(|asset| media.register(asset).ok())
}
fn current_platform_caches(
    fs: &dyn shell_core::ports::StorageFs,
    root: &std::path::Path,
) -> Result<Vec<trophies::PlatformTrophyCache>, IpcError> {
    let store = shell_core::accounts::AccountStore::new(fs, root);
    let mut caches = Vec::new();
    for provider in [
        dto::AccountProvider::Psn,
        dto::AccountProvider::Xbox,
        dto::AccountProvider::Epic,
    ] {
        if let Some(account) = store.get(provider)?.and_then(|s| s.account_id) {
            caches.extend(trophies::list_platform_caches(
                fs, root, provider, &account,
            )?);
        }
    }
    Ok(caches)
}
fn project_platform_cabinet(
    caches: &[trophies::PlatformTrophyCache],
    mut cover: impl FnMut(Option<&str>) -> Option<String>,
) -> Result<dto::CabinetView, IpcError> {
    let summary = trophies::get_platform_cabinet(caches);
    let mut view = dto::CabinetView {
        points: summary.points,
        level: summary.level,
        level_progress: summary.level_progress as f64 / 600.0,
        counts: dto::CabinetCounts {
            bronze: 0,
            silver: 0,
            gold: 0,
            platinum: summary.platinum_count,
        },
        games: vec![],
        recent: vec![],
        rarest: vec![],
    };
    for cache in caches {
        let counts = trophies::platform_trophy_counts(cache);
        view.counts.bronze += counts.bronze;
        view.counts.silver += counts.silver;
        view.counts.gold += counts.gold;
        view.games.push(dto::CabinetGame {
            game_id: cache.game_id.clone(),
            title: Some(cache.title.clone()),
            platform: cache.provider,
            cover: cover(cache.cover_url.as_deref()),
            gold: counts.gold,
            silver: counts.silver,
            bronze: counts.bronze,
            unlocked: cache.items.iter().filter(|i| i.unlocked).count() as u64,
            total: cache.items.len() as u64,
            platinum: cache.platinum_awarded,
            platinum_at: cache
                .platinum_awarded_at
                .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        });
        for item in cache.items.iter().filter(|i| i.unlocked) {
            let entry = dto::CabinetTrophy {
                game_id: cache.game_id.clone(),
                platform: cache.provider,
                game_title: Some(cache.title.clone()),
                trophy: project(item, None)?,
            };
            if item.unlocked_at.is_some() {
                view.recent.push(entry.clone());
            }
            if item.global_percent.is_some() {
                view.rarest.push(entry);
            }
        }
    }
    Ok(view)
}
fn apply_platform_refresh(
    cache: &mut Option<trophies::PlatformTrophyCache>,
    result: Result<trophies::PlatformTrophyCache, IpcError>,
) -> (bool, Option<String>) {
    match result {
        Ok(fresh) => {
            *cache = Some(fresh);
            (true, None)
        }
        Err(ref err) if err.code == ErrorCode::NotFound && cache.is_none() => {
            (false, Some("这款游戏暂无在线成就".into()))
        }
        Err(_) => (
            false,
            Some("在线成就刷新失败，显示已有离线缓存；请检查网络或重新登录".into()),
        ),
    }
}
#[allow(clippy::too_many_arguments)]
async fn get_platform_game(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, TrophyRuntime>,
    media: State<'_, Arc<MediaRegistry>>,
    game_id: String,
    refresh: bool,
) -> Result<dto::Read<dto::TrophySetView>, IpcError> {
    let provider = game_provider(&game_id)?;
    let cache_id = coordinator
        .read(|s| {
            s.documents
                .catalog
                .facts
                .get(&GameId(game_id.clone()))
                .filter(|f| {
                    provider == dto::AccountProvider::Xbox
                        && !f.source_id.is_empty()
                        && f.source_id.bytes().all(|b| b.is_ascii_digit())
                })
                .map(|f| format!("xbox:{}", f.source_id))
        })
        .unwrap_or_else(|| game_id.clone());
    let fs = platform.ports.storage.as_ref();
    let account = shell_core::accounts::AccountStore::new(fs, &paths.data_root)
        .get(provider)?
        .and_then(|s| s.account_id)
        .ok_or_else(|| {
            IpcError::from(CoreError::new(
                ErrorCode::NotFound,
                "Platform account unavailable",
                false,
            ))
        })?;
    let mut cache =
        trophies::load_platform_cache(fs, &paths.data_root, provider, &account, &cache_id)?;
    let mut reason = None;
    let mut live = false;
    if refresh {
        let connected = window
            .app_handle()
            .state::<Arc<shell_win::dpapi::SecretVault>>()
            .has(super::accounts::secret_key(provider))?;
        if connected {
            let app = window.app_handle().clone();
            let id = cache_id.clone();
            let account = account.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                super::accounts::refresh_platform_trophies(&app, provider, &account, &id)
            })
            .await
            .unwrap_or_else(|_| {
                Err(CoreError::new(ErrorCode::Io, "Platform worker failed", true).into())
            });
            (live, reason) = apply_platform_refresh(&mut cache, result);
        } else {
            reason = Some("平台账号未连接，显示已有离线缓存".into());
        }
    }
    if shell_core::accounts::AccountStore::new(fs, &paths.data_root)
        .get(provider)?
        .and_then(|s| s.account_id)
        .as_deref()
        != Some(&account)
    {
        return Err(CoreError::new(ErrorCode::StaleSession, "Account changed", true).into());
    }
    let Some(cache) = cache else {
        return Ok(dto::Read {
            rev: coordinator.snapshot().rev,
            data: dto::TrophySetView {
                game_id,
                platform: provider,
                title: None,
                cover: None,
                available: false,
                source: dto::TrophySource::Unavailable,
                fetched_at: None,
                stale: false,
                unavailable_reason: reason.or(Some("尚无该游戏的成就缓存，请同步平台账号".into())),
                items: vec![],
                platinum: false,
            },
        });
    };
    let cover = platform_cover(fs, &paths.data_root, &media, cache.cover_url.as_deref());
    let mut missing = BTreeSet::new();
    if cover.is_none() {
        if let Some(url) = &cache.cover_url {
            missing.insert(url.clone());
        }
    }
    let mut items = Vec::new();
    for item in &cache.items {
        let icon = platform_cover(fs, &paths.data_root, &media, item.icon_url());
        if icon.is_none() {
            if let Some(url) = item.icon_url() {
                missing.insert(url.to_owned());
            }
        }
        items.push(project(item, icon)?);
    }
    queue_platform_images(window.app_handle(), &runtime, &game_id, missing);
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data: dto::TrophySetView {
            game_id,
            platform: provider,
            title: Some(cache.title),
            cover,
            available: true,
            source: if live {
                dto::TrophySource::Live
            } else {
                dto::TrophySource::Cache
            },
            fetched_at: Some(time(cache.fetched_at)?),
            stale: reason.is_some(),
            unavailable_reason: reason,
            items,
            platinum: cache.platinum_awarded,
        },
    })
}
fn queue_platform_images(
    app: &tauri::AppHandle,
    runtime: &TrophyRuntime,
    key: &str,
    missing: BTreeSet<String>,
) {
    if missing.is_empty()
        || !runtime
            .1
            .lock()
            .expect("icon flights lock poisoned")
            .insert(key.to_owned())
    {
        return;
    }
    let app = app.clone();
    let flights = runtime.1.clone();
    let key = key.to_owned();
    std::thread::spawn(move || {
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let result = (|| -> Result<bool, CoreError> {
            let client = shell_win::platform_accounts::PlatformAccountClient::new()?;
            let mut changed = false;
            for url in missing {
                changed |= tauri::async_runtime::block_on(client.image(
                    platform.ports.storage.as_ref(),
                    &paths.data_root,
                    &url,
                    false,
                ))
                .is_ok();
            }
            Ok(changed)
        })();
        flights
            .lock()
            .expect("icon flights lock poisoned")
            .remove(&key);
        if result == Ok(true) {
            let _ = app.state::<AppCoordinator>().commit(
                |_| Ok(true),
                |_| Ok(()),
                vec![dto::InvalidatedDomain::Trophies],
            );
        }
    });
}
async fn get_game(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, TrophyRuntime>,
    media: State<'_, Arc<MediaRegistry>>,
    query: TrophyQuery,
) -> Result<dto::Read<dto::TrophySetView>, IpcError> {
    let TrophyQuery { game_id, refresh } = query;
    coordinator.read(|state| game_access(window.label(), state, &game_id))?;
    if !game_id.starts_with("steam:") {
        return get_platform_game(
            window,
            coordinator,
            platform,
            paths,
            runtime,
            media,
            game_id,
            refresh,
        )
        .await;
    }
    super::settings::discover_steam_account(window.app_handle())?;
    let creds = coordinator.read(|state| {
        game_access(window.label(), state, &game_id)?;
        if !state
            .documents
            .catalog
            .facts
            .contains_key(&GameId(game_id.clone()))
        {
            return Err(CoreError::new(ErrorCode::NotFound, "Game not found", false).into());
        }
        Ok::<_, IpcError>(
            match (
                &state.documents.settings.credentials.steam_api_key,
                &state.documents.settings.credentials.steam_id64,
            ) {
                (api_key, Some(steam_id64)) => Some(SteamCredentials {
                    api_key: api_key.clone().unwrap_or_default(),
                    steam_id64: steam_id64.clone(),
                }),
                _ => None,
            },
        )
    })?;
    let Some(credentials) = creds else {
        return Ok(dto::Read {
            rev: coordinator.snapshot().rev,
            data: dto::TrophySetView {
                platform: dto::AccountProvider::Steam,
                title: None,
                cover: None,
                game_id,
                available: false,
                source: dto::TrophySource::Unavailable,
                fetched_at: None,
                stale: false,
                unavailable_reason: Some("Steam credentials are not configured".into()),
                items: vec![],
                platinum: false,
            },
        });
    };
    let login_cookie = window
        .app_handle()
        .state::<Arc<shell_win::dpapi::SecretVault>>()
        .get("steam_login_secure")?
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|cookie| {
            shell_core::accounts::parse_steam_login_secure(cookie)
                .is_some_and(|(id, _)| id == credentials.steam_id64)
        });
    let expected_unlocked = game_id.strip_prefix("steam:").and_then(|app_id| {
        let raw = platform
            .ports
            .storage
            .read_limited(
                &paths
                    .data_root
                    .join("accounts")
                    .join(format!("steam_{}_games.json", credentials.steam_id64)),
                8 * 1024 * 1024,
            )
            .ok()?;
        let games: Vec<shell_core::accounts::SteamWebOwnedGame> =
            serde_json::from_slice(&raw).ok()?;
        games
            .into_iter()
            .find(|g| g.app_id == app_id)
            .and_then(|g| g.trophy_unlocked)
    });
    let (set, delta) = runtime
        .0
        .get_game_with_session_expected(
            platform.ports.storage.as_ref(),
            platform.ports.steam_api.as_ref(),
            platform.ports.clock.as_ref(),
            &paths.data_root,
            platform.ports.registry.steam_install_root()?.as_deref(),
            &credentials,
            &GameId(game_id.clone()),
            refresh,
            login_cookie.as_deref(),
            expected_unlocked,
        )
        .await?;
    // Persist real unlocks immediately after the cache write, before any icon I/O.
    let pending_notices = super::notifications::report_notice_save(
        window.app_handle(),
        super::notifications::NoticeSource::Trophy,
        persist_trophy_notices(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("notifications.json"),
            &credentials,
            &game_id,
            &delta.new_unlocks,
            platform.ports.clock.utc_now(),
        ),
    )
    .flatten();
    let mut items = Vec::with_capacity(set.cache.items.len());
    let mut missing = BTreeSet::new();
    for item in &set.cache.items {
        let icon =
            item.icon_url().and_then(|url| {
                match shell_win::steam_http::cached_trophy_icon(
                    platform.ports.storage.as_ref(),
                    &paths.data_root,
                    url,
                ) {
                    Ok(Some(descriptor)) => media.register(descriptor).ok(),
                    Ok(None) => {
                        missing.insert(url.to_owned());
                        None
                    }
                    Err(_) => None,
                }
            });
        items.push(project(item, icon)?);
    }
    let global_app = game_id
        .strip_prefix("steam:")
        .filter(|app| {
            if trophies::cached_global_percentages(
                platform.ports.storage.as_ref(),
                &paths.data_root,
                app,
            )
            .is_none()
            {
                return true;
            }
            paths
                .data_root
                .join("cache/global_percentages")
                .join(format!("{app}.json"))
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_none_or(|age| age >= std::time::Duration::from_secs(7 * 24 * 3600))
        })
        .map(str::to_owned);
    let global_dir = paths.data_root.join("cache/global_percentages");
    if (!missing.is_empty() || global_app.is_some())
        && runtime
            .1
            .lock()
            .expect("icon flights lock poisoned")
            .insert(game_id.clone())
    {
        let app = window.app_handle().clone();
        let flights = runtime.1.clone();
        let flight_key = game_id.clone();
        let api = platform.ports.steam_api.clone();
        std::thread::spawn(move || {
            let urls: Vec<_> = missing.into_iter().collect();
            let succeeded = std::sync::atomic::AtomicBool::new(false);
            std::thread::scope(|scope| {
                for chunk in urls.chunks(6) {
                    let mut workers = Vec::new();
                    for url in chunk {
                        let api = api.clone();
                        workers.push(scope.spawn(move || {
                            tauri::async_runtime::block_on(api.fetch_trophy_icon(url)).is_ok()
                        }));
                    }
                    for worker in workers {
                        if worker.join().unwrap_or(false) {
                            succeeded.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
            });
            if let Some(app_id) = global_app {
                let path = global_dir.join(format!("{app_id}.json"));
                let modified = || {
                    path.metadata()
                        .and_then(|metadata| metadata.modified())
                        .ok()
                };
                let before = modified();
                if tauri::async_runtime::block_on(api.global_percentages(&app_id)).is_ok()
                    && modified().is_some_and(|after| Some(after) != before)
                {
                    succeeded.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            flights
                .lock()
                .expect("icon flights lock poisoned")
                .remove(&flight_key);
            if succeeded.load(std::sync::atomic::Ordering::Relaxed) {
                let coordinator = app.state::<AppCoordinator>();
                if let Err(error) = coordinator.commit(
                    |_| Ok(true),
                    |_| Ok(()),
                    vec![dto::InvalidatedDomain::Trophies],
                ) {
                    eprintln!("Trophy icon update failed: {}", error.message);
                }
            }
        });
    }
    let platinum = set.cache.platinum_awarded;
    let unlocked = set.cache.items.iter().filter(|i| i.unlocked).count() as u64;
    let total = set.cache.items.len() as u64;
    let commit = coordinator.commit(
        |state| {
            game_access(window.label(), state, &game_id)?;
            let current = &state.documents.settings.credentials;
            if current.steam_id64.as_deref() != Some(credentials.steam_id64.as_str())
                || current.steam_api_key.as_deref().unwrap_or_default() != credentials.api_key
            {
                return Err(
                    CoreError::new(ErrorCode::StaleSession, "Steam account changed", true).into(),
                );
            }
            let game = state
                .snapshot
                .games
                .iter_mut()
                .find(|g| g.id == game_id)
                .ok_or_else(|| {
                    IpcError::from(CoreError::new(ErrorCode::NotFound, "Game not found", false))
                })?;
            let progress = Some(dto::TrophyProgress { unlocked, total });
            let changed = game.platinum != platinum || game.trophy_progress != progress;
            game.platinum = platinum;
            game.trophy_progress = progress;
            Ok(changed)
        },
        |_| Ok(()),
        vec![],
    )?;
    if !delta.new_unlocks.is_empty() {
        let intent_id = pending_notices
            .as_ref()
            .map(|(id, _, _)| id.clone())
            .unwrap_or_else(|| format!("delta:{}:{}", game_id, delta.new_unlocks[0].api_name));
        if let Some((_, rev, views)) = pending_notices {
            if let Err(error) =
                super::notifications::deliver_notices(window.app_handle(), &coordinator, rev, views)
            {
                eprintln!("Trophy notice display failed: {}", error.message);
            }
        }
        if !coordinator.read(|s| {
            s.documents.settings.credentials.steam_id64.as_deref()
                == Some(credentials.steam_id64.as_str())
                && s.documents
                    .settings
                    .credentials
                    .steam_api_key
                    .as_deref()
                    .unwrap_or_default()
                    == credentials.api_key
        }) {
            return Err(
                CoreError::new(ErrorCode::StaleSession, "Steam account changed", true).into(),
            );
        }
        let highest_tier = if delta.platinum_newly_awarded {
            "platinum"
        } else if delta
            .new_unlocks
            .iter()
            .any(|i| i.tier == trophies::Tier::Gold)
        {
            "gold"
        } else if delta
            .new_unlocks
            .iter()
            .any(|i| i.tier == trophies::Tier::Silver)
        {
            "silver"
        } else {
            "bronze"
        };
        let gold_count = set
            .cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Gold)
            .count();
        let silver_count = set
            .cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Silver)
            .count();
        let bronze_count = set
            .cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Bronze)
            .count();
        let payload = serde_json::json!({
            "rev": commit.rev,
            "gameId": game_id,
            "apiNames": delta.new_unlocks.iter().map(|i| &i.api_name).collect::<Vec<_>>(),
            "platinum": delta.platinum_newly_awarded,
            "tier": highest_tier,
            "trophyName": delta.new_unlocks.first().map(|i| &i.name),
            "totalTrophies": set.cache.items.len(),
            "tierCounts": { "gold": gold_count, "silver": silver_count, "bronze": bronze_count },
        });
        // Decide from current preferences immediately before queuing a display.
        match coordinator.read(|state| trophy_display(state, delta.platinum_newly_awarded)) {
            TrophyDisplay::Celebration => {
                let intent_id = format!("platinum:{}:{}", credentials.steam_id64, game_id);
                if let Err(error) = crate::window_orchestrator::host::show_celebration(
                    window.app_handle().clone(),
                    intent_id,
                    payload,
                ) {
                    eprintln!("Platinum celebration failed: {error}");
                }
            }
            TrophyDisplay::Trophy => {
                if let Err(error) = crate::window_orchestrator::host::show_trophy(
                    window.app_handle().clone(),
                    intent_id,
                    payload,
                ) {
                    eprintln!("Trophy display failed: {error}");
                }
            }
            TrophyDisplay::None => {}
        }
    }
    Ok(dto::Read {
        rev: commit.rev,
        data: dto::TrophySetView {
            platform: dto::AccountProvider::Steam,
            title: None,
            cover: None,
            game_id,
            available: true,
            source: match set.source {
                TrophySource::Cache => dto::TrophySource::Cache,
                TrophySource::Steam => dto::TrophySource::Live,
            },
            fetched_at: Some(time(set.cache.fetched_at)?),
            stale: set.stale,
            unavailable_reason: (!set.diagnostics.is_empty()).then(|| set.diagnostics.join("; ")),
            items,
            platinum,
        },
    })
}
fn persist_trophy_notices(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    credentials: &SteamCredentials,
    game_id: &str,
    unlocks: &[trophies::TrophyItem],
    now: i64,
) -> Result<Option<(String, u64, Vec<dto::NoticeView>)>, IpcError> {
    use sha2::{Digest, Sha256};
    if unlocks.is_empty() {
        return Ok(None);
    }
    let notices = unlocks
        .iter()
        .map(|item| {
            let digest = Sha256::digest(
                format!(
                    "{}\0{}\0{}",
                    credentials.steam_id64,
                    game_id,
                    item.api_name.to_lowercase()
                )
                .as_bytes(),
            );
            shell_core::notifications::Notice {
                id: shell_core::ids::NoticeId(format!(
                    "trophy:{}",
                    digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                )),
                kind: shell_core::notifications::NoticeKind::Trophy,
                occurred_at: now,
                read_at: None,
                title: item.name.clone(),
                body: (!item.description.is_empty()).then(|| item.description.clone()),
                target: Some(shell_core::notifications::NoticeTarget::Trophies(GameId(
                    game_id.into(),
                ))),
            }
        })
        .collect::<Vec<_>>();
    let intent_id = format!("delta:{}", notices[0].id.0);
    let (commit, views) =
        super::notifications::persist_notices(coordinator, fs, path, notices, Some(credentials))?;
    Ok(Some((intent_id, commit.rev, views)))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum TrophyDisplay {
    None,
    Trophy,
    Celebration,
}
pub(super) fn trophy_display(
    state: &crate::coordinator::CoordinatorState,
    platinum: bool,
) -> TrophyDisplay {
    let prefs = &state.documents.settings.preferences;
    if !prefs.notify_trophy || (prefs.dnd && state.snapshot.session.session_id.is_some()) {
        TrophyDisplay::None
    } else if platinum {
        if prefs.platinum_celebrate {
            TrophyDisplay::Celebration
        } else {
            TrophyDisplay::None
        }
    } else {
        TrophyDisplay::Trophy
    }
}

#[tauri::command]
pub async fn trophies_get_game(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, TrophyRuntime>,
    media: State<'_, Arc<MediaRegistry>>,
    game_id: String,
) -> Result<dto::Read<dto::TrophySetView>, IpcError> {
    get_game(
        window,
        coordinator,
        platform,
        paths,
        runtime,
        media,
        TrophyQuery {
            game_id,
            refresh: false,
        },
    )
    .await
}
#[tauri::command]
pub async fn trophies_refresh(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    runtime: State<'_, TrophyRuntime>,
    media: State<'_, Arc<MediaRegistry>>,
    game_id: String,
) -> Result<dto::Read<dto::TrophySetView>, IpcError> {
    get_game(
        window,
        coordinator,
        platform,
        paths,
        runtime,
        media,
        TrophyQuery {
            game_id,
            refresh: true,
        },
    )
    .await
}

#[tauri::command]
pub async fn trophies_preview_platinum(
    app: tauri::AppHandle,
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    game_id: String,
) -> Result<dto::Commit, IpcError> {
    super::main_only(window.label())?;
    if !game_id.starts_with("steam:") {
        let provider = game_provider(&game_id)?;
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let account = shell_core::accounts::AccountStore::new(
            platform.ports.storage.as_ref(),
            &paths.data_root,
        )
        .get(provider)?
        .and_then(|s| s.account_id)
        .ok_or_else(invalid)?;
        let cache = trophies::load_platform_cache(
            platform.ports.storage.as_ref(),
            &paths.data_root,
            provider,
            &account,
            &game_id,
        )?
        .ok_or_else(invalid)?;
        if !cache.platinum_awarded {
            return Err(invalid());
        }
        let rev = coordinator.snapshot().rev;
        let gold_count = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Gold)
            .count();
        let silver_count = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Silver)
            .count();
        let bronze_count = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Bronze)
            .count();
        let plat_date = cache
            .platinum_awarded_at
            .map(|dt| dt.format("%Y-%m-%d").to_string());
        crate::window_orchestrator::host::show_celebration(
            app,
            format!("preview:{}:{}", game_id, super::power::token()?),
            serde_json::json!({
                "rev": rev,
                "gameId": game_id,
                "apiNames": [],
                "platinum": true,
                "tier": "platinum",
                "platform": provider,
                "title": cache.title,
                "platinumAt": plat_date,
                "totalTrophies": cache.items.len(),
                "tierCounts": { "gold": gold_count, "silver": silver_count, "bronze": bronze_count },
            }),
        )
        .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "Cannot show celebration", true)))?;
        return Ok(dto::Commit { rev });
    }
    let (rev, account) = coordinator.read(|state| {
        let game = state
            .snapshot
            .games
            .iter()
            .find(|g| g.id == game_id)
            .ok_or_else(|| {
                IpcError::from(CoreError::new(ErrorCode::NotFound, "Game not found", false))
            })?;
        if !game.platinum {
            return Err(IpcError::from(CoreError::new(
                ErrorCode::InvalidArgument,
                "Platinum is not unlocked",
                false,
            )));
        }
        Ok((
            state.snapshot.rev,
            state.documents.settings.credentials.steam_id64.clone(),
        ))
    })?;
    let steam_counts = account.as_deref().and_then(|acc| {
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        let cache = cache_for(
            platform.ports.storage.as_ref(),
            &paths.data_root,
            acc,
            &game_id,
        )
        .ok()??;
        let gold = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Gold)
            .count();
        let silver = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Silver)
            .count();
        let bronze = cache
            .items
            .iter()
            .filter(|i| i.tier == trophies::Tier::Bronze)
            .count();
        let plat_date = cache
            .platinum_awarded_at
            .map(|dt| dt.format("%Y-%m-%d").to_string());
        Some((cache.items.len(), gold, silver, bronze, plat_date))
    });
    let intent_id = format!("preview:{}:{}", game_id, super::power::token()?);
    let mut payload = serde_json::json!({
        "rev": rev,
        "gameId": game_id,
        "apiNames": [],
        "platinum": true,
        "tier": "platinum",
    });
    if let Some((total, gold, silver, bronze, plat_date)) = steam_counts {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("totalTrophies".into(), serde_json::json!(total));
            obj.insert(
                "tierCounts".into(),
                serde_json::json!({ "gold": gold, "silver": silver, "bronze": bronze }),
            );
            if let Some(d) = plat_date {
                obj.insert("platinumAt".into(), serde_json::json!(d));
            }
        }
    }
    crate::window_orchestrator::host::show_celebration(app, intent_id, payload).map_err(|_| {
        IpcError::from(CoreError::new(
            ErrorCode::Io,
            "Cannot show celebration",
            true,
        ))
    })?;
    Ok(dto::Commit { rev })
}

fn cache_for(
    fs: &dyn shell_core::ports::StorageFs,
    root: &std::path::Path,
    account: &str,
    id: &str,
) -> Result<Option<trophies::TrophyCache>, IpcError> {
    let app = id
        .strip_prefix("steam:")
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(invalid)?;
    if account.len() != 17 || !account.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    match shell_core::storage_io::load_document::<trophies::TrophyCache>(
        fs,
        &root
            .join("trophies")
            .join(account)
            .join(format!("{app}.json")),
        1,
    )? {
        shell_core::storage_io::LoadedDocument::Missing => Ok(None),
        shell_core::storage_io::LoadedDocument::Loaded { value, .. }
            if value.steam_id64 == account && value.app_id == app =>
        {
            Ok(Some(value))
        }
        _ => {
            Err(CoreError::new(ErrorCode::Corrupt, "Trophy cache identity mismatch", false).into())
        }
    }
}

fn collect_app_ids(
    fs: &dyn shell_core::ports::StorageFs,
    directory: &std::path::Path,
    prefix: &str,
    suffix: &str,
    out: &mut BTreeSet<String>,
) -> Result<(), IpcError> {
    let mut cursor = None;
    loop {
        let page = match fs.list_dir(directory, cursor.as_deref(), 512) {
            Ok(page) => page,
            Err(error) if error.code == ErrorCode::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in page.entries {
            if entry.is_dir {
                continue;
            }
            if let Some(app) = entry
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix(prefix))
                .and_then(|n| n.strip_suffix(suffix))
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                out.insert(app.to_owned());
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}

type CabinetSet = (String, Option<String>, trophies::TrophyCache);
fn load_cabinet_sets(
    fs: &dyn shell_core::ports::StorageFs,
    data_root: &std::path::Path,
    steam_root: Option<&std::path::Path>,
    account: &str,
    games: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<CabinetSet>, IpcError> {
    if account.len() != 17 || !account.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let mut sets = Vec::new();
    {
        let mut ids = BTreeSet::new();
        let cache_dir = data_root.join("trophies").join(account);
        collect_app_ids(fs, &cache_dir, "", ".json", &mut ids)?;
        if let (Some(root), Some(account32)) =
            (steam_root, shell_core::scanners::account_id32(account))
        {
            collect_app_ids(
                fs,
                &root.join("appcache/stats"),
                &format!("UserGameStats_{account32}_"),
                ".bin",
                &mut ids,
            )?;
        }
        for app in ids {
            let game = format!("steam:{app}");
            let title = games.get(&game).cloned().or_else(|| {
                let root = steam_root?;
                let schema = fs
                    .read_limited(
                        &root
                            .join("appcache/stats")
                            .join(format!("UserGameStatsSchema_{app}.bin")),
                        8 * 1024 * 1024,
                    )
                    .ok()?;
                trophies::steam_binary::schema_title(&schema, &app)
                    .ok()
                    .flatten()
            });
            let cache = match cache_for(fs, data_root, account, &game)? {
                Some(cache) => Some(cache),
                None => {
                    let global = trophies::cached_global_percentages(fs, data_root, &app);
                    steam_root
                        .and_then(|root| {
                            trophies::steam_binary::read_local(
                                fs,
                                root,
                                account,
                                &app,
                                global.as_deref(),
                            )
                            .ok()
                        })
                        .map(|items| {
                            let platinum =
                                !items.is_empty() && items.iter().all(|item| item.unlocked);
                            let platinum_at = platinum
                                .then(|| {
                                    items
                                        .iter()
                                        .map(|item| item.unlocked_at)
                                        .collect::<Option<Vec<_>>>()
                                })
                                .flatten()
                                .and_then(|times| times.into_iter().max())
                                .and_then(chrono::DateTime::from_timestamp_millis);
                            trophies::TrophyCache {
                                schema: 1,
                                steam_id64: account.to_owned(),
                                app_id: app.clone(),
                                fetched_at: 0,
                                baseline_imported: true,
                                items,
                                platinum_awarded: platinum,
                                platinum_awarded_at: platinum_at,
                                known_unlocks: BTreeSet::new(),
                            }
                        })
                }
            };
            if let Some(mut cache) = cache {
                if let Some(global) = trophies::cached_global_percentages(fs, data_root, &app) {
                    trophies::apply_global(&mut cache.items, &global);
                }
                sets.push((game, title, cache));
            }
        }
    }
    Ok(sets)
}

#[tauri::command]
pub fn trophies_get_cabinet(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    runtime: State<'_, TrophyRuntime>,
) -> Result<dto::Read<dto::CabinetView>, IpcError> {
    super::main_only(window.label())?;
    let (account, games) = coordinator.read(|s| {
        (
            s.documents.settings.credentials.steam_id64.clone(),
            s.documents
                .catalog
                .facts
                .iter()
                .filter(|(id, _)| id.0.starts_with("steam:"))
                .map(|(id, fact)| (id.0.clone(), fact.title.clone()))
                .collect::<std::collections::BTreeMap<_, _>>(),
        )
    });
    let sets = if let Some(account) = &account {
        let steam_root = platform.ports.registry.steam_install_root()?;
        load_cabinet_sets(
            platform.ports.storage.as_ref(),
            &paths.data_root,
            steam_root.as_deref(),
            account,
            &games,
        )?
    } else {
        Vec::new()
    };
    let platform_sets = current_platform_caches(platform.ports.storage.as_ref(), &paths.data_root)?;
    let other = project_platform_cabinet(&platform_sets, |url| {
        platform_cover(
            platform.ports.storage.as_ref(),
            &paths.data_root,
            &media,
            url,
        )
    })?;
    let mut missing = BTreeSet::new();
    for (cache, view) in platform_sets.iter().zip(&other.games) {
        if view.cover.is_none() {
            if let Some(url) = &cache.cover_url {
                missing.insert(url.clone());
            }
        }
    }
    queue_platform_images(
        window.app_handle(),
        &runtime,
        "cabinet-platform-covers",
        missing,
    );
    let summary = trophies::get_cabinet(sets.iter().map(|(_, _, set)| set));
    let mut counts = dto::CabinetCounts {
        bronze: 0,
        silver: 0,
        gold: 0,
        platinum: summary.platinum_count,
    };
    let mut views = Vec::new();
    let mut recent = Vec::new();
    let mut rarest = Vec::new();
    for (game, title, cache) in &sets {
        views.push(dto::CabinetGame {
            platform: dto::AccountProvider::Steam,
            cover: None,
            gold: cache
                .items
                .iter()
                .filter(|i| i.unlocked && i.tier == trophies::Tier::Gold)
                .count() as u64,
            silver: cache
                .items
                .iter()
                .filter(|i| i.unlocked && i.tier == trophies::Tier::Silver)
                .count() as u64,
            bronze: cache
                .items
                .iter()
                .filter(|i| i.unlocked && i.tier == trophies::Tier::Bronze)
                .count() as u64,
            game_id: game.clone(),
            title: title.clone(),
            unlocked: cache.items.iter().filter(|i| i.unlocked).count() as u64,
            total: cache.items.len() as u64,
            platinum: cache.platinum_awarded,
            platinum_at: cache
                .platinum_awarded_at
                .map(|v| v.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        });
        for item in cache.items.iter().filter(|i| i.unlocked) {
            match item.tier {
                trophies::Tier::Bronze => counts.bronze += 1,
                trophies::Tier::Silver => counts.silver += 1,
                trophies::Tier::Gold => counts.gold += 1,
            }
            let entry = dto::CabinetTrophy {
                platform: dto::AccountProvider::Steam,
                game_title: title.clone(),
                game_id: game.clone(),
                trophy: project(item, None)?,
            };
            if item.unlocked_at.is_some() {
                recent.push(entry.clone());
            }
            if item.global_percent.is_some() {
                rarest.push(entry);
            }
        }
    }
    counts.bronze += other.counts.bronze;
    counts.silver += other.counts.silver;
    counts.gold += other.counts.gold;
    counts.platinum += other.counts.platinum;
    views.extend(other.games);
    recent.extend(other.recent);
    rarest.extend(other.rarest);
    views.sort_by(|a, b| {
        a.platform
            .cmp(&b.platform)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.game_id.cmp(&b.game_id))
    });
    recent.sort_by(|a, b| b.trophy.unlocked_at.cmp(&a.trophy.unlocked_at));
    rarest.sort_by(|a, b| {
        a.trophy
            .global_percent
            .unwrap()
            .total_cmp(&b.trophy.global_percent.unwrap())
    });
    coordinator.read(|s| {
        if s.documents.settings.credentials.steam_id64 != account {
            return Err(
                CoreError::new(ErrorCode::StaleSession, "Steam account changed", true).into(),
            );
        }
        let store = shell_core::accounts::AccountStore::new(
            platform.ports.storage.as_ref(),
            &paths.data_root,
        );
        for cache in platform_sets
            .iter()
            .fold(std::collections::BTreeMap::new(), |mut map, cache| {
                map.insert(cache.provider, cache);
                map
            })
            .into_values()
        {
            if store
                .get(cache.provider)?
                .and_then(|s| s.account_id)
                .as_deref()
                != Some(&cache.account_id)
            {
                return Err(CoreError::new(
                    ErrorCode::StaleSession,
                    "Platform account changed",
                    true,
                )
                .into());
            }
        }
        Ok(dto::Read {
            rev: s.snapshot.rev,
            data: dto::CabinetView {
                points: summary.points + other.points,
                level: 1 + (summary.points + other.points) / 600,
                level_progress: ((summary.points + other.points) % 600) as f64 / 600.0,
                counts,
                games: views,
                recent,
                rarest,
            },
        })
    })
}

#[tauri::command]
pub fn trophies_get_archive(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    game_id: String,
) -> Result<dto::Read<dto::ArchiveView>, IpcError> {
    super::main_only(window.label())?;
    let account = coordinator.read(|s| s.documents.settings.credentials.steam_id64.clone());
    let cache = match &account {
        Some(account) if game_id.starts_with("steam:") => cache_for(
            platform.ports.storage.as_ref(),
            &paths.data_root,
            account,
            &game_id,
        )?,
        _ => None,
    };
    coordinator.read(|s| {
        if s.documents.settings.credentials.steam_id64 != account {
            return Err(
                CoreError::new(ErrorCode::StaleSession, "Steam account changed", true).into(),
            );
        }
        let archive = shell_core::catalog::playtime::archive(
            &s.documents.catalog,
            &GameId(game_id.clone()),
            platform.ports.clock.utc_now(),
            &shell_win::WinLocalCalendar,
        )?;
        let mut timeline = Vec::new();
        if let Some(cache) = cache {
            for item in cache.items.iter().filter(|i| i.unlocked) {
                if let Some(unlocked_at) = item.unlocked_at {
                    timeline.push(dto::ArchiveTimeline {
                        api_name: item.api_name.clone(),
                        unlocked_at: time(unlocked_at)?,
                    });
                }
            }
        }
        timeline.sort_by(|a, b| a.unlocked_at.cmp(&b.unlocked_at));
        Ok(dto::Read {
            rev: s.snapshot.rev,
            data: dto::ArchiveView {
                game_id,
                history_start: archive.history_start.map(time).transpose()?,
                total_playtime_seconds: archive.total_seconds,
                months: archive
                    .months
                    .into_iter()
                    .map(|m| dto::ArchiveMonth {
                        month: format!("{:04}-{:02}", m.year, m.month),
                        seconds: m.seconds,
                    })
                    .collect(),
                hourly_seconds: archive.hours.into_iter().map(|v| v.unwrap_or(0)).collect(),
                timeline,
            },
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_cabinet_and_details_include_psn_without_catalog_and_refresh_preserves_cache() {
        use shell_core::accounts::{AccountProvider, AccountState, AccountStore};
        let root = std::env::temp_dir().join(format!(
            "platform-cabinet-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let mut expected_points = 0;
        for (index, provider) in [
            AccountProvider::Psn,
            AccountProvider::Xbox,
            AccountProvider::Epic,
        ]
        .into_iter()
        .enumerate()
        {
            let account = format!("account{index}");
            AccountStore::new(&fs, &root)
                .set(
                    provider,
                    AccountState {
                        account_id: Some(account.clone()),
                        ..Default::default()
                    },
                )
                .unwrap();
            let tier = ["gold", "silver", "bronze"][index];
            expected_points += [390, 30, 15][index];
            let cache:trophies::PlatformTrophyCache=serde_json::from_value(serde_json::json!({"schema":1,"provider":provider,"accountId":account,"gameId":format!("{}:title",trophies::provider_key(provider)),"title":"Platform Game","coverUrl":null,"fetchedAt":1000,"platinumAwarded":index==0,"platinumAwardedAt":null,"items":[{"apiName":"first","name":"First","description":"","tier":tier,"hidden":false,"unlocked":true,"unlockedAt":1000,"globalPercent":1.0}]})).unwrap();
            trophies::save_platform_cache(&fs, &root, &cache).unwrap();
        }
        assert!(crate::coordinator::StartupDocuments::default()
            .catalog
            .facts
            .is_empty());
        let caches = current_platform_caches(&fs, &root).unwrap();
        assert_eq!(caches.len(), 3);
        let view = project_platform_cabinet(&caches, |_| None).unwrap();
        assert_eq!(view.points, expected_points);
        assert_eq!(view.counts.platinum, 1);
        assert_eq!(view.counts.gold, 1);
        assert_eq!(view.counts.silver, 1);
        assert_eq!(view.counts.bronze, 1);
        assert_eq!(view.recent.len(), 3);
        assert_eq!(view.rarest.len(), 3);
        let psn = trophies::load_platform_cache(
            &fs,
            &root,
            AccountProvider::Psn,
            "account0",
            "psn:title",
        )
        .unwrap()
        .unwrap();
        assert_eq!(view.games[0].game_id, "psn:title");
        assert!(psn.platinum_awarded);
        assert_eq!(project(&psn.items[0], None).unwrap().name, "First");
        let mut old = Some(psn.clone());
        let (live, reason) = apply_platform_refresh(
            &mut old,
            Err(IpcError {
                code: ErrorCode::AccessDenied,
                message: "secret-token https://private.test".into(),
                retryable: false,
            }),
        );
        assert!(!live);
        assert_eq!(old, Some(psn));
        let reason = reason.unwrap();
        assert!(!reason.contains("secret-token") && !reason.contains("https://"));
        let mut none_cache = None;
        let (live_nf, reason_nf) = apply_platform_refresh(
            &mut none_cache,
            Err(IpcError {
                code: ErrorCode::NotFound,
                message: "Platform account request failed".into(),
                retryable: false,
            }),
        );
        assert!(!live_nf);
        assert_eq!(reason_nf.as_deref(), Some("这款游戏暂无在线成就"));
        assert!(trophies::load_platform_cache(
            &fs,
            &root,
            AccountProvider::Psn,
            "other",
            "psn:title"
        )
        .unwrap()
        .is_none());
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    fn binary_object(name: &str, body: &[u8]) -> Vec<u8> {
        let mut result = vec![0];
        result.extend(name.as_bytes());
        result.push(0);
        result.extend(body);
        result.push(8);
        result
    }
    fn binary_text(name: &str, value: &str) -> Vec<u8> {
        let mut result = vec![1];
        result.extend(name.as_bytes());
        result.push(0);
        result.extend(value.as_bytes());
        result.push(0);
        result
    }
    fn fixture_schema(app: &str, title: &str) -> Vec<u8> {
        let bit = binary_object("0", &binary_text("name", "ACH"));
        let stats = binary_object("stats", &binary_object("1", &binary_object("bits", &bit)));
        [
            binary_object(app, &[binary_text("gamename", title), stats].concat()),
            vec![8],
        ]
        .concat()
    }
    #[test]
    fn cabinet_combines_saved_and_offline_games_with_schema_title() {
        let root = std::env::temp_dir().join(format!(
            "cabinet-{}",
            crate::commands::power::token().unwrap()
        ));
        let steam = root.join("steam");
        let stats = steam.join("appcache/stats");
        std::fs::create_dir_all(&stats).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.join("data")).unwrap();
        let account = "76561197960265729";
        for app in ["1", "2"] {
            std::fs::write(
                stats.join(format!("UserGameStatsSchema_{app}.bin")),
                fixture_schema(app, "Offline Title"),
            )
            .unwrap();
            std::fs::write(
                stats.join(format!("UserGameStats_1_{app}.bin")),
                [binary_object("cache", &[]), vec![8]].concat(),
            )
            .unwrap();
        }
        let cached: trophies::TrophyCache = serde_json::from_value(serde_json::json!({"schema":1,"steamId64":account,"appId":"1","fetchedAt":0,"baselineImported":true,"platinumAwarded":false,"items":[{"apiName":"SAVED","name":"Saved Achievement","description":"","tier":"bronze","hidden":false,"unlocked":false,"unlockedAt":null,"globalPercent":null}]})).unwrap();
        shell_core::storage_io::save_document(
            &fs,
            &root.join("data/trophies").join(account).join("1.json"),
            &cached,
        )
        .unwrap();
        let sets = load_cabinet_sets(
            &fs,
            &root.join("data"),
            Some(&steam),
            account,
            &[("steam:1".to_string(), "Installed Title".to_string())].into(),
        )
        .unwrap();
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].1.as_deref(), Some("Installed Title"));
        assert_eq!(sets[0].2.items[0].api_name, "SAVED");
        assert_eq!(sets[1].1.as_deref(), Some("Offline Title"));
        assert_eq!(sets[1].2.items[0].api_name, "ACH");
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn real_cabinet_aggregation_when_requested() {
        let Some(root) = std::env::var_os("MODULAR_SHELL_TEST_STEAM_ROOT") else {
            return;
        };
        let steam = std::path::PathBuf::from(root);
        let accounts = shell_core::scanners::parse_loginusers(
            &std::fs::read_to_string(steam.join("config/loginusers.vdf")).unwrap(),
        )
        .unwrap();
        let temp = std::env::temp_dir().join(format!(
            "cabinet-real-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = shell_win::fs::WinStorageFs::new(temp.clone()).unwrap();
        let start = std::time::Instant::now();
        let sets = load_cabinet_sets(
            &fs,
            &temp,
            Some(&steam),
            &accounts[0].steam_id64,
            &Default::default(),
        )
        .unwrap();
        eprintln!(
            "Cabinet aggregation: {} games, {} achievements, {:?}",
            sets.len(),
            sets.iter()
                .map(|(_, _, set)| set.items.len())
                .sum::<usize>(),
            start.elapsed()
        );
        assert!(!sets.is_empty());
        drop(fs);
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn cache_is_confined_to_the_current_account() {
        let root = std::env::temp_dir().join(format!(
            "trophy-w34-{}",
            crate::commands::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let account = "12345678901234567";
        let path = root.join("trophies").join(account).join("1.json");
        let cache = trophies::TrophyCache {
            schema: 1,
            steam_id64: account.into(),
            app_id: "1".into(),
            fetched_at: 0,
            baseline_imported: true,
            items: vec![],
            platinum_awarded: false,
            platinum_awarded_at: None,
            known_unlocks: Default::default(),
        };
        shell_core::storage_io::save_document(&fs, &path, &cache).unwrap();
        assert!(cache_for(&fs, &root, account, "steam:1").unwrap().is_some());
        assert!(cache_for(&fs, &root, "11111111111111111", "steam:1")
            .unwrap()
            .is_none());
        assert!(cache_for(&fs, &root, "../outside", "steam:1").is_err());
        assert!(cache_for(&fs, &root, account, "steam:../1").is_err());
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn trophy_notice_commits_synchronously_and_reports_write_failure() {
        use crate::coordinator::{
            project_documents, CoordinatorState, ProjectionInputs, StartupDocuments,
        };
        let root = std::env::temp_dir().join(format!(
            "trophy-notice-{}",
            crate::commands::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let credentials = SteamCredentials {
            steam_id64: "12345678901234567".into(),
            api_key: "key".into(),
        };
        let mut docs = StartupDocuments::default();
        docs.settings.credentials.steam_id64 = Some(credentials.steam_id64.clone());
        docs.settings.credentials.steam_api_key = Some(credentials.api_key.clone());
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let item: trophies::TrophyItem = serde_json::from_value(serde_json::json!({
            "apiName": "unlock", "name": "Unlocked", "description": "", "tier": "bronze",
            "hidden": false, "unlocked": true, "unlockedAt": 0, "globalPercent": 2.0
        }))
        .unwrap();
        // The target is a directory, injecting a real write failure before any icon work.
        let mut diagnostic = String::new();
        let saved = persist_trophy_notices(
            &coordinator,
            &fs,
            &root,
            &credentials,
            "steam:1",
            std::slice::from_ref(&item),
            0,
        );
        assert!(super::super::notifications::notice_save_outcome(
            saved,
            super::super::notifications::NoticeSource::Trophy,
            |message| {
                diagnostic = message.into();
                Ok(())
            }
        )
        .is_none());
        assert_eq!(diagnostic, "Trophy notification could not be saved");
        assert!(
            !diagnostic.contains(&credentials.api_key)
                && !diagnostic.contains(&credentials.steam_id64)
        );
        assert_eq!(coordinator.snapshot().unread_notice_count, 0);
        let path = root.join("notifications.json");
        assert!(persist_trophy_notices(
            &coordinator,
            &fs,
            &path,
            &credentials,
            "steam:1",
            std::slice::from_ref(&item),
            0
        )
        .unwrap()
        .is_some());
        let shell_core::storage_io::LoadedDocument::Loaded { value, .. } =
            shell_core::storage_io::load_document::<shell_core::notifications::Notifications>(
                &fs, &path, 1,
            )
            .unwrap()
        else {
            panic!("missing persisted notice")
        };
        assert_eq!(value.notices.len(), 1);
        let wrong_key = SteamCredentials {
            api_key: "changed".into(),
            ..credentials
        };
        assert!(persist_trophy_notices(
            &coordinator,
            &fs,
            &path,
            &wrong_key,
            "steam:1",
            &[item],
            0
        )
        .is_err());
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
