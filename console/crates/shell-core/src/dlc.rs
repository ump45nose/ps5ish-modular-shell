//! Steam DLC metadata parsing, local appmanifest ownership detection, and disk cache.
use crate::{
    error::{CoreError, ErrorCode},
    ports::StorageFs,
    scanners::vdf,
    storage_io::{self, Document, LoadedDocument},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const DLC_TTL_SECS: u64 = 7 * 24 * 60 * 60;
const MAX_DLC_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DLC_ITEMS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlcItem {
    pub app_id: String,
    pub name: String,
    pub header_image_url: Option<String>,
    pub release_date_secs: Option<u64>,
    pub is_free: bool,
    pub price_text: Option<String>,
    pub discount_percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DlcCacheFile {
    schema: u32,
    fetched_at_secs: u64,
    items: Vec<DlcItem>,
}
impl Document for DlcCacheFile {
    fn schema(&self) -> u32 {
        self.schema
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DlcCacheLookup {
    Fresh {
        fetched_at_secs: u64,
        items: Vec<DlcItem>,
    },
    Stale {
        fetched_at_secs: u64,
        items: Vec<DlcItem>,
    },
    Missing,
}

fn valid_app_id(app_id: &str) -> bool {
    !app_id.is_empty()
        && app_id.bytes().all(|b| b.is_ascii_digit())
        && app_id.parse::<u32>().is_ok_and(|n| n > 0)
}

fn cache_path(data_root: &Path, app_id: &str) -> Result<PathBuf, CoreError> {
    if !valid_app_id(app_id) {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Invalid Steam app ID",
            false,
        ));
    }
    Ok(data_root
        .join("cache")
        .join("dlc")
        .join(format!("{app_id}.json")))
}

fn allowed_dlc_image_url(raw: &str) -> Option<String> {
    crate::news::normalize_news_image_url(raw)
}

fn format_price(currency: &str, final_cents: u64) -> String {
    let major = final_cents / 100;
    let minor = final_cents % 100;
    let amount = if minor == 0 {
        format!("{major}")
    } else {
        format!("{major}.{minor:02}")
    };
    match currency {
        "CNY" => format!("¥{amount}"),
        "USD" => format!("${amount}"),
        "EUR" => format!("€{amount}"),
        "GBP" => format!("£{amount}"),
        "JPY" => format!("¥{major}"),
        "HKD" => format!("HK${amount}"),
        "TWD" => format!("NT${amount}"),
        other if !other.is_empty() => format!("{other} {amount}"),
        _ => amount,
    }
}

pub fn parse_steam_dlc_for_app(bytes: &[u8]) -> Result<Vec<DlcItem>, CoreError> {
    if bytes.len() > MAX_DLC_RESPONSE_BYTES {
        return Err(CoreError::new(
            ErrorCode::Corrupt,
            "Steam DLC response is too large",
            false,
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Invalid Steam DLC response", false))?;
    let Some(list) = value.get("dlc").and_then(|v| v.as_array()) else {
        if value.get("status").and_then(|v| v.as_u64()) == Some(1) {
            return Ok(Vec::new());
        }
        return Err(CoreError::new(
            ErrorCode::Corrupt,
            "Invalid Steam DLC response",
            false,
        ));
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(list.len().min(MAX_DLC_ITEMS));
    for entry in list.iter().take(MAX_DLC_ITEMS) {
        let Some(id_num) = entry
            .get("id")
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0 && *n <= u32::MAX as u64)
        else {
            continue;
        };
        let app_id = id_num.to_string();
        if !seen.insert(app_id.clone()) {
            continue;
        }
        let Some(name) = entry
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let header_image_url = entry
            .get("header_image")
            .and_then(|v| v.as_str())
            .and_then(allowed_dlc_image_url);
        let release_date_secs = entry.pointer("/release_date/steam").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                .filter(|n| *n > 0)
        });
        let (is_free, price_text, discount_percent) =
            if let Some(po) = entry.get("price_overview").and_then(|v| v.as_object()) {
                let final_cents = po.get("final").and_then(|v| v.as_u64()).unwrap_or(0);
                let discount = po
                    .get("discount_percent")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    .min(100) as u8;
                let currency = po.get("currency").and_then(|v| v.as_str()).unwrap_or("");
                if final_cents == 0 {
                    (true, Some("免费".to_owned()), discount)
                } else {
                    (false, Some(format_price(currency, final_cents)), discount)
                }
            } else {
                (true, Some("免费".to_owned()), 0)
            };
        out.push(DlcItem {
            app_id,
            name: name.to_owned(),
            header_image_url,
            release_date_secs,
            is_free,
            price_text,
            discount_percent,
        });
    }
    Ok(out)
}

pub fn load_cached_dlc(
    fs: &dyn StorageFs,
    data_root: &Path,
    app_id: &str,
    now_secs: u64,
) -> Result<DlcCacheLookup, CoreError> {
    let path = cache_path(data_root, app_id)?;
    let loaded = match storage_io::load_document::<DlcCacheFile>(fs, &path, 1) {
        Ok(value) => value,
        Err(err) if err.code == ErrorCode::Corrupt => return Ok(DlcCacheLookup::Missing),
        Err(err) => return Err(err),
    };
    match loaded {
        LoadedDocument::Missing => Ok(DlcCacheLookup::Missing),
        LoadedDocument::Loaded { value, .. } => {
            if now_secs >= value.fetched_at_secs
                && now_secs.saturating_sub(value.fetched_at_secs) < DLC_TTL_SECS
            {
                Ok(DlcCacheLookup::Fresh {
                    fetched_at_secs: value.fetched_at_secs,
                    items: value.items,
                })
            } else {
                Ok(DlcCacheLookup::Stale {
                    fetched_at_secs: value.fetched_at_secs,
                    items: value.items,
                })
            }
        }
    }
}

pub fn save_cached_dlc(
    fs: &dyn StorageFs,
    data_root: &Path,
    app_id: &str,
    fetched_at_secs: u64,
    items: &[DlcItem],
) -> Result<(), CoreError> {
    let path = cache_path(data_root, app_id)?;
    let doc = DlcCacheFile {
        schema: 1,
        fetched_at_secs,
        items: items.to_vec(),
    };
    storage_io::save_document(fs, &path, &doc)
}

pub fn parse_installed_dlc_app_ids(acf_text: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let (doc, _) = vdf::parse_lenient(acf_text);
    let Some(app) = doc.get("appstate") else {
        return ids;
    };
    for section in ["installeddepots", "stageddepots"] {
        if let Some(depots) = app.get(section).and_then(|v| v.object()) {
            for depot in depots.values() {
                if let Some(dlc_id) = depot.string("dlcappid").filter(|v| valid_app_id(v)) {
                    ids.insert(dlc_id.to_owned());
                }
            }
        }
    }
    ids
}

pub fn scan_installed_dlc_ids(
    fs: &dyn StorageFs,
    steam_root: &Path,
    app_id: &str,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if !valid_app_id(app_id) {
        return out;
    }
    let mut roots = vec![steam_root.to_path_buf()];
    let lib_vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(bytes) = fs.read_limited(&lib_vdf, 2 * 1024 * 1024) {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let (doc, _) = vdf::parse_lenient(text);
            if let Some(libs) = doc.get("libraryfolders").and_then(|v| v.object()) {
                for (key, v) in libs {
                    if key.bytes().all(|b| b.is_ascii_digit()) {
                        if let Some(path) = v.text().or_else(|| v.string("path")) {
                            let candidate = PathBuf::from(path);
                            if !roots.contains(&candidate) {
                                roots.push(candidate);
                            }
                        }
                    }
                }
            }
        }
    }
    let filename = format!("appmanifest_{app_id}.acf");
    for root in roots {
        let acf_path = root.join("steamapps").join(&filename);
        if let Ok(bytes) = fs.read_limited(&acf_path, 4 * 1024 * 1024) {
            if let Ok(text) = std::str::from_utf8(&bytes) {
                out.extend(parse_installed_dlc_app_ids(text));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dlc_for_app_prices_dates_and_filters_unsafe_images() {
        let raw = br#"{
            "status": 1,
            "appid": "1091500",
            "dlc": [
                {
                    "id": 2138330,
                    "name": "Cyberpunk 2077: Phantom Liberty",
                    "header_image": "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/2138330/header_schinese.jpg",
                    "price_overview": {"currency": "CNY", "initial": 14900, "final": 8940, "discount_percent": 40},
                    "release_date": {"steam": "1695683076"}
                },
                {
                    "id": 2060310,
                    "name": "REDmod",
                    "header_image": "http://evil.test/bad.jpg",
                    "release_date": {"steam": 1662422400}
                }
            ]
        }"#;
        let items = parse_steam_dlc_for_app(raw).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].app_id, "2138330");
        assert!(!items[0].is_free);
        assert_eq!(items[0].price_text.as_deref(), Some("¥89.40"));
        assert_eq!(items[0].discount_percent, 40);
        assert_eq!(items[0].release_date_secs, Some(1695683076));
        assert!(items[0].header_image_url.is_some());

        assert_eq!(items[1].app_id, "2060310");
        assert!(items[1].is_free);
        assert_eq!(items[1].price_text.as_deref(), Some("免费"));
        assert!(items[1].header_image_url.is_none());
    }

    #[test]
    fn parses_installed_dlc_app_ids_from_steam_appmanifest() {
        let acf = r#"
        "AppState"
        {
            "appid" "1158310"
            "name" "Crusader Kings III"
            "InstalledDepots"
            {
                "1158311" { "manifest" "1" "size" "100" }
                "1296730" { "manifest" "2" "size" "200" "dlcappid" "1296730" }
                "1296731" { "manifest" "3" "size" "300" "dlcappid" "1296731" }
            }
        }
        "#;
        let ids = parse_installed_dlc_app_ids(acf);
        assert_eq!(
            ids,
            BTreeSet::from(["1296730".to_owned(), "1296731".to_owned()])
        );
    }
}
