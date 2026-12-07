use super::{game_access, invalid, main_only, CommandPaths};
use crate::{
    coordinator::AppCoordinator,
    dto::{CollectionView, Commit, InvalidatedDomain, Read},
    error::IpcError,
};
use serde::{Deserialize, Serialize};
use shell_core::{
    catalog::{self, Catalog, Collection},
    error::{CoreError, ErrorCode},
    ids::{CollectionId, GameId},
    ports::StorageFs,
    storage_io::save_document,
};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tauri::{Emitter, Manager, State, WebviewWindow};

const NOTE_LIMIT: usize = 64 * 1024;
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Coalesces callers that arrived while a scan was in progress, including errors.
type RefreshResult = Result<Read<crate::dto::LibraryRefreshResult>, IpcError>;
type RefreshCache = Option<(std::time::Instant, RefreshResult)>;
#[derive(Default)]
pub struct LibraryRefreshRuntime {
    last: Mutex<RefreshCache>,
    store_refreshing: std::sync::atomic::AtomicBool,
    store_attempts: Mutex<std::collections::BTreeMap<String, std::time::Instant>>,
    owned: Mutex<
        Option<(
            std::time::Instant,
            shell_core::settings::Credentials,
            Vec<shell_core::scanners::OwnedGame>,
        )>,
    >,
}
impl LibraryRefreshRuntime {
    fn run(
        &self,
        requested: std::time::Instant,
        scan: impl FnOnce() -> Result<Read<crate::dto::LibraryRefreshResult>, IpcError>,
    ) -> Result<Read<crate::dto::LibraryRefreshResult>, IpcError> {
        let mut last = self.last.lock().expect("library refresh lock poisoned");
        if let Some((finished, result)) = last.as_ref() {
            if requested <= *finished {
                return result.clone();
            }
        }
        let result = scan();
        *last = Some((std::time::Instant::now(), result.clone()));
        result
    }
    fn owned_games(
        &self,
        api: &dyn shell_core::ports::SteamApi,
        credentials: &shell_core::settings::Credentials,
    ) -> Result<Vec<shell_core::scanners::OwnedGame>, IpcError> {
        let mut cache = self.owned.lock().expect("owned games cache poisoned");
        if let Some((at, key, games)) = cache.as_ref() {
            if key == credentials && at.elapsed() < std::time::Duration::from_secs(600) {
                return Ok(games.clone());
            }
        }
        let credentials_value = shell_core::ports::SteamCredentials {
            api_key: credentials.steam_api_key.clone().ok_or_else(invalid)?,
            steam_id64: credentials.steam_id64.clone().ok_or_else(invalid)?,
        };
        let response = tauri::async_runtime::block_on(api.owned(&credentials_value))?;
        let games = parse_owned_games(&response)?;
        *cache = Some((
            std::time::Instant::now(),
            credentials.clone(),
            games.clone(),
        ));
        Ok(games)
    }
}

fn parse_owned_games(bytes: &[u8]) -> Result<Vec<shell_core::scanners::OwnedGame>, IpcError> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let response = value
        .get("response")
        .and_then(|v| v.as_object())
        .ok_or_else(invalid)?;
    let count = response
        .get("game_count")
        .and_then(|v| v.as_u64())
        .ok_or_else(invalid)?;
    let games = match response.get("games").and_then(|v| v.as_array()) {
        Some(games) => games,
        None if count == 0 => return Ok(Vec::new()),
        None => return Err(invalid()),
    };
    if count != games.len() as u64 {
        return Err(invalid());
    }
    let mut result = Vec::with_capacity(games.len());
    for game in games {
        let app_id = game
            .get("appid")
            .and_then(|v| v.as_u64())
            .filter(|id| *id != 0)
            .ok_or_else(invalid)?;
        let name = game
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(invalid)?;
        result.push(shell_core::scanners::OwnedGame {
            app_id: app_id.to_string(),
            name: name.to_string(),
        });
    }
    Ok(result)
}

fn merge_platform_owned(
    batch: &mut shell_core::scanners::ScanBatch,
    rows: &[serde_json::Value],
) -> Result<(), IpcError> {
    use shell_core::{
        accounts::AccountProvider,
        catalog::{GameFact, LaunchMetadata},
        ports::Platform,
        trophies,
    };
    let provider = match batch.platform {
        Platform::Epic => AccountProvider::Epic,
        Platform::Xbox => AccountProvider::Xbox,
        _ => return Err(invalid()),
    };
    let normalized = |title: &str| {
        title
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let mut ids: BTreeSet<_> = batch.games.iter().map(|g| g.source_id.clone()).collect();
    let mut titles: BTreeSet<_> = batch.games.iter().map(|g| normalized(&g.title)).collect();
    for row in rows {
        let source = row["source_id"].as_str().ok_or_else(invalid)?;
        let title = row["title"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(invalid)?;
        let key = trophies::provider_key(provider);
        trophies::platform_cache_path(
            std::path::Path::new("data"),
            provider,
            "identity",
            &format!("{key}:{source}"),
        )?;
        if ids.contains(source) {
            continue;
        }
        if provider == AccountProvider::Xbox && titles.contains(&normalized(title)) {
            if let Some(local) = batch
                .games
                .iter_mut()
                .find(|g| normalized(&g.title) == normalized(title))
            {
                // Keep the installed package identity and launch metadata. The online
                // title ID links this fact to its trophy cache without duplicating it.
                local.source_id = source.to_owned();
            }
            ids.insert(source.to_owned());
            continue;
        }
        ids.insert(source.to_owned());
        titles.insert(normalized(title));
        let launch = if provider == AccountProvider::Epic {
            LaunchMetadata::Epic {
                namespace: row["service"].as_str().ok_or_else(invalid)?.into(),
                catalog_item_id: source.into(),
                app_name: row["app_name"].as_str().ok_or_else(invalid)?.into(),
            }
        } else {
            LaunchMetadata::Xbox {
                aumid: String::new(),
            }
        };
        batch.games.push(GameFact {
            id: GameId(format!("{key}:{source}")),
            platform: batch.platform,
            source_id: source.into(),
            title: title.into(),
            tags: vec![],
            description: None,
            developers: vec![],
            publishers: vec![],
            release_date: None,
            metacritic: None,
            zh_supported: false,
            zh_audio: false,
            controller_support: None,
            modes: vec![],
            required_age: None,
            dlc_count: 0,
            installed: false,
            install_root: None,
            install_bytes: None,
            launch,
            assets: Default::default(),
        });
    }
    Ok(())
}

pub(super) fn media_urls(games: &[crate::dto::GameView]) -> Vec<&str> {
    let mut urls = Vec::new();
    for game in games {
        for item in [
            game.media.cover.as_deref(),
            game.media.hero.as_deref(),
            game.media.logo.as_deref(),
            game.media.trailer.as_deref(),
            game.media.theme.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            urls.push(item);
        }
        for wp in &game.media.wallpapers {
            urls.push(wp.as_str());
        }
        for track in &game.media.tracks {
            urls.push(track.url.as_str());
        }
    }
    urls
}

pub(super) fn revocable_media_urls<'a>(
    games: &'a [crate::dto::GameView],
    docs: &crate::coordinator::StartupDocuments,
) -> Vec<&'a str> {
    let screenshots: BTreeSet<_> = games
        .iter()
        .filter_map(|game| {
            docs.catalog
                .overrides
                .get(&GameId(game.id.clone()))
                .and_then(|value| value.assets.get("background"))
                .filter(|asset| asset.starts_with("capture:"))
                .and(game.media.hero.as_deref())
        })
        .collect();
    media_urls(games)
        .into_iter()
        .filter(|url| !screenshots.contains(url))
        .collect()
}

