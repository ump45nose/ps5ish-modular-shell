use crate::{
    error::{CoreError, ErrorCode},
    ids::{GameId, NoticeId},
    settings::Preferences,
    storage_io::Document,
    time::UtcMillis,
};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    Trophy,
    Download,
    Battery,
    System,
    Info,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum NoticeTarget {
    Game(GameId),
    Trophies(GameId),
    Downloads,
    Settings,
    Captures,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub id: NoticeId,
    pub kind: NoticeKind,
    pub occurred_at: UtcMillis,
    pub read_at: Option<UtcMillis>,
    pub title: String,
    pub body: Option<String>,
    pub target: Option<NoticeTarget>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notifications {
    pub schema: u32,
    pub notices: Vec<Notice>,
}
impl Default for Notifications {
    fn default() -> Self {
        Self {
            schema: 1,
            notices: vec![],
        }
    }
}
impl Document for Notifications {
    fn schema(&self) -> u32 {
        self.schema
    }
}
/// Business event IDs are unique. Re-delivery does not reset read state.
pub fn push(store: &mut Notifications, notice: Notice) -> Result<bool, CoreError> {
    if notice.id.0.is_empty() || notice.title.trim().is_empty() {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Invalid notice",
            false,
        ));
    }
    if store.notices.iter().any(|n| n.id == notice.id) {
        return Ok(false);
    }
    store.notices.push(notice);
    store
        .notices
        .sort_by_key(|n| std::cmp::Reverse(n.occurred_at));
    store.notices.truncate(500);
    Ok(true)
}
pub fn list(store: &Notifications) -> &[Notice] {
    &store.notices
}
pub fn mark_read(
    store: &mut Notifications,
    id: Option<&NoticeId>,
    now: UtcMillis,
) -> Result<(), CoreError> {
    if let Some(id) = id {
        let n = store
            .notices
            .iter_mut()
            .find(|n| &n.id == id)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "Notice not found", false))?;
        if n.read_at.is_none() {
            n.read_at = Some(now)
        }
    } else {
        for n in &mut store.notices {
            if n.read_at.is_none() {
                n.read_at = Some(now)
            }
        }
    }
    Ok(())
}
pub fn clear_read(store: &mut Notifications) {
    store.notices.retain(|n| n.read_at.is_none());
}
pub fn toast_policy(preferences: &Preferences, kind: NoticeKind, game_active: bool) -> bool {
    if preferences.dnd && game_active {
        return false;
    }
    match kind {
        NoticeKind::Trophy => preferences.notify_trophy,
        NoticeKind::Download => preferences.notify_download,
        NoticeKind::Battery => preferences.notify_battery,
        NoticeKind::System => preferences.notify_update,
        NoticeKind::Info => true,
    }
}
