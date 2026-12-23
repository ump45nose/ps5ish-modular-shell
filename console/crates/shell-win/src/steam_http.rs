//! Official Steam HTTPS requests. Credentials and URLs are never copied into errors.
use reqwest::{redirect::Policy, Client, RequestBuilder, Url};
use sha2::{Digest, Sha256};
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{
        AssetDescriptor, AssetKind, PortFuture, PortResult, SteamApi, SteamCredentials, StorageFs,
    },
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const ICON_LIMIT: usize = 2 * 1024 * 1024;
const NEWS_LIMIT: usize = 4 * 1024 * 1024;
const NEWS_TIMEOUT: Duration = Duration::from_secs(12);

pub struct SteamHttpClient {
    client: Mutex<(ProxyConfig, Client)>,
    storage: Arc<dyn StorageFs>,
    data_root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyConfig(pub Option<String>);

struct AppProxyOverride {
    mode: String,
    url: Option<String>,
}
static APP_PROXY: RwLock<AppProxyOverride> = RwLock::new(AppProxyOverride {
    mode: String::new(),
    url: None,
});
pub fn set_app_proxy(mode: &str, url: Option<&str>) {
    *APP_PROXY.write().expect("proxy lock poisoned") = AppProxyOverride {
        mode: mode.to_owned(),
        url: url.map(str::to_owned),
    };
}
pub fn effective_proxy() -> PortResult<ProxyConfig> {
    let config = APP_PROXY.read().expect("proxy lock poisoned");
    match config.mode.as_str() {
        "direct" => Ok(ProxyConfig(None)),
        "custom" => Ok(ProxyConfig(config.url.clone())),
        _ => {
            drop(config);
            system_proxy()
        }
    }
}

fn proxy_config(enabled: bool, server: &str) -> PortResult<ProxyConfig> {
    if !enabled {
        return Ok(ProxyConfig(None));
    }
    let server = server
        .split(';')
        .find_map(|part| {
            let part = part.trim();
            match part.split_once('=') {
                Some((scheme, address)) if scheme.trim().eq_ignore_ascii_case("https") => {
                    Some(address.trim())
                }
                Some(_) => None,
                None if !part.is_empty() => Some(part),
                None => None,
            }
        })
        .ok_or_else(|| {
            error(
                ErrorCode::InvalidArgument,
                "Invalid system proxy configuration",
                false,
            )
        })?;
    let value = if server.contains("://") {
        server.to_string()
    } else {
        format!("http://{server}")
    };
    let url = Url::parse(&value).map_err(|_| {
        error(
            ErrorCode::InvalidArgument,
            "Invalid system proxy configuration",
            false,
        )
    })?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Invalid system proxy configuration",
            false,
        ));
    }
    Ok(ProxyConfig(Some(value)))
}
pub(crate) fn system_proxy() -> PortResult<ProxyConfig> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .map_err(|_| error(ErrorCode::Io, "Cannot read system proxy settings", true))?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    let server: String = key.get_value("ProxyServer").unwrap_or_default();
    proxy_config(enabled != 0, &server)
}
fn build_client(config: &ProxyConfig) -> PortResult<Client> {
    let mut builder = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .no_proxy();
    if let Some(proxy) = &config.0 {
        builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| {
            error(
                ErrorCode::InvalidArgument,
                "Invalid system proxy configuration",
                false,
            )
        })?);
    }
    builder.build().map_err(|_| {
        error(
            ErrorCode::Network,
            "Cannot initialize Steam HTTP client",
            false,
        )
    })
}

