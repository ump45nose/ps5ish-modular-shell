use super::platform_json::*;
use crate::{trophies::TrophyItem, CoreError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct XboxTokenResponse {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub code: Option<String>,
    pub expires_in: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct XboxAuthResponse {
    pub token: String,
    pub user_hash: String,
    pub xuid: Option<String>,
    pub expires_at: Option<String>,
}
impl std::fmt::Debug for XboxTokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XboxTokenResponse { credentials: [redacted] }")
    }
}
impl std::fmt::Debug for XboxAuthResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XboxAuthResponse { credentials: [redacted] }")
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XboxProfile {
    pub account_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XboxOwnedGame {
    pub title_id: String,
    pub name: String,
    pub cover_url: Option<String>,
    pub service_config_id: Option<String>,
}
pub fn parse_xbox_redirect_fragment(bytes: &[u8]) -> Result<XboxTokenResponse, CoreError> {
    let p = parameters(bytes)?;
    let out = XboxTokenResponse {
        access_token: p.get("access_token").cloned(),
        refresh_token: p.get("refresh_token").cloned(),
        code: p.get("code").cloned(),
        expires_in: p
            .get("expires_in")
            .map(|s| s.parse::<u64>().map_err(|_| corrupt()))
            .transpose()?,
    };
    if out.access_token.is_none() && out.code.is_none() {
        return Err(corrupt());
    }
    Ok(out)
}
pub fn parse_xbox_auth_response(bytes: &[u8]) -> Result<XboxAuthResponse, CoreError> {
    let v = json(bytes)?;
    let claims = v
        .pointer("/DisplayClaims/xui")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .ok_or_else(corrupt)?;
    let expires_at = optional(&v, "NotAfter")?;
    if let Some(s) = &expires_at {
        chrono::DateTime::parse_from_rfc3339(s).map_err(|_| corrupt())?;
    }
    Ok(XboxAuthResponse {
        token: string(&v, "Token")?,
        user_hash: id(claims, "uhs")?,
        xuid: claims.get("xid").map(|_| id(claims, "xid")).transpose()?,
        expires_at,
    })
}
pub fn parse_xbox_profile(bytes: &[u8]) -> Result<XboxProfile, CoreError> {
    let v = json(bytes)?;
    let p = array(&v, "profileUsers")?.first().ok_or_else(corrupt)?;
    let settings = array(p, "settings")?;
    let setting = |key| {
        settings
            .iter()
            .find(|s| s["id"] == key)
            .map(|s| string(s, "value"))
            .transpose()
    };
    let optional_setting = |key| {
        settings
            .iter()
            .find(|s| s["id"] == key)
            .map(|s| optional(s, "value"))
            .transpose()
            .map(Option::flatten)
    };
    Ok(XboxProfile {
        account_id: id(p, "id")?,
        display_name: setting("Gamertag")?
            .or(setting("GameDisplayName")?)
            .ok_or_else(corrupt)?,
        avatar_url: optional_setting("GameDisplayPicRaw")?,
    })
}
fn normalize_xbox_cover(url: Option<String>) -> Option<String> {
    url.map(|u| {
        if let Some(rest) = u.strip_prefix("http://store-images.s-microsoft.com/") {
            format!("https://store-images.s-microsoft.com/{rest}")
        } else if let Some(rest) = u.strip_prefix("http://images-eds.xboxlive.com/") {
            format!("https://images-eds-ssl.xboxlive.com/{rest}")
        } else {
            u
        }
    })
}
pub fn parse_xbox_title_history(bytes: &[u8]) -> Result<Vec<XboxOwnedGame>, CoreError> {
    let v = json(bytes)?;
    array(&v, "titles")?
        .iter()
        .filter(|t| {
            let kind = t
                .get("titleType")
                .or_else(|| t.get("type"))
                .and_then(|v| v.as_str());
            if !kind.is_none_or(|s| s.eq_ignore_ascii_case("game")) {
                return false;
            }
            if let Some(ach) = t.get("achievement").and_then(|v| v.as_object()) {
                let total_gs = ach
                    .get("totalGamerscore")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let total_ach = ach
                    .get("totalAchievements")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let current_ach = ach
                    .get("currentAchievements")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if total_gs == 0 && total_ach == 0 && current_ach == 0 {
                    return false;
                }
            }
            true
        })
        .map(|t| {
            Ok(XboxOwnedGame {
                title_id: id(t, "titleId")?,
                name: text_field(t, "name")?,
                cover_url: normalize_xbox_cover(optional(t, "displayImage")?),
                service_config_id: optional(t, "serviceConfigId")?,
            })
        })
        .collect()
}
pub fn parse_xbox_achievements(bytes: &[u8]) -> Result<Vec<TrophyItem>, CoreError> {
    let v = json(bytes)?;
    unique(
        array(&v, "achievements")?
            .iter()
            .map(|a| {
                let unlocked = a
                    .get("progressState")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("Achieved"))
                    && a.get("isRevoked").and_then(|v| v.as_bool()) != Some(true);
                let percent = rarity(
                    a.pointer("/rarity/currentPercentage")
                        .or_else(|| a.pointer("/rarity/currentCategoryPercentage")),
                )?;
                let score = a
                    .get("rewards")
                    .and_then(|v| v.as_array())
                    .and_then(|r| r.iter().find(|r| r["type"] == "Gamerscore"))
                    .and_then(|r| number(&r["value"]))
                    .filter(|n| *n >= 0.0)
                    .unwrap_or(0.0) as u64;
                let icon = a
                    .get("mediaAssets")
                    .and_then(|v| v.as_array())
                    .and_then(|r| r.iter().find(|r| r["type"] == "Icon"));
                Ok(TrophyItem {
                    api_name: api_id(a, "id")?,
                    name: text_field(a, "name")?,
                    description: optional_text(
                        a,
                        if unlocked {
                            "description"
                        } else {
                            "lockedDescription"
                        },
                    )?
                    .or(optional_text(a, "description")?)
                    .unwrap_or_default(),
                    tier: tier(percent, score, 50, 20),
                    hidden: a.get("isSecret").and_then(|v| v.as_bool()).unwrap_or(false),
                    unlocked,
                    unlocked_at: if unlocked {
                        timestamp(a.pointer("/progression/timeUnlocked"))?
                    } else {
                        None
                    },
                    global_percent: percent,
                    icon_url: icon
                        .map(|i| optional(i, "url"))
                        .transpose()?
                        .flatten(),
                })
            })
            .collect::<Result<_, CoreError>>()?,
    )
}
