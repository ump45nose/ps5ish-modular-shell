//! Account projections and bounded Steam community response parsing.
pub mod epic;
pub(crate) mod platform_json {
    //! Shared bounds and field validation for account service responses.
    use crate::{
        trophies::{Tier, TrophyItem},
        CoreError, ErrorCode,
    };
    use serde_json::Value;
    use std::collections::BTreeSet;

    pub(super) fn corrupt() -> CoreError {
        CoreError::new(
            ErrorCode::Corrupt,
            "Invalid platform account response",
            false,
        )
    }
    pub(super) fn text(bytes: &[u8]) -> Result<&str, CoreError> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(corrupt());
        }
        std::str::from_utf8(bytes).map_err(|_| corrupt())
    }
    pub(super) fn is_truthy_error(v: &Value) -> bool {
        match v {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_i64() != Some(0) && n.as_u64() != Some(0),
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
        }
    }
    pub(super) fn json(bytes: &[u8]) -> Result<Value, CoreError> {
        let value: Value = serde_json::from_str(text(bytes)?).map_err(|_| corrupt())?;
        if ["error", "errorCode", "XErr"]
            .iter()
            .any(|key| value.get(key).is_some_and(is_truthy_error))
        {
            return Err(CoreError::new(
                ErrorCode::AccessDenied,
                "Platform account request rejected",
                false,
            ));
        }
        Ok(value)
    }
    fn has_disallowed_control(s: &str) -> bool {
        s.chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    }
    pub(super) fn string(value: &Value, key: &str) -> Result<String, CoreError> {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| {
                !s.trim().is_empty() && s.len() <= 16_384 && !s.chars().any(char::is_control)
            })
            .map(str::to_owned)
            .ok_or_else(corrupt)
    }
    pub(super) fn text_field(value: &Value, key: &str) -> Result<String, CoreError> {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty() && s.len() <= 16_384 && !has_disallowed_control(s))
            .map(str::to_owned)
            .ok_or_else(corrupt)
    }
    pub(super) fn optional(value: &Value, key: &str) -> Result<Option<String>, CoreError> {
        if value
            .get(key)
            .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
        {
            Ok(None)
        } else {
            string(value, key).map(Some)
        }
    }
    pub(super) fn optional_text(value: &Value, key: &str) -> Result<Option<String>, CoreError> {
        if value
            .get(key)
            .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
        {
            Ok(None)
        } else {
            text_field(value, key).map(Some)
        }
    }
    pub(super) fn api_id(value: &Value, key: &str) -> Result<String, CoreError> {
        match value.get(key) {
            Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()).ok_or_else(corrupt),
            _ => string(value, key),
        }
    }
    pub(super) fn id(value: &Value, key: &str) -> Result<String, CoreError> {
        let id = match value.get(key) {
            Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()).ok_or_else(corrupt)?,
            _ => string(value, key)?,
        };
        if !safe_id(&id) {
            return Err(corrupt());
        }
        Ok(id)
    }
    pub(crate) fn safe_id(value: &str) -> bool {
        let upper = value.to_ascii_uppercase();
        !value.is_empty()
            && value.len() <= 160
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            && !["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
            && !(upper.len() == 4
                && (upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.as_bytes()[3].is_ascii_digit())
    }
    pub(super) fn array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, CoreError> {
        value
            .get(key)
            .and_then(Value::as_array)
            .filter(|a| a.len() <= 100_000)
            .ok_or_else(corrupt)
    }
    pub(super) fn number(value: &Value) -> Option<f64> {
        value
            .as_f64()
            .or_else(|| value.as_str()?.parse().ok())
            .filter(|n: &f64| n.is_finite())
    }
    pub(super) fn rarity(value: Option<&Value>) -> Result<Option<f64>, CoreError> {
        value
            .filter(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
            .map(|v| {
                number(v)
                    .filter(|n| (0.0..=100.0).contains(n))
                    .ok_or_else(corrupt)
            })
            .transpose()
    }
    pub(super) fn tier(percent: Option<f64>, score: u64, gold: u64, silver: u64) -> Tier {
        match percent {
            Some(p) if p < 5.0 => Tier::Gold,
            Some(p) if p <= 20.0 => Tier::Silver,
            Some(_) => Tier::Bronze,
            None if score >= gold => Tier::Gold,
            None if score >= silver => Tier::Silver,
            None => Tier::Bronze,
        }
    }
    pub(super) fn timestamp(value: Option<&Value>) -> Result<Option<i64>, CoreError> {
        let Some(v) =
            value.filter(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
        else {
            return Ok(None);
        };
        let millis = if let Some(s) = v.as_str() {
            chrono::DateTime::parse_from_rfc3339(s.trim())
                .map_err(|_| corrupt())?
                .timestamp_millis()
        } else {
            let n = v.as_i64().ok_or_else(corrupt)?;
            if n <= 0 {
                return Ok(None);
            }
            if n < 1_000_000_000_000 {
                n.checked_mul(1000).ok_or_else(corrupt)?
            } else {
                n
            }
        };
        if millis <= 0 {
            return Ok(None);
        }
        chrono::DateTime::from_timestamp_millis(millis).ok_or_else(corrupt)?;
        Ok(Some(millis))
    }
    pub(super) fn unique(items: Vec<TrophyItem>) -> Result<Vec<TrophyItem>, CoreError> {
        let mut ids = BTreeSet::new();
        if items
            .iter()
            .any(|i| !ids.insert(i.api_name.to_ascii_lowercase()))
        {
            return Err(corrupt());
        }
        Ok(items)
    }
    pub(super) fn parameters(
        bytes: &[u8],
    ) -> Result<std::collections::BTreeMap<String, String>, CoreError> {
        let input = text(bytes)?.trim();
        let encoded = if input.contains("://") {
            let u = url::Url::parse(input).map_err(|_| corrupt())?;
            u.fragment().or(u.query()).ok_or_else(corrupt)?.to_owned()
        } else {
            input.trim_start_matches(['#', '?']).to_owned()
        };
        let bytes = encoded.as_bytes();
        if bytes.iter().enumerate().any(|(i, b)| {
            *b == b'%'
                && !bytes
                    .get(i + 1..i + 3)
                    .is_some_and(|v| v.iter().all(u8::is_ascii_hexdigit))
        }) {
            return Err(corrupt());
        }
        let mut out = std::collections::BTreeMap::new();
        for (k, v) in url::form_urlencoded::parse(encoded.as_bytes()) {
            if v.is_empty()
                || v.len() > 16_384
                || v.chars().any(char::is_control)
                || v.contains('\u{fffd}')
                || out.insert(k.into_owned(), v.into_owned()).is_some()
            {
                return Err(corrupt());
            }
        }
        if out.contains_key("error") {
            return Err(CoreError::new(
                ErrorCode::AccessDenied,
                "Platform sign-in rejected",
                false,
            ));
        }
        Ok(out)
    }
}
pub mod psn;
pub mod xbox;
use crate::{
    error::{CoreError, ErrorCode},
    ports::StorageFs,
    storage_io::{self, Document, LoadedDocument},
    trophies::{Tier, TrophyItem},
};
pub use epic::*;
pub use psn::*;
use quick_xml::{events::Event, Reader};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
pub use xbox::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountProvider {
    Steam,
    Psn,
    Xbox,
    Epic,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Connected,
    LocalOnly,
    Disconnected,
    ComingSoon,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub provider: AccountProvider,
    pub status: AccountStatus,
    pub account_id: Option<String>,
    pub display_name: Option<String>,
    pub avatar: Option<String>,
    #[serde(default)]
    pub has_custom_avatar: bool,
    pub last_synced_at: Option<String>,
    pub synced_games_count: u64,
    pub detail: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountState {
    pub account_id: Option<String>,
    pub display_name: Option<String>,
    pub avatar_file: Option<PathBuf>,
    pub last_synced_at: Option<String>,
    pub synced_games_count: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StateFile {
    schema: u32,
    accounts: BTreeMap<AccountProvider, AccountState>,
}
impl Document for StateFile {
    fn schema(&self) -> u32 {
        self.schema
    }
}
pub struct AccountStore<'a> {
    fs: &'a dyn StorageFs,
    path: PathBuf,
}
impl<'a> AccountStore<'a> {
    pub fn new(fs: &'a dyn StorageFs, root: &Path) -> Self {
        Self {
            fs,
            path: root.join("accounts/state.json"),
        }
    }
    fn load(&self) -> Result<StateFile, CoreError> {
        Ok(match storage_io::load_document(self.fs, &self.path, 1)? {
            LoadedDocument::Missing => StateFile {
                schema: 1,
                accounts: BTreeMap::new(),
            },
            LoadedDocument::Loaded { value, .. } => value,
        })
    }
    pub fn get(&self, provider: AccountProvider) -> Result<Option<AccountState>, CoreError> {
        Ok(self.load()?.accounts.remove(&provider))
    }
    pub fn set(&self, provider: AccountProvider, value: AccountState) -> Result<(), CoreError> {
        let mut state = self.load()?;
        state.accounts.insert(provider, value);
        storage_io::save_document(self.fs, &self.path, &state)
    }
    pub fn remove(&self, provider: AccountProvider) -> Result<(), CoreError> {
        let mut state = self.load()?;
        if state.accounts.remove(&provider).is_some() {
            storage_io::save_document(self.fs, &self.path, &state)?;
        }
        Ok(())
    }
}

pub fn parse_steam_login_secure(value: &str) -> Option<(String, String)> {
    if value.len() > 16384 || !value.is_ascii() {
        return None;
    }
    let delimiter = if value.as_bytes().get(17..19) == Some(b"||") {
        2
    } else if value
        .get(17..23)
        .is_some_and(|v| v.eq_ignore_ascii_case("%7c%7c"))
    {
        6
    } else {
        return None;
    };
    let id = value.get(..17)?;
    let token = value.get(17 + delimiter..)?;
    if !id.bytes().all(|b| b.is_ascii_digit())
        || token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return None;
    }
    Some((id.into(), token.into()))
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamProfileSummary {
    pub display_name: String,
    pub avatar_url: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamWebOwnedGame {
    pub app_id: String,
    pub name: String,
    pub playtime_seconds: Option<u64>,
    #[serde(default)]
    pub trophy_unlocked: Option<u64>,
    #[serde(default)]
    pub trophy_total: Option<u64>,
}
#[derive(Default)]
struct Node {
    name: String,
    text: String,
    closed: Option<String>,
    children: Vec<Node>,
}
impl Node {
    fn one(&self, name: &str) -> Option<&Node> {
        let mut found = self.children.iter().filter(|n| n.name == name);
        let first = found.next()?;
        if found.next().is_some() {
            None
        } else {
            Some(first)
        }
    }
    fn text(&self, name: &str) -> Option<&str> {
        Some(self.one(name)?.text.trim())
    }
}
fn corrupt() -> CoreError {
    CoreError::new(
        ErrorCode::Corrupt,
        "Invalid Steam community response",
        false,
    )
}
fn xml(bytes: &[u8]) -> Result<Node, CoreError> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(corrupt());
    }
    let input = std::str::from_utf8(bytes).map_err(|_| corrupt())?;
    let mut reader = Reader::from_str(input);
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut count = 0usize;
    loop {
        match reader.read_event().map_err(|_| corrupt())? {
            Event::Start(e) => {
                count += 1;
                if count > 200_000 || stack.len() >= 64 || (stack.is_empty() && root.is_some()) {
                    return Err(corrupt());
                }
                let name = e.name().as_ref().to_string();
                let mut closed = None;
                for a in e.attributes().with_checks(true) {
                    let a = a.map_err(|_| corrupt())?;
                    if a.key.as_ref() == "closed" {
                        closed = Some(
                            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .map_err(|_| corrupt())?
                                .into_owned(),
                        );
                    }
                }
                stack.push(Node {
                    name,
                    closed,
                    ..Node::default()
                });
            }
            Event::Text(e) => {
                let v = e.as_ref();
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(v);
                } else if !v.trim().is_empty() {
                    return Err(corrupt());
                }
            }
            Event::CData(e) => {
                stack
                    .last_mut()
                    .ok_or_else(corrupt)?
                    .text
                    .push_str(e.as_ref());
            }
            Event::GeneralRef(e) => {
                let entity = format!("&{};", e.as_ref());
                let value = quick_xml::escape::unescape(&entity).map_err(|_| corrupt())?;
                stack.last_mut().ok_or_else(corrupt)?.text.push_str(&value);
            }
            Event::End(_) => {
                let node = stack.pop().ok_or_else(corrupt)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Event::DocType(_) => return Err(corrupt()),
            Event::Eof => break,
            _ => (),
        }
    }
    if !stack.is_empty() {
        return Err(corrupt());
    }
    root.ok_or_else(corrupt)
}
pub fn parse_steam_profile_xml(bytes: &[u8]) -> Option<SteamProfileSummary> {
    let node = xml(bytes).ok()?;
    if node.name != "profile" || node.children.iter().any(|n| n.name == "error") {
        return None;
    }
    Some(SteamProfileSummary {
        display_name: node.text("steamID")?.to_string(),
        avatar_url: node.text("avatarFull")?.to_string(),
    })
}
pub fn is_steam_login_page(bytes: &[u8]) -> bool {
    let slice = &bytes[..bytes.len().min(128 * 1024)];
    let text = String::from_utf8_lossy(slice).to_ascii_lowercase();
    text.contains("id=\"loginform\"")
        || text.contains("login_btn_signin")
        || text.contains("sign in</title>")
        || text.contains("登录</title>")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamGamesPageData {
    pub profile: Option<SteamProfileSummary>,
    pub games: Vec<SteamWebOwnedGame>,
    pub achievement_apps: std::collections::BTreeSet<String>,
}

fn extract_json_string_field(html: &str, marker: &str) -> Option<String> {
    let pos = html.find(marker)?;
    let rest = &html[pos + marker.len()..];
    let bytes = rest.as_bytes();
    let mut end = 0usize;
    while end < bytes.len() {
        if bytes[end] == b'\\' {
            end += 2;
            continue;
        }
        if bytes[end] == b'"' {
            break;
        }
        end += 1;
    }
    if end >= bytes.len() {
        return None;
    }
    let quoted = format!("\"{}\"", &rest[..end]);
    serde_json::from_str::<String>(&quoted).ok()
}

pub fn parse_steam_games_ssr(bytes: &[u8]) -> Result<SteamGamesPageData, CoreError> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(corrupt());
    }
    let html = std::str::from_utf8(bytes).map_err(|_| corrupt())?;
    let raw_query_data = extract_json_string_field(html, "\"queryData\":\"").ok_or_else(corrupt)?;
    let query_data: serde_json::Value =
        serde_json::from_str(&raw_query_data).map_err(|_| corrupt())?;
    let queries = query_data
        .get("queries")
        .and_then(|v| v.as_array())
        .ok_or_else(corrupt)?;
    let mut out = SteamGamesPageData::default();
    let mut found_games = false;
    for q in queries {
        let key0 = q
            .get("queryKey")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let Some(data) = q.pointer("/state/data") else {
            continue;
        };
        if key0 == "PlayerLinkDetails" && out.profile.is_none() {
            if let Some(name) = data
                .pointer("/public_data/persona_name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                let avatar_url = data
                    .pointer("/public_data/sha_digest_avatar/v")
                    .and_then(|v| v.as_array())
                    .filter(|arr| arr.len() == 20)
                    .and_then(|arr| {
                        let mut hex = String::with_capacity(40);
                        for item in arr {
                            let b = u8::try_from(item.as_u64()?).ok()?;
                            hex.push_str(&format!("{b:02x}"));
                        }
                        Some(format!(
                            "https://avatars.fastly.steamstatic.com/{hex}_full.jpg"
                        ))
                    })
                    .unwrap_or_default();
                out.profile = Some(SteamProfileSummary {
                    display_name: name.to_owned(),
                    avatar_url,
                });
            }
        } else if key0 == "OwnedGames" {
            if let Some(arr) = data.as_array() {
                if arr.len() > 200_000 {
                    return Err(corrupt());
                }
                found_games = true;
                for game in arr {
                    let Some(id) = game
                        .get("appid")
                        .and_then(|v| v.as_u64())
                        .filter(|v| *v > 0 && *v <= u32::MAX as u64)
                    else {
                        continue;
                    };
                    let Some(name) = game
                        .get("name")
                        .and_then(|v| v.as_str())
                        .filter(|v| !v.trim().is_empty())
                    else {
                        continue;
                    };
                    let app_id = id.to_string();
                    if game
                        .get("has_community_visible_stats")
                        .and_then(|v| v.as_bool())
                        == Some(true)
                    {
                        out.achievement_apps.insert(app_id.clone());
                    }
                    out.games.push(SteamWebOwnedGame {
                        app_id,
                        name: name.into(),
                        playtime_seconds: game
                            .get("playtime_forever")
                            .and_then(|v| v.as_u64())
                            .and_then(|v| v.checked_mul(60))
                            .filter(|v| *v <= 9_007_199_254_740_991),
                        trophy_unlocked: None,
                        trophy_total: None,
                    });
                }
            }
        } else if key0 == "AchievementGroupsProgress" {
            if let Some(map) = data.as_object() {
                for (app_id, entry) in map {
                    if !app_id.is_empty() && app_id.bytes().all(|b| b.is_ascii_digit()) {
                        if let Some(total) = entry
                            .get("achievable")
                            .and_then(|v| v.as_u64())
                            .filter(|n| *n > 0)
                        {
                            let unlocked = entry
                                .get("unlocked")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                                .min(total);
                            out.achievement_apps.insert(app_id.clone());
                            if let Some(game) = out.games.iter_mut().find(|g| g.app_id == *app_id) {
                                game.trophy_unlocked = Some(unlocked);
                                game.trophy_total = Some(total);
                            }
                        }
                    }
                }
            }
        }
    }
    if !found_games {
        return Err(corrupt());
    }
    // Second pass in case AchievementGroupsProgress appeared before OwnedGames in queries.
    for q in queries {
        let is_ach = q
            .get("queryKey")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            == Some("AchievementGroupsProgress");
        if !is_ach {
            continue;
        }
        if let Some(map) = q.pointer("/state/data").and_then(|v| v.as_object()) {
            for game in &mut out.games {
                if game.trophy_total.is_none() {
                    if let Some(entry) = map.get(&game.app_id) {
                        if let Some(total) = entry
                            .get("achievable")
                            .and_then(|v| v.as_u64())
                            .filter(|n| *n > 0)
                        {
                            let unlocked = entry
                                .get("unlocked")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                                .min(total);
                            game.trophy_unlocked = Some(unlocked);
                            game.trophy_total = Some(total);
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}
pub fn parse_steam_dynamicstore_owned_ids(bytes: &[u8]) -> Result<Vec<String>, CoreError> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(corrupt());
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| corrupt())?;
    let apps = value
        .get("rgOwnedApps")
        .and_then(|v| v.as_array())
        .ok_or_else(corrupt)?;
    if apps.len() > 200_000 {
        return Err(corrupt());
    }
    Ok(apps
        .iter()
        .filter_map(|item| {
            item.as_u64()
                .filter(|v| *v > 0 && *v <= u32::MAX as u64)
                .map(|v| v.to_string())
        })
        .collect())
}
pub fn parse_steam_games_html(bytes: &[u8]) -> Result<Vec<SteamWebOwnedGame>, CoreError> {
    if let Ok(ssr) = parse_steam_games_ssr(bytes) {
        return Ok(ssr.games);
    }
    let html = std::str::from_utf8(bytes).map_err(|_| corrupt())?;
    let rest = html
        .split_once("data-profile-gameslist=")
        .ok_or_else(corrupt)?
        .1;
    let quote = rest
        .chars()
        .next()
        .filter(|c| *c == '\'' || *c == '"')
        .ok_or_else(corrupt)?;
    let value = rest[1..].split_once(quote).ok_or_else(corrupt)?.0;
    let decoded = quick_xml::escape::unescape(value).map_err(|_| corrupt())?;
    let value: serde_json::Value = serde_json::from_str(&decoded).map_err(|_| corrupt())?;
    let games = value
        .get("rgGames")
        .and_then(|v| v.as_array())
        .ok_or_else(corrupt)?;
    if games.len() > 200_000 {
        return Err(corrupt());
    }
    Ok(games
        .iter()
        .filter_map(|game| {
            let id = game
                .get("appid")?
                .as_u64()
                .filter(|v| *v > 0 && *v <= u32::MAX as u64)?;
            let name = game
                .get("name")?
                .as_str()
                .filter(|v| !v.trim().is_empty())?;
            Some(SteamWebOwnedGame {
                app_id: id.to_string(),
                name: name.into(),
                playtime_seconds: game
                    .get("playtime_forever")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| v.checked_mul(60))
                    .filter(|v| *v <= 9_007_199_254_740_991),
                trophy_unlocked: None,
                trophy_total: None,
            })
        })
        .collect())
}
pub fn parse_steam_games_xml(bytes: &[u8]) -> Result<Vec<SteamWebOwnedGame>, CoreError> {
    let root = xml(bytes)?;
    if root.name != "gamesList" || root.children.iter().any(|n| n.name == "error") {
        return Err(corrupt());
    }
    let games = root.one("games").ok_or_else(corrupt)?;
    let mut result = Vec::new();
    for game in games.children.iter().filter(|n| n.name == "game") {
        let id = game.text("appID").ok_or_else(corrupt)?;
        if id.is_empty()
            || !id.bytes().all(|b| b.is_ascii_digit())
            || !id.parse::<u32>().is_ok_and(|n| n > 0)
        {
            return Err(corrupt());
        }
        let name = game
            .text("name")
            .filter(|s| !s.is_empty())
            .ok_or_else(corrupt)?;
        let playtime_seconds = match game.text("hoursOnRecord") {
            Some(v) if !v.is_empty() => {
                let value = v.replace(',', "").parse::<f64>().map_err(|_| corrupt())?;
                if !value.is_finite() || !(0.0..=2_501_999_792_983.0).contains(&value) {
                    return Err(corrupt());
                }
                Some((value * 3600.0).round() as u64)
            }
            _ => None,
        };
        result.push(SteamWebOwnedGame {
            app_id: id.into(),
            name: name.into(),
            playtime_seconds,
            trophy_unlocked: None,
            trophy_total: None,
        });
    }
    Ok(result)
}
fn steam_ssr_icon_url(app_id: u64, filename: Option<&str>) -> Option<String> {
    let name = filename?.trim();
    if name.is_empty()
        || name.len() > 256
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    Some(format!(
        "https://shared.fastly.steamstatic.com/community_assets/images/apps/{app_id}/{name}"
    ))
}

/// Parses Steam's React SSR achievements page (`window.SSR.renderContext.queryData`).
/// Unlike the deprecated `?xml=1` endpoint, the SSR HTML honors `steamLoginSecure`
/// for private/friends-only game details and includes localized Chinese names,
/// exact unlock timestamps, hidden flags, and global rarity percentages in one request.
pub fn parse_steam_achievements_ssr(bytes: &[u8]) -> Result<Vec<TrophyItem>, CoreError> {
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(corrupt());
    }
    let html = std::str::from_utf8(bytes).map_err(|_| corrupt())?;
    let raw_query_data = extract_json_string_field(html, "\"queryData\":\"").ok_or_else(corrupt)?;
    let query_data: serde_json::Value =
        serde_json::from_str(&raw_query_data).map_err(|_| corrupt())?;
    let queries = query_data
        .get("queries")
        .and_then(|v| v.as_array())
        .ok_or_else(corrupt)?;

    let mut schema_data: Option<&serde_json::Value> = None;
    let mut user_data: Option<&serde_json::Value> = None;
    let mut global_data: Option<&serde_json::Value> = None;
    for q in queries {
        let Some(key) = q.get("queryKey").and_then(|v| v.as_array()) else {
            continue;
        };
        if key.first().and_then(|v| v.as_str()) != Some("achievements") {
            continue;
        }
        let kind = key.get(2).and_then(|v| v.as_str()).unwrap_or("");
        let Some(data) = q.pointer("/state/data") else {
            continue;
        };
        match kind {
            "schema_v2" => schema_data = Some(data),
            "user_achievements" => user_data = Some(data),
            "globalpercentages" => global_data = Some(data),
            _ => {}
        }
    }

    let schema = schema_data.ok_or_else(|| {
        CoreError::new(
            ErrorCode::NotFound,
            "Steam game has no achievements",
            false,
        )
    })?;
    let app_id = schema
        .get("appid")
        .and_then(|v| v.as_u64())
        .ok_or_else(corrupt)?;
    let groups = schema
        .get("groups")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            CoreError::new(
                ErrorCode::NotFound,
                "Steam game has no achievements",
                false,
            )
        })?;
    let user_map = user_data
        .and_then(|d| d.get("achievements"))
        .and_then(|v| v.as_object());
    let global_map = global_data
        .and_then(|d| d.get("percentages"))
        .and_then(|v| v.as_object());

    let mut result = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for group in groups {
        let Some(achievements) = group.get("achievements").and_then(|v| v.as_array()) else {
            continue;
        };
        for ach in achievements {
            let Some(api_name) = ach
                .get("api_name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen.insert(api_name.to_ascii_lowercase()) {
                continue;
            }
            let internal_key = ach
                .get("internal_key")
                .and_then(|v| v.as_u64())
                .map(|n| n.to_string());
            let user_entry = internal_key
                .as_deref()
                .and_then(|k| user_map.and_then(|m| m.get(k)));
            let unlocked = user_entry
                .and_then(|u| u.get("unlocked"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let unlocked_at = if unlocked {
                user_entry
                    .and_then(|u| u.get("unlock_time"))
                    .and_then(|v| v.as_i64())
                    .filter(|s| *s > 0)
                    .and_then(|s| s.checked_mul(1000))
                    .filter(|ms| chrono::DateTime::from_timestamp_millis(*ms).is_some())
            } else {
                None
            };
            let global_percent = internal_key
                .as_deref()
                .and_then(|k| global_map.and_then(|m| m.get(k)))
                .and_then(|v| v.as_f64())
                .filter(|p| p.is_finite() && (0.0..=100.0).contains(p));
            let tier = match global_percent {
                Some(p) if p <= 5.0 => Tier::Gold,
                Some(p) if p <= 20.0 => Tier::Silver,
                _ => Tier::Bronze,
            };
            let hidden = ach.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = ach
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(api_name)
                .to_owned();
            let description = ach
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let icon_file = ach
                .get(if unlocked {
                    "icon_achieved"
                } else {
                    "icon_unachieved"
                })
                .and_then(|v| v.as_str())
                .or_else(|| ach.get("icon_achieved").and_then(|v| v.as_str()));
            result.push(TrophyItem {
                api_name: api_name.to_owned(),
                name,
                description,
                tier,
                hidden,
                unlocked,
                unlocked_at,
                global_percent,
                icon_url: steam_ssr_icon_url(app_id, icon_file),
            });
        }
    }
    if result.is_empty() {
        return Err(CoreError::new(
            ErrorCode::NotFound,
            "Steam game has no achievements",
            false,
        ));
    }
    Ok(result)
}

pub fn parse_steam_achievements_xml(bytes: &[u8]) -> Result<Vec<TrophyItem>, CoreError> {
    if is_steam_login_page(bytes) {
        return Err(CoreError::new(
            ErrorCode::AccessDenied,
            "Steam community login required",
            false,
        ));
    }
    if bytes.windows(12).any(|w| w == b"\"queryData\":") {
        return parse_steam_achievements_ssr(bytes);
    }
    if let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(64 * 1024)]) {
        let lower = text.to_ascii_lowercase();
        if lower.contains("<title>steam community :: error</title>") {
            return Err(CoreError::new(
                ErrorCode::NotFound,
                "Steam game has no achievements",
                false,
            ));
        }
    }
    let root = match xml(bytes) {
        Ok(node) => node,
        Err(err) => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                let lower = text.to_ascii_lowercase();
                if lower.contains("does not have stats") || lower.contains("no achievements") {
                    return Err(CoreError::new(
                        ErrorCode::NotFound,
                        "Steam game has no achievements",
                        false,
                    ));
                }
            }
            return Err(err);
        }
    };
    if root.name == "response" {
        if let Some(error_node) = root.children.iter().find(|n| n.name == "error") {
            let msg = error_node.text.to_ascii_lowercase();
            if msg.contains("try again later")
                || msg.contains("failed loading profile data")
                || msg.contains("too many requests")
            {
                return Err(CoreError::new(
                    ErrorCode::Network,
                    "Steam rate limited",
                    true,
                ));
            }
        }
        return Err(corrupt());
    }
    if root.name != "playerstats" {
        return Err(corrupt());
    }
    if let Some(error_node) = root.children.iter().find(|n| n.name == "error") {
        let msg = error_node.text.to_ascii_lowercase();
        if msg.contains("try again later")
            || msg.contains("failed loading profile data")
            || msg.contains("too many requests")
        {
            return Err(CoreError::new(
                ErrorCode::Network,
                "Steam rate limited",
                true,
            ));
        }
        if msg.contains("no achievements")
            || msg.contains("does not have")
            || msg.contains("not have stats")
            || msg.contains("failure loading user game stats")
            || msg.contains("could not be found")
        {
            return Err(CoreError::new(
                ErrorCode::NotFound,
                "Steam game has no achievements",
                false,
            ));
        }
        return Err(corrupt());
    }
    let list = match root.one("achievements") {
        Some(list) => list,
        None => {
            return Err(CoreError::new(
                ErrorCode::NotFound,
                "Steam game has no achievements",
                false,
            ));
        }
    };
    let mut result = Vec::new();
    for n in list.children.iter().filter(|n| n.name == "achievement") {
        let unlocked = match n.closed.as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => return Err(corrupt()),
        };
        let api_name = n
            .text("apiname")
            .filter(|s| !s.is_empty())
            .ok_or_else(corrupt)?;
        let timestamp = n
            .text("unlockTimestamp")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|s| *s > 0)
            .and_then(|s| s.checked_mul(1000))
            .filter(|s| chrono::DateTime::from_timestamp_millis(*s).is_some());
        result.push(TrophyItem {
            api_name: api_name.into(),
            name: n.text("name").unwrap_or(api_name).into(),
            description: n.text("description").unwrap_or("").into(),
            tier: Tier::Bronze,
            hidden: false,
            unlocked,
            unlocked_at: if unlocked { timestamp } else { None },
            global_percent: None,
            icon_url: n
                .text(if unlocked { "iconClosed" } else { "iconOpen" })
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_cookie() {
        assert_eq!(
            parse_steam_login_secure("76561197960265729||a.b-c")
                .unwrap()
                .1,
            "a.b-c"
        );
        assert!(parse_steam_login_secure("76561197960265729%7c%7Ctoken").is_some());
        for value in [
            "1||token",
            "76561197960265729||",
            "76561197960265729||bad;cookie",
        ] {
            assert!(parse_steam_login_secure(value).is_none());
        }
    }
    #[test]
    fn community_xml() {
        let p = parse_steam_profile_xml(b"<profile><steamID><![CDATA[A & B]]></steamID><avatarFull>https://example.com/a.jpg</avatarFull></profile>").unwrap();
        assert_eq!(p.display_name, "A & B");
        let g = parse_steam_games_xml(b"<gamesList><games><game><appID>42</appID><name>A&amp;B</name><hoursOnRecord>1.5</hoursOnRecord></game></games></gamesList>").unwrap();
        assert_eq!(g[0].playtime_seconds, Some(5400));
        assert_eq!(g[0].name, "A&B");
        let a = parse_steam_achievements_xml(b"<playerstats><achievements><achievement closed='1'><apiname>first</apiname><name><![CDATA[First]]></name><unlockTimestamp>10</unlockTimestamp></achievement></achievements></playerstats>").unwrap();
        assert!(a[0].unlocked);
        assert_eq!(a[0].unlocked_at, Some(10000));
        assert!(parse_steam_games_xml(b"<!DOCTYPE x><gamesList/>").is_err());
        assert!(
            parse_steam_games_xml(b"<gamesList><error>private</error><games/></gamesList>")
                .is_err()
        );
    }
}

#[cfg(test)]
mod html_games_tests {
    use super::*;
    #[test]
    fn parses_profile_games_list() {
        let games = parse_steam_games_html(br#"<div data-profile-gameslist="{&quot;rgGames&quot;:[{&quot;appid&quot;:42,&quot;name&quot;:&quot;A &amp; B&quot;,&quot;playtime_forever&quot;:3}]}"></div>"#).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "A & B");
        assert_eq!(games[0].playtime_seconds, Some(180));
    }
    #[test]
    fn detects_login_page_and_parses_dynamicstore_owned_apps() {
        assert!(is_steam_login_page(
            b"<html><title>Steam Community :: Sign In</title></html>"
        ));
        assert!(!is_steam_login_page(
            b"<html><div data-profile-gameslist='{}'></div></html>"
        ));
        let ids = parse_steam_dynamicstore_owned_ids(br#"{"rgOwnedApps":[730,0,570]}"#).unwrap();
        assert_eq!(ids, vec!["730", "570"]);
        assert!(parse_steam_dynamicstore_owned_ids(br#"{"rgWishlist":[]}"#).is_err());
        // Top navbar /login/home link on normal community pages must not be treated as a login wall.
        assert!(!is_steam_login_page(
            b"<html><title>Steam Community :: Error</title><a href=\"https://steamcommunity.com/login/home/\">Login</a></html>"
        ));
        let err = parse_steam_achievements_xml(
            b"<html><title>Steam Community :: Error</title><a href=\"https://steamcommunity.com/login/home/\">Login</a></html>",
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        let rate = parse_steam_achievements_xml(
            b"<?xml version=\"1.0\"?><response><error><![CDATA[Failed loading profile data, please try again later.]]></error></response>",
        )
        .unwrap_err();
        assert_eq!(rate.code, ErrorCode::Network);
        assert!(rate.retryable);
    }
    #[test]
    fn parses_react_ssr_query_data_profile_games_and_achievements() {
        let inner = serde_json::json!({
            "mutations": [],
            "queries": [
                {
                    "queryKey": ["PlayerLinkDetails", "76561198000000001"],
                    "state": {
                        "data": {
                            "public_data": {
                                "persona_name": "ExamplePlayer",
                                "sha_digest_avatar": { "_t": 0, "v": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 255] }
                            }
                        }
                    }
                },
                {
                    "queryKey": ["OwnedGames", "76561198000000001", "schinese"],
                    "state": {
                        "data": [
                            { "appid": 1086940, "name": "博德之门3", "playtime_forever": 60, "has_community_visible_stats": true },
                            { "appid": 294100, "name": "RimWorld", "playtime_forever": 120, "has_community_visible_stats": false }
                        ]
                    }
                },
                {
                    "queryKey": ["AchievementGroupsProgress", "76561198000000001", "schinese"],
                    "state": {
                        "data": {
                            "1086940": { "achievable": 54, "unlocked": 35 }
                        }
                    }
                }
            ]
        });
        let wrapper = serde_json::json!({ "renderContext": { "queryData": inner.to_string() } });
        let html = format!("<html><script>window.SSR={wrapper};</script></html>");
        let parsed = parse_steam_games_ssr(html.as_bytes()).unwrap();
        let profile = parsed.profile.unwrap();
        assert_eq!(profile.display_name, "ExamplePlayer");
        assert_eq!(
            profile.avatar_url,
            "https://avatars.fastly.steamstatic.com/000102030405060708090a0b0c0d0e0f101112ff_full.jpg"
        );
        assert_eq!(parsed.games.len(), 2);
        assert_eq!(parsed.games[0].name, "博德之门3");
        assert_eq!(parsed.games[0].playtime_seconds, Some(3600));
        assert_eq!(parsed.games[0].trophy_unlocked, Some(35));
        assert_eq!(parsed.games[0].trophy_total, Some(54));
        assert_eq!(parsed.games[1].trophy_total, None);
        assert!(parsed.achievement_apps.contains("1086940"));
        assert!(!parsed.achievement_apps.contains("294100"));
    }

    #[test]
    fn parses_steam_achievements_ssr_query_data() {
        let inner = serde_json::json!({
            "queries": [
                {
                    "queryKey": ["achievements", 2358720, "schema_v2"],
                    "state": {
                        "data": {
                            "appid": 2358720,
                            "groups": [{
                                "achievements": [
                                    {
                                        "internal_key": 2048,
                                        "api_name": "81001",
                                        "name": "下降尘凡第一难",
                                        "description": "听罢老猴子的故事，该起程了。",
                                        "hidden": false,
                                        "icon_achieved": "aaa.jpg",
                                        "icon_unachieved": "bbb.jpg"
                                    },
                                    {
                                        "internal_key": 2049,
                                        "api_name": "81081",
                                        "name": "全始全终八十一难",
                                        "description": "九九归真，难满功成。",
                                        "hidden": true,
                                        "icon_achieved": "ccc.jpg",
                                        "icon_unachieved": "ddd.jpg"
                                    }
                                ]
                            }]
                        }
                    }
                },
                {
                    "queryKey": ["achievements", 2358720, "user_achievements", "76561198000000001"],
                    "state": {
                        "data": {
                            "achievements": {
                                "2048": { "internal_key": 2048, "unlocked": true, "unlock_time": 1724153871 }
                            }
                        }
                    }
                },
                {
                    "queryKey": ["achievements", 2358720, "globalpercentages"],
                    "state": {
                        "data": {
                            "percentages": { "2048": 97.7, "2049": 4.2 }
                        }
                    }
                }
            ]
        });
        let wrapper = serde_json::json!({ "renderContext": { "queryData": inner.to_string() } });
        let html = format!("<html><script>window.SSR={wrapper};</script></html>");
        let items = parse_steam_achievements_xml(html.as_bytes()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].api_name, "81001");
        assert_eq!(items[0].name, "下降尘凡第一难");
        assert!(items[0].unlocked);
        assert_eq!(items[0].unlocked_at, Some(1724153871_000));
        assert_eq!(items[0].tier, Tier::Bronze);
        assert_eq!(
            items[0].icon_url.as_deref(),
            Some("https://shared.fastly.steamstatic.com/community_assets/images/apps/2358720/aaa.jpg")
        );
        assert_eq!(items[1].api_name, "81081");
        assert!(!items[1].unlocked);
        assert!(items[1].hidden);
        assert_eq!(items[1].tier, Tier::Gold);
        assert_eq!(
            items[1].icon_url.as_deref(),
            Some("https://shared.fastly.steamstatic.com/community_assets/images/apps/2358720/ddd.jpg")
        );
    }
}
