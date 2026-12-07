use super::{read_text, steam::valid_app_id, vdf};
use crate::{error::CoreError, ports::StorageFs};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamLocalAccount {
    pub steam_id64: String,
    pub account_name: String,
    pub persona_name: String,
    pub most_recent: bool,
    pub timestamp: u64,
}

pub fn account_id32(id: &str) -> Option<u32> {
    let value = id.parse::<u64>().ok()?.checked_sub(STEAM_ID_BASE)?;
    u32::try_from(value).ok().filter(|v| *v != 0)
}

pub fn parse_loginusers(input: &str) -> Result<Vec<SteamLocalAccount>, String> {
    let doc = vdf::parse(input)?;
    let users = doc
        .get("users")
        .and_then(vdf::Value::object)
        .ok_or("Missing users")?;
    let mut accounts = Vec::new();
    for (id, value) in users {
        if account_id32(id).is_none() {
            continue;
        }
        let Some(account_name) = value.string("accountname") else {
            continue;
        };
        accounts.push(SteamLocalAccount {
            steam_id64: id.clone(),
            account_name: account_name.into(),
            persona_name: value.string("personaname").unwrap_or(account_name).into(),
            most_recent: value.string("mostrecent") == Some("1"),
            timestamp: value
                .string("timestamp")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        });
    }
    accounts.sort_by(|a, b| {
        b.most_recent
            .cmp(&a.most_recent)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
            .then_with(|| a.steam_id64.cmp(&b.steam_id64))
    });
    Ok(accounts)
}

pub fn read_local_accounts(
    fs: &dyn StorageFs,
    root: &Path,
) -> Result<Vec<SteamLocalAccount>, CoreError> {
    let text = read_text(fs, &root.join("config").join("loginusers.vdf"))?;
    parse_loginusers(&text).map_err(|_| {
        CoreError::new(
            crate::error::ErrorCode::Corrupt,
            "Invalid Steam loginusers",
            false,
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteamPlaytime {
    pub seconds: Option<u64>,
    pub last_played_at: Option<i64>,
}

pub fn parse_localconfig(input: &str) -> Result<BTreeMap<String, SteamPlaytime>, String> {
    let doc = vdf::parse(input)?;
    let apps = doc
        .get("userlocalconfigstore")
        .and_then(|v| v.get("software"))
        .and_then(|v| v.get("valve"))
        .and_then(|v| v.get("steam"))
        .and_then(|v| v.get("apps"))
        .and_then(vdf::Value::object)
        .ok_or("Missing Steam apps")?;
    Ok(apps
        .iter()
        .filter_map(|(id, app)| {
            if !valid_app_id(id) {
                return None;
            }
            let seconds = app
                .string("playtime")
                .and_then(|s| s.parse::<u64>().ok())
                .and_then(|n| n.checked_mul(60))
                .filter(|n| *n <= 9_007_199_254_740_991);
            let last_played_at = app
                .string("lastplayed")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|n| *n > 0)
                .and_then(|n| n.checked_mul(1000))
                .filter(|n| chrono::DateTime::from_timestamp_millis(*n).is_some());
            (seconds.is_some() || last_played_at.is_some()).then(|| {
                (
                    id.clone(),
                    SteamPlaytime {
                        seconds,
                        last_played_at,
                    },
                )
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accounts_are_validated_and_sorted() {
        let accounts = parse_loginusers(r#""users" { "76561197960265729" { "AccountName" "a" "Timestamp" "99" } "76561197960265730" { "AccountName" "b" "PersonaName" "B" "MostRecent" "1" "Timestamp" "1" } "bad" { "AccountName" "x" } }"#).unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].persona_name, "B");
        assert_eq!(account_id32(&accounts[0].steam_id64), Some(2));
        assert!(parse_loginusers("\"users\" {").is_err());
    }
    #[test]
    fn local_playtime_converts_and_bounds_numbers() {
        let values = parse_localconfig(r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" { "42" { "Playtime" "12" "LastPlayed" "123" } "43" { "Playtime" "18446744073709551615" "LastPlayed" "0" } } } } } }"#).unwrap();
        assert_eq!(
            values["42"],
            SteamPlaytime {
                seconds: Some(720),
                last_played_at: Some(123000)
            }
        );
        assert!(!values.contains_key("43"));
    }
}
