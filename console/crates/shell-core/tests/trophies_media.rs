use shell_core::{
    assets::*,
    captures::*,
    catalog::{Catalog, GameFact, LaunchMetadata},
    error::{CoreError, ErrorCode},
    ids::*,
    notifications::*,
    ports::*,
    settings::Preferences,
    time::*,
    trophies::*,
};
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc::SyncSender,
        Mutex,
    },
    task::{Context, Poll, Waker},
};
fn error(code: ErrorCode) -> CoreError {
    CoreError::new(code, "test error", true)
}
#[derive(Default)]
struct Fs(Mutex<HashMap<PathBuf, Vec<u8>>>);
impl StorageFs for Fs {
    fn read_limited(&self, p: &Path, limit: usize) -> PortResult<Vec<u8>> {
        let b = self
            .0
            .lock()
            .unwrap()
            .get(p)
            .cloned()
            .ok_or_else(|| error(ErrorCode::NotFound))?;
        if b.len() > limit {
            return Err(error(ErrorCode::Corrupt));
        }
        Ok(b)
    }
    fn replace_synced_atomic(&self, p: &Path, b: &[u8]) -> PortResult<()> {
        self.0.lock().unwrap().insert(p.into(), b.into());
        Ok(())
    }
    fn canonicalize(&self, p: &Path) -> PortResult<PathBuf> {
        Ok(p.into())
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn list_dir(&self, _: &Path, _: Option<&str>, _: usize) -> PortResult<DirectoryPage> {
        unimplemented!()
    }
    fn watch(&self, _: &[PathBuf], _: SyncSender<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unimplemented!()
    }
}
#[derive(Default)]
struct Time {
    utc: AtomicI64,
    mono: AtomicU64,
}
impl Clock for Time {
    fn utc_now(&self) -> i64 {
        self.utc.load(Ordering::SeqCst)
    }
    fn monotonic_now(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
    fn local_now(&self) -> LocalDateTime {
        unimplemented!()
    }
}
impl Time {
    fn set(&self, n: u64) {
        self.mono.store(n, Ordering::SeqCst);
        self.utc.store(n as i64, Ordering::SeqCst);
    }
}
#[derive(Default)]
struct Api {
    unlocked: AtomicBool,
    unlock_time: AtomicBool,
    fail: AtomicBool,
    calls: AtomicU64,
    global_calls: AtomicU64,
}
impl SteamApi for Api {
    fn owned<'a>(&'a self, _: &'a SteamCredentials) -> PortFuture<'a, Vec<u8>> {
        unimplemented!()
    }
    fn player_achievements<'a>(
        &'a self,
        _: &'a SteamCredentials,
        _: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err(error(ErrorCode::Network));
            }
            let time = if self.unlock_time.load(Ordering::SeqCst) {
                ",\"unlocktime\":10"
            } else {
                ""
            };
            Ok(format!("{{\"playerstats\":{{\"success\":true,\"achievements\":[{{\"apiname\":\"a\",\"achieved\":{}{time}}}]}}}}",u8::from(self.unlocked.load(Ordering::SeqCst))).into_bytes())
        })
    }
    fn schema<'a>(&'a self, _: &'a SteamCredentials, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            Ok(br#"{"game":{"availableGameStats":{"achievements":[{"name":"a"}]}}}"#.to_vec())
        })
    }
    fn global_percentages<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async {
            self.global_calls.fetch_add(1, Ordering::SeqCst);
            Err(error(ErrorCode::Network))
        })
    }
    fn fetch_trophy_icon<'a>(&'a self, _: &'a str) -> PortFuture<'a, AssetDescriptor> {
        unimplemented!()
    }
}
#[test]
fn local_trophies_work_without_key_and_keep_unlock_delta_semantics() {
    fn object(name: &str, body: &[u8]) -> Vec<u8> {
        let mut v = vec![0];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(body);
        v.push(8);
        v
    }
    fn text(name: &str, value: &str) -> Vec<u8> {
        let mut v = vec![1];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(value.as_bytes());
        v.push(0);
        v
    }
    fn number(name: &str, value: u32) -> Vec<u8> {
        let mut v = vec![2];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(value.to_le_bytes());
        v
    }
    let fs = Fs::default();
    let api = Api::default();
    let clock = Time::default();
    let service = TrophyService::default();
    let root = Path::new("data");
    let steam = Path::new("steam");
    let stats = steam.join("appcache/stats");
    let achievement = object(
        "0",
        &[
            text("name", "FIRST"),
            object("display", &object("name", &text("schinese", "第一"))),
        ]
        .concat(),
    );
    let schema = [
        object(
            "42",
            &object("stats", &object("1", &object("bits", &achievement))),
        ),
        vec![8],
    ]
    .concat();
    let user = |mask| {
        [
            object("cache", &object("1", &number("data", mask))),
            vec![8],
        ]
        .concat()
    };
    fs.0.lock()
        .unwrap()
        .insert(stats.join("UserGameStatsSchema_42.bin"), schema);
    fs.0.lock()
        .unwrap()
        .insert(stats.join("UserGameStats_1_42.bin"), user(0));
    let credentials = SteamCredentials {
        steam_id64: "76561197960265729".into(),
        api_key: String::new(),
    };
    let game = GameId("steam:42".into());
    let (baseline, delta) = run(service.get_game_with_local(
        &fs,
        &api,
        &clock,
        root,
        Some(steam),
        &credentials,
        &game,
        true,
    ))
    .unwrap();
    assert_eq!(baseline.cache.items[0].name, "第一");
    assert!(!baseline.cache.items[0].unlocked);
    assert!(delta.new_unlocks.is_empty());
    fs.0.lock()
        .unwrap()
        .insert(stats.join("UserGameStats_1_42.bin"), user(1));
    clock.set(31_000);
    let (updated, delta) = run(service.get_game_with_local(
        &fs,
        &api,
        &clock,
        root,
        Some(steam),
        &credentials,
        &game,
        true,
    ))
    .unwrap();
    assert!(updated.cache.platinum_awarded);
    assert_eq!(delta.new_unlocks.len(), 1);
    assert!(delta.platinum_newly_awarded);
    assert_eq!(api.calls.load(Ordering::SeqCst), 0);
    assert_eq!(api.global_calls.load(Ordering::SeqCst), 0);
}
fn run<F: Future>(f: F) -> F::Output {
    let w = Waker::noop();
    let mut c = Context::from_waker(w);
    let mut f = Box::pin(f);
    match f.as_mut().poll(&mut c) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("test future unexpectedly pending"),
    }
}
#[test]
fn cache_throttle_baseline_increment_and_accounts() {
    let fs = Fs::default();
    let api = Api::default();
    let clock = Time::default();
    let mut service = TrophyService::default();
    let root = Path::new("root");
    let game = GameId("steam:42".into());
    let mut cred = SteamCredentials {
        api_key: "secret".into(),
        steam_id64: "11111111111111111".into(),
    };
    let fetch = |s: &mut TrophyService, c: &SteamCredentials, refresh| {
        run(s.get_game(&fs, &api, &clock, root, c, &game, refresh))
    };
    let (set, delta) = fetch(&mut service, &cred, false).unwrap();
    assert!(!set.stale);
    assert!(delta.new_unlocks.is_empty());
    assert_eq!(set.cache.platinum_awarded_at, None);
    api.unlocked.store(true, Ordering::SeqCst);
    clock.set(29_999);
    assert!(fetch(&mut service, &cred, true)
        .unwrap()
        .1
        .new_unlocks
        .is_empty());
    assert_eq!(api.calls.load(Ordering::SeqCst), 1);
    clock.set(30_000);
    let (set, delta) = fetch(&mut service, &cred, true).unwrap();
    assert_eq!(delta.new_unlocks.len(), 1);
    assert!(delta.platinum_newly_awarded);
    assert!(set.cache.platinum_awarded);
    assert_eq!(set.cache.platinum_awarded_at, None);
    clock.set(60_000);
    let (_, delta) = fetch(&mut service, &cred, true).unwrap();
    assert!(delta.new_unlocks.is_empty());
    assert!(!delta.platinum_newly_awarded);
    clock.set(60_001);
    fetch(&mut service, &cred, false).unwrap();
    assert_eq!(api.calls.load(Ordering::SeqCst), 3);
    cred.steam_id64 = "22222222222222222".into();
    let (_, delta) = fetch(&mut service, &cred, false).unwrap();
    assert!(delta.new_unlocks.is_empty());
    assert!(!delta.platinum_newly_awarded);
    api.fail.store(true, Ordering::SeqCst);
    clock.set(1_000_000);
    let (set, _) = fetch(&mut service, &cred, false).unwrap();
    assert!(set.stale);
    let attempts = api.calls.load(Ordering::SeqCst);
    fetch(&mut service, &cred, true).unwrap();
    assert_eq!(api.calls.load(Ordering::SeqCst), attempts);
    cred.steam_id64 = "33333333333333333".into();
    assert_eq!(
        fetch(&mut service, &cred, true).unwrap_err().code,
        ErrorCode::Network
    );
    let attempts = api.calls.load(Ordering::SeqCst);
    assert_eq!(
        fetch(&mut service, &cred, true).unwrap_err().code,
        ErrorCode::Network
    );
    assert_eq!(api.calls.load(Ordering::SeqCst), attempts);
}
#[test]
fn legacy_schema_and_unknown_award_time_do_not_repeat_platinum() {
    let fs = Fs::default();
    let api = Api::default();
    api.unlocked.store(true, Ordering::SeqCst);
    let clock = Time::default();
    clock.set(30_000);
    let service = TrophyService::default();
    let cred = SteamCredentials {
        api_key: "secret".into(),
        steam_id64: "11111111111111111".into(),
    };
    let path = Path::new("root/trophies/11111111111111111/42.json");
    let old = br#"{"schema":1,"steamId64":"11111111111111111","appId":"42","fetchedAt":0,"baselineImported":true,"items":[],"platinumAwardedAt":1000}"#;
    let cache: TrophyCache = serde_json::from_slice(old).unwrap();
    assert!(cache.platinum_awarded);
    assert_eq!(cache.platinum_awarded_at.unwrap().timestamp_millis(), 1000);
    let encoded = serde_json::to_vec(&cache).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&encoded).unwrap()["platinumAwardedAt"],
        1000
    );
    assert_eq!(
        serde_json::from_slice::<TrophyCache>(&encoded).unwrap(),
        cache
    );
    let rfc = br#"{"schema":1,"steamId64":"11111111111111111","appId":"42","fetchedAt":0,"baselineImported":true,"items":[],"platinumAwardedAt":"1970-01-01T00:00:01Z"}"#;
    let rfc_cache: TrophyCache = serde_json::from_slice(rfc).unwrap();
    assert_eq!(rfc_cache, cache);
    assert_eq!(
        serde_json::from_value::<TrophyCache>(serde_json::to_value(&rfc_cache).unwrap()).unwrap(),
        cache
    );
    let mut imported = cache;
    imported.platinum_awarded_at = None;
    fs.0.lock()
        .unwrap()
        .insert(path.into(), serde_json::to_vec(&imported).unwrap());
    let (set, delta) = run(service.get_game(
        &fs,
        &api,
        &clock,
        Path::new("root"),
        &cred,
        &GameId("steam:42".into()),
        true,
    ))
    .unwrap();
    assert_eq!(delta.new_unlocks.len(), 1);
    assert!(!delta.platinum_newly_awarded);
    assert!(set.cache.platinum_awarded);
    assert_eq!(set.cache.platinum_awarded_at, None);
    assert_eq!(get_cabinet([&set.cache]).platinum_count, 1);
    let mut incomplete = set.cache.clone();
    incomplete.items[0].unlocked = false;
    assert_eq!(get_cabinet([&incomplete]).platinum_count, 0);
    assert_eq!(get_cabinet([&imported]).platinum_count, 0);
}

