use crate::{
    error::{CoreError, ErrorCode},
    ids::{CaptureId, GameId},
    ports::{CapturedFiles, StorageFs},
    storage_io::Document,
    time::UtcMillis,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub id: CaptureId,
    pub game_id: Option<GameId>,
    pub captured_at: UtcMillis,
    pub png_path: PathBuf,
    pub thumbnail_path: PathBuf,
    pub width: u32,
    pub height: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureIndex {
    pub schema: u32,
    pub captures: Vec<Capture>,
}
impl Default for CaptureIndex {
    fn default() -> Self {
        Self {
            schema: 1,
            captures: vec![],
        }
    }
}
impl Document for CaptureIndex {
    fn schema(&self) -> u32 {
        self.schema
    }
}
fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidArgument, message, false)
}
pub fn register_capture(
    fs: &dyn StorageFs,
    root: &Path,
    index: &mut CaptureIndex,
    files: &CapturedFiles,
) -> Result<(), CoreError> {
    if files.capture_id.0.is_empty()
        || files.width == 0
        || files.height == 0
        || index.captures.iter().any(|x| x.id == files.capture_id)
    {
        return Err(invalid("Invalid or duplicate capture"));
    }
    let root = fs.canonicalize(root)?;
    let relative = |path: &Path| -> Result<PathBuf, CoreError> {
        let p = fs.canonicalize(path)?;
        let rel = p
            .strip_prefix(&root)
            .map_err(|_| invalid("Capture outside data root"))?;
        if rel.as_os_str().is_empty()
            || !rel
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            return Err(invalid("Invalid capture path"));
        }
        Ok(rel.to_owned())
    };
    let png = relative(&files.png_path)?;
    let thumb = relative(&files.thumbnail_path)?;
    if png == thumb
        || index.captures.iter().any(|c| {
            c.png_path == png
                || c.png_path == thumb
                || c.thumbnail_path == png
                || c.thumbnail_path == thumb
        })
    {
        return Err(invalid("Capture paths must be unique"));
    }
    index.captures.push(Capture {
        id: files.capture_id.clone(),
        game_id: files.game_id.clone(),
        captured_at: files.captured_at,
        png_path: png,
        thumbnail_path: thumb,
        width: files.width,
        height: files.height,
    });
    Ok(())
}
pub fn list_captures<'a>(index: &'a CaptureIndex, game_id: Option<&GameId>) -> Vec<&'a Capture> {
    index
        .captures
        .iter()
        .filter(|c| game_id.is_none_or(|id| c.game_id.as_ref() == Some(id)))
        .collect()
}
#[derive(Debug, Clone)]
pub struct DeleteCapturePlan {
    pub capture: Capture,
    pub home_wallpaper: bool,
    pub background_games: Vec<GameId>,
}
pub fn prepare_delete_capture(
    index: &CaptureIndex,
    preferences: &crate::settings::Preferences,
    catalog: &crate::catalog::Catalog,
    id: &CaptureId,
) -> Result<DeleteCapturePlan, CoreError> {
    let capture = index
        .captures
        .iter()
        .find(|c| &c.id == id)
        .cloned()
        .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "Capture not found", false))?;
    let key = format!("capture:{}", id.0);
    Ok(DeleteCapturePlan {
        capture,
        home_wallpaper: preferences.home_wallpaper_ids.contains(&id.0),
        background_games: catalog
            .overrides
            .iter()
            .filter(|(_, v)| v.assets.get("background") == Some(&key))
            .map(|(id, _)| id.clone())
            .collect(),
    })
}
// The journal phase is a durable decision: Staged rolls back; RefsCleaned
// commits the reference and index cleanup; IndexCleaned disposes staged files.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum DeletePhase {
    Staged,
    RefsCleaned,
    IndexCleaned,
}
#[derive(Debug, Serialize, Deserialize)]
struct PendingDelete {
    schema: u32,
    capture: Capture,
    phase: DeletePhase,
}

