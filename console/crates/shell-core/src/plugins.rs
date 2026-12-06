//! Built-in plugin contracts and media selection helpers.
use crate::{ports::StorageFs, storage_io::Document};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    #[serde(rename = "artwork_4k")]
    Artwork4k,
    #[serde(rename = "trailer_4k")]
    Trailer4k,
    ThemeBgm,
    MediaLauncher,
    MediaWeb,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub capabilities: Vec<PluginCapability>,
    pub requires_api_key: bool,
    pub accent_color: Option<String>,
    pub icon: Option<String>,
    pub category: Option<String>,
    pub order: Option<u32>,
}
impl PluginManifest {
    pub fn initial_config(&self) -> PluginConfigEntry {
        PluginConfigEntry {
            enabled: self.capabilities.iter().any(|c| {
                matches!(
                    c,
                    PluginCapability::MediaLauncher | PluginCapability::MediaWeb
                )
            }),
            ..Default::default()
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginConfigEntry {
    pub enabled: bool,
    pub binary_path: Option<String>,
    pub service_url: Option<String>,
    pub last_opened_at: Option<String>,
    pub last_error: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginStateDoc {
    pub schema: u32,
    pub entries: BTreeMap<String, PluginConfigEntry>,
}
impl Default for PluginStateDoc {
    fn default() -> Self {
        Self {
            schema: 1,
            entries: BTreeMap::new(),
        }
    }
}
impl Document for PluginStateDoc {
    fn schema(&self) -> u32 {
        self.schema
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub capabilities: Vec<PluginCapability>,
    pub enabled: bool,
    pub available: bool,
    pub availability_reason: Option<String>,
    pub requires_api_key: bool,
    pub has_api_key: bool,
    pub api_key_mask: Option<String>,
    pub binary_path: Option<String>,
    pub resolved_binary_path: Option<String>,
    pub service_url: Option<String>,
    pub last_opened_at: Option<String>,
    pub accent_color: Option<String>,
    pub icon: Option<String>,
    pub category: Option<String>,
    pub order: Option<u32>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaLaunchPhase {
    #[default]
    Idle,
    Launching,
    Running,
    Unresponsive,
    Exited,
    NotFound,
    Crashed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaLaunchSnapshot {
    pub phase: MediaLaunchPhase,
    pub plugin_id: Option<String>,
    pub spawned_by_us: bool,
    pub exit_code: Option<u32>,
}

pub fn discover_manifests(fs: &dyn StorageFs, dirs: &[PathBuf]) -> Vec<PluginManifest> {
    let mut manifests = BTreeMap::new();
    for dir in dirs {
        let mut cursor = None;
        while let Ok(page) = fs.list_dir(dir, cursor.as_deref(), 256) {
            for entry in page.entries.into_iter().filter(|e| e.is_dir) {
                if let Ok(bytes) = fs.read_limited(&entry.path.join("plugin.json"), 64 * 1024) {
                    if let Ok(manifest) = serde_json::from_slice::<PluginManifest>(&bytes) {
                        if !manifest.id.is_empty()
                            && manifest
                                .id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                        {
                            manifests.insert(manifest.id.clone(), manifest);
                        }
                    }
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    manifests.into_values().collect()
}
pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<_> = secret.chars().collect();
    if chars.len() < 4 {
        "****".into()
    } else {
        format!(
            "****{}",
            chars[chars.len() - 4..].iter().collect::<String>()
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaMagic {
    Image,
    Mp4,
    Mp3,
}
pub fn validate_media_magic(bytes: &[u8], expected: MediaMagic) -> Option<&'static str> {
    match expected {
        MediaMagic::Image if bytes.starts_with(&[0xff, 0xd8, 0xff]) => Some("jpg"),
        MediaMagic::Image if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some("png"),
        MediaMagic::Image
            if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" =>
        {
            Some("webp")
        }
        MediaMagic::Mp4
            if bytes.len() >= 12
                && &bytes[4..8] == b"ftyp"
                && u32::from_be_bytes(bytes[..4].try_into().ok()?) >= 12 =>
        {
            Some("mp4")
        }
        MediaMagic::Mp3
            if bytes.starts_with(b"ID3")
                || (bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0) =>
        {
            Some("mp3")
        }
        _ => None,
    }
}
fn https_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains(['@', ':', '\\']) {
        return None;
    }
    Some(authority)
}
fn kh_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("downloads.khinsider.com")
        || [".vgmsite.com", ".vgmdownloads.com"]
            .iter()
            .any(|s| host.to_ascii_lowercase().ends_with(s) && host.len() > s.len())
}
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + IHDR chunk (4 len + 4 "IHDR" + 4 width + 4 height)
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // WEBP: RIFF....WEBP + VP8 / VP8L / VP8X
    if bytes.len() >= 30 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8 " if bytes[23..26] == [0x9d, 0x01, 0x2a] => {
                let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff);
                let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff);
                return (w > 0 && h > 0).then_some((w, h));
            }
            b"VP8L" if bytes[20] == 0x2f => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let w = (bits & 0x3fff) + 1;
                let h = ((bits >> 14) & 0x3fff) + 1;
                return Some((w, h));
            }
            b"VP8X" => {
                let w = 1
                    + (u32::from(bytes[24])
                        | (u32::from(bytes[25]) << 8)
                        | (u32::from(bytes[26]) << 16));
                let h = 1
                    + (u32::from(bytes[27])
                        | (u32::from(bytes[28]) << 8)
                        | (u32::from(bytes[29]) << 16));
                return Some((w, h));
            }
            _ => return None,
        }
    }
    // JPEG: SOI (FF D8) followed by markers until SOF0..SOF15
    if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let mut i = 2usize;
        while i + 1 < bytes.len() {
            while i < bytes.len() && bytes[i] != 0xff {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == 0xff {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
            if len < 2 || i + len > bytes.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
            );
            if is_sof && len >= 7 {
                let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
                let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += len;
        }
    }
    None
}

pub fn is_valid_portrait_cover(bytes: &[u8]) -> bool {
    let Some((width, height)) = image_dimensions(bytes) else {
        return false;
    };
    height > width && width > 0 && (60..=72).contains(&(u64::from(width) * 100 / u64::from(height)))
}

pub fn pick_steamgriddb_urls(json_bytes: &[u8], kind: &str, max_count: usize) -> Vec<String> {
    if max_count == 0 {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(json_bytes) else {
        return Vec::new();
    };
    let Some(items) = value.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut ranked: Vec<((i64, u8, u64), String)> = items
        .iter()
        .filter(|v| {
            !v.get("nsfw").and_then(|v| v.as_bool()).unwrap_or(false)
                && !v.get("humor").and_then(|v| v.as_bool()).unwrap_or(false)
                && !v.get("epilepsy").and_then(|v| v.as_bool()).unwrap_or(false)
                && !v
                    .get("mime")
                    .and_then(|v| v.as_str())
                    .is_some_and(|m| m.eq_ignore_ascii_case("image/gif"))
        })
        .filter_map(|v| {
            let url = v.get("url")?.as_str()?;
            let host = https_host(url)?;
            if !["cdn.steamgriddb.com", "cdn2.steamgriddb.com"]
                .iter()
                .any(|h| host.eq_ignore_ascii_case(h))
            {
                return None;
            }
            let width = v.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            let height = v.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            let score = v
                .get("upvotes")
                .and_then(|v| v.as_i64())
                .or_else(|| v.get("score").and_then(|v| v.as_i64()))
                .unwrap_or(0)
                .max(v.get("score").and_then(|v| v.as_i64()).unwrap_or(0));
            let style = v.get("style").and_then(|v| v.as_str()).unwrap_or("");
            let area = width.saturating_mul(height);
            match kind {
                "grids" => {
                    if height == 0 || height <= width {
                        return None;
                    }
                    let ratio = width.saturating_mul(100) / height;
                    if !(60..=72).contains(&ratio) {
                        return None;
                    }
                    let style_rank = match style {
                        "alternate" | "no_logo" | "material" => 2,
                        "white_logo" => 1,
                        _ => 0,
                    };
                    Some(((score, style_rank, area), url.to_owned()))
                }
                "heroes" => {
                    if width <= height || width < 1280 {
                        return None;
                    }
                    let tier: i64 = if width == 3840 && height == 2160 {
                        3
                    } else if (width == 3840 && height == 1240) || (width >= 3840 && height >= 1080)
                    {
                        2
                    } else if (width == 1920 && height == 620) || width >= 1920 {
                        1
                    } else {
                        0
                    };
                    // Primary rank by resolution preference, then votes/score, then pixel area
                    Some((
                        (tier * 1_000_000 + score.clamp(-999_999, 999_999), 0, area),
                        url.to_owned(),
                    ))
                }
                _ => Some(((score, 0, area), url.to_owned())),
            }
        })
        .collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (_, url) in ranked {
        if seen.insert(url.clone()) {
            out.push(url);
            if out.len() >= max_count {
                break;
            }
        }
    }
    out
}

pub fn pick_best_steamgriddb_url(json_bytes: &[u8], prefer_4k: bool) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;
    value
        .get("data")?
        .as_array()?
        .iter()
        .filter(|v| !v.get("nsfw").and_then(|v| v.as_bool()).unwrap_or(false))
        .filter_map(|v| {
            let url = v.get("url")?.as_str()?;
            let host = https_host(url)?;
            if !["cdn.steamgriddb.com", "cdn2.steamgriddb.com"]
                .iter()
                .any(|h| host.eq_ignore_ascii_case(h))
            {
                return None;
            }
            let width = v.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            let height = v.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            Some((
                (
                    prefer_4k && width == 3840 && height == 2160,
                    width.saturating_mul(height),
                ),
                url.to_owned(),
            ))
        })
        .reduce(|best, candidate| {
            if candidate.0 > best.0 {
                candidate
            } else {
                best
            }
        })
        .map(|(_, url)| url)
}
fn anchors(html: &str) -> impl Iterator<Item = (&str, &str)> {
    html.split("<a ").skip(1).filter_map(|part| {
        let (tag, rest) = part.split_once('>')?;
        let href = tag.split("href=").nth(1)?;
        let quote = href.chars().next()?;
        if quote != '\'' && quote != '"' {
            return None;
        }
        let url = href[1..].split(quote).next()?;
        let text = rest.split("</a>").next()?;
        Some((url, text))
    })
}
fn kh_path(url: &str) -> Option<String> {
    if url.starts_with('/') && !url.starts_with("//") && !url.contains('\\') {
        return Some(url.to_owned());
    }
    if kh_host(https_host(url)?) {
        Some(url.to_owned())
    } else {
        None
    }
}
pub fn pick_khinsider_album_path(html: &str, game_title: &str) -> Option<String> {
    let title = game_title.to_lowercase();
    anchors(html)
        .filter_map(|(url, text)| {
            let path = kh_path(url)?;
            if !path.contains("/game-soundtracks/album/") {
                return None;
            }
            Some((text.to_lowercase().contains(&title), path))
        })
        .reduce(|best, candidate| {
            if candidate.0 && !best.0 {
                candidate
            } else {
                best
            }
        })
        .map(|(_, path)| path)
}
pub fn pick_khinsider_track_path(html: &str) -> Option<String> {
    anchors(html)
        .filter_map(|(url, text)| {
            let path = kh_path(url)?;
            if !path.contains("/game-soundtracks/album/")
                || !path.to_ascii_lowercase().contains(".mp3")
            {
                return None;
            }
            let text = text.to_lowercase();
            let score = ["main theme", "main title", "title theme", "opening", "menu"]
                .iter()
                .position(|s| text.contains(s))
                .map_or(0, |i| 5 - i);
            Some((score, path))
        })
        .reduce(|best, candidate| {
            if candidate.0 > best.0 {
                candidate
            } else {
                best
            }
        })
        .map(|(_, path)| path)
}
pub fn extract_khinsider_mp3_url(html: &str) -> Option<String> {
    anchors(html)
        .map(|(url, _)| url)
        .find(|url| {
            url.to_ascii_lowercase()
                .split('?')
                .next()
                .is_some_and(|p| p.ends_with(".mp3"))
                && https_host(url).is_some_and(kh_host)
        })
        .map(str::to_owned)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magic_and_masks() {
        assert_eq!(mask_secret("abc"), "****");
        assert_eq!(mask_secret("abcdef"), "****cdef");
        assert_eq!(
            validate_media_magic(b"\0\0\0\x10ftypisom", MediaMagic::Mp4),
            Some("mp4")
        );
        assert_eq!(
            validate_media_magic(b"ID3abc", MediaMagic::Mp3),
            Some("mp3")
        );
        assert_eq!(
            validate_media_magic(b"\xff\xd8\xff", MediaMagic::Image),
            Some("jpg")
        );
        assert_eq!(validate_media_magic(b"<html>", MediaMagic::Image), None);
    }
    #[test]
    fn selection_and_hosts() {
        let json = br#"{"data":[{"url":"https://cdn.steamgriddb.com/a","width":4000,"height":3000},{"url":"https://cdn2.steamgriddb.com/b","width":3840,"height":2160},{"url":"https://evil.example/c","width":9999,"height":9999}]}"#;
        assert_eq!(
            pick_best_steamgriddb_url(json, true).as_deref(),
            Some("https://cdn2.steamgriddb.com/b")
        );
        assert!(
            extract_khinsider_mp3_url("<a href=\"https://evil.vgmsite.com.evil/a.mp3\">x</a>")
                .is_none()
        );
        assert_eq!(pick_khinsider_track_path("<a href=\"/game-soundtracks/album/a/1.mp3\">song</a><a href=\"/game-soundtracks/album/a/2.mp3\">Main Theme</a>").as_deref(), Some("/game-soundtracks/album/a/2.mp3"));
    }
}

#[cfg(test)]
mod additional_tests {
    use super::*;
    #[test]
    fn image_and_audio_signatures_are_specific() {
        for (bytes, expected) in [
            (b"\x89PNG\r\n\x1a\n".as_slice(), Some("png")),
            (b"RIFFxxxxWEBP".as_slice(), Some("webp")),
            (b"RIFFxxxxWAVE".as_slice(), None),
        ] {
            assert_eq!(validate_media_magic(bytes, MediaMagic::Image), expected);
        }
        assert_eq!(
            validate_media_magic(b"\xff\xfb", MediaMagic::Mp3),
            Some("mp3")
        );
        assert_eq!(
            validate_media_magic(b"\0\0\0\x08ftypisom", MediaMagic::Mp4),
            None
        );
        assert_eq!(validate_media_magic(b"ID3", MediaMagic::Mp4), None);
    }
    #[test]
    fn ranking_rejects_unsafe_and_nsfw_assets() {
        let data = br#"{"data":[{"url":"https://cdn.steamgriddb.com/small","width":100,"height":100},{"url":"https://cdn.steamgriddb.com/large","width":5000,"height":3000},{"url":"https://cdn2.steamgriddb.com/4k","width":3840,"height":2160},{"url":"https://cdn.steamgriddb.com/nsfw","width":9000,"height":9000,"nsfw":true},{"url":"https://cdn.steamgriddb.com.evil/a","width":9999,"height":9999}]}"#;
        assert_eq!(
            pick_best_steamgriddb_url(data, true).as_deref(),
            Some("https://cdn2.steamgriddb.com/4k")
        );
        assert_eq!(
            pick_best_steamgriddb_url(data, false).as_deref(),
            Some("https://cdn.steamgriddb.com/large")
        );
    }
    #[test]
    fn khinsider_prefers_matching_album_and_main_theme_and_checks_hosts() {
        let html = "<a href='/game-soundtracks/album/other'>Other</a><a href='/game-soundtracks/album/game'>Game OST</a><a href='//evil/game-soundtracks/album/game'>Game</a>";
        assert_eq!(
            pick_khinsider_album_path(html, "Game").as_deref(),
            Some("/game-soundtracks/album/game")
        );
        let tracks = "<a href='/game-soundtracks/album/game/a.mp3'>Menu</a><a href='/game-soundtracks/album/game/b.mp3'>Main Theme</a>";
        assert_eq!(
            pick_khinsider_track_path(tracks).as_deref(),
            Some("/game-soundtracks/album/game/b.mp3")
        );
        assert!(extract_khinsider_mp3_url(
            "<a href='https://cdn.vgmsite.com/a.mp3?x=1'>download</a>"
        )
        .is_some());
        assert!(extract_khinsider_mp3_url(
            "<a href='https://cdn.vgmsite.com.evil/a.mp3'>download</a>"
        )
        .is_none());
    }
    #[test]
    fn pick_steamgriddb_urls_enforces_portrait_grids_and_widescreen_heroes() {
        let grids = br#"{"data":[
            {"url":"https://cdn.steamgriddb.com/square","width":1024,"height":1024,"score":99,"style":"alternate"},
            {"url":"https://cdn.steamgriddb.com/wide1","width":920,"height":430,"score":99,"style":"alternate"},
            {"url":"https://cdn.steamgriddb.com/wide2","width":460,"height":215,"score":99,"style":"alternate"},
            {"url":"https://cdn.steamgriddb.com/white","width":600,"height":900,"score":10,"style":"white_logo"},
            {"url":"https://cdn.steamgriddb.com/clean","width":600,"height":900,"score":10,"style":"alternate"},
            {"url":"https://cdn.steamgriddb.com/top","width":600,"height":900,"score":50,"style":"material"},
            {"url":"https://cdn.steamgriddb.com/humor","width":600,"height":900,"score":500,"style":"alternate","humor":true}
        ]}"#;
        let picked = pick_steamgriddb_urls(grids, "grids", 4);
        assert_eq!(
            picked,
            vec![
                "https://cdn.steamgriddb.com/top",
                "https://cdn.steamgriddb.com/clean",
                "https://cdn.steamgriddb.com/white",
            ]
        );
        let heroes = br#"{"data":[
            {"url":"https://cdn.steamgriddb.com/small","width":1000,"height":400,"score":99},
            {"url":"https://cdn.steamgriddb.com/portrait","width":600,"height":900,"score":99},
            {"url":"https://cdn.steamgriddb.com/hd","width":1920,"height":620,"score":80},
            {"url":"https://cdn.steamgriddb.com/4k","width":3840,"height":2160,"score":10},
            {"url":"https://cdn.steamgriddb.com/4k","width":3840,"height":2160,"score":5},
            {"url":"https://cdn.steamgriddb.com/uw","width":3840,"height":1240,"score":30}
        ]}"#;
        let picked_heroes = pick_steamgriddb_urls(heroes, "heroes", 4);
        assert_eq!(
            picked_heroes,
            vec![
                "https://cdn.steamgriddb.com/4k",
                "https://cdn.steamgriddb.com/uw",
                "https://cdn.steamgriddb.com/hd",
            ]
        );
    }
    #[test]
    fn image_dimension_headers_detect_portrait_and_bad_covers() {
        // Minimal PNG header 600x900
        let mut png_portrait = Vec::from(&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..]);
        png_portrait.extend_from_slice(&600u32.to_be_bytes());
        png_portrait.extend_from_slice(&900u32.to_be_bytes());
        assert_eq!(image_dimensions(&png_portrait), Some((600, 900)));
        assert!(is_valid_portrait_cover(&png_portrait));