#[test]
fn baseline_uses_known_unlock_time_for_platinum() {
    let fs = Fs::default();
    let api = Api::default();
    api.unlocked.store(true, Ordering::SeqCst);
    api.unlock_time.store(true, Ordering::SeqCst);
    let cred = SteamCredentials {
        api_key: "secret".into(),
        steam_id64: "11111111111111111".into(),
    };
    let (set, delta) = run(TrophyService::default().get_game(
        &fs,
        &api,
        &Time::default(),
        Path::new("root"),
        &cred,
        &GameId("steam:42".into()),
        true,
    ))
    .unwrap();
    assert!(set.cache.platinum_awarded);
    assert_eq!(
        set.cache.platinum_awarded_at.unwrap().timestamp_millis(),
        10_000
    );
    assert!(!delta.platinum_newly_awarded);
}
#[test]
fn notices_and_capture_references() {
    let mut n = Notifications::default();
    let notice = Notice {
        id: NoticeId("x".into()),
        kind: NoticeKind::Trophy,
        occurred_at: 1,
        read_at: None,
        title: "t".into(),
        body: None,
        target: None,
    };
    assert!(push(&mut n, notice.clone()).unwrap());
    assert!(!push(&mut n, notice).unwrap());
    let mut preferences = Preferences {
        dnd: true,
        ..Preferences::default()
    };
    assert!(!toast_policy(&preferences, NoticeKind::Trophy, true));
    assert_eq!(list(&n).len(), 1);
    mark_read(&mut n, None, 5).unwrap();
    clear_read(&mut n);
    assert!(list(&n).is_empty());
    let fs = Fs::default();
    let mut captures = CaptureIndex::default();
    let id = CaptureId("cap".into());
    let game = GameId("steam:1".into());
    let files = CapturedFiles {
        capture_id: id.clone(),
        png_path: "root/p.png".into(),
        thumbnail_path: "root/t.png".into(),
        width: 10,
        height: 10,
        captured_at: 4,
        game_id: Some(game.clone()),
    };
    register_capture(&fs, Path::new("root"), &mut captures, &files).unwrap();
    let mut catalog = Catalog::default();
    catalog.facts.insert(
        game.clone(),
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
            id: game.clone(),
            platform: Platform::Steam,
            source_id: "1".into(),
            title: "Test".into(),
            tags: vec![],
            installed: true,
            install_root: None,
            install_bytes: None,
            launch: LaunchMetadata::Steam { app_id: "1".into() },
            assets: Default::default(),
        },
    );
    set_home_wallpaper(&mut preferences, &captures, &id, true).unwrap();
    set_game_background(&mut catalog, &captures, &game, &id).unwrap();
    let plan = prepare_delete_capture(&captures, &preferences, &catalog, &id).unwrap();
    assert!(plan.home_wallpaper);
    assert_eq!(plan.background_games, vec![game]);
    assert_eq!(captures.captures.len(), 1);
    let idx = index_game_assets(
        &fs,
        [AssetCandidate {
            id: "cover".into(),
            path: "root/a.png".into(),
            root: "root".into(),
            kind: AssetKind::Cover,
        }],
    )
    .unwrap();
    assert_eq!(resolve_asset(&idx, "cover").unwrap().mime, "image/png");
    assert!(resolve_asset(&idx, "unknown").is_err());
}
#[derive(Default)]
struct GateApi {
    open: AtomicBool,
    calls: AtomicU64,
}
impl SteamApi for GateApi {
    fn owned<'a>(&'a self, _: &'a SteamCredentials) -> PortFuture<'a, Vec<u8>> {
        unimplemented!()
    }
    fn player_achievements<'a>(
        &'a self,
        _: &'a SteamCredentials,
        app: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::poll_fn(move |_| {
            if app == "42" && !self.open.load(Ordering::SeqCst) {
                Poll::Pending
            } else {
                Poll::Ready(Ok(
                    br#"{"playerstats":{"success":true,"achievements":[]}}"#.to_vec()
                ))
            }
        }))
    }
    fn schema<'a>(&'a self, _: &'a SteamCredentials, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async { Ok(br#"{"game":{"gameName":"empty"}}"#.to_vec()) })
    }
    fn global_percentages<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async { Err(error(ErrorCode::Network)) })
    }
    fn fetch_trophy_icon<'a>(&'a self, _: &'a str) -> PortFuture<'a, AssetDescriptor> {
        unimplemented!()
    }
}
#[test]
fn same_game_shares_flight_and_other_game_proceeds() {
    let fs = Fs::default();
    let api = GateApi::default();
    let clock = Time::default();
    let service = TrophyService::default();
    let cred = SteamCredentials {
        api_key: "secret".into(),
        steam_id64: "11111111111111111".into(),
    };
    let g1 = GameId("steam:42".into());
    let g2 = GameId("steam:43".into());
    let root = Path::new("root");
    let mut a = Box::pin(service.get_game(&fs, &api, &clock, root, &cred, &g1, true));
    let mut b = Box::pin(service.get_game(&fs, &api, &clock, root, &cred, &g1, true));
    let mut c = Box::pin(service.get_game(&fs, &api, &clock, root, &cred, &g2, true));
    let w = Waker::noop();
    let mut cx = Context::from_waker(w);
    assert!(a.as_mut().poll(&mut cx).is_pending());
    assert!(b.as_mut().poll(&mut cx).is_pending());
    assert_eq!(api.calls.load(Ordering::SeqCst), 1);
    assert!(c.as_mut().poll(&mut cx).is_ready());
    assert_eq!(api.calls.load(Ordering::SeqCst), 2);
    api.open.store(true, Ordering::SeqCst);
    assert!(matches!(a.as_mut().poll(&mut cx), Poll::Ready(Ok(_))));
    let Poll::Ready(Ok((set, delta))) = b.as_mut().poll(&mut cx) else {
        panic!("waiter did not share result")
    };
    assert_eq!(set.source, TrophySource::Cache);
    assert!(delta.new_unlocks.is_empty());
    assert_eq!(api.calls.load(Ordering::SeqCst), 2);
}
#[derive(Default)]
struct DiscoverFs {
    paths: std::collections::HashSet<PathBuf>,
    canonical_overrides: std::collections::HashMap<PathBuf, PathBuf>,
}
impl StorageFs for DiscoverFs {
    fn canonicalize(&self, p: &Path) -> PortResult<PathBuf> {
        if let Some(target) = self.canonical_overrides.get(p) {
            Ok(target.clone())
        } else if self.paths.contains(p) {
            Ok(p.into())
        } else {
            Err(error(ErrorCode::NotFound))
        }
    }
    fn list_dir(&self, p: &Path, _: Option<&str>, _: usize) -> PortResult<DirectoryPage> {
        if !self.paths.contains(p) {
            return Err(error(ErrorCode::NotFound));
        }
        let entries = self
            .paths
            .iter()
            .filter(|x| x.parent() == Some(p))
            .map(|x| DirectoryEntry {
                path: x.clone(),
                is_dir: x.extension().is_none(),
            })
            .collect();
        Ok(DirectoryPage {
            path: p.into(),
            parent: p.parent().map(Path::to_owned),
            entries,
            next_cursor: None,
        })
    }
    fn read_limited(&self, _: &Path, _: usize) -> PortResult<Vec<u8>> {
        unimplemented!()
    }
    fn replace_synced_atomic(&self, _: &Path, _: &[u8]) -> PortResult<()> {
        unimplemented!()
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn watch(&self, _: &[PathBuf], _: SyncSender<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unimplemented!()
    }
}
#[test]
fn discover_legacy_layouts_soundtrack_and_safe_projection() {
    let mut fs = DiscoverFs::default();
    for p in [
        "cache",
        "cache/42",
        "cache/42/hash",
        "cache/42/hash/library_600x900.jpg",
        "cache/42_library_hero.jpg",
        "game",
        "game/game/main_menu/music/mp3",
        "game/game/main_menu/music/mp3/other.mp3",
        "game/game/main_menu/music/mp3/main_theme.mp3",
    ] {
        fs.paths.insert(p.into());
    }
    let idx =
        discover_steam_assets(&fs, Path::new("cache"), "42", Some(Path::new("game"))).unwrap();
    assert!(resolve_asset(&idx, "cover")
        .unwrap()
        .canonical_path
        .ends_with("hash/library_600x900.jpg"));
    assert!(resolve_asset(&idx, "hero")
        .unwrap()
        .canonical_path
        .ends_with("42_library_hero.jpg"));
    assert!(resolve_asset(&idx, "soundtrack")
        .unwrap()
        .canonical_path
        .ends_with("main_theme.mp3"));
    let items=merge_steam_responses(br#"{"playerstats":{"success":true,"achievements":[{"apiname":"a","achieved":1}]}}"#,br#"{"game":{"availableGameStats":{"achievements":[{"name":"a","icon":"https://cdn.example/a.png"}]}}}"#,None).unwrap();
    let view = trophy_view(&items[0], Some("media_1".into())).unwrap();
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("https"));
    assert!(json.contains("media_1"));
    assert!(trophy_view(&items[0], Some("https://example".into())).is_err());
}
#[test]
fn cancelled_flight_wakes_waiter_and_stays_throttled() {
    let fs = Fs::default();
    let api = GateApi::default();
    let clock = Time::default();
    let service = TrophyService::default();
    let cred = SteamCredentials {
        api_key: "secret".into(),
        steam_id64: "11111111111111111".into(),
    };
    let game = GameId("steam:42".into());
    let root = Path::new("root");
    let mut leader = Box::pin(service.get_game(&fs, &api, &clock, root, &cred, &game, true));
    let mut follower = Box::pin(service.get_game(&fs, &api, &clock, root, &cred, &game, true));
    let w = Waker::noop();
    let mut cx = Context::from_waker(w);
    assert!(leader.as_mut().poll(&mut cx).is_pending());
    assert!(follower.as_mut().poll(&mut cx).is_pending());
    drop(leader);
    assert!(matches!(
        follower.as_mut().poll(&mut cx),
        Poll::Ready(Err(_))
    ));
    assert!(run(service.get_game(&fs, &api, &clock, root, &cred, &game, true)).is_err());
    assert_eq!(api.calls.load(Ordering::SeqCst), 1);
    clock.set(30_000);
    api.open.store(true, Ordering::SeqCst);
    assert!(run(service.get_game(&fs, &api, &clock, root, &cred, &game, true)).is_ok());
    assert_eq!(api.calls.load(Ordering::SeqCst), 2);
}

#[test]
fn purchased_music_prefers_theme_and_rejects_escaped_paths() {
    use shell_core::assets::SteamMusicIndex;
    let mut fs = DiscoverFs::default();
    for path in [
        "steam",
        "steam/steamapps/music",
        "steam/steamapps/music/Example Game",
        "steam/steamapps/music/Example Game/Disc 1",
        "steam/steamapps/music/Example Game/Disc 1/01 opening.mp3",
        "steam/steamapps/music/Example Game/Disc 1/02 main theme.mp3",
    ] {
        fs.paths.insert(path.into());
    }
    let index = SteamMusicIndex::discover(&fs, Path::new("steam")).unwrap();
    let track = index.soundtrack(&fs, "Example Game").unwrap().unwrap();
    assert!(track.canonical_path.ends_with("02 main theme.mp3"));
    assert_eq!(track.allowed_root, PathBuf::from("steam/steamapps/music"));
    assert!(index.soundtrack(&fs, "Example").unwrap().is_none());
    fs.canonical_overrides.insert(
        PathBuf::from("steam/steamapps/music/Example Game/Disc 1/02 main theme.mp3"),
        PathBuf::from("outside/track.mp3"),
    );
    assert!(index.soundtrack(&fs, "Example Game").is_err());
    fs.canonical_overrides.insert(
        PathBuf::from("steam/steamapps/music"),
        PathBuf::from("outside"),
    );
    assert!(SteamMusicIndex::discover(&fs, Path::new("steam")).is_err());
}
