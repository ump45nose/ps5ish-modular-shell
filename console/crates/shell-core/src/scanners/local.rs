use super::*;
use crate::ports::DirectoryPage;
use std::collections::{BTreeSet, VecDeque};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCandidate {
    pub candidate_id: String,
    pub canonical_executable: PathBuf,
    pub title: String,
    pub score: u8,
    pub reasons: Vec<String>,
}
#[derive(Debug, Clone)]
pub struct LocalScan {
    pub completeness: Completeness,
    pub candidates: Vec<LocalCandidate>,
    pub diagnostics: Vec<String>,
}
fn executable(path: &Path) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
}
fn plausible(path: &Path) -> bool {
    if !executable(path) {
        return false;
    }
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ![
        "uninstall",
        "unins",
        "installer",
        "install",
        "setup",
        "crash",
        "reporter",
        "redist",
        "vcredist",
        "dxsetup",
        "prereq",
        "dotnet",
        "ue4prereq",
        "unitycrashhandler",
        "updater",
    ]
    .iter()
    .any(|term| name.contains(term))
}
/// The cursor is owned by StorageFs; candidates outside this single page are not loaded.
pub fn browse_dir(
    fs: &dyn StorageFs,
    path: &Path,
    cursor: Option<&str>,
    limit: usize,
) -> Result<DirectoryPage, CoreError> {
    if limit == 0 || limit > PAGE_SIZE {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Invalid page size",
            false,
        ));
    }
    let mut page = fs.list_dir(path, cursor, limit)?;
    page.entries.retain(|e| e.is_dir || plausible(&e.path));
    Ok(page)
}
/// `scan_id` must be freshly allocated by the caller and is bound to the returned candidates.
pub fn scan_local(
    fs: &dyn StorageFs,
    root: &Path,
    scan_id: &str,
    max_depth: usize,
    max_entries: usize,
) -> Result<LocalScan, CoreError> {
    if scan_id.is_empty() || max_entries == 0 || max_entries > ENTRY_LIMIT {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Invalid local scan budget or ID",
            false,
        ));
    }
    let root = fs.canonicalize(root)?;
    let mut queue = VecDeque::from([(root.clone(), 0usize)]);
    let mut visited = BTreeSet::new();
    let mut count = 0usize;
    let mut result = LocalScan {
        completeness: Completeness::Complete,
        candidates: vec![],
        diagnostics: vec![],
    };
    while let Some((dir, depth)) = queue.pop_front() {
        if !visited.insert(path_string(&dir).to_lowercase()) {
            continue;
        }
        let mut cursor: Option<String> = None;
        let mut cursors = BTreeSet::new();
        loop {
            let limit = (max_entries - count).min(PAGE_SIZE);
            if limit == 0 {
                result.completeness = Completeness::Partial;
                result
                    .diagnostics
                    .push("Local entry budget exceeded".into());
                return Ok(result);
            }
            let page = match fs.list_dir(&dir, cursor.as_deref(), limit) {
                Ok(page) => page,
                Err(e) => {
                    result.completeness = Completeness::Partial;
                    result.diagnostics.push(format!("Local directory: {e}"));
                    break;
                }
            };
            for entry in page.entries {
                count += 1;
                let Some(canonical) = within(fs, &root, &entry.path) else {
                    result.completeness = Completeness::Partial;
                    result
                        .diagnostics
                        .push("Local entry inaccessible or outside scan root".into());
                    continue;
                };
                if entry.is_dir {
                    if depth < max_depth {
                        queue.push_back((canonical, depth + 1));
                    } else {
                        result.completeness = Completeness::Partial;
                        result
                            .diagnostics
                            .push("Local depth budget exceeded".into());
                    }
                } else if plausible(&canonical) {
                    let title = canonical
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Game")
                        .to_owned();
                    result.candidates.push(LocalCandidate {
                        candidate_id: format!("{scan_id}:{}", result.candidates.len()),
                        canonical_executable: canonical,
                        title,
                        score: 50,
                        reasons: vec![
                            "Executable outside common installer and support tools".into()
                        ],
                    });
                }
            }
            match page.next_cursor {
                None => break,
                Some(next) if cursors.insert(next.clone()) => cursor = Some(next),
                Some(_) => {
                    result.completeness = Completeness::Partial;
                    result.diagnostics.push("Local cursor repeated".into());
                    break;
                }
            }
        }
    }
    Ok(result)
}
/// Revalidates the selected ID against this scan and the still-existing canonical file.
pub fn validate_candidate(
    fs: &dyn StorageFs,
    scan: &LocalScan,
    id: &str,
) -> Result<LocalCandidate, CoreError> {
    let candidate = scan
        .candidates
        .iter()
        .find(|c| c.candidate_id == id)
        .ok_or_else(|| CoreError::new(ErrorCode::InvalidArgument, "Unknown candidate", false))?;
    let current = fs.canonicalize(&candidate.canonical_executable)?;
    let parent = current.parent().ok_or_else(|| {
        CoreError::new(ErrorCode::InvalidArgument, "Invalid candidate path", false)
    })?;
    let exists = entries(fs, parent)?
        .iter()
        .any(|entry| !entry.is_dir && entry.path.file_name() == current.file_name());
    if !exists || current != candidate.canonical_executable {
        return Err(CoreError::new(
            ErrorCode::InvalidArgument,
            "Candidate changed",
            false,
        ));
    }
    Ok(candidate.clone())
}
