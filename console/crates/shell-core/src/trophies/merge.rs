use super::{Tier, TrophyItem};
use crate::error::{CoreError, ErrorCode};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
fn corrupt() -> CoreError {
    CoreError::new(
        ErrorCode::Corrupt,
        "Invalid Steam achievement response",
        false,
    )
}
fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}
fn text(v: &Value, key: &str) -> Option<String> {
    field(v, key)?.as_str().map(str::to_string)
}
fn flag(v: &Value, key: &str) -> bool {
    field(v, key).is_some_and(|v| v.as_bool().unwrap_or_else(|| v.as_i64().unwrap_or(0) != 0))
}
fn name(v: &Value, key: &str) -> Option<String> {
    text(v, key).filter(|s| !s.is_empty())
}
fn array<'a>(v: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    field(v, key)?.as_array()
}
fn parse(bytes: &[u8]) -> Result<Value, CoreError> {
    serde_json::from_slice(bytes).map_err(|_| corrupt())
}
pub fn valid_global_response(bytes: &[u8]) -> bool {
    parse(bytes)
        .ok()
        .and_then(|value| {
            field(&value, "achievementpercentages")
                .and_then(|v| array(v, "achievements"))
                .map(|_| ())
        })
        .is_some()
}
/// Apply validated cached percentages to a previously saved trophy set.
pub fn apply_global(items: &mut [TrophyItem], bytes: &[u8]) {
    let Ok(value) = parse(bytes) else {
        return;
    };
    let Some(list) = field(&value, "achievementpercentages").and_then(|v| array(v, "achievements"))
    else {
        return;
    };
    let percentages: BTreeMap<_, _> = list
        .iter()
        .filter_map(|v| {
            Some((
                name(v, "name")?.to_lowercase(),
                field(v, "percent")?
                    .as_f64()
                    .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))?,
            ))
        })
        .collect();
    for item in items {
        if let Some(percent) = percentages.get(&item.api_name.to_lowercase()).copied() {
            item.global_percent = Some(percent);
            item.tier = if percent <= 5.0 {
                Tier::Gold
            } else if percent <= 20.0 {
                Tier::Silver
            } else {
                Tier::Bronze
            };
        }
    }
}
/// Merge schema order, matching API names case-insensitively and preserving player-only entries.
pub fn merge_steam_responses(
    player: &[u8],
    schema: &[u8],
    global: Option<&[u8]>,
) -> Result<Vec<TrophyItem>, CoreError> {
    let player = parse(player)?;
    let schema = parse(schema)?;
    let player = field(&player, "playerstats").ok_or_else(corrupt)?;
    if field(player, "success").and_then(Value::as_bool) == Some(false) {
        return Err(corrupt());
    }
    let players = array(player, "achievements").ok_or_else(corrupt)?;
    let game = field(&schema, "game").ok_or_else(corrupt)?;
    let stats = field(game, "availableGameStats");
    if stats.is_none() && name(game, "gameName").is_none() {
        return Err(corrupt());
    }
    let schemas = stats.and_then(|s| array(s, "achievements"));
    if players.iter().any(|p| name(p, "apiname").is_none())
        || schemas.is_some_and(|items| items.iter().any(|s| name(s, "name").is_none()))
    {
        return Err(corrupt());
    }
    let mut player_by_name = BTreeMap::new();
    for p in players {
        if let Some(n) = name(p, "apiname") {
            player_by_name.entry(n.to_lowercase()).or_insert(p);
        }
    }
    let mut percentages = BTreeMap::new();
    if let Some(v) = global.and_then(|v| parse(v).ok()) {
        if let Some(list) =
            field(&v, "achievementpercentages").and_then(|v| array(v, "achievements"))
        {
            for p in list {
                if let (Some(n), Some(percent)) = (
                    name(p, "name"),
                    field(p, "percent")
                        .and_then(Value::as_f64)
                        .filter(|n| n.is_finite() && (0.0..=100.0).contains(n)),
                ) {
                    percentages.entry(n.to_lowercase()).or_insert(percent);
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut add = |api_name: String, s: Option<&Value>, p: Option<&Value>| {
        let key = api_name.to_lowercase();
        if !seen.insert(key.clone()) {
            return;
        }
        let unlocked = p.is_some_and(|p| flag(p, "achieved"));
        let percent = percentages.get(&key).copied();
        let tier = match percent {
            Some(v) if v <= 5.0 => Tier::Gold,
            Some(v) if v <= 20.0 => Tier::Silver,
            _ => Tier::Bronze,
        };
        let title = s
            .and_then(|v| text(v, "displayName"))
            .or_else(|| p.and_then(|v| text(v, "name")))
            .unwrap_or_else(|| api_name.clone());
        let description = s
            .and_then(|v| text(v, "description"))
            .or_else(|| p.and_then(|v| text(v, "description")))
            .unwrap_or_default();
        let icon_url = s.and_then(|v| {
            if unlocked {
                name(v, "icon").or_else(|| name(v, "icongray"))
            } else {
                name(v, "icongray").or_else(|| name(v, "icon"))
            }
        });
        let unlocked_at = if unlocked {
            p.and_then(|v| field(v, "unlocktime"))
                .and_then(Value::as_i64)
                .filter(|n| *n > 0)
                .and_then(|n| n.checked_mul(1000))
        } else {
            None
        };
        out.push(TrophyItem {
            api_name,
            name: title,
            description,
            tier,
            hidden: s.is_some_and(|v| flag(v, "hidden")),
            unlocked,
            unlocked_at,
            global_percent: percent,
            icon_url,
        });
    };
    if let Some(schemas) = schemas {
        for s in schemas {
            if let Some(n) = name(s, "name") {
                let p = player_by_name.get(&n.to_lowercase()).copied();
                add(n, Some(s), p);
            }
        }
    }
    for p in players {
        if let Some(n) = name(p, "apiname") {
            add(n, None, Some(p));
        }
    }
    Ok(out)
}
