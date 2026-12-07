pub mod game_config;
pub mod playtime;

use crate::{
    error::{CoreError, ErrorCode},
    ids::{CollectionId, GameId, SessionId},
    ports::Platform,
    storage_io::Document,
    time::UtcMillis,
};
use game_config::GameConfig;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidArgument, message, false)
}
fn missing(message: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, message, false)
}

/// Scanner facts never contain user-owned values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFact {
    pub id: GameId,
    pub platform: Platform,
    pub source_id: String,
    pub title: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub developers: Vec<String>,
    #[serde(default)]
    pub publishers: Vec<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub metacritic: Option<u32>,
    #[serde(default)]
    pub zh_supported: bool,
    #[serde(default)]
    pub zh_audio: bool,
    #[serde(default)]
    pub controller_support: Option<String>,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub required_age: Option<u32>,
    #[serde(default)]
    pub dlc_count: u32,
    pub installed: bool,
    pub install_root: Option<String>,
    pub install_bytes: Option<u64>,
    pub launch: LaunchMetadata,
    pub assets: BTreeMap<String, String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "platform", rename_all = "snake_case")]
pub enum LaunchMetadata {
    Steam {
        app_id: String,
    },
    Epic {
        namespace: String,
        catalog_item_id: String,
        app_name: String,
    },
    Xbox {
        aumid: String,
    },
    Local {
        executable: String,
        arguments: Vec<String>,
        working_directory: Option<String>,
    },
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameOverride {
    pub favorite: bool,
    pub hidden: bool,
    pub title: Option<String>,
    pub assets: BTreeMap<String, String>,
    pub note: String,
    pub config: GameConfig,
    pub total_seconds: u64,
    pub last_played_at: Option<UtcMillis>,
    pub last_settled_session: Option<SessionId>,
    pub monthly_seconds: BTreeMap<String, u64>,
    pub hourly_seconds: BTreeMap<u8, u64>,
    pub history_start: Option<UtcMillis>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub members: BTreeSet<GameId>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualGame {
    pub id: GameId,
    pub canonical_executable: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Catalog {
    pub schema: u32,
    pub facts: BTreeMap<GameId, GameFact>,
    pub overrides: BTreeMap<GameId, GameOverride>,
    pub collections: BTreeMap<CollectionId, Collection>,
    pub manual_games: BTreeMap<GameId, ManualGame>,
}
impl Default for Catalog {
    fn default() -> Self {
        Self {
            schema: 1,
            facts: BTreeMap::new(),
            overrides: BTreeMap::new(),
            collections: BTreeMap::new(),
            manual_games: BTreeMap::new(),
        }
    }
}
impl Document for Catalog {
    fn schema(&self) -> u32 {
        self.schema
    }
}
fn check_id(fact: &GameFact) -> bool {
    let prefix = match fact.platform {
        Platform::Steam => "steam:",
        Platform::Epic => "epic:",
        Platform::Xbox => "xbox:",
        Platform::Local => "local:",
    };
    fact.id.0.starts_with(prefix) && fact.id.0.len() > prefix.len() && !fact.title.trim().is_empty()
}
/// A partial/failed batch may update discovered facts but cannot mark missing games uninstalled.
pub fn reconcile_scan(
    catalog: &mut Catalog,
    platform: Platform,
    complete: bool,
    facts: Vec<GameFact>,
) -> Result<(), CoreError> {
    let mut seen = BTreeSet::new();
    for fact in &facts {
        if fact.platform != platform || !check_id(fact) || !seen.insert(fact.id.clone()) {
            return Err(invalid("Invalid or duplicate scan fact"));
        }
    }
    if complete {
        for fact in catalog
            .facts
            .values_mut()
            .filter(|f| f.platform == platform && !seen.contains(&f.id))
        {
            fact.installed = false;
        }
    }
    for fact in facts {
        if !complete
            && !fact.installed
            && catalog.facts.get(&fact.id).is_some_and(|old| old.installed)
        {
            continue;
        }
        catalog.facts.insert(fact.id.clone(), fact);
    }
    Ok(())
}
fn existing<'a>(catalog: &'a mut Catalog, id: &GameId) -> Result<&'a mut GameOverride, CoreError> {
    if !catalog.facts.contains_key(id) {
        return Err(missing("Game not found"));
    }
    Ok(catalog.overrides.entry(id.clone()).or_default())
}
pub fn toggle_favorite(catalog: &mut Catalog, id: &GameId) -> Result<bool, CoreError> {
    let o = existing(catalog, id)?;
    o.favorite = !o.favorite;
    Ok(o.favorite)
}
pub fn set_hidden(catalog: &mut Catalog, id: &GameId, hidden: bool) -> Result<(), CoreError> {
    existing(catalog, id)?.hidden = hidden;
    Ok(())
}
pub fn hidden_ids(catalog: &Catalog) -> BTreeSet<GameId> {
    catalog
        .overrides
        .iter()
        .filter(|(_, o)| o.hidden)
        .map(|(id, _)| id.clone())
        .collect()
}
pub fn save_note(catalog: &mut Catalog, id: &GameId, note: String) -> Result<(), CoreError> {
    existing(catalog, id)?.note = note;
    Ok(())
}
pub fn upsert_collection(catalog: &mut Catalog, collection: Collection) -> Result<(), CoreError> {
    if collection.id.0.is_empty() || collection.name.trim().is_empty() {
        return Err(invalid("Invalid collection"));
    }
    if collection
        .members
        .iter()
        .any(|id| !catalog.facts.contains_key(id))
    {
        return Err(missing("Collection contains unknown game"));
    }
    catalog
        .collections
        .insert(collection.id.clone(), collection);
    Ok(())
}
pub fn delete_collection(catalog: &mut Catalog, id: &CollectionId) -> Result<(), CoreError> {
    catalog
        .collections
        .remove(id)
        .map(|_| ())
        .ok_or_else(|| missing("Collection not found"))
}
pub fn assign_collection(
    catalog: &mut Catalog,
    id: &CollectionId,
    game_id: &GameId,
    assigned: bool,
) -> Result<(), CoreError> {
    if !catalog.facts.contains_key(game_id) {
        return Err(missing("Game not found"));
    }
    let collection = catalog
        .collections
        .get_mut(id)
        .ok_or_else(|| missing("Collection not found"))?;
    if assigned {
        collection.members.insert(game_id.clone());
    } else {
        collection.members.remove(game_id);
    }
    Ok(())
}
/// Paths must already be canonicalized and verified by the caller's StorageFs.
/// Windows case and slash variants denote the same executable.
fn path_key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}
fn local_uuid(id: &GameId) -> bool {
    let Some(uuid) = id.0.strip_prefix("local:") else {
        return false;
    };
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
pub fn add_local_games(
    catalog: &mut Catalog,
    games: Vec<(ManualGame, GameFact)>,
) -> Result<Vec<GameId>, CoreError> {
    let mut ids = Vec::new();
    let mut known: BTreeMap<String, GameId> = catalog
        .manual_games
        .values()
        .map(|g| (path_key(&g.canonical_executable), g.id.clone()))
        .collect();
    let mut additions = Vec::new();
    for (manual, fact) in games {
        if manual.id != fact.id
            || fact.platform != Platform::Local
            || !check_id(&fact)
            || !local_uuid(&manual.id)
            || manual.canonical_executable.is_empty()
        {
            return Err(invalid("Invalid local game"));
        }
        match &fact.launch {
            LaunchMetadata::Local { executable, .. }
                if path_key(executable) == path_key(&manual.canonical_executable) => {}
            _ => return Err(invalid("Local executable mismatch")),
        }
        let key = path_key(&manual.canonical_executable);
        if let Some(id) = known.get(&key) {
            ids.push(id.clone());
            continue;
        }
        if catalog.facts.contains_key(&manual.id) || known.values().any(|id| id == &manual.id) {
            return Err(invalid("Duplicate local game ID"));
        }
        known.insert(key, manual.id.clone());
        ids.push(manual.id.clone());
        additions.push((manual, fact));
    }
    for (manual, fact) in additions {
        catalog.facts.insert(fact.id.clone(), fact);
        catalog.manual_games.insert(manual.id.clone(), manual);
    }
    Ok(ids)
}