/// Return an existing, contained icon descriptor without performing network I/O.
pub fn cached_trophy_icon(
    storage: &dyn StorageFs,
    root: &std::path::Path,
    value: &str,
) -> PortResult<Option<AssetDescriptor>> {
    let url = icon_url(value)?;
    let hex: String = Sha256::digest(url.as_str().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let directory = root.join("cache").join("trophy_icons");
    for (extension, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("webp", "image/webp"),
    ] {
        let path = directory.join(format!("{hex}.{extension}"));
        if !path.is_file() {
            continue;
        }
        let canonical_root = storage.canonicalize(root)?;
        let canonical_directory = storage.canonicalize(&directory)?;
        let path = storage.canonicalize(&path)?;
        if !canonical_directory.starts_with(&canonical_root)
            || !path.starts_with(&canonical_directory)
        {
            return Err(error(
                ErrorCode::AccessDenied,
                "Trophy icon cache escaped its data root",
                false,
            ));
        }
        return Ok(Some(AssetDescriptor {
            canonical_path: path,
            allowed_root: canonical_directory,
            kind: AssetKind::TrophyIcon,
            mime: mime.into(),
        }));
    }
    Ok(None)
}

fn error(code: ErrorCode, message: &'static str, retryable: bool) -> PortError {
    PortError::new(code, message, retryable)
}
fn news_image_url(value: &str) -> PortResult<String> {
    shell_core::news::normalize_news_image_url(value).ok_or_else(|| {
        error(
            ErrorCode::AccessDenied,
            "News image URL is not allowed",
            false,
        )
    })
}

/// Query only the contained news image cache; this never performs network I/O.
pub fn cached_news_image(
    storage: &dyn StorageFs,
    root: &std::path::Path,
    value: &str,
) -> PortResult<Option<AssetDescriptor>> {
    let url = news_image_url(value)?;
    let hex = news_image_hash(&url);
    let directory = root.join("cache/news_images");
    for (extension, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
    ] {
        let path = directory.join(format!("{hex}.{extension}"));
        if !path.is_file() {
            continue;
        }
        let canonical_root = storage.canonicalize(root)?;
        let canonical_directory = storage.canonicalize(&directory)?;
        let canonical_path = storage.canonicalize(&path)?;
        if !canonical_directory.starts_with(canonical_root)
            || !canonical_path.starts_with(&canonical_directory)
        {
            return Err(error(
                ErrorCode::AccessDenied,
                "News image cache escaped its data root",
                false,
            ));
        }
        return Ok(Some(AssetDescriptor {
            canonical_path,
            allowed_root: canonical_directory,
            kind: AssetKind::TrophyIcon,
            mime: mime.into(),
        }));
    }
    Ok(None)
}
fn news_image_hash(url: &str) -> String {
    Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn news_image_type(bytes: &[u8], content_type: &str) -> PortResult<(&'static str, &'static str)> {
    let kind = if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ("gif", "image/gif")
    } else {
        image_type(bytes)?
    };
    if content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case(kind.1)
    {
        Ok(kind)
    } else {
        Err(error(
            ErrorCode::Corrupt,
            "News image content type does not match",
            false,
        ))
    }
}
fn valid_app_id(app_id: &str) -> PortResult<()> {
    if app_id.is_empty()
        || !app_id.bytes().all(|byte| byte.is_ascii_digit())
        || !app_id.parse::<u64>().is_ok_and(|value| value > 0)
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Invalid Steam application ID",
            false,
        ));
    }
    Ok(())
}
fn valid_account(id: &str) -> PortResult<()> {
    if id.len() != 17 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Invalid Steam account",
            false,
        ));
    }
    Ok(())
}
fn valid_cookie(id: &str, cookie: &str) -> PortResult<()> {
    valid_account(id)?;
    if !shell_core::accounts::parse_steam_login_secure(cookie)
        .is_some_and(|(account, _)| account == id)
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Invalid Steam session",
            false,
        ));
    }
    Ok(())
}
fn avatar_url(value: &str) -> PortResult<Url> {
    let url = Url::parse(value)
        .map_err(|_| error(ErrorCode::InvalidArgument, "Invalid Steam avatar", false))?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some(
                "avatars.steamstatic.com"
                    | "avatars.akamai.steamstatic.com"
                    | "avatars.cloudflare.steamstatic.com"
                    | "cdn.akamai.steamstatic.com"
                    | "avatars.fastly.steamstatic.com"
                    | "shared.fastly.steamstatic.com"
                    | "shared.akamai.steamstatic.com"
            )
        )
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
        || url.fragment().is_some()
    {
        return Err(error(
            ErrorCode::AccessDenied,
            "Steam avatar host is not allowed",
            false,
        ));
    }
    Ok(url)
}
fn valid_credentials(credentials: &SteamCredentials) -> PortResult<()> {
    if credentials.api_key.is_empty()
        || credentials.steam_id64.len() != 17
        || !credentials
            .steam_id64
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Invalid Steam credentials",
            false,
        ));
    }
    Ok(())
}
fn icon_url(value: &str) -> PortResult<Url> {
    let url = Url::parse(value)
        .map_err(|_| error(ErrorCode::InvalidArgument, "Invalid trophy icon URL", false))?;
    let allowed = matches!(
        url.host_str(),
        Some("steamcdn-a.akamaihd.net")
            | Some("cdn.akamai.steamstatic.com")
            | Some("cdn.cloudflare.steamstatic.com")
            | Some("avatars.steamstatic.com")
            | Some("avatars.fastly.steamstatic.com")
            | Some("shared.fastly.steamstatic.com")
            | Some("shared.akamai.steamstatic.com")
    );
    if url.scheme() != "https"
        || !allowed
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || url.fragment().is_some()
    {
        return Err(error(
            ErrorCode::AccessDenied,
            "Trophy icon URL is not an allowed Steam HTTPS host",
            false,
        ));
    }
    Ok(url)
}
fn image_type(bytes: &[u8]) -> PortResult<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(("png", "image/png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok(("jpg", "image/jpeg"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Ok(("webp", "image/webp"))
    } else {
        Err(error(
            ErrorCode::Corrupt,
            "Trophy icon is not a supported image",
            false,
        ))
    }
}

fn player_request(client: &Client, credentials: &SteamCredentials, app_id: &str) -> RequestBuilder {
    client
        .get("https://api.steampowered.com/ISteamUserStats/GetPlayerAchievements/v1/")
        .query(&[
            ("key", credentials.api_key.as_str()),
            ("steamid", credentials.steam_id64.as_str()),
            ("appid", app_id),
            ("l", "schinese"),
        ])
}

fn schema_request(client: &Client, credentials: &SteamCredentials, app_id: &str) -> RequestBuilder {
    client
        .get("https://api.steampowered.com/ISteamUserStats/GetSchemaForGame/v2/")
        .query(&[
            ("key", credentials.api_key.as_str()),
            ("appid", app_id),
            ("l", "schinese"),
        ])
}

fn reqwest_error(err: &reqwest::Error) -> PortError {
    if err.is_timeout() {
        error(ErrorCode::Network, "Steam request timed out", true)
    } else if err.is_connect() {
        error(ErrorCode::Network, "Steam connection failed", true)
    } else {
        error(ErrorCode::Network, "Steam request failed", true)
    }
}

