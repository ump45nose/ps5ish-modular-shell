use crate::{
    captures::CaptureIndex,
    catalog::Catalog,
    error::{CoreError, ErrorCode},
    ids::{CaptureId, GameId},
    ports::{AssetDescriptor, AssetKind, StorageFs},
    settings::Preferences,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidArgument, message, false)
}
fn missing(message: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, message, false)
}
#[derive(Debug, Clone)]
pub struct AssetCandidate {
    pub id: String,
    pub path: PathBuf,
    pub root: PathBuf,
    pub kind: AssetKind,
}
#[derive(Debug, Clone, Default)]
pub struct AssetIndex {
    assets: BTreeMap<String, AssetDescriptor>,
    wallpapers: Vec<AssetDescriptor>,
    tracks: Vec<(String, AssetDescriptor)>,
}
impl AssetIndex {
    pub fn wallpapers(&self) -> &[AssetDescriptor] {
        &self.wallpapers
    }
    pub fn tracks(&self) -> &[(String, AssetDescriptor)] {
        &self.tracks
    }
}
fn mime(path: &Path, kind: &AssetKind) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match (kind, ext.as_str()) {
        (
            AssetKind::Cover | AssetKind::Hero | AssetKind::Logo | AssetKind::TrophyIcon,
            "jpg" | "jpeg",
        ) => Some("image/jpeg"),
        (
            AssetKind::Cover
            | AssetKind::Hero
            | AssetKind::Logo
            | AssetKind::TrophyIcon
            | AssetKind::Png,
            "png",
        ) => Some("image/png"),
        (AssetKind::Cover | AssetKind::Hero | AssetKind::Logo | AssetKind::TrophyIcon, "webp") => {
            Some("image/webp")
        }
        (AssetKind::Video, "mp4") => Some("video/mp4"),
        (AssetKind::Hls, "m3u8") => Some("application/vnd.apple.mpegurl"),
        (AssetKind::Soundtrack, "mp3") => Some("audio/mpeg"),
        (AssetKind::Soundtrack, "m4a") => Some("audio/mp4"),
        _ => None,
    }
}
pub fn index_game_assets(
    fs: &dyn StorageFs,
    candidates: impl IntoIterator<Item = AssetCandidate>,
) -> Result<AssetIndex, CoreError> {
    let mut result = AssetIndex::default();
    for c in candidates {
        if c.id.is_empty() || result.assets.contains_key(&c.id) {
            return Err(invalid("Invalid or duplicate asset ID"));
        }
        let root = fs.canonicalize(&c.root)?;
        let path = fs.canonicalize(&c.path)?;
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| invalid("Asset outside allowed root"))?;
        if matches!(c.kind, AssetKind::Soundtrack) {
            let key = relative.to_string_lossy().replace('\\', "/").to_lowercase();
            if !key.starts_with("game/main_menu/music/mp3/")
                && !key.starts_with("game/soundtrack/original_game_soundtrack/mp3/")
            {
                return Err(invalid("Soundtrack outside known music directories"));
            }
        }
        let mime = mime(&path, &c.kind)
            .ok_or_else(|| invalid("Unsupported asset type"))?
            .to_string();
        result.assets.insert(
            c.id,
            AssetDescriptor {
                canonical_path: path,
                allowed_root: root,
                kind: c.kind,
                mime,
            },
        );
    }
    Ok(result)
}
pub fn resolve_asset<'a>(
    index: &'a AssetIndex,
    id: &str,
) -> Result<&'a AssetDescriptor, CoreError> {
    index
        .assets
        .get(id)
        .ok_or_else(|| missing("Asset not indexed"))
}

