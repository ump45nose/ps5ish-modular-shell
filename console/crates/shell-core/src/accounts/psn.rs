use super::platform_json::*;
use crate::{
    trophies::{Tier, TrophyItem},
    CoreError,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct PsnTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}
impl std::fmt::Debug for PsnTokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PsnTokenResponse { credentials: [redacted] }")
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PsnProfile {
    pub account_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PsnTrophyTitle {
    pub title_id: String,
    pub name: String,
    pub cover_url: Option<String>,
    pub platform: Option<String>,
    pub service: Option<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PsnTrophyDetails {
    pub items: Vec<TrophyItem>,
    pub platinum_awarded: bool,
    pub platinum_awarded_at: Option<DateTime<Utc>>,
}
pub fn parse_psn_npsso_json(bytes: &[u8]) -> Result<String, CoreError> {
    string(&json(bytes)?, "npsso")
}
/// Accepts either the JSON body from `ca.account.sony.com/api/v1/ssocookie`
/// (`{"npsso":"..."}`) or the raw 64-char NPSSO token string pasted by the user.
pub fn parse_psn_npsso_input(bytes: &[u8]) -> Result<String, CoreError> {
    let raw = text(bytes)?.trim();
    if raw.is_empty() {
        return Err(corrupt());
    }
    if raw.starts_with('{') {
        return parse_psn_npsso_json(raw.as_bytes());
    }
    let cleaned = raw
        .strip_prefix("npsso=")
        .unwrap_or(raw)
        .trim()
        .trim_matches('"');
    if (16..=512).contains(&cleaned.len())
        && cleaned
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        Ok(cleaned.to_owned())
    } else {
        Err(corrupt())
    }
}
pub fn parse_psn_token_response(bytes: &[u8]) -> Result<PsnTokenResponse, CoreError> {
    let v = json(bytes)?;
    Ok(PsnTokenResponse {
        access_token: string(&v, "access_token")?,
        refresh_token: optional(&v, "refresh_token")?,
        expires_in: v["expires_in"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(corrupt)?,
    })
}
pub fn parse_psn_profile(bytes: &[u8]) -> Result<PsnProfile, CoreError> {
    let v = json(bytes)?;
    let p = v.get("profile").unwrap_or(&v);
    let profile_picture = p
        .pointer("/personalDetail/profilePictures")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .map(|a| optional(a, "url"))
        .transpose()?
        .flatten();
    let avatar = p
        .get("avatarUrls")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .map(|a| optional(a, "avatarUrl"))
        .transpose()?
        .flatten();
    Ok(PsnProfile {
        account_id: id(p, "accountId")?,
        display_name: string(p, "onlineId")?,
        avatar_url: profile_picture.or(avatar),
    })
}
pub fn parse_psn_profile_picture(bytes: &[u8]) -> Result<Option<String>, CoreError> {
    let v = json(bytes)?;
    let p = v.get("profile").unwrap_or(&v);
    let picture = p
        .pointer("/personalDetail/profilePictures")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .map(|a| optional(a, "url"))
        .transpose()?
        .flatten();
    if picture.is_some() {
        return Ok(picture);
    }
    p.get("avatars")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .map(|a| optional(a, "url"))
        .transpose()
        .map(Option::flatten)
}
pub fn parse_psn_trophy_titles(bytes: &[u8]) -> Result<Vec<PsnTrophyTitle>, CoreError> {
    let v = json(bytes)?;
    array(&v, "trophyTitles")?
        .iter()
        .map(|t| {
            Ok(PsnTrophyTitle {
                title_id: id(t, "npCommunicationId")?,
                name: text_field(t, "trophyTitleName")?,
                cover_url: optional(t, "trophyTitleIconUrl")?,
                platform: optional(t, "trophyTitlePlatform")?,
                service: optional(t, "npServiceName")?,
            })
        })
        .collect()
}
/// Accepts trophy definitions merged with the user's earned/date/rate fields by trophyId.
/// Native PSN platinum stays outside the three ordinary tiers.
pub fn parse_psn_trophy_details(bytes: &[u8]) -> Result<PsnTrophyDetails, CoreError> {
    let v = json(bytes)?;
    let mut out = PsnTrophyDetails {
        items: vec![],
        platinum_awarded: false,
        platinum_awarded_at: None,
    };
    let mut ids = std::collections::BTreeSet::new();
    for t in array(&v, "trophies")? {
        let api_name = api_id(t, "trophyId")?;
        if !ids.insert(api_name.clone()) {
            return Err(corrupt());
        }
        let unlocked = t.get("earned").and_then(|v| v.as_bool()).unwrap_or(false);
        let unlocked_at = if unlocked {
            timestamp(t.get("earnedDateTime"))?
        } else {
            None
        };
        let tier = match string(t, "trophyType")?.as_str() {
            "platinum" => {
                if unlocked {
                    out.platinum_awarded = true;
                    out.platinum_awarded_at = unlocked_at.and_then(DateTime::from_timestamp_millis);
                }
                continue;
            }
            "gold" => Tier::Gold,
            "silver" => Tier::Silver,
            "bronze" => Tier::Bronze,
            _ => return Err(corrupt()),
        };
        out.items.push(TrophyItem {
            api_name,
            name: optional_text(t, "trophyName")?.unwrap_or_else(|| "隐藏奖杯".into()),
            description: optional_text(t, "trophyDetail")?.unwrap_or_default(),
            tier,
            hidden: t
                .get("trophyHidden")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            unlocked,
            unlocked_at,
            global_percent: rarity(t.get("trophyEarnedRate"))?,
            icon_url: optional(t, "trophyIconUrl")?,
        });
    }
    Ok(out)
}
