//! Offline discovery through the host storage and installed-app ports.
mod epic;
mod local;
mod steam;
mod steam_user;
pub mod vdf;
mod xbox;

pub use epic::scan_epic;
pub use local::{browse_dir, scan_local, validate_candidate, LocalCandidate, LocalScan};
pub use steam::{parse_steam_manifest, scan_steam, SteamManifest};
pub use steam_user::{
    account_id32, parse_localconfig, parse_loginusers, read_local_accounts, SteamLocalAccount,
    SteamPlaytime,
};
pub use xbox::scan_xbox;

use crate::{
    catalog::{GameFact, LaunchMetadata},
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::{Platform, StorageFs},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const FILE_LIMIT: usize = 8 * 1024 * 1024;
const PAGE_SIZE: usize = 256;
const ENTRY_LIMIT: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Completeness {
    Complete,
    Partial,
    Failed,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanBatch {
    pub platform: Platform,
    pub completeness: Completeness,
    pub games: Vec<GameFact>,
    pub downloads: Vec<DownloadItem>,
    pub diagnostics: Vec<String>,
}
impl ScanBatch {
    fn new(platform: Platform) -> Self {
        Self {
            platform,
            completeness: Completeness::Complete,
            games: Vec::new(),
            downloads: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
    fn problem(&mut self, message: impl Into<String>) {
        self.completeness = Completeness::Partial;
        self.diagnostics.push(message.into());
    }
    pub fn is_complete(&self) -> bool {
        self.completeness == Completeness::Complete
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadKind {
    Install,
    Update,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub game_id: GameId,
    pub kind: DownloadKind,
    pub state: String,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<u64>,
}
impl DownloadItem {
    pub fn percent(&self) -> Option<f64> {
        let total = self.total_bytes.filter(|v| *v > 0)?;
        Some((self.downloaded_bytes? as f64 / total as f64 * 100.0).min(100.0))
    }
    /// Only compare observations explicitly identified by the caller as one continuous task.
    pub fn with_previous(
        mut self,
        previous: &DownloadItem,
        elapsed_seconds: f64,
        same_task: bool,
    ) -> Self {
        self.bytes_per_second = None;
        self.eta_seconds = None;
        if same_task
            && self.game_id == previous.game_id
            && self.kind == previous.kind
            && elapsed_seconds.is_finite()
            && elapsed_seconds > 0.0
        {
            if let (Some(now), Some(before)) = (self.downloaded_bytes, previous.downloaded_bytes) {
                if let Some(delta) = now.checked_sub(before) {
                    let speed = delta as f64 / elapsed_seconds;
                    if speed.is_finite() {
                        self.bytes_per_second = Some(speed);
                        if speed > 0.0 {
                            self.eta_seconds = self
                                .total_bytes
                                .and_then(|total| total.checked_sub(now))
                                .map(|left| (left as f64 / speed).ceil() as u64);
                        }
                    }
                }
            }
        }
        self
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedGame {
    pub app_id: String,
    pub name: String,
}
/// Owned entries supplement local facts, never overwrite an installed fact or its user overrides.
pub fn merge_owned(batch: &mut ScanBatch, owned: &[OwnedGame]) -> Result<(), CoreError> {
    if batch.platform != Platform::Steam {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Owned games require a Steam batch",
            false,
        ));
    }
    let mut seen: std::collections::BTreeSet<_> =
        batch.games.iter().map(|g| g.id.clone()).collect();
    for item in owned {
        if !steam::valid_app_id(&item.app_id)
            || steam::excluded(&item.app_id, &item.name)
            || item.name.trim().is_empty()
        {
            continue;
        }
        let id = GameId(format!("steam:{}", item.app_id));
        if seen.insert(id.clone()) {
            batch.games.push(GameFact {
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
                id,
                platform: Platform::Steam,
                source_id: item.app_id.clone(),
                title: item.name.trim().into(),
                tags: vec![],
                installed: false,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam {
                    app_id: item.app_id.clone(),
                },
                assets: BTreeMap::new(),
            });
        }
    }
    Ok(())
}
fn read_text(fs: &dyn StorageFs, path: &Path) -> Result<String, CoreError> {
    let bytes = fs.read_limited(path, FILE_LIMIT)?;
    String::from_utf8(bytes)
        .map(|s| s.trim_start_matches('\u{feff}').to_owned())
        .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Invalid UTF-8", false))
}
fn entries(
    fs: &dyn StorageFs,
    path: &Path,
) -> Result<Vec<crate::ports::DirectoryEntry>, CoreError> {
    let mut result = Vec::new();
    let mut cursor = None;
    let mut cursors = std::collections::BTreeSet::new();
    loop {
        let page = fs.list_dir(path, cursor.as_deref(), PAGE_SIZE)?;
        result.extend(page.entries);
        if result.len() > ENTRY_LIMIT {
            return Err(CoreError::new(
                ErrorCode::Io,
                "Directory entry budget exceeded",
                false,
            ));
        }
        match page.next_cursor {
            Some(next) if cursors.insert(next.clone()) => cursor = Some(next),
            Some(_) => {
                return Err(CoreError::new(
                    ErrorCode::Io,
                    "Directory cursor repeated",
                    false,
                ))
            }
            None => break,
        }
    }
    Ok(result)
}
fn within(fs: &dyn StorageFs, root: &Path, path: &Path) -> Option<PathBuf> {
    let root = fs.canonicalize(root).ok()?;
    let candidate = fs.canonicalize(path).ok()?;
    if candidate.starts_with(&root) {
        Some(candidate)
    } else {
        None
    }
}
fn safe_relative(s: &str) -> Option<PathBuf> {
    if s.is_empty() || s.starts_with(['/', '\\']) || s.contains(':') {
        return None;
    }
    let mut p = PathBuf::new();
    for part in s.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        p.push(part);
    }
    if p.as_os_str().is_empty() {
        None
    } else {
        Some(p)
    }
}
fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
