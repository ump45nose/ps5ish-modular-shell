use super::{invalid, main_only, CommandPaths};
use crate::{coordinator::AppCoordinator, dto, error::IpcError, media_proto::MediaRegistry};
use shell_core::{
    dlc::{self, DlcCacheLookup, DlcItem},
    error::{CoreError, ErrorCode},
    ids::GameId,
    news::{self, NewsArticle, NewsBlock, NewsCacheLookup},
    ports::{AssetDescriptor, Platform, SteamApi, StorageFs},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{Emitter, Manager, State, WebviewWindow};

// Retain enough media handles for multiple games' news articles and DLC covers.
const MAX_IMAGE_HANDLES: usize = 360;
const MAX_BG_NEWS_IMAGES: usize = 16;
const MAX_BG_DLC_IMAGES: usize = 24;

#[derive(Default)]
pub struct NewsRuntime {
    handles: Mutex<VecDeque<(PathBuf, String)>>,
    inflight_news: Mutex<BTreeSet<String>>,
    inflight_dlc: Mutex<BTreeSet<String>>,
}
impl NewsRuntime {
    fn register(&self, media: &MediaRegistry, asset: AssetDescriptor) -> Option<String> {
        let mut handles = self.handles.lock().expect("news handles poisoned");
        if let Some(index) = handles
            .iter()
            .position(|(path, _)| path == &asset.canonical_path)
        {
            let entry = handles.remove(index)?;
            let url = entry.1.clone();
            handles.push_back(entry);
            return Some(url);
        }
        let path = asset.canonical_path.clone();
        let url = media.register(asset).ok()?;
        handles.push_back((path, url.clone()));
        if handles.len() > MAX_IMAGE_HANDLES {
            if let Some((_, expired)) = handles.pop_front() {
                let _ = media.revoke_by_id(&expired);
            }
        }
        Some(url)
    }

    fn try_start(&self, is_dlc: bool, game_id: &str) -> bool {
        let lock = if is_dlc {
            &self.inflight_dlc
        } else {
            &self.inflight_news
        };
        lock.lock()
            .expect("news inflight lock poisoned")
            .insert(game_id.to_owned())
    }

    fn finish(&self, is_dlc: bool, game_id: &str) {
        let lock = if is_dlc {
            &self.inflight_dlc
        } else {
            &self.inflight_news
        };
        lock.lock()
            .expect("news inflight lock poisoned")
            .remove(game_id);
    }
}

struct InflightGuard {
    runtime: Arc<NewsRuntime>,
    is_dlc: bool,
    game_id: String,
}
impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.runtime.finish(self.is_dlc, &self.game_id);
    }
}

fn target(
    coordinator: &AppCoordinator,
    label: &str,
    game_id: &str,
) -> Result<Option<String>, IpcError> {
    main_only(label)?;
    coordinator.read(|state| {
        let fact = state
            .documents
            .catalog
            .facts
            .get(&GameId(game_id.into()))
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "Game not found", false))?;
        Ok((fact.platform == Platform::Steam).then(|| fact.source_id.clone()))
    })
}

fn timestamp(secs: u64) -> Result<String, IpcError> {
    i64::try_from(secs)
        .ok()
        .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .ok_or_else(invalid)
}

fn date_only(secs: u64) -> Option<String> {
    i64::try_from(secs)
        .ok()
        .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
        .map(|value| value.format("%Y-%m-%d").to_string())
}

fn hydrate_chunk(api: &dyn SteamApi, chunk: &[String]) -> usize {
    let mut cached = 0usize;
    std::thread::scope(|scope| {
        let workers: Vec<_> = chunk
            .iter()
            .map(|url| {
                scope.spawn(move || tauri::async_runtime::block_on(api.fetch_news_image(url)))
            })
            .collect();
        for worker in workers {
            if matches!(worker.join(), Ok(Ok(_))) {
                cached += 1;
            }
        }
    });
    cached
}

