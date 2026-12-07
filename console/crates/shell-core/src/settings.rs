use crate::{
    error::{CoreError, ErrorCode},
    ports::StorageFs,
    storage_io::{self, Document, LoadedDocument},
};
use serde::{Deserialize, Serialize};
use std::{fmt, path::Path};

fn invalid() -> CoreError {
    CoreError::new(ErrorCode::InvalidArgument, "Invalid settings patch", false)
}

pub fn normalize_app_proxy_url(raw: &str) -> Result<String, CoreError> {
    let raw = raw.trim();
    let value = if !raw.is_empty() && raw.bytes().all(|c| c.is_ascii_digit()) {
        format!("http://127.0.0.1:{raw}")
    } else if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let url = url::Url::parse(&value).map_err(|_| invalid())?;
    // Require an explicit nonzero port, including ports that URL normalization removes.
    let authority = value.split_once("://").ok_or_else(invalid)?.1;
    if authority.contains(['/', '?', '#', '@'])
        || !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || authority
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .is_none_or(|p| p == 0)
    {
        return Err(invalid());
    }
    let port = authority
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .ok_or_else(invalid)?;
    Ok(format!(
        "{}://{}:{}",
        url.scheme(),
        url.host_str().ok_or_else(invalid)?,
        port
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Preferences {
    pub app_proxy_mode: String,
    pub app_proxy_url: Option<String>,
    pub language: String,
    pub preset: String,
    pub motion: String,
    pub focus_sweep: bool,
    pub particles: bool,
    pub trailer_autoplay: bool,
    pub trailer_delay: f32,
    pub immersive_ui: bool,
    pub trailer_audio: bool,
    pub sound: bool,
    pub volume: u8,
    pub trophy_summary: bool,
    pub trophy_layout: String,
    pub show_hidden: bool,
    pub lib_cols: u8,
    pub cover_aspect: String,
    pub lib_titles: bool,
    pub home_count: u8,
    pub home_sort: String,
    pub specs: bool,
    pub home_bg: String,
    pub slide_interval: u16,
    pub dynamic_color: bool,
    pub platinum_celebrate: bool,
    pub home_info: bool,
    pub night: bool,
    pub night_window: String,
    pub safe_area: u8,
    pub vibration: bool,
    pub notify_trophy: bool,
    pub notify_download: bool,
    pub notify_battery: bool,
    pub notify_update: bool,
    pub dnd: bool,
    pub text_size: String,
    pub high_contrast: bool,
    pub mono_audio: bool,
    pub power_default: String,
    pub auto_sleep: u16,
    pub perf_overlay: String,
    pub home_wallpaper_ids: Vec<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            app_proxy_mode: "system".into(),
            app_proxy_url: None,
            language: "zh-CN".into(),
            preset: "ps5".into(),
            motion: "soft".into(),
            focus_sweep: true,
            particles: true,
            trailer_autoplay: true,
            trailer_delay: 2.5,
            immersive_ui: true,
            trailer_audio: true,
            sound: true,
            volume: 70,
            trophy_summary: true,
            trophy_layout: "vertical".into(),
            show_hidden: false,
            lib_cols: 6,
            cover_aspect: "square".into(),
            lib_titles: false,
            home_count: 12,
            home_sort: "recent".into(),
            specs: false,
            home_bg: "trailer".into(),
            slide_interval: 8,
            dynamic_color: true,
            platinum_celebrate: true,
            home_info: true,
            night: false,
            night_window: "off".into(),
            safe_area: 100,
            vibration: true,
            notify_trophy: true,
            notify_download: true,
            notify_battery: true,
            notify_update: false,
            dnd: false,
            text_size: "normal".into(),
            high_contrast: false,
            mono_audio: false,
            power_default: "sleep".into(),
            auto_sleep: 60,
            perf_overlay: "off".into(),
            home_wallpaper_ids: vec![],
        }
    }
}
impl Preferences {
    fn valid(&self) -> bool {
        ["system", "custom", "direct"].contains(&self.app_proxy_mode.as_str())
            && self
                .app_proxy_url
                .as_ref()
                .is_none_or(|url| normalize_app_proxy_url(url).is_ok())
            && !self.language.trim().is_empty()
            && ["ps5", "midnight", "ember"].contains(&self.preset.as_str())
            && ["soft", "brisk", "reduced"].contains(&self.motion.as_str())
            && ["vertical", "horizontal"].contains(&self.trophy_layout.as_str())
            && ["square", "portrait"].contains(&self.cover_aspect.as_str())
            && ["recent", "name"].contains(&self.home_sort.as_str())
            && ["trailer", "slideshow", "static"].contains(&self.home_bg.as_str())
            && ["off", "22-7", "23-8"].contains(&self.night_window.as_str())
            && ["normal", "large", "xlarge"].contains(&self.text_size.as_str())
            && ["sleep", "off"].contains(&self.power_default.as_str())
            && ["off", "fps", "standard", "detail"].contains(&self.perf_overlay.as_str())
            && self.volume <= 100
            && self.trailer_delay.is_finite()
            && (1.0..=6.0).contains(&self.trailer_delay)
            && (5..=8).contains(&self.lib_cols)
            && [5, 9, 12, 16].contains(&self.home_count)
            && (4..=20).contains(&self.slide_interval)
            && (90..=100).contains(&self.safe_area)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlatformSources {
    pub steam: bool,
    pub epic: bool,
    pub xbox: bool,
    pub local: bool,
}
impl Default for PlatformSources {
    fn default() -> Self {
        Self {
            steam: true,
            epic: false,
            xbox: false,
            local: true,
        }
    }
}
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Credentials {
    pub steam_api_key: Option<String>,
    pub steam_id64: Option<String>,
}
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field(
                "steam_api_key",
                &self.steam_api_key.as_ref().map(|_| "[redacted]"),
            )
            .field("steam_id64", &self.steam_id64)
            .finish()
    }
}
pub const MAX_BOOT_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
pub const MAX_BOOT_VIDEO_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BootMediaConfig {
    pub mode: String,
    pub file: Option<String>,
    pub mime: Option<String>,
    pub name: Option<String>,
}

impl Default for BootMediaConfig {
    fn default() -> Self {
        Self {
            mode: "builtin".into(),
            file: None,
            mime: None,
            name: None,
        }
    }
}

impl BootMediaConfig {
    pub fn media_kind(&self) -> Option<&'static str> {
        match self.mime.as_deref() {
            Some("video/mp4" | "video/webm") => Some("video"),
            Some("image/png" | "image/jpeg" | "image/webp") => Some("image"),
            _ => None,
        }
    }

    pub fn valid(&self) -> bool {
        if !matches!(self.mode.as_str(), "builtin" | "video" | "image") {
            return false;
        }
        let file_ok = self.file.as_deref().is_none_or(valid_boot_filename);
        let mime_ok = self.mime.as_deref().is_none_or(|m| {
            matches!(
                m,
                "video/mp4" | "video/webm" | "image/png" | "image/jpeg" | "image/webp"
            )
        });
        if !file_ok || !mime_ok || (self.file.is_some() != self.mime.is_some()) {
            return false;
        }
        match self.mode.as_str() {
            "builtin" => true,
            "video" => self.file.is_some() && self.media_kind() == Some("video"),
            "image" => self.file.is_some() && self.media_kind() == Some("image"),
            _ => false,
        }
    }
}

