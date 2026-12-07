use super::*;
use serde_json::Value;
use std::collections::BTreeSet;
fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}
fn string<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    field(v, key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// Epic manifests use the legacy JSON reader's comment and trailing-comma options.
fn compatible_json(input: &str) -> String {
    let mut chars = input.chars().peekable();
    let mut cleaned = String::with_capacity(input.len());
    let mut quoted = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if quoted {
            cleaned.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            cleaned.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for next in chars.by_ref() {
                if next == '\n' {
                    cleaned.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut last = '\0';
            let mut ended = false;
            for next in chars.by_ref() {
                if last == '*' && next == '/' {
                    ended = true;
                    break;
                }
                last = next;
            }
            if !ended {
                cleaned.push_str("/*");
            } else {
                cleaned.push(' ');
            }
        } else {
            cleaned.push(c);
        }
    }
    let mut chars = cleaned.chars().peekable();
    let mut out = String::with_capacity(cleaned.len());
    quoted = false;
    escaped = false;
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            out.push(c);
        } else if c == ','
            && chars
                .clone()
                .find(|c| !c.is_whitespace())
                .is_some_and(|next| next == '}' || next == ']')
        {
        } else {
            out.push(c);
        }
    }
    out
}

pub fn scan_epic(fs: &dyn StorageFs, manifests: &Path) -> ScanBatch {
    let mut batch = ScanBatch::new(Platform::Epic);
    let mut seen = BTreeSet::new();
    let list = match entries(fs, manifests) {
        Ok(v) => v,
        Err(e) if e.code == ErrorCode::NotFound => return batch,
        Err(e) => {
            batch.completeness = Completeness::Failed;
            batch.diagnostics.push(format!("Epic manifests: {e}"));
            return batch;
        }
    };
    for entry in list {
        if entry.is_dir
            || !entry
                .path
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.eq_ignore_ascii_case("item"))
        {
            continue;
        }
        let value: Value = match read_text(fs, &entry.path).and_then(|s| {
            serde_json::from_str::<Value>(&compatible_json(&s))
                .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Invalid Epic manifest", false))
        }) {
            Ok(v) if v.is_object() => v,
            Ok(_) => {
                batch.problem("Epic manifest is not an object");
                continue;
            }
            Err(e) => {
                batch.problem(format!("Epic manifest {}: {e}", entry.path.display()));
                continue;
            }
        };
        if field(&value, "bIsIncompleteInstall").and_then(Value::as_bool) == Some(true)
            || field(&value, "bIsApplication").and_then(Value::as_bool) == Some(false)
        {
            continue;
        }
        let (Some(name), Some(app), Some(location), Some(executable)) = (
            string(&value, "DisplayName"),
            string(&value, "AppName"),
            string(&value, "InstallLocation"),
            string(&value, "LaunchExecutable"),
        ) else {
            batch.problem("Epic manifest missing required fields");
            continue;
        };
        if string(&value, "MainGameAppName").is_some_and(|main| !main.eq_ignore_ascii_case(app))
            || app.to_ascii_lowercase().starts_with("ue_")
        {
            continue;
        }
        if let Some(categories) = field(&value, "AppCategories").and_then(Value::as_array) {
            let has = |x: &str| {
                categories
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|s| s.eq_ignore_ascii_case(x))
            };
            if (has("engines") || has("plugins")) && !has("games") {
                continue;
            }
        }
        let Some(catalog_id) = string(&value, "CatalogItemId") else {
            batch.problem(format!("Epic manifest {app}: missing CatalogItemId"));
            continue;
        };
        let Some(namespace) = string(&value, "CatalogNamespace") else {
            batch.problem(format!("Epic manifest {app}: missing CatalogNamespace"));
            continue;
        };
        if safe_relative(executable).is_none() {
            batch.problem(format!("Epic manifest {app}: unsafe executable"));
            continue;
        }
        let id = GameId(format!("epic:{catalog_id}"));
        if !seen.insert(id.clone()) {
            continue;
        }
        batch.games.push(GameFact {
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
            id,
            platform: Platform::Epic,
            source_id: catalog_id.into(),
            title: name.into(),
            tags: vec![],
            installed: true,
            install_root: Some(location.into()),
            install_bytes: field(&value, "InstallSize").and_then(Value::as_u64),
            launch: LaunchMetadata::Epic {
                namespace: namespace.into(),
                catalog_item_id: catalog_id.into(),
                app_name: app.into(),
            },
            assets: BTreeMap::new(),
        });
    }
    batch
}