fn journal_path(root: &Path) -> PathBuf {
    root.join("captures/pending_delete.json")
}
fn staged_path(root: &Path, index: usize) -> PathBuf {
    root.join("captures/.pending-delete")
        .join(format!("{index}.png"))
}
fn validate_paths(capture: &Capture) -> Result<(), CoreError> {
    use std::path::Component;
    for path in [&capture.png_path, &capture.thumbnail_path] {
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            || path.starts_with("captures/.pending-delete")
        {
            return Err(invalid("Invalid capture path in delete transaction"));
        }
    }
    if capture.png_path == capture.thumbnail_path {
        return Err(invalid("Capture paths must be unique"));
    }
    Ok(())
}
fn journal_backup(root: &Path) -> PathBuf {
    let mut backup = journal_path(root).into_os_string();
    backup.push(".bak");
    PathBuf::from(backup)
}
fn journal_bytes(fs: &dyn StorageFs, path: &Path) -> Result<Option<Vec<u8>>, CoreError> {
    let bytes = match fs.read_limited(path, crate::storage_io::DOCUMENT_SIZE_LIMIT) {
        Ok(bytes) => bytes,
        Err(e) if e.code == ErrorCode::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let header: crate::storage_io::DocumentHeader = serde_json::from_slice(&bytes)
        .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Invalid capture delete journal", false))?;
    if header.schema > 1 {
        return Err(CoreError::new(
            ErrorCode::FutureSchema,
            "Capture delete journal is newer than supported",
            false,
        ));
    }
    if header.schema != 1 {
        return Err(CoreError::new(
            ErrorCode::Corrupt,
            "Invalid capture delete journal schema",
            false,
        ));
    }
    Ok(Some(bytes))
}
fn check_journal_versions(fs: &dyn StorageFs, root: &Path) -> Result<Option<Vec<u8>>, CoreError> {
    let primary = journal_bytes(fs, &journal_path(root))?;
    // Backups may contain an earlier phase, but still require version protection.
    journal_bytes(fs, &journal_backup(root))?;
    Ok(primary)
}
fn pending(fs: &dyn StorageFs, root: &Path) -> Result<Option<PendingDelete>, CoreError> {
    let Some(bytes) = check_journal_versions(fs, root)? else {
        return Ok(None);
    };
    let journal: PendingDelete = serde_json::from_slice(&bytes)
        .map_err(|_| CoreError::new(ErrorCode::Corrupt, "Invalid capture delete journal", false))?;
    validate_paths(&journal.capture)?;
    Ok(Some(journal))
}
fn write_pending(
    fs: &dyn StorageFs,
    root: &Path,
    journal: &PendingDelete,
) -> Result<(), CoreError> {
    check_journal_versions(fs, root)?;
    let bytes = serde_json::to_vec_pretty(journal)
        .map_err(|_| invalid("Cannot serialize capture delete journal"))?;
    fs.replace_synced_atomic(&journal_path(root), &bytes)
}
fn remove_if_present(fs: &dyn StorageFs, path: &Path) -> Result<(), CoreError> {
    match fs.remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.code == ErrorCode::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
fn clear_pending(fs: &dyn StorageFs, root: &Path) -> Result<(), CoreError> {
    check_journal_versions(fs, root)?;
    remove_if_present(fs, &journal_backup(root))?;
    remove_if_present(fs, &journal_path(root))
}
fn exists(fs: &dyn StorageFs, path: &Path) -> Result<bool, CoreError> {
    match fs.canonicalize(path) {
        Ok(_) => Ok(true),
        Err(e) if e.code == ErrorCode::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
// Check existing files and every existing ancestor, including the destination's
// nearest existing parent. The port still must protect against concurrent replacement.
fn ensure_controlled(fs: &dyn StorageFs, root: &Path, path: &Path) -> Result<(), CoreError> {
    if !path.starts_with(root) {
        return Err(invalid("Capture path outside data root"));
    }
    let canonical_root = fs.canonicalize(root)?;
    let mut current = path;
    loop {
        match fs.canonicalize(current) {
            Ok(canonical) if !canonical.starts_with(&canonical_root) => {
                return Err(invalid("Capture path resolves outside data root"));
            }
            Ok(_) => (),
            Err(e) if e.code == ErrorCode::NotFound => (),
            Err(e) => return Err(e),
        }
        if current == root {
            break;
        }
        current = current
            .parent()
            .ok_or_else(|| invalid("Invalid capture path"))?;
    }
    Ok(())
}
fn document<T: Document>(fs: &dyn StorageFs, path: &Path) -> Result<T, CoreError> {
    match crate::storage_io::load_document(fs, path, 1)? {
        crate::storage_io::LoadedDocument::Loaded { value, .. } => Ok(value),
        crate::storage_io::LoadedDocument::Missing => Err(CoreError::new(
            ErrorCode::NotFound,
            "Capture transaction document missing",
            false,
        )),
    }
}
fn rollback_staged(fs: &dyn StorageFs, root: &Path, capture: &Capture) -> Result<(), CoreError> {
    for (i, relative) in [&capture.png_path, &capture.thumbnail_path]
        .into_iter()
        .enumerate()
    {
        let original = root.join(relative);
        let staged = staged_path(root, i);
        ensure_controlled(fs, root, &original)?;
        ensure_controlled(fs, root, &staged)?;
        match (exists(fs, &original)?, exists(fs, &staged)?) {
            (true, false) => (),
            (false, true) => fs.rename_same_volume(&staged, &original)?,
            _ => {
                return Err(CoreError::new(
                    ErrorCode::Io,
                    "Capture file staging state is ambiguous",
                    false,
                ))
            }
        }
    }
    clear_pending(fs, root)
}
fn finish_delete(
    fs: &dyn StorageFs,
    root: &Path,
    journal: &mut PendingDelete,
) -> Result<(), CoreError> {
    if matches!(journal.phase, DeletePhase::RefsCleaned) {
        let settings_path = root.join("settings.json");
        let catalog_path = root.join("catalog.json");
        let index_path = root.join("captures/index.json");
        let mut settings: crate::settings::StoredSettings = document(fs, &settings_path)?;
        let mut catalog: crate::catalog::Catalog = document(fs, &catalog_path)?;
        let mut index: CaptureIndex = document(fs, &index_path)?;
        if let Some(current) = index.captures.iter().find(|c| c.id == journal.capture.id) {
            if current != &journal.capture {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "Capture changed during deletion",
                    false,
                ));
            }
        }
        let before = settings.preferences.home_wallpaper_ids.len();
        settings
            .preferences
            .home_wallpaper_ids
            .retain(|id| id != &journal.capture.id.0);
        if before != settings.preferences.home_wallpaper_ids.len() {
            crate::storage_io::save_document(fs, &settings_path, &settings)?;
        }
        let key = format!("capture:{}", journal.capture.id.0);
        let mut changed = false;
        for item in catalog.overrides.values_mut() {
            if item.assets.get("background") == Some(&key) {
                item.assets.remove("background");
                changed = true;
            }
        }
        if changed {
            crate::storage_io::save_document(fs, &catalog_path, &catalog)?;
        }
        let before = index.captures.len();
        index.captures.retain(|c| c.id != journal.capture.id);
        if before != index.captures.len() {
            crate::storage_io::save_document(fs, &index_path, &index)?;
        }
        journal.phase = DeletePhase::IndexCleaned;
        write_pending(fs, root, journal)?;
    }
    for i in 0..2 {
        let staged = staged_path(root, i);
        ensure_controlled(fs, root, &staged)?;
        remove_if_present(fs, &staged)?;
    }
    clear_pending(fs, root)
}
/// Commit against the persisted documents. The single writer must reload its in-memory
/// settings, catalog and index after this call or after recovery, including on error.
pub fn commit_delete_capture(
    fs: &dyn StorageFs,
    root: &Path,
    plan: DeleteCapturePlan,
) -> Result<(), CoreError> {
    ensure_controlled(fs, root, &journal_path(root))?;
    if pending(fs, root)?.is_some() {
        return Err(CoreError::new(
            ErrorCode::FileBusy,
            "Capture deletion recovery is pending",
            true,
        ));
    }
    validate_paths(&plan.capture)?;
    let index: CaptureIndex = document(fs, &root.join("captures/index.json"))?;
    if !index.captures.iter().any(|c| c == &plan.capture) {
        return Err(CoreError::new(
            ErrorCode::NotFound,
            "Capture changed or disappeared",
            false,
        ));
    }
    if index
        .captures
        .iter()
        .filter(|c| c.id == plan.capture.id)
        .count()
        != 1
        || index.captures.iter().any(|c| {
            c.id != plan.capture.id
                && [&c.png_path, &c.thumbnail_path].iter().any(|path| {
                    *path == &plan.capture.png_path || *path == &plan.capture.thumbnail_path
                })
        })
    {
        return Err(CoreError::new(
            ErrorCode::Corrupt,
            "Capture index has conflicting entries",
            false,
        ));
    }
    // Validate all documents before moving any files.
    let _: crate::settings::StoredSettings = document(fs, &root.join("settings.json"))?;
    let _: crate::catalog::Catalog = document(fs, &root.join("catalog.json"))?;
    for (i, relative) in [&plan.capture.png_path, &plan.capture.thumbnail_path]
        .into_iter()
        .enumerate()
    {
        let original = root.join(relative);
        let staged = staged_path(root, i);
        ensure_controlled(fs, root, &original)?;
        ensure_controlled(fs, root, &staged)?;
        fs.canonicalize(&original)?;
        if exists(fs, &staged)? {
            return Err(CoreError::new(
                ErrorCode::FileBusy,
                "Capture staging path occupied",
                true,
            ));
        }
    }
    let mut journal = PendingDelete {
        schema: 1,
        capture: plan.capture,
        phase: DeletePhase::Staged,
    };
    write_pending(fs, root, &journal)?;
    for (i, relative) in [&journal.capture.png_path, &journal.capture.thumbnail_path]
        .into_iter()
        .enumerate()
    {
        let original = root.join(relative);
        let staged = staged_path(root, i);
        ensure_controlled(fs, root, &original)?;
        ensure_controlled(fs, root, &staged)?;
        if let Err(e) = fs.rename_same_volume(&original, &staged) {
            return match rollback_staged(fs, root, &journal.capture) {
                Ok(()) => Err(e),
                Err(recovery) => Err(CoreError::new(
                    recovery.code,
                    format!("Capture staging failed ({e}); rollback failed ({recovery})"),
                    recovery.retryable,
                )),
            };
        }
    }
    journal.phase = DeletePhase::RefsCleaned;
    write_pending(fs, root, &journal)?;
    finish_delete(fs, root, &mut journal)
}
/// Run before exposing settings, catalog or captures to the single writer.
pub fn recover_pending_deletes(fs: &dyn StorageFs, root: &Path) -> Result<(), CoreError> {
    ensure_controlled(fs, root, &journal_path(root))?;
    let Some(mut journal) = pending(fs, root)? else {
        return Ok(());
    };
    match journal.phase {
        DeletePhase::Staged => rollback_staged(fs, root, &journal.capture),
        DeletePhase::RefsCleaned | DeletePhase::IndexCleaned => {
            finish_delete(fs, root, &mut journal)
        }
    }
}
