//! Read-only import of standalone schema 1. The host serializes migration with other writers.
use crate::{
    catalog::{Catalog, GameFact, GameOverride, LaunchMetadata, ManualGame},
    error::{CoreError, ErrorCode},
    ids::GameId,
    ports::{Platform, StorageFs},
    settings::{validate_patch, SettingsPatch, StoredSettings},
    storage_io::{self, Document, DOCUMENT_SIZE_LIMIT},
    time::UtcMillis,
    trophies::{Tier, TrophyCache, TrophyItem},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationRecord {
    pub schema: u32,
    pub completed_at: UtcMillis,
    pub imported_sources: Vec<String>,
    pub diagnostics: Vec<String>,
    pub unresolved_overrides: BTreeMap<String, Value>,
}
impl Document for MigrationRecord {
    fn schema(&self) -> u32 {
        self.schema
    }
}

/// Contains source-derived values only. Credentials are redacted by StoredSettings' Debug.
#[derive(Debug, Clone)]
pub struct ImportPlan {
    source_root: PathBuf,
    target_root: PathBuf,
    settings: Option<StoredSettings>,
    catalog: Catalog,
    trophies: Vec<TrophyCache>,
    sources: Vec<String>,
    diagnostics: Vec<String>,
    unresolved: BTreeMap<String, Value>,
    completed_at: UtcMillis,
    /// Transient provenance: an import may repair this backup before startup loads it.
    pub catalog_recovered_from_backup: bool,
}
fn error(code: ErrorCode, text: &str) -> CoreError {
    CoreError::new(code, text, false)
}
fn corrupt() -> CoreError {
    error(ErrorCode::Corrupt, "Invalid standalone document")
}
fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}
fn string<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    field(v, key)?.as_str()
}
fn boolean(v: &Value, key: &str, default: bool) -> bool {
    field(v, key).and_then(Value::as_bool).unwrap_or(default)
}
fn number(v: &Value, key: &str) -> u64 {
    field(v, key).and_then(Value::as_u64).unwrap_or(0)
}
fn timestamp(v: &Value, key: &str) -> Result<Option<i64>, CoreError> {
    match field(v, key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let date = chrono::DateTime::parse_from_rfc3339(s)
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
                        .map(|v| v.and_utc().fixed_offset())
                })
                .map_err(|_| corrupt())?;
            Ok(Some(date.timestamp_millis()))
        }
        _ => Err(corrupt()),
    }
}
/// Strip .NET-compatible comments and trailing commas while leaving string literals untouched.
fn compatible_json(bytes: &[u8]) -> Result<Value, CoreError> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let mut clean = Vec::with_capacity(bytes.len());
    let (mut i, mut quoted, mut escaped) = (0, false, false);
    while i < bytes.len() {
        let c = bytes[i];
        if quoted {
            clean.push(c);
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                quoted = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            quoted = true;
            clean.push(c);
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            clean.push(b' ');
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 == bytes.len() {
                return Err(corrupt());
            }
            i += 2;
            clean.push(b' ');
            continue;
        }
        clean.push(c);
        i += 1;
    }
    let mut out = Vec::with_capacity(clean.len());
    let (mut q, mut esc) = (false, false);
    for (i, &c) in clean.iter().enumerate() {
        if q {
            out.push(c);
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                q = false;
            }
            continue;
        }
        if c == b'"' {
            q = true;
            out.push(c);
            continue;
        }
        if c == b','
            && clean[i + 1..]
                .iter()
                .copied()
                .find(|c| !c.is_ascii_whitespace())
                .is_some_and(|c| c == b']' || c == b'}')
        {
            continue;
        }
        out.push(c);
    }
    let v: Value = serde_json::from_slice(&out).map_err(|_| corrupt())?;
    let schema = field(&v, "schema")
        .and_then(Value::as_u64)
        .ok_or_else(corrupt)?;
    if schema > 1 {
        return Err(error(
            ErrorCode::FutureSchema,
            "Standalone schema is newer than supported",
        ));
    }
    if schema != 1 {
        return Err(error(
            ErrorCode::Unsupported,
            "Standalone schema is unsupported",
        ));
    }
    Ok(v)
}
fn read_source(fs: &dyn StorageFs, path: &Path, limit: usize) -> Result<Option<Value>, CoreError> {
    match fs.read_limited(path, limit) {
        Ok(b) => compatible_json(&b).map(Some),
        Err(e) if e.code == ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn read_target<T: Document>(fs: &dyn StorageFs, path: &Path) -> Result<Option<T>, CoreError> {
    Ok(read_target_with_source(fs, path)?.map(|(value, _)| value))
}
fn read_target_with_source<T: Document>(
    fs: &dyn StorageFs,
    path: &Path,
) -> Result<Option<(T, storage_io::DocumentSource)>, CoreError> {
    // Preflight is read-only, including corrupt targets. save_document handles backups at commit.
    fn one<T: Document>(fs: &dyn StorageFs, p: &Path) -> Result<Option<T>, CoreError> {
        let b = match fs.read_limited(p, DOCUMENT_SIZE_LIMIT) {
            Ok(b) => b,
            Err(e) if e.code == ErrorCode::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let h: storage_io::DocumentHeader = serde_json::from_slice(&b).map_err(|_| corrupt())?;
        if h.schema > 1 {
            return Err(error(
                ErrorCode::FutureSchema,
                "Target schema is newer than supported",
            ));
        }
        if h.schema != 1 {
            return Err(corrupt());
        }
        let v: T = serde_json::from_slice(&b).map_err(|_| corrupt())?;
        if v.schema() != 1 {
            return Err(corrupt());
        }
        Ok(Some(v))
    }
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    let primary = match one(fs, path) {
        Ok(Some(value)) => {
            if let Err(e) = one::<T>(fs, Path::new(&name)) {
                if e.code == ErrorCode::FutureSchema {
                    return Err(e);
                }
            }
            return Ok(Some((value, storage_io::DocumentSource::Primary)));
        }
        Ok(None) => None,
        Err(e) if e.code == ErrorCode::Corrupt => Some(e),
        Err(e) => return Err(e),
    };
    match one(fs, Path::new(&name))? {
        Some(value) => Ok(Some((value, storage_io::DocumentSource::Backup))),
        None => match primary {
            Some(error) => Err(error),
            None => Ok(None),
        },
    }
}
fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && s.bytes().any(|c| c != b'0')
}
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
fn local_id(s: &str) -> GameId {
    if uuid(s) {
        return GameId(format!("local:{}", s.to_ascii_lowercase()));
    }
    let h = Sha256::digest(s.as_bytes());
    GameId(format!("local:{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",h[0],h[1],h[2],h[3],h[4],h[5],h[6],h[7],h[8],h[9],h[10],h[11],h[12],h[13],h[14],h[15]))
}
fn map_key(key: &str, facts: &BTreeMap<GameId, GameFact>) -> Option<GameId> {
    let mut p = key.splitn(3, ':');
    let platform = p.next()?;
    let _source = p.next()?;
    let id = p.next()?;
    if id.is_empty() {
        return None;
    }
    if platform.eq_ignore_ascii_case("steam") && digits(id) {
        return Some(GameId(format!("steam:{id}")));
    }
    if platform.eq_ignore_ascii_case("xbox") {
        return Some(GameId(format!("xbox:{id}")));
    }
    if platform.eq_ignore_ascii_case("local") {
        return Some(local_id(id));
    }
    if platform.eq_ignore_ascii_case("epic") {
        let mut matches = facts.values().filter_map(|f| match &f.launch {
            LaunchMetadata::Epic { app_name, .. } if app_name.eq_ignore_ascii_case(id) => {
                Some(f.id.clone())
            }
            _ => None,
        });
        let first = matches.next()?;
        if matches.next().is_none() {
            return Some(first);
        }
    }
    None
}
fn source_settings(v: &Value) -> Result<StoredSettings, CoreError> {
    let mut s = StoredSettings {
        enable_sdl_gamepad: boolean(v, "enableSdlGamepad", true),
        auto_sync_owned_steam: boolean(v, "autoSyncOwnedSteam", false),
        ..Default::default()
    };
    s.platform_sources.steam = boolean(v, "scanSteam", true);
    s.platform_sources.epic = boolean(v, "scanEpic", true);
    s.platform_sources.xbox = boolean(v, "scanXbox", true);
    s.credentials.steam_api_key = string(v, "steamApiKey")
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    s.credentials.steam_id64 = string(v, "steamId64")
        .filter(|s| s.len() == 17 && digits(s))
        .map(str::to_owned);
    validate_patch(&s, &SettingsPatch::default())
}
// Parse the legacy Windows command line into the argument vector passed to CreateProcess.
fn windows_arguments(input: &str) -> Result<Vec<String>, CoreError> {
    let chars: Vec<char> = input.chars().collect();
    let mut result = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
            i += 1;
        }
        if i == chars.len() {
            break;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while i < chars.len() {
            if !quoted && (chars[i] == ' ' || chars[i] == '\t') {
                break;
            }
            let mut slashes = 0;
            while i < chars.len() && chars[i] == '\\' {
                slashes += 1;
                i += 1;
            }
            if i < chars.len() && chars[i] == '"' {
                for _ in 0..slashes / 2 {
                    arg.push('\\');
                }
                if slashes % 2 == 1 {
                    arg.push('"');
                } else if quoted && i + 1 < chars.len() && chars[i + 1] == '"' {
                    arg.push('"');
                    i += 1;
                } else {
                    quoted = !quoted;
                }
                i += 1;
            } else {
                for _ in 0..slashes {
                    arg.push('\\');
                }
                if i < chars.len() && (quoted || (chars[i] != ' ' && chars[i] != '\t')) {
                    arg.push(chars[i]);
                    i += 1;
                }
            }
        }
        if quoted {
            return Err(error(
                ErrorCode::Corrupt,
                "Unterminated manual-game argument quote",
            ));
        }
        result.push(arg);
    }
    Ok(result)
}
fn import_catalog(v: &Value, existing: &Catalog, plan: &mut ImportPlan) -> Result<(), CoreError> {
    let mut paths: BTreeMap<String, GameId> = existing
        .manual_games
        .values()
        .map(|g| {
            (
                g.canonical_executable.replace('/', "\\").to_lowercase(),
                g.id.clone(),
            )
        })
        .collect();
    let mut local_mapping = BTreeMap::new();
    if let Some(manual) = field(v, "manualGames") {
        for item in manual.as_array().ok_or_else(corrupt)? {
            let (Some(id), Some(title), Some(exe)) = (
                string(item, "id"),
                string(item, "title"),
                string(item, "executablePath"),
            ) else {
                return Err(corrupt());
            };
            if id.trim().is_empty() || title.trim().is_empty() || exe.trim().is_empty() {
                return Err(corrupt());
            }
            let gid = local_id(id);
            let path_key = exe.replace('/', "\\").to_lowercase();
            if let Some(existing_id) = paths.get(&path_key) {
                local_mapping.insert(gid, existing_id.clone());
                continue;
            }
            if existing.facts.contains_key(&gid)
                || existing.manual_games.contains_key(&gid)
                || plan.catalog.facts.contains_key(&gid)
            {
                plan.unresolved.insert(format!("manual:{id}"), item.clone());
                plan.diagnostics
                    .push("Manual game ID conflicts with an existing entry".into());
                continue;
            }
            paths.insert(path_key, gid.clone());
            let work = string(item, "workingDirectory")
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let arguments = windows_arguments(string(item, "arguments").unwrap_or(""))?;
            let mut assets = BTreeMap::new();
            for (old, new) in [("coverPath", "cover"), ("backgroundPath", "background")] {
                if let Some(s) = string(item, old).filter(|s| !s.is_empty()) {
                    assets.insert(new.into(), s.into());
                }
            }
            let fact = GameFact {
                description: None,
                developers: vec![],
                publishers: vec![],
                release_date: None,
                metacritic: None,
                zh_supported: false,
                zh_audio: false,
                controller_support: None,
                modes: vec![],
                required_age: None,
                dlc_count: 0,
                id: gid.clone(),
                platform: Platform::Local,
                source_id: id.into(),
                title: title.into(),
                tags: vec![],
                installed: true,
                install_root: work.clone(),
                install_bytes: None,
                launch: LaunchMetadata::Local {
                    executable: exe.into(),
                    arguments,
                    working_directory: work,
                },
                assets,
            };
            plan.catalog.facts.entry(gid.clone()).or_insert(fact);
            plan.catalog
                .manual_games
                .entry(gid.clone())
                .or_insert(ManualGame {
                    id: gid,
                    canonical_executable: exe.into(),
                });
        }
    }
    if let Some(remote) = field(v, "remoteSteamGames") {
        for item in remote.as_array().ok_or_else(corrupt)? {
            let (Some(app), Some(name)) = (string(item, "appId"), string(item, "name")) else {
                return Err(corrupt());
            };
            if !digits(app) || name.trim().is_empty() {
                return Err(corrupt());
            }
            let id = GameId(format!("steam:{app}"));
            plan.catalog.facts.entry(id.clone()).or_insert(GameFact {
                description: None,
                developers: vec![],
                publishers: vec![],
                release_date: None,
                metacritic: None,
                zh_supported: false,
                zh_audio: false,
                controller_support: None,
                modes: vec![],
                required_age: None,
                dlc_count: 0,
                id: id.clone(),
                platform: Platform::Steam,
                source_id: app.into(),
                title: name.into(),
                tags: vec![],
                installed: false,
                install_root: None,
                install_bytes: None,
                launch: LaunchMetadata::Steam { app_id: app.into() },
                assets: BTreeMap::new(),
            });
            plan.catalog.overrides.entry(id).or_insert(GameOverride {
                total_seconds: number(item, "playtimeSeconds"),
                last_played_at: timestamp(item, "lastPlayedUtc")?,
                ..Default::default()
            });
        }
    }
    if let Some(overrides) = field(v, "overrides") {
        for (key, val) in overrides.as_object().ok_or_else(corrupt)? {
            if let Some(id) = map_key(key, &existing.facts) {
                let id = local_mapping.get(&id).cloned().unwrap_or(id);
                let entry = plan.catalog.overrides.entry(id).or_default();
                entry.favorite = boolean(val, "favorite", false);
                entry.hidden = boolean(val, "hidden", false);
                entry.total_seconds = entry.total_seconds.max(number(val, "playtimeSeconds"));
                entry.last_played_at = entry.last_played_at.max(timestamp(val, "lastActivityUtc")?);
            } else {
                plan.unresolved.insert(key.clone(), val.clone());
            }
        }
    }
    Ok(())
}
fn import_trophy(v: &Value, account: &str, filename: &str) -> Result<TrophyCache, CoreError> {
    let app = field(v, "appId")
        .and_then(|v| {
            v.as_u64()
                .map(|n| n.to_string())
                .or_else(|| v.as_str().map(str::to_owned))
        })
        .ok_or_else(corrupt)?;
    if !digits(&app) || app != filename {
        return Err(corrupt());
    }
    let fetched = timestamp(v, "fetchedAtUtc")?.ok_or_else(corrupt)?;
    let data = field(v, "data").ok_or_else(corrupt)?;
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    for old in field(data, "items")
        .and_then(Value::as_array)
        .ok_or_else(corrupt)?
    {
        let api = string(old, "apiName")
            .filter(|s| !s.is_empty())
            .ok_or_else(corrupt)?;
        if !seen.insert(api.to_lowercase()) {
            continue;
        }
        let unlocked = boolean(old, "unlocked", false);
        let percent = field(old, "globalPercent")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && (0.0..=100.0).contains(n));
        let tier = match percent {
            Some(n) if n <= 5.0 => Tier::Gold,
            Some(n) if n <= 20.0 => Tier::Silver,
            _ => Tier::Bronze,
        };
        items.push(TrophyItem {
            api_name: api.into(),
            name: string(old, "name").unwrap_or(api).into(),
            description: string(old, "description").unwrap_or("").into(),
            tier,
            hidden: boolean(old, "hidden", false),
            unlocked,
            unlocked_at: if unlocked {
                timestamp(old, "unlockTimeUtc")?
            } else {
                None
            },
            global_percent: percent,
            icon_url: string(old, "iconUrl")
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        });
    }
    let platinum = !items.is_empty() && items.iter().all(|i| i.unlocked);
    let platinum_time = if platinum && items.iter().all(|i| i.unlocked_at.is_some()) {
        items.iter().filter_map(|i| i.unlocked_at).max()
    } else {
        None
    };
    let known_unlocks = items
        .iter()
        .filter(|i| i.unlocked)
        .map(|i| i.api_name.to_lowercase())
        .collect();
    Ok(TrophyCache {
        schema: 1,
        steam_id64: account.into(),
        app_id: app,
        fetched_at: fetched,
        baseline_imported: true,
        items,
        platinum_awarded: platinum,
        platinum_awarded_at: platinum_time
            .map(|ms| chrono::DateTime::from_timestamp_millis(ms).ok_or_else(corrupt))
            .transpose()?,
        known_unlocks,
    })
}
/// Read all old files and build a plan; `source_root` is the old user-data root.
pub fn build_import_plan(
    fs: &dyn StorageFs,
    source_root: &Path,
    target_root: &Path,
    completed_at: UtcMillis,
) -> Result<ImportPlan, CoreError> {
    let old = source_root.join("standalone");
    if target_root == old || target_root.starts_with(&old) || old.starts_with(target_root) {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Source and target must be separate directories",
        ));
    }
    let mut plan = ImportPlan {
        source_root: old.clone(),
        target_root: target_root.into(),
        settings: None,
        catalog: Catalog::default(),
        trophies: vec![],
        sources: vec![],
        diagnostics: vec![],
        unresolved: BTreeMap::new(),
        completed_at,
        catalog_recovered_from_backup: false,
    };
    if read_target::<MigrationRecord>(fs, &target_root.join("migration.json"))?.is_some() {
        return Ok(plan);
    }
    let settings = read_source(fs, &old.join("settings.json"), 128 * 1024)?;
    let account = if let Some(ref v) = settings {
        let s = source_settings(v)?;
        let id = s.credentials.steam_id64.clone();
        plan.settings = Some(s);
        plan.sources.push("settings.json".into());
        id
    } else {
        None
    };
    let existing = match read_target_with_source::<Catalog>(fs, &target_root.join("catalog.json"))?
    {
        Some((catalog, source)) => {
            plan.catalog_recovered_from_backup = source == storage_io::DocumentSource::Backup;
            catalog
        }
        None => Catalog::default(),
    };
    if let Some(v) = read_source(fs, &old.join("catalog.json"), 16 * 1024 * 1024)? {
        import_catalog(&v, &existing, &mut plan)?;
        plan.sources.push("catalog.json".into());
    }
    let dir = old.join("trophies");
    let mut cursor = None;
    let mut cursors = BTreeSet::new();
    loop {
        let page = match fs.list_dir(&dir, cursor.as_deref(), 256) {
            Ok(p) => p,
            Err(e) if e.code == ErrorCode::NotFound => break,
            Err(e) => return Err(e),
        };
        for entry in page.entries {
            if entry.is_dir || entry.path.parent() != Some(dir.as_path()) {
                continue;
            }
            let Some(name) = entry.path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(app) = name.strip_suffix(".json").filter(|s| digits(s)) else {
                continue;
            };
            let source = read_source(fs, &entry.path, 8 * 1024 * 1024)?.ok_or_else(|| {
                error(
                    ErrorCode::NotFound,
                    "Trophy cache disappeared during import",
                )
            })?;
            if let Some(account) = &account {
                plan.trophies.push(import_trophy(&source, account, app)?);
                plan.sources.push(format!("trophies/{name}"));
            } else {
                plan.diagnostics
                    .push(format!("Trophy cache {name} awaits account attribution"));
            }
        }
        match page.next_cursor {
            Some(next) if cursors.insert(next.clone()) => cursor = Some(next),
            Some(_) => return Err(error(ErrorCode::Io, "Directory cursor repeated")),
            None => break,
        }
    }
    validate_import_plan(fs, &plan)?;
    Ok(plan)
}
/// Validate every destination before any target is written.
pub fn validate_import_plan(fs: &dyn StorageFs, plan: &ImportPlan) -> Result<(), CoreError> {
    if plan.target_root == plan.source_root
        || plan.target_root.starts_with(&plan.source_root)
        || plan.source_root.starts_with(&plan.target_root)
    {
        return Err(error(
            ErrorCode::InvalidArgument,
            "Source and target must be separate directories",
        ));
    }
    let _: Option<MigrationRecord> = read_target(fs, &plan.target_root.join("migration.json"))?;
    let _: Option<StoredSettings> = read_target(fs, &plan.target_root.join("settings.json"))?;
    let _: Option<Catalog> = read_target(fs, &plan.target_root.join("catalog.json"))?;
    for cache in &plan.trophies {
        if cache.steam_id64.len() != 17 || !digits(&cache.steam_id64) || !digits(&cache.app_id) {
            return Err(corrupt());
        }
        let existing: Option<TrophyCache> = read_target(
            fs,
            &plan
                .target_root
                .join("trophies")
                .join(&cache.steam_id64)
                .join(format!("{}.json", cache.app_id)),
        )?;
        if existing.is_some_and(|x| x.app_id != cache.app_id || x.steam_id64 != cache.steam_id64) {
            return Err(corrupt());
        }
    }
    // Ensure all planned documents are serializable and within the common storage limit.
    for v in [
        serde_json::to_vec(&plan.settings),
        serde_json::to_vec(&plan.catalog),
        serde_json::to_vec(&plan.unresolved),
    ] {
        if v.map_err(|_| corrupt())?.len() > DOCUMENT_SIZE_LIMIT {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Import plan exceeds document limit",
            ));
        }
    }
    for cache in &plan.trophies {
        if serde_json::to_vec(cache).map_err(|_| corrupt())?.len() > DOCUMENT_SIZE_LIMIT {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Import document exceeds size limit",
            ));
        }
    }
    Ok(())
}
/// Merge only missing targets and entries; the completion marker is written last.
pub fn apply_import_plan(fs: &dyn StorageFs, plan: &ImportPlan) -> Result<(), CoreError> {
    validate_import_plan(fs, plan)?;
    let marker = plan.target_root.join("migration.json");
    if read_target::<MigrationRecord>(fs, &marker)?.is_some() {
        return Ok(());
    }
    let settings_path = plan.target_root.join("settings.json");
    let settings = if read_target::<StoredSettings>(fs, &settings_path)?.is_none() {
        plan.settings.clone()
    } else {
        None
    };
    let catalog_path = plan.target_root.join("catalog.json");
    let mut catalog: Catalog = read_target(fs, &catalog_path)?.unwrap_or_default();
    let changed = !plan.catalog.facts.is_empty()
        || !plan.catalog.overrides.is_empty()
        || !plan.catalog.manual_games.is_empty();
    for (id, value) in &plan.catalog.facts {
        catalog
            .facts
            .entry(id.clone())
            .or_insert_with(|| value.clone());
    }
    for (id, value) in &plan.catalog.overrides {
        catalog
            .overrides
            .entry(id.clone())
            .or_insert_with(|| value.clone());
    }
    for (id, value) in &plan.catalog.manual_games {
        catalog
            .manual_games
            .entry(id.clone())
            .or_insert_with(|| value.clone());
    }
    let mut trophies = Vec::new();
    for cache in &plan.trophies {
        let path = plan
            .target_root
            .join("trophies")
            .join(&cache.steam_id64)
            .join(format!("{}.json", cache.app_id));
        if read_target::<TrophyCache>(fs, &path)?.is_none() {
            trophies.push((path, cache));
        }
    }
    let record = MigrationRecord {
        schema: 1,
        completed_at: plan.completed_at,
        imported_sources: plan.sources.clone(),
        diagnostics: plan.diagnostics.clone(),
        unresolved_overrides: plan.unresolved.clone(),
    };
    // Validate merged values and marker before committing any document.
    for bytes in [
        serde_json::to_vec(&settings),
        serde_json::to_vec(&catalog),
        serde_json::to_vec(&record),
    ] {
        if bytes.map_err(|_| corrupt())?.len() > DOCUMENT_SIZE_LIMIT {
            return Err(error(
                ErrorCode::InvalidArgument,
                "Import document exceeds size limit",
            ));
        }
    }
    if let Some(s) = settings {
        storage_io::save_document(fs, &settings_path, &s)?;
    }
    if changed {
        storage_io::save_document(fs, &catalog_path, &catalog)?;
    }
    for (path, cache) in trophies {
        storage_io::save_document(fs, &path, cache)?;
    }
    storage_io::save_document(fs, &marker, &record)
}
