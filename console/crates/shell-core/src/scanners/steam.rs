use super::*;
use std::collections::BTreeSet;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamManifest {
    pub app_id: String,
    pub name: String,
    pub install_dir: String,
    pub state_flags: u64,
    pub size_on_disk: Option<u64>,
    pub last_played: Option<u64>,
    pub bytes_downloaded: Option<u64>,
    pub bytes_to_download: Option<u64>,
}
pub(super) fn valid_app_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok_and(|n| n > 0)
}
pub(super) fn excluded(id: &str, name: &str) -> bool {
    const IDS: &[&str] = &[
        "228980", "1070560", "1391110", "1628350", "1826330", "1493710", "1580130", "1887720",
        "2180100", "2348590", "2805730",
    ];
    let n = name.to_lowercase();
    IDS.contains(&id)
        || n.contains("steamworks common redistributables")
        || n.starts_with("steam linux runtime")
        || n.starts_with("proton ")
}
fn number(v: Option<&str>) -> Option<u64> {
    v.filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
}
pub fn parse_steam_manifest(s: &str) -> Result<SteamManifest, String> {
    let doc = vdf::parse(s)?;
    let app = doc.get("appstate").ok_or("Missing AppState")?;
    let app_id = app
        .string("appid")
        .filter(|v| valid_app_id(v))
        .ok_or("Invalid appid")?
        .to_owned();
    let name = app
        .string("name")
        .filter(|v| !v.trim().is_empty())
        .ok_or("Missing name")?
        .trim()
        .to_owned();
    let install_dir = app
        .string("installdir")
        .filter(|v| !v.is_empty())
        .ok_or("Missing installdir")?
        .to_owned();
    if safe_relative(&install_dir).is_none() {
        return Err("Unsafe install directory".into());
    }
    let state_flags = number(app.string("stateflags")).ok_or("Invalid state flags")?;
    Ok(SteamManifest {
        app_id,
        name,
        install_dir,
        state_flags,
        size_on_disk: number(app.string("sizeondisk")),
        last_played: number(app.string("lastplayed")),
        bytes_downloaded: number(app.string("bytesdownloaded")),
        bytes_to_download: number(app.string("bytestodownload")),
    })
}
fn assets(fs: &dyn StorageFs, cache: &Path, app_id: &str) -> BTreeMap<String, String> {
    let app = cache.join(app_id);
    let mut dirs = vec![app.clone()];
    if let Ok(children) = entries(fs, &app) {
        for child in children {
            if child.is_dir {
                dirs.push(child.path);
            }
        }
    }
    let mut result = BTreeMap::new();
    for (kind, names, flat) in [
        (
            "cover",
            vec![
                "library_capsule_schinese_2x.jpg".to_string(),
                "library_600x900_schinese_2x.jpg".to_string(),
                "library_capsule_2x.jpg".to_string(),
                "library_600x900_2x.jpg".to_string(),
                "library_capsule_schinese.jpg".to_string(),
                "library_600x900_schinese.jpg".to_string(),
                "library_capsule.jpg".to_string(),
                "library_600x900.jpg".to_string(),
                format!("{app_id}_library_600x900_schinese.jpg"),
                format!("{app_id}_library_600x900.jpg"),
                "header.jpg".to_string(),
            ],
            vec![
                format!("{app_id}_library_capsule_schinese_2x.jpg"),
                format!("{app_id}_library_600x900_schinese_2x.jpg"),
                format!("{app_id}_library_capsule_2x.jpg"),
                format!("{app_id}_library_600x900_2x.jpg"),
                format!("{app_id}_library_capsule_schinese.jpg"),
                format!("{app_id}_library_600x900_schinese.jpg"),
                format!("{app_id}_library_capsule.jpg"),
                format!("{app_id}_library_600x900.jpg"),
                format!("{app_id}_header.jpg"),
            ],
        ),
        (
            "hero",
            vec![
                "library_hero_schinese_2x.jpg".to_string(),
                "library_hero_2x.jpg".to_string(),
                "library_hero_schinese.jpg".to_string(),
                "library_hero.jpg".to_string(),
                format!("{app_id}_library_hero_schinese.jpg"),
                format!("{app_id}_library_hero.jpg"),
            ],
            vec![
                format!("{app_id}_library_hero_schinese_2x.jpg"),
                format!("{app_id}_library_hero_2x.jpg"),
                format!("{app_id}_library_hero_schinese.jpg"),
                format!("{app_id}_library_hero.jpg"),
            ],
        ),
    ] {
        let candidates = names
            .iter()
            .flat_map(|n| dirs.iter().map(move |dir| dir.join(n)))
            .chain(flat.iter().map(|n| cache.join(n)));
        if let Some(path) = candidates
            .filter_map(|path| within(fs, cache, &path))
            .next()
        {
            result.insert(kind.to_owned(), path_string(&path));
        }
    }
    result
}
pub fn scan_steam(fs: &dyn StorageFs, root: &Path) -> ScanBatch {
    let mut batch = ScanBatch::new(Platform::Steam);
    match fs.canonicalize(root) {
        Ok(_) => {}
        Err(e) if e.code == ErrorCode::NotFound => return batch,
        Err(e) => {
            batch.completeness = Completeness::Failed;
            batch.diagnostics.push(format!("Steam root: {e}"));
            return batch;
        }
    }
    let apps = root.join("steamapps");
    let folders = apps.join("libraryfolders.vdf");
    let mut roots = vec![root.to_path_buf()];
    match read_text(fs, &folders) {
        Ok(content) => {
            let (doc, error) = vdf::parse_lenient(&content);
            if let Some(e) = error {
                batch.problem(format!("libraryfolders.vdf: {e}"));
            }
            if let Some(libs) = doc.get("libraryfolders").and_then(|v| v.object()) {
                for (key, v) in libs {
                    if key.bytes().all(|b| b.is_ascii_digit()) {
                        if let Some(path) = v.text().or_else(|| v.string("path")) {
                            roots.push(PathBuf::from(path));
                        }
                    }
                }
            } else {
                batch.problem("libraryfolders.vdf: missing libraryfolders");
            }
        }
        Err(e) if e.code == ErrorCode::NotFound => {}
        Err(e) => batch.problem(format!("libraryfolders.vdf: {e}")),
    }
    let mut libraries = BTreeSet::new();
    let cache = root.join("appcache").join("librarycache");
    for library in roots {
        let key = match fs.canonicalize(&library) {
            Ok(p) => path_string(&p).replace('/', "\\").to_lowercase(),
            Err(e) if e.code == ErrorCode::NotFound => {
                batch.problem("Steam library missing");
                continue;
            }
            Err(e) => {
                batch.problem(format!("Steam library: {e}"));
                continue;
            }
        };
        if !libraries.insert(key) {
            continue;
        }
        let steamapps = library.join("steamapps");
        let list = match entries(fs, &steamapps) {
            Ok(list) => list,
            Err(e) if e.code == ErrorCode::NotFound && library == root => continue,
            Err(e) => {
                batch.problem(format!("Steam library contents: {e}"));
                continue;
            }
        };
        for entry in list {
            let name = entry
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if entry.is_dir || !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let manifest = match read_text(fs, &entry.path).and_then(|s| {
                parse_steam_manifest(&s).map_err(|e| CoreError::new(ErrorCode::Corrupt, e, false))
            }) {
                Ok(v) => v,
                Err(e) => {
                    batch.problem(format!("Steam manifest {}: {e}", entry.path.display()));
                    continue;
                }
            };
            if excluded(&manifest.app_id, &manifest.name) {
                continue;
            }
            if let Some(index) = batch
                .games
                .iter()
                .position(|g| g.source_id == manifest.app_id)
            {
                if batch.games[index].installed || manifest.state_flags & 4 == 0 {
                    continue;
                }
                batch.games.remove(index);
                batch
                    .downloads
                    .retain(|d| d.game_id.0 != format!("steam:{}", manifest.app_id));
            }
            let common = steamapps.join("common");
            let install_path =
                common.join(safe_relative(&manifest.install_dir).expect("validated"));
            let installed = manifest.state_flags & 4 != 0;
            let install_root = match within(fs, &common, &install_path) {
                Some(p) => Some(path_string(&p)),
                None => {
                    if installed {
                        batch.problem(format!(
                            "Steam installation missing or outside common: {}",
                            manifest.app_id
                        ));
                    }
                    None
                }
            };
            let id = GameId(format!("steam:{}", manifest.app_id));
            if !installed
                || manifest.state_flags & (2 | 1024) != 0
                || matches!((manifest.bytes_downloaded, manifest.bytes_to_download), (Some(a), Some(b)) if b > 0 && a < b)
            {
                batch.downloads.push(DownloadItem {
                    game_id: id.clone(),
                    kind: if installed {
                        DownloadKind::Update
                    } else {
                        DownloadKind::Install
                    },
                    state: format!("state_flags:{}", manifest.state_flags),
                    downloaded_bytes: manifest.bytes_downloaded,
                    total_bytes: manifest.bytes_to_download,
                    bytes_per_second: None,
                    eta_seconds: None,
                });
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
                platform: Platform::Steam,
                source_id: manifest.app_id.clone(),
                title: manifest.name,
                tags: vec![],
                installed,
                install_root,
                install_bytes: manifest.size_on_disk,
                launch: LaunchMetadata::Steam {
                    app_id: manifest.app_id.clone(),
                },
                assets: assets(fs, &cache, &manifest.app_id),
            });
        }
    }
    batch
}
