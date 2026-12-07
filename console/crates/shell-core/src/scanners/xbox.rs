use super::*;
use crate::ports::{InstalledApp, InstalledAppsInspector};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use std::collections::BTreeSet;
#[derive(Default)]
struct Config {
    identity: String,
    display: String,
    cover: Vec<String>,
    hero: String,
    executables: Vec<Exe>,
}
#[derive(Default)]
struct Exe {
    id: String,
    name: String,
    family: String,
    dev: bool,
}
fn attr(e: &BytesStart<'_>, key: &str) -> Result<Option<String>, String> {
    for a in e.attributes().with_checks(true) {
        let a = a.map_err(|e| e.to_string())?;
        let name = a.key.local_name();
        if name.as_ref().eq_ignore_ascii_case(key) {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(|v| Some(v.into_owned()))
                .map_err(|e| e.to_string());
        }
    }
    Ok(None)
}
fn parse_config(text: &str) -> Result<Config, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut result = Config::default();
    let mut in_list = false;
    let mut depth = 0usize;
    let mut root_seen = false;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::DocType(_) | Event::GeneralRef(_) => {
                return Err("DTD or entity reference prohibited".into())
            }
            Event::Start(e) => {
                if depth == 0 && root_seen {
                    return Err("Multiple XML roots".into());
                }
                let local = e.local_name();
                let name = local.as_ref();
                if depth == 0 {
                    root_seen = true;
                }
                if name.eq_ignore_ascii_case("Identity") {
                    result.identity = attr(&e, "Name")?.unwrap_or_default();
                } else if name.eq_ignore_ascii_case("ShellVisuals") {
                    result.display = attr(&e, "DefaultDisplayName")?.unwrap_or_default();
                    for k in [
                        "Square480x480Logo",
                        "Square150x150Logo",
                        "StoreLogo",
                        "Square44x44Logo",
                    ] {
                        if let Some(v) = attr(&e, k)? {
                            result.cover.push(v);
                        }
                    }
                    result.hero = attr(&e, "SplashScreenImage")?.unwrap_or_default();
                } else if name.eq_ignore_ascii_case("ExecutableList") {
                    in_list = true;
                } else if name.eq_ignore_ascii_case("Executable") && in_list {
                    result.executables.push(Exe {
                        id: attr(&e, "Id")?.unwrap_or_default(),
                        name: attr(&e, "Name")?.unwrap_or_default(),
                        family: attr(&e, "TargetDeviceFamily")?.unwrap_or_default(),
                        dev: attr(&e, "IsDevOnly")?.is_some_and(|v| v.eq_ignore_ascii_case("true")),
                    });
                }
                depth += 1;
                if depth > 64 {
                    return Err("XML nesting limit exceeded".into());
                }
            }
            Event::End(e) => {
                if e.local_name()
                    .as_ref()
                    .eq_ignore_ascii_case("ExecutableList")
                {
                    in_list = false;
                }
                depth = depth.checked_sub(1).ok_or("Unexpected XML end")?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !root_seen || depth != 0 {
        return Err("Incomplete XML".into());
    }
    Ok(result)
}
fn path_eq(a: &Path, b: &Path) -> bool {
    path_string(a)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .eq_ignore_ascii_case(path_string(b).replace('/', "\\").trim_end_matches('\\'))
}
fn usable_name(s: &str) -> bool {
    !s.trim().is_empty() && !s.trim().to_ascii_lowercase().starts_with("ms-resource:")
}
fn asset(fs: &dyn StorageFs, config_dir: &Path, root: &Path, raw: &str) -> Option<String> {
    let relative = safe_relative(raw)?;
    within(fs, root, &config_dir.join(&relative))
        .or_else(|| within(fs, root, &root.join(relative)))
        .map(|p| path_string(&p))
}
pub fn scan_xbox(
    fs: &dyn StorageFs,
    inspector: &dyn InstalledAppsInspector,
    roots: &[PathBuf],
) -> ScanBatch {
    let mut batch = ScanBatch::new(Platform::Xbox);
    let apps = match inspector.list_current_user_apps() {
        Ok(a) => a,
        Err(e) => {
            batch.completeness = Completeness::Failed;
            batch.diagnostics.push(format!("Installed apps: {e}"));
            return batch;
        }
    };
    let mut dirs = Vec::new();
    for app in &apps {
        if let Some(p) = &app.install_location {
            dirs.push(p.clone());
        }
    }
    for root in roots {
        dirs.push(root.clone());
        match entries(fs, root) {
            Ok(list) => dirs.extend(list.into_iter().filter(|e| e.is_dir).map(|e| e.path)),
            Err(e) if e.code == ErrorCode::NotFound => {}
            Err(e) => batch.problem(format!("Xbox root: {e}")),
        }
    }
    let mut configs = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for dir in dirs {
        for config_dir in [dir.clone(), dir.join("Content")] {
            let path = config_dir.join("MicrosoftGame.config");
            if !configs.insert(path_string(&path).to_lowercase()) {
                continue;
            }
            let text = match read_text(fs, &path) {
                Ok(s) => s,
                Err(e) if e.code == ErrorCode::NotFound => continue,
                Err(e) => {
                    batch.problem(format!("Xbox config: {e}"));
                    continue;
                }
            };
            let config = match parse_config(&text) {
                Ok(v) => v,
                Err(e) => {
                    batch.problem(format!("Xbox XML: {e}"));
                    continue;
                }
            };
            let root = if config_dir
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.eq_ignore_ascii_case("Content"))
            {
                config_dir.parent().unwrap_or(&config_dir).to_path_buf()
            } else {
                config_dir.clone()
            };
            let matched: Option<&InstalledApp> = apps
                .iter()
                .find(|a| {
                    a.install_location
                        .as_ref()
                        .is_some_and(|p| path_eq(p, &root) || path_eq(p, &config_dir))
                })
                .or_else(|| {
                    apps.iter().find(|a| {
                        a.package_family
                            .rsplit_once('_')
                            .map(|(p, _)| p)
                            .unwrap_or(&a.package_family)
                            .eq_ignore_ascii_case(config.identity.trim())
                    })
                });
            let Some(app) = matched else {
                batch.problem("Xbox config has no matching installed package");
                continue;
            };
            let chosen = config
                .executables
                .iter()
                .filter(|e| !e.id.trim().is_empty())
                .filter(|e| {
                    app.aumids.is_empty()
                        || app.aumids.iter().any(|id| {
                            id.eq_ignore_ascii_case(&format!(
                                "{}!{}",
                                app.package_family.trim(),
                                e.id.trim()
                            ))
                        })
                })
                .min_by_key(|e| {
                    (
                        e.dev,
                        !(e.family.is_empty() || e.family.eq_ignore_ascii_case("PC")),
                        e.name.is_empty(),
                    )
                });
            let Some(exe) = chosen else {
                batch.problem("Xbox config has no executable");
                continue;
            };
            let expected = format!("{}!{}", app.package_family.trim(), exe.id.trim());
            let aumid = if app.aumids.is_empty() {
                expected
            } else if let Some(id) = app
                .aumids
                .iter()
                .find(|id| id.eq_ignore_ascii_case(&expected))
            {
                id.clone()
            } else {
                batch.problem("Xbox executable has no matching AUMID");
                continue;
            };
            let id = GameId(format!("xbox:{aumid}"));
            if !seen.insert(id.clone()) {
                continue;
            }
            let title = if usable_name(&config.display) {
                config.display.trim().to_owned()
            } else if usable_name(&app.display_name) {
                app.display_name.trim().to_owned()
            } else {
                root.file_name()
                    .and_then(|v| v.to_str())
                    .unwrap_or("Xbox Game")
                    .to_owned()
            };
            let mut assets = BTreeMap::new();
            if let Some(p) = config
                .cover
                .iter()
                .find_map(|p| asset(fs, &config_dir, &root, p))
            {
                assets.insert("cover".into(), p);
            }
            if let Some(p) = asset(fs, &config_dir, &root, &config.hero) {
                assets.insert("hero".into(), p);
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
                platform: Platform::Xbox,
                source_id: app.package_family.clone(),
                title,
                tags: vec![],
                installed: true,
                install_root: Some(path_string(&root)),
                install_bytes: None,
                launch: LaunchMetadata::Xbox { aumid },
                assets,
            });
        }
    }
    batch
}
