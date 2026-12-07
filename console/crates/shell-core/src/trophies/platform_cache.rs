//! Platform-neutral trophy persistence. StorageFs owns atomic replacement and root confinement.
use super::{Cabinet, Tier, TrophyItem};
use crate::{
    accounts::{platform_json::safe_id, AccountProvider},
    ports::StorageFs,
    storage_io::{self, Document, LoadedDocument},
    time::UtcMillis,
    CoreError, ErrorCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformTrophyCache {
    pub schema: u32,
    pub provider: AccountProvider,
    pub account_id: String,
    pub game_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub fetched_at: UtcMillis,
    pub platinum_awarded: bool,
    pub platinum_awarded_at: Option<DateTime<Utc>>,
    pub items: Vec<TrophyItem>,
}
impl Document for PlatformTrophyCache {
    fn schema(&self) -> u32 {
        self.schema
    }
}
pub fn provider_key(provider: AccountProvider) -> &'static str {
    match provider {
        AccountProvider::Steam => "steam",
        AccountProvider::Psn => "psn",
        AccountProvider::Xbox => "xbox",
        AccountProvider::Epic => "epic",
    }
}
fn invalid() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidArgument,
        "Invalid platform trophy cache identity",
        false,
    )
}
pub fn platform_cache_path(
    root: &Path,
    provider: AccountProvider,
    account: &str,
    game_id: &str,
) -> Result<PathBuf, CoreError> {
    let (prefix, title) = game_id.split_once(':').ok_or_else(invalid)?;
    if prefix != provider_key(provider) || !safe_id(account) || !safe_id(title) {
        return Err(invalid());
    }
    Ok(root
        .join("trophies")
        .join(prefix)
        .join(account)
        .join(format!("{title}.json")))
}
fn validate(cache: &PlatformTrophyCache) -> Result<(), CoreError> {
    let mut ids = BTreeSet::new();
    if cache.schema != 1
        || cache.title.trim().is_empty()
        || cache.title.len() > 16_384
        || cache.items.len() > 100_000
        || cache.items.iter().any(|i| {
            i.api_name.is_empty()
                || i.api_name.len() > 16_384
                || !ids.insert(i.api_name.to_ascii_lowercase())
                || i.global_percent
                    .is_some_and(|p| !p.is_finite() || !(0.0..=100.0).contains(&p))
                || (!i.unlocked && i.unlocked_at.is_some())
        })
        || (!cache.platinum_awarded && cache.platinum_awarded_at.is_some())
    {
        return Err(invalid());
    }
    Ok(())
}
pub fn save_platform_cache(
    fs: &dyn StorageFs,
    root: &Path,
    cache: &PlatformTrophyCache,
) -> Result<(), CoreError> {
    let path = platform_cache_path(root, cache.provider, &cache.account_id, &cache.game_id)?;
    validate(cache)?;
    storage_io::save_document(fs, &path, cache)
}
pub fn load_platform_cache(
    fs: &dyn StorageFs,
    root: &Path,
    provider: AccountProvider,
    account: &str,
    game_id: &str,
) -> Result<Option<PlatformTrophyCache>, CoreError> {
    let path = platform_cache_path(root, provider, account, game_id)?;
    match storage_io::load_document::<PlatformTrophyCache>(fs, &path, 1)? {
        LoadedDocument::Missing => Ok(None),
        LoadedDocument::Loaded { value, .. } => {
            if value.provider != provider
                || value.account_id != account
                || value.game_id != game_id
                || validate(&value).is_err()
            {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "Platform trophy cache identity or content mismatch",
                    false,
                ));
            }
            Ok(Some(value))
        }
    }
}
/// Enumerate one current account only. A corrupt cache is reported instead of silently omitted.
pub fn list_platform_caches(
    fs: &dyn StorageFs,
    root: &Path,
    provider: AccountProvider,
    account: &str,
) -> Result<Vec<PlatformTrophyCache>, CoreError> {
    let dir = platform_cache_path(
        root,
        provider,
        account,
        &format!("{}:enumerate", provider_key(provider)),
    )?
    .parent()
    .ok_or_else(invalid)?
    .to_owned();
    let mut cursor = None;
    let mut cursors = BTreeSet::new();
    let mut titles = BTreeSet::new();
    loop {
        let page = match fs.list_dir(&dir, cursor.as_deref(), 256) {
            Ok(p) => p,
            Err(e) if e.code == ErrorCode::NotFound => break,
            Err(e) => return Err(e),
        };
        for entry in page.entries {
            if !entry.is_dir && entry.path.parent() == Some(page.path.as_path()) {
                let Some(stem) = entry
                    .path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|s| {
                        s.strip_suffix(".json")
                            .or_else(|| s.strip_suffix(".json.bak"))
                    })
                else {
                    continue;
                };
                if !safe_id(stem) {
                    return Err(invalid());
                }
                titles.insert(stem.to_owned());
                if titles.len() > 100_000 {
                    return Err(invalid());
                }
            }
        }
        cursor = page.next_cursor;
        match &cursor {
            None => break,
            Some(c) if c.len() <= 4096 && cursors.insert(c.clone()) && cursors.len() <= 1000 => (),
            _ => return Err(invalid()),
        }
    }
    titles
        .into_iter()
        .map(|title| {
            load_platform_cache(
                fs,
                root,
                provider,
                account,
                &format!("{}:{title}", provider_key(provider)),
            )
            .and_then(|v| {
                v.ok_or_else(|| {
                    CoreError::new(
                        ErrorCode::NotFound,
                        "Platform trophy cache disappeared",
                        true,
                    )
                })
            })
        })
        .collect()
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrophyCounts {
    pub platinum: u64,
    pub gold: u64,
    pub silver: u64,
    pub bronze: u64,
}
pub fn platform_trophy_counts(cache: &PlatformTrophyCache) -> TrophyCounts {
    let mut counts = TrophyCounts {
        platinum: u64::from(cache.platinum_awarded),
        ..Default::default()
    };
    for item in cache.items.iter().filter(|i| i.unlocked) {
        match item.tier {
            Tier::Gold => counts.gold += 1,
            Tier::Silver => counts.silver += 1,
            Tier::Bronze => counts.bronze += 1,
        }
    }
    counts
}
/// PSN's native platinum is independent of DLC completion; other platforms use adapter-awarded completion.
pub fn get_platform_cabinet<'a>(
    sets: impl IntoIterator<Item = &'a PlatformTrophyCache>,
) -> Cabinet {
    let mut total = TrophyCounts::default();
    for set in sets {
        let c = platform_trophy_counts(set);
        total.platinum += c.platinum;
        total.gold += c.gold;
        total.silver += c.silver;
        total.bronze += c.bronze;
    }
    let points = total.platinum * 300 + total.gold * 90 + total.silver * 30 + total.bronze * 15;
    Cabinet {
        points,
        level: 1 + points / 600,
        level_progress: points % 600,
        platinum_count: total.platinum,
    }
}