fn spawn_image_hydration(
    window: WebviewWindow,
    platform: Arc<shell_win::platform::WinPlatform>,
    runtime: Arc<NewsRuntime>,
    game_id: String,
    urls: Vec<String>,
    event_name: &'static str,
    is_dlc: bool,
) {
    if urls.is_empty() || !runtime.try_start(is_dlc, &game_id) {
        return;
    }
    std::thread::spawn(move || {
        let _guard = InflightGuard {
            runtime,
            is_dlc,
            game_id: game_id.clone(),
        };
        let api = platform.ports.steam_api.as_ref();
        for chunk in urls.chunks(4) {
            if hydrate_chunk(api, chunk) > 0 {
                let _ = window.emit(event_name, &game_id);
            }
        }
    });
}

struct NewsContext<'a> {
    storage: &'a dyn StorageFs,
    api: &'a dyn SteamApi,
    root: &'a Path,
    runtime: &'a NewsRuntime,
    media: &'a MediaRegistry,
    now_secs: u64,
}
impl NewsContext<'_> {
    fn register_cached_images(
        &self,
        urls: &[String],
        collect_missing: bool,
        max_missing: usize,
    ) -> (BTreeMap<String, String>, Vec<String>) {
        let allowed_root = self
            .storage
            .canonicalize(&self.root.join("cache/news_images"))
            .ok();
        let mut images = BTreeMap::new();
        let mut missing = Vec::new();
        for url in urls {
            match shell_win::steam_http::cached_news_image(self.storage, self.root, url) {
                Ok(Some(asset)) => {
                    if allowed_root.as_ref() == Some(&asset.allowed_root)
                        && asset.canonical_path.starts_with(&asset.allowed_root)
                    {
                        if let Some(media_url) = self.runtime.register(self.media, asset) {
                            images.insert(url.clone(), media_url);
                            continue;
                        }
                    }
                }
                Ok(None) => {
                    if collect_missing && missing.len() < max_missing {
                        missing.push(url.clone());
                    }
                }
                Err(_) => {}
            }
        }
        (images, missing)
    }

    fn project_news(
        &self,
        items: Vec<NewsArticle>,
        collect_missing: bool,
    ) -> Result<(Vec<dto::NewsArticleView>, Vec<String>), IpcError> {
        let mut seen = BTreeSet::new();
        let mut ordered_urls = Vec::new();
        for item in &items {
            for block in &item.blocks {
                if let NewsBlock::Image { url, .. } = block {
                    if seen.insert(url.clone()) {
                        ordered_urls.push(url.clone());
                    }
                }
            }
        }
        let (images, missing) =
            self.register_cached_images(&ordered_urls, collect_missing, MAX_BG_NEWS_IMAGES);
        let views = items
            .into_iter()
            .map(|item| {
                let blocks = item
                    .blocks
                    .into_iter()
                    .filter_map(|block| {
                        Some(match block {
                            NewsBlock::Heading { text } => dto::NewsBlockView::Heading { text },
                            NewsBlock::Paragraph { text } => dto::NewsBlockView::Paragraph { text },
                            NewsBlock::List { items } => dto::NewsBlockView::List { items },
                            NewsBlock::Quote { text } => dto::NewsBlockView::Quote { text },
                            NewsBlock::Image { url, alt } => dto::NewsBlockView::Image {
                                url: images.get(&url)?.clone(),
                                alt,
                            },
                        })
                    })
                    .collect();
                Ok(dto::NewsArticleView {
                    id: item.id,
                    title: item.title,
                    author: item.author,
                    published_at: timestamp(item.published_at_secs)?,
                    feed_label: item.feed_label,
                    summary: item.summary,
                    blocks,
                })
            })
            .collect::<Result<Vec<_>, IpcError>>()?;
        Ok((views, missing))
    }

    fn read_news(
        &self,
        game_id: String,
        app_id: Option<String>,
        force: bool,
    ) -> Result<(dto::GameNewsView, Vec<String>), IpcError> {
        let Some(app_id) = app_id else {
            return Ok((
                dto::GameNewsView {
                    game_id,
                    source: dto::NewsSource::Unsupported,
                    cached_at: None,
                    items: vec![],
                },
                vec![],
            ));
        };
        let cache = news::load_cached_news(self.storage, self.root, &app_id, self.now_secs)?;
        let (source, fetched_at, items) = match cache {
            NewsCacheLookup::Fresh {
                fetched_at_secs,
                items,
            } if !force => (dto::NewsSource::Cache, fetched_at_secs, items),
            previous => {
                let result = tauri::async_runtime::block_on(self.api.fetch_app_news(&app_id))
                    .and_then(|bytes| news::parse_steam_news(&bytes));
                match result {
                    Ok(items) => {
                        news::save_cached_news(
                            self.storage,
                            self.root,
                            &app_id,
                            self.now_secs,
                            &items,
                        )?;
                        (dto::NewsSource::Live, self.now_secs, items)
                    }
                    Err(error) => match previous {
                        NewsCacheLookup::Fresh {
                            fetched_at_secs,
                            items,
                        }
                        | NewsCacheLookup::Stale {
                            fetched_at_secs,
                            items,
                        } => (dto::NewsSource::CacheStale, fetched_at_secs, items),
                        NewsCacheLookup::Missing => return Err(error.into()),
                    },
                }
            }
        };
        let collect_missing = matches!(source, dto::NewsSource::Live | dto::NewsSource::Cache);
        let (views, missing) = self.project_news(items, collect_missing)?;
        Ok((
            dto::GameNewsView {
                game_id,
                source,
                cached_at: Some(timestamp(fetched_at)?),
                items: views,
            },
            missing,
        ))
    }

    fn project_dlc(
        &self,
        mut items: Vec<DlcItem>,
        owned_ids: &BTreeSet<String>,
        collect_missing: bool,
    ) -> (Vec<dto::DlcItemView>, Vec<String>) {
        items.sort_by(|a, b| {
            let a_owned = owned_ids.contains(&a.app_id);
            let b_owned = owned_ids.contains(&b.app_id);
            b_owned
                .cmp(&a_owned)
                .then_with(|| b.release_date_secs.cmp(&a.release_date_secs))
                .then_with(|| a.app_id.cmp(&b.app_id))
        });
        let mut seen = BTreeSet::new();
        let mut ordered_urls = Vec::new();
        for item in &items {
            if let Some(url) = &item.header_image_url {
                if seen.insert(url.clone()) {
                    ordered_urls.push(url.clone());
                }
            }
        }
        let (images, missing) =
            self.register_cached_images(&ordered_urls, collect_missing, MAX_BG_DLC_IMAGES);
        let views = items
            .into_iter()
            .map(|item| {
                let owned = owned_ids.contains(&item.app_id);
                let header_image = item
                    .header_image_url
                    .as_ref()
                    .and_then(|url| images.get(url).cloned());
                dto::DlcItemView {
                    app_id: item.app_id,
                    name: item.name,
                    header_image,
                    release_date: item.release_date_secs.and_then(date_only),
                    owned,
                    is_free: item.is_free,
                    price_text: item.price_text,
                    discount_percent: item.discount_percent,
                }
            })
            .collect();
        (views, missing)
    }

    fn read_dlc(
        &self,
        game_id: String,
        app_id: Option<String>,
        owned_ids: &BTreeSet<String>,
        force: bool,
    ) -> Result<(dto::GameDlcView, Vec<String>), IpcError> {
        let Some(app_id) = app_id else {
            return Ok((
                dto::GameDlcView {
                    game_id,
                    source: dto::NewsSource::Unsupported,
                    cached_at: None,
                    owned_count: 0,
                    total_count: 0,
                    items: vec![],
                },
                vec![],
            ));
        };
        let cache = dlc::load_cached_dlc(self.storage, self.root, &app_id, self.now_secs)?;
        let (source, fetched_at, items) = match cache {
            DlcCacheLookup::Fresh {
                fetched_at_secs,
                items,
            } if !force => (dto::NewsSource::Cache, fetched_at_secs, items),
            previous => {
                let result = tauri::async_runtime::block_on(self.api.fetch_app_dlc(&app_id))
                    .and_then(|bytes| dlc::parse_steam_dlc_for_app(&bytes));
                match result {
                    Ok(items) => {
                        dlc::save_cached_dlc(
                            self.storage,
                            self.root,
                            &app_id,
                            self.now_secs,
                            &items,
                        )?;
                        (dto::NewsSource::Live, self.now_secs, items)
                    }
                    Err(error) => match previous {
                        DlcCacheLookup::Fresh {
                            fetched_at_secs,
                            items,
                        }
                        | DlcCacheLookup::Stale {
                            fetched_at_secs,
                            items,
                        } => (dto::NewsSource::CacheStale, fetched_at_secs, items),
                        DlcCacheLookup::Missing => return Err(error.into()),
                    },
                }
            }
        };
        let collect_missing = matches!(source, dto::NewsSource::Live | dto::NewsSource::Cache);
        let (views, missing) = self.project_dlc(items, owned_ids, collect_missing);
        let owned_count = views.iter().filter(|item| item.owned).count();
        let total_count = views.len();
        Ok((
            dto::GameDlcView {
                game_id,
                source,
                cached_at: Some(timestamp(fetched_at)?),
                owned_count,
                total_count,
                items: views,
            },
            missing,
        ))
    }
}