pub fn valid_boot_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Detect and validate boot media bytes against expected kind ("video" or "image") and extension.
/// Returns `(canonical_extension, mime_type)`.
pub fn detect_boot_media(
    expected_kind: &str,
    extension: &str,
    header: &[u8],
) -> Result<(&'static str, &'static str), CoreError> {
    let ext = extension.to_ascii_lowercase();
    match expected_kind {
        "video" => match ext.as_str() {
            "mp4" => {
                if header.len() >= 12 && &header[4..8] == b"ftyp" {
                    Ok(("mp4", "video/mp4"))
                } else {
                    Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "所选 MP4 文件头无效或已损坏，无法作为启动视频",
                        false,
                    ))
                }
            }
            "webm" => {
                if header.len() >= 4 && header[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
                    Ok(("webm", "video/webm"))
                } else {
                    Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "所选 WebM 文件头无效或已损坏，无法作为启动视频",
                        false,
                    ))
                }
            }
            _ => Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "仅支持 MP4 或 WebM 格式的启动视频",
                false,
            )),
        },
        "image" => match ext.as_str() {
            "png" => {
                if header.len() >= 8
                    && header[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
                {
                    Ok(("png", "image/png"))
                } else {
                    Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "所选 PNG 图片无效或已损坏",
                        false,
                    ))
                }
            }
            "jpg" | "jpeg" => {
                if header.len() >= 3 && header[..3] == [0xFF, 0xD8, 0xFF] {
                    Ok(("jpg", "image/jpeg"))
                } else {
                    Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "所选 JPEG 图片无效或已损坏",
                        false,
                    ))
                }
            }
            "webp" => {
                if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
                    Ok(("webp", "image/webp"))
                } else {
                    Err(CoreError::new(
                        ErrorCode::Corrupt,
                        "所选 WebP 图片无效或已损坏",
                        false,
                    ))
                }
            }
            _ => Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "仅支持 PNG、JPG 或 WebP 格式的启动图片",
                false,
            )),
        },
        _ => Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "无效的启动素材类型",
            false,
        )),
    }
}