pub(super) fn replace_scanned_media(
    tx: &mut crate::media_proto::MediaTransaction<'_>,
    prepared: crate::PreparedMedia,
    projections: &mut std::collections::BTreeMap<GameId, crate::coordinator::GameProjection>,
    capture_backgrounds: &BTreeSet<GameId>,
    damaged: &mut bool,
) {
    for (id, assets) in prepared {
        if let Some(game) = projections.get_mut(&id) {
            let mut register = |value: Option<shell_core::ports::AssetDescriptor>| {
                value.and_then(|asset| match tx.register(asset, true) {
                    Ok(url) => Some(url),
                    Err(_) => {
                        *damaged = true;
                        None
                    }
                })
            };
            game.media.cover = register(assets.cover);
            // Capture previews may share this handle outside the game projection.
            if !capture_backgrounds.contains(&id)
                || game.media.hero.is_none()
                || assets.hero.is_none()
            {
                game.media.hero = register(assets.hero);
            }
            game.media.logo = register(assets.logo);
            game.media.trailer = register(assets.trailer);
            game.media.theme = register(assets.theme);
            game.media.wallpapers = assets
                .wallpapers
                .into_iter()
                .filter_map(|asset| register(Some(asset)))
                .collect();
            game.media.tracks = assets
                .tracks
                .into_iter()
                .filter_map(|(title, source, asset)| {
                    register(Some(asset)).map(|url| crate::dto::GameTrack { title, url, source })
                })
                .collect();
        }
    }
}

fn refresh_library(
    app: &tauri::AppHandle,
) -> Result<Read<crate::dto::LibraryRefreshResult>, IpcError> {
    use crate::{
        coordinator::ProjectionInputs,
        dto::{Completeness, DiagnosticView, GameMedia, LibraryRefreshResult, PlatformRefresh},
    };
    use shell_core::{
        ports::Platform,
        scanners::{self, ScanBatch},
    };
    super::settings::discover_steam_account(app)?;
    let coordinator = app.state::<AppCoordinator>();
    let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
    let paths = app.state::<CommandPaths>();
    let media = app.state::<Arc<crate::media_proto::MediaRegistry>>();
    let (mut docs, old_snapshot) =
        coordinator.read(|state| (state.documents.clone(), state.snapshot.clone()));
    let original = docs.clone();
    let sources = docs.settings.platform_sources.clone();
    let fs = platform.ports.storage.as_ref();
    let account_vault = app.state::<Arc<shell_win::dpapi::SecretVault>>();
    let cloud_sessions = [
        shell_core::accounts::AccountProvider::Steam,
        shell_core::accounts::AccountProvider::Epic,
        shell_core::accounts::AccountProvider::Xbox,
    ]
    .into_iter()
    .map(|provider| {
        Ok((
            provider,
            account_vault.get(super::accounts::secret_key(provider))?,
        ))
    })
    .collect::<Result<Vec<_>, IpcError>>()?;
    let mut batches = Vec::new();
    let mut owned_failed = false;
    let mut cloud_playtime: Option<
        std::collections::BTreeMap<String, shell_core::scanners::SteamPlaytime>,
    > = None;
    if sources.steam {
        let mut batch = match platform.ports.registry.steam_install_root() {
            Ok(Some(root)) => scanners::scan_steam(fs, &root),
            _ => ScanBatch {
                platform: Platform::Steam,
                completeness: scanners::Completeness::Failed,
                games: vec![],
                downloads: vec![],
                diagnostics: vec!["Steam location unavailable".into()],
            },
        };
        let account_vault = app.state::<Arc<shell_win::dpapi::SecretVault>>();
        let session = account_vault.get("steam_login_secure")?;
        let cached_games = session
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(shell_core::accounts::parse_steam_login_secure)
            .filter(|(id, _)| docs.settings.credentials.steam_id64.as_deref() == Some(id))
            .and_then(|(id, _)| {
                fs.read_limited(
                    &paths
                        .data_root
                        .join("accounts")
                        .join(format!("steam_{id}_games.json")),
                    8 * 1024 * 1024,
                )
                .ok()
            })
            .and_then(|bytes| {
                serde_json::from_slice::<Vec<shell_core::accounts::SteamWebOwnedGame>>(&bytes).ok()
            });
        if let Some(games) = cached_games {
            let owned: Vec<_> = games
                .iter()
                .map(|game| shell_core::scanners::OwnedGame {
                    app_id: game.app_id.clone(),
                    name: game.name.clone(),
                })
                .collect();
            scanners::merge_owned(&mut batch, &owned)?;
            let records = games
                .into_iter()
                .map(|game| {
                    (
                        game.app_id,
                        shell_core::scanners::SteamPlaytime {
                            seconds: game.playtime_seconds,
                            last_played_at: None,
                        },
                    )
                })
                .collect();
            // Merge after scan reconciliation below, when new cloud facts exist.
            cloud_playtime = Some(records);
        } else if docs.settings.auto_sync_owned_steam {
            let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
            match runtime.owned_games(
                platform.ports.steam_api.as_ref(),
                &docs.settings.credentials,
            ) {
                Ok(games) => scanners::merge_owned(&mut batch, &games)?,
                Err(_) => owned_failed = true,
            }
        }
        batches.push(batch);
    }
    if sources.epic {
        if let Some(root) = std::env::var_os("ProgramData") {
            batches.push(scanners::scan_epic(
                fs,
                &std::path::PathBuf::from(root).join("Epic/EpicGamesLauncher/Data/Manifests"),
            ));
        } else {
            batches.push(ScanBatch {
                platform: Platform::Epic,
                completeness: scanners::Completeness::Failed,
                games: vec![],
                downloads: vec![],
                diagnostics: vec!["Epic location unavailable".into()],
            });
        }
    }
    if sources.xbox {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        let drives = unsafe { GetLogicalDrives() };
        let roots: Vec<_> = (0..26)
            .filter(|i| drives & (1 << i) != 0)
            .map(|i| std::path::PathBuf::from(format!("{}:\\XboxGames", (b'A' + i as u8) as char)))
            .collect();
        batches.push(scanners::scan_xbox(
            fs,
            platform.ports.installed_apps.as_ref(),
            &roots,
        ));
    }
    let mut result = LibraryRefreshResult {
        platforms: vec![],
        diagnostics: vec![],
    };
    for (provider, session) in &cloud_sessions {
        if session.is_none() && *provider != shell_core::accounts::AccountProvider::Steam {
            let source = if *provider == shell_core::accounts::AccountProvider::Epic {
                Platform::Epic
            } else {
                Platform::Xbox
            };
            docs.catalog
                .facts
                .retain(|_, fact| fact.platform != source || fact.installed);
        }
    }
    for mut batch in batches {
        if let Some(provider) = match batch.platform {
            Platform::Epic => Some(shell_core::accounts::AccountProvider::Epic),
            Platform::Xbox => Some(shell_core::accounts::AccountProvider::Xbox),
            _ => None,
        } {
            let session = &cloud_sessions
                .iter()
                .find(|(p, _)| *p == provider)
                .expect("cloud platform")
                .1;
            if session.is_some() {
                if let Some(account) = shell_core::accounts::AccountStore::new(fs, &paths.data_root)
                    .get(provider)?
                    .and_then(|s| s.account_id)
                {
                    merge_platform_owned(
                        &mut batch,
                        &super::accounts::read_platform_games(
                            fs,
                            &paths.data_root,
                            provider,
                            &account,
                        )?,
                    )?;
                }
            }
            let seen: BTreeSet<_> = batch.games.iter().map(|g| g.id.clone()).collect();
            docs.catalog.facts.retain(|id, fact| {
                fact.platform != batch.platform || fact.installed || seen.contains(id)
            });
        }
        let completeness = match batch.completeness {
            scanners::Completeness::Complete => Completeness::Complete,
            scanners::Completeness::Partial => Completeness::Partial,
            scanners::Completeness::Failed => Completeness::Failed,
        };
        let source = match batch.platform {
            Platform::Steam => "steam",
            Platform::Epic => "epic",
            Platform::Xbox => "xbox",
            Platform::Local => "local",
        };
        if !batch.diagnostics.is_empty() {
            result.diagnostics.push(DiagnosticView {
                source: source.into(),
                code: "scan_incomplete".into(),
                message: "Some platform information could not be read".into(),
            });
        }
        result.platforms.push(PlatformRefresh {
            source: batch.platform,
            completeness,
        });
        if batch.platform == Platform::Steam {
            for fact in &mut batch.games {
                if let Some(previous) = docs.catalog.facts.get(&fact.id) {
                    fact.tags = previous.tags.clone();
                    fact.description = previous.description.clone();
                    fact.developers = previous.developers.clone();
                    fact.publishers = previous.publishers.clone();
                    fact.release_date = previous.release_date.clone();
                    fact.metacritic = previous.metacritic;
                    fact.zh_supported = previous.zh_supported;
                    fact.zh_audio = previous.zh_audio;
                    fact.controller_support = previous.controller_support.clone();
                    fact.modes = previous.modes.clone();
                    fact.required_age = previous.required_age;
                    fact.dlc_count = previous.dlc_count;
                }
            }
        }
        catalog::reconcile_scan(
            &mut docs.catalog,
            batch.platform,
            batch.is_complete(),
            batch.games,
        )?;
    }
    if let Some(records) = cloud_playtime {
        catalog::playtime::merge_steam_baseline(&mut docs.catalog, &records);
    }
    if sources.steam {
        if let (Some(account), Ok(Some(root))) = (
            docs.settings
                .credentials
                .steam_id64
                .as_deref()
                .and_then(scanners::account_id32),
            platform.ports.registry.steam_install_root(),
        ) {
            let path = root
                .join("userdata")
                .join(account.to_string())
                .join("config")
                .join("localconfig.vdf");
            match fs.read_limited(&path, 8 * 1024 * 1024) {
                Ok(bytes) => match std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| scanners::parse_localconfig(text).ok())
                {
                    Some(playtime) => {
                        catalog::playtime::merge_steam_baseline(&mut docs.catalog, &playtime)
                    }
                    None => result.diagnostics.push(DiagnosticView {
                        source: "steam".into(),
                        code: "localconfig_invalid".into(),
                        message: "Steam playtime data is invalid".into(),
                    }),
                },
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(_) => result.diagnostics.push(DiagnosticView {
                    source: "steam".into(),
                    code: "localconfig_unavailable".into(),
                    message: "Steam playtime could not be read".into(),
                }),
            }
        }
    }
    if owned_failed {
        result.diagnostics.push(DiagnosticView {
            source: "steam".into(),
            code: "owned_unavailable".into(),
            message: "Owned Steam games could not be refreshed".into(),
        });
    }
    let old_games: std::collections::BTreeMap<_, _> = old_snapshot
        .games
        .iter()
        .map(|g| (GameId(g.id.clone()), g))
        .collect();
    let mut projections = std::collections::BTreeMap::new();
    let capture_backgrounds: BTreeSet<_> = docs
        .catalog
        .overrides
        .iter()
        .filter(|(_, value)| {
            value
                .assets
                .get("background")
                .is_some_and(|asset| asset.starts_with("capture:"))
        })
        .map(|(id, _)| id.clone())
        .collect();
    let mut cached_projections =
        crate::coordinator::initial_game_projections(fs, &paths.data_root, &docs)?;
    let steam_root = platform.ports.registry.steam_install_root().ok().flatten();
    for id in docs.catalog.facts.keys() {
        let old = old_games.get(id);
        let mut projection = cached_projections.remove(id).ok_or_else(invalid)?;
        projection.media = old.map_or_else(GameMedia::default, |game| game.media.clone());
        projections.insert(id.clone(), projection);
    }
    if let Some(root) = steam_root.as_deref() {
        crate::coordinator::add_local_trophy_projections(fs, root, &docs, &mut projections);
    }
    for (id, projection) in &mut projections {
        if let Some(old) = old_games.get(id) {
            projection.platinum |= old.platinum;
            if projection.trophy_progress.is_none() {
                projection.trophy_progress = old.trophy_progress.clone();
            }
        }
    }
    let (prepared, mut media_damaged) =
        crate::prepare_game_media(platform.as_ref(), &paths.data_root, &docs, &projections)
            .map_err(|_| {
                IpcError::from(CoreError::new(
                    ErrorCode::Io,
                    "Cannot prepare library artwork",
                    true,
                ))
            })?;
    let mut library_changed = false;
    let commit = coordinator.commit_with_media(
        media.as_ref(),
        |state, tx| {
            for (provider, session) in &cloud_sessions {
                if account_vault.get(super::accounts::secret_key(*provider))? != *session {
                    return Err(CoreError::new(
                        ErrorCode::StaleSession,
                        "Account changed during scan",
                        true,
                    )
                    .into());
                }
            }
            let current = &state.documents;
            if state.snapshot.games != old_snapshot.games
                || current.settings != original.settings
                || current.catalog.facts != original.catalog.facts
                || current.catalog.overrides != original.catalog.overrides
                || current.catalog.collections != original.catalog.collections
                || current.catalog.manual_games != original.catalog.manual_games
            {
                return Err(CoreError::new(
                    ErrorCode::StaleSession,
                    "Library changed during scan",
                    true,
                )
                .into());
            }
            replace_scanned_media(
                tx,
                prepared,
                &mut projections,
                &capture_backgrounds,
                &mut media_damaged,
            );
            let projected = crate::coordinator::project_documents(
                &docs,
                ProjectionInputs {
                    games: projections,
                    controllers: old_snapshot.controllers.clone(),
                    downloads: old_snapshot.downloads.clone(),
                    online: old_snapshot.online,
                },
            )?;
            tx.sync_game_assets(
                revocable_media_urls(&old_snapshot.games, &original),
                media_urls(&projected.games),
            );
            library_changed = state.documents.catalog.facts != docs.catalog.facts
                || state.snapshot.games != projected.games;
            state.documents.catalog = docs.catalog;
            state.snapshot.games = projected.games;
            Ok(library_changed)
        },
        |state| {
            save_document(
                fs,
                &paths.data_root.join("catalog.json"),
                &state.documents.catalog,
            )?;
            Ok(())
        },
        vec![InvalidatedDomain::Storage],
    )?;
    if media_damaged {
        result.diagnostics.push(DiagnosticView {
            source: "media".into(),
            code: "media_unavailable".into(),
            message: "Some game media could not be loaded".into(),
        });
    }
    if library_changed {
        app.state::<Arc<super::downloads::StorageRuntime>>()
            .invalidate();
    }
    if library_changed || !result.diagnostics.is_empty() {
        let _ = app.emit(
            "library:changed",
            serde_json::json!({"rev": commit.rev, "diagnostics": result.diagnostics}),
        );
    }
    if sources.steam {
        start_store_metadata(app.clone());
    }
    Ok(Read {
        rev: commit.rev,
        data: result,
    })
}

