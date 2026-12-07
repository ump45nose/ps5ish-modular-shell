//! Steam's bounded binary KeyValues format, used by the client achievement cache.
use super::{merge_steam_responses, TrophyItem};
use crate::{
    error::{CoreError, ErrorCode},
    ports::StorageFs,
    scanners::account_id32,
};
use std::{collections::BTreeMap, path::Path};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
enum Value {
    Object(BTreeMap<String, Value>),
    Text(String),
    Number(u32),
    Other,
}
impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(map) => map.get(&key.to_ascii_lowercase()),
            _ => None,
        }
    }
    fn object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
    fn number(&self) -> Option<u32> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }
}
fn corrupt() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "Invalid Steam binary data", false)
}
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: usize,
}
impl Parser<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], CoreError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(corrupt)?;
        let result = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(result)
    }
    fn string(&mut self) -> Result<String, CoreError> {
        let rest = &self.bytes[self.pos..];
        let len = rest.iter().position(|b| *b == 0).ok_or_else(corrupt)?;
        let s = std::str::from_utf8(self.take(len)?)
            .map_err(|_| corrupt())?
            .to_owned();
        self.take(1)?;
        Ok(s)
    }
    fn object(&mut self, depth: usize) -> Result<Value, CoreError> {
        if depth > MAX_DEPTH {
            return Err(corrupt());
        }
        let mut map = BTreeMap::new();
        loop {
            let ty = self.take(1)?[0];
            if ty == 8 {
                return Ok(Value::Object(map));
            }
            self.nodes += 1;
            if self.nodes > MAX_NODES {
                return Err(corrupt());
            }
            let name = self.string()?.to_ascii_lowercase();
            let value = match ty {
                0 => self.object(depth + 1)?,
                1 => Value::Text(self.string()?),
                2 => {
                    let data = self.take(4)?;
                    Value::Number(u32::from_le_bytes(data.try_into().map_err(|_| corrupt())?))
                }
                3 | 4 | 6 => {
                    self.take(4)?;
                    Value::Other
                }
                7 => {
                    self.take(8)?;
                    Value::Other
                }
                _ => return Err(corrupt()),
            };
            if map.insert(name, value).is_some() {
                return Err(corrupt());
            }
        }
    }
}
fn parse(bytes: &[u8]) -> Result<Value, CoreError> {
    if bytes.len() > MAX_BYTES {
        return Err(corrupt());
    }
    let mut parser = Parser {
        bytes,
        pos: 0,
        nodes: 0,
    };
    let value = parser.object(0)?;
    if parser.pos != bytes.len() {
        return Err(corrupt());
    }
    Ok(value)
}
fn localized(value: Option<&Value>) -> Option<&str> {
    let value = value?;
    value.text().or_else(|| {
        ["schinese", "tchinese", "english"]
            .iter()
            .find_map(|key| value.get(key).and_then(Value::text))
    })
}
fn icon(app_id: &str, value: Option<&Value>) -> Option<String> {
    let filename = value?.text()?;
    if filename.is_empty()
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
    {
        return None;
    }
    Some(format!(
        "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/{app_id}/{filename}"
    ))
}