        // Minimal PNG header 1024x1024 (bad square cover)
        let mut png_square = Vec::from(&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..]);
        png_square.extend_from_slice(&1024u32.to_be_bytes());
        png_square.extend_from_slice(&1024u32.to_be_bytes());
        assert_eq!(image_dimensions(&png_square), Some((1024, 1024)));
        assert!(!is_valid_portrait_cover(&png_square));

        // Minimal JPEG SOF0 header 600x900 (length = 11 bytes including length field)
        let jpg_portrait = [
            0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x03, 0x84, 0x02, 0x58, 0x01, 0x01, 0x11,
            0x00,
        ];
        assert_eq!(image_dimensions(&jpg_portrait), Some((600, 900)));
        assert!(is_valid_portrait_cover(&jpg_portrait));

        // Minimal WEBP VP8X header 460x215 (landscape)
        let mut webp = Vec::from(&b"RIFF\x20\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0"[..]);
        let w = 460u32 - 1;
        let h = 215u32 - 1;
        webp.extend_from_slice(&[w as u8, (w >> 8) as u8, (w >> 16) as u8]);
        webp.extend_from_slice(&[h as u8, (h >> 8) as u8, (h >> 16) as u8]);
        assert_eq!(image_dimensions(&webp), Some((460, 215)));
        assert!(!is_valid_portrait_cover(&webp));
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::*;
    use crate::{
        error::{ErrorCode, PortError},
        ports::*,
    };
    use std::{path::Path, sync::mpsc::SyncSender};
    struct Manifests;
    impl StorageFs for Manifests {
        fn read_limited(&self, path: &Path, _: usize) -> PortResult<Vec<u8>> {
            let id = path
                .parent()
                .and_then(Path::file_name)
                .unwrap()
                .to_string_lossy();
            let name = if path.starts_with("user") {
                "user"
            } else {
                "built-in"
            };
            Ok(format!(r#"{{"id":"{id}","name":"{name}","description":"","version":"1","capabilities":[],"requiresApiKey":false}}"#).into_bytes())
        }
        fn list_dir(
            &self,
            path: &Path,
            cursor: Option<&str>,
            _: usize,
        ) -> PortResult<DirectoryPage> {
            let entries = if cursor.is_none() {
                vec![DirectoryEntry {
                    path: path.join("shared"),
                    is_dir: true,
                }]
            } else {
                vec![DirectoryEntry {
                    path: path.join("../invalid"),
                    is_dir: true,
                }]
            };
            Ok(DirectoryPage {
                path: path.into(),
                parent: None,
                entries,
                next_cursor: cursor.is_none().then(|| "next".into()),
            })
        }
        fn canonicalize(&self, _: &Path) -> PortResult<PathBuf> {
            Err(PortError::new(ErrorCode::Unsupported, "unused", false))
        }
        fn replace_synced_atomic(&self, _: &Path, _: &[u8]) -> PortResult<()> {
            unimplemented!()
        }
        fn rename_same_volume(&self, _: &Path, _: &Path) -> PortResult<()> {
            unimplemented!()
        }
        fn remove_file(&self, _: &Path) -> PortResult<()> {
            unimplemented!()
        }
        fn watch(
            &self,
            _: &[PathBuf],
            _: SyncSender<FileChange>,
        ) -> PortResult<Box<dyn Subscription>> {
            unimplemented!()
        }
        fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
            unimplemented!()
        }
    }
    #[test]
    fn shipped_manifests_parse_with_their_capabilities() {
        for (json, id, capability) in [
            (
                include_str!("../../../plugins/steamgriddb/plugin.json"),
                "steamgriddb",
                PluginCapability::Artwork4k,
            ),
            (
                include_str!("../../../plugins/ytdlp-trailer/plugin.json"),
                "ytdlp-trailer",
                PluginCapability::Trailer4k,
            ),
            (
                include_str!("../../../plugins/theme-bgm/plugin.json"),
                "theme-bgm",
                PluginCapability::ThemeBgm,
            ),
            (
                include_str!("../../../plugins/embyview/plugin.json"),
                "embyview",
                PluginCapability::MediaLauncher,
            ),
            (
                include_str!("../../../plugins/emby-web/plugin.json"),
                "emby-web",
                PluginCapability::MediaWeb,
            ),
        ] {
            let manifest: PluginManifest = serde_json::from_str(json).unwrap();
            assert_eq!(manifest.id, id);
            assert_eq!(manifest.capabilities, vec![capability]);
            assert_eq!(
                manifest.initial_config().enabled,
                matches!(
                    capability,
                    PluginCapability::MediaLauncher | PluginCapability::MediaWeb
                )
            );
        }
    }
    #[test]
    fn later_directories_override_manifests_and_pages_are_read() {
        let items = discover_manifests(&Manifests, &["builtin".into(), "user".into()]);
        assert!(items.iter().any(|m| m.id == "shared" && m.name == "user"));
        assert!(items.iter().any(|m| m.id == "invalid" && m.name == "user"));
        assert_eq!(items.len(), 2);
    }
}