fn apply_store_metadata(
    state: &mut crate::coordinator::CoordinatorState,
    updates: Vec<(GameId, String, shell_core::steam_store::StoreMetadata)>,
) -> bool {
    let mut changed = false;
    for (id, app_id, metadata) in updates {
        if let Some(fact) = state.documents.catalog.facts.get_mut(&id) {
            if fact.platform == shell_core::ports::Platform::Steam && fact.source_id == app_id {
                if fact.tags != metadata.genres
                    || fact.description != metadata.description
                    || fact.developers != metadata.developers
                    || fact.publishers != metadata.publishers
                    || fact.release_date != metadata.release_date
                    || fact.metacritic != metadata.metacritic
                    || fact.zh_supported != metadata.zh_supported
                    || fact.zh_audio != metadata.zh_audio
                    || fact.controller_support != metadata.controller_support
                    || fact.modes != metadata.modes
                    || fact.required_age != metadata.required_age
                    || fact.dlc_count != metadata.dlc_count
                {
                    fact.tags = metadata.genres.clone();
                    fact.description = metadata.description.clone();
                    fact.developers = metadata.developers.clone();
                    fact.publishers = metadata.publishers.clone();
                    fact.release_date = metadata.release_date.clone();
                    fact.metacritic = metadata.metacritic;
                    fact.zh_supported = metadata.zh_supported;
                    fact.zh_audio = metadata.zh_audio;
                    fact.controller_support = metadata.controller_support.clone();
                    fact.modes = metadata.modes.clone();
                    fact.required_age = metadata.required_age;
                    fact.dlc_count = metadata.dlc_count;
                    changed = true;
                }
                if let Some(game) = state.snapshot.games.iter_mut().find(|game| game.id == id.0) {
                    if game.genres != metadata.genres
                        || game.description != metadata.description
                        || game.developers != metadata.developers
                        || game.publishers != metadata.publishers
                        || game.release_date != metadata.release_date
                        || game.metacritic != metadata.metacritic
                        || game.zh_supported != metadata.zh_supported
                        || game.zh_audio != metadata.zh_audio
                        || game.controller_support != metadata.controller_support
                        || game.modes != metadata.modes
                        || game.required_age != metadata.required_age
                        || game.dlc_count != metadata.dlc_count
                    {
                        game.genres = metadata.genres;
                        game.description = metadata.description;
                        game.developers = metadata.developers;
                        game.publishers = metadata.publishers;
                        game.release_date = metadata.release_date;
                        game.metacritic = metadata.metacritic;
                        game.zh_supported = metadata.zh_supported;
                        game.zh_audio = metadata.zh_audio;
                        game.controller_support = metadata.controller_support;
                        game.modes = metadata.modes;
                        game.required_age = metadata.required_age;
                        game.dlc_count = metadata.dlc_count;
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}
fn start_store_metadata(app: tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    let runtime = app.state::<Arc<LibraryRefreshRuntime>>().inner().clone();
    if runtime
        .store_refreshing
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    std::thread::spawn(move || {
        let coordinator = app.state::<AppCoordinator>();
        let mut ids = coordinator.read(|s| {
            s.documents
                .catalog
                .facts
                .values()
                .filter(|f| f.platform == shell_core::ports::Platform::Steam && f.installed)
                .map(|f| (f.id.clone(), f.source_id.clone()))
                .collect::<Vec<_>>()
        });
        {
            let now = std::time::Instant::now();
            let mut attempts = runtime
                .store_attempts
                .lock()
                .expect("store attempts lock poisoned");
            let current: BTreeSet<_> = ids.iter().map(|(_, app)| app.clone()).collect();
            attempts.retain(|app, _| current.contains(app));
            ids.retain(|(_, app)| {
                attempts.get(app).is_none_or(|at| {
                    now.duration_since(*at) >= std::time::Duration::from_secs(3600)
                })
            });
            for (_, app) in &ids {
                attempts.insert(app.clone(), now);
            }
        }
        if ids.is_empty() {
            runtime.store_refreshing.store(false, Ordering::Release);
            return;
        }
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let paths = app.state::<CommandPaths>();
        for chunk in ids.chunks(16) {
            let results = std::sync::Mutex::new(Vec::new());
            std::thread::scope(|scope| {
                for group in chunk.chunks(4) {
                    let results = &results;
                    let api = platform.ports.steam_api.clone();
                    scope.spawn(move || {
                        for (id, app_id) in group {
                            if let Ok(bytes) =
                                tauri::async_runtime::block_on(api.store_appdetails(app_id))
                            {
                                if let Ok(metadata) = serde_json::from_slice::<
                                    shell_core::steam_store::StoreMetadata,
                                >(&bytes)
                                {
                                    results.lock().expect("store results lock poisoned").push((
                                        id.clone(),
                                        app_id.clone(),
                                        metadata,
                                    ));
                                }
                            }
                        }
                    });
                }
            });
            let updates = results.into_inner().expect("store results lock poisoned");
            if updates.is_empty() {
                continue;
            }
            if let Err(error) = coordinator.commit(
                |state| Ok(apply_store_metadata(state, updates)),
                |state| {
                    save_document(
                        platform.ports.storage.as_ref(),
                        &paths.data_root.join("catalog.json"),
                        &state.documents.catalog,
                    )?;
                    Ok(())
                },
                vec![],
            ) {
                eprintln!("Steam store metadata update failed: {}", error.message);
            }
        }
        super::plugins::start_media_sync(app.clone(), None, true);
        runtime.store_refreshing.store(false, Ordering::Release);
    });
}

fn steam_running(processes: &[shell_core::ports::ProcessInfo]) -> bool {
    processes.iter().any(|p| {
        p.executable
            .as_ref()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("steam.exe"))
    })
}
pub(crate) fn start_automatic_refresh(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        if let Err(error) = super::settings::discover_steam_account(&app) {
            eprintln!("Steam account discovery failed: {}", error.message);
        }
        let coordinator = app.state::<AppCoordinator>();
        let (enabled, auto_start) = coordinator.read(|s| {
            (
                s.documents.settings.platform_sources.steam,
                s.documents.settings.auto_start_steam,
            )
        });
        let platform = app.state::<Arc<shell_win::platform::WinPlatform>>();
        let mut launched = false;
        if enabled && auto_start {
            let already_running = platform
                .ports
                .processes
                .snapshot()
                .map(|processes| steam_running(&processes));
            match already_running {
                Ok(false) => {
                    if let Ok(Some(root)) = platform.ports.registry.steam_install_root() {
                        if let (Ok(root), Ok(exe)) = (
                            std::fs::canonicalize(&root),
                            std::fs::canonicalize(root.join("steam.exe")),
                        ) {
                            if exe.parent() == Some(root.as_path()) {
                                match std::process::Command::new(exe).arg("-silent").spawn() {
                                    Ok(_) => launched = true,
                                    Err(error) => eprintln!("Steam launch failed: {error}"),
                                }
                            }
                        }
                    }
                }
                Err(error) => eprintln!("Steam process check failed: {error}"),
                Ok(true) => {}
            }
        }
        {
            let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
            if let Err(error) = runtime.run(std::time::Instant::now(), || refresh_library(&app)) {
                eprintln!("Initial library refresh failed: {}", error.message);
            }
        }
        if enabled {
            super::accounts::start_automatic_sync(app.clone());
        }
        if launched {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
            if let Err(error) = runtime.run(std::time::Instant::now(), || refresh_library(&app)) {
                eprintln!("Steam startup refresh failed: {}", error.message);
            }
        }
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            let Some(coordinator) = app.try_state::<AppCoordinator>() else {
                break;
            };
            if coordinator.read(|state| {
                state.snapshot.presentation_mode == crate::dto::PresentationMode::GameForeground
            }) {
                continue;
            }
            let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
            if let Err(error) = runtime.run(std::time::Instant::now(), || refresh_library(&app)) {
                eprintln!("Automatic library refresh failed: {}", error.message);
            }
        }
    });
}

#[tauri::command]
pub async fn library_refresh(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Read<crate::dto::LibraryRefreshResult>, IpcError> {
    main_only(window.label())?;
    let requested = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
        runtime.run(requested, || refresh_library(&app))
    })
    .await
    .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "Library scan failed", true)))?
}

