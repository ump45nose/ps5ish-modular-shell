use super::platform_json::*;
use crate::{trophies::TrophyItem, CoreError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct EpicTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    pub account_id: String,
    pub display_name: Option<String>,
}
impl std::fmt::Debug for EpicTokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EpicTokenResponse { credentials: [redacted] }")
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpicOwnedGame {
    pub app_name: String,
    pub namespace: String,
    pub catalog_item_id: String,
    pub name: String,
    pub cover_url: Option<String>,
}
pub fn parse_epic_redirect_code(bytes: &[u8]) -> Result<String, CoreError> {
    let input = text(bytes)?.trim();
    if let Ok(v) = serde_json::from_str(input) {
        return string(&v, "authorizationCode");
    }
    if input.starts_with("https://")
        || input.starts_with("http://")
        || input.starts_with(['?', '#'])
    {
        let p = parameters(bytes)?;
        return p
            .get("authorizationCode")
            .or(p.get("code"))
            .cloned()
            .ok_or_else(corrupt);
    }
    // The redirect page can render the same JSON in a pre/script element.
    let suffix = input
        .split_once("\"authorizationCode\"")
        .ok_or_else(corrupt)?
        .1
        .trim_start()
        .strip_prefix(':')
        .ok_or_else(corrupt)?
        .trim_start();
    let code = serde_json::Deserializer::from_str(suffix)
        .into_iter::<String>()
        .next()
        .ok_or_else(corrupt)?
        .map_err(|_| corrupt())?;
    string(
        &serde_json::json!({"authorizationCode":code}),
        "authorizationCode",
    )
}
pub fn parse_epic_token_response(bytes: &[u8]) -> Result<EpicTokenResponse, CoreError> {
    let v = json(bytes)?;
    Ok(EpicTokenResponse {
        access_token: string(&v, "access_token")?,
        refresh_token: optional(&v, "refresh_token")?,
        expires_in: v["expires_in"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(corrupt)?,
        account_id: id(&v, "account_id")?,
        display_name: optional(&v, "displayName")?,
    })
}
fn epic_bonus_penalty(name: &str) -> u8 {
    let lower = name.to_ascii_lowercase();
    if [
        "bonus content",
        "soundtrack",
        "artbook",
        "digital extras",
        "extras",
        "demo",
        "beta",
        "test server",
        "pts",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        1
    } else {
        0
    }
}
pub fn parse_epic_library_items(bytes: &[u8]) -> Result<Vec<EpicOwnedGame>, CoreError> {
    let v = json(bytes)?;
    let rows = if let Some(a) = v.as_array() {
        if a.len() > 100_000 {
            return Err(corrupt());
        }
        a
    } else {
        array(&v, "records")?
    };
    let mut out: std::collections::BTreeMap<String, EpicOwnedGame> =
        std::collections::BTreeMap::new();
    for item in rows {
        let non_game = item
            .get("categories")
            .and_then(|v| v.as_array())
            .is_some_and(|a| {
                !a.iter().any(|c| {
                    c.get("path")
                        .and_then(|v| v.as_str())
                        .is_some_and(|p| p == "games" || p.starts_with("games/"))
                })
            })
            || item
                .get("itemType")
                .and_then(|v| v.as_str())
                .is_some_and(|s| {
                    !["game", "base_game", "application"].contains(&s.to_ascii_lowercase().as_str())
                })
            || item.get("mainGameItem").is_some_and(|v| !v.is_null());
        if non_game {
            continue;
        }
        let app_name = id(item, "appName")?;
        let namespace = id(item, "namespace")?;
        let game = EpicOwnedGame {
            name: optional_text(item, "title")?
                .or(optional_text(item, "name")?)
                .unwrap_or_else(|| app_name.clone()),
            app_name,
            namespace: namespace.clone(),
            catalog_item_id: id(item, "catalogItemId")?,
            cover_url: optional(item, "coverUrl")?,
        };
        match out.get(&namespace) {
            Some(existing) => {
                let new_rank = (epic_bonus_penalty(&game.name), game.name.len());
                let old_rank = (epic_bonus_penalty(&existing.name), existing.name.len());
                if new_rank < old_rank {
                    out.insert(namespace, game);
                }
            }
            None => {
                out.insert(namespace, game);
            }
        }
    }
    Ok(out.into_values().collect())
}
/// EOS definitions and player unlock state are joined by achievementId by the adapter.
pub fn parse_epic_achievements(bytes: &[u8]) -> Result<Vec<TrophyItem>, CoreError> {
    let v = json(bytes)?;
    unique(
        array(&v, "achievements")?
            .iter()
            .map(|a| {
                let explicit_unlocked = a.get("unlocked").and_then(|v| v.as_bool());
                let unlocked_at = if explicit_unlocked == Some(false) {
                    None
                } else {
                    timestamp(a.get("unlockTime"))?
                };
                let unlocked = explicit_unlocked.unwrap_or(unlocked_at.is_some());
                let percent = rarity(a.get("rarity"))?;
                let score = a
                    .get("xp")
                    .and_then(number)
                    .filter(|n| *n >= 0.0)
                    .unwrap_or(0.0) as u64;
                let hidden = a.get("isHidden").and_then(|v| v.as_bool()).unwrap_or(false);
                let name = if unlocked {
                    optional_text(a, "unlockedDisplayName")?
                        .or(optional_text(a, "lockedDisplayName")?)
                        .or(optional_text(a, "name")?)
                        .ok_or_else(corrupt)?
                } else {
                    optional_text(a, "lockedDisplayName")?
                        .or(if !hidden {
                            optional_text(a, "unlockedDisplayName")?
                        } else {
                            None
                        })
                        .or(optional_text(a, "name")?)
                        .or_else(|| hidden.then(|| "隐藏成就".to_owned()))
                        .or(optional_text(a, "unlockedDisplayName")?)
                        .ok_or_else(corrupt)?
                };
                let description = if unlocked {
                    optional_text(a, "unlockedDescription")?
                        .or(optional_text(a, "lockedDescription")?)
                        .or(optional_text(a, "description")?)
                        .unwrap_or_default()
                } else {
                    optional_text(a, "lockedDescription")?
                        .or(if !hidden {
                            optional_text(a, "unlockedDescription")?
                        } else {
                            None
                        })
                        .or(optional_text(a, "description")?)
                        .unwrap_or_default()
                };
                let icon_url = if unlocked {
                    optional(a, "unlockedIconURL")?.or(optional(a, "lockedIconURL")?)
                } else {
                    optional(a, "lockedIconURL")?.or(if !hidden {
                        optional(a, "unlockedIconURL")?
                    } else {
                        None
                    })
                };
                Ok(TrophyItem {
                    api_name: api_id(a, "achievementId")?,
                    name,
                    description,
                    tier: tier(percent, score, 100, 50),
                    hidden,
                    unlocked,
                    unlocked_at: unlocked.then_some(unlocked_at).flatten(),
                    global_percent: percent,
                    icon_url,
                })
            })
            .collect::<Result<_, CoreError>>()?,
    )
}
