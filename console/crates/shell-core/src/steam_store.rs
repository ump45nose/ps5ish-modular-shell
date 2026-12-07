//! Steam store metadata. Media URLs remain in the private on-disk cache.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StoreMetadata {
    pub genres: Vec<String>,
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub release_date: Option<String>,
    pub metacritic: Option<u32>,
    pub zh_supported: bool,
    pub zh_audio: bool,
    pub controller_support: Option<String>,
    pub modes: Vec<String>,
    pub required_age: Option<u32>,
    #[serde(default)]
    pub dlc_count: u32,
}

fn clean_description(input: &str) -> Option<String> {
    let mut result = String::new();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            for next in chars.by_ref() {
                if next == '>' {
                    break;
                }
            }
        } else if c == '&' {
            let mut entity = String::new();
            while chars
                .peek()
                .is_some_and(|c| *c != ';' && entity.len() < 12 && !c.is_whitespace())
            {
                entity.push(chars.next().unwrap());
            }
            if chars.peek() == Some(&';') {
                chars.next();
                let decoded = match entity.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" | "#39" => Some('\''),
                    "nbsp" => Some(' '),
                    _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                        u32::from_str_radix(&entity[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    _ if entity.starts_with('#') => {
                        entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(decoded) = decoded {
                    result.push(decoded);
                } else {
                    result.push('&');
                    result.push_str(&entity);
                    result.push(';');
                }
            } else {
                result.push('&');
                result.push_str(&entity);
            }
        } else {
            result.push(c);
        }
    }
    let result: String = result
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(600)
        .collect();
    (!result.is_empty()).then_some(result)
}
fn strings(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .collect()
}
fn parse_zh_language(raw: Option<&str>) -> (bool, bool) {
    let Some(raw) = raw else {
        return (false, false);
    };
    let mut supported = false;
    let mut audio = false;
    let lower = raw.to_ascii_lowercase();
    for (haystack, token) in [
        (raw, "简体中文"),
        (raw, "繁体中文"),
        (raw, "繁體中文"),
        (&lower, "simplified chinese"),
        (&lower, "traditional chinese"),
    ] {
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(token) {
            supported = true;
            let after = haystack[start + pos + token.len()..].trim_start();
            if after.starts_with("<strong>*</strong>") || after.starts_with('*') {
                audio = true;
            }
            start += pos + token.len();
        }
    }
    (supported, audio)
}
fn parse_modes(categories: Option<&serde_json::Value>) -> Vec<String> {
    let mut modes = Vec::new();
    let Some(items) = categories.and_then(|v| v.as_array()) else {
        return modes;
    };
    for item in items {
        let id = item.get("id").and_then(|v| v.as_u64());
        let desc = item
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let lower = desc.to_ascii_lowercase();
        let mapped = match id {
            Some(2) => Some("单人"),
            Some(1) => Some("多人"),
            Some(38) => Some("在线合作"),
            Some(39) | Some(24) => Some("同屏/分屏合作"),
            Some(49) | Some(36) => Some("玩家对战"),
            Some(9) => Some("合作"),
            _ if desc.contains("同屏")
                || desc.contains("分屏")
                || lower.contains("split screen") =>
            {
                Some("同屏/分屏合作")
            }
            _ if desc.contains("在线合作") || lower.contains("online co-op") => {
                Some("在线合作")
            }
            _ if desc.contains("玩家对战") || lower.contains("pvp") => Some("玩家对战"),
            _ if desc.contains("单人") || lower.contains("single-player") => Some("单人"),
            _ if desc.contains("多人") || lower.contains("multi-player") => Some("多人"),
            _ => None,
        };
        if let Some(label) = mapped {
            if !modes.iter().any(|existing| existing == label) {
                modes.push(label.to_owned());
                if modes.len() >= 2 {
                    break;
                }
            }
        }
    }
    modes
}
fn parse_required_age(value: Option<&serde_json::Value>) -> Option<u32> {
    let v = value?;
    if let Some(n) = v.as_u64() {
        return u32::try_from(n).ok().filter(|&age| age > 0);
    }
    let text = v.as_str()?.trim().trim_end_matches('+');
    text.parse::<u32>().ok().filter(|&age| age > 0)
}
pub fn cached(bytes: &[u8], now: u64) -> Option<Vec<u8>> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let at = value.get("fetchedAt")?.as_u64()?;
    if now < at || now - at >= 7 * 24 * 60 * 60 || value.get("version")?.as_u64()? != 4 {
        return None;
    }
    serde_json::to_vec(value.get("body")?).ok()
}
pub fn parse_and_cache(bytes: &[u8], app_id: &str, now: u64) -> Option<(Vec<u8>, Vec<u8>)> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let data = value
        .get(app_id)
        .filter(|v| v.get("success").and_then(|v| v.as_bool()) == Some(true))?
        .get("data")?;
    let genres = data
        .get("genres")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.get("description").and_then(|v| v.as_str()))
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let (zh_supported, zh_audio) =
        parse_zh_language(data.get("supported_languages").and_then(|v| v.as_str()));
    let body = StoreMetadata {
        genres,
        description: data
            .get("short_description")
            .and_then(|v| v.as_str())
            .and_then(clean_description),
        developers: strings(data.get("developers")),
        publishers: strings(data.get("publishers")),
        release_date: data
            .pointer("/release_date/date")
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned),
        metacritic: data
            .pointer("/metacritic/score")
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok()),
        zh_supported,
        zh_audio,
        controller_support: data
            .get("controller_support")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned),
        modes: parse_modes(data.get("categories")),
        required_age: parse_required_age(data.get("required_age")),
        dlc_count: data
            .get("dlc")
            .and_then(|v| v.as_array())
            .map_or(0, |items| items.len() as u32),
    };
    let screenshots: Vec<_> = data
        .get("screenshots")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.get("path_full").and_then(|v| v.as_str()))
        .take(8)
        .collect();
    let movie = data
        .get("movies")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first());
    let trailer = movie
        .and_then(|v| {
            v.pointer("/mp4/max")
                .or_else(|| v.pointer("/mp4/480"))
                .or_else(|| v.pointer("/webm/max"))
                .or_else(|| v.pointer("/webm/480"))
                .or_else(|| v.get("hls_h264"))
        })
        .and_then(|v| v.as_str());
    let media = serde_json::json!({"background_raw": data.get("background_raw").and_then(|v| v.as_str()), "screenshots": screenshots, "header_image": data.get("header_image").and_then(|v| v.as_str()), "trailer": trailer});
    Some((
        serde_json::to_vec(&body).ok()?,
        serde_json::to_vec(
            &serde_json::json!({"version":4,"fetchedAt":now,"body":body,"media":media}),
        )
        .ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_and_private_media_cache() {
        let raw = r#"{"42":{"success":true,"data":{"genres":[{"description":"动作"}],"short_description":"<b>Hello</b> &amp; &#x4e16;&#30028;","developers":["Dev"],"publishers":["Pub"],"release_date":{"date":"2024"},"metacritic":{"score":90},"supported_languages":"English<strong>*</strong>, 简体中文<strong>*</strong>, 日本語","controller_support":"full","categories":[{"id":2,"description":"单人"},{"id":38,"description":"在线合作"},{"id":1,"description":"多人"}],"required_age":"18","background_raw":"https://example.invalid/background","screenshots":[{"path_full":"s1"},{"path_full":"s2"},{"path_full":"s3"},{"path_full":"s4"},{"path_full":"s5"},{"path_full":"s6"},{"path_full":"s7"},{"path_full":"s8"},{"path_full":"s9"}],"movies":[{"mp4":{"max":"https://example.invalid/movie","480":"low"}}]}}}"#;
        let (body, cache) = parse_and_cache(raw.as_bytes(), "42", 100).unwrap();
        let meta: StoreMetadata = serde_json::from_slice(&body).unwrap();
        assert_eq!(meta.description.as_deref(), Some("Hello & 世界"));
        assert_eq!(meta.genres, ["动作"]);
        assert_eq!(meta.developers, ["Dev"]);
        assert_eq!(meta.publishers, ["Pub"]);
        assert_eq!(meta.release_date.as_deref(), Some("2024"));
        assert_eq!(meta.metacritic, Some(90));
        assert!(meta.zh_supported);
        assert!(meta.zh_audio);
        assert_eq!(meta.controller_support.as_deref(), Some("full"));
        assert_eq!(meta.modes, ["单人", "在线合作"]);
        assert_eq!(meta.required_age, Some(18));
        assert!(!String::from_utf8_lossy(&body).contains("https:"));
        let cache_value: serde_json::Value = serde_json::from_slice(&cache).unwrap();
        assert_eq!(cache_value["version"], 4);
        assert_eq!(
            cache_value["media"]["trailer"],
            "https://example.invalid/movie"
        );
        assert_eq!(
            cache_value["media"]["screenshots"]
                .as_array()
                .unwrap()
                .len(),
            8
        );
        assert_eq!(
            serde_json::from_slice::<StoreMetadata>(&cached(&cache, 101).unwrap()).unwrap(),
            meta
        );
        assert!(cached(&cache, 99).is_none());
        assert!(cached(&cache, 100 + 7 * 24 * 60 * 60).is_none());
        assert_eq!(
            clean_description(&"好".repeat(601))
                .unwrap()
                .chars()
                .count(),
            600
        );
    }

    #[test]
    fn parses_zero_age_and_zh_without_audio() {
        let raw = r#"{"7":{"success":true,"data":{"supported_languages":"English<strong>*</strong>, Simplified Chinese","required_age":0,"categories":[{"id":49,"description":"PvP"}]}}}"#;
        let (body, _) = parse_and_cache(raw.as_bytes(), "7", 100).unwrap();
        let meta: StoreMetadata = serde_json::from_slice(&body).unwrap();
        assert!(meta.zh_supported);
        assert!(!meta.zh_audio);
        assert_eq!(meta.required_age, None);
        assert_eq!(meta.modes, ["玩家对战"]);
        assert_eq!(meta.dlc_count, 0);
    }

    #[test]
    fn dlc_array_count_and_v4_cache_invalidation() {
        let raw = br#"{"7":{"success":true,"data":{"dlc":[11,22,33]}}}"#;
        let (body, cache) = parse_and_cache(raw, "7", 100).unwrap();
        let meta: StoreMetadata = serde_json::from_slice(&body).unwrap();
        assert_eq!(meta.dlc_count, 3);
        assert_eq!(
            serde_json::from_slice::<StoreMetadata>(br#"{}"#)
                .unwrap()
                .dlc_count,
            0
        );
        assert_eq!(
            serde_json::from_slice::<StoreMetadata>(&cached(&cache, 101).unwrap()).unwrap(),
            meta
        );
        let mut old: serde_json::Value = serde_json::from_slice(&cache).unwrap();
        old["version"] = 3.into();
        assert!(cached(&serde_json::to_vec(&old).unwrap(), 101).is_none());
    }
}
