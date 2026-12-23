//! Account HTTPS adapters. No redirects, response bodies or credentials enter diagnostics.
use reqwest::{redirect::Policy, Client, RequestBuilder, Url};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use shell_core::{
    accounts::{self, AccountProvider},
    error::{CoreError, ErrorCode},
    ports::{AssetDescriptor, AssetKind, StorageFs},
    trophies::{self, PlatformTrophyCache},
};
use std::{collections::BTreeSet, path::Path, time::Duration};

const LIMIT: usize = 8 * 1024 * 1024;
const PSN_AUTH: &str = "https://ca.account.sony.com/api/authz/v3/oauth";
const PSN_BASIC: &str =
    "Basic MDk1MTUxNTktNzIzNy00MzcwLTliNDAtMzgwNmU2N2MwODkxOnVjUGprYTV0bnRCMktxc1A=";
const XBOX_TOKEN: &str = "https://login.live.com/oauth20_token.srf";
const XBOX_CLIENT: &str = "000000004C12AE6F";
const XBOX_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
const XBOX_REDIRECT: &str = "https://login.live.com/oauth20_desktop.srf";
const EPIC_AUTH: &str =
    "https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token";
const EPIC_CLIENT: &str = "34a02cf8f4414e29b15921876da36f9a";

fn fail(code: ErrorCode) -> CoreError {
    CoreError::new(
        code,
        "Platform account request failed",
        code == ErrorCode::Network,
    )
}
fn network(_: reqwest::Error) -> CoreError {
    fail(ErrorCode::Network)
}
fn optional_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control))
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, CoreError> {
    optional_field(v, key).ok_or_else(|| fail(ErrorCode::Corrupt))
}
fn is_truthy_error(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() != Some(0) && n.as_u64() != Some(0),
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn safe_id(s: &str) -> Result<&str, CoreError> {
    // Reuse the persistence identity validator, including Windows device names.
    trophies::platform_cache_path(Path::new("data"), AccountProvider::Psn, s, "psn:validate")?;
    Ok(s)
}
fn body(request: RequestBuilder, value: Value) -> RequestBuilder {
    request
        .header("Content-Type", "application/json")
        .body(value.to_string())
}
fn form(request: RequestBuilder, values: &[(&str, &str)]) -> RequestBuilder {
    let mut encoded = Url::parse("https://localhost/").expect("constant URL");
    encoded
        .query_pairs_mut()
        .extend_pairs(values.iter().copied());
    request
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(encoded.query().unwrap_or_default().to_owned())
}
async fn read_body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, CoreError> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(fail(ErrorCode::Corrupt));
    }
    let mut result = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if result.len() + chunk.len() > limit {
            return Err(fail(ErrorCode::Corrupt));
        }
        result.extend_from_slice(&chunk);
    }
    Ok(result)
}
async fn bytes(request: RequestBuilder, limit: usize) -> Result<Vec<u8>, CoreError> {
    let response = request.send().await.map_err(network)?;
    if !response.status().is_success() {
        return Err(fail(match response.status().as_u16() {
            401 | 403 => ErrorCode::AccessDenied,
            404 => ErrorCode::NotFound,
            _ => ErrorCode::Network,
        }));
    }
    read_body(response, limit).await
}
async fn oauth_value(request: RequestBuilder) -> Result<Value, CoreError> {
    let response = request.send().await.map_err(network)?;
    let status = response.status();
    if !status.is_success() {
        return Err(fail(match status.as_u16() {
            400 | 401 | 403 => ErrorCode::AccessDenied,
            404 => ErrorCode::NotFound,
            _ => ErrorCode::Network,
        }));
    }
    let v: Value = serde_json::from_slice(&read_body(response, LIMIT).await?)
        .map_err(|_| fail(ErrorCode::Corrupt))?;
    if ["error", "errors", "errorCode", "XErr"]
        .iter()
        .any(|key| v.get(key).is_some_and(is_truthy_error))
    {
        return Err(fail(ErrorCode::AccessDenied));
    }
    Ok(v)
}
async fn value(request: RequestBuilder) -> Result<Value, CoreError> {
    let v: Value = serde_json::from_slice(&bytes(request, LIMIT).await?)
        .map_err(|_| fail(ErrorCode::Corrupt))?;
    if ["error", "errors", "errorCode", "XErr"]
        .iter()
        .any(|key| v.get(key).is_some_and(is_truthy_error))
    {
        return Err(fail(ErrorCode::AccessDenied));
    }
    Ok(v)
}
fn epic_graphql_data<'a>(v: &'a Value, data_pointer: &str) -> Result<Option<&'a Value>, CoreError> {
    if let Some(errors) = v.get("errors").and_then(Value::as_array) {
        if !errors.is_empty() {
            let mut has_not_found = false;
            for err in errors {
                let status = err
                    .get("status")
                    .and_then(Value::as_u64)
                    .or_else(|| err.pointer("/extensions/status").and_then(Value::as_u64));
                let lower = err.to_string().to_ascii_lowercase();
                if matches!(status, Some(401 | 403))
                    || [
                        "unauthenticated",
                        "unauthorized",
                        "forbidden",
                        "invalid_token",
                        "access_denied",
                        "\"status\":401",
                        "\"status\":403",
                    ]
                    .iter()
                    .any(|needle| lower.contains(needle))
                {
                    return Err(fail(ErrorCode::AccessDenied));
                }
                if matches!(status, Some(429 | 500 | 502 | 503 | 504))
                    || [
                        "rate_limit",
                        "too_many_requests",
                        "timeout",
                        "internal_server_error",
                    ]
                    .iter()
                    .any(|needle| lower.contains(needle))
                {
                    return Err(fail(ErrorCode::Network));
                }
                if status == Some(404)
                    || [
                        "not_found",
                        "not found",
                        "unable to find",
                        "does not exist",
                        "no_record",
                        "\"status\":404",
                        "404",
                    ]
                    .iter()
                    .any(|needle| lower.contains(needle))
                {
                    has_not_found = true;
                }
            }
            if let Some(node) = v.pointer(data_pointer).filter(|n| !n.is_null()) {
                return Ok(Some(node));
            }
            if has_not_found {
                return Ok(None);
            }
            return Err(fail(ErrorCode::Network));
        }
    }
    if v.get("data").is_none() {
        return Err(fail(ErrorCode::Corrupt));
    }
    Ok(v.pointer(data_pointer).filter(|n| !n.is_null()))
}

