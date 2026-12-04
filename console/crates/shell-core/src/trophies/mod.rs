use crate::{
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::{SteamApi, SteamCredentials, StorageFs},
    storage_io::{self, Document, LoadedDocument},
    time::{Clock, MonotonicMillis, UtcMillis},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Mutex,
    task::{Poll, Waker},
};

mod merge;
pub mod platform_cache;
pub use platform_cache::*;
pub mod steam_binary;
pub use merge::{apply_global, merge_steam_responses, valid_global_response};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Bronze,
    Silver,
    Gold,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrophyItem {
    pub api_name: String,
    pub name: String,
    pub description: String,
    pub tier: Tier,
    pub hidden: bool,
    pub unlocked: bool,
    pub unlocked_at: Option<UtcMillis>,
    pub global_percent: Option<f64>,
    /// Official URL used only as input to SteamApi::fetch_trophy_icon, never a media URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) icon_url: Option<String>,
}
impl TrophyItem {
    /// Internal-only source for cache lookup and background downloads.
    pub fn icon_url(&self) -> Option<&str> {
        self.icon_url.as_deref()
    }
}
/// Read the locally cached global rarity response without making a request.
pub fn cached_global_percentages(fs: &dyn StorageFs, root: &Path, app: &str) -> Option<Vec<u8>> {
    if !valid_id(app) {
        return None;
    }
    fs.read_limited(
        &root
            .join("cache/global_percentages")
            .join(format!("{app}.json")),
        8 * 1024 * 1024,
    )
    .ok()
    .filter(|bytes| valid_global_response(bytes))
}
/// Resolve artwork only through the platform allowlisted downloader; returned descriptors stay backend-only.
pub async fn resolve_trophy_icon(
    api: &dyn SteamApi,
    item: &TrophyItem,
) -> Result<Option<crate::ports::AssetDescriptor>, CoreError> {
    match &item.icon_url {
        Some(url) => api.fetch_trophy_icon(url).await.map(Some),
        None => Ok(None),
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(from = "TrophyCacheRead")]
pub struct TrophyCache {
    pub schema: u32,
    pub steam_id64: String,
    pub app_id: String,
    pub fetched_at: UtcMillis,
    pub baseline_imported: bool,
    pub items: Vec<TrophyItem>,
    pub platinum_awarded: bool,
    #[serde(serialize_with = "serialize_award_time")]
    pub platinum_awarded_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub known_unlocks: BTreeSet<String>,
}
fn serialize_award_time<S: serde::Serializer>(
    value: &Option<DateTime<Utc>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    value
        .map(|date| date.timestamp_millis())
        .serialize(serializer)
}
// Schema 1 initially persisted only a millisecond award time. Preserve that format on read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrophyCacheRead {
    schema: u32,
    steam_id64: String,
    app_id: String,
    fetched_at: UtcMillis,
    baseline_imported: bool,
    items: Vec<TrophyItem>,
    #[serde(default)]
    platinum_awarded: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_award_time")]
    platinum_awarded_at: Option<DateTime<Utc>>,
    #[serde(default)]
    known_unlocks: BTreeSet<String>,
}
fn deserialize_award_time<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<DateTime<Utc>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum AwardTime {
        Millis(i64),
        Date(DateTime<Utc>),
    }
    match Option::<AwardTime>::deserialize(deserializer)? {
        None => Ok(None),
        Some(AwardTime::Date(date)) => Ok(Some(date)),
        Some(AwardTime::Millis(ms)) => DateTime::from_timestamp_millis(ms)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("invalid platinum award time")),
    }
}
impl From<TrophyCacheRead> for TrophyCache {
    fn from(value: TrophyCacheRead) -> Self {
        Self {
            schema: value.schema,
            steam_id64: value.steam_id64,
            app_id: value.app_id,
            fetched_at: value.fetched_at,
            baseline_imported: value.baseline_imported,
            items: value.items,
            platinum_awarded: value
                .platinum_awarded
                .unwrap_or(value.platinum_awarded_at.is_some()),
            platinum_awarded_at: value.platinum_awarded_at,
            known_unlocks: value.known_unlocks,
        }
    }
}
impl Document for TrophyCache {
    fn schema(&self) -> u32 {
        self.schema
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrophySource {
    Cache,
    Steam,
}
#[derive(Debug, Clone, PartialEq)]
pub struct TrophySet {
    pub cache: TrophyCache,
    pub stale: bool,
    pub source: TrophySource,
    pub diagnostics: Vec<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct TrophyDelta {
    pub game_id: GameId,
    pub new_unlocks: Vec<TrophyItem>,
    pub platinum_newly_awarded: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cabinet {
    pub points: u64,
    pub level: u64,
    pub level_progress: u64,
    pub platinum_count: u64,
}
pub fn get_cabinet<'a>(sets: impl IntoIterator<Item = &'a TrophyCache>) -> Cabinet {
    let mut points = 0u64;
    let mut platinum_count = 0;
    for set in sets {
        for item in &set.items {
            if item.unlocked {
                points += match item.tier {
                    Tier::Bronze => 15,
                    Tier::Silver => 30,
                    Tier::Gold => 90,
                };
            }
        }
        if set.platinum_awarded
            && !set.items.is_empty()
            && set.items.iter().all(|item| item.unlocked)
        {
            points += 300;
            platinum_count += 1;
        }
    }
    Cabinet {
        points,
        level: 1 + points / 600,
        level_progress: points % 600,
        platinum_count,
    }
}
pub fn get_archive(
    catalog: &crate::catalog::Catalog,
    game_id: &GameId,
    set: &TrophyCache,
    now: UtcMillis,
    calendar: &dyn crate::catalog::playtime::LocalCalendar,
) -> Result<(crate::catalog::playtime::PlaytimeArchive, Vec<TrophyItem>), CoreError> {
    if game_id.0 != format!("steam:{}", set.app_id) {
        return Err(invalid("Trophy game mismatch"));
    }
    let mut timeline: Vec<_> = set
        .items
        .iter()
        .filter(|i| i.unlocked && i.unlocked_at.is_some())
        .cloned()
        .collect();
    timeline.sort_by_key(|i| i.unlocked_at);
    Ok((
        crate::catalog::playtime::archive(catalog, game_id, now, calendar)?,
        timeline,
    ))
}
fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidArgument, message, false)
}
fn valid_id(v: &str) -> bool {
    !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())
}
fn cache_path(root: &Path, account: &str, app: &str) -> PathBuf {
    root.join("trophies")
        .join(account)
        .join(format!("{app}.json"))
}
type FlightKey = (PathBuf, String, String);
#[derive(Default)]
struct Flight {
    attempt: Option<MonotonicMillis>,
    running: bool,
    last_error: Option<CoreError>,
    waiters: Vec<Waker>,
}
#[derive(Default)]
pub struct TrophyService {
    flights: Mutex<BTreeMap<FlightKey, Flight>>,
}
struct FlightGuard<'a> {
    service: &'a TrophyService,
    key: FlightKey,
    done: bool,
}
impl FlightGuard<'_> {
    fn finish(&mut self, error: Option<CoreError>) {
        let mut state = self.service.flights.lock().unwrap();
        let flight = state.get_mut(&self.key).expect("active flight");
        flight.running = false;
        flight.last_error = error;
        let waiters = std::mem::take(&mut flight.waiters);
        self.done = true;
        drop(state);
        for w in waiters {
            w.wake();
        }
    }
}
impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.finish(Some(CoreError::new(
                ErrorCode::Network,
                "Trophy refresh cancelled",
                true,
            )));
        }
    }
}
fn load_cache(
    fs: &dyn StorageFs,
    path: &Path,
    account: &str,
    app: &str,
) -> Result<Option<TrophyCache>, CoreError> {
    match storage_io::load_document::<TrophyCache>(fs, path, 1)? {
        LoadedDocument::Missing => Ok(None),
        LoadedDocument::Loaded { value, .. }
            if value.steam_id64 == account && value.app_id == app =>
        {
            Ok(Some(value))
        }
        _ => Err(CoreError::new(
            ErrorCode::Corrupt,
            "Trophy cache identity mismatch",
            false,
        )),
    }
}
impl TrophyService {
    // Keep the explicit ports and request inputs in the existing service contract.
    #[allow(clippy::too_many_arguments)]
    pub async fn get_game(
        &self,
        fs: &dyn StorageFs,
        api: &dyn SteamApi,
        clock: &dyn Clock,
        root: &Path,
        credentials: &SteamCredentials,
        game_id: &GameId,
        refresh: bool,
    ) -> Result<(TrophySet, TrophyDelta), CoreError> {
        self.get_game_with_local(fs, api, clock, root, None, credentials, game_id, refresh)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_game_with_local(
        &self,
        fs: &dyn StorageFs,
        api: &dyn SteamApi,
        clock: &dyn Clock,
        root: &Path,
        steam_root: Option<&Path>,
        credentials: &SteamCredentials,
        game_id: &GameId,
        refresh: bool,
    ) -> Result<(TrophySet, TrophyDelta), CoreError> {
        self.get_game_with_session(
            fs,
            api,
            clock,
            root,
            steam_root,
            credentials,
            game_id,
            refresh,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_game_with_session(
        &self,
        fs: &dyn StorageFs,
        api: &dyn SteamApi,
        clock: &dyn Clock,
        root: &Path,
        steam_root: Option<&Path>,
        credentials: &SteamCredentials,
        game_id: &GameId,
        refresh: bool,
        login_cookie: Option<&str>,
    ) -> Result<(TrophySet, TrophyDelta), CoreError> {
        self.get_game_with_session_expected(
            fs,
            api,
            clock,
            root,
            steam_root,
            credentials,
            game_id,
            refresh,
            login_cookie,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_game_with_session_expected(
        &self,
        fs: &dyn StorageFs,
        api: &dyn SteamApi,
        clock: &dyn Clock,
        root: &Path,
        steam_root: Option<&Path>,
        credentials: &SteamCredentials,
        game_id: &GameId,
        refresh: bool,
        login_cookie: Option<&str>,
        expected_unlocked: Option<u64>,
    ) -> Result<(TrophySet, TrophyDelta), CoreError> {
        let app = game_id
            .0
            .strip_prefix("steam:")
            .filter(|s| valid_id(s))
            .ok_or_else(|| invalid("Invalid Steam game ID"))?;
        if credentials.steam_id64.len() != 17 || !valid_id(&credentials.steam_id64) {
            return Err(invalid("Invalid Steam account ID"));
        }
        let path = cache_path(root, &credentials.steam_id64, app);
        let key = (
            root.to_owned(),
            credentials.steam_id64.clone(),
            app.to_string(),
        );
        let mut cached = load_cache(fs, &path, &key.1, &key.2)?;
        if let (Some(cache), Some(global)) = (&mut cached, cached_global_percentages(fs, root, app))
        {
            apply_global(&mut cache.items, &global);
        }
        let empty_delta = || TrophyDelta {
            game_id: game_id.clone(),
            new_unlocks: vec![],
            platinum_newly_awarded: false,
        };
        let utc = clock.utc_now();
        let mono = clock.monotonic_now();
        let fresh = cached
            .as_ref()
            .is_some_and(|c| utc >= c.fetched_at && utc - c.fetched_at < 15 * 60 * 1000);
        let mut waited = false;
        let (lead, last_error) = std::future::poll_fn(|cx| {
            let mut state = self.flights.lock().unwrap();
            let flight = state.entry(key.clone()).or_default();
            if flight.running {
                waited = true;
                if !flight.waiters.iter().any(|w| w.will_wake(cx.waker())) {
                    flight.waiters.push(cx.waker().clone());
                }
                return Poll::Pending;
            }
            let throttled = flight
                .attempt
                .is_some_and(|last| mono.saturating_sub(last) < 30_000);
            if waited || (!refresh && fresh) || throttled {
                return Poll::Ready((false, flight.last_error.clone()));
            }
            flight.attempt = Some(mono);
            flight.running = true;
            flight.last_error = None;
            Poll::Ready((true, None))
        })
        .await;
        if !lead {
            if waited {
                cached = load_cache(fs, &path, &key.1, &key.2)?;
            }
            let now = clock.utc_now();
            return match cached {
                Some(cache) => {
                    let stale = last_error.is_some()
                        || now < cache.fetched_at
                        || now - cache.fetched_at >= 15 * 60 * 1000;
                    Ok((
                        TrophySet {
                            cache,
                            stale,
                            source: TrophySource::Cache,
                            diagnostics: if last_error.is_some() {
                                vec!["Steam trophy refresh failed".into()]
                            } else {
                                vec![]
                            },
                        },
                        empty_delta(),
                    ))
                }
                None => Err(last_error.unwrap_or_else(|| {
                    CoreError::new(ErrorCode::Network, "Trophy refresh throttled", true)
                })),
            };
        }
        let mut guard = FlightGuard {
            service: self,
            key: key.clone(),
            done: false,
        };
        let result = async {
            let web = if credentials.api_key.is_empty() {
                Err(CoreError::new(
                    ErrorCode::NotFound,
                    "Steam API key not configured",
                    false,
                ))
            } else {
                match api.player_achievements(credentials, app).await {
                    Ok(player) => match api.schema(credentials, app).await {
                        Ok(schema) => Ok((player, schema)),
                        Err(error) => Err(error),
                    },
                    Err(error) => Err(error),
                }
            };
            let global = if web.is_ok() {
                api.global_percentages(app).await.ok()
            } else {
                cached_global_percentages(fs, root, app)
            };
            let missing_global = global.is_none();
            let web_items = web.and_then(|(player, schema)| {
                merge_steam_responses(&player, &schema, global.as_deref())
            });
            let local_or_web = web_items.or_else(|error| match steam_root {
                Some(root) if login_cookie.is_some() => steam_binary::read_local_with_user(
                    fs,
                    root,
                    &credentials.steam_id64,
                    app,
                    global.as_deref(),
                ),
                Some(root) => steam_binary::read_local(
                    fs,
                    root,
                    &credentials.steam_id64,
                    app,
                    global.as_deref(),
                ),
                None => Err(error),
            });
            let wants_unlocks = expected_unlocked.is_some_and(|n| n > 0);
            let local_or_web = match local_or_web {
                Ok(items)
                    if wants_unlocks
                        && login_cookie.is_some()
                        && items.iter().all(|i| !i.unlocked) =>
                {
                    Err(CoreError::new(
                        ErrorCode::NotFound,
                        "Local Steam binary cache has no unlocks despite cloud unlocks",
                        false,
                    ))
                }
                other => other,
            };
            let items = match local_or_web {
                Ok(items) => items,
                Err(error) if error.code != ErrorCode::NotFound && steam_root.is_some() => {
                    return Err(error)
                }
                Err(error) => match login_cookie {
                    Some(cookie) => {
                        let bytes = api
                            .fetch_steam_achievements_xml(&credentials.steam_id64, app, cookie)
                            .await?;
                        let mut items = crate::accounts::parse_steam_achievements_xml(&bytes)?;
                        if let Some(global) = global.as_deref() {
                            apply_global(&mut items, global);
                        }
                        items
                    }
                    None => return Err(error),
                },
            };
            if wants_unlocks && items.iter().all(|i| !i.unlocked) {
                return Err(CoreError::new(
                    ErrorCode::AccessDenied,
                    "Steam community achievements returned unauthenticated zero-unlock list",
                    false,
                ));
            }
            Ok::<_, CoreError>((items, missing_global))
        }
        .await;
        let (items, missing_global) = match result {
            Ok(v) => v,
            Err(e) => {
                guard.finish(Some(e.clone()));
                return match cached {
                    Some(cache) => Ok((
                        TrophySet {
                            cache,
                            stale: true,
                            source: TrophySource::Cache,
                            diagnostics: vec!["Steam trophy refresh failed".into()],
                        },
                        empty_delta(),
                    )),
                    None => Err(e),
                };
            }
        };
        let baseline = cached.as_ref().is_some_and(|c| c.baseline_imported);
        let mut previously: BTreeSet<_> = cached
            .as_ref()
            .map(|c| c.known_unlocks.clone())
            .unwrap_or_default();
        if let Some(c) = &cached {
            previously.extend(
                c.items
                    .iter()
                    .filter(|x| x.unlocked)
                    .map(|x| x.api_name.to_lowercase()),
            );
        }
        let new_unlocks = if baseline {
            items
                .iter()
                .filter(|x| x.unlocked && !previously.contains(&x.api_name.to_lowercase()))
                .cloned()
                .collect()
        } else {
            vec![]
        };
        let mut known_unlocks = previously;
        known_unlocks.extend(
            items
                .iter()
                .filter(|x| x.unlocked)
                .map(|x| x.api_name.to_lowercase()),
        );
        let utc = clock.utc_now();
        let platinum = !items.is_empty() && items.iter().all(|x| x.unlocked);
        let old_award = cached.as_ref().is_some_and(|c| c.platinum_awarded);
        let old_award_time = cached.as_ref().and_then(|c| c.platinum_awarded_at);
        let platinum_newly_awarded = baseline && platinum && !old_award;
        let award_time = if platinum && !old_award {
            if items.iter().all(|item| item.unlocked_at.is_some()) {
                items
                    .iter()
                    .filter_map(|item| item.unlocked_at)
                    .max()
                    .map(|ms| {
                        DateTime::from_timestamp_millis(ms)
                            .ok_or_else(|| invalid("Invalid award time"))
                    })
                    .transpose()?
            } else {
                None
            }
        } else {
            old_award_time
        };
        let cache = TrophyCache {
            schema: 1,
            steam_id64: key.1.clone(),
            app_id: key.2.clone(),
            fetched_at: utc,
            baseline_imported: true,
            items,
            platinum_awarded: old_award || platinum,
            platinum_awarded_at: award_time,
            known_unlocks,
        };
        if let Err(e) = storage_io::save_document(fs, &path, &cache) {
            guard.finish(Some(e.clone()));
            return Err(e);
        }
        guard.finish(None);
        Ok((
            TrophySet {
                cache,
                stale: false,
                source: TrophySource::Steam,
                diagnostics: if missing_global {
                    vec!["Global achievement percentages unavailable".into()]
                } else {
                    vec![]
                },
            },
            TrophyDelta {
                game_id: game_id.clone(),
                new_unlocks,
                platinum_newly_awarded,
            },
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_boundaries_dedupe_and_cabinet() {
        let player=br#"{"playerstats":{"success":true,"achievements":[{"apiname":"a","achieved":1,"unlocktime":10},{"apiname":"B","achieved":1},{"apiname":"extra","achieved":1}]}}"#;
        let schema=br#"{"game":{"availableGameStats":{"achievements":[{"name":"A","displayName":"Chinese","hidden":1,"icon":"x"},{"name":"a"},{"name":"b"},{"name":"c"}]}}}"#;
        let global=br#"{"achievementpercentages":{"achievements":[{"name":"A","percent":5},{"name":"B","percent":20},{"name":"c","percent":21}]}}"#;
        let items = merge_steam_responses(player, schema, Some(global)).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].tier, Tier::Gold);
        assert_eq!(items[1].tier, Tier::Silver);
        assert_eq!(items[2].tier, Tier::Bronze);
        assert_eq!(items[3].global_percent, None);
        assert!(items[0].hidden);
        assert_eq!(items[0].unlocked_at, Some(10_000));
        assert_eq!(items[0].name, "Chinese");
        let cache = TrophyCache {
            schema: 1,
            steam_id64: "12345678901234567".into(),
            app_id: "1".into(),
            fetched_at: 0,
            baseline_imported: true,
            items,
            platinum_awarded: false,
            platinum_awarded_at: None,
            known_unlocks: BTreeSet::new(),
        };
        let cabinet = get_cabinet([&cache]);
        assert_eq!(cabinet.points, 135);
        assert_eq!(cabinet.level, 1);
        assert_eq!(cabinet.level_progress, 135);
    }
    #[test]
    fn empty_sets_never_score_platinum_and_level_boundary() {
        let empty = merge_steam_responses(
            br#"{"playerstats":{"success":true,"achievements":[]}}"#,
            br#"{"game":{"gameName":"empty"}}"#,
            None,
        )
        .unwrap();
        assert!(empty.is_empty());
        let base = TrophyCache {
            schema: 1,
            steam_id64: "11111111111111111".into(),
            app_id: "1".into(),
            fetched_at: 0,
            baseline_imported: true,
            items: empty,
            platinum_awarded: false,
            platinum_awarded_at: None,
            known_unlocks: BTreeSet::new(),
        };
        assert_eq!(get_cabinet([&base]).points, 0);
        let mut completed = base.clone();
        completed.platinum_awarded = true;
        assert_eq!(get_cabinet([&completed]).points, 0);
        completed.items = merge_steam_responses(
            br#"{"playerstats":{"success":true,"achievements":[{"apiname":"a","achieved":1}]}}"#,
            br#"{"game":{"availableGameStats":{"achievements":[{"name":"a"}]}}}"#,
            None,
        )
        .unwrap();
        let cabinet = get_cabinet([&completed, &completed]);
        assert_eq!(
            (cabinet.points, cabinet.level, cabinet.level_progress),
            (630, 2, 30)
        );
    }
}
/// IPC-safe projection. The host substitutes an opaque media ID obtained from the descriptor;
/// source URLs and filesystem paths never appear here.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrophyView {
    pub api_name: String,
    pub name: String,
    pub description: String,
    pub tier: Tier,
    pub hidden: bool,
    pub unlocked: bool,
    pub unlocked_at: Option<UtcMillis>,
    pub global_percent: Option<f64>,
    pub icon_media_id: Option<String>,
}
pub fn trophy_view(
    item: &TrophyItem,
    icon_media_id: Option<String>,
) -> Result<TrophyView, CoreError> {
    if icon_media_id.as_ref().is_some_and(|s| {
        s.is_empty()
            || s.len() > 128
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    }) {
        return Err(invalid("Invalid media ID"));
    }
    Ok(TrophyView {
        api_name: item.api_name.clone(),
        name: item.name.clone(),
        description: item.description.clone(),
        tier: item.tier,
        hidden: item.hidden,
        unlocked: item.unlocked,
        unlocked_at: item.unlocked_at,
        global_percent: item.global_percent,
        icon_media_id,
    })
}
