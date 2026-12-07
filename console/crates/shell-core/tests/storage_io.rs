use serde::{Deserialize, Serialize};
use shell_core::{
    error::{CoreError, ErrorCode},
    ports::*,
    storage_io::*,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc::SyncSender, Mutex},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TestDoc {
    schema: u32,
    data: String,
}
impl Document for TestDoc {
    fn schema(&self) -> u32 {
        self.schema
    }
}
fn doc(s: &str) -> TestDoc {
    TestDoc {
        schema: 1,
        data: s.into(),
    }
}
fn raw(d: &TestDoc) -> Vec<u8> {
    serde_json::to_vec(d).unwrap()
}
fn error(code: ErrorCode) -> CoreError {
    CoreError::new(code, "injected", false)
}
#[derive(Default)]
struct FakeFs {
    files: Mutex<HashMap<PathBuf, Vec<u8>>>,
    reads: Mutex<HashMap<PathBuf, ErrorCode>>,
    write_error: Mutex<Option<ErrorCode>>,
    write_errors: Mutex<HashMap<PathBuf, ErrorCode>>,
    remove_error: Mutex<Option<ErrorCode>>,
}
impl FakeFs {
    fn put(&self, path: &str, value: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .insert(path.into(), value.to_vec());
    }
    fn get(&self, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(Path::new(path)).cloned()
    }
}
impl StorageFs for FakeFs {
    fn read_limited(&self, path: &Path, limit: usize) -> PortResult<Vec<u8>> {
        if let Some(code) = self.reads.lock().unwrap().get(path) {
            return Err(error(*code));
        }
        let data = self
            .files
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| error(ErrorCode::NotFound))?;
        if data.len() > limit {
            return Err(error(ErrorCode::Corrupt));
        }
        Ok(data)
    }
    fn replace_synced_atomic(&self, path: &Path, bytes: &[u8]) -> PortResult<()> {
        if let Some(code) = *self.write_error.lock().unwrap() {
            return Err(error(code));
        }
        if let Some(code) = self.write_errors.lock().unwrap().get(path) {
            return Err(error(*code));
        }
        let mut files = self.files.lock().unwrap();
        if let Some(old) = files.insert(path.to_owned(), bytes.to_vec()) {
            let mut name = path.as_os_str().to_owned();
            name.push(".bak");
            files.insert(name.into(), old);
        }
        Ok(())
    }
    fn list_dir(
        &self,
        path: &Path,
        cursor: Option<&str>,
        limit: usize,
    ) -> PortResult<DirectoryPage> {
        let mut paths: Vec<_> = self
            .files
            .lock()
            .unwrap()
            .keys()
            .filter(|p| p.parent() == Some(path))
            .cloned()
            .collect();
        paths.sort();
        let offset = cursor.unwrap_or("0").parse::<usize>().unwrap();
        let end = (offset + limit.min(2)).min(paths.len());
        let normalized = Path::new("normalized").join(path);
        Ok(DirectoryPage {
            path: normalized.clone(),
            parent: path.parent().map(Path::to_owned),
            entries: paths[offset..end]
                .iter()
                .map(|p| DirectoryEntry {
                    path: normalized.join(p.file_name().unwrap()),
                    is_dir: false,
                })
                .collect(),
            next_cursor: (end < paths.len()).then(|| end.to_string()),
        })
    }
    fn canonicalize(&self, _: &Path) -> PortResult<PathBuf> {
        unimplemented!()
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, path: &Path) -> PortResult<()> {
        if let Some(code) = *self.remove_error.lock().unwrap() {
            return Err(error(code));
        }
        self.files
            .lock()
            .unwrap()
            .remove(path)
            .ok_or_else(|| error(ErrorCode::NotFound))?;
        Ok(())
    }
    fn watch(&self, _: &[PathBuf], _: SyncSender<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unimplemented!()
    }
}