pub struct PlatformAccountClient(Client);
pub struct AccountLibrary {
    pub account_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    /// Normalized account-library rows, shared by persistence and single-title refresh.
    pub games: Vec<Value>,
}
/// Use the installed scanner's catalog identity; appName is only a launcher argument.
pub fn epic_library_rows(games: Vec<accounts::EpicOwnedGame>) -> Vec<Value> {
    games.into_iter().map(|g| json!({"source_id":g.catalog_item_id,"app_name":g.app_name,"title":g.name,"cover_url":g.cover_url,"service":g.namespace})).collect()
}
impl PlatformAccountClient {
    pub fn new() -> Result<Self, CoreError> {
        let mut builder = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(45))
            .no_proxy();
        if let Some(proxy) = crate::steam_http::effective_proxy()?.0 {
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(network)?);
        }
        Ok(Self(builder.build().map_err(network)?))
    }
    fn get(
        &self,
        url: impl reqwest::IntoUrl,
        session: &Value,
        provider: AccountProvider,
    ) -> Result<RequestBuilder, CoreError> {
        self.get_with_version(url, session, provider, "2")
    }
    fn get_with_version(
        &self,
        url: impl reqwest::IntoUrl,
        session: &Value,
        provider: AccountProvider,
        xbox_contract_version: &str,
    ) -> Result<RequestBuilder, CoreError> {
        let request = self.0.get(url).header("Accept-Language", "zh-CN");
        Ok(if provider == AccountProvider::Xbox {
            request
                .header(
                    "Authorization",
                    format!(
                        "XBL3.0 x={};{}",
                        field(session, "user_hash")?,
                        field(session, "token")?
                    ),
                )
                .header("x-xbl-contract-version", xbox_contract_version)
        } else {
            request.bearer_auth(field(session, "access_token")?)
        })
    }
    pub async fn login(&self, provider: AccountProvider, input: &str) -> Result<Value, CoreError> {
        if input.len() > 16384 || input.chars().any(char::is_control) {
            return Err(fail(ErrorCode::InvalidArgument));
        }
        match provider {
            AccountProvider::Psn => {
                let mut url = Url::parse(&format!("{PSN_AUTH}/authorize")).expect("constant URL");
                url.query_pairs_mut().extend_pairs([
                    ("access_type", "offline"),
                    ("client_id", "09515159-7237-4370-9b40-3806e67c0891"),
                    ("redirect_uri", "com.scee.psxandroid.scecompcall://redirect"),
                    ("response_type", "code"),
                    ("scope", "psn:mobile.v2.core psn:clientapp"),
                ]);
                let response = self
                    .0
                    .get(url)
                    .header("Cookie", format!("npsso={input}"))
                    .send()
                    .await
                    .map_err(network)?;
                if !response.status().is_redirection() {
                    return Err(fail(ErrorCode::AccessDenied));
                }
                let redirect = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| Url::parse(v).ok())
                    .ok_or_else(|| fail(ErrorCode::Corrupt))?;
                if redirect.scheme() != "com.scee.psxandroid.scecompcall"
                    || redirect.host_str() != Some("redirect")
                {
                    return Err(fail(ErrorCode::AccessDenied));
                }
                let code = redirect
                    .query_pairs()
                    .find(|(k, _)| k == "code")
                    .map(|(_, v)| v.into_owned())
                    .ok_or_else(|| fail(ErrorCode::AccessDenied))?;
                self.psn_token(&[
                    ("code", &code),
                    ("redirect_uri", "com.scee.psxandroid.scecompcall://redirect"),
                    ("grant_type", "authorization_code"),
                    ("token_format", "jwt"),
                ])
                .await
            }
            AccountProvider::Xbox => {
                let redirect = accounts::parse_xbox_redirect_fragment(input.as_bytes())?;
                if let Some(access) = redirect.access_token {
                    self.xbox_tokens(&access, redirect.refresh_token.as_deref())
                        .await
                } else if let Some(code) = redirect.code {
                    self.xbox_oauth_token(
                        &[
                            ("grant_type", "authorization_code"),
                            ("client_id", XBOX_CLIENT),
                            ("code", &code),
                            ("redirect_uri", XBOX_REDIRECT),
                            ("scope", XBOX_SCOPE),
                        ],
                        None,
                    )
                    .await
                } else {
                    Err(fail(ErrorCode::Unsupported))
                }
            }
            AccountProvider::Epic => {
                let code = accounts::parse_epic_redirect_code(input.as_bytes())?;
                self.epic_token(&[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("token_type", "eg1"),
                ])
                .await
            }
            AccountProvider::Steam => Err(fail(ErrorCode::InvalidArgument)),
        }
    }
    async fn psn_token(&self, params: &[(&str, &str)]) -> Result<Value, CoreError> {
        let v = oauth_value(form(
            self.0
                .post(format!("{PSN_AUTH}/token"))
                .header("Authorization", PSN_BASIC),
            params,
        ))
        .await?;
        accounts::parse_psn_token_response(
            &serde_json::to_vec(&v).map_err(|_| fail(ErrorCode::Corrupt))?,
        )?;
        Ok(with_expiry(v))
    }
    async fn epic_token(&self, params: &[(&str, &str)]) -> Result<Value, CoreError> {
        // Launcher public-client credentials, matching Legendary's Launcher protocol.
        let v = oauth_value(form(
            self.0
                .post(EPIC_AUTH)
                .basic_auth(EPIC_CLIENT, Some("daafbccc737745039dffe53d94fc76cf")),
            params,
        ))
        .await?;
        accounts::parse_epic_token_response(
            &serde_json::to_vec(&v).map_err(|_| fail(ErrorCode::Corrupt))?,
        )?;
        Ok(with_expiry(v))
    }
    async fn xbox_oauth_token(
        &self,
        params: &[(&str, &str)],
        fallback_refresh: Option<&str>,
    ) -> Result<Value, CoreError> {
        let v = oauth_value(form(self.0.post(XBOX_TOKEN), params)).await?;
        let access = field(&v, "access_token")?;
        let refresh = optional_field(&v, "refresh_token").or(fallback_refresh);
        self.xbox_tokens(access, refresh).await
    }
    async fn xbox_tokens(&self, access: &str, refresh: Option<&str>) -> Result<Value, CoreError> {
        let xbl = bytes(body(self.0.post("https://user.auth.xboxlive.com/user/authenticate"), json!({"Properties":{"AuthMethod":"RPS","SiteName":"user.auth.xboxlive.com","RpsTicket":access},"RelyingParty":"http://auth.xboxlive.com","TokenType":"JWT"})), LIMIT).await?;
        let xbl = accounts::parse_xbox_auth_response(&xbl)?;
        let xsts = bytes(body(self.0.post("https://xsts.auth.xboxlive.com/xsts/authorize"), json!({"Properties":{"SandboxId":"RETAIL","UserTokens":[xbl.token]},"RelyingParty":"http://xboxlive.com","TokenType":"JWT"})), LIMIT).await?;
        let xsts = accounts::parse_xbox_auth_response(&xsts)?;
        let mut session = json!({"token":xsts.token,"user_hash":xsts.user_hash,"account_id":xsts.xuid,"expires_at":xsts.expires_at});
        if let Some(refresh) = refresh
            .filter(|s| !s.is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control))
        {
            session["refresh_token"] = json!(refresh);
        }
        Ok(session)
    }
    pub async fn renew(
        &self,
        provider: AccountProvider,
        session: &Value,
    ) -> Result<Value, CoreError> {
        let expired = session
            .get("expires_at")
            .and_then(Value::as_str)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|t| t.timestamp() <= chrono::Utc::now().timestamp() + 60);
        if !expired {
            return Ok(session.clone());
        }
        let Some(refresh) = optional_field(session, "refresh_token") else {
            return Err(fail(ErrorCode::AccessDenied));
        };
        let mut renewed = match provider {
            AccountProvider::Psn => {
                self.psn_token(&[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh),
                    ("token_format", "jwt"),
                    ("scope", "psn:mobile.v2.core psn:clientapp"),
                ])
                .await?
            }
            AccountProvider::Xbox => {
                self.xbox_oauth_token(
                    &[
                        ("grant_type", "refresh_token"),
                        ("client_id", XBOX_CLIENT),
                        ("scope", XBOX_SCOPE),
                        ("refresh_token", refresh),
                    ],
                    Some(refresh),
                )
                .await?
            }
            AccountProvider::Epic => {
                self.epic_token(&[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh),
                    ("token_type", "eg1"),
                ])
                .await?
            }
            _ => return Err(fail(ErrorCode::AccessDenied)),
        };
        preserve_session_fields(&mut renewed, session);
        Ok(renewed)
    }
    pub async fn library(
        &self,
        provider: AccountProvider,
        session: &Value,
        cached: &[Value],
    ) -> Result<AccountLibrary, CoreError> {
        match provider {
            AccountProvider::Psn => {
                let profile = bytes(
                    self.get(
                        "https://us-prof.np.community.playstation.net/userProfile/v1/users/me/profile2?fields=accountId,onlineId,avatarUrls",
                        session,
                        provider,
                    )?,
                    LIMIT,
                )
                .await?;
                let mut p = accounts::parse_psn_profile(&profile)?;
                safe_id(&p.account_id)?;
                if let Ok(req) = self.get(
                    format!(
                        "https://m.np.playstation.com/api/userProfile/v1/internal/users/{}/profiles",
                        p.account_id
                    ),
                    session,
                    provider,
                ) {
                    if let Ok(detail) = bytes(req, LIMIT).await {
                        if let Ok(Some(https_avatar)) = accounts::parse_psn_profile_picture(&detail)
                        {
                            p.avatar_url = Some(https_avatar);
                        }
                    }
                }
                let rows = self
                    .pages(
                        provider,
                        session,
                        "https://m.np.playstation.com/api/trophy/v1/users/me/trophyTitles?limit=800",
                        "trophyTitles",
                    )
                    .await?;
                let titles = accounts::parse_psn_trophy_titles(
                    &json!({"trophyTitles":rows}).to_string().into_bytes(),
                )?;
                Ok(AccountLibrary {
                    account_id: p.account_id,
                    display_name: p.display_name,
                    avatar_url: p.avatar_url,
                    games: titles
                        .into_iter()
                        .map(|t| {
                            let service = match t.service.as_deref() {
                                Some("trophy2") => "trophy2",
                                Some("trophy") => "trophy",
                                _ if t.platform.as_deref().is_some_and(|pl| pl.contains("PS5")) => {
                                    "trophy2"
                                }
                                _ => "trophy",
                            };
                            json!({"source_id":t.title_id,"title":t.name,"cover_url":t.cover_url,"service":service})
                        })
                        .collect(),
                })
            }
            AccountProvider::Xbox => {
                let profile = bytes(self.get("https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag,GameDisplayPicRaw", session, provider)?, LIMIT).await?;
                let p = accounts::parse_xbox_profile(&profile)?;
                safe_id(&p.account_id)?;
                let titlehub_res = match self.get(
                    format!(
                        "https://titlehub.xboxlive.com/users/xuid({})/titles/titlehistory/decoration/achievement,image",
                        p.account_id
                    ),
                    session,
                    provider,
                ) {
                    Ok(req) => bytes(req, LIMIT)
                        .await
                        .and_then(|raw| accounts::parse_xbox_title_history(&raw)),
                    Err(e) => Err(e),
                };
                let history_res = self
                    .pages(
                        provider,
                        session,
                        &format!(
                            "https://achievements.xboxlive.com/users/xuid({})/history/titles",
                            p.account_id
                        ),
                        "titles",
                    )
                    .await
                    .and_then(|rows| {
                        accounts::parse_xbox_title_history(
                            &json!({"titles":rows}).to_string().into_bytes(),
                        )
                    });
                let games = match (titlehub_res, history_res) {
                    (Ok(titlehub), Ok(history)) => {
                        let mut merged = std::collections::BTreeMap::new();
                        for g in history {
                            merged.insert(g.title_id.clone(), g);
                        }
                        for g in titlehub {
                            merged.insert(g.title_id.clone(), g);
                        }
                        merged.into_values().collect::<Vec<_>>()
                    }
                    (Ok(titlehub), Err(_)) => titlehub,
                    (Err(_), Ok(history)) => history,
                    (Err(err), Err(_)) => return Err(err),
                };
                Ok(AccountLibrary {
                    account_id: p.account_id,
                    display_name: p.display_name,
                    avatar_url: p.avatar_url,
                    games: games
                        .into_iter()
                        .map(|g| json!({"source_id":g.title_id,"title":g.name,"cover_url":g.cover_url}))
                        .collect(),
                })
            }
            AccountProvider::Epic => {
                let account_id = safe_id(field(session, "account_id")?)?.to_owned();
                let rows = self.pages(provider, session, "https://library-service.live.use1a.on.epicgames.com/library/api/public/items?includeMetadata=true", "records").await?;
                let rows = self.epic_library_metadata(session, rows, cached).await?;
                let games = accounts::parse_epic_library_items(
                    &json!({"records":rows}).to_string().into_bytes(),
                )?;
                Ok(AccountLibrary {
                    account_id,
                    display_name: session
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or("Epic Games")
                        .to_owned(),
                    avatar_url: None,
                    games: epic_library_rows(games),
                })
            }
            _ => Err(fail(ErrorCode::InvalidArgument)),
        }
    }
    async fn epic_library_metadata(
        &self,
        session: &Value,
        rows: Vec<Value>,
        cached: &[Value],
    ) -> Result<Vec<Value>, CoreError> {
        let cached: std::collections::BTreeMap<_, _> = cached
            .iter()
            .filter_map(|g| Some((g["source_id"].as_str()?, g)))
            .collect();
        let mut groups: std::collections::BTreeMap<String, Vec<Value>> =
            std::collections::BTreeMap::new();
        let mut result = Vec::new();
        let mut total = 0;
        let mut push = |row: Value| -> Result<(), CoreError> {
            total += row.to_string().len();
            if total > LIMIT {
                return Err(fail(ErrorCode::Corrupt));
            }
            result.push(row);
            Ok(())
        };
        for mut row in rows {
            if row["namespace"] == "ue"
                || row["sandboxType"] == "PRIVATE"
                || row.get("appName").is_none()
            {
                continue;
            }
            let app = safe_id(field(&row, "appName")?)?;
            let catalog_id = safe_id(field(&row, "catalogItemId")?)?;
            let namespace = safe_id(field(&row, "namespace")?)?.to_owned();
            if let Some(old) = cached
                .get(catalog_id)
                .filter(|old| old["service"] == namespace && old["app_name"] == app)
            {
                row["title"] = old["title"].clone();
                row["coverUrl"] = old["cover_url"].clone();
                row["itemType"] = json!("game");
                push(row)?;
                continue;
            }
            groups.entry(namespace).or_default().push(row);
        }
        // The catalog bulk endpoint is namespace-scoped. Batch IDs, rather than making
        // a second request for every item; accepted game metadata is reused next sync.
        for (namespace, rows) in groups {
            for chunk in rows.chunks(100) {
                let mut url=Url::parse(&format!("https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace/{namespace}/bulk/items")).map_err(|_|fail(ErrorCode::InvalidArgument))?;
                {
                    let mut params = url.query_pairs_mut();
                    params.extend_pairs([
                        ("includeDLCDetails", "true"),
                        ("includeMainGameDetails", "true"),
                        ("country", "US"),
                        ("locale", "zh-CN"),
                    ]);
                    for row in chunk {
                        params.append_pair("id", field(row, "catalogItemId")?);
                    }
                }
                let metadata = value(self.get(url, session, AccountProvider::Epic)?).await?;
                for row in chunk {
                    let info = metadata
                        .get(field(row, "catalogItemId")?)
                        .ok_or_else(|| fail(ErrorCode::Corrupt))?;
                    let mut row = row.clone();
                    for key in ["title", "categories", "mainGameItem"] {
                        if let Some(v) = info.get(key) {
                            row[key] = v.clone();
                        }
                    }
                    row["coverUrl"] = info["keyImages"]
                        .as_array()
                        .and_then(|images| {
                            images
                                .iter()
                                .find(|v| {
                                    v["type"] == "DieselGameBox" || v["type"] == "DieselGameBoxTall"
                                })
                                .or_else(|| images.first())
                        })
                        .and_then(|v| v.get("url"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    push(row)?;
                }
            }
        }
        Ok(result)
    }
    async fn pages(
        &self,
        provider: AccountProvider,
        session: &Value,
        endpoint: &str,
        key: &str,
    ) -> Result<Vec<Value>, CoreError> {
        self.pages_with_version(provider, session, endpoint, key, "2")
            .await
    }
    async fn pages_with_version(
        &self,
        provider: AccountProvider,
        session: &Value,
        endpoint: &str,
        key: &str,
        xbox_contract_version: &str,
    ) -> Result<Vec<Value>, CoreError> {
        let base = Url::parse(endpoint).map_err(|_| fail(ErrorCode::InvalidArgument))?;
        let mut url = base.clone();
        let mut rows = Vec::new();
        let mut total_bytes = 0;
        let mut seen = BTreeSet::new();
        for _ in 0..1000 {
            let response = value(self.get_with_version(
                url.clone(),
                session,
                provider,
                xbox_contract_version,
            )?)
            .await?;
            total_bytes += response.to_string().len();
            if total_bytes > LIMIT {
                return Err(fail(ErrorCode::Corrupt));
            }
            let page = response[key]
                .as_array()
                .ok_or_else(|| fail(ErrorCode::Corrupt))?;
            if rows.len() + page.len() > 100_000 {
                return Err(fail(ErrorCode::Corrupt));
            }
            rows.extend(page.iter().cloned());
            let next = if provider == AccountProvider::Psn {
                response
                    .get("nextOffset")
                    .and_then(Value::as_u64)
                    .filter(|n| *n > 0)
                    .map(|n| ("offset", n.to_string()))
            } else {
                response
                    .pointer(if provider == AccountProvider::Epic {
                        "/responseMetadata/nextCursor"
                    } else {
                        "/pagingInfo/continuationToken"
                    })
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        (
                            if provider == AccountProvider::Epic {
                                "cursor"
                            } else {
                                "continuationToken"
                            },
                            s.to_owned(),
                        )
                    })
            };
            let Some((key, next)) = next else {
                return Ok(rows);
            };
            if next.len() > 4096 || !seen.insert(next.clone()) {
                return Err(fail(ErrorCode::Corrupt));
            }
            url = base.clone();
            url.query_pairs_mut().append_pair(key, &next);
        }
        Err(fail(ErrorCode::Corrupt))
    }
    pub async fn trophies(
        &self,
        provider: AccountProvider,
        session: &Value,
        account_id: &str,
        game: &Value,
    ) -> Result<PlatformTrophyCache, CoreError> {
        let id = safe_id(field(game, "source_id")?)?;
        safe_id(account_id)?;
        let mut cache = PlatformTrophyCache {
            schema: 1,
            provider,
            account_id: account_id.to_owned(),
            game_id: format!("{}:{id}", trophies::provider_key(provider)),
            title: field(game, "title")?.to_owned(),
            cover_url: game
                .get("cover_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            fetched_at: chrono::Utc::now().timestamp_millis(),
            platinum_awarded: false,
            platinum_awarded_at: None,
            items: vec![],
        };
        match provider {
            AccountProvider::Psn => {
                let service = if game["service"] == "trophy2" {
                    "trophy2"
                } else {
                    "trophy"
                };
                let base = format!("https://m.np.playstation.com/api/trophy/v1/npCommunicationIds/{id}/trophyGroups/all/trophies?npServiceName={service}");
                let definitions = self.pages(provider, session, &base, "trophies").await?;
                let states = self.pages(provider,session,&format!("https://m.np.playstation.com/api/trophy/v1/users/{account_id}/npCommunicationIds/{id}/trophyGroups/all/trophies?npServiceName={service}"),"trophies").await?;
                let states: std::collections::BTreeMap<_, _> = states
                    .into_iter()
                    .map(|v| (v["trophyId"].to_string(), v))
                    .collect();
                let merged: Vec<_> = definitions
                    .into_iter()
                    .map(|mut d| {
                        if let Some(s) = states.get(&d["trophyId"].to_string()) {
                            for k in ["earned", "earnedDateTime", "trophyEarnedRate"] {
                                if let Some(v) = s.get(k) {
                                    d[k] = v.clone();
                                }
                            }
                        }
                        d
                    })
                    .collect();
                let details = accounts::parse_psn_trophy_details(
                    json!({"trophies":merged}).to_string().as_bytes(),
                )?;
                cache.items = details.items;
                cache.platinum_awarded = details.platinum_awarded;
                cache.platinum_awarded_at = details.platinum_awarded_at;
            }
            AccountProvider::Xbox => {
                let rows = self
                    .pages_with_version(
                        provider,
                        session,
                        &format!(
                            "https://achievements.xboxlive.com/users/xuid({account_id})/achievements?titleId={id}&maxItems=100"
                        ),
                        "achievements",
                        "4",
                    )
                    .await?;
                cache.items = accounts::parse_xbox_achievements(
                    json!({"achievements":rows}).to_string().as_bytes(),
                )?;
                if cache.items.is_empty() {
                    return Err(fail(ErrorCode::NotFound));
                }
                completion_platinum(&mut cache);
            }
            AccountProvider::Epic => {
                let namespace = safe_id(field(game, "service")?)?;
                // Launcher account GraphQL, not product-scoped EOS client APIs.
                let defs = self
                    .epic_graphql(
                        session,
                        "query($sandboxId:String!,$locale:String!){Achievement{productAchievementsRecordBySandbox(sandboxId:$sandboxId,locale:$locale){achievements{achievement{name hidden unlockedDisplayName lockedDisplayName unlockedDescription lockedDescription unlockedIconLink lockedIconLink XP rarity{percent}}}}}}",
                        json!({"sandboxId":namespace,"locale":"zh-CN"}),
                    )
                    .await?;
                let Some(record) = epic_graphql_data(
                    &defs,
                    "/data/Achievement/productAchievementsRecordBySandbox",
                )?
                else {
                    return Err(fail(ErrorCode::NotFound));
                };
                if record
                    .get("achievements")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty)
                {
                    return Err(fail(ErrorCode::NotFound));
                }
                let user = self
                    .epic_graphql(
                        session,
                        "query($epicAccountId:String!,$sandboxId:String!){PlayerAchievement{playerAchievementGameRecordsBySandbox(epicAccountId:$epicAccountId,sandboxId:$sandboxId){records{playerAchievements{playerAchievement{achievementName unlocked unlockDate}}}}}}",
                        json!({"epicAccountId":account_id,"sandboxId":namespace}),
                    )
                    .await?;
                let empty_user = json!({});
                let user_ref = if epic_graphql_data(
                    &user,
                    "/data/PlayerAchievement/playerAchievementGameRecordsBySandbox",
                )?
                .is_some()
                {
                    &user
                } else {
                    &empty_user
                };
                cache = epic_trophy_response(cache, &defs, user_ref)?;
            }
            _ => return Err(fail(ErrorCode::InvalidArgument)),
        }
        Ok(cache)
    }
    async fn epic_graphql(
        &self,
        session: &Value,
        query: &str,
        variables: Value,
    ) -> Result<Value, CoreError> {
        let raw = bytes(
            body(
                self.0
                    .post("https://launcher.store.epicgames.com/graphql")
                    .bearer_auth(field(session, "access_token")?)
                    .header(
                        "User-Agent",
                        "EpicGamesLauncher/14.0.8-22004686+++Portal+Release-Live",
                    ),
                json!({"query":query,"variables":variables}),
            ),
            LIMIT,
        )
        .await?;
        serde_json::from_slice(&raw).map_err(|_| fail(ErrorCode::Corrupt))
    }
    pub async fn image(
        &self,
        fs: &dyn StorageFs,
        root: &Path,
        url: &str,
        avatar: bool,
    ) -> Result<AssetDescriptor, CoreError> {
        image_url(url)?;
        if let Some(asset) = cached_image(fs, root, url, avatar)? {
            return Ok(asset);
        }
        let data = bytes(self.0.get(url), 2 * 1024 * 1024).await?;
        let extension = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if data.starts_with(b"\xff\xd8\xff") {
            "jpg"
        } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            "webp"
        } else {
            return Err(fail(ErrorCode::Corrupt));
        };
        fs.replace_synced_atomic(
            &image_dir(root, avatar).join(format!("{}.{extension}", image_hash(url))),
            &data,
        )?;
        cached_image(fs, root, url, avatar)?.ok_or_else(|| fail(ErrorCode::Io))
    }
}
fn preserve_session_fields(renewed: &mut Value, previous: &Value) {
    for key in ["refresh_token", "account_id", "displayName"] {
        if optional_field(renewed, key).is_none() {
            if let Some(prev) = optional_field(previous, key) {
                renewed[key] = json!(prev);
            }
        }
    }
}
fn with_expiry(value: Value) -> Value {
    let mut session = json!({});
    for key in ["access_token", "refresh_token", "account_id", "displayName"] {
        if let Some(v) = value.get(key).filter(|v| !v.is_null()) {
            session[key] = v.clone();
        }
    }
    if let Some(seconds) = value["expires_in"]
        .as_i64()
        .filter(|n| *n > 0 && *n <= 31_536_000)
    {
        session["expires_at"] =
            json!((chrono::Utc::now() + chrono::Duration::seconds(seconds)).to_rfc3339());
    }
    session
}
fn completion_platinum(cache: &mut PlatformTrophyCache) {
    cache.platinum_awarded = !cache.items.is_empty() && cache.items.iter().all(|i| i.unlocked);
    if cache.platinum_awarded {
        cache.platinum_awarded_at = cache
            .items
            .iter()
            .map(|i| i.unlocked_at)
            .collect::<Option<Vec<_>>>()
            .and_then(|v| v.into_iter().max())
            .and_then(chrono::DateTime::from_timestamp_millis);
    }
}
fn epic_trophy_response(
    mut cache: PlatformTrophyCache,
    definitions: &Value,
    user: &Value,
) -> Result<PlatformTrophyCache, CoreError> {
    let defs = definitions
        .pointer("/data/Achievement/productAchievementsRecordBySandbox/achievements")
        .and_then(Value::as_array)
        .ok_or_else(|| fail(ErrorCode::NotFound))?;
    let mut states = std::collections::BTreeMap::new();
    if let Some(records) = user
        .pointer("/data/PlayerAchievement/playerAchievementGameRecordsBySandbox/records")
        .and_then(Value::as_array)
    {
        for record in records {
            if let Some(achievements) = record.get("playerAchievements").and_then(Value::as_array) {
                for s in achievements {
                    let s = s.get("playerAchievement").unwrap_or(s);
                    if let Some(name) = optional_field(s, "achievementName") {
                        states.insert(name.to_owned(), s);
                    }
                }
            }
        }
    }
    let mut rows = Vec::new();
    for d in defs {
        let d = d.get("achievement").unwrap_or(d);
        let name = field(d, "name")?;
        let s = states.get(name);
        rows.push(json!({
            "achievementId": name,
            "lockedDisplayName": d["lockedDisplayName"],
            "unlockedDisplayName": d["unlockedDisplayName"],
            "lockedDescription": d["lockedDescription"],
            "unlockedDescription": d["unlockedDescription"],
            "isHidden": d["hidden"],
            "xp": d["XP"],
            "rarity": d.pointer("/rarity/percent"),
            "lockedIconURL": d["lockedIconLink"],
            "unlockedIconURL": d["unlockedIconLink"],
            "unlocked": s.and_then(|v| v["unlocked"].as_bool()).unwrap_or(false),
            "unlockTime": s.and_then(|v| v.get("unlockDate")),
        }));
    }
    cache.items =
        accounts::parse_epic_achievements(json!({"achievements":rows}).to_string().as_bytes())?;
    completion_platinum(&mut cache);
    Ok(cache)
}
fn image_url(value: &str) -> Result<Url, CoreError> {
    let url = Url::parse(value).map_err(|_| fail(ErrorCode::InvalidArgument))?;
    let allowed = url.host_str().is_some_and(|host| {
        [
            "image.api.playstation.com",
            "image.api.np.km.playstation.net",
            "avatar.api.np.km.playstation.net",
            "psnobj.prod.dl.playstation.net",
            "image.xboxlive.com",
            "images-eds-ssl.xboxlive.com",
            "store-images.s-microsoft.com",
            "cdn1.epicgames.com",
            "cdn2.unrealengine.com",
            "cdn2.epicgames.com",
            "shared-static-prod.epicgames.com",
        ]
        .contains(&host)
    });
    if !allowed
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
    {
        return Err(fail(ErrorCode::AccessDenied));
    }
    Ok(url)
}
fn image_hash(url: &str) -> String {
    Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn image_dir(root: &Path, avatar: bool) -> std::path::PathBuf {
    root.join("cache")
        .join(if avatar { "avatars" } else { "trophy_icons" })
}
pub fn cached_image(
    fs: &dyn StorageFs,
    root: &Path,
    url: &str,
    avatar: bool,
) -> Result<Option<AssetDescriptor>, CoreError> {
    image_url(url)?;
    let dir = image_dir(root, avatar);
    let hash = image_hash(url);
    for (ext, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("webp", "image/webp"),
    ] {
        let path = dir.join(format!("{hash}.{ext}"));
        let canonical_path = match fs.canonicalize(&path) {
            Ok(path) => path,
            Err(e) if e.code == ErrorCode::NotFound => continue,
            Err(e) => return Err(e),
        };
        let allowed_root = fs.canonicalize(&dir)?;
        if !allowed_root.starts_with(fs.canonicalize(root)?)
            || !canonical_path.starts_with(&allowed_root)
        {
            return Err(fail(ErrorCode::AccessDenied));
        }
        return Ok(Some(AssetDescriptor {
            canonical_path,
            allowed_root,
            kind: AssetKind::TrophyIcon,
            mime: mime.into(),
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn epic_completion_uses_nonempty_full_ordinary_unlocks() {
        let cache = PlatformTrophyCache {
            schema: 1,
            provider: AccountProvider::Epic,
            account_id: "account".into(),
            game_id: "epic:catalog".into(),
            title: "Game".into(),
            cover_url: None,
            fetched_at: 0,
            platinum_awarded: false,
            platinum_awarded_at: None,
            items: vec![],
        };
        let definitions = json!({"data":{"Achievement":{"productAchievementsRecordBySandbox":{"achievements":[{"achievement":{"name":"FIRST","lockedDisplayName":"First","unlockedDisplayName":"First"}},{"achievement":{"name":"LAST","lockedDisplayName":"Last","unlockedDisplayName":"Last"}}]}}}});
        let user = |last, awards| json!({"data":{"PlayerAchievement":{"playerAchievementGameRecordsBySandbox":{"records":[{"playerAchievements":[{"playerAchievement":{"achievementName":"FIRST","unlocked":true,"unlockDate":"2025-01-01T00:00:00Z"}},{"playerAchievement":{"achievementName":"LAST","unlocked":last,"unlockDate":if last {Some("2025-01-02T00:00:00Z")} else {None}}}],"playerAwards":awards}]}}}});
        let full =
            epic_trophy_response(cache.clone(), &definitions, &user(true, json!([]))).unwrap();
        let partial = epic_trophy_response(
            cache.clone(),
            &definitions,
            &user(
                false,
                json!([{"awardType":"platinum","unlockedDateTime":"2025-01-01T00:00:00Z"}]),
            ),
        )
        .unwrap();
        let empty=epic_trophy_response(cache,&json!({"data":{"Achievement":{"productAchievementsRecordBySandbox":{"achievements":[]}}}}),&user(false,json!([]))).unwrap();
        assert_eq!(
            (
                full.platinum_awarded,
                partial.platinum_awarded,
                empty.platinum_awarded
            ),
            (true, false, false)
        );
        assert_eq!(
            full.platinum_awarded_at.unwrap().timestamp_millis(),
            1735776000000
        );
        assert!(partial.platinum_awarded_at.is_none());
    }
    #[test]
    fn image_hosts_are_exact_https_without_userinfo() {
        for url in [
            "http://cdn1.epicgames.com/x",
            "https://user@cdn1.epicgames.com/x",
            "https://cdn1.epicgames.com.evil.test/x",
            "https://cdn1.epicgames.com:444/x",
        ] {
            assert!(image_url(url).is_err());
        }
        assert!(image_url("https://cdn1.epicgames.com/x").is_ok());
        assert!(image_url("https://shared-static-prod.epicgames.com/epic-achievements/x").is_ok());
    }
    #[test]
    fn expired_session_without_refresh_token_reports_access_denied_not_corrupt() {
        let client = PlatformAccountClient::new().unwrap();
        let expired_xbox = json!({
            "token": "xsts-token",
            "user_hash": "uhs",
            "account_id": "2535408657416137",
            "expires_at": "2020-01-01T00:00:00Z"
        });
        let err =
            futures_test_block_on(client.renew(AccountProvider::Xbox, &expired_xbox)).unwrap_err();
        assert_eq!(err.code, ErrorCode::AccessDenied);
    }
    #[test]
    fn preserve_session_fields_keeps_refresh_and_identity_when_omitted() {
        let prev = json!({
            "access_token": "old",
            "refresh_token": "keep-refresh",
            "account_id": "acc-1",
            "displayName": "Player"
        });
        let mut renewed = json!({ "access_token": "new" });
        preserve_session_fields(&mut renewed, &prev);
        assert_eq!(renewed["refresh_token"], "keep-refresh");
        assert_eq!(renewed["account_id"], "acc-1");
        assert_eq!(renewed["displayName"], "Player");
    }
    #[test]
    fn epic_graphql_data_handles_unplayed_not_found_and_auth_errors() {
        let auth_err = json!({
            "errors": [{"message": "Unauthorized", "status": 401}],
            "data": {"Achievement": {"productAchievementsRecordBySandbox": null}}
        });
        assert_eq!(
            epic_graphql_data(
                &auth_err,
                "/data/Achievement/productAchievementsRecordBySandbox"
            )
            .unwrap_err()
            .code,
            ErrorCode::AccessDenied
        );
        let not_found = json!({
            "errors": [{"message": "errors.com.epicgames.achievements.not_found"}],
            "data": {"Achievement": {"productAchievementsRecordBySandbox": null}}
        });
        assert!(epic_graphql_data(
            &not_found,
            "/data/Achievement/productAchievementsRecordBySandbox"
        )
        .unwrap()
        .is_none());
        let null_data = json!({
            "data": {"PlayerAchievement": {"playerAchievementGameRecordsBySandbox": null}}
        });
        assert!(epic_graphql_data(
            &null_data,
            "/data/PlayerAchievement/playerAchievementGameRecordsBySandbox"
        )
        .unwrap()
        .is_none());
        let rate_limited = json!({
            "errors": [{"message": "too_many_requests", "status": 429}],
            "data": null
        });
        assert_eq!(
            epic_graphql_data(
                &rate_limited,
                "/data/Achievement/productAchievementsRecordBySandbox"
            )
            .unwrap_err()
            .code,
            ErrorCode::Network
        );
    }
    #[test]
    fn epic_trophy_response_handles_unplayed_records_hidden_and_dotted_ids() {
        let cache = PlatformTrophyCache {
            schema: 1,
            provider: AccountProvider::Epic,
            account_id: "user".into(),
            game_id: "epic:game".into(),
            title: "Game".into(),
            cover_url: None,
            fetched_at: 0,
            platinum_awarded: false,
            platinum_awarded_at: None,
            items: vec![],
        };
        let defs = json!({
            "data": {
                "Achievement": {
                    "productAchievementsRecordBySandbox": {
                        "achievements": [
                            {
                                "achievement": {
                                    "name": "ACH.01",
                                    "hidden": false,
                                    "unlockedDisplayName": "First Step",
                                    "lockedDisplayName": "",
                                    "unlockedDescription": "Line 1\nLine 2",
                                    "lockedDescription": "",
                                    "unlockedIconLink": "https://shared-static-prod.epicgames.com/a.png",
                                    "lockedIconLink": "",
                                    "XP": 50,
                                    "rarity": {"percent": 15.5}
                                }
                            },
                            {
                                "achievement": {
                                    "name": "ACH:SECRET",
                                    "hidden": true,
                                    "unlockedDisplayName": "Secret Boss",
                                    "lockedDisplayName": null,
                                    "unlockedDescription": "Defeat secret boss",
                                    "lockedDescription": null,
                                    "unlockedIconLink": "https://shared-static-prod.epicgames.com/b.png",
                                    "lockedIconLink": null,
                                    "XP": 100,
                                    "rarity": {"percent": 2.0}
                                }
                            }
                        ]
                    }
                }
            }
        });
        for user in [
            json!({}),
            json!({"data": {"PlayerAchievement": {"playerAchievementGameRecordsBySandbox": null}}}),
            json!({"data": {"PlayerAchievement": {"playerAchievementGameRecordsBySandbox": {"records": null}}}}),
            json!({"data": {"PlayerAchievement": {"playerAchievementGameRecordsBySandbox": {"records": [{"playerAchievements": null}]}}}}),
        ] {
            let result = epic_trophy_response(cache.clone(), &defs, &user).unwrap();
            assert_eq!(result.items.len(), 2);
            assert!(!result.platinum_awarded);
            assert_eq!(result.items[0].api_name, "ACH.01");
            assert_eq!(result.items[0].name, "First Step");
            assert_eq!(result.items[0].description, "Line 1\nLine 2");
            assert!(!result.items[0].unlocked);
            assert_eq!(result.items[1].api_name, "ACH:SECRET");
            assert_eq!(result.items[1].name, "隐藏成就");
            assert!(result.items[1].hidden);
        }
    }
    fn futures_test_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }
    #[test]
    fn epic_launcher_definitions_join_account_unlocks_without_eos_credentials() {
        let cache = PlatformTrophyCache {
            schema: 1,
            provider: AccountProvider::Epic,
            account_id: "user".into(),
            game_id: "epic:game".into(),
            title: "Game".into(),
            cover_url: None,
            fetched_at: 0,
            platinum_awarded: false,
            platinum_awarded_at: None,
            items: vec![],
        };
        let result = epic_trophy_response(cache,&json!({"data":{"Achievement":{"productAchievementsRecordBySandbox":{"achievements":[{"achievement":{"name":"FIRST","lockedDisplayName":"First","unlockedDisplayName":"First","XP":100,"rarity":{"percent":1}}}]}}}}),&json!({"data":{"PlayerAchievement":{"playerAchievementGameRecordsBySandbox":{"records":[{"playerAwards":[{"awardType":"platinum","unlockedDateTime":"2025-01-01T00:00:00Z"}],"playerAchievements":[{"playerAchievement":{"achievementName":"FIRST","unlocked":true,"unlockDate":"2025-01-01T00:00:00Z"}}]}]}}}})).unwrap();
        assert!(result.items[0].unlocked && result.platinum_awarded);
        assert_eq!(result.items[0].tier, trophies::Tier::Gold);
    }
}
