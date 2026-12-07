use shell_core::{ids::GameId, ports::*};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Mutex,
};

#[test]
fn storage_game_and_actions_serialize() {
    let game = StorageGameSize {
        game_id: GameId("g".into()),
        drive_id: None,
        size_bytes: None,
        size_source: StorageSizeSource::Unknown,
        unavailable_reason: Some("inaccessible".into()),
    };
    let value = serde_json::json!({"gameId":"g", "driveId":null, "sizeBytes":null, "sizeSource":"unknown", "unavailableReason":"inaccessible"});
    assert_eq!(serde_json::to_value(&game).unwrap(), value);
    assert_eq!(
        serde_json::from_value::<StorageGameSize>(value).unwrap(),
        game
    );
    for (source, value) in [
        (StorageSizeSource::Manifest, "manifest"),
        (StorageSizeSource::Measured, "measured"),
        (StorageSizeSource::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(source).unwrap(), value);
    }
    for (action, value) in [
        (
            DownloadAction::Pause { game_id: None },
            serde_json::json!({"kind":"pause", "gameId":null}),
        ),
        (
            DownloadAction::Resume {
                game_id: Some(GameId("g".into())),
            },
            serde_json::json!({"kind":"resume", "gameId":"g"}),
        ),
        (
            DownloadAction::Prioritize {
                game_id: GameId("g".into()),
            },
            serde_json::json!({"kind":"prioritize", "gameId":"g"}),
        ),
        (
            DownloadAction::OpenPlatform {
                platform: Platform::Steam,
            },
            serde_json::json!({"kind":"open_platform", "platform":"steam"}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&action).unwrap(), value);
        assert_eq!(
            serde_json::from_value::<DownloadAction>(value).unwrap(),
            action
        );
    }
}
struct Backend(mpsc::SyncSender<()>, Mutex<mpsc::Receiver<()>>);
impl StorageBackend for Backend {
    fn summarize(
        &self,
        _: &[InstalledGameSize],
        cancelled: &AtomicBool,
    ) -> PortResult<StorageSummary> {
        self.0.send(()).unwrap();
        self.1.lock().unwrap().recv().unwrap();
        assert!(cancelled.load(Ordering::Acquire));
        Ok(StorageSummary {
            volumes: vec![],
            games: vec![],
        })
    }
    fn downloads_control(&self, _: DownloadAction) -> PortResult<ExternalOperation> {
        unreachable!()
    }
    fn uninstall(&self, _: UninstallPlan) -> PortResult<ExternalOperation> {
        unreachable!()
    }
}
#[test]
fn storage_backend_observes_cancellation_during_summary() {
    let (started_tx, started_rx) = mpsc::sync_channel(0);
    let (continue_tx, continue_rx) = mpsc::sync_channel(0);
    let backend = Backend(started_tx, Mutex::new(continue_rx));
    let cancelled = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let task = scope.spawn(|| backend.summarize(&[], &cancelled));
        started_rx.recv().unwrap();
        cancelled.store(true, Ordering::Release);
        continue_tx.send(()).unwrap();
        task.join().unwrap().unwrap();
    });
}

#[test]
fn nullable_platform_port_states() {
    let process = ProcessInfo {
        pid: 42,
        token: None,
        parent_pid: None,
        executable: None,
    };
    assert_eq!(process.pid, 42);
    assert!(process.token.is_none());

    let audio = AudioState {
        output_id: None,
        scalar: None,
    };
    let audio_json = serde_json::json!({"outputId": null, "scalar": null});
    assert_eq!(serde_json::to_value(&audio).unwrap(), audio_json);
    assert_eq!(
        serde_json::from_value::<AudioState>(audio_json).unwrap(),
        audio
    );

    let volumes = vec![
        StorageVolume {
            path: "C:/".into(),
            total_bytes: Some(100),
            available_bytes: Some(40),
            unavailable_reason: None,
        },
        StorageVolume {
            path: "D:/".into(),
            total_bytes: None,
            available_bytes: None,
            unavailable_reason: Some("inaccessible".into()),
        },
    ];
    let json = serde_json::json!([
        {"path":"C:/", "totalBytes":100, "availableBytes":40, "unavailableReason":null},
        {"path":"D:/", "totalBytes":null, "availableBytes":null, "unavailableReason":"inaccessible"}
    ]);
    assert_eq!(serde_json::to_value(&volumes).unwrap(), json);
    assert_eq!(
        serde_json::from_value::<Vec<StorageVolume>>(json).unwrap(),
        volumes
    );
}
