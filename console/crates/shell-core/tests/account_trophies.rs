use shell_core::{
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::*,
    time::{Clock, LocalDateTime},
    trophies::TrophyService,
};
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{mpsc::SyncSender, Mutex},
    task::{Context, Poll, Waker},
};

#[derive(Default)]
struct Fs(Mutex<HashMap<PathBuf, Vec<u8>>>);
impl StorageFs for Fs {
    fn read_limited(&self, path: &Path, _: usize) -> PortResult<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "missing", false))
    }
    fn replace_synced_atomic(&self, path: &Path, value: &[u8]) -> PortResult<()> {
        self.0.lock().unwrap().insert(path.into(), value.into());
        Ok(())
    }
    fn canonicalize(&self, _: &Path) -> PortResult<PathBuf> {
        unimplemented!()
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
struct Time;
impl Clock for Time {
    fn utc_now(&self) -> i64 {
        1000
    }
    fn monotonic_now(&self) -> u64 {
        1000
    }
    fn local_now(&self) -> LocalDateTime {
        unimplemented!()
    }
}
#[derive(Default)]
struct Api {
    calls: Mutex<usize>,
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
        unimplemented!()
    }
    fn schema<'a>(&'a self, _: &'a SteamCredentials, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        unimplemented!()
    }
    fn global_percentages<'a>(&'a self, _: &'a str) -> PortFuture<'a, Vec<u8>> {
        unimplemented!()
    }
    fn fetch_trophy_icon<'a>(&'a self, _: &'a str) -> PortFuture<'a, AssetDescriptor> {
        unimplemented!()
    }
    fn fetch_steam_achievements_xml<'a>(
        &'a self,
        id: &'a str,
        app: &'a str,
        cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            assert_eq!(id, "76561197960265729");
            assert_eq!(app, "42");
            assert_eq!(cookie, "76561197960265729||token");
            *self.calls.lock().unwrap() += 1;
            Ok(b"<playerstats><achievements><achievement closed='1'><apiname>FIRST</apiname><name>First</name><unlockTimestamp>10</unlockTimestamp></achievement></achievements></playerstats>".to_vec())
        })
    }
}
fn run<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("unexpected pending future"),
    }
}
#[test]
fn no_local_bin_uses_session_and_reuses_cached_trophies() {
    let fs = Fs::default();
    let api = Api::default();
    let service = TrophyService::default();
    let credentials = SteamCredentials {
        steam_id64: "76561197960265729".into(),
        api_key: String::new(),
    };
    let game = GameId("steam:42".into());
    let fetch = || {
        service.get_game_with_session(
            &fs,
            &api,
            &Time,
            Path::new("data"),
            Some(Path::new("steam")),
            &credentials,
            &game,
            false,
            Some("76561197960265729||token"),
        )
    };
    let (first, _) = run(fetch()).unwrap();
    assert!(first.cache.items[0].unlocked);
    assert_eq!(first.cache.items[0].unlocked_at, Some(10_000));
    let (cached, _) = run(fetch()).unwrap();
    assert_eq!(cached.cache.items, first.cache.items);
    assert_eq!(*api.calls.lock().unwrap(), 1);
}
