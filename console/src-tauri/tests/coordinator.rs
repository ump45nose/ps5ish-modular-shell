use modular_shell_console::{
    coordinator::{AppCoordinator, CoordinatorState, StartupDocuments},
    dto::*,
    error::IpcError,
};
use shell_core::{
    error::{CoreError, ErrorCode},
    settings::Preferences,
};
use std::sync::{Arc, Mutex};

fn state() -> CoordinatorState {
    CoordinatorState {
        documents: StartupDocuments::default(),
        snapshot: AppSnapshot {
            rev: 0,
            presentation_mode: PresentationMode::Lobby,
            session: SessionView::default(),
            games: vec![],
            collections: vec![],
            hidden_ids: vec![],
            settings: SettingsView {
                auto_start_steam: true,
                preferences: Preferences::default(),
                setup_complete: false,
                scan_steam: false,
                scan_epic: false,
                scan_xbox: false,
                enable_sdl_gamepad: false,
                auto_sync_owned_steam: false,
                steam_id64: None,
                has_steam_api_key: false,
                steam_api_key_mask: None,
                boot_mode: "default".into(),
                boot_media_url: None,
                boot_media_kind: None,
                boot_media_name: None,
                boot_media_missing: false,
            },
            controllers: vec![],
            downloads: vec![],
            unread_notice_count: 0,
            online: false,
        },
    }
}
#[test]
fn commit_persists_before_emitting_and_noops_do_not_advance() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let coordinator = AppCoordinator::new(
        state(),
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    )
    .unwrap();
    assert_eq!(
        coordinator
            .commit(|_| Ok(false), |_| panic!("no-op must not persist"), vec![])
            .unwrap()
            .rev,
        0
    );
    let err = coordinator
        .commit(
            |s| {
                s.snapshot.online = true;
                Ok(true)
            },
            |_| Err(CoreError::new(ErrorCode::Io, "C:\\secret\\key", true).into()),
            vec![],
        )
        .unwrap_err();
    assert!(!serde_json::to_string(&err).unwrap().contains("secret"));
    assert!(!coordinator.snapshot().online);
    assert!(events.lock().unwrap().is_empty());
    assert_eq!(
        coordinator
            .commit(
                |s| {
                    s.snapshot.online = true;
                    Ok(true)
                },
                |_| Ok(()),
                vec![]
            )
            .unwrap()
            .rev,
        1
    );
    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].rev, 1);
    assert_eq!(recorded[0].patch.online, Some(true));
    assert_eq!(
        serde_json::to_value(&recorded[0].patch).unwrap(),
        serde_json::json!({"online":true})
    );
}
#[test]
fn private_changes_are_committed_without_copying_secrets_into_events() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let coordinator = AppCoordinator::new(
        state(),
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    )
    .unwrap();
    coordinator
        .commit(
            |s| {
                s.documents.settings.credentials.steam_api_key = Some("private-key-value".into());
                Ok(true)
            },
            |_| Ok(()),
            vec![],
        )
        .unwrap();
    assert_eq!(
        coordinator
            .read(|s| s.documents.settings.credentials.steam_api_key.clone())
            .as_deref(),
        Some("private-key-value")
    );
    let json =
        serde_json::to_string(&(coordinator.snapshot(), events.lock().unwrap().clone())).unwrap();
    assert!(!json.contains("private-key-value"));
    assert!(!json.contains("steamApiKey\""));
}
#[test]
fn projection_contract_and_safe_integer() {
    let coordinator = AppCoordinator::new(state(), Arc::new(|_| {})).unwrap();
    let obj = serde_json::to_value(coordinator.snapshot()).unwrap();
    let mut keys: Vec<_> = obj
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "collections",
            "controllers",
            "downloads",
            "games",
            "hiddenIds",
            "online",
            "presentationMode",
            "rev",
            "session",
            "settings",
            "unreadNoticeCount"
        ]
    );
    let fields = obj["settings"].as_object().unwrap();
    assert!(fields.contains_key("hasSteamApiKey"));
    assert!(fields.contains_key("steamApiKeyMask"));
    assert!(!fields.contains_key("credentials"));
    assert!(coordinator
        .commit(
            |s| {
                s.snapshot.downloads.push(DownloadView {
                    game_id: "steam:1".into(),
                    kind: DownloadKind::Install,
                    status: DownloadStatus::Downloading,
                    downloaded_bytes: Some(9_007_199_254_740_992),
                    total_bytes: None,
                    bytes_per_second: None,
                    eta_seconds: None,
                });
                Ok(true)
            },
            |_| Ok(()),
            vec![]
        )
        .is_err());
}
#[test]
fn ipc_error_never_copies_port_diagnostics() {
    let error: IpcError = CoreError::new(
        ErrorCode::Network,
        "C:\\secret\\file key=private-key-value pid=123 hwnd=456",
        true,
    )
    .into();
    let json = serde_json::to_string(&error).unwrap();
    for secret in ["secret", "private-key-value", "123", "456"] {
        assert!(!json.contains(secret));
    }
}
#[test]
fn windows_converge_after_buffered_or_missed_patches() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let coordinator = AppCoordinator::new(
        state(),
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    )
    .unwrap();
    let baseline = coordinator.snapshot();
    coordinator
        .commit(
            |s| {
                s.snapshot.online = true;
                Ok(true)
            },
            |_| Ok(()),
            vec![],
        )
        .unwrap();
    coordinator
        .commit(
            |s| {
                s.documents.notifications.notices.extend((0..3).map(|i| {
                    shell_core::notifications::Notice {
                        id: shell_core::ids::NoticeId(format!("notice-{i}")),
                        kind: shell_core::notifications::NoticeKind::Info,
                        occurred_at: 0,
                        read_at: None,
                        title: "Notice".into(),
                        body: None,
                        target: None,
                    }
                }));
                Ok(true)
            },
            |_| Ok(()),
            vec![],
        )
        .unwrap();
    let saved = events.lock().unwrap().clone();
    let apply = |snapshot: &mut AppSnapshot, event: &StateChanged| -> bool {
        if event.rev <= snapshot.rev {
            return true;
        }
        if event.rev != snapshot.rev + 1 {
            return false;
        }
        if let Some(online) = event.patch.online {
            snapshot.online = online;
        }
        if let Some(count) = event.patch.unread_notice_count {
            snapshot.unread_notice_count = count;
        }
        snapshot.rev = event.rev;
        true
    };
    let mut main = baseline.clone();
    for event in &saved {
        assert!(apply(&mut main, event));
    }
    assert!(apply(&mut main, &saved[0])); // old replay ignored
    let mut overlay = baseline;
    if !apply(&mut overlay, &saved[1]) {
        overlay = coordinator.snapshot();
    }
    assert_eq!(main, overlay);
    assert_eq!(overlay, coordinator.snapshot());
}
#[test]
fn domain_projection_excludes_private_game_and_credential_data() {
    use modular_shell_console::coordinator::{project_documents, GameProjection, ProjectionInputs};
    use shell_core::{
        catalog::{GameFact, GameOverride, LaunchMetadata},
        ids::GameId,
        ports::Platform,
    };
    use std::collections::BTreeMap;
    let id = GameId("local:example".into());
    let mut docs = StartupDocuments::default();
    docs.settings.credentials.steam_api_key = Some("secret-token".into());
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
            platform: Platform::Local,
            source_id: "internal".into(),
            title: "Game".into(),
            tags: vec![],
            installed: true,
            install_root: Some("C:\\Private".into()),
            install_bytes: Some(123),
            launch: LaunchMetadata::Local {
                executable: "C:\\Private\\game.exe".into(),
                arguments: vec!["secret-argument".into()],
                working_directory: None,
            },
            assets: BTreeMap::new(),
        },
    );
    docs.catalog.overrides.insert(
        id.clone(),
        GameOverride {
            favorite: true,
            hidden: true,
            ..Default::default()
        },
    );
    let make_inputs = |cover| ProjectionInputs {
        games: BTreeMap::from([(
            id.clone(),
            GameProjection {
                can_start: true,
                can_install: false,
                platinum: false,
                trophy_progress: None,
                media: GameMedia {
                    cover,
                    hero: None,
                    logo: None,
                    trailer: None,
                    theme: None,
                    ..Default::default()
                },
            },
        )]),
        controllers: vec![],
        downloads: vec![],
        online: false,
    };
    let snapshot = project_documents(
        &docs,
        make_inputs(Some(
            "ms-media://localhost/0123456789abcdef0123456789abcdef".into(),
        )),
    )
    .unwrap();
    assert_eq!(snapshot.hidden_ids, vec!["local:example"]);
    let value = serde_json::to_string(&snapshot).unwrap();
    for secret in [
        "secret-token",
        "secret-argument",
        "C:\\\\Private",
        "game.exe",
        "internal",
    ] {
        assert!(!value.contains(secret));
    }
    assert!(project_documents(&docs, make_inputs(Some("C:\\Private\\cover.jpg".into()))).is_err());
}
#[test]
fn settings_flags_are_projected_from_the_persisted_document() {
    let coordinator = AppCoordinator::new(state(), Arc::new(|_| {})).unwrap();
    assert!(coordinator.snapshot().settings.enable_sdl_gamepad);
    assert!(!coordinator.snapshot().settings.auto_sync_owned_steam);
    coordinator
        .commit(
            |s| {
                s.documents.settings.enable_sdl_gamepad = false;
                s.documents.settings.auto_sync_owned_steam = true;
                Ok(true)
            },
            |_| Ok(()),
            vec![],
        )
        .unwrap();
    let settings = coordinator.snapshot().settings;
    assert!(!settings.enable_sdl_gamepad);
    assert!(settings.auto_sync_owned_steam);
}