/// Decode local schema and user bitfields, then reuse the Web API merge rules.
pub fn merge_local(
    schema: &[u8],
    user: Option<&[u8]>,
    app_id: &str,
    global: Option<&[u8]>,
) -> Result<Vec<TrophyItem>, CoreError> {
    if app_id.is_empty() || !app_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(corrupt());
    }
    let schema = parse(schema)?;
    let user = user.map(parse).transpose()?;
    let stats = schema
        .get(app_id)
        .and_then(|v| v.get("stats"))
        .and_then(Value::object)
        .ok_or_else(corrupt)?;
    let mut schemas = Vec::new();
    let mut players = Vec::new();
    for (stat_id, stat) in stats {
        let Some(bits) = stat.get("bits").and_then(Value::object) else {
            continue;
        };
        let user_stat = user
            .as_ref()
            .and_then(|v| v.get("cache"))
            .and_then(|v| v.get(stat_id));
        let mask = user_stat
            .and_then(|v| v.get("data"))
            .and_then(Value::number)
            .unwrap_or(0);
        for (bit, achievement) in bits {
            let Some(index) = bit.parse::<u32>().ok().filter(|v| *v < 32) else {
                continue;
            };
            let Some(name) = achievement
                .get("name")
                .and_then(Value::text)
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            let display = achievement.get("display");
            let unlocked = mask & (1u32 << index) != 0;
            let time = user_stat
                .and_then(|v| v.get("achievementtimes"))
                .and_then(|v| v.get(bit))
                .and_then(Value::number)
                .unwrap_or(0);
            schemas.push(serde_json::json!({"name":name,"displayName":localized(display.and_then(|v| v.get("name"))).unwrap_or(name),"description":localized(display.and_then(|v| v.get("desc"))).unwrap_or(""),"hidden":display.and_then(|v| v.get("hidden")).and_then(Value::number).unwrap_or(0),"icon":icon(app_id, display.and_then(|v| v.get("icon"))),"icongray":icon(app_id, display.and_then(|v| v.get("icon_gray")))}));
            players.push(serde_json::json!({"apiname":name,"achieved":unlocked,"unlocktime":time}));
        }
    }
    let schema = serde_json::to_vec(
        &serde_json::json!({"game":{"availableGameStats":{"achievements":schemas}}}),
    )
    .map_err(|_| corrupt())?;
    let player = serde_json::to_vec(
        &serde_json::json!({"playerstats":{"success":true,"achievements":players}}),
    )
    .map_err(|_| corrupt())?;
    merge_steam_responses(&player, &schema, global)
}

/// Return the display name from a local schema.
pub fn schema_title(schema: &[u8], app_id: &str) -> Result<Option<String>, CoreError> {
    let value = parse(schema)?;
    Ok(value
        .get(app_id)
        .and_then(|v| v.get("gamename"))
        .and_then(Value::text)
        .filter(|v| !v.is_empty())
        .map(str::to_owned))
}

pub fn read_local(
    fs: &dyn StorageFs,
    root: &Path,
    steam_id64: &str,
    app_id: &str,
    global: Option<&[u8]>,
) -> Result<Vec<TrophyItem>, CoreError> {
    read_local_inner(fs, root, steam_id64, app_id, global, false)
}

pub(super) fn read_local_with_user(
    fs: &dyn StorageFs,
    root: &Path,
    steam_id64: &str,
    app_id: &str,
    global: Option<&[u8]>,
) -> Result<Vec<TrophyItem>, CoreError> {
    read_local_inner(fs, root, steam_id64, app_id, global, true)
}