/// Resolve only the fixed files in a game's private download directory.
pub fn discover_downloaded_assets(
    fs: &dyn StorageFs,
    data_root: &Path,
    app_id: &str,
) -> Result<AssetIndex, CoreError> {
    if app_id.is_empty() || !app_id.bytes().all(|c| c.is_ascii_digit()) {
        return Err(invalid("Invalid Steam app ID"));
    }
    let base = data_root.join("game-media");
    let root = match fs.canonicalize(&base) {
        Ok(root) => root,
        Err(e) if e.code == ErrorCode::NotFound => return Ok(AssetIndex::default()),
        Err(e) => return Err(e),
    };
    if !root.starts_with(fs.canonicalize(data_root)?) {
        return Err(invalid("Asset outside allowed root"));
    }
    let game_root = match fs.canonicalize(&base.join(app_id)) {
        Ok(path) if path.starts_with(&root) => path,
        Ok(_) => return Err(invalid("Asset outside allowed root")),
        Err(e) if e.code == ErrorCode::NotFound => return Ok(AssetIndex::default()),
        Err(e) => return Err(e),
    };
    let mut index = AssetIndex::default();
    for (id, kind, names) in [
        (
            "hero",
            AssetKind::Hero,
            &["hero.jpg", "hero.png", "hero.webp"][..],
        ),
        (
            "cover_official",
            AssetKind::Cover,
            &[
                "cover_official.jpg",
                "cover_official.png",
                "cover_official.webp",
            ][..],
        ),
        (
            "cover",
            AssetKind::Cover,
            &["cover.jpg", "cover.png", "cover.webp"][..],
        ),
        ("logo", AssetKind::Logo, &["logo.png", "logo.webp"][..]),
        ("trailer", AssetKind::Video, &["trailer.mp4"][..]),
        ("trailer", AssetKind::Hls, &["trailer.m3u8"][..]),
        (
            "soundtrack",
            AssetKind::Soundtrack,
            &["theme.mp3", "theme.m4a"][..],
        ),
    ] {
        if index.assets.contains_key(id) {
            continue;
        }
        for name in names {
            let path = match fs.canonicalize(&game_root.join(name)) {
                Ok(path) if path.starts_with(&game_root) => path,
                Ok(_) => return Err(invalid("Asset outside allowed root")),
                Err(e) if e.code == ErrorCode::NotFound => continue,
                Err(e) => return Err(e),
            };
            let mime = mime(&path, &kind).ok_or_else(|| invalid("Unsupported asset type"))?;
            index.assets.insert(
                id.into(),
                AssetDescriptor {
                    canonical_path: path,
                    allowed_root: game_root.clone(),
                    kind,
                    mime: mime.into(),
                },
            );
            break;
        }
    }
    let wp_dir = game_root.join("wallpapers");
    if let Ok(wp_root) = fs.canonicalize(&wp_dir) {
        if !wp_root.starts_with(&game_root) {
            return Err(invalid("Asset outside allowed root"));
        }
        let mut entries = Vec::new();
        let mut cursor = None;
        loop {
            let page = match fs.list_dir(&wp_root, cursor.as_deref(), 256) {
                Ok(v) => v,
                Err(e) if e.code == ErrorCode::NotFound => break,
                Err(e) => return Err(e),
            };
            entries.extend(page.entries);
            if entries.len() > 256 {
                break;
            }
            match page.next_cursor {
                None => break,
                Some(next) if Some(&next) == cursor.as_ref() => break,
                Some(next) => cursor = Some(next),
            }
        }
        entries.sort_by_key(|e| {
            e.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        });
        for entry in entries.into_iter().filter(|e| !e.is_dir) {
            if index.wallpapers.len() >= 8 {
                break;
            }
            let path = match fs.canonicalize(&entry.path) {
                Ok(path) if path.starts_with(&wp_root) => path,
                Ok(_) => return Err(invalid("Asset outside allowed root")),
                Err(e) if e.code == ErrorCode::NotFound => continue,
                Err(e) => return Err(e),
            };
            let Some(mime) = mime(&path, &AssetKind::Hero) else {
                continue;
            };
            index.wallpapers.push(AssetDescriptor {
                canonical_path: path,
                allowed_root: game_root.clone(),
                kind: AssetKind::Hero,
                mime: mime.into(),
            });
        }
    }
    Ok(index)
}
pub fn set_home_wallpaper(
    preferences: &mut Preferences,
    index: &CaptureIndex,
    id: &CaptureId,
    enabled: bool,
) -> Result<(), CoreError> {
    if !index.captures.iter().any(|c| &c.id == id) {
        return Err(missing("Capture not found"));
    }
    preferences.home_wallpaper_ids.retain(|x| x != &id.0);
    if enabled {
        preferences.home_wallpaper_ids.push(id.0.clone());
    }
    Ok(())
}
pub fn set_game_background(
    catalog: &mut Catalog,
    index: &CaptureIndex,
    game_id: &GameId,
    id: &CaptureId,
) -> Result<(), CoreError> {
    if !catalog.facts.contains_key(game_id) {
        return Err(missing("Game not found"));
    }
    if !index.captures.iter().any(|c| &c.id == id) {
        return Err(missing("Capture not found"));
    }
    catalog
        .overrides
        .entry(game_id.clone())
        .or_default()
        .assets
        .insert("background".into(), format!("capture:{}", id.0));
    Ok(())
}
/// Discover the legacy Steam cover/hero layouts and an installed game's explicit MP3 directories.
/// Missing directories are normal; access errors and truncated listings are reported.
pub fn discover_steam_assets(
    fs: &dyn StorageFs,
    cache_root: &Path,
    app_id: &str,
    install_root: Option<&Path>,
) -> Result<AssetIndex, CoreError> {
    if app_id.is_empty() || !app_id.bytes().all(|c| c.is_ascii_digit()) {
        return Err(invalid("Invalid Steam app ID"));
    }
    fn entries(
        fs: &dyn StorageFs,
        path: &Path,
    ) -> Result<Vec<crate::ports::DirectoryEntry>, CoreError> {
        let mut out = Vec::new();
        let mut cursor = None;
        loop {
            let page = match fs.list_dir(path, cursor.as_deref(), 512) {
                Ok(v) => v,
                Err(e) if e.code == ErrorCode::NotFound => return Ok(out),
                Err(e) => return Err(e),
            };
            out.extend(page.entries);
            if out.len() > 4096 {
                return Err(invalid("Asset directory exceeds discovery budget"));
            }
            match page.next_cursor {
                None => return Ok(out),
                Some(next) if Some(&next) == cursor.as_ref() => {
                    return Err(invalid("Asset directory cursor did not advance"))
                }
                Some(next) => cursor = Some(next),
            }
        }
    }
    fn first(
        fs: &dyn StorageFs,
        root: &Path,
        paths: impl IntoIterator<Item = PathBuf>,
        kind: AssetKind,
        id: &str,
    ) -> Result<Option<AssetCandidate>, CoreError> {
        for path in paths {
            match fs.canonicalize(&path) {
                Ok(p) => {
                    let canonical_root = fs.canonicalize(root)?;
                    if !p.starts_with(&canonical_root) {
                        return Err(invalid("Asset outside allowed root"));
                    }
                    return Ok(Some(AssetCandidate {
                        id: id.into(),
                        path: p,
                        root: canonical_root,
                        kind,
                    }));
                }
                Err(e) if e.code == ErrorCode::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
    let app_dir = cache_root.join(app_id);
    let mut dirs = entries(fs, &app_dir)?
        .into_iter()
        .filter(|e| e.is_dir)
        .map(|e| e.path)
        .collect::<Vec<_>>();
    dirs.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    dirs.insert(0, app_dir);
    let mut candidates = Vec::new();
    for (id, kind, names, flat) in [
        (
            "cover",
            AssetKind::Cover,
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
                "header.jpg".into(),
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
            AssetKind::Hero,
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
        (
            "logo",
            AssetKind::Logo,
            vec![
                "logo_schinese_2x.png".to_string(),
                "logo_2x.png".to_string(),
                "logo_schinese.png".to_string(),
                "logo.png".to_string(),
            ],
            vec![
                format!("{app_id}_logo_schinese_2x.png"),
                format!("{app_id}_logo_2x.png"),
                format!("{app_id}_logo_schinese.png"),
                format!("{app_id}_logo.png"),
            ],
        ),
    ] {
        let paths = names
            .iter()
            .flat_map(|name| dirs.iter().map(move |dir| dir.join(name)))
            .chain(flat.iter().map(|name| cache_root.join(name)));
        if let Some(asset) = first(fs, cache_root, paths, kind, id)? {
            candidates.push(asset)
        }
    }
    if let Some(root) = install_root {
        let mut music = Vec::new();
        for dir in [
            "game/main_menu/music/mp3",
            "game/soundtrack/original_game_soundtrack/MP3",
        ] {
            music.extend(
                entries(fs, &root.join(dir))?
                    .into_iter()
                    .filter(|e| {
                        !e.is_dir
                            && e.path
                                .extension()
                                .is_some_and(|s| s.eq_ignore_ascii_case("mp3"))
                    })
                    .map(|e| e.path),
            );
        }
        music.sort_by_key(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let compact = name.replace([' ', '_', '-'], "");
            (
                !compact.contains("maintheme") && !compact.contains("maintitle"),
                name,
            )
        });
        if let Some(asset) = first(fs, root, music.clone(), AssetKind::Soundtrack, "soundtrack")? {
            candidates.push(asset)
        }
        let mut idx = index_game_assets(fs, candidates)?;
        if let Ok(canonical_root) = fs.canonicalize(root) {
            for track in music.into_iter().take(8) {
                if let Ok(path) = fs.canonicalize(&track) {
                    if path.starts_with(&canonical_root) {
                        let title = path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        if !title.is_empty() {
                            idx.tracks.push((
                                title,
                                AssetDescriptor {
                                    canonical_path: path,
                                    allowed_root: canonical_root.clone(),
                                    kind: AssetKind::Soundtrack,
                                    mime: "audio/mpeg".into(),
                                },
                            ));
                        }
                    }
                }
            }
        }
        return Ok(idx);
    }
    index_game_assets(fs, candidates)
}

/// Index Steam's purchased soundtrack directory once per library projection.
/// Canonical paths are checked before traversing each directory and again before
/// issuing a media descriptor, so junctions cannot extend the allowed root.
#[derive(Debug, Default)]
pub struct SteamMusicIndex {
    root: Option<PathBuf>,
    albums: BTreeMap<String, Vec<PathBuf>>,
}

fn music_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn music_entries(
    fs: &dyn StorageFs,
    path: &Path,
) -> Result<Vec<crate::ports::DirectoryEntry>, CoreError> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = fs.list_dir(path, cursor.as_deref(), 512)?;
        entries.extend(page.entries);
        if entries.len() > 4096 {
            return Err(invalid("Music directory exceeds discovery budget"));
        }
        match page.next_cursor {
            None => return Ok(entries),
            Some(next) if Some(&next) == cursor.as_ref() => {
                return Err(invalid("Music directory cursor did not advance"))
            }
            Some(next) => cursor = Some(next),
        }
    }
}

impl SteamMusicIndex {
    pub fn discover(fs: &dyn StorageFs, steam_root: &Path) -> Result<Self, CoreError> {
        let steam = fs.canonicalize(steam_root)?;
        let music = match fs.canonicalize(&steam_root.join("steamapps/music")) {
            Ok(root) => root,
            Err(e) if e.code == ErrorCode::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        // A junction at steamapps/music itself must not move the trust boundary.
        let expected = steam.join("steamapps").join("music");
        if !music
            .to_string_lossy()
            .replace('\\', "/")
            .eq_ignore_ascii_case(&expected.to_string_lossy().replace('\\', "/"))
        {
            return Err(invalid("Steam music directory escaped its expected path"));
        }
        let mut albums: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for entry in music_entries(fs, &music)? {
            if entry.is_dir {
                let path = fs.canonicalize(&entry.path)?;
                if !path.starts_with(&music) {
                    return Err(invalid("Album outside Steam music directory"));
                }
                let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                let key = music_key(&name);
                if !key.is_empty() {
                    albums.entry(key).or_default().push(path);
                }
            }
        }
        Ok(Self {
            root: Some(music),
            albums,
        })
    }

    pub fn soundtrack(
        &self,
        fs: &dyn StorageFs,
        title: &str,
    ) -> Result<Option<AssetDescriptor>, CoreError> {
        Ok(self
            .tracks(fs, title, 1)?
            .into_iter()
            .next()
            .map(|(_, descriptor)| descriptor))
    }

    pub fn tracks(
        &self,
        fs: &dyn StorageFs,
        title: &str,
        max_count: usize,
    ) -> Result<Vec<(String, AssetDescriptor)>, CoreError> {
        if max_count == 0 {
            return Ok(Vec::new());
        }
        let Some(root) = &self.root else {
            return Ok(Vec::new());
        };
        let key = music_key(title);
        if key.is_empty() {
            return Ok(Vec::new());
        }
        let Some(albums) = self.albums.get(&key) else {
            return Ok(Vec::new());
        };
        let mut queue: Vec<(PathBuf, usize)> = albums.iter().cloned().map(|p| (p, 0)).collect();
        let mut tracks = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        while let Some((dir, depth)) = queue.pop() {
            let canonical = fs.canonicalize(&dir)?;
            if !canonical.starts_with(root) {
                return Err(invalid("Album outside Steam music directory"));
            }
            if !visited.insert(canonical.clone()) {
                continue;
            }
            if visited.len() > 256 {
                return Err(invalid("Music album exceeds discovery budget"));
            }
            for entry in music_entries(fs, &canonical)? {
                if entry.is_dir && depth < 3 {
                    queue.push((entry.path, depth + 1));
                } else if !entry.is_dir
                    && entry
                        .path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
                {
                    let path = fs.canonicalize(&entry.path)?;
                    if !path.starts_with(root) {
                        return Err(invalid("Track outside Steam music directory"));
                    }
                    tracks.push(path);
                    if tracks.len() > 4096 {
                        return Err(invalid("Music album exceeds discovery budget"));
                    }
                }
            }
        }
        tracks.sort_by_key(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let compact = music_key(&name);
            let rank = if compact.contains("maintheme") {
                0
            } else if compact.contains("maintitle") {
                1
            } else if compact.contains("opening") {
                2
            } else {
                3
            };
            (rank, p.to_string_lossy().to_lowercase())
        });
        Ok(tracks
            .into_iter()
            .take(max_count)
            .map(|path| {
                let name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                (
                    name,
                    AssetDescriptor {
                        canonical_path: path,
                        allowed_root: root.clone(),
                        kind: AssetKind::Soundtrack,
                        mime: "audio/mpeg".into(),
                    },
                )
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::PortError,
        ports::{
            DirectoryEntry, DirectoryPage, EventSink, FileChange, PortResult, StorageFs,
            Subscription, VerifiedMediaFile,
        },
    };
    use std::fs;

    struct RealFs;
    impl StorageFs for RealFs {
        fn canonicalize(&self, path: &Path) -> PortResult<PathBuf> {
            fs::canonicalize(path).map_err(|e| {
                let code = if e.kind() == std::io::ErrorKind::NotFound {
                    ErrorCode::NotFound
                } else {
                    ErrorCode::Io
                };
                PortError::new(code, "canonicalize failed", false)
            })
        }
        fn read_limited(&self, path: &Path, limit: usize) -> PortResult<Vec<u8>> {
            let bytes = fs::read(path).map_err(|_| PortError::new(ErrorCode::Io, "read", false))?;
            if bytes.len() > limit {
                return Err(PortError::new(
                    ErrorCode::InvalidArgument,
                    "too large",
                    false,
                ));
            }
            Ok(bytes)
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
            _: EventSink<FileChange>,
        ) -> PortResult<Box<dyn Subscription>> {
            unimplemented!()
        }
        fn open_media(&self, _: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
            unimplemented!()
        }
        fn list_dir(
            &self,
            path: &Path,
            _cursor: Option<&str>,
            limit: usize,
        ) -> PortResult<DirectoryPage> {
            let mut entries = Vec::new();
            for item in fs::read_dir(path).map_err(|e| {
                let code = if e.kind() == std::io::ErrorKind::NotFound {
                    ErrorCode::NotFound
                } else {
                    ErrorCode::Io
                };
                PortError::new(code, "read_dir failed", false)
            })? {
                let item = item.map_err(|_| PortError::new(ErrorCode::Io, "entry", false))?;
                let meta = item
                    .metadata()
                    .map_err(|_| PortError::new(ErrorCode::Io, "meta", false))?;
                entries.push(DirectoryEntry {
                    path: item.path(),
                    is_dir: meta.is_dir(),
                });
                if entries.len() >= limit {
                    break;
                }
            }
            Ok(DirectoryPage {
                path: path.to_path_buf(),
                parent: path.parent().map(Path::to_path_buf),
                entries,
                next_cursor: None,
            })
        }
    }

    #[test]
    fn discover_steam_assets_finds_localized_schinese_cover_hero_and_logo() {
        let root =
            std::env::temp_dir().join(format!("ms_steam_assets_schinese_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app_dir = root.join("2807960");
        fs::create_dir_all(app_dir.join("14f4c923")).unwrap();
        fs::create_dir_all(app_dir.join("5daf6db3")).unwrap();
        fs::create_dir_all(app_dir.join("f6490887")).unwrap();
        fs::write(app_dir.join("14f4c923/logo_schinese.png"), b"png").unwrap();
        fs::write(app_dir.join("5daf6db3/library_hero_schinese.jpg"), b"jpg").unwrap();
        fs::write(
            app_dir.join("f6490887/library_capsule_schinese.jpg"),
            b"jpg",
        )
        .unwrap();

        let index = discover_steam_assets(&RealFs, &root, "2807960", None).unwrap();
        assert!(resolve_asset(&index, "cover")
            .unwrap()
            .canonical_path
            .ends_with("library_capsule_schinese.jpg"));
        assert!(resolve_asset(&index, "hero")
            .unwrap()
            .canonical_path
            .ends_with("library_hero_schinese.jpg"));
        assert!(resolve_asset(&index, "logo")
            .unwrap()
            .canonical_path
            .ends_with("logo_schinese.png"));

        let _ = fs::remove_dir_all(&root);
    }
}