pub(crate) async fn bounded_response(request: RequestBuilder, limit: usize) -> PortResult<Vec<u8>> {
    let response = request.send().await.map_err(|e| reqwest_error(&e))?;
    bounded_body(response, limit).await
}

async fn bounded_body(mut response: reqwest::Response, limit: usize) -> PortResult<Vec<u8>> {
    if !response.status().is_success() {
        return Err(PortError::new(
            ErrorCode::Network,
            format!("Steam request returned HTTP {}", response.status().as_u16()),
            response.status().is_server_error(),
        ));
    }
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Steam response exceeds its size limit",
            false,
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| error(ErrorCode::Network, "Steam response failed", true))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Steam response exceeds its size limit",
                false,
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn community_redirect(base: &Url, location: &str) -> PortResult<Url> {
    let url = base
        .join(location)
        .map_err(|_| error(ErrorCode::Network, "Invalid Steam redirect", false))?;
    if url.scheme() != "https"
        || url.host_str() != Some("steamcommunity.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
    {
        return Err(error(
            ErrorCode::AccessDenied,
            "Steam redirect host is not allowed",
            false,
        ));
    }
    Ok(url)
}
async fn community_response(client: Client, url: &str, cookie: &str) -> PortResult<Vec<u8>> {
    community_response_with(url, cookie, |url, cookie| {
        let client = client.clone();
        async move {
            client
                .get(url)
                .header(reqwest::header::COOKIE, cookie)
                .send()
                .await
                .map_err(|e| reqwest_error(&e))
        }
    })
    .await
}
async fn community_response_with<F, Fut>(
    url: &str,
    cookie: &str,
    mut send: F,
) -> PortResult<Vec<u8>>
where
    F: FnMut(Url, String) -> Fut,
    Fut: std::future::Future<Output = PortResult<reqwest::Response>>,
{
    let mut url = community_redirect(
        &Url::parse("https://steamcommunity.com/").expect("valid URL"),
        url,
    )?;
    let want_xml = url.query_pairs().any(|(k, v)| k == "xml" && v == "1");
    let want_lang = url
        .query_pairs()
        .find(|(k, _)| k == "l")
        .map(|(_, v)| v.into_owned());
    let is_stats = url.path().contains("/stats/") || url.path().contains("/achievements");
    for redirects in 0..=3 {
        let response = send(url.clone(), format!("steamLoginSecure={cookie}")).await?;
        if !response.status().is_redirection() {
            return bounded_body(response, RESPONSE_LIMIT).await;
        }
        if redirects == 3 {
            return Err(error(ErrorCode::Network, "Too many Steam redirects", false));
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| error(ErrorCode::Network, "Invalid Steam redirect", false))?;
        url = community_redirect(&url, location)?;
        if url.path().to_ascii_lowercase().starts_with("/login") {
            return Err(error(
                ErrorCode::AccessDenied,
                "Steam community login required",
                false,
            ));
        }
        let on_stats_path = url.path().contains("/stats/") || url.path().contains("/achievements");
        if is_stats && !on_stats_path {
            return Err(error(
                ErrorCode::NotFound,
                "Steam game has no achievements",
                false,
            ));
        }
        if on_stats_path && (want_xml || want_lang.is_some()) {
            let has_xml = url.query_pairs().any(|(k, _)| k == "xml");
            let has_lang = url.query_pairs().any(|(k, _)| k == "l");
            if (want_xml && !has_xml) || (want_lang.is_some() && !has_lang) {
                let mut pairs = url.query_pairs_mut();
                if want_xml && !has_xml {
                    pairs.append_pair("xml", "1");
                }
                if let Some(lang) = want_lang.as_deref() {
                    if !has_lang {
                        pairs.append_pair("l", lang);
                    }
                }
            }
        }
    }
    unreachable!()
}

impl SteamHttpClient {
    pub fn new(storage: Arc<dyn StorageFs>, data_root: PathBuf) -> PortResult<Self> {
        if !data_root.is_absolute() {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Data root must be absolute",
                false,
            ));
        }
        let config = effective_proxy()?;
        let client = build_client(&config)?;
        Ok(Self {
            client: Mutex::new((config, client)),
            storage,
            data_root,
        })
    }
    fn current_client(&self) -> PortResult<Client> {
        self.client_for_config(effective_proxy()?)
    }
    fn client_for_config(&self, config: ProxyConfig) -> PortResult<Client> {
        let mut cached = self.client.lock().expect("Steam client lock poisoned");
        if cached.0 != config {
            *cached = (config.clone(), build_client(&config)?);
        }
        Ok(cached.1.clone())
    }
}
impl SteamApi for SteamHttpClient {
    fn fetch_app_news<'a>(&'a self, app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_app_id(app_id)?;
            bounded_response(
                self.current_client()?
                    .get("https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/")
                    .query(&[
                        ("appid", app_id),
                        ("count", "15"),
                        ("maxlength", "0"),
                        ("feeds", "steam_community_announcements"),
                    ])
                    .timeout(NEWS_TIMEOUT),
                NEWS_LIMIT,
            )
            .await
        })
    }
    fn fetch_news_image<'a>(&'a self, value: &'a str) -> PortFuture<'a, AssetDescriptor> {
        Box::pin(async move {
            let url = news_image_url(value)?;
            if let Some(asset) = cached_news_image(self.storage.as_ref(), &self.data_root, &url)? {
                return Ok(asset);
            }
            let response = self
                .current_client()?
                .get(&url)
                .timeout(NEWS_TIMEOUT)
                .send()
                .await
                .map_err(|e| reqwest_error(&e))?;
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            let bytes = bounded_body(response, NEWS_LIMIT).await?;
            let (extension, _) = news_image_type(&bytes, &content_type)?;
            let path = self
                .data_root
                .join("cache/news_images")
                .join(format!("{}.{extension}", news_image_hash(&url)));
            self.storage.replace_synced_atomic(&path, &bytes)?;
            cached_news_image(self.storage.as_ref(), &self.data_root, &url)?
                .ok_or_else(|| error(ErrorCode::Io, "News image cache unavailable", true))
        })
    }
    fn fetch_steam_profile_xml<'a>(
        &'a self,
        id: &'a str,
        cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_cookie(id, cookie)?;
            community_response(
                self.current_client()?,
                &format!("https://steamcommunity.com/profiles/{id}/?xml=1"),
                cookie,
            )
            .await
        })
    }
    fn fetch_steam_games_xml<'a>(
        &'a self,
        id: &'a str,
        cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_cookie(id, cookie)?;
            community_response(
                self.current_client()?,
                &format!("https://steamcommunity.com/profiles/{id}/games/?tab=all"),
                cookie,
            )
            .await
        })
    }
    fn fetch_steam_owned_by_token<'a>(
        &'a self,
        id: &'a str,
        token: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_account(id)?;
            if !shell_core::accounts::parse_steam_login_secure(&format!("{id}||{token}")).is_some()
            {
                return Err(error(
                    ErrorCode::InvalidArgument,
                    "Invalid Steam session",
                    false,
                ));
            }
            bounded_response(
                self.current_client()?
                    .get("https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/")
                    .query(&[
                        ("access_token", token),
                        ("steamid", id),
                        ("include_appinfo", "1"),
                        ("include_played_free_games", "1"),
                    ]),
                RESPONSE_LIMIT,
            )
            .await
        })
    }
    fn fetch_steam_dynamicstore_userdata<'a>(
        &'a self,
        id: &'a str,
        cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_cookie(id, cookie)?;
            bounded_response(
                self.current_client()?
                    .get("https://store.steampowered.com/dynamicstore/userdata/")
                    .header(
                        reqwest::header::COOKIE,
                        format!("steamLoginSecure={cookie}"),
                    ),
                RESPONSE_LIMIT,
            )
            .await
        })
    }
    fn fetch_steam_achievements_xml<'a>(
        &'a self,
        id: &'a str,
        app: &'a str,
        cookie: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_cookie(id, cookie)?;
            valid_app_id(app)?;
            // Use the authenticated React SSR achievements page (?l=schinese) instead of
            // deprecated ?xml=1, which ignores steamLoginSecure on private game details.
            community_response(
                self.current_client()?,
                &format!("https://steamcommunity.com/profiles/{id}/achievements/{app}?l=schinese"),
                cookie,
            )
            .await
        })
    }
    fn fetch_avatar<'a>(&'a self, id: &'a str, value: &'a str) -> PortFuture<'a, AssetDescriptor> {
        Box::pin(async move {
            valid_account(id)?;
            let url = avatar_url(value)?;
            let directory = self.data_root.join("cache/avatars");
            for (ext, mime) in [
                ("png", "image/png"),
                ("jpg", "image/jpeg"),
                ("webp", "image/webp"),
            ] {
                let path = directory.join(format!("steam_{id}.{ext}"));
                if path.is_file() {
                    let root = self.storage.canonicalize(&self.data_root)?;
                    let dir = self.storage.canonicalize(&directory)?;
                    let path = self.storage.canonicalize(&path)?;
                    if !dir.starts_with(root) || !path.starts_with(&dir) {
                        return Err(error(
                            ErrorCode::AccessDenied,
                            "Avatar cache escaped its data root",
                            false,
                        ));
                    }
                    return Ok(AssetDescriptor {
                        canonical_path: path,
                        allowed_root: dir,
                        kind: AssetKind::TrophyIcon,
                        mime: mime.into(),
                    });
                }
            }
            let bytes = bounded_response(self.current_client()?.get(url), ICON_LIMIT).await?;
            let (ext, mime) = image_type(&bytes)?;
            let path = directory.join(format!("steam_{id}.{ext}"));
            self.storage.replace_synced_atomic(&path, &bytes)?;
            let root = self.storage.canonicalize(&self.data_root)?;
            let dir = self.storage.canonicalize(&directory)?;
            let path = self.storage.canonicalize(&path)?;
            if !dir.starts_with(root) || !path.starts_with(&dir) {
                return Err(error(
                    ErrorCode::AccessDenied,
                    "Avatar cache escaped its data root",
                    false,
                ));
            }
            Ok(AssetDescriptor {
                canonical_path: path,
                allowed_root: dir,
                kind: AssetKind::TrophyIcon,
                mime: mime.into(),
            })
        })
    }
    fn owned<'a>(&'a self, credentials: &'a SteamCredentials) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_credentials(credentials)?;
            let request = self
                .current_client()?
                .get("https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/")
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id64.as_str()),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
                ]);
            bounded_response(request, RESPONSE_LIMIT).await
        })
    }
    fn player_achievements<'a>(
        &'a self,
        credentials: &'a SteamCredentials,
        app_id: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_credentials(credentials)?;
            valid_app_id(app_id)?;
            bounded_response(
                player_request(&self.current_client()?, credentials, app_id),
                RESPONSE_LIMIT,
            )
            .await
        })
    }
    fn schema<'a>(
        &'a self,
        credentials: &'a SteamCredentials,
        app_id: &'a str,
    ) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_credentials(credentials)?;
            valid_app_id(app_id)?;
            bounded_response(
                schema_request(&self.current_client()?, credentials, app_id),
                RESPONSE_LIMIT,
            )
            .await
        })
    }
    fn global_percentages<'a>(&'a self, app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_app_id(app_id)?;
            let path = self
                .data_root
                .join("cache/global_percentages")
                .join(format!("{app_id}.json"));
            let cached = self
                .storage
                .read_limited(&path, RESPONSE_LIMIT)
                .ok()
                .filter(|bytes| shell_core::trophies::valid_global_response(bytes));
            if path
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600))
            {
                if let Some(bytes) = &cached {
                    return Ok(bytes.clone());
                }
            }
            let request = self.current_client()?.get("https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/")
                .query(&[("gameid", app_id)]).timeout(Duration::from_secs(5));
            match bounded_response(request, RESPONSE_LIMIT).await {
                Ok(bytes) => {
                    if !shell_core::trophies::valid_global_response(&bytes) {
                        return cached.ok_or_else(|| {
                            error(
                                ErrorCode::Corrupt,
                                "Invalid Steam achievement percentages",
                                false,
                            )
                        });
                    }
                    self.storage.replace_synced_atomic(&path, &bytes)?;
                    Ok(bytes)
                }
                Err(error) => cached.ok_or(error),
            }
        })
    }
    fn store_appdetails<'a>(&'a self, app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_app_id(app_id)?;
            let path = self
                .data_root
                .join("cache")
                .join("store_meta")
                .join(format!("{app_id}.json"));
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| error(ErrorCode::Io, "Invalid system time", false))?
                .as_secs();
            if let Ok(bytes) = self.storage.read_limited(&path, 4 * 1024 * 1024) {
                if let Some(body) = shell_core::steam_store::cached(&bytes, now) {
                    return Ok(body);
                }
            }
            let bytes = bounded_response(
                self.current_client()?
                    .get("https://store.steampowered.com/api/appdetails")
                    .query(&[("appids", app_id), ("l", "schinese")]),
                4 * 1024 * 1024,
            )
            .await?;
            let (body, cache) = shell_core::steam_store::parse_and_cache(&bytes, app_id, now)
                .ok_or_else(|| error(ErrorCode::Corrupt, "Invalid store metadata", false))?;
            self.storage.replace_synced_atomic(&path, &cache)?;
            Ok(body)
        })
    }
    fn fetch_app_dlc<'a>(&'a self, app_id: &'a str) -> PortFuture<'a, Vec<u8>> {
        Box::pin(async move {
            valid_app_id(app_id)?;
            bounded_response(
                self.current_client()?
                    .get("https://store.steampowered.com/api/dlcforapp/")
                    .query(&[("appid", app_id), ("l", "schinese")])
                    .timeout(NEWS_TIMEOUT),
                4 * 1024 * 1024,
            )
            .await
        })
    }
    fn fetch_trophy_icon<'a>(&'a self, value: &'a str) -> PortFuture<'a, AssetDescriptor> {
        Box::pin(async move {
            let url = icon_url(value)?;
            if let Some(descriptor) =
                cached_trophy_icon(self.storage.as_ref(), &self.data_root, value)?
            {
                return Ok(descriptor);
            }
            let bytes =
                bounded_response(self.current_client()?.get(url.clone()), ICON_LIMIT).await?;
            let (extension, mime) = image_type(&bytes)?;
            let digest = Sha256::digest(url.as_str().as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let filename = format!("{hex}.{extension}");
            let directory = self.data_root.join("cache").join("trophy_icons");
            let path = directory.join(filename);
            self.storage.replace_synced_atomic(&path, &bytes)?;
            let root = self.storage.canonicalize(&self.data_root)?;
            let directory = self.storage.canonicalize(&directory)?;
            let path = self.storage.canonicalize(&path)?;
            if !directory.starts_with(root) || !path.starts_with(&directory) {
                return Err(error(
                    ErrorCode::AccessDenied,
                    "Trophy icon cache escaped its data root",
                    false,
                ));
            }
            Ok(AssetDescriptor {
                canonical_path: path,
                allowed_root: directory,
                kind: AssetKind::TrophyIcon,
                mime: mime.into(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }
    #[test]
    fn news_images_reject_untrusted_urls_and_hit_cache_without_network() {
        let root = std::env::temp_dir().join(format!(
            "news-http-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        std::fs::create_dir_all(root.join("cache/news_images")).unwrap();
        let fs = Arc::new(crate::fs::WinStorageFs::new(root.clone()).unwrap());
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        proxy.set_nonblocking(true).unwrap();
        let config = ProxyConfig(Some(format!("http://{}", proxy.local_addr().unwrap())));
        let client = SteamHttpClient {
            client: Mutex::new((config.clone(), build_client(&config).unwrap())),
            storage: fs.clone(),
            data_root: root.clone(),
        };
        for url in [
            "https://evil.test/a",
            "https://clan.fastly.steamstatic.com.evil.test/a",
            "http://clan.fastly.steamstatic.com/a",
            "https://user:secret@clan.fastly.steamstatic.com/a",
            "https://@clan.fastly.steamstatic.com/a",
            "https://clan.fastly.steamstatic.com:8443/a",
            "https://clan.fastly.steamstatic.com/../a",
            "https://clan.fastly.steamstatic.com/%2e%2e/a",
            "https://clan.fastly.steamstatic.com/a%5cb",
        ] {
            let error = runtime()
                .block_on(client.fetch_news_image(url))
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::AccessDenied);
            assert!(!error.message.contains(url) && !error.message.contains("secret"));
        }
        for host in [
            "clan.fastly.steamstatic.com",
            "clan.akamai.steamstatic.com",
            "clan.cloudflare.steamstatic.com",
            "shared.fastly.steamstatic.com",
            "shared.akamai.steamstatic.com",
            "cdn.akamai.steamstatic.com",
            "steamuserimages-a.akamaihd.net",
        ] {
            let url = format!("https://{host}/image.gif");
            let path = root
                .join("cache/news_images")
                .join(format!("{}.gif", news_image_hash(&url)));
            std::fs::write(&path, b"GIF89a").unwrap();
            let descriptor = runtime().block_on(client.fetch_news_image(&url)).unwrap();
            assert_eq!(descriptor.mime, "image/gif");
            assert_eq!(
                descriptor.allowed_root,
                fs.canonicalize(&root.join("cache/news_images")).unwrap()
            );
        }
        assert_eq!(
            proxy.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(client);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn news_image_types_require_matching_content_type_and_magic() {
        for (bytes, mime, extension) in [
            (&b"\x89PNG\r\n\x1a\n"[..], "image/png", "png"),
            (&b"\xff\xd8\xff"[..], "image/jpeg", "jpg"),
            (&b"RIFF0000WEBP"[..], "image/webp", "webp"),
            (&b"GIF87a"[..], "image/gif", "gif"),
            (&b"GIF89a"[..], "image/gif; charset=binary", "gif"),
        ] {
            assert_eq!(news_image_type(bytes, mime).unwrap().0, extension);
            assert!(news_image_type(bytes, "text/html").is_err());
            assert!(news_image_type(bytes, "").is_err());
        }
        assert!(news_image_type(b"<script>bad</script>", "image/png").is_err());
    }
    #[test]
    fn news_image_cache_rejects_junction_escape() {
        let root = std::env::temp_dir().join(format!(
            "news-junction-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let outside = root.with_extension("outside");
        std::fs::create_dir_all(root.join("cache")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let url = "https://clan.fastly.steamstatic.com/a";
        std::fs::write(
            outside.join(format!("{}.png", news_image_hash(url))),
            b"cached",
        )
        .unwrap();
        let link = root.join("cache/news_images");
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference = 'Stop'; $null = New-Item -ItemType Junction -Path $env:NEWS_CACHE_LINK -Target $env:NEWS_CACHE_TARGET"])
            .env("NEWS_CACHE_LINK", &link).env("NEWS_CACHE_TARGET", &outside).status().unwrap();
        assert!(status.success());
        let fs = crate::fs::WinStorageFs::new(root.clone()).unwrap();
        assert_eq!(
            cached_news_image(&fs, &root, url).unwrap_err().code,
            ErrorCode::AccessDenied
        );
        drop(fs);
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }
    #[test]
    fn cached_icon_returns_without_contacting_proxy() {
        let root = std::env::temp_dir().join(format!(
            "steam-icon-cache-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(root.join("cache/trophy_icons")).unwrap();
        let fs = Arc::new(crate::fs::WinStorageFs::new(root.clone()).unwrap());
        let url = "https://cdn.akamai.steamstatic.com/test-icon";
        let hex: String = Sha256::digest(url.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        std::fs::write(
            root.join("cache/trophy_icons").join(format!("{hex}.png")),
            b"cached",
        )
        .unwrap();
        let config = proxy_config(true, "127.0.0.1:1").unwrap();
        let client = SteamHttpClient {
            client: Mutex::new((config.clone(), build_client(&config).unwrap())),
            storage: fs.clone(),
            data_root: root.clone(),
        };
        let descriptor = runtime().block_on(client.fetch_trophy_icon(url)).unwrap();
        assert_eq!(descriptor.mime, "image/png");
        assert!(descriptor
            .canonical_path
            .starts_with(&descriptor.allowed_root));
        drop(client);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn cached_avatar_returns_without_contacting_proxy() {
        let root = std::env::temp_dir().join(format!(
            "steam-avatar-cache-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(root.join("cache/avatars")).unwrap();
        std::fs::write(
            root.join("cache/avatars/steam_76561197960265729.jpg"),
            b"cached",
        )
        .unwrap();
        let fs = Arc::new(crate::fs::WinStorageFs::new(root.clone()).unwrap());
        let config = proxy_config(true, "127.0.0.1:1").unwrap();
        let client = SteamHttpClient {
            client: Mutex::new((config.clone(), build_client(&config).unwrap())),
            storage: fs.clone(),
            data_root: root.clone(),
        };
        let descriptor = runtime()
            .block_on(client.fetch_avatar(
                "76561197960265729",
                "https://avatars.steamstatic.com/test.jpg",
            ))
            .unwrap();
        assert_eq!(descriptor.mime, "image/jpeg");
        assert!(descriptor
            .canonical_path
            .starts_with(&descriptor.allowed_root));
        drop(client);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn proxy_normalization_and_change_detection() {
        let direct = proxy_config(false, "ignored:123").unwrap();
        assert_eq!(direct, proxy_config(false, "other:999").unwrap());
        let proxy = proxy_config(true, "http=localhost:80;https=127.0.0.1:7890").unwrap();
        assert_eq!(proxy, proxy_config(true, "http://127.0.0.1:7890").unwrap());
        assert_ne!(proxy, direct);
        assert_ne!(proxy, proxy_config(true, "127.0.0.1:7891").unwrap());
        assert!(proxy_config(true, "https=secret invalid").is_err());
        let root = std::env::temp_dir().join(format!(
            "steam-proxy-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let fs = Arc::new(crate::fs::WinStorageFs::new(root.clone()).unwrap());
        let client = SteamHttpClient {
            client: Mutex::new((direct.clone(), build_client(&direct).unwrap())),
            storage: fs.clone(),
            data_root: root.clone(),
        };
        client.client_for_config(proxy.clone()).unwrap();
        assert_eq!(client.client.lock().unwrap().0, proxy);
        client.client_for_config(direct.clone()).unwrap();
        assert_eq!(client.client.lock().unwrap().0, direct);
        drop(client);
        drop(fs);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn trophy_requests_ask_for_chinese_without_corrupting_query_values() {
        let client = Client::new();
        let credentials = SteamCredentials {
            api_key: "test & key?".into(),
            steam_id64: "76561198000000000".into(),
        };
        for (request, path, has_steamid) in [
            (
                player_request(&client, &credentials, "42"),
                "/ISteamUserStats/GetPlayerAchievements/v1/",
                true,
            ),
            (
                schema_request(&client, &credentials, "42"),
                "/ISteamUserStats/GetSchemaForGame/v2/",
                false,
            ),
        ] {
            let request = request.build().unwrap();
            assert_eq!(request.url().path(), path);
            let pairs: std::collections::HashMap<_, _> =
                request.url().query_pairs().into_owned().collect();
            assert_eq!(pairs.get("l").map(String::as_str), Some("schinese"));
            assert_eq!(pairs.get("key"), Some(&credentials.api_key));
            assert_eq!(pairs.get("appid").map(String::as_str), Some("42"));
            assert_eq!(
                pairs.get("steamid"),
                has_steamid.then_some(&credentials.steam_id64)
            );
            assert_eq!(pairs.len(), if has_steamid { 4 } else { 3 });
        }
    }
    #[test]
    fn icon_hosts_are_exact_https_and_errors_do_not_echo_urls() {
        assert!(icon_url(
            "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/123/icon.jpg"
        )
        .is_ok());
        for url in [
            "http://cdn.akamai.steamstatic.com/a",
            "https://cdn.akamai.steamstatic.com.evil.test/a",
            "https://user:secret@cdn.akamai.steamstatic.com/a",
            "https://cdn.akamai.steamstatic.com:8443/a",
        ] {
            let message = icon_url(url).unwrap_err().message;
            assert!(!message.contains(url) && !message.contains("secret"));
        }
    }
    #[test]
    fn community_follows_same_host_and_never_sends_cookie_to_cross_host() {
        for (location, expected_calls, succeeds) in [
            ("https://steamcommunity.com/id/vanity/?xml=1", 2, true),
            ("https://evil.example/steal", 1, false),
        ] {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                for index in 0..expected_calls {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buffer = [0; 2048];
                    let _ = stream.read(&mut buffer).unwrap();
                    let response = if index == 0 {
                        format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into()
                    };
                    stream.write_all(response.as_bytes()).unwrap();
                }
            });
            let calls = std::cell::RefCell::new(Vec::new());
            let client = Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .build()
                .unwrap();
            let result = runtime().block_on(community_response_with(
                "https://steamcommunity.com/profiles/123/?xml=1",
                "secret",
                |url, cookie| {
                    calls.borrow_mut().push((url, cookie));
                    let client = client.clone();
                    async move {
                        client
                            .get(format!("http://{address}/"))
                            .send()
                            .await
                            .map_err(|_| error(ErrorCode::Network, "test request failed", false))
                    }
                },
            ));
            server.join().unwrap();
            assert_eq!(result.is_ok(), succeeds);
            let calls = calls.borrow();
            assert_eq!(calls.len(), expected_calls);
            assert!(calls
                .iter()
                .all(|(url, cookie)| url.host_str() == Some("steamcommunity.com")
                    && cookie == "steamLoginSecure=secret"));
        }
    }
    #[test]
    fn community_redirects_are_confined_to_https_steam_community() {
        let base = Url::parse("https://steamcommunity.com/profiles/123/?xml=1").unwrap();
        let same = community_redirect(&base, "/id/vanity/?xml=1").unwrap();
        assert_eq!(same.as_str(), "https://steamcommunity.com/id/vanity/?xml=1");
        for destination in [
            "https://evil.example/",
            "//evil.example/",
            "http://steamcommunity.com/",
            "https://steamcommunity.com.evil.example/",
            "https://steamcommunity.com:8443/",
        ] {
            assert!(community_redirect(&base, destination).is_err());
        }
    }
    #[test]
    fn fastly_and_shared_hosts_are_allowed_for_images() {
        for host in [
            "avatars.fastly.steamstatic.com",
            "shared.fastly.steamstatic.com",
            "shared.akamai.steamstatic.com",
        ] {
            let url = format!("https://{host}/image.png");
            assert!(avatar_url(&url).is_ok());
            assert!(icon_url(&url).is_ok());
        }
    }
    #[test]
    fn account_requests_validate_cookie_and_avatar_hosts() {
        let id = "76561197960265729";
        assert!(valid_cookie(id, "76561197960265729%7C%7Ctoken").is_ok());
        assert!(valid_cookie(id, "76561197960265729||token;other=x").is_err());
        assert!(valid_cookie(id, "76561197960265730||token").is_err());
        for host in [
            "avatars.steamstatic.com",
            "avatars.akamai.steamstatic.com",
            "avatars.cloudflare.steamstatic.com",
            "cdn.akamai.steamstatic.com",
        ] {
            assert!(avatar_url(&format!("https://{host}/avatar.jpg")).is_ok());
        }
        for url in [
            "http://avatars.steamstatic.com/a",
            "https://avatars.steamstatic.com.evil.test/a",
            "https://user:secret@avatars.steamstatic.com/a",
        ] {
            let message = avatar_url(url).unwrap_err().message;
            assert!(!message.contains("secret") && !message.contains(url));
        }
    }
    #[test]
    fn oversized_response_is_rejected() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef",
                )
                .unwrap();
        });
        runtime().block_on(async {
            let client = Client::builder().no_proxy().build().unwrap();
            let result = bounded_response(client.get(format!("http://{address}/secret")), 5).await;
            let err = result.unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidArgument);
            assert!(!err.message.contains("secret"));
        });
        worker.join().unwrap();
    }
    #[test]
    fn streamed_response_is_bounded_without_content_length() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            socket.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n6\r\nabcdef\r\n0\r\n\r\n").unwrap();
        });
        runtime().block_on(async {
            let client = Client::builder().no_proxy().build().unwrap();
            let result = bounded_response(client.get(format!("http://{address}/")), 5).await;
            assert_eq!(result.unwrap_err().code, ErrorCode::InvalidArgument);
        });
        worker.join().unwrap();
    }
    #[test]
    fn cancelling_request_closes_connection_without_exposing_url() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0u8; 1024];
            assert!(socket.read(&mut buffer).unwrap() > 0);
            assert_eq!(socket.read(&mut buffer).unwrap(), 0);
        });
        runtime().block_on(async {
            let client = Client::builder().no_proxy().build().unwrap();
            let request = bounded_response(client.get(format!("http://{address}/secret")), 100);
            assert!(tokio::time::timeout(Duration::from_millis(200), request)
                .await
                .is_err());
        });
        worker.join().unwrap();
    }
    #[test]
    fn stats_redirects_preserve_xml_and_detect_no_achievements() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let worker = thread::spawn(move || {
            for response in [
                "HTTP/1.1 302 Found\r\nLocation: https://steamcommunity.com/profiles/76561198000000001/stats/NapoleonTotalWar?tab=achievements\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                "HTTP/1.1 302 Found\r\nLocation: https://steamcommunity.com/profiles/76561198000000001\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ] {
                let (mut socket, _) = server.accept().unwrap();
                let mut request = [0u8; 1024];
                let _ = socket.read(&mut request);
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        runtime().block_on(async {
            let client = Client::builder()
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .unwrap();
            let mut seen = Vec::new();
            let body = community_response_with(
                "https://steamcommunity.com/profiles/76561198000000001/stats/appid/34030/achievements/?xml=1&l=schinese",
                "76561198000000001||tok",
                |url, _| {
                    seen.push(url.to_string());
                    let c = client.clone();
                    async move {
                        c.get(format!("http://{address}/"))
                            .send()
                            .await
                            .map_err(|_| error(ErrorCode::Network, "err", true))
                    }
                },
            )
            .await
            .unwrap();
            assert_eq!(body, b"ok");
            assert_eq!(seen.len(), 2);
            assert!(seen[1].contains("stats/NapoleonTotalWar"));
            assert!(seen[1].contains("xml=1"));
            assert!(seen[1].contains("l=schinese"));

            let err = community_response_with(
                "https://steamcommunity.com/profiles/76561198000000001/stats/appid/294100/achievements/?xml=1&l=schinese",
                "76561198000000001||tok",
                |_, _| {
                    let c = client.clone();
                    async move {
                        c.get(format!("http://{address}/"))
                            .send()
                            .await
                            .map_err(|_| error(ErrorCode::Network, "err", true))
                    }
                },
            )
            .await
            .unwrap_err();
            assert_eq!(err.code, ErrorCode::NotFound);
        });
        worker.join().unwrap();
    }
}

#[cfg(test)]
mod app_proxy_tests {
    use super::*;
    #[test]
    fn mode_switches_select_the_right_source() {
        set_app_proxy("direct", Some("http://localhost:7890"));
        assert_eq!(effective_proxy().unwrap(), ProxyConfig(None));
        set_app_proxy("custom", Some("socks5://localhost:1080"));
        assert_eq!(
            effective_proxy().unwrap(),
            ProxyConfig(Some("socks5://localhost:1080".into()))
        );
        set_app_proxy("custom", None);
        assert_eq!(effective_proxy().unwrap(), ProxyConfig(None));
        set_app_proxy("system", None);
        assert_eq!(effective_proxy().unwrap(), system_proxy().unwrap());
    }
}
