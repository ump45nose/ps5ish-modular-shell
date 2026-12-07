pub mod accounts;
pub mod captures;
pub mod downloads;
pub mod library;
pub mod news;
pub mod notifications;
pub mod plugins;
pub mod power;
pub mod session;
pub mod settings;
pub mod system;
pub mod trophies;

use crate::{coordinator::AppCoordinator, dto, error::IpcError};
use shell_core::error::{CoreError, ErrorCode};
use std::{path::PathBuf, sync::Mutex};
use tauri::{Emitter, State, WebviewWindow};

/// Established once by the host after the primary instance has acquired its lease.
pub struct CommandPaths {
    pub data_root: PathBuf,
}

#[derive(Default)]
pub struct SyncProgressState {
    status: Mutex<dto::SyncStatusView>,
}
impl SyncProgressState {
    pub fn snapshot(&self) -> dto::SyncStatusView {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn update_account_with(
        &self,
        f: impl FnOnce(&mut dto::SyncTaskStatus),
    ) -> dto::SyncStatusView {
        let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard.account);
        guard.account.updated_at = Some(chrono::Utc::now().to_rfc3339());
        guard.clone()
    }
    pub fn update_media_with(
        &self,
        f: impl FnOnce(&mut dto::SyncTaskStatus),
    ) -> dto::SyncStatusView {
        let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard.media);
        guard.media.updated_at = Some(chrono::Utc::now().to_rfc3339());
        guard.clone()
    }
    pub fn update_account(&self, app: &tauri::AppHandle, f: impl FnOnce(&mut dto::SyncTaskStatus)) {
        let snapshot = self.update_account_with(f);
        let _ = app.emit("sync:progress", snapshot);
    }
    pub fn update_media(&self, app: &tauri::AppHandle, f: impl FnOnce(&mut dto::SyncTaskStatus)) {
        let snapshot = self.update_media_with(f);
        let _ = app.emit("sync:progress", snapshot);
    }
}

#[tauri::command]
pub fn sync_get_status(
    window: WebviewWindow,
    state: State<'_, SyncProgressState>,
    coordinator: State<'_, AppCoordinator>,
) -> Result<dto::Read<dto::SyncStatusView>, IpcError> {
    main_only(window.label())?;
    Ok(dto::Read {
        rev: coordinator.snapshot().rev,
        data: state.snapshot(),
    })
}

pub(crate) fn denied() -> IpcError {
    CoreError::new(ErrorCode::AccessDenied, "Access denied", false).into()
}
pub(crate) fn invalid() -> IpcError {
    CoreError::new(ErrorCode::InvalidArgument, "Invalid request", false).into()
}
pub(crate) fn main_only(label: &str) -> Result<(), IpcError> {
    if label == "main" {
        Ok(())
    } else {
        Err(denied())
    }
}
pub(crate) fn game_access(
    label: &str,
    state: &crate::coordinator::CoordinatorState,
    game_id: &str,
) -> Result<(), IpcError> {
    match label {
        "main" => Ok(()),
        "overlay"
            if state.snapshot.session.game_id.as_deref() == Some(game_id)
                && state.snapshot.session.session_id.is_some() =>
        {
            Ok(())
        }
        _ => Err(denied()),
    }
}

#[cfg(test)]
mod sync_status_tests {
    use super::*;
    #[test]
    fn sync_progress_updates_account_and_media_independently() {
        let state = SyncProgressState::default();
        let snap = state.update_account_with(|s| {
            s.running = true;
            s.phase = Some("同步成就".into());
            s.current = 2;
            s.total = 5;
            s.succeeded = 1;
            s.failed = 1;
            s.current_game = Some("Hollow Knight".into());
        });
        assert!(snap.account.running);
        assert_eq!(snap.account.current, 2);
        assert_eq!(snap.account.total, 5);
        assert_eq!(snap.account.current_game.as_deref(), Some("Hollow Knight"));
        assert!(snap.account.updated_at.is_some());
        assert!(!snap.media.running);
        let snap = state.update_media_with(|s| {
            s.running = true;
            s.phase = Some("拉取壁纸".into());
            s.current = 1;
            s.total = 3;
            s.last_error = Some("单张图片超过 24MB 限制".into());
        });
        assert!(snap.media.running);
        assert_eq!(
            snap.media.last_error.as_deref(),
            Some("单张图片超过 24MB 限制")
        );
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["account"]["currentGame"], "Hollow Knight");
        assert_eq!(json["media"]["lastError"], "单张图片超过 24MB 限制");
    }
}