#[tauri::command]
pub async fn games_get_news(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    game_id: String,
    force_refresh: Option<bool>,
) -> Result<dto::Read<dto::GameNewsView>, IpcError> {
    let app_id = target(&coordinator, window.label(), &game_id)?;
    let platform_bg = platform.inner().clone();
    let platform = platform.inner().clone();
    let runtime = window.state::<Arc<NewsRuntime>>().inner().clone();
    let runtime_bg = runtime.clone();
    let media = media.inner().clone();
    let root = paths.data_root.clone();
    let (data, missing) = tauri::async_runtime::spawn_blocking(move || {
        NewsContext {
            storage: platform.ports.storage.as_ref(),
            api: platform.ports.steam_api.as_ref(),
            root: &root,
            runtime: &runtime,
            media: &media,
            now_secs: (platform.ports.clock.utc_now().max(0) / 1000) as u64,
        }
        .read_news(game_id, app_id, force_refresh == Some(true))
    })
    .await
    .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "News task failed", true)))??;
    spawn_image_hydration(
        window,
        platform_bg,
        runtime_bg,
        data.game_id.clone(),
        missing,
        "news:images-ready",
        false,
    );
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data,
    })
}

#[tauri::command]
pub async fn games_get_dlc(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    media: State<'_, Arc<MediaRegistry>>,
    game_id: String,
    force_refresh: Option<bool>,
) -> Result<dto::Read<dto::GameDlcView>, IpcError> {
    let app_id = target(&coordinator, window.label(), &game_id)?;
    let platform_bg = platform.inner().clone();
    let platform = platform.inner().clone();
    let runtime = window.state::<Arc<NewsRuntime>>().inner().clone();
    let runtime_bg = runtime.clone();
    let media = media.inner().clone();
    let root = paths.data_root.clone();
    let (data, missing) = tauri::async_runtime::spawn_blocking(move || {
        let owned_ids = app_id
            .as_deref()
            .and_then(|id| {
                platform
                    .ports
                    .registry
                    .steam_install_root()
                    .ok()
                    .flatten()
                    .map(|steam_root| {
                        dlc::scan_installed_dlc_ids(
                            platform.ports.storage.as_ref(),
                            &steam_root,
                            id,
                        )
                    })
            })
            .unwrap_or_default();
        NewsContext {
            storage: platform.ports.storage.as_ref(),
            api: platform.ports.steam_api.as_ref(),
            root: &root,
            runtime: &runtime,
            media: &media,
            now_secs: (platform.ports.clock.utc_now().max(0) / 1000) as u64,
        }
        .read_dlc(game_id, app_id, &owned_ids, force_refresh == Some(true))
    })
    .await
    .map_err(|_| IpcError::from(CoreError::new(ErrorCode::Io, "DLC task failed", true)))??;
    spawn_image_hydration(
        window,
        platform_bg,
        runtime_bg,
        data.game_id.clone(),
        missing,
        "dlc:images-ready",
        true,
    );
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data,
    })
}

