use super::{denied, main_only, CommandPaths};
use crate::{
    coordinator::AppCoordinator,
    dto::{Commit, NoticeScreen, NoticeTarget, NoticeView, Read},
    error::IpcError,
};
use shell_core::{
    ids::NoticeId,
    notifications::{self, Notice, NoticeTarget as DomainTarget},
    storage_io::save_document,
};
use std::sync::Arc;
use tauri::{Emitter, State, WebviewWindow};

fn date(ms: i64) -> Result<String, IpcError> {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|v| v.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .ok_or_else(super::invalid)
}

pub(crate) fn project(notice: &Notice) -> Result<NoticeView, IpcError> {
    let target = notice.target.as_ref().map(|target| match target {
        DomainTarget::Game(id) => NoticeTarget {
            screen: NoticeScreen::Home,
            game_id: Some(id.0.clone()),
        },
        DomainTarget::Trophies(id) => NoticeTarget {
            screen: NoticeScreen::Trophies,
            game_id: Some(id.0.clone()),
        },
        DomainTarget::Downloads => NoticeTarget {
            screen: NoticeScreen::Downloads,
            game_id: None,
        },
        DomainTarget::Settings => NoticeTarget {
            screen: NoticeScreen::Settings,
            game_id: None,
        },
        DomainTarget::Captures => NoticeTarget {
            screen: NoticeScreen::Captures,
            game_id: None,
        },
    });
    Ok(NoticeView {
        id: notice.id.0.clone(),
        kind: notice.kind,
        occurred_at: date(notice.occurred_at)?,
        read_at: notice.read_at.map(date).transpose()?,
        title: notice.title.clone(),
        body: notice.body.clone(),
        target,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum NoticeSource {
    Trophy,
    Screenshot,
}

pub(super) fn notice_save_outcome<T>(
    result: Result<T, IpcError>,
    source: NoticeSource,
    emit: impl FnOnce(&str) -> Result<(), ()>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(_) => {
            let message = match source {
                NoticeSource::Trophy => "Trophy notification could not be saved",
                NoticeSource::Screenshot => "Screenshot notification could not be saved",
            };
            eprintln!("{message}");
            if emit(message).is_err() {
                eprintln!("Unable to publish notification diagnostic");
            }
            None
        }
    }
}

pub(crate) fn report_notice_save<T>(
    app: &tauri::AppHandle,
    source: NoticeSource,
    result: Result<T, IpcError>,
) -> Option<T> {
    notice_save_outcome(result, source, |message| {
        app.emit(
            "window:diagnostic",
            serde_json::json!({ "message": message }),
        )
        .map_err(|_| ())
    })
}

pub(crate) fn deliver_notices(
    app: &tauri::AppHandle,
    coordinator: &AppCoordinator,
    rev: u64,
    inserted: Vec<NoticeView>,
) -> Result<(), IpcError> {
    for view in inserted {
        // Preferences can change after persistence and before display dispatch.
        let toast = coordinator.read(|state| toast_allowed(state, view.kind));
        let payload = serde_json::json!({"rev": rev, "notice": view, "toast": toast});
        if toast {
            crate::window_orchestrator::host::show_toast(app.clone(), view.id, payload, 5000)
                .map_err(|_| {
                    IpcError::from(shell_core::error::CoreError::new(
                        shell_core::error::ErrorCode::Io,
                        "Notice display failed",
                        true,
                    ))
                })?;
        } else {
            app.emit("notifications:pushed", payload).map_err(|_| {
                IpcError::from(shell_core::error::CoreError::new(
                    shell_core::error::ErrorCode::Io,
                    "Notice event failed",
                    true,
                ))
            })?;
        }
    }
    Ok(())
}

fn toast_allowed(
    state: &crate::coordinator::CoordinatorState,
    kind: notifications::NoticeKind,
) -> bool {
    notifications::toast_policy(
        &state.documents.settings.preferences,
        kind,
        state.snapshot.session.session_id.is_some(),
    )
}

pub(crate) fn persist_notices(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    notices: Vec<Notice>,
    expected_account: Option<&shell_core::ports::SteamCredentials>,
) -> Result<(Commit, Vec<NoticeView>), IpcError> {
    let views = notices.iter().map(project).collect::<Result<Vec<_>, _>>()?;
    let mut inserted = Vec::new();
    let commit = coordinator.commit(
        |state| {
            if expected_account.is_some_and(|account| {
                let credentials = &state.documents.settings.credentials;
                credentials.steam_id64.as_deref() != Some(account.steam_id64.as_str())
                    || credentials.steam_api_key.as_deref().unwrap_or_default() != account.api_key
            }) {
                return Err(shell_core::error::CoreError::new(
                    shell_core::error::ErrorCode::StaleSession,
                    "Steam account changed",
                    true,
                )
                .into());
            }
            for (notice, view) in notices.into_iter().zip(views) {
                if notifications::push(&mut state.documents.notifications, notice)? {
                    inserted.push(view);
                }
            }
            Ok(!inserted.is_empty())
        },
        |state| {
            save_document(fs, path, &state.documents.notifications)?;
            Ok(())
        },
        vec![],
    )?;
    Ok((commit, inserted))
}

#[tauri::command]
pub fn notifications_list(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
) -> Result<Read<Vec<NoticeView>>, IpcError> {
    if !matches!(window.label(), "main" | "overlay") {
        return Err(denied());
    }
    coordinator.read(|state| {
        Ok(Read {
            rev: state.snapshot.rev,
            data: notifications::list(&state.documents.notifications)
                .iter()
                .map(project)
                .collect::<Result<_, _>>()?,
        })
    })
}

pub(crate) fn mark_read(
    coordinator: &AppCoordinator,
    fs: &dyn shell_core::ports::StorageFs,
    path: &std::path::Path,
    id: Option<String>,
    now: i64,
) -> Result<Commit, IpcError> {
    coordinator.commit(
        |state| {
            let before = state.documents.notifications.notices.clone();
            notifications::mark_read(
                &mut state.documents.notifications,
                id.map(NoticeId).as_ref(),
                now,
            )?;
            Ok(before != state.documents.notifications.notices)
        },
        |state| {
            save_document(fs, path, &state.documents.notifications)?;
            Ok(())
        },
        vec![],
    )
}

#[tauri::command]
pub fn notifications_mark_read(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
    id: Option<String>,
) -> Result<Commit, IpcError> {
    if !matches!(window.label(), "main" | "overlay") {
        return Err(denied());
    }
    mark_read(
        &coordinator,
        platform.ports.storage.as_ref(),
        &paths.data_root.join("notifications.json"),
        id,
        platform.ports.clock.utc_now(),
    )
}

#[tauri::command]
pub fn notifications_clear_read(
    window: WebviewWindow,
    coordinator: State<'_, AppCoordinator>,
    platform: State<'_, Arc<shell_win::platform::WinPlatform>>,
    paths: State<'_, CommandPaths>,
) -> Result<Commit, IpcError> {
    main_only(window.label())?;
    coordinator.commit(
        |state| {
            let before = state.documents.notifications.notices.len();
            notifications::clear_read(&mut state.documents.notifications);
            Ok(before != state.documents.notifications.notices.len())
        },
        |state| {
            save_document(
                platform.ports.storage.as_ref(),
                &paths.data_root.join("notifications.json"),
                &state.documents.notifications,
            )?;
            Ok(())
        },
        vec![],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::{
        project_documents, CoordinatorState, ProjectionInputs, StartupDocuments,
    };
    use shell_core::ids::{GameId, NoticeId};
    use shell_core::notifications::{NoticeKind, NoticeTarget};
    #[test]
    fn read_and_projection_persist_without_duplicate_revisions() {
        let root = std::env::temp_dir().join(format!(
            "notice-w34-{}",
            crate::commands::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let mut docs = StartupDocuments::default();
        docs.notifications.notices.push(Notice {
            id: NoticeId("n1".into()),
            kind: NoticeKind::Trophy,
            occurred_at: 0,
            read_at: None,
            title: "Unlocked".into(),
            body: None,
            target: Some(NoticeTarget::Trophies(GameId("steam:1".into()))),
        });
        let snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let path = root.join("notifications.json");
        let first = mark_read(&coordinator, &fs, &path, Some("n1".into()), 1000).unwrap();
        assert_eq!(first.rev, 1);
        assert_eq!(coordinator.snapshot().unread_notice_count, 0);
        assert_eq!(
            mark_read(&coordinator, &fs, &path, Some("n1".into()), 2000)
                .unwrap()
                .rev,
            1
        );
        let saved: shell_core::storage_io::LoadedDocument<notifications::Notifications> =
            shell_core::storage_io::load_document(&fs, &path, 1).unwrap();
        let shell_core::storage_io::LoadedDocument::Loaded { value, .. } = saved else {
            panic!("missing notices")
        };
        assert_eq!(value.notices[0].read_at, Some(1000));
        let view = project(&value.notices[0]).unwrap();
        assert_eq!(view.target.unwrap().game_id.as_deref(), Some("steam:1"));
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn game_dnd_retains_trophy_notices_without_display_intents() {
        let root = std::env::temp_dir().join(format!(
            "notice-dnd-{}",
            crate::commands::power::token().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let fs = shell_win::fs::WinStorageFs::new(root.clone()).unwrap();
        let mut docs = StartupDocuments::default();
        docs.settings.preferences.dnd = true;
        let mut snapshot = project_documents(
            &docs,
            ProjectionInputs {
                games: Default::default(),
                controllers: vec![],
                downloads: vec![],
                online: false,
            },
        )
        .unwrap();
        snapshot.session.session_id = Some("session".into());
        let coordinator = AppCoordinator::new(
            CoordinatorState {
                snapshot,
                documents: docs,
            },
            Arc::new(|_| {}),
        )
        .unwrap();
        let notices = ["ordinary", "platinum"]
            .into_iter()
            .map(|id| Notice {
                id: NoticeId(id.into()),
                kind: NoticeKind::Trophy,
                occurred_at: 0,
                read_at: None,
                title: id.into(),
                body: None,
                target: Some(NoticeTarget::Trophies(GameId("steam:1".into()))),
            })
            .collect();
        let path = root.join("notifications.json");
        let (_, inserted) = persist_notices(&coordinator, &fs, &path, notices, None).unwrap();
        assert_eq!(inserted.len(), 2);
        assert!(inserted
            .iter()
            .all(|view| !coordinator.read(|state| toast_allowed(state, view.kind))));
        for platinum in [false, true] {
            assert_eq!(
                coordinator.read(|s| super::super::trophies::trophy_display(s, platinum)),
                super::super::trophies::TrophyDisplay::None
            );
        }
        assert_eq!(coordinator.snapshot().unread_notice_count, 2);
        let shell_core::storage_io::LoadedDocument::Loaded { value, .. } =
            shell_core::storage_io::load_document::<notifications::Notifications>(&fs, &path, 1)
                .unwrap()
        else {
            panic!("missing notices")
        };
        assert_eq!(value.notices.len(), 2);
        coordinator
            .commit(
                |state| {
                    state.snapshot.session.session_id = None;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert_eq!(
            coordinator.read(|s| super::super::trophies::trophy_display(s, false)),
            super::super::trophies::TrophyDisplay::Trophy
        );
        assert_eq!(
            coordinator.read(|s| super::super::trophies::trophy_display(s, true)),
            super::super::trophies::TrophyDisplay::Celebration
        );
        coordinator
            .commit(
                |state| {
                    state.documents.settings.preferences.platinum_celebrate = false;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        assert_eq!(
            coordinator.read(|s| super::super::trophies::trophy_display(s, true)),
            super::super::trophies::TrophyDisplay::None
        );
        assert!(coordinator.read(|s| toast_allowed(s, NoticeKind::Trophy)));
        coordinator
            .commit(
                |state| {
                    state.documents.settings.preferences.notify_trophy = false;
                    state.documents.settings.preferences.platinum_celebrate = true;
                    Ok(true)
                },
                |_| Ok(()),
                vec![],
            )
            .unwrap();
        for platinum in [false, true] {
            assert_eq!(
                coordinator.read(|s| super::super::trophies::trophy_display(s, platinum)),
                super::super::trophies::TrophyDisplay::None
            );
        }
        assert!(!coordinator.read(|s| toast_allowed(s, NoticeKind::Trophy)));
        assert_eq!(coordinator.snapshot().unread_notice_count, 2);
        let shell_core::storage_io::LoadedDocument::Loaded { value, .. } =
            shell_core::storage_io::load_document::<notifications::Notifications>(&fs, &path, 1)
                .unwrap()
        else {
            panic!("missing notices")
        };
        assert_eq!(value.notices.len(), 2);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
}
