use modular_shell_console::coordinator::recover_overrides;
use shell_core::{
    catalog::game_config::*,
    error::{CoreError, ErrorCode},
    ids::{GameId, SessionId},
    ports::*,
};
use shell_win::fs::WinStorageFs;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Default)]
struct System {
    hdr: Mutex<bool>,
    apply: Mutex<usize>,
    disconnected: bool,
    query_failed: bool,
    mode: Mutex<Option<String>>,
}
impl SystemControl for System {
    fn display_capabilities(&self) -> PortResult<DisplayCapabilities> {
        if self.query_failed {
            return Err(CoreError::new(ErrorCode::Io, r"secret C:\private", true));
        }
        if self.disconnected {
            let mut connected = System::default().display_capabilities()?;
            connected.displays.clear();
            connected.current.clear();
            return Ok(connected);
        }
        Ok(DisplayCapabilities {
            capabilities: SystemCapabilities {
                hdr_supported: true,
                hdr_writable: true,
                vrr_writable: false,
                audio_output_switchable: false,
                fps_available: false,
                reasons: BTreeMap::new(),
            },
            displays: vec![DisplayDevice {
                id: "d".into(),
                display_key: "key".into(),
                name: "display".into(),
                modes: [("m", 1920), ("intended", 1280), ("external", 3840)]
                    .into_iter()
                    .map(|(id, width)| DisplayMode {
                        id: id.into(),
                        width,
                        height: 1080,
                        refresh_numerator: 60,
                        refresh_denominator: 1,
                    })
                    .collect(),
            }],
            current: vec![DisplayState {
                display_id: "d".into(),
                display_key: "key".into(),
                mode_id: self
                    .mode
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| "m".into()),
                hdr_enabled: Some(*self.hdr.lock().unwrap()),
            }],
        })
    }
    fn apply_display(&self, req: DisplayRequest) -> PortResult<DisplayApplyResult> {
        let caps = self.display_capabilities()?;
        let old = caps.current[0].clone();
        if let Some(hdr) = req.hdr {
            *self.hdr.lock().unwrap() = hdr;
        }
        if let Some(mode) = req.mode_id {
            *self.mode.lock().unwrap() = Some(mode);
        }
        *self.apply.lock().unwrap() += 1;
        Ok(DisplayApplyResult {
            original: old,
            current: self.display_capabilities()?.current.remove(0),
            applied_fields: vec![DisplayField::Hdr],
        })
    }
    fn capabilities(&self) -> PortResult<SystemCapabilities> {
        unimplemented!()
    }
    fn display_state(&self) -> PortResult<Vec<DisplayState>> {
        unimplemented!()
    }
    fn audio_devices(&self) -> PortResult<Vec<AudioDevice>> {
        unimplemented!()
    }
    fn audio_state(&self) -> PortResult<AudioState> {
        unimplemented!()
    }
    fn set_audio_output(&self, _: &str) -> PortResult<AudioState> {
        unimplemented!()
    }
    fn set_volume(&self, _: f32) -> PortResult<AudioState> {
        unimplemented!()
    }
    fn power(&self, _: PowerKind) -> PortResult<()> {
        unimplemented!()
    }
    fn subscribe(&self, _: EventSink<SystemEvent>) -> PortResult<Box<dyn Subscription>> {
        unimplemented!()
    }
}
#[test]
fn restores_display_and_retries_failed_process_reset() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join(".spec/runs/stage-3")
        .join(format!(
            "recovery-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    let fs = WinStorageFs::new(root.clone()).unwrap();
    let path = root.join("active.json");
    let path = path.as_path();
    let original = OverrideValue::Hdr {
        display_key: "key".into(),
        enabled: false,
    };
    let intended = OverrideValue::Hdr {
        display_key: "key".into(),
        enabled: true,
    };
    let values = BTreeMap::from([
        (OverrideField::Hdr, (original, intended)),
        (
            OverrideField::Controller,
            (
                OverrideValue::Controller(ControllerConfig {
                    swap_confirm_back: false,
                    deadzone: 0.25,
                    rumble_strength: 1.0,
                }),
                OverrideValue::Controller(ControllerConfig {
                    swap_confirm_back: true,
                    deadzone: 0.3,
                    rumble_strength: 0.5,
                }),
            ),
        ),
        (
            OverrideField::PerfLevel,
            (
                OverrideValue::PerfLevel(GamePerfLevel::Off),
                OverrideValue::PerfLevel(GamePerfLevel::Fps),
            ),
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
    let system = System {
        hdr: Mutex::new(true),
        apply: Mutex::new(0),
        ..Default::default()
    };
    assert!(
        recover_overrides(&fs, path, &system, &mut active, |_| Err(CoreError::new(
            ErrorCode::Io,
            "restore failed",
            true
        )
        .into()))
        .is_err()
    );
    assert!(!*system.hdr.lock().unwrap());
    assert_eq!(*system.apply.lock().unwrap(), 1);
    assert!(!active.fields.contains_key(&OverrideField::Hdr));
    assert!(active.fields.contains_key(&OverrideField::Controller));
    assert!(active.fields.contains_key(&OverrideField::PerfLevel));
    assert!(matches!(
        shell_core::storage_io::load_document::<ActiveOverrides>(&fs, path, 1).unwrap(),
        shell_core::storage_io::LoadedDocument::Loaded { .. }
    ));
    let mut reset = Vec::new();
    recover_overrides(&fs, path, &system, &mut active, |field| {
        reset.push(field);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        reset,
        vec![OverrideField::Controller, OverrideField::PerfLevel]
    );
    assert!(matches!(
        shell_core::storage_io::load_document::<ActiveOverrides>(&fs, path, 1).unwrap(),
        shell_core::storage_io::LoadedDocument::Missing
    ));
}

#[test]
fn disconnected_unqueryable_and_externally_changed_display_retains_record_until_safe_retry() {
    use modular_shell_console::coordinator::override_recovery_pending;
    let root = std::env::temp_dir().join(format!(
        "console-recovery-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let fs = WinStorageFs::new(root.clone()).unwrap();
    let path = root.join("active_overrides.json");
    let mode = |width| OverrideValue::DisplayMode {
        display_key: "key".into(),
        mode: SemanticMode {
            width,
            height: 1080,
            refresh_numerator: 60,
            refresh_denominator: 1,
        },
    };
    let mut active = prepare_overrides(
        &fs,
        &path,
        "tx".into(),
        SessionId("session".into()),
        GameId("game".into()),
        BTreeMap::from([(OverrideField::DisplayMode, (mode(1920), mode(1280)))]),
    )
    .unwrap();
    record_apply_result(&fs, &path, &mut active, OverrideField::DisplayMode, true).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    // Device recovery is nonfatal; inability to persist its result is still an error.
    {
        use std::os::windows::fs::OpenOptionsExt;
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut startup_pending = Some(active.clone());
        let error = modular_shell_console::coordinator::recover_startup_overrides(
            &fs,
            &path,
            &System::default(),
            &mut startup_pending,
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::FileBusy);
        assert!(startup_pending.is_some());
        drop(locked);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    let conflict = prepare_overrides(
        &fs,
        &path,
        "new".into(),
        SessionId("new-session".into()),
        GameId("new-game".into()),
        BTreeMap::from([(OverrideField::DisplayMode, (mode(1920), mode(1280)))]),
    )
    .unwrap_err();
    assert_eq!(conflict.code, ErrorCode::FileBusy);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    let mut system = System {
        disconnected: true,
        mode: Mutex::new(Some("external".into())),
        ..Default::default()
    };
    for (disconnected, query_failed) in [(true, false), (false, true), (false, false)] {
        system.disconnected = disconnected;
        system.query_failed = query_failed;
        let error = recover_overrides(&fs, &path, &system, &mut active, |_| Ok(())).unwrap_err();
        assert_eq!(error, override_recovery_pending());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(*system.apply.lock().unwrap(), 0);
        assert_eq!(active.fields.len(), 1);
        let mut startup_pending = Some(active.clone());
        modular_shell_console::coordinator::recover_startup_overrides(
            &fs,
            &path,
            &system,
            &mut startup_pending,
            |_| Ok(()),
        )
        .unwrap();
        assert!(
            startup_pending.is_some(),
            "shell startup must retain pending device recovery"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    *system.mode.lock().unwrap() = Some("intended".into());
    recover_overrides(&fs, &path, &system, &mut active, |_| Ok(())).unwrap();
    assert_eq!(*system.apply.lock().unwrap(), 1);
    assert!(active.fields.is_empty());
    assert!(!path.exists());
    assert!(root.starts_with(std::env::temp_dir()));
    drop(fs);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn backup_recovery_is_persisted_deduplicated_and_redacted() {
    use modular_shell_console::coordinator::initialize_documents;
    use shell_core::{catalog::Catalog, notifications::Notifications, settings::StoredSettings};
    let root = std::env::temp_dir().join(format!(
        "console-backup-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let fs = WinStorageFs::new(root.clone()).unwrap();
    let data = root.join("data");
    let legacy = root.join("legacy");
    std::fs::create_dir_all(&data).unwrap();
    let mut settings = StoredSettings::default();
    settings.preferences.vibration = false;
    for (name, bytes) in [
        ("settings.json", serde_json::to_vec(&settings).unwrap()),
        (
            "catalog.json",
            serde_json::to_vec(&Catalog::default()).unwrap(),
        ),
        (
            "notifications.json",
            serde_json::to_vec(&Notifications::default()).unwrap(),
        ),
    ] {
        std::fs::write(data.join(format!("{name}.bak")), bytes).unwrap();
        std::fs::write(data.join(name), br"secret C:\private bad-json").unwrap();
    }
    let recovery_record = ActiveOverrides {
        schema: 1,
        transaction_id: "private-transaction".into(),
        session_id: SessionId("session".into()),
        game_id: GameId("game".into()),
        fields: BTreeMap::from([(
            OverrideField::Hdr,
            OverrideEntry {
                original: OverrideValue::Hdr {
                    display_key: "key".into(),
                    enabled: false,
                },
                intended: OverrideValue::Hdr {
                    display_key: "key".into(),
                    enabled: true,
                },
                status: ApplyStatus::Applied,
            },
        )]),
    };
    std::fs::write(
        data.join("active_overrides.json.bak"),
        serde_json::to_vec(&recovery_record).unwrap(),
    )
    .unwrap();
    std::fs::write(data.join("active_overrides.json"), b"bad-json").unwrap();
    std::fs::create_dir_all(legacy.join("standalone")).unwrap();
    std::fs::write(legacy.join("standalone/catalog.json"), br#"{"schema":1,"manualGames":[{"id":"test","title":"Imported","executablePath":"C:\\test\\game.exe"}]}"#).unwrap();
    let first = initialize_documents(&fs, &data, &legacy, 1000).unwrap();
    assert_eq!(first.catalog.facts.len(), 1);
    assert!(matches!(
        shell_core::storage_io::load_document::<Catalog>(&fs, &data.join("catalog.json"), 1)
            .unwrap(),
        shell_core::storage_io::LoadedDocument::Loaded {
            source: shell_core::storage_io::DocumentSource::Primary,
            ..
        }
    ));

    assert_eq!(first.pending_overrides.as_ref().unwrap(), &recovery_record);

    assert!(!first.settings.preferences.vibration);
    assert_eq!(first.notifications.notices.len(), 4);
    let encoded = serde_json::to_string(&first.notifications).unwrap();
    assert!(!encoded.contains("secret"));
    assert!(!encoded.contains("private"));
    let second = initialize_documents(&fs, &data, &legacy, 2000).unwrap();
    assert_eq!(first.notifications.notices, second.notifications.notices);
    let persisted: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("notifications.json")).unwrap()).unwrap();
    assert_eq!(persisted["notices"].as_array().unwrap().len(), 4);
    assert!(root.starts_with(std::env::temp_dir()));
    drop(fs);
    std::fs::remove_dir_all(root).unwrap();
}