pub(crate) fn refresh_account_library(app: &tauri::AppHandle) -> Result<(), IpcError> {
    let runtime = app.state::<Arc<LibraryRefreshRuntime>>();
    runtime.run(std::time::Instant::now(), || refresh_library(app))?;
    Ok(())
}

#[derive(Default)]
pub struct LocalCandidates(Mutex<Option<shell_core::scanners::LocalScan>>);

#[tauri::command]
pub fn local_browse_dir(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    candidates: State<'_, LocalCandidates>,
    dir: Option<String>,
    cursor: Option<String>,
) -> Result<Read<crate::dto::DirectoryPage>, IpcError> {
    use crate::dto::{DirectoryEntry, DirectoryEntryKind, DirectoryPage};
    use shell_core::scanners::{Completeness, LocalCandidate, LocalScan};
    main_only(window.label())?;
    let Some(dir) = dir else {
        if cursor.is_some() {
            return Err(invalid());
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        let drives = unsafe { GetLogicalDrives() };
        let entries = (0..26)
            .filter(|i| drives & (1 << i) != 0)
            .map(|i| {
                let path = format!("{}:\\", (b'A' + i as u8) as char);
                DirectoryEntry {
                    name: path.clone(),
                    kind: DirectoryEntryKind::Directory,
                    dir: Some(path),
                    candidate_id: None,
                }
            })
            .collect();
        return Ok(Read {
            rev: coordinator.snapshot().rev,
            data: DirectoryPage {
                path: None,
                parent: None,
                entries,
                next_cursor: None,
            },
        });
    };
    let fs = platform.ports.storage.as_ref();
    let path = fs.canonicalize(Path::new(&dir))?;
    let page = shell_core::scanners::browse_dir(fs, &path, cursor.as_deref(), 256)?;
    let scan_id = super::power::token()?;
    let mut scan = LocalScan {
        completeness: Completeness::Complete,
        candidates: Vec::new(),
        diagnostics: Vec::new(),
    };
    let mut entries = Vec::new();
    for item in page.entries {
        let name = item
            .path
            .file_name()
            .map_or_else(String::new, |v| v.to_string_lossy().into_owned());
        if item.is_dir {
            entries.push(DirectoryEntry {
                name,
                kind: DirectoryEntryKind::Directory,
                dir: Some(item.path.to_string_lossy().into_owned()),
                candidate_id: None,
            });
        } else {
            let canonical = fs.canonicalize(&item.path)?;
            let candidate_id = format!("{scan_id}:{}", scan.candidates.len());
            let title = canonical
                .file_stem()
                .map_or_else(|| "Game".to_owned(), |v| v.to_string_lossy().into_owned());
            scan.candidates.push(LocalCandidate {
                candidate_id: candidate_id.clone(),
                canonical_executable: canonical,
                title,
                score: 50,
                reasons: vec![],
            });
            entries.push(DirectoryEntry {
                name,
                kind: DirectoryEntryKind::Exe,
                dir: None,
                candidate_id: Some(candidate_id),
            });
        }
    }
    let mut candidates = candidates.0.lock().expect("candidate lock poisoned");
    if cursor.is_some() {
        if let Some(previous) = candidates.as_mut() {
            previous.candidates.extend(scan.candidates);
        } else {
            *candidates = Some(scan);
        }
    } else {
        *candidates = Some(scan);
    }
    Ok(Read {
        rev: coordinator.snapshot().rev,
        data: DirectoryPage {
            path: Some(page.path.to_string_lossy().into_owned()),
            parent: page.parent.map(|p| p.to_string_lossy().into_owned()),
            entries,
            next_cursor: page.next_cursor,
        },
    })
}

#[tauri::command]
pub fn local_scan_folder(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    candidates: State<'_, LocalCandidates>,
    dir: String,
) -> Result<Read<crate::dto::LocalScanResult>, IpcError> {
    use crate::dto::{DiagnosticView, LocalCandidateView, LocalScanResult};
    main_only(window.label())?;
    let scan = shell_core::scanners::scan_local(
        platform.ports.storage.as_ref(),
        Path::new(&dir),
        &super::power::token()?,
        6,
        20_000,
    )?;
    let result = LocalScanResult {
        candidates: scan
            .candidates
            .iter()
            .map(|c| LocalCandidateView {
                candidate_id: c.candidate_id.clone(),
                title: c.title.clone(),
                file_name: c
                    .canonical_executable
                    .file_name()
                    .map_or_else(String::new, |v| v.to_string_lossy().into_owned()),
                score: f64::from(c.score) / 100.0,
                reasons: c.reasons.clone(),
            })
            .collect(),
        truncated: scan.completeness != shell_core::scanners::Completeness::Complete,
        diagnostics: scan
            .diagnostics
            .iter()
            .map(|_| DiagnosticView {
                source: "local".into(),
                code: "partial".into(),
                message: "Some directories could not be scanned or exceeded the scan limit".into(),
            })
            .take(1)
            .collect(),
    };
    *candidates.0.lock().expect("candidate lock poisoned") = Some(scan);
    Ok(Read {
        rev: coordinator.snapshot().rev,
        data: result,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedGames {
    game_ids: Vec<String>,
}

#[tauri::command]
pub fn local_add_games(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    candidates: State<'_, LocalCandidates>,
    items: Vec<crate::dto::LocalGameInput>,
) -> Result<Read<AddedGames>, IpcError> {
    use shell_core::{
        catalog::{GameFact, LaunchMetadata, ManualGame},
        ports::Platform,
    };
    main_only(window.label())?;
    if items.len() > 1000 {
        return Err(invalid());
    }
    let scan = candidates
        .0
        .lock()
        .expect("candidate lock poisoned")
        .clone()
        .ok_or_else(invalid)?;
    let mut additions = Vec::with_capacity(items.len());
    for item in items {
        let candidate = shell_core::scanners::validate_candidate(
            platform.ports.storage.as_ref(),
            &scan,
            &item.candidate_id,
        )?;
        let title = item.title.unwrap_or(candidate.title);
        if title.trim().is_empty() || title.len() > 1024 {
            return Err(invalid());
        }
        let args = item.arguments.unwrap_or_default();
        if args.len() > 128 || args.iter().any(|a| a.len() > 32768 || a.contains('\0')) {
            return Err(invalid());
        }
        let raw = super::power::token()?;
        let uuid = format!(
            "{}-{}-{}-{}-{}",
            &raw[0..8],
            &raw[8..12],
            &raw[12..16],
            &raw[16..20],
            &raw[20..32]
        );
        let id = GameId(format!("local:{uuid}"));
        let executable = candidate
            .canonical_executable
            .to_string_lossy()
            .into_owned();
        let root = candidate
            .canonical_executable
            .parent()
            .map(|p| p.to_string_lossy().into_owned());
        let manual = ManualGame {
            id: id.clone(),
            canonical_executable: executable.clone(),
        };
        let fact = GameFact {
            description: None,
            developers: vec![],
            publishers: vec![],
            release_date: None,
            metacritic: None,
            zh_supported: false,
            zh_audio: false,
            controller_support: None,
            modes: vec![],
            required_age: None,
            dlc_count: 0,
            id: id.clone(),
            platform: Platform::Local,
            source_id: uuid,
            title,
            tags: vec![],
            installed: true,
            install_root: root.clone(),
            install_bytes: None,
            launch: LaunchMetadata::Local {
                executable,
                arguments: args,
                working_directory: root,
            },
            assets: Default::default(),
        };
        additions.push((manual, fact));
    }
    let mut ids = Vec::new();
    let commit = coordinator.commit(
        |state| {
            let before = state.documents.catalog.facts.len();
            ids = catalog::add_local_games(&mut state.documents.catalog, additions)?;
            for id in &ids {
                if state.snapshot.games.iter().any(|g| g.id == id.0) {
                    continue;
                }
                let fact = &state.documents.catalog.facts[id];
                state.snapshot.games.push(crate::dto::GameView {
                    id: id.0.clone(),
                    source: fact.platform,
                    title: fact.title.clone(),
                    genres: fact.tags.clone(),
                    description: fact.description.clone(),
                    developers: fact.developers.clone(),
                    publishers: fact.publishers.clone(),
                    release_date: fact.release_date.clone(),
                    metacritic: fact.metacritic,
                    zh_supported: fact.zh_supported,
                    zh_audio: fact.zh_audio,
                    controller_support: fact.controller_support.clone(),
                    modes: fact.modes.clone(),
                    required_age: fact.required_age,
                    dlc_count: fact.dlc_count,
                    installed: true,
                    can_start: true,
                    can_install: false,
                    favorite: false,
                    playtime_seconds: 0,
                    last_played_at: None,
                    size_bytes: None,
                    platinum: false,
                    trophy_progress: None,
                    media: crate::dto::GameMedia::default(),
                });
            }
            Ok(state.documents.catalog.facts.len() != before)
        },
        |state| {
            save_document(
                platform.ports.storage.as_ref(),
                &paths.data_root.join("catalog.json"),
                &state.documents.catalog,
            )?;
            Ok(())
        },
        vec![],
    )?;
    let _ = window.app_handle().emit(
        "library:changed",
        serde_json::json!({"rev":commit.rev,"diagnostics":[]}),
    );
    Ok(Read {
        rev: commit.rev,
        data: AddedGames {
            game_ids: ids.into_iter().map(|id| id.0).collect(),
        },
    })
}

fn missing() -> IpcError {
    CoreError::new(ErrorCode::NotFound, "Not found", false).into()
}
fn new_collection_id() -> CollectionId {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    CollectionId(format!(
        "collection:{time:x}-{:x}",
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ))
}
fn save_catalog(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    path: &Path,
    change: impl FnOnce(&mut Catalog) -> Result<bool, IpcError>,
    invalidations: Vec<InvalidatedDomain>,
) -> Result<Commit, IpcError> {
    coordinator.commit(
        |state| change(&mut state.documents.catalog),
        |state| {
            save_document(fs, path, &state.documents.catalog)?;
            Ok(())
        },
        invalidations,
    )
}
fn announce(window: &WebviewWindow, result: Result<Commit, IpcError>) -> Result<Commit, IpcError> {
    let result = result?;
    let _ = window.app_handle().emit(
        "library:changed",
        serde_json::json!({"rev": result.rev, "diagnostics": []}),
    );
    Ok(result)
}

#[tauri::command]
pub fn library_toggle_favorite(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    game_id: String,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    announce(
        &window,
        save_catalog(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            |catalog| {
                catalog::toggle_favorite(catalog, &GameId(game_id))?;
                Ok(true)
            },
            vec![],
        ),
    )
}

#[tauri::command]
pub fn library_set_hidden(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    game_id: String,
    hidden: bool,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    announce(
        &window,
        save_catalog(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            |catalog| {
                let id = GameId(game_id);
                let before = catalog.overrides.get(&id).is_some_and(|value| value.hidden);
                catalog::set_hidden(catalog, &id, hidden)?;
                Ok(before != hidden)
            },
            vec![],
        ),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionInput {
    pub id: Option<String>,
    pub name: String,
}

#[tauri::command]
pub fn collections_upsert(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    collection: CollectionInput,
) -> Result<Read<CollectionView>, IpcError> {
    main_only(window.label())?;
    let creating = collection.id.is_none();
    let id = collection
        .id
        .map(CollectionId)
        .unwrap_or_else(new_collection_id);
    let target = id.clone();
    let commit = announce(
        &window,
        save_catalog(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            move |catalog| {
                let old = catalog.collections.get(&target).cloned();
                if !creating && old.is_none() {
                    return Err(missing());
                }
                if creating && old.is_some() {
                    return Err(invalid());
                }
                let next = Collection {
                    id: target,
                    name: collection.name,
                    members: old
                        .as_ref()
                        .map_or_else(BTreeSet::new, |x| x.members.clone()),
                };
                let changed = old.as_ref() != Some(&next);
                catalog::upsert_collection(catalog, next)?;
                Ok(changed)
            },
            vec![],
        ),
    )?;
    let data = coordinator
        .read(|s| s.documents.catalog.collections.get(&id).cloned())
        .ok_or_else(missing)?;
    Ok(Read {
        rev: commit.rev,
        data: CollectionView {
            id: data.id.0,
            name: data.name,
            game_ids: data.members.into_iter().map(|x| x.0).collect(),
        },
    })
}

#[tauri::command]
pub fn collections_delete(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    collection_id: String,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    announce(
        &window,
        save_catalog(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            |catalog| {
                catalog::delete_collection(catalog, &CollectionId(collection_id))?;
                Ok(true)
            },
            vec![],
        ),
    )
}

#[tauri::command]
pub fn collections_assign(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    collection_id: String,
    game_ids: Vec<String>,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    announce(
        &window,
        save_catalog(
            &coordinator,
            platform.ports.storage.as_ref(),
            &paths.data_root.join("catalog.json"),
            |catalog| {
                let ids: BTreeSet<_> = game_ids.into_iter().map(GameId).collect();
                if ids.iter().any(|id| !catalog.facts.contains_key(id)) {
                    return Err(missing());
                }
                let collection = catalog
                    .collections
                    .get_mut(&CollectionId(collection_id))
                    .ok_or_else(missing)?;
                let changed = collection.members != ids;
                collection.members = ids;
                Ok(changed)
            },
            vec![],
        ),
    )
}

#[tauri::command]
pub fn notes_get(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    game_id: String,
) -> Result<Read<String>, IpcError> {
    coordinator.read(|state| {
        game_access(window.label(), state, &game_id)?;
        let id = GameId(game_id);
        if !state.documents.catalog.facts.contains_key(&id) {
            return Err(missing());
        }
        Ok(Read {
            rev: state.snapshot.rev,
            data: state
                .documents
                .catalog
                .overrides
                .get(&id)
                .map_or_else(String::new, |o| o.note.clone()),
        })
    })
}

#[tauri::command]
pub fn notes_save(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    game_id: String,
    content: String,
) -> Result<Commit, IpcError> {
    let (commit, changed) = save_note(
        &coordinator,
        platform.ports.storage.as_ref(),
        &paths.data_root.join("catalog.json"),
        window.label(),
        game_id,
        content,
    )?;
    if changed {
        announce(&window, Ok(commit))
    } else {
        Ok(commit)
    }
}

fn save_note(
    coordinator: &AppCoordinator,
    fs: &dyn StorageFs,
    path: &Path,
    label: &str,
    game_id: String,
    content: String,
) -> Result<(Commit, bool), IpcError> {
    if content.len() > NOTE_LIMIT {
        return Err(invalid());
    }
    let mut changed = false;
    let commit = coordinator.commit(
        |state| {
            game_access(label, state, &game_id)?;
            let id = GameId(game_id);
            let before = state
                .documents
                .catalog
                .overrides
                .get(&id)
                .map_or("", |o| o.note.as_str());
            changed = before != content;
            catalog::save_note(&mut state.documents.catalog, &id, content)?;
            Ok(changed)
        },
        |state| {
            save_document(fs, path, &state.documents.catalog)?;
            Ok(())
        },
        vec![InvalidatedDomain::Notes],
    )?;
    Ok((commit, changed))
}

#[cfg(test)]
mod platform_library_tests {
    use super::*;
    use shell_core::{
        ports::Platform,
        scanners::{Completeness, ScanBatch},
    };
    fn batch(platform: Platform) -> ScanBatch {
        ScanBatch {
            platform,
            completeness: Completeness::Complete,
            games: vec![],
            downloads: vec![],
            diagnostics: vec![],
        }
    }
    fn row(source: &str, title: &str) -> serde_json::Value {
        serde_json::json!({"source_id":source,"title":title,"service":"namespace","app_name":format!("launcher-{source}")})
    }
    #[test]
    fn epic_manifest_catalog_identity_matches_cloud_merge_and_trophy_details() {
        use shell_core::{
            accounts::{parse_epic_library_items, AccountProvider},
            trophies::{load_platform_cache, save_platform_cache, PlatformTrophyCache},
        };
        let root = std::env::temp_dir().join(format!(
            "epic-identity-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let manifests = root.join("manifests");
        shell_core::ports::StorageFs::replace_synced_atomic(&fs,&manifests.join("installed.item"),&serde_json::to_vec(&serde_json::json!({"DisplayName":"Installed Epic","AppName":"launcher-app","CatalogItemId":"catalog-id","CatalogNamespace":"namespace","InstallLocation":root.join("installed"),"LaunchExecutable":"Game.exe","bIsApplication":true})).unwrap()).unwrap();
        let mut installed = shell_core::scanners::scan_epic(&fs, &manifests);
        assert_eq!(installed.games.len(), 1);
        assert_eq!(installed.games[0].id.0, "epic:catalog-id");
        let rows=shell_win::platform_accounts::epic_library_rows(parse_epic_library_items(br#"{"records":[{"appName":"launcher-app","catalogItemId":"catalog-id","namespace":"namespace","title":"Installed Epic"}]}"#).unwrap());
        let cache = PlatformTrophyCache {
            schema: 1,
            provider: AccountProvider::Epic,
            account_id: "account".into(),
            game_id: format!("epic:{}", rows[0]["source_id"].as_str().unwrap()),
            title: "Installed Epic".into(),
            cover_url: None,
            fetched_at: 0,
            platinum_awarded: false,
            platinum_awarded_at: None,
            items: vec![],
        };
        save_platform_cache(&fs, &root, &cache).unwrap();
        let details_available = load_platform_cache(
            &fs,
            &root,
            AccountProvider::Epic,
            "account",
            &installed.games[0].id.0,
        )
        .unwrap()
        .is_some();
        merge_platform_owned(&mut installed, &rows).unwrap();
        let result = (installed.games.len(), details_available);
        assert_eq!(installed.games[0].id.0, "epic:catalog-id");
        assert_eq!(installed.games[0].source_id, "catalog-id");
        assert_eq!(
            installed.games[0].launch,
            shell_core::catalog::LaunchMetadata::Epic {
                namespace: "namespace".into(),
                catalog_item_id: "catalog-id".into(),
                app_name: "launcher-app".into()
            }
        );
        let cloud=shell_win::platform_accounts::epic_library_rows(parse_epic_library_items(br#"{"records":[{"appName":"cloud-launcher-app","catalogItemId":"cloud-catalog-id","namespace":"namespace","title":"Cloud Epic"}]}"#).unwrap());
        merge_platform_owned(&mut installed, &cloud).unwrap();
        let cloud = installed
            .games
            .iter()
            .find(|g| g.id.0 == "epic:cloud-catalog-id")
            .unwrap();
        assert!(!cloud.installed);
        assert_eq!(cloud.source_id, "cloud-catalog-id");
        assert_eq!(
            cloud.launch,
            shell_core::catalog::LaunchMetadata::Epic {
                namespace: "namespace".into(),
                catalog_item_id: "cloud-catalog-id".into(),
                app_name: "cloud-launcher-app".into()
            }
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(
            result,
            (1, true),
            "real manifest must merge and read cloud trophies using its existing ID"
        );
    }
    #[test]
    fn cloud_epic_xbox_merge_local_identity_and_project_install_flags() {
        let root = std::env::temp_dir().join(format!(
            "platform-library-{}",
            crate::commands::power::token().unwrap()
        ));
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let mut epic = batch(Platform::Epic);
        merge_platform_owned(&mut epic, &[row("installed", "Installed Epic")]).unwrap();
        epic.games[0].installed = true;
        merge_platform_owned(
            &mut epic,
            &[
                row("installed", "Duplicate Epic"),
                row("cloud", "Cloud Epic"),
            ],
        )
        .unwrap();
        assert_eq!(epic.games.len(), 2);
        assert_eq!(epic.games[0].title, "Installed Epic");
        let mut xbox = batch(Platform::Xbox);
        merge_platform_owned(&mut xbox, &[row("package", "Halo Infinite")]).unwrap();
        xbox.games[0].installed = true;
        xbox.games[0].id = GameId("xbox:publisher!game".into());
        xbox.games[0].launch = shell_core::catalog::LaunchMetadata::Xbox {
            aumid: "publisher!game".into(),
        };
        merge_platform_owned(
            &mut xbox,
            &[row("123", "halo-infinite"), row("456", "Cloud Xbox")],
        )
        .unwrap();
        assert_eq!(xbox.games.len(), 2);
        assert_eq!(xbox.games[0].source_id, "123");
        assert_eq!(xbox.games[0].id.0, "xbox:publisher!game");
        assert!(xbox.games[0].installed);
        let mut docs = crate::coordinator::StartupDocuments::default();
        for source in [epic, xbox] {
            catalog::reconcile_scan(&mut docs.catalog, source.platform, true, source.games)
                .unwrap();
        }
        let projections = crate::coordinator::initial_game_projections(&fs, &root, &docs).unwrap();
        let snapshot = crate::coordinator::project_documents(
            &docs,
            crate::coordinator::ProjectionInputs {
                games: projections,
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        assert_eq!(snapshot.games.len(), 4);
        for game in snapshot.games {
            let installed = game.id == "epic:installed" || game.id == "xbox:publisher!game";
            assert_eq!(game.installed, installed);
            assert_eq!(game.can_start, installed);
            assert_eq!(game.can_install, !installed && game.id.starts_with("epic:"));
        }
        assert!(!docs.catalog.facts.keys().any(|id| id.0.starts_with("psn:")));
        assert!(
            merge_platform_owned(&mut batch(Platform::Steam), &[row("1", "Wrong source")]).is_err()
        );
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[test]
    fn steam_process_detection_uses_filename_case_insensitively() {
        let process = |path: Option<&str>| shell_core::ports::ProcessInfo {
            pid: 1,
            token: None,
            parent_pid: None,
            executable: path.map(Into::into),
        };
        assert!(steam_running(&[process(Some(r"C:\Steam\StEaM.ExE"))]));
        assert!(!steam_running(&[
            process(Some(r"C:\Steam\steamwebhelper.exe")),
            process(None)
        ]));
    }

    #[test]
    fn rescan_replaces_shared_artwork_and_hls_transactionally() {
        use crate::coordinator::{
            CoordinatorState, GameProjection, ProjectionInputs, StartupDocuments,
        };
        use crate::dto::GameMedia;
        use shell_core::ports::{AssetDescriptor, AssetKind, Platform};
        let root = std::env::temp_dir().join(format!(
            "rescan-media-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(root).unwrap();
        let image = root.join("cover.png");
        let capture = root.join("capture.png");
        let playlist = root.join("video.m3u8");
        std::fs::write(&image, b"old-image").unwrap();
        std::fs::write(&capture, b"capture").unwrap();
        std::fs::write(root.join("old.ts"), b"old-segment").unwrap();
        std::fs::write(root.join("new.ts"), b"new-segment").unwrap();
        std::fs::write(&playlist, b"#EXTM3U\nold.ts\n").unwrap();
        let asset = |path: &std::path::Path, kind, mime: &str| AssetDescriptor {
            canonical_path: path.into(),
            allowed_root: root.clone(),
            kind,
            mime: mime.into(),
        };
        let cover = asset(&image, AssetKind::Cover, "image/png");
        let trailer = asset(&playlist, AssetKind::Hls, "application/vnd.apple.mpegurl");
        let screenshot = asset(&capture, AssetKind::Png, "image/png");
        let registry = crate::media_proto::MediaRegistry::default();
        let old_cover = registry.register(cover.clone()).unwrap();
        let old_hls = registry.register(trailer.clone()).unwrap();
        let capture_url = registry.register(screenshot.clone()).unwrap();
        let request = |url: &str| {
            crate::media_proto::handle(
                &registry,
                tauri::http::Request::builder()
                    .uri(url)
                    .body(Vec::new())
                    .unwrap(),
                "main",
                "http://tauri.localhost",
            )
        };
        let old_playlist = request(&old_hls).body().clone();
        let old_segment = std::str::from_utf8(&old_playlist)
            .unwrap()
            .lines()
            .nth(1)
            .unwrap()
            .to_owned();
        assert_eq!(request(&old_segment).body(), b"old-segment");
        let ids = [GameId("local:one".into()), GameId("local:two".into())];
        let mut docs = StartupDocuments::default();
        for id in &ids {
            docs.catalog.facts.insert(
                id.clone(),
                shell_core::catalog::GameFact {
                    description: None,
                    developers: vec![],
                    publishers: vec![],
                    release_date: None,
                    metacritic: None,
                    zh_supported: false,
                    zh_audio: false,
                    controller_support: None,
                    modes: vec![],
                    required_age: None,
                    dlc_count: 0,
                    id: id.clone(),
                    platform: Platform::Local,
                    source_id: id.0.clone(),
                    title: id.0.clone(),
                    tags: vec![],
                    installed: true,
                    install_root: Some(root.to_string_lossy().into_owned()),
                    install_bytes: None,
                    launch: shell_core::catalog::LaunchMetadata::Local {
                        executable: root.join("game.exe").to_string_lossy().into_owned(),
                        arguments: vec![],
                        working_directory: None,
                    },
                    assets: Default::default(),
                },
            );
            docs.catalog
                .overrides
                .entry(id.clone())
                .or_default()
                .assets
                .insert("background".into(), "capture:one".into());
        }
        let projections = || {
            ids.iter()
                .map(|id| {
                    (
                        id.clone(),
                        GameProjection {
                            can_start: true,
                            can_install: false,
                            platinum: false,
                            trophy_progress: None,
                            media: GameMedia {
                                cover: Some(old_cover.clone()),
                                hero: Some(capture_url.clone()),
                                logo: None,
                                trailer: Some(old_hls.clone()),
                                theme: None,
                                ..Default::default()
                            },
                        },
                    )
                })
                .collect()
        };
        let snapshot = crate::coordinator::project_documents(
            &docs,
            ProjectionInputs {
                games: projections(),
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
        let prepared = || {
            ids.iter()
                .map(|id| {
                    (
                        id.clone(),
                        crate::PreparedGameMedia {
                            cover: Some(cover.clone()),
                            hero: None,
                            trailer: Some(trailer.clone()),
                            ..Default::default()
                        },
                    )
                })
                .collect()
        };
        let capture_backgrounds: BTreeSet<_> = ids.iter().cloned().collect();
        let rollback = registry
            .transaction(|tx| {
                let mut next = projections();
                let mut assets: crate::PreparedMedia = prepared();
                for value in assets.values_mut() {
                    value.hero = Some(screenshot.clone());
                }
                replace_scanned_media(tx, assets, &mut next, &capture_backgrounds, &mut false);
                assert_eq!(
                    next[&ids[0]].media.hero.as_deref(),
                    Some(capture_url.as_str())
                );
                Err::<(), _>(())
            })
            .unwrap();
        assert!(rollback.is_err());
        std::fs::write(&image, b"new-image").unwrap();
        std::fs::write(&playlist, b"#EXTM3U\nnew.ts\n").unwrap();
        let attempt = |fail| {
            coordinator.commit_with_media(
                &registry,
                |state, tx| {
                    let mut next = projections();
                    replace_scanned_media(
                        tx,
                        prepared(),
                        &mut next,
                        &capture_backgrounds,
                        &mut false,
                    );
                    let next_snapshot = crate::coordinator::project_documents(
                        &state.documents,
                        ProjectionInputs {
                            games: next,
                            controllers: vec![],
                            downloads: vec![],
                            online: false,
                        },
                    )?;
                    tx.sync_game_assets(
                        revocable_media_urls(&state.snapshot.games, &state.documents),
                        media_urls(&next_snapshot.games),
                    );
                    state.snapshot.games = next_snapshot.games;
                    Ok(true)
                },
                |_| if fail { Err(invalid()) } else { Ok(()) },
                vec![],
            )
        };
        assert!(attempt(true).is_err());
        assert_eq!(coordinator.snapshot().rev, 0);
        assert_eq!(request(&old_hls).body(), &old_playlist);
        assert_eq!(request(&old_cover).status(), 200);
        assert_eq!(request(&capture_url).status(), 200);
        assert_eq!(attempt(false).unwrap().rev, 1);
        let games = coordinator.snapshot().games;
        let first = &games[0].media;
        assert_eq!(first.cover, games[1].media.cover);
        assert_eq!(first.trailer, games[1].media.trailer);
        assert!(first.hero.is_none());
        assert_ne!(first.cover.as_deref(), Some(old_cover.as_str()));
        assert_ne!(first.trailer.as_deref(), Some(old_hls.as_str()));
        assert_eq!(request(&old_cover).status(), 404);
        assert_eq!(request(&old_hls).status(), 404);
        assert_eq!(request(&old_segment).status(), 404);
        assert_eq!(request(&capture_url).body(), b"capture");
        assert_eq!(
            request(first.cover.as_deref().unwrap()).body(),
            b"new-image"
        );
        let new_playlist = request(first.trailer.as_deref().unwrap());
        let new_segment = std::str::from_utf8(new_playlist.body())
            .unwrap()
            .lines()
            .nth(1)
            .unwrap();
        assert_eq!(request(new_segment).body(), b"new-segment");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_refresh_requests_share_the_result() {
        let runtime = Arc::new(LibraryRefreshRuntime::default());
        let count = Arc::new(AtomicUsize::new(0));
        let (started, entered) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        let first_runtime = runtime.clone();
        let first_count = count.clone();
        let first = std::thread::spawn(move || {
            first_runtime
                .run(std::time::Instant::now(), || {
                    first_count.fetch_add(1, Ordering::SeqCst);
                    started.send(()).unwrap();
                    proceed.recv().unwrap();
                    Ok(Read {
                        rev: 7,
                        data: crate::dto::LibraryRefreshResult {
                            platforms: vec![],
                            diagnostics: vec![],
                        },
                    })
                })
                .unwrap()
        });
        entered.recv().unwrap();
        let requested = std::time::Instant::now();
        let second_runtime = runtime.clone();
        let second_count = count.clone();
        let second = std::thread::spawn(move || {
            second_runtime
                .run(requested, || {
                    second_count.fetch_add(1, Ordering::SeqCst);
                    Err(invalid())
                })
                .unwrap()
        });
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().rev, 7);
        assert_eq!(second.join().unwrap().rev, 7);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn owned_games_require_an_explicit_valid_response() {
        let games = parse_owned_games(
            br#"{"response":{"game_count":1,"games":[{"appid":123,"name":"Example"}]}}"#,
        )
        .unwrap();
        assert_eq!(games[0].app_id, "123");
        assert!(parse_owned_games(br#"{"response":{"game_count":0}}"#)
            .unwrap()
            .is_empty());
        assert!(parse_owned_games(br#"{"response":{}}"#).is_err());
        assert!(parse_owned_games(br#"{"response":{"game_count":1}}"#).is_err());
    }
}

#[cfg(test)]
mod note_tests {
    use super::*;
    use crate::coordinator::{
        project_documents, CoordinatorState, GameProjection, ProjectionInputs, StartupDocuments,
    };
    use shell_core::{
        catalog::{GameFact, LaunchMetadata},
        ports::Platform,
    };
    #[test]
    fn store_genres_update_snapshot_and_emit_patch() {
        let id = GameId("steam:123".into());
        let mut docs = StartupDocuments::default();
        docs.catalog.facts.insert(
            id.clone(),
            GameFact {
                description: None,
                developers: vec![],
                publishers: vec![],
                release_date: None,
                metacritic: None,
                zh_supported: false,
                zh_audio: false,
                controller_support: None,
                modes: vec![],
                required_age: None,
                dlc_count: 0,
                id: id.clone(),
                platform: Platform::Steam,
                source_id: "123".into(),
                title: "Game".into(),
                tags: vec![],
                installed: true,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam {
                    app_id: "123".into(),
                },
                assets: Default::default(),
            },
        );
        let projection = GameProjection {
            can_start: true,
            can_install: false,
            platinum: false,
            trophy_progress: None,
            media: crate::dto::GameMedia::default(),
        };
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: [(id.clone(), projection)].into(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        )
        .unwrap();
        coordinator
            .commit(
                |state| {
                    Ok(apply_store_metadata(
                        state,
                        vec![(
                            id.clone(),
                            "123".into(),
                            shell_core::steam_store::StoreMetadata {
                                genres: vec!["Action".into()],
                                dlc_count: 3,
                                description: Some("Description".into()),
                                developers: vec!["Developer".into()],
                                ..Default::default()
                            },
                        )],
                    ))
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert_eq!(coordinator.snapshot().games[0].genres, vec!["Action"]);
        assert_eq!(coordinator.snapshot().games[0].dlc_count, 3);
        assert_eq!(
            coordinator.read(|s| s.documents.catalog.facts[&id].dlc_count),
            3
        );
        assert_eq!(
            events.lock().unwrap()[0].patch.games.as_ref().unwrap()[0].dlc_count,
            3
        );
        assert_eq!(
            coordinator.snapshot().games[0].description.as_deref(),
            Some("Description")
        );
        assert_eq!(
            events.lock().unwrap()[0].patch.games.as_ref().unwrap()[0].genres,
            vec!["Action"]
        );
    }
    #[test]
    fn identical_note_does_not_write_or_advance_revision() {
        let root = std::env::temp_dir().join(format!(
            "w33-note-{}",
            super::super::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let id = GameId("steam:123".into());
        let mut docs = StartupDocuments::default();
        docs.catalog.facts.insert(
            id.clone(),
            GameFact {
                description: None,
                developers: vec![],
                publishers: vec![],
                release_date: None,
                metacritic: None,
                zh_supported: false,
                zh_audio: false,
                controller_support: None,
                modes: vec![],
                required_age: None,
                dlc_count: 0,
                id: id.clone(),
                platform: Platform::Steam,
                source_id: "123".into(),
                title: "Game".into(),
                tags: vec![],
                installed: true,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam {
                    app_id: "123".into(),
                },
                assets: Default::default(),
            },
        );
        let mut games = std::collections::BTreeMap::new();
        games.insert(
            id.clone(),
            GameProjection {
                can_start: true,
                can_install: false,
                platinum: false,
                trophy_progress: None,
                media: crate::dto::GameMedia::default(),
            },
        );
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games,
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        )
        .unwrap();
        let path = root.join("catalog.json");
        assert_eq!(
            save_note(
                &coordinator,
                &fs,
                &path,
                "main",
                id.0.clone(),
                "note".into()
            )
            .unwrap()
            .0
            .rev,
            1
        );
        let (commit, changed) =
            save_note(&coordinator, &fs, &path, "main", id.0, "note".into()).unwrap();
        assert_eq!(commit.rev, 1);
        assert!(!changed);
        assert!(!root.join("catalog.json.bak").exists());
        assert_eq!(events.lock().unwrap().len(), 1);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