#[test]
fn platform_cache_paths_atomic_recovery_enumeration_and_statistics() {
    use shell_core::{
        accounts::{parse_psn_trophy_details, AccountProvider},
        trophies::*,
    };
    let fs = FakeFs::default();
    let root = Path::new("data");
    for id in [
        "../escape",
        "..",
        "a/b",
        "a\\b",
        "C:drive",
        "a%2fb",
        "CON",
        "LPT1",
        "trailing.",
        "",
        "name:ads",
    ] {
        assert!(platform_cache_path(root, AccountProvider::Psn, id, "psn:valid").is_err());
        assert!(
            platform_cache_path(root, AccountProvider::Psn, "account", &format!("psn:{id}"))
                .is_err()
        );
    }
    assert!(platform_cache_path(root, AccountProvider::Psn, "account", "epic:game").is_err());
    let details = parse_psn_trophy_details(br#"{"trophies":[{"trophyId":0,"trophyType":"platinum","earned":true},{"trophyId":1,"trophyType":"gold","earned":true},{"trophyId":2,"trophyType":"silver","earned":true},{"trophyId":3,"trophyType":"bronze","earned":true},{"trophyId":4,"trophyType":"gold","earned":false}]}"#).unwrap();
    let mut cache = PlatformTrophyCache {
        schema: 1,
        provider: AccountProvider::Psn,
        account_id: "account".into(),
        game_id: "psn:NPWR123_00".into(),
        title: "Game".into(),
        cover_url: None,
        fetched_at: 1,
        platinum_awarded: details.platinum_awarded,
        platinum_awarded_at: None,
        items: details.items,
    };
    assert_eq!(
        platform_trophy_counts(&cache),
        TrophyCounts {
            platinum: 1,
            gold: 1,
            silver: 1,
            bronze: 1
        }
    );
    assert!(
        load_platform_cache(&fs, root, cache.provider, &cache.account_id, &cache.game_id)
            .unwrap()
            .is_none()
    );
    save_platform_cache(&fs, root, &cache).unwrap();
    let path =
        platform_cache_path(root, cache.provider, &cache.account_id, &cache.game_id).unwrap();
    cache.title = "Updated".into();
    *fs.write_error.lock().unwrap() = Some(ErrorCode::FileBusy);
    assert_eq!(
        save_platform_cache(&fs, root, &cache).unwrap_err().code,
        ErrorCode::FileBusy
    );
    *fs.write_error.lock().unwrap() = None;
    assert_eq!(
        load_platform_cache(&fs, root, cache.provider, &cache.account_id, &cache.game_id)
            .unwrap()
            .unwrap()
            .title,
        "Game"
    );
    save_platform_cache(&fs, root, &cache).unwrap();
    fs.put(path.to_str().unwrap(), b"broken");
    // Fail the replacement after recovery removes the corrupt primary.
    fs.write_errors
        .lock()
        .unwrap()
        .insert(path.clone(), ErrorCode::FileBusy);
    assert_eq!(
        save_platform_cache(&fs, root, &cache).unwrap_err().code,
        ErrorCode::FileBusy
    );
    assert!(fs.get(path.to_str().unwrap()).is_none());
    assert_eq!(
        load_platform_cache(&fs, root, cache.provider, &cache.account_id, &cache.game_id)
            .unwrap()
            .unwrap()
            .title,
        "Game"
    );
    assert_eq!(
        list_platform_caches(&fs, root, AccountProvider::Psn, "account")
            .unwrap()
            .len(),
        1
    );
    fs.write_errors.lock().unwrap().clear();
    save_platform_cache(&fs, root, &cache).unwrap();
    for id in ["psn:second", "psn:third"] {
        cache.game_id = id.into();
        save_platform_cache(&fs, root, &cache).unwrap();
    }
    cache.account_id = "other".into();
    save_platform_cache(&fs, root, &cache).unwrap();
    let sets = list_platform_caches(&fs, root, AccountProvider::Psn, "account").unwrap();
    assert_eq!(sets.len(), 3);
    let cabinet = get_platform_cabinet(&sets);
    assert_eq!(
        (
            cabinet.points,
            cabinet.level,
            cabinet.level_progress,
            cabinet.platinum_count
        ),
        (1305, 3, 105, 3)
    );
    let mut cross_platform = Vec::new();
    for provider in [
        AccountProvider::Psn,
        AccountProvider::Xbox,
        AccountProvider::Epic,
    ] {
        let mut set = sets[0].clone();
        set.provider = provider;
        set.game_id = format!("{}:game", provider_key(provider));
        cross_platform.push(set);
    }
    assert_eq!(get_platform_cabinet(&cross_platform), cabinet);
    cache.provider = AccountProvider::Xbox;
    assert!(save_platform_cache(&fs, root, &cache).is_err());
    assert_eq!(get_platform_cabinet([]).points, 0);
}
#[test]
fn first_create_and_atomic_replacement_with_backup() {
    let fs = FakeFs::default();
    let path = Path::new("settings.json");
    assert!(matches!(
        load_document::<TestDoc>(&fs, path, 1).unwrap(),
        LoadedDocument::Missing
    ));
    save_document(&fs, path, &doc("first")).unwrap();
    save_document(&fs, path, &doc("second")).unwrap();
    assert_eq!(
        serde_json::from_slice::<TestDoc>(&fs.get("settings.json.bak").unwrap()).unwrap(),
        doc("first")
    );
    assert!(
        matches!(load_document::<TestDoc>(&fs, path, 1).unwrap(), LoadedDocument::Loaded { value, source: DocumentSource::Primary, .. } if value == doc("second"))
    );
}
#[test]
fn corrupt_primary_recovers_from_backup_and_saves() {
    let fs = FakeFs::default();
    fs.put("x", b"broken");
    fs.put("x.bak", &raw(&doc("backup")));
    assert!(
        matches!(load_document::<TestDoc>(&fs, Path::new("x"), 1).unwrap(), LoadedDocument::Loaded { value, source: DocumentSource::Backup, diagnostics } if value == doc("backup") && !diagnostics.is_empty())
    );
    assert_eq!(fs.get("x").unwrap(), b"broken");
    save_document(&fs, Path::new("x"), &doc("new")).unwrap();
    assert_eq!(fs.get("x.corrupt").unwrap(), b"broken");
    assert_eq!(fs.get("x.bak").unwrap(), raw(&doc("backup")));
    assert!(
        matches!(load_document::<TestDoc>(&fs, Path::new("x"), 1).unwrap(), LoadedDocument::Loaded { value, source: DocumentSource::Primary, .. } if value == doc("new"))
    );
}
#[test]
fn recovery_failures_and_interruption_leave_backup_readable() {
    // Failure preserving the corrupt bytes, deleting the primary, and installing
    // the replacement represent the three independently fallible steps.
    for step in 0..3 {
        let fs = FakeFs::default();
        fs.put("x", b"broken");
        fs.put("x.bak", &raw(&doc("backup")));
        match step {
            0 => {
                fs.write_errors
                    .lock()
                    .unwrap()
                    .insert("x.corrupt".into(), ErrorCode::FileBusy);
            }
            1 => *fs.remove_error.lock().unwrap() = Some(ErrorCode::AccessDenied),
            _ => {
                fs.write_errors
                    .lock()
                    .unwrap()
                    .insert("x".into(), ErrorCode::FileBusy);
            }
        }
        assert!(save_document(&fs, Path::new("x"), &doc("new")).is_err());
        assert_eq!(fs.get("x.bak").unwrap(), raw(&doc("backup")));
        assert!(
            matches!(load_document::<TestDoc>(&fs, Path::new("x"), 1).unwrap(), LoadedDocument::Loaded { value, source: DocumentSource::Backup, .. } if value == doc("backup"))
        );
        if step == 2 {
            // This is also the state after a process interruption between removal
            // and installation; the next attempt can create the primary safely.
            assert_eq!(fs.get("x"), None);
            fs.write_errors.lock().unwrap().clear();
            save_document(&fs, Path::new("x"), &doc("new")).unwrap();
            assert_eq!(fs.get("x.bak").unwrap(), raw(&doc("backup")));
        }
    }
}
#[test]
fn corrupt_primary_with_future_backup_refuses_recovery() {
    let fs = FakeFs::default();
    let future = TestDoc {
        schema: 2,
        data: "future".into(),
    };
    fs.put("x", b"broken");
    fs.put("x.bak", &raw(&future));
    assert_eq!(
        save_document(&fs, Path::new("x"), &doc("new"))
            .unwrap_err()
            .code,
        ErrorCode::FutureSchema
    );
    assert_eq!(fs.get("x").unwrap(), b"broken");
    assert_eq!(fs.get("x.bak").unwrap(), raw(&future));
}
#[test]
fn valid_primary_cannot_replace_future_backup() {
    let fs = FakeFs::default();
    let current = raw(&doc("current"));
    let future = raw(&TestDoc {
        schema: 2,
        data: "future".into(),
    });
    fs.put("x", &current);
    fs.put("x.bak", &future);
    assert_eq!(
        save_document(&fs, Path::new("x"), &doc("new"))
            .unwrap_err()
            .code,
        ErrorCode::FutureSchema
    );
    assert_eq!(fs.get("x").unwrap(), current);
    assert_eq!(fs.get("x.bak").unwrap(), future);
}
#[test]
fn double_corruption_preserves_both_sources() {
    let fs = FakeFs::default();
    fs.put("x", b"primary");
    fs.put("x.bak", b"backup");
    assert_eq!(
        load_document::<TestDoc>(&fs, Path::new("x"), 1)
            .unwrap_err()
            .code,
        ErrorCode::Corrupt
    );
    assert_eq!(fs.get("x.corrupt").unwrap(), b"primary");
    assert_eq!(fs.get("x.bak.corrupt").unwrap(), b"backup");
    assert_eq!(fs.get("x").unwrap(), b"primary");
    assert_eq!(fs.get("x.bak").unwrap(), b"backup");
}
#[test]
fn access_and_busy_are_never_treated_as_missing_or_reset() {
    for code in [ErrorCode::AccessDenied, ErrorCode::FileBusy] {
        let fs = FakeFs::default();
        fs.put("x", &raw(&doc("old")));
        fs.reads.lock().unwrap().insert("x".into(), code);
        assert_eq!(
            load_document::<TestDoc>(&fs, Path::new("x"), 1)
                .unwrap_err()
                .code,
            code
        );
        assert_eq!(
            save_document(&fs, Path::new("x"), &doc("new"))
                .unwrap_err()
                .code,
            code
        );
        assert_eq!(fs.get("x").unwrap(), raw(&doc("old")));
    }
}
#[test]
fn future_schema_is_read_only_and_write_failure_preserves_original() {
    let fs = FakeFs::default();
    let future = TestDoc {
        schema: 2,
        data: "future".into(),
    };
    fs.put("x", &raw(&future));
    assert_eq!(
        load_document::<TestDoc>(&fs, Path::new("x"), 1)
            .unwrap_err()
            .code,
        ErrorCode::FutureSchema
    );
    assert_eq!(
        save_document(&fs, Path::new("x"), &doc("new"))
            .unwrap_err()
            .code,
        ErrorCode::FutureSchema
    );
    assert_eq!(fs.get("x").unwrap(), raw(&future));
    fs.put("x", &raw(&doc("old")));
    *fs.write_error.lock().unwrap() = Some(ErrorCode::FileBusy);
    assert_eq!(
        save_document(&fs, Path::new("x"), &doc("new"))
            .unwrap_err()
            .code,
        ErrorCode::FileBusy
    );
    assert_eq!(fs.get("x").unwrap(), raw(&doc("old")));
    assert_eq!(fs.get("x.bak"), None);
}
