use shell_core::{
    catalog::{game_config::*, playtime::*, *},
    error::{CoreError, ErrorCode},
    ids::*,
    ports::*,
    settings::*,
    storage_io::*,
    time::*,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc::SyncSender, Mutex},
};
#[derive(Default)]
struct Fs {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
    fail_write: Mutex<bool>,
}
fn err(code: ErrorCode) -> CoreError {
    CoreError::new(code, "test I/O failure", false)
}
impl StorageFs for Fs {
    fn read_limited(&self, path: &Path, _: usize) -> PortResult<Vec<u8>> {
        self.files
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| err(ErrorCode::NotFound))
    }
    fn replace_synced_atomic(&self, path: &Path, data: &[u8]) -> PortResult<()> {
        if *self.fail_write.lock().unwrap() {
            return Err(err(ErrorCode::FileBusy));
        }
        let mut files = self.files.lock().unwrap();
        if let Some(old) = files.insert(path.into(), data.into()) {
            let mut name = path.as_os_str().to_owned();
            name.push(".bak");
            files.insert(name.into(), old);
        }
        Ok(())
    }
    fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
        unimplemented!()
    }
    fn remove_file(&self, path: &Path) -> PortResult<()> {
        self.files
            .lock()
            .unwrap()
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| err(ErrorCode::NotFound))
    }
    fn list_dir(&self, _: &Path, _: Option<&str>, _: usize) -> PortResult<DirectoryPage> {
        unimplemented!()
    }
    fn canonicalize(&self, _: &Path) -> PortResult<PathBuf> {
        unimplemented!()
    }
    fn watch(&self, _: &[PathBuf], _: SyncSender<FileChange>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
    fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        unimplemented!()
    }
}
fn fact(id: &str, platform: Platform) -> GameFact {
    let launch = match platform {
        Platform::Steam => LaunchMetadata::Steam {
            app_id: id[6..].into(),
        },
        Platform::Local => LaunchMetadata::Local {
            executable: "C:\\Games\\A.exe".into(),
            arguments: vec![],
            working_directory: None,
        },
        _ => unreachable!(),
    };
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
        id: GameId(id.into()),
        platform,
        source_id: "id".into(),
        title: "Game".into(),
        tags: vec![],
        installed: true,
        install_root: None,
        install_bytes: None,
        launch,
        assets: BTreeMap::new(),
    }
}
#[test]
fn older_game_facts_default_dlc_count() {
    let mut value = serde_json::to_value(fact("steam:1", Platform::Steam)).unwrap();
    assert_eq!(value["dlcCount"], 0);
    value.as_object_mut().unwrap().remove("dlcCount");
    assert_eq!(
        serde_json::from_value::<GameFact>(value).unwrap().dlc_count,
        0
    );
}
#[test]
fn settings_roundtrip_and_secrets_are_redacted() {
    let fs = Fs::default();
    let path = Path::new("settings.json");
    let mut settings = StoredSettings::default();
    assert!(settings.enable_sdl_gamepad);
    assert!(!settings.auto_sync_owned_steam);
    assert!(settings.auto_start_steam);
    assert!(settings.platform_sources.steam && settings.platform_sources.local);
    assert!(!settings.platform_sources.epic && !settings.platform_sources.xbox);
    let old: StoredSettings = serde_json::from_str(r#"{"schema":1}"#).unwrap();
    assert!(old.enable_sdl_gamepad);
    assert!(!old.auto_sync_owned_steam);
    assert!(old.auto_start_steam);
    let mut patch = SettingsPatch {
        enable_sdl_gamepad: Some(false),
        auto_sync_owned_steam: Some(true),
        auto_start_steam: Some(false),
        steam_api_key: SecretChange::Set("a-very-secret-key".into()),
        steam_id64: Some(Some("76561198000000000".into())),
        ..Default::default()
    };
    patch.preferences.insert("volume".into(), 35.into());
    let view = apply_patch(&fs, path, &mut settings, &patch).unwrap();
    assert_eq!(view.preferences.volume, 35);
    assert!(!view.enable_sdl_gamepad && view.auto_sync_owned_steam);
    assert!(!view.auto_start_steam);
    assert_eq!(view.steam_key_suffix.as_deref(), Some("****-key"));
    assert!(!serde_json::to_string(&view)
        .unwrap()
        .contains("a-very-secret-key"));
    assert!(!format!("{settings:?} {patch:?}").contains("a-very-secret-key"));
    assert!(
        matches!(load_settings(&fs, path).unwrap(), LoadedDocument::Loaded { value, .. } if value.preferences.volume == 35 && !value.enable_sdl_gamepad && value.auto_sync_owned_steam)
    );
    patch.steam_api_key = SecretChange::Set("tiny".into());
    assert_eq!(
        settings_view(&validate_patch(&settings, &patch).unwrap())
            .steam_key_suffix
            .as_deref(),
        Some("****")
    );
    patch.preferences.insert("volume".into(), 200.into());
    assert!(!format!("{:?}", validate_patch(&settings, &patch).unwrap_err()).contains("tiny"));
    *fs.fail_write.lock().unwrap() = true;
    patch.preferences.insert("volume".into(), 30.into());
    assert!(apply_patch(&fs, path, &mut settings, &patch).is_err());
    assert_eq!(settings.preferences.volume, 35);
}
#[test]
fn steam_baseline_preserves_larger_console_totals_and_session_history() {
    let mut catalog = Catalog::default();
    let game = fact("steam:42", Platform::Steam);
    let id = game.id.clone();
    reconcile_scan(&mut catalog, Platform::Steam, true, vec![game]).unwrap();
    let entry = catalog.overrides.entry(id.clone()).or_default();
    entry.total_seconds = 1000;
    entry.last_played_at = Some(20_000);
    entry.monthly_seconds.insert("2026-11".into(), 123);
    entry.hourly_seconds.insert(3, 123);
    entry.last_settled_session = Some(SessionId("previous".into()));
    let records = [
        (
            "42".into(),
            shell_core::scanners::SteamPlaytime {
                seconds: Some(600),
                last_played_at: Some(10_000),
            },
        ),
        (
            "99".into(),
            shell_core::scanners::SteamPlaytime {
                seconds: Some(50),
                last_played_at: None,
            },
        ),
    ]
    .into_iter()
    .collect();
    merge_steam_baseline(&mut catalog, &records);
    assert_eq!(catalog.overrides[&id].total_seconds, 1000);
    assert_eq!(catalog.overrides[&id].last_played_at, Some(20_000));
    assert!(!catalog.overrides.contains_key(&GameId("steam:99".into())));
    let records = [(
        "42".into(),
        shell_core::scanners::SteamPlaytime {
            seconds: Some(1200),
            last_played_at: Some(30_000),
        },
    )]
    .into_iter()
    .collect();
    merge_steam_baseline(&mut catalog, &records);
    let entry = &catalog.overrides[&id];
    assert_eq!(entry.total_seconds, 1200);
    assert_eq!(entry.last_played_at, Some(30_000));
    assert_eq!(entry.monthly_seconds["2026-11"], 123);
    assert_eq!(entry.hourly_seconds[&3], 123);
    assert_eq!(
        entry.last_settled_session,
        Some(SessionId("previous".into()))
    );
}
#[test]
fn scanning_local_dedup_collections_and_notes_roundtrip() {
    let mut c = Catalog::default();
    let game = fact("steam:1", Platform::Steam);
    let id = game.id.clone();
    reconcile_scan(&mut c, Platform::Steam, true, vec![game.clone()]).unwrap();
    toggle_favorite(&mut c, &id).unwrap();
    set_hidden(&mut c, &id, true).unwrap();
    save_note(&mut c, &id, "note".into()).unwrap();
    let mut updated = game.clone();
    updated.title = "new title".into();
    reconcile_scan(&mut c, Platform::Steam, true, vec![updated]).unwrap();
    assert!(c.overrides[&id].favorite && c.overrides[&id].hidden);
    assert_eq!(c.overrides[&id].note, "note");
    reconcile_scan(&mut c, Platform::Steam, false, vec![]).unwrap();
    assert!(c.facts[&id].installed);
    let group = Collection {
        id: CollectionId("col".into()),
        name: "Group".into(),
        members: Default::default(),
    };
    upsert_collection(&mut c, group).unwrap();
    let gid = CollectionId("col".into());
    assign_collection(&mut c, &gid, &id, true).unwrap();
    assign_collection(&mut c, &gid, &id, true).unwrap();
    assert_eq!(c.collections[&gid].members.len(), 1);
    assert!(assign_collection(&mut c, &gid, &GameId("steam:missing".into()), true).is_err());
    let local = fact(
        "local:00000000-0000-4000-8000-000000000001",
        Platform::Local,
    );
    let manual = ManualGame {
        id: local.id.clone(),
        canonical_executable: "C:\\Games\\A.exe".into(),
    };
    let first = add_local_games(&mut c, vec![(manual, local)]).unwrap();
    let local = fact(
        "local:00000000-0000-4000-8000-000000000002",
        Platform::Local,
    );
    let manual = ManualGame {
        id: local.id.clone(),
        canonical_executable: "c:/games/a.EXE".into(),
    };
    let second = add_local_games(&mut c, vec![(manual, local)]).unwrap();
    assert_eq!(first, second);
    let fs = Fs::default();
    let path = Path::new("catalog.json");
    save_document(&fs, path, &c).unwrap();
    let LoadedDocument::Loaded { mut value, .. } = load_document::<Catalog>(&fs, path, 1).unwrap()
    else {
        panic!()
    };
    assert_eq!(value.overrides[&id].note, "note");
    delete_collection(&mut value, &gid).unwrap();
    assert!(value.facts.contains_key(&id));
    reconcile_scan(&mut value, Platform::Steam, true, vec![]).unwrap();
    assert!(!value.facts[&id].installed);
}
struct Calendar;
impl LocalCalendar for Calendar {
    fn local_at(&self, t: i64) -> Result<LocalDateTime, CoreError> {
        let h = t.div_euclid(3_600_000);
        if h == 0 {
            Ok(LocalDateTime {
                year: 2024,
                month: 1,
                day: 31,
                hour: 23,
                minute: 0,
                second: 0,
            })
        } else {
            Ok(LocalDateTime {
                year: 2024,
                month: 2,
                day: 1,
                hour: (h - 1).rem_euclid(24) as u8,
                minute: 0,
                second: 0,
            })
        }
    }
    fn next_hour_boundary(&self, t: i64) -> Result<i64, CoreError> {
        Ok((t.div_euclid(3_600_000) + 1) * 3_600_000)
    }
}
#[test]
fn real_intervals_split_and_duplicate_is_idempotent() {
    let mut c = Catalog::default();
    let f = fact("steam:1", Platform::Steam);
    let id = f.id.clone();
    reconcile_scan(&mut c, Platform::Steam, true, vec![f]).unwrap();
    c.overrides.entry(id.clone()).or_default().total_seconds = 12_345; // imported total has no invented history
    let before = archive(&c, &id, 3_700_000, &Calendar).unwrap();
    assert!(before.months.iter().all(|v| v.seconds.is_none()));
    let session = SessionId("s1".into());
    let intervals = [RunningInterval {
        start: 3_540_000,
        end: 3_720_000,
    }];
    settle_session(&mut c, &id, &session, &intervals, &Calendar).unwrap();
    settle_session(&mut c, &id, &session, &intervals, &Calendar).unwrap();
    let a = archive(&c, &id, 3_720_000, &Calendar).unwrap();
    assert_eq!(a.total_seconds, 12_525);
    assert_eq!(a.months[10].seconds, Some(60));
    assert_eq!(a.months[11].seconds, Some(120));
    assert_eq!(a.hours[23], Some(60));
    assert_eq!(a.hours[0], Some(120));
    assert!(settle_session(
        &mut c,
        &id,
        &SessionId("s2".into()),
        &[
            RunningInterval { start: 1, end: 10 },
            RunningInterval { start: 5, end: 20 }
        ],
        &Calendar
    )
    .is_err());
    assert_eq!(c.overrides[&id].total_seconds, 12_525);
}
#[test]
fn durable_transaction_recovers_only_actual_changes_and_keeps_unresolved() {
    let fs = Fs::default();
    let path = Path::new("active.json");
    let original = OverrideValue::Hdr {
        display_key: "screen".into(),
        enabled: false,
    };
    let intended = OverrideValue::Hdr {
        display_key: "screen".into(),
        enabled: true,
    };
    let original_perf = OverrideValue::PerfLevel(GamePerfLevel::Off);
    let intended_perf = OverrideValue::PerfLevel(GamePerfLevel::Fps);
    let values = BTreeMap::from([
        (OverrideField::Hdr, (original.clone(), intended.clone())),
        (
            OverrideField::PerfLevel,
            (original_perf.clone(), intended_perf.clone()),
        ),
    ]);
    let mut active = prepare_overrides(
        &fs,
        path,
        "tx".into(),
        SessionId("session".into()),
        GameId("steam:1".into()),
        values,
    )
    .unwrap();
    record_apply_result(&fs, path, &mut active, OverrideField::Hdr, true).unwrap();
    // Crash before recording the second successful apply: Pending must be inferred from actual state.
    let LoadedDocument::Loaded {
        value: mut recovered,
        ..
    } = load_document::<ActiveOverrides>(&fs, path, 1).unwrap()
    else {
        panic!()
    };
    let observed = BTreeMap::from([
        (OverrideField::Hdr, intended.clone()),
        (OverrideField::PerfLevel, intended_perf.clone()),
    ]);
    let plan = restore_plan(&recovered, &observed);
    assert_eq!(plan.changes.len(), 2);
    assert!(plan.require_resolved().is_ok());
    assert!(record_restore_result(
        &fs,
        path,
        &mut recovered,
        OverrideField::Hdr,
        Some(&intended)
    )
    .is_err());
    record_restore_result(
        &fs,
        path,
        &mut recovered,
        OverrideField::Hdr,
        Some(&original),
    )
    .unwrap();
    let plan = restore_plan(&recovered, &BTreeMap::new());
    assert!(plan.require_resolved().is_err());
    assert!(load_document::<ActiveOverrides>(&fs, path, 1).is_ok());
    record_restore_result(
        &fs,
        path,
        &mut recovered,
        OverrideField::PerfLevel,
        Some(&original_perf),
    )
    .unwrap();
    assert!(matches!(
        load_document::<ActiveOverrides>(&fs, path, 1).unwrap(),
        LoadedDocument::Missing
    ));
    // Startup failure before any apply requires no writes to the system.
    let values = BTreeMap::from([(OverrideField::Hdr, (original.clone(), intended))]);
    let mut active = prepare_overrides(
        &fs,
        path,
        "tx2".into(),
        SessionId("s2".into()),
        GameId("steam:1".into()),
        values,
    )
    .unwrap();
    let plan = restore_plan(
        &active,
        &BTreeMap::from([(OverrideField::Hdr, original.clone())]),
    );
    assert!(plan.changes.is_empty());
    record_apply_result(&fs, path, &mut active, OverrideField::Hdr, false).unwrap();
    record_restore_result(&fs, path, &mut active, OverrideField::Hdr, None).unwrap();
}