fn read_local_inner(
    fs: &dyn StorageFs,
    root: &Path,
    steam_id64: &str,
    app_id: &str,
    global: Option<&[u8]>,
    require_user: bool,
) -> Result<Vec<TrophyItem>, CoreError> {
    let account = account_id32(steam_id64).ok_or_else(corrupt)?;
    if app_id.is_empty() || !app_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(corrupt());
    }
    let dir = root.join("appcache").join("stats");
    let schema = fs.read_limited(
        &dir.join(format!("UserGameStatsSchema_{app_id}.bin")),
        MAX_BYTES,
    )?;
    let user = match fs.read_limited(
        &dir.join(format!("UserGameStats_{account}_{app_id}.bin")),
        MAX_BYTES,
    ) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.code == ErrorCode::NotFound && !require_user => None,
        Err(error) => return Err(error),
    };
    merge_local(&schema, user.as_deref(), app_id, global)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn obj(name: &str, body: &[u8]) -> Vec<u8> {
        let mut v = vec![0];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(body);
        v.push(8);
        v
    }
    fn text(name: &str, value: &str) -> Vec<u8> {
        let mut v = vec![1];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(value.as_bytes());
        v.push(0);
        v
    }
    fn number(name: &str, value: u32) -> Vec<u8> {
        let mut v = vec![2];
        v.extend(name.as_bytes());
        v.push(0);
        v.extend(value.to_le_bytes());
        v
    }
    #[test]
    fn schema_and_bitfield_match_client_format() {
        let display = obj(
            "display",
            &[
                obj(
                    "name",
                    &[text("english", "English"), text("schinese", "中文")].concat(),
                ),
                obj("desc", &text("english", "Description")),
                number("hidden", 1),
                text("icon", "abc.jpg"),
            ]
            .concat(),
        );
        let schema = [
            obj(
                "42",
                &obj(
                    "stats",
                    &obj(
                        "1",
                        &obj(
                            "bits",
                            &obj("0", &[text("name", "FIRST"), display].concat()),
                        ),
                    ),
                ),
            ),
            vec![8],
        ]
        .concat();
        let user = [
            obj(
                "cache",
                &obj(
                    "1",
                    &[
                        number("data", 1),
                        obj("AchievementTimes", &number("0", 123)),
                    ]
                    .concat(),
                ),
            ),
            vec![8],
        ]
        .concat();
        let items = merge_local(
            &schema,
            Some(&user),
            "42",
            Some(
                br#"{"achievementpercentages":{"achievements":[{"name":"FIRST","percent":3.0}]}}"#,
            ),
        )
        .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "中文");
        assert!(items[0].unlocked && items[0].hidden);
        assert_eq!(items[0].unlocked_at, Some(123000));
        assert_eq!(items[0].tier, super::super::Tier::Gold);
        for i in 0..schema.len() {
            assert!(parse(&schema[..i]).is_err());
        }
        assert!(parse(&[0, b'x', 0, 8]).is_err());
        assert!(parse(&vec![0; MAX_BYTES + 1]).is_err());
        let mut deep = Vec::new();
        for _ in 0..=MAX_DEPTH {
            deep.extend([0, b'x', 0]);
        }
        deep.extend(vec![8; MAX_DEPTH + 2]);
        assert!(parse(&deep).is_err());
    }

    #[test]
    fn optional_real_client_data() {
        let Some(root) = std::env::var_os("MODULAR_SHELL_TEST_STEAM_ROOT") else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        let accounts = crate::scanners::parse_loginusers(
            &std::fs::read_to_string(root.join("config/loginusers.vdf")).unwrap(),
        )
        .unwrap();
        let account = account_id32(&accounts[0].steam_id64).unwrap();
        let localconfig = std::fs::read_to_string(
            root.join("userdata")
                .join(account.to_string())
                .join("config/localconfig.vdf"),
        )
        .unwrap();
        let playtime = crate::scanners::parse_localconfig(&localconfig).unwrap();
        let stats = root.join("appcache/stats");
        let mut checked = 0;
        let mut achievements = 0;
        let mut unlocked = 0;
        for entry in std::fs::read_dir(&stats).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(app) = name
                .strip_prefix("UserGameStatsSchema_")
                .and_then(|s| s.strip_suffix(".bin"))
            else {
                continue;
            };
            let user = stats.join(format!("UserGameStats_{account}_{app}.bin"));
            if !user.exists() {
                continue;
            }
            let schema = std::fs::read(entry.path()).unwrap();
            let user = std::fs::read(user).unwrap();
            let items = merge_local(&schema, Some(&user), app, None)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            checked += 1;
            achievements += items.len();
            unlocked += items.iter().filter(|item| item.unlocked).count();
        }
        eprintln!("Real Steam data: {} accounts, {} playtime entries, {checked} schema/user pairs, {achievements} achievements, {unlocked} unlocked", accounts.len(), playtime.len());
        assert!(checked > 0 && achievements > 0);
    }
}
