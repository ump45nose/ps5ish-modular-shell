use shell_core::{
    catalog::Catalog,
    error::{CoreError, ErrorCode},
    ids::GameId,
    migration::{apply_import_plan, build_import_plan, MigrationRecord},
    ports::*,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc::SyncSender, Mutex},
};
fn err(code: ErrorCode) -> CoreError {
    CoreError::new(code, "injected", false)
}
#[derive(Default)]
struct Fs {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
    fail_read: Mutex<BTreeMap<PathBuf, ErrorCode>>,
    fail_write: Mutex<Option<PathBuf>>,
}
impl Fs {
    fn put(&self, p: impl AsRef<Path>, b: impl AsRef<[u8]>) {
        self.files
            .lock()
            .unwrap()
            .insert(p.as_ref().into(), b.as_ref().to_vec());
    }
    fn get(&self, p: impl AsRef<Path>) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(p.as_ref()).cloned()
    }
}
impl StorageFs for Fs {
    fn read_limited(&self, p: &Path, limit: usize) -> PortResult<Vec<u8>> {
        if let Some(c) = self.fail_read.lock().unwrap().get(p) {
            return Err(err(*c));
        }
        let b = self.get(p).ok_or_else(|| err(ErrorCode::NotFound))?;
        if b.len() > limit {
            return Err(err(ErrorCode::Corrupt));
        }
        Ok(b)
    }
    fn list_dir(&self, p: &Path, _: Option<&str>, _: usize) -> PortResult<DirectoryPage> {
        let files = self.files.lock().unwrap();
        let entries = files
            .keys()
            .filter(|x| x.parent() == Some(p))
            .map(|x| DirectoryEntry {
                path: x.clone(),
                is_dir: false,
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return Err(err(ErrorCode::NotFound));
        }
        Ok(DirectoryPage {
            path: p.into(),
            parent: p.parent().map(Path::to_owned),
            entries,
            next_cursor: None,
        })
    }
    fn replace_synced_atomic(&self, p: &Path, b: &[u8]) -> PortResult<()> {
        if self.fail_write.lock().unwrap().as_deref() == Some(p) {
            return Err(err(ErrorCode::FileBusy));
        }
        let mut f = self.files.lock().unwrap();
        if let Some(old) = f.insert(p.into(), b.to_vec()) {
            let mut n = p.as_os_str().to_owned();
            n.push(".bak");
            f.insert(n.into(), old);
        }
        Ok(())
    }
    fn canonicalize(&self, p: &Path) -> PortResult<PathBuf> {
        Ok(p.into())
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, p: &Path) -> PortResult<()> {
        self.files.lock().unwrap().remove(p);
        Ok(())
    }
    fn watch(&self, _: &[PathBuf], _: SyncSender<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unimplemented!()
    }
}
fn old(p: &str) -> PathBuf {
    Path::new("old").join("standalone").join(p)
}
fn new(p: &str) -> PathBuf {
    Path::new("new").join(p)
}
fn plan(fs: &Fs) -> Result<shell_core::migration::ImportPlan, CoreError> {
    build_import_plan(fs, Path::new("old"), Path::new("new"), 1000)
}
fn fixture(fs: &Fs) {
    fs.put(old("settings.json"),b"\xef\xbb\xbf{\"SCHEMA\":1, /* comment */ \"steamId64\":\"76561198000000001\", \"scanSteam\":false,}");
    fs.put(old("catalog.json"),br#"{"schema":1,"manualGames":[{"id":"old-id","title":"Local","executablePath":"C:\\Games\\game.exe"}],"remoteSteamGames":[{"appId":"123","name":"Owned","playtimeSeconds":60}],"overrides":{"steam:local:123":{"favorite":true,"playtimeSeconds":90},"xbox:local:Family!App":{"hidden":true},"epic:local:missing":{"favorite":true}}}"#);
    fs.put(old("trophies/123.json"),br#"{"schema":1,"appId":123,"fetchedAtUtc":"2025-01-01T00:00:00Z","data":{"items":[{"apiName":"WIN","name":"Win","unlocked":true,"globalPercent":5.0,"unlockTimeUtc":"2024-01-01T00:00:00Z"}]}}"#);
}
#[test]
fn missing_directory_initializes_and_repeat_is_noop() {
    let fs = Fs::default();
    let p = plan(&fs).unwrap();
    apply_import_plan(&fs, &p).unwrap();
    let marker = fs.get(new("migration.json")).unwrap();
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    assert_eq!(marker, fs.get(new("migration.json")).unwrap());
}
#[test]
fn legacy_remote_playtime_survives_default_override() {
    let fs = Fs::default();
    fs.put(old("catalog.json"), br#"{"schema":1,"remoteSteamGames":[{"appId":"123","name":"Owned","playtimeSeconds":3600,"lastPlayedUtc":"2025-02-01T00:00:00Z"}],"overrides":{"steam:local:123":{"favorite":true,"playtimeSeconds":0,"lastActivityUtc":"2025-01-01T00:00:00Z"}}}"#);
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let catalog: Catalog = serde_json::from_slice(&fs.get(new("catalog.json")).unwrap()).unwrap();
    let entry = &catalog.overrides[&GameId("steam:123".into())];
    assert!(entry.favorite);
    assert_eq!(entry.total_seconds, 3600);
    assert_eq!(entry.last_played_at, Some(1738368000000));
}
#[test]
fn target_preflight_uses_a_backup_only_when_needed() {
    let fs = Fs::default();
    fixture(&fs);
    let backup = serde_json::to_vec(&Catalog::default()).unwrap();
    fs.put(new("catalog.json"), b"broken");
    fs.put(new("catalog.json.bak"), &backup);
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let catalog: Catalog = serde_json::from_slice(&fs.get(new("catalog.json")).unwrap()).unwrap();
    assert!(catalog.facts.contains_key(&GameId("steam:123".into())));
    let fs = Fs::default();
    fs.put(new("catalog.json"), &backup);
    fs.put(new("catalog.json.bak"), b"broken");
    assert!(plan(&fs).is_ok());
    fs.fail_read
        .lock()
        .unwrap()
        .insert(new("catalog.json.bak"), ErrorCode::AccessDenied);
    assert!(plan(&fs).is_ok());
    fs.fail_read.lock().unwrap().clear();
    fs.put(new("catalog.json.bak"), br#"{"schema":2}"#);
    assert_eq!(plan(&fs).unwrap_err().code, ErrorCode::FutureSchema);
}
#[test]
fn retry_preserves_source_and_user_changes_and_imports_account() {
    let fs = Fs::default();
    fixture(&fs);
    let before = fs.files.lock().unwrap().clone();
    *fs.fail_write.lock().unwrap() = Some(new("migration.json"));
    let p = plan(&fs).unwrap();
    assert_eq!(
        apply_import_plan(&fs, &p).unwrap_err().code,
        ErrorCode::FileBusy
    );
    let path = new("catalog.json");
    let mut c: Catalog = serde_json::from_slice(&fs.get(&path).unwrap()).unwrap();
    assert_eq!(c.overrides[&GameId("steam:123".into())].total_seconds, 90);
    c.overrides
        .get_mut(&GameId("steam:123".into()))
        .unwrap()
        .note = "user edit".into();
    fs.put(&path, serde_json::to_vec(&c).unwrap());
    *fs.fail_write.lock().unwrap() = None;
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let c: Catalog = serde_json::from_slice(&fs.get(path).unwrap()).unwrap();
    assert_eq!(c.overrides[&GameId("steam:123".into())].total_seconds, 90);
    assert_eq!(c.overrides[&GameId("steam:123".into())].note, "user edit");
    assert!(c.overrides.contains_key(&GameId("xbox:Family!App".into())));
    assert_eq!(c.manual_games.len(), 1);
    assert!(fs.get(new("trophies/76561198000000001/123.json")).is_some());
    let trophy: shell_core::trophies::TrophyCache =
        serde_json::from_slice(&fs.get(new("trophies/76561198000000001/123.json")).unwrap())
            .unwrap();
    assert!(trophy.platinum_awarded);
    assert_eq!(
        trophy.platinum_awarded_at.unwrap().timestamp_millis(),
        1704067200000
    );
    let record: MigrationRecord =
        serde_json::from_slice(&fs.get(new("migration.json")).unwrap()).unwrap();
    assert!(record
        .unresolved_overrides
        .contains_key("epic:local:missing"));
    for (p, b) in before {
        assert_eq!(fs.get(p).unwrap(), b);
    }
}
#[test]
fn unknown_and_denied_sources_and_future_targets_do_not_write() {
    for code in [ErrorCode::AccessDenied, ErrorCode::FileBusy] {
        let fs = Fs::default();
        fs.fail_read
            .lock()
            .unwrap()
            .insert(old("settings.json"), code);
        assert_eq!(plan(&fs).unwrap_err().code, code);
        assert!(fs.get(new("migration.json")).is_none());
    }
    for (schema, code) in [(0, ErrorCode::Unsupported), (2, ErrorCode::FutureSchema)] {
        let fs = Fs::default();
        fs.put(old("settings.json"), format!("{{\"schema\":{schema}}}"));
        assert_eq!(plan(&fs).unwrap_err().code, code);
    }
    let fs = Fs::default();
    fixture(&fs);
    fs.put(new("settings.json"), br#"{"schema":2}"#);
    assert_eq!(plan(&fs).unwrap_err().code, ErrorCode::FutureSchema);
    assert_eq!(fs.get(new("settings.json")).unwrap(), br#"{"schema":2}"#);
    assert!(fs.get(new("catalog.json")).is_none());
}
#[test]
fn unassigned_trophy_does_not_use_new_account() {
    let fs = Fs::default();
    fixture(&fs);
    fs.put(old("settings.json"), br#"{"schema":1}"#);
    fs.put(
        new("settings.json"),
        br#"{"schema":1,"credentials":{"steamId64":"76561198000000002"}}"#,
    );
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    assert!(fs.get(new("trophies/76561198000000002/123.json")).is_none());
    let r: MigrationRecord =
        serde_json::from_slice(&fs.get(new("migration.json")).unwrap()).unwrap();
    assert!(r
        .diagnostics
        .iter()
        .any(|x| x.contains("account attribution")));
    assert!(fs.get(old("trophies/123.json")).is_some());
}
#[test]
fn epic_mapping_uses_scanned_app_name_and_manual_arguments_are_preserved() {
    use shell_core::catalog::{GameFact, LaunchMetadata};
    use shell_core::ports::Platform;
    let fs = Fs::default();
    let id = GameId("epic:CatalogItem".into());
    let mut c = Catalog::default();
    c.facts.insert(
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
            platform: Platform::Epic,
            source_id: "CatalogItem".into(),
            title: "Epic".into(),
            tags: vec![],
            installed: true,
            install_root: None,
            install_bytes: None,
            launch: LaunchMetadata::Epic {
                namespace: "ns".into(),
                catalog_item_id: "CatalogItem".into(),
                app_name: "EpicApp".into(),
            },
            assets: BTreeMap::new(),
        },
    );
    fs.put(new("catalog.json"), serde_json::to_vec(&c).unwrap());
    fs.put(old("catalog.json"),br#"{"schema":1,"manualGames":[{"id":"12345678-1234-1234-1234-123456789abc","title":"Local","executablePath":"game.exe","arguments":"--name \"two words\" --empty \"\""}],"overrides":{"epic:local:EpicApp":{"favorite":true}}}"#);
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let result: Catalog = serde_json::from_slice(&fs.get(new("catalog.json")).unwrap()).unwrap();
    assert!(result.overrides[&id].favorite);
    let local = &result.facts[&GameId("local:12345678-1234-1234-1234-123456789abc".into())];
    match &local.launch {
        LaunchMetadata::Local { arguments, .. } => {
            assert_eq!(arguments, &["--name", "two words", "--empty", ""])
        }
        _ => panic!("expected local"),
    }
}
#[test]
fn existing_manual_path_wins_without_creating_a_duplicate() {
    use shell_core::catalog::{GameFact, LaunchMetadata, ManualGame};
    let fs = Fs::default();
    let id = GameId("local:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into());
    let mut catalog = Catalog::default();
    catalog.manual_games.insert(
        id.clone(),
        ManualGame {
            id: id.clone(),
            canonical_executable: "C:\\Games\\game.exe".into(),
        },
    );
    catalog.facts.insert(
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
            platform: Platform::Local,
            source_id: "a".into(),
            title: "Existing".into(),
            tags: vec![],
            installed: true,
            install_root: None,
            install_bytes: None,
            launch: LaunchMetadata::Local {
                executable: "C:\\Games\\game.exe".into(),
                arguments: vec![],
                working_directory: None,
            },
            assets: BTreeMap::new(),
        },
    );
    fs.put(new("catalog.json"), serde_json::to_vec(&catalog).unwrap());
    fs.put(old("catalog.json"),br#"{"schema":1,"manualGames":[{"id":"legacy","title":"Old","executablePath":"c:/games/game.exe"}],"overrides":{"local:local:legacy":{"favorite":true}}}"#);
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let catalog: Catalog = serde_json::from_slice(&fs.get(new("catalog.json")).unwrap()).unwrap();
    assert_eq!(catalog.manual_games.len(), 1);
    assert_eq!(catalog.facts[&id].title, "Existing");
    assert!(catalog.overrides[&id].favorite);
}
#[test]
fn unknown_platinum_time_survives_interrupted_and_repeated_import() {
    let fs = Fs::default();
    fixture(&fs);
    fs.put(old("trophies/123.json"), br#"{"schema":1,"appId":123,"fetchedAtUtc":"2025-01-01T00:00:00Z","data":{"items":[{"apiName":"WIN","unlocked":true}]}}"#);
    let source = fs.get(old("trophies/123.json")).unwrap();
    let path = new("trophies/76561198000000001/123.json");
    *fs.fail_write.lock().unwrap() = Some(new("migration.json"));
    assert_eq!(
        apply_import_plan(&fs, &plan(&fs).unwrap())
            .unwrap_err()
            .code,
        ErrorCode::FileBusy
    );
    assert!(fs.get(new("migration.json")).is_none());
    let mut cache: shell_core::trophies::TrophyCache =
        serde_json::from_slice(&fs.get(&path).unwrap()).unwrap();
    assert!(cache.platinum_awarded && cache.baseline_imported);
    assert_eq!(cache.platinum_awarded_at, None);
    cache.fetched_at = 777;
    fs.put(&path, serde_json::to_vec(&cache).unwrap());
    *fs.fail_write.lock().unwrap() = None;
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let after: shell_core::trophies::TrophyCache =
        serde_json::from_slice(&fs.get(&path).unwrap()).unwrap();
    assert_eq!(after, cache);
    assert_eq!(source, fs.get(old("trophies/123.json")).unwrap());
    let marker = fs.get(new("migration.json")).unwrap();
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    assert_eq!(marker, fs.get(new("migration.json")).unwrap());
    assert_eq!(
        serde_json::from_slice::<shell_core::trophies::TrophyCache>(&fs.get(&path).unwrap())
            .unwrap(),
        cache
    );
}

#[test]
fn legacy_settings_imports_gamepad_and_steam_sync_without_modifying_source() {
    let fs = Fs::default();
    let source = br#"{"schema":1,"enableSdlGamepad":false,"autoSyncOwnedSteam":true}"#;
    fs.put(old("settings.json"), source);
    apply_import_plan(&fs, &plan(&fs).unwrap()).unwrap();
    let settings: shell_core::settings::StoredSettings =
        serde_json::from_slice(&fs.get(new("settings.json")).unwrap()).unwrap();
    assert!(!settings.enable_sdl_gamepad && settings.auto_sync_owned_steam);
    assert_eq!(fs.get(old("settings.json")).unwrap(), source);
}