#[tauri::command]
pub fn games_open_steam_store(
    window: WebviewWindow,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    app_id: String,
) -> Result<(), IpcError> {
    main_only(window.label())?;
    platform
        .ports
        .launcher
        .open_steam_store(&app_id)
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::ports::{AssetKind, PortFuture, SteamCredentials};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const IMAGE: &str = "https://clan.fastly.steamstatic.com/images/news.gif";
    const DLC_IMAGE: &str =
        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/2138330/header.jpg";

    struct Api {
        calls: AtomicUsize,
        dlc_calls: AtomicUsize,
        images: AtomicUsize,
        body: Option<Vec<u8>>,
        dlc_body: Option<Vec<u8>>,
        asset: Option<AssetDescriptor>,
    }
    fn offline<T: Send + 'static>() -> PortFuture<'static, T> {
        Box::pin(async {
            Err(CoreError::new(
                ErrorCode::Network,
                "secret https://private.test/",
                true,
            ))
        })
    }
    impl SteamApi for Api {
        fn fetch_app_news<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let body = self.body.clone();
            Box::pin(async move {
                match body {
                    Some(body) => Ok(body),
                    None => offline().await,
                }
            })
        }
        fn fetch_app_dlc<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
            self.dlc_calls.fetch_add(1, Ordering::SeqCst);
            let body = self.dlc_body.clone();
            Box::pin(async move {
                match body {
                    Some(body) => Ok(body),
                    None => offline().await,
                }
            })
        }
        fn fetch_news_image<'a>(&'a self, url: &'a str) -> PortFuture<'a, AssetDescriptor> {
            self.images.fetch_add(1, Ordering::SeqCst);
            let asset = (url == IMAGE || url == DLC_IMAGE)
                .then(|| self.asset.clone())
                .flatten();
            Box::pin(async move {
                match asset {
                    Some(asset) => Ok(asset),
                    None => offline().await,
                }
            })
        }
        fn owned<'a>(&'a self, _: &'a SteamCredentials) -> PortFuture<'a, Vec<u8>> {
            offline()
        }
        fn player_achievements<'a>(
            &'a self,
            _: &'a SteamCredentials,
            _: &'a str,
        ) -> PortFuture<'a, Vec<u8>> {
            offline()
        }
        fn schema<'a>(&'a self, _: &'a SteamCredentials, _: &'a str) -> PortFuture<'a, Vec<u8>> {
            offline()
        }
        fn global_percentages<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
            offline()
        }
        fn fetch_trophy_icon<'a>(&'a self, _: &'a str) -> PortFuture<'a, AssetDescriptor> {
            offline()
        }
    }
    struct TestRoot(PathBuf);
    impl std::ops::Deref for TestRoot {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TestRoot {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    struct Fixture {
        storage: shell_win::fs::WinStorageFs,
        runtime: NewsRuntime,
        media: MediaRegistry,
        root: TestRoot,
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "news-ipc-{}",
                super::super::power::token().unwrap()
            ));
            std::fs::create_dir_all(root.join("cache/news_images")).unwrap();
            Self {
                storage: shell_win::fs::WinStorageFs::new(root.clone()).unwrap(),
                root: TestRoot(root),
                runtime: NewsRuntime::default(),
                media: MediaRegistry::default(),
            }
        }
        fn context<'a>(&'a self, api: &'a Api, now_secs: u64) -> NewsContext<'a> {
            NewsContext {
                storage: &self.storage,
                api,
                root: &self.root,
                runtime: &self.runtime,
                media: &self.media,
                now_secs,
            }
        }
        fn asset_for(&self, url: &str) -> AssetDescriptor {
            use sha2::{Digest, Sha256};
            let hex: String = Sha256::digest(url.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let path = self
                .root
                .join("cache/news_images")
                .join(format!("{hex}.gif"));
            std::fs::write(&path, b"GIF89a").unwrap();
            AssetDescriptor {
                canonical_path: self.storage.canonicalize(&path).unwrap(),
                allowed_root: self.storage.canonicalize(path.parent().unwrap()).unwrap(),
                kind: AssetKind::TrophyIcon,
                mime: "image/gif".into(),
            }
        }
        fn asset(&self) -> AssetDescriptor {
            self.asset_for(IMAGE)
        }
    }
    fn api(body: Option<Vec<u8>>, asset: Option<AssetDescriptor>) -> Api {
        Api {
            calls: AtomicUsize::new(0),
            dlc_calls: AtomicUsize::new(0),
            images: AtomicUsize::new(0),
            body,
            dlc_body: None,
            asset,
        }
    }
    fn response() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"appnews":{"newsitems":[{
            "gid":"1", "title":"Update", "author":"Studio", "date":1, "feed_type":1,
            "contents": format!("Body[img]{IMAGE}[/img][img]{IMAGE}[/img][img]https://clan.fastly.steamstatic.com/images/missing.png[/img]")
        }]}})).unwrap()
    }
    fn dlc_response() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "status": 1,
            "appid": "1091500",
            "dlc": [
                {
                    "id": 2138330,
                    "name": "Phantom Liberty",
                    "header_image": DLC_IMAGE,
                    "price_overview": {"currency": "CNY", "initial": 14900, "final": 8940, "discount_percent": 40},
                    "release_date": {"steam": "1695683076"}
                },
                {
                    "id": 2060310,
                    "name": "REDmod",
                    "release_date": {"steam": "1662422400"}
                }
            ]
        }))
        .unwrap()
    }
    fn coordinator() -> AppCoordinator {
        use crate::coordinator::{
            project_documents, CoordinatorState, GameProjection, ProjectionInputs, StartupDocuments,
        };
        let mut documents = StartupDocuments::default();
        let fact = serde_json::from_value(serde_json::json!({
            "id":"steam:123", "platform":"steam", "sourceId":"123", "title":"Game", "tags":[],
            "installed":false,"launch":{"platform":"steam","app_id":"123"},"assets":{}, "dlcCount":7
        }))
        .unwrap();
        documents
            .catalog
            .facts
            .insert(GameId("steam:123".into()), fact);
        let snapshot = project_documents(
            &documents,
            ProjectionInputs {
                games: [(
                    GameId("steam:123".into()),
                    GameProjection {
                        can_start: false,
                        can_install: true,
                        platinum: false,
                        trophy_progress: None,
                        media: Default::default(),
                    },
                )]
                .into(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents,
            },
            Arc::new(|_| {}),
        )
        .unwrap()
    }
    #[test]
    fn news_access_and_unsupported_make_no_requests() {
        let coordinator = coordinator();
        assert_eq!(
            target(&coordinator, "overlay", "steam:123")
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(
            target(&coordinator, "main", "missing").unwrap_err().code,
            ErrorCode::NotFound
        );
        assert_eq!(
            target(&coordinator, "main", "steam:123").unwrap(),
            Some("123".into())
        );
        assert_eq!(coordinator.snapshot().games[0].dlc_count, 7);
        coordinator
            .commit(
                |state| {
                    state
                        .documents
                        .catalog
                        .facts
                        .get_mut(&GameId("steam:123".into()))
                        .unwrap()
                        .platform = Platform::Local;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        let f = Fixture::new();
        let api = api(None, None);
        let (result, missing) = f
            .context(&api, 1)
            .read_news(
                "steam:123".into(),
                target(&coordinator, "main", "steam:123").unwrap(),
                true,
            )
            .unwrap();
        assert_eq!(result.source, dto::NewsSource::Unsupported);
        assert!(result.cached_at.is_none() && result.items.is_empty() && missing.is_empty());
        assert_eq!(
            api.calls.load(Ordering::SeqCst) + api.images.load(Ordering::SeqCst),
            0
        );
    }
    #[test]
    fn cache_hits_and_offline_fallback_never_download_images() {
        let f = Fixture::new();
        let api = api(None, None);
        let items = news::parse_steam_news(&response()).unwrap();
        news::save_cached_news(&f.storage, &f.root, "123", 100, &items).unwrap();
        let read = |now, force| {
            f.context(&api, now)
                .read_news("steam:123".into(), Some("123".into()), force)
                .unwrap()
        };
        let (fresh, fresh_missing) = read(101, false);
        assert_eq!(fresh.source, dto::NewsSource::Cache);
        assert_eq!(api.calls.load(Ordering::SeqCst), 0);
        assert_eq!(fresh_missing.len(), 2);
        assert!(fresh.items[0]
            .blocks
            .iter()
            .all(|b| !matches!(b, dto::NewsBlockView::Image { .. })));
        let (forced_stale, forced_missing) = read(101, true);
        assert_eq!(forced_stale.source, dto::NewsSource::CacheStale);
        assert!(forced_missing.is_empty());
        let _asset = f.asset();
        let (stale, stale_missing) = read(100 + news::NEWS_TTL_SECS, false);
        assert_eq!(stale.source, dto::NewsSource::CacheStale);
        assert!(stale_missing.is_empty());
        assert_eq!(stale.cached_at.as_deref(), Some("1970-01-01T00:01:40Z"));
        assert_eq!(api.calls.load(Ordering::SeqCst), 2);
        assert_eq!(api.images.load(Ordering::SeqCst), 0);
        assert!(stale.items[0].blocks.iter().any(|b| matches!(b, dto::NewsBlockView::Image { url, .. } if url.starts_with("ms-media://localhost/"))));
    }
    #[test]
    fn live_news_returns_immediately_without_blocking_on_images_and_hydrates_from_cache() {
        let f = Fixture::new();
        let api = api(Some(response()), None);
        let read = |force| {
            f.context(&api, 100)
                .read_news("steam:123".into(), Some("123".into()), force)
                .unwrap()
        };
        // First live fetch returns text immediately without blocking on remote images.
        let (first, missing) = read(false);
        assert_eq!(first.source, dto::NewsSource::Live);
        assert_eq!(api.calls.load(Ordering::SeqCst), 1);
        assert_eq!(api.images.load(Ordering::SeqCst), 0);
        assert_eq!(first.items[0].blocks.len(), 1);
        assert_eq!(missing.len(), 2);

        // Once background hydration caches valid image on disk, subsequent read exposes ms-media:// handles.
        let asset = f.asset();
        let hydrated_api = api_with_asset(Some(response()), Some(asset));
        assert_eq!(hydrate_chunk(&hydrated_api, &missing), 1);
        assert_eq!(hydrated_api.images.load(Ordering::SeqCst), 2);

        let (cached, remaining_missing) = f
            .context(&hydrated_api, 100)
            .read_news("steam:123".into(), Some("123".into()), false)
            .unwrap();
        assert_eq!(cached.source, dto::NewsSource::Cache);
        assert_eq!(cached.items[0].blocks.len(), 3);
        assert_eq!(remaining_missing.len(), 1);
        let json = serde_json::to_string(&cached).unwrap();
        assert!(
            !json.contains("https://")
                && !json.contains("news_images")
                && !json.contains("canonical_path")
        );
        let urls: Vec<_> = cached.items[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                dto::NewsBlockView::Image { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(urls[0], urls[1]);
        assert_eq!(
            f.media.descriptor_for_url(urls[0]).unwrap().mime,
            "image/gif"
        );
        assert_eq!(read(true).0.source, dto::NewsSource::Live);
        assert_eq!(api.calls.load(Ordering::SeqCst), 2);
        assert_eq!(f.runtime.handles.lock().unwrap().len(), 1);
    }
    fn api_with_asset(body: Option<Vec<u8>>, asset: Option<AssetDescriptor>) -> Api {
        api(body, asset)
    }
    #[test]
    fn uncached_failure_is_sanitized() {
        let f = Fixture::new();
        let offline = api(None, None);
        let error = f
            .context(&offline, 100)
            .read_news("steam:123".into(), Some("123".into()), false)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Network);
        assert!(error.retryable);
        assert!(!error.message.contains("private") && !error.message.contains("secret"));
    }
    #[test]
    fn dlc_sorts_owned_first_formats_prices_and_collects_missing_covers() {
        let f = Fixture::new();
        let mut api = api(None, None);
        api.dlc_body = Some(dlc_response());
        let owned = BTreeSet::from(["2060310".to_owned()]);
        let (live, missing) = f
            .context(&api, 200)
            .read_dlc(
                "steam:1091500".into(),
                Some("1091500".into()),
                &owned,
                false,
            )
            .unwrap();
        assert_eq!(live.source, dto::NewsSource::Live);
        assert_eq!(live.owned_count, 1);
        assert_eq!(live.total_count, 2);
        assert_eq!(live.items[0].app_id, "2060310");
        assert!(live.items[0].owned);
        assert!(live.items[0].is_free);
        assert_eq!(live.items[1].app_id, "2138330");
        assert!(!live.items[1].owned);
        assert_eq!(live.items[1].price_text.as_deref(), Some("¥89.40"));
        assert_eq!(live.items[1].discount_percent, 40);
        assert_eq!(live.items[1].release_date.as_deref(), Some("2023-09-25"));
        assert!(live.items[1].header_image.is_none());
        assert_eq!(missing, vec![DLC_IMAGE.to_owned()]);

        let _asset = f.asset_for(DLC_IMAGE);
        let (cached, next_missing) = f
            .context(&api, 210)
            .read_dlc(
                "steam:1091500".into(),
                Some("1091500".into()),
                &owned,
                false,
            )
            .unwrap();
        assert_eq!(cached.source, dto::NewsSource::Cache);
        assert_eq!(api.dlc_calls.load(Ordering::SeqCst), 1);
        assert!(next_missing.is_empty());
        assert!(cached.items[1]
            .header_image
            .as_deref()
            .is_some_and(|url| url.starts_with("ms-media://localhost/")));
    }
    #[test]
    fn runtime_reuses_handles_and_revokes_the_oldest_at_its_bound() {
        let f = Fixture::new();
        let asset = f.asset();
        let first = f.runtime.register(&f.media, asset.clone()).unwrap();
        assert_eq!(f.runtime.register(&f.media, asset.clone()).unwrap(), first);
        for index in 0..MAX_IMAGE_HANDLES {
            let path = asset.allowed_root.join(format!("{index}.gif"));
            std::fs::write(&path, b"GIF89a").unwrap();
            let next = AssetDescriptor {
                canonical_path: f.storage.canonicalize(&path).unwrap(),
                ..asset.clone()
            };
            f.runtime.register(&f.media, next).unwrap();
        }
        assert_eq!(f.runtime.handles.lock().unwrap().len(), MAX_IMAGE_HANDLES);
        assert!(f.media.descriptor_for_url(&first).is_none());
    }
}