pub fn sanitize_boot_media_name(raw: Option<&str>, fallback: &str) -> String {
    let cleaned: String = raw
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(120)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StoredSettings {
    pub schema: u32,
    pub setup_complete: bool,
    pub enable_sdl_gamepad: bool,
    pub auto_sync_owned_steam: bool,
    pub auto_start_steam: bool,
    pub preferences: Preferences,
    pub platform_sources: PlatformSources,
    pub credentials: Credentials,
    pub boot_media: BootMediaConfig,
}
impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            schema: 1,
            setup_complete: false,
            enable_sdl_gamepad: true,
            auto_sync_owned_steam: false,
            auto_start_steam: true,
            preferences: Preferences::default(),
            platform_sources: PlatformSources::default(),
            credentials: Credentials::default(),
            boot_media: BootMediaConfig::default(),
        }
    }
}
impl Document for StoredSettings {
    fn schema(&self) -> u32 {
        self.schema
    }
}
#[derive(Clone, Default)]
pub enum SecretChange {
    #[default]
    Keep,
    Set(String),
    Clear,
}
impl fmt::Debug for SecretChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Keep => "Keep",
            Self::Set(_) => "Set([redacted])",
            Self::Clear => "Clear",
        })
    }
}
#[derive(Debug, Clone, Default)]
pub struct SettingsPatch {
    pub setup_complete: Option<bool>,
    pub enable_sdl_gamepad: Option<bool>,
    pub auto_sync_owned_steam: Option<bool>,
    pub auto_start_steam: Option<bool>,
    pub preferences: serde_json::Map<String, serde_json::Value>,
    pub platform_sources: Option<PlatformSources>,
    pub steam_api_key: SecretChange,
    pub steam_id64: Option<Option<String>>,
    pub boot_mode: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub setup_complete: bool,
    pub enable_sdl_gamepad: bool,
    pub auto_sync_owned_steam: bool,
    pub auto_start_steam: bool,
    pub preferences: Preferences,
    pub platform_sources: PlatformSources,
    pub steam_key_configured: bool,
    pub steam_key_suffix: Option<String>,
    pub steam_id64: Option<String>,
    pub boot_media: BootMediaConfig,
}
pub fn settings_view(value: &StoredSettings) -> SettingsView {
    let key = value
        .credentials
        .steam_api_key
        .as_deref()
        .filter(|s| !s.is_empty());
    SettingsView {
        setup_complete: value.setup_complete,
        enable_sdl_gamepad: value.enable_sdl_gamepad,
        auto_sync_owned_steam: value.auto_sync_owned_steam,
        auto_start_steam: value.auto_start_steam,
        preferences: value.preferences.clone(),
        platform_sources: value.platform_sources.clone(),
        steam_key_configured: key.is_some(),
        steam_key_suffix: key.map(|s| {
            if s.chars().count() <= 4 {
                return "****".into();
            }
            let suffix: String = s
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("****{suffix}")
        }),
        steam_id64: value.credentials.steam_id64.clone(),
        boot_media: value.boot_media.clone(),
    }
}
pub fn load_settings(
    fs: &dyn StorageFs,
    path: &Path,
) -> Result<LoadedDocument<StoredSettings>, CoreError> {
    storage_io::load_document(fs, path, 1)
}
pub fn validate_patch(
    settings: &StoredSettings,
    patch: &SettingsPatch,
) -> Result<StoredSettings, CoreError> {
    let mut next = settings.clone();
    let mut value = serde_json::to_value(&next.preferences).map_err(|_| invalid())?;
    let object = value.as_object_mut().ok_or_else(invalid)?;
    for (key, value) in &patch.preferences {
        if !object.contains_key(key) {
            return Err(invalid());
        }
        object.insert(key.clone(), value.clone());
    }
    next.preferences = serde_json::from_value(value).map_err(|_| invalid())?;
    if let Some(url) = &next.preferences.app_proxy_url {
        next.preferences.app_proxy_url = Some(normalize_app_proxy_url(url)?);
    }
    if !next.preferences.valid() {
        return Err(invalid());
    }
    if let Some(v) = patch.setup_complete {
        next.setup_complete = v;
    }
    if let Some(v) = patch.enable_sdl_gamepad {
        next.enable_sdl_gamepad = v;
    }
    if let Some(v) = patch.auto_sync_owned_steam {
        next.auto_sync_owned_steam = v;
    }
    if let Some(v) = patch.auto_start_steam {
        next.auto_start_steam = v;
    }
    if let Some(v) = &patch.platform_sources {
        next.platform_sources = v.clone();
    }
    match &patch.steam_api_key {
        SecretChange::Keep => (),
        SecretChange::Set(key) if !key.is_empty() => {
            next.credentials.steam_api_key = Some(key.clone())
        }
        SecretChange::Clear => next.credentials.steam_api_key = None,
        _ => return Err(invalid()),
    }
    if let Some(id) = &patch.steam_id64 {
        if let Some(id) = id {
            if id.len() != 17 || !id.bytes().all(|c| c.is_ascii_digit()) {
                return Err(invalid());
            }
        }
        next.credentials.steam_id64 = id.clone();
    }
    if let Some(mode) = &patch.boot_mode {
        next.boot_media.mode = mode.clone();
    }
    if !next.boot_media.valid() {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "请先导入对应格式的启动素材再切换模式",
            false,
        ));
    }
    Ok(next)
}
/// Persist the candidate before replacing the caller's in-memory snapshot.
pub fn apply_patch(
    fs: &dyn StorageFs,
    path: &Path,
    settings: &mut StoredSettings,
    patch: &SettingsPatch,
) -> Result<SettingsView, CoreError> {
    let next = validate_patch(settings, patch)?;
    storage_io::save_document(fs, path, &next)?;
    *settings = next;
    Ok(settings_view(settings))
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    #[test]
    fn normalizes_and_rejects_proxy_addresses() {
        for (raw, expected) in [
            ("7890", "http://127.0.0.1:7890"),
            ("127.0.0.1:7897", "http://127.0.0.1:7897"),
            ("http://example.com:80", "http://example.com:80"),
            ("socks5://localhost:1080", "socks5://localhost:1080"),
        ] {
            assert_eq!(normalize_app_proxy_url(raw).unwrap(), expected);
        }
        for raw in [
            "",
            "0",
            "65536",
            "http://host",
            "http://host:123/path",
            "socks4://host:10",
            "host:80?x=1",
            "http://user@host:80",
        ] {
            assert!(normalize_app_proxy_url(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn legacy_settings_without_boot_media_deserialize_to_builtin() {
        let legacy_json = r#"{"schema":1,"setupComplete":true,"preferences":{"preset":"ps5"}}"#;
        let parsed: StoredSettings = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.boot_media, BootMediaConfig::default());
        assert_eq!(parsed.boot_media.mode, "builtin");
        assert!(parsed.boot_media.valid());
    }

    #[test]
    fn boot_media_magic_detection_and_mode_validation() {
        assert_eq!(
            detect_boot_media("video", "mp4", b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00").unwrap(),
            ("mp4", "video/mp4")
        );
        assert_eq!(
            detect_boot_media("video", "webm", &[0x1A, 0x45, 0xDF, 0xA3, 0x01]).unwrap(),
            ("webm", "video/webm")
        );
        assert_eq!(
            detect_boot_media("image", "png", b"\x89PNG\r\n\x1a\n\x00\x00").unwrap(),
            ("png", "image/png")
        );
        assert_eq!(
            detect_boot_media("image", "jpeg", &[0xFF, 0xD8, 0xFF, 0xE0]).unwrap(),
            ("jpg", "image/jpeg")
        );
        assert_eq!(
            detect_boot_media("image", "webp", b"RIFF\x24\x00\x00\x00WEBP").unwrap(),
            ("webp", "image/webp")
        );
        assert!(detect_boot_media("video", "mp4", b"not-a-video-file").is_err());
        assert!(detect_boot_media("video", "avi", b"RIFF0000AVI ").is_err());
        assert!(detect_boot_media("image", "png", b"not-a-png").is_err());
        assert!(detect_boot_media("image", "bmp", b"BM123456").is_err());

        let base = StoredSettings::default();
        let bad_switch = SettingsPatch {
            boot_mode: Some("video".into()),
            ..Default::default()
        };
        assert!(validate_patch(&base, &bad_switch).is_err());

        let mut with_video = base.clone();
        with_video.boot_media = BootMediaConfig {
            mode: "builtin".into(),
            file: Some("boot-abc.mp4".into()),
            mime: Some("video/mp4".into()),
            name: Some("intro.mp4".into()),
        };
        let ok_switch = SettingsPatch {
            boot_mode: Some("video".into()),
            ..Default::default()
        };
        assert_eq!(
            validate_patch(&with_video, &ok_switch)
                .unwrap()
                .boot_media
                .mode,
            "video"
        );
        let mismatch = SettingsPatch {
            boot_mode: Some("image".into()),
            ..Default::default()
        };
        assert!(validate_patch(&with_video, &mismatch).is_err());
    }
}
