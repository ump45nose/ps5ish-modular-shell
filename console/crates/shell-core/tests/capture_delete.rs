use shell_core::{
    captures::*,
    catalog::Catalog,
    error::{CoreError, ErrorCode},
    ids::*,
    ports::*,
    settings::StoredSettings,
    storage_io::{load_document, Document, LoadedDocument},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::SyncSender,
        Mutex,
    },
};
fn err(c: ErrorCode) -> CoreError {
    CoreError::new(c, "injected", true)
}
#[derive(Default)]
struct Fs {
    files: Mutex<HashMap<PathBuf, Vec<u8>>>,
    redirects: Mutex<HashMap<PathBuf, PathBuf>>,
    calls: AtomicUsize,
    fail: AtomicUsize,
    crash: AtomicUsize,
}
impl Fs {
    fn before(&self) -> PortResult<usize> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail.load(Ordering::SeqCst) == n {
            Err(err(ErrorCode::AccessDenied))
        } else {
            Ok(n)
        }
    }
    fn after(&self, n: usize) {
        assert_ne!(self.crash.load(Ordering::SeqCst), n, "power loss");
    }
    fn put<T: serde::Serialize>(&self, p: &str, v: &T) {
        self.files
            .lock()
            .unwrap()
            .insert(p.into(), serde_json::to_vec(v).unwrap());
    }
    fn get<T: Document>(&self, p: &str) -> T {
        match load_document(self, Path::new(p), 1).unwrap() {
            LoadedDocument::Loaded { value, .. } => value,
            _ => panic!("missing"),
        }
    }
    fn reset(&self) {
        self.calls.store(0, Ordering::SeqCst);
        self.fail.store(0, Ordering::SeqCst);
        self.crash.store(0, Ordering::SeqCst);
    }
}
impl StorageFs for Fs {
    fn read_limited(&self, p: &Path, l: usize) -> PortResult<Vec<u8>> {
        self.before()?;
        let b = self
            .files
            .lock()
            .unwrap()
            .get(p)
            .cloned()
            .ok_or_else(|| err(ErrorCode::NotFound))?;
        if b.len() > l {
            return Err(err(ErrorCode::Corrupt));
        }
        Ok(b)
    }
    fn canonicalize(&self, p: &Path) -> PortResult<PathBuf> {
        self.before()?;
        let redirects = self.redirects.lock().unwrap();
        let files = self.files.lock().unwrap();
        let exists = p == Path::new("root")
            || redirects.contains_key(p)
            || files.contains_key(p)
            || files.keys().any(|file| file.starts_with(p));
        if !exists {
            return Err(err(ErrorCode::NotFound));
        }
        if let Some((from, to)) = redirects
            .iter()
            .filter(|(from, _)| p.starts_with(from))
            .max_by_key(|(from, _)| from.components().count())
        {
            return Ok(to.join(p.strip_prefix(from).unwrap()));
        }
        Ok(p.into())
    }
    fn replace_synced_atomic(&self, p: &Path, b: &[u8]) -> PortResult<()> {
        let n = self.before()?;
        {
            let mut f = self.files.lock().unwrap();
            if let Some(old) = f.get(p).cloned() {
                let mut bak = p.as_os_str().to_owned();
                bak.push(".bak");
                f.insert(bak.into(), old);
            }
            f.insert(p.into(), b.into());
        }
        self.after(n);
        Ok(())
    }
    fn rename_same_volume(&self, a: &Path, b: &Path) -> PortResult<()> {
        let n = self.before()?;
        {
            let mut f = self.files.lock().unwrap();
            if f.contains_key(b) {
                return Err(err(ErrorCode::FileBusy));
            }
            let bytes = f.remove(a).ok_or_else(|| err(ErrorCode::NotFound))?;
            f.insert(b.into(), bytes);
        }
        self.after(n);
        Ok(())
    }
    fn remove_file(&self, p: &Path) -> PortResult<()> {
        let n = self.before()?;
        self.files
            .lock()
            .unwrap()
            .remove(p)
            .ok_or_else(|| err(ErrorCode::NotFound))?;
        self.after(n);
        Ok(())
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
fn setup() -> (Fs, CaptureIndex, StoredSettings, Catalog) {
    let fs = Fs::default();
    let cap = Capture {
        id: CaptureId("one".into()),
        game_id: None,
        captured_at: 1,
        png_path: "captures/a.png".into(),
        thumbnail_path: "captures/t.png".into(),
        width: 1,
        height: 1,
    };
    let other = Capture {
        id: CaptureId("two".into()),
        png_path: "captures/b.png".into(),
        thumbnail_path: "captures/u.png".into(),
        ..cap.clone()
    };
    let index = CaptureIndex {
        schema: 1,
        captures: vec![cap, other],
    };
    let mut settings = StoredSettings::default();
    settings.preferences.home_wallpaper_ids = vec!["two".into(), "one".into()];
    let mut catalog = Catalog::default();
    let a = catalog
        .overrides
        .entry(GameId("steam:1".into()))
        .or_default();
    a.assets.insert("background".into(), "capture:one".into());
    a.assets.insert("cover".into(), "keep".into());
    catalog
        .overrides
        .entry(GameId("steam:2".into()))
        .or_default()
        .assets
        .insert("background".into(), "capture:two".into());
    fs.put("root/settings.json", &settings);
    fs.put("root/catalog.json", &catalog);
    fs.put("root/captures/index.json", &index);
    for p in [
        "root/captures/a.png",
        "root/captures/t.png",
        "root/captures/b.png",
        "root/captures/u.png",
    ] {
        fs.files
            .lock()
            .unwrap()
            .insert(p.into(), p.as_bytes().into());
    }
    (fs, index, settings, catalog)
}
fn commit(fs: &Fs, i: &CaptureIndex, s: &StoredSettings, c: &Catalog) -> Result<(), CoreError> {
    let p = prepare_delete_capture(i, &s.preferences, c, &CaptureId("one".into())).unwrap();
    commit_delete_capture(fs, Path::new("root"), p)
}
fn check(fs: &Fs) {
    let i: CaptureIndex = fs.get("root/captures/index.json");
    let s: StoredSettings = fs.get("root/settings.json");
    let c: Catalog = fs.get("root/catalog.json");
    let removed = !i.captures.iter().any(|x| x.id.0 == "one");
    assert_eq!(
        s.preferences.home_wallpaper_ids.contains(&"one".into()),
        !removed
    );
    assert!(s.preferences.home_wallpaper_ids.contains(&"two".into()));
    assert_eq!(
        c.overrides[&GameId("steam:1".into())]
            .assets
            .contains_key("background"),
        !removed
    );
    assert_eq!(
        c.overrides[&GameId("steam:1".into())].assets["cover"],
        "keep"
    );
    assert_eq!(
        c.overrides[&GameId("steam:2".into())].assets["background"],
        "capture:two"
    );
    assert!(i.captures.iter().any(|x| x.id.0 == "two"));
    let f = fs.files.lock().unwrap();
    for p in ["root/captures/a.png", "root/captures/t.png"] {
        assert_eq!(f.contains_key(Path::new(p)), !removed);
    }
    for p in ["root/captures/b.png", "root/captures/u.png"] {
        assert!(f.contains_key(Path::new(p)));
    }
    for p in [
        "root/captures/.pending-delete/0.png",
        "root/captures/.pending-delete/1.png",
        "root/captures/pending_delete.json",
        "root/captures/pending_delete.json.bak",
    ] {
        assert!(!f.contains_key(Path::new(p)));
    }
}
#[test]
fn every_io_failure_and_mutation_interruption_recovers() {
    let (fs, i, s, c) = setup();
    commit(&fs, &i, &s, &c).unwrap();
    let count = fs.calls.load(Ordering::SeqCst);
    check(&fs);
    for n in 1..=count {
        let (fs, i, s, c) = setup();
        fs.fail.store(n, Ordering::SeqCst);
        let result = commit(&fs, &i, &s, &c);
        if let Err(e) = result {
            assert_eq!(e.code, ErrorCode::AccessDenied, "operation {n}");
        }
        fs.reset();
        recover_pending_deletes(&fs, Path::new("root")).unwrap();
        recover_pending_deletes(&fs, Path::new("root")).unwrap();
        check(&fs);
    }
    for n in 1..=count {
        let (fs, i, s, c) = setup();
        fs.crash.store(n, Ordering::SeqCst);
        let _ = std::panic::catch_unwind(|| commit(&fs, &i, &s, &c));
        fs.reset();
        recover_pending_deletes(&fs, Path::new("root")).unwrap();
        recover_pending_deletes(&fs, Path::new("root")).unwrap();
        check(&fs);
    }
}
#[test]
fn journal_errors_are_visible() {
    let (fs, _, _, _) = setup();
    fs.files.lock().unwrap().insert(
        "root/captures/pending_delete.json".into(),
        b"broken".to_vec(),
    );
    assert_eq!(
        recover_pending_deletes(&fs, Path::new("root"))
            .unwrap_err()
            .code,
        ErrorCode::Corrupt
    );
    fs.reset();
    fs.fail.store(1, Ordering::SeqCst);
    assert_eq!(
        recover_pending_deletes(&fs, Path::new("root"))
            .unwrap_err()
            .code,
        ErrorCode::AccessDenied
    );
}
#[test]
fn recovery_retries_failures_and_keeps_unrelated_changes() {
    let (baseline, i, s, c) = setup();
    commit(&baseline, &i, &s, &c).unwrap();
    let count = baseline.calls.load(Ordering::SeqCst);
    for crash in 1..=count {
        let (sample, i, s, c) = setup();
        sample.crash.store(crash, Ordering::SeqCst);
        let interrupted = std::panic::catch_unwind(|| commit(&sample, &i, &s, &c));
        if interrupted.is_ok() {
            continue;
        }
        sample.reset();
        recover_pending_deletes(&sample, Path::new("root")).unwrap();
        let recovery_calls = sample.calls.load(Ordering::SeqCst);
        for fail in 1..=recovery_calls {
            let (fs, i, s, c) = setup();
            fs.crash.store(crash, Ordering::SeqCst);
            let _ = std::panic::catch_unwind(|| commit(&fs, &i, &s, &c));
            fs.reset();
            let mut latest: StoredSettings = fs.get("root/settings.json");
            latest.preferences.home_wallpaper_ids.push("new".into());
            fs.put("root/settings.json", &latest);
            let mut latest_catalog: Catalog = fs.get("root/catalog.json");
            latest_catalog
                .overrides
                .entry(GameId("steam:3".into()))
                .or_default()
                .assets
                .insert("cover".into(), "new".into());
            fs.put("root/catalog.json", &latest_catalog);
            fs.reset();
            fs.fail.store(fail, Ordering::SeqCst);
            let result = recover_pending_deletes(&fs, Path::new("root"));
            if let Err(e) = result {
                assert_eq!(
                    e.code,
                    ErrorCode::AccessDenied,
                    "crash {crash}, failure {fail}"
                );
            }
            fs.reset();
            recover_pending_deletes(&fs, Path::new("root")).unwrap();
            check(&fs);
            let latest: StoredSettings = fs.get("root/settings.json");
            assert!(latest
                .preferences
                .home_wallpaper_ids
                .contains(&"new".into()));
            let latest: Catalog = fs.get("root/catalog.json");
            assert_eq!(
                latest.overrides[&GameId("steam:3".into())].assets["cover"],
                "new"
            );
        }
    }
}
#[test]
fn conflicting_index_and_occupied_staging_do_not_move_files() {
    let (fs, mut index, settings, catalog) = setup();
    index.captures[1].png_path = index.captures[0].png_path.clone();
    fs.put("root/captures/index.json", &index);
    assert_eq!(
        commit(&fs, &index, &settings, &catalog).unwrap_err().code,
        ErrorCode::Corrupt
    );
    assert!(fs
        .files
        .lock()
        .unwrap()
        .contains_key(Path::new("root/captures/a.png")));
    let (fs, index, settings, catalog) = setup();
    fs.files.lock().unwrap().insert(
        "root/captures/.pending-delete/0.png".into(),
        b"occupied".to_vec(),
    );
    assert_eq!(
        commit(&fs, &index, &settings, &catalog).unwrap_err().code,
        ErrorCode::FileBusy
    );
    assert!(fs
        .files
        .lock()
        .unwrap()
        .contains_key(Path::new("root/captures/a.png")));
}
#[test]
fn future_journal_versions_are_never_overwritten_or_removed() {
    for primary_present in [false, true] {
        let (fs, index, settings, catalog) = setup();
        if primary_present {
            fs.put(
                "root/captures/pending_delete.json",
                &serde_json::json!({"schema":1,"capture":index.captures[0],"phase":"Staged"}),
            );
        }
        let future = br#"{"schema":2,"data":"preserve"}"#.to_vec();
        fs.files.lock().unwrap().insert(
            "root/captures/pending_delete.json.bak".into(),
            future.clone(),
        );
        let before = fs.files.lock().unwrap().clone();
        assert_eq!(
            recover_pending_deletes(&fs, Path::new("root"))
                .unwrap_err()
                .code,
            ErrorCode::FutureSchema
        );
        assert_eq!(
            commit(&fs, &index, &settings, &catalog).unwrap_err().code,
            ErrorCode::FutureSchema
        );
        assert_eq!(*fs.files.lock().unwrap(), before);
        assert_eq!(
            fs.files.lock().unwrap()[Path::new("root/captures/pending_delete.json.bak")],
            future
        );
    }
    let (fs, index, settings, catalog) = setup();
    fs.files.lock().unwrap().insert(
        "root/captures/pending_delete.json".into(),
        br#"{"schema":2}"#.to_vec(),
    );
    let before = fs.files.lock().unwrap().clone();
    assert_eq!(
        recover_pending_deletes(&fs, Path::new("root"))
            .unwrap_err()
            .code,
        ErrorCode::FutureSchema
    );
    assert_eq!(
        commit(&fs, &index, &settings, &catalog).unwrap_err().code,
        ErrorCode::FutureSchema
    );
    assert_eq!(*fs.files.lock().unwrap(), before);
}
#[test]
fn staging_and_recovery_reject_outside_parent_redirects() {
    let (fs, index, settings, catalog) = setup();
    fs.redirects
        .lock()
        .unwrap()
        .insert("root/captures/.pending-delete".into(), "outside".into());
    let before = fs.files.lock().unwrap().clone();
    assert_eq!(
        commit(&fs, &index, &settings, &catalog).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(*fs.files.lock().unwrap(), before);

    for redirect in ["root/captures/.pending-delete", "root/captures/shots"] {
        let (fs, mut index, settings, catalog) = setup();
        let old = PathBuf::from("root/captures/a.png");
        let staged = PathBuf::from("root/captures/.pending-delete/0.png");
        index.captures[0].png_path = "captures/shots/a.png".into();
        fs.put("root/captures/index.json", &index);
        let bytes = fs.files.lock().unwrap().remove(&old).unwrap();
        fs.files.lock().unwrap().insert(staged, bytes);
        fs.put(
            "root/captures/pending_delete.json",
            &serde_json::json!({"schema":1,"capture":index.captures[0],"phase":"Staged"}),
        );
        fs.redirects
            .lock()
            .unwrap()
            .insert(redirect.into(), "outside".into());
        let before = fs.files.lock().unwrap().clone();
        assert_eq!(
            recover_pending_deletes(&fs, Path::new("root"))
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(*fs.files.lock().unwrap(), before);
        fs.redirects.lock().unwrap().clear();
        recover_pending_deletes(&fs, Path::new("root")).unwrap();
        assert!(fs
            .files
            .lock()
            .unwrap()
            .contains_key(Path::new("root/captures/shots/a.png")));
        let _ = (&settings, &catalog);
    }
}
