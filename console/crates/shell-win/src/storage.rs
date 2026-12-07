//! Storage measurements and official platform entry points.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{
        DownloadAction, ExternalOperation, InstalledGameSize, Platform, PortResult, StorageBackend,
        StorageGameSize, StorageSizeSource, StorageSummary, StorageVolume, UninstallPlan,
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    fs::{self, File, OpenOptions, ReadDir},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::PCWSTR,
    Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumePathNameW,
    },
};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;

fn cancelled(signal: &AtomicBool) -> PortResult<()> {
    if signal.load(Ordering::Relaxed) {
        Err(PortError::new(
            ErrorCode::Io,
            "Storage scan cancelled",
            true,
        ))
    } else {
        Ok(())
    }
}
fn wide(s: &OsStr) -> PortResult<Vec<u16>> {
    let mut result: Vec<u16> = s.encode_wide().collect();
    if result.contains(&0) {
        return Err(PortError::new(
            ErrorCode::InvalidArgument,
            "Path contains NUL",
            false,
        ));
    }
    result.push(0);
    Ok(result)
}
fn open_official(target: &OsStr, operation: ExternalOperation) -> PortResult<ExternalOperation> {
    crate::process::shell_open_os(target)?;
    Ok(operation)
}
fn drive_id(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let path_wide = wide(path.as_os_str()).ok()?;
    let mut result = vec![0u16; 32768];
    if unsafe { GetVolumePathNameW(PCWSTR(path_wide.as_ptr()), &mut result) }.is_ok() {
        let end = result.iter().position(|&c| c == 0)?;
        return Some(String::from_utf16_lossy(&result[..end]));
    }
    // A disconnected install can still identify its drive or UNC share lexically.
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                Some(format!("{}:\\", drive as char))
            }
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => Some(format!(
                "\\\\{}\\{}\\",
                server.to_string_lossy(),
                share.to_string_lossy()
            )),
            _ => None,
        },
        _ => None,
    }
}
fn query_volume(root: &str) -> StorageVolume {
    let mut available = 0;
    let mut total = 0;
    let result = wide(OsStr::new(root)).and_then(|root_wide| {
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root_wide.as_ptr()),
                Some(&mut available),
                Some(&mut total),
                None,
            )
        }
        .map_err(|error| {
            PortError::new(
                ErrorCode::Io,
                format!("Unable to query volume {root}: {error}"),
                true,
            )
        })
    });
    let (total_bytes, available_bytes, unavailable_reason) = match result {
        Ok(()) => (Some(total), Some(available), None),
        Err(error) => (None, None, Some(error.message)),
    };
    StorageVolume {
        path: PathBuf::from(root),
        total_bytes,
        available_bytes,
        unavailable_reason,
    }
}
fn volumes(signal: &AtomicBool, games: &[InstalledGameSize]) -> PortResult<Vec<StorageVolume>> {
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err(PortError::new(
            ErrorCode::Io,
            "Unable to enumerate storage volumes",
            false,
        ));
    }
    let mut roots = BTreeMap::new();
    for i in 0..26 {
        cancelled(signal)?;
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i) as char);
        let wide_root = wide(OsStr::new(&root))?;
        // DRIVE_FIXED = 3. Do not probe unrelated removable or network volumes.
        if unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) } == 3 {
            roots.insert(root.to_lowercase(), root);
        }
    }
    for game in games {
        cancelled(signal)?;
        if let Some(root) = drive_id(&game.install_root) {
            roots.entry(root.to_lowercase()).or_insert(root);
        }
    }
    let mut result = Vec::with_capacity(roots.len());
    for root in roots.values() {
        cancelled(signal)?;
        result.push(query_volume(root));
    }
    Ok(result)
}

struct Frame {
    path: PathBuf,
    entries: ReadDir,
    _anchor: File,
    bytes: u64,
    failure: Option<String>,
}

fn open_directory(path: &Path) -> std::io::Result<File> {
    let directory = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = directory.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::other(
            "Directory is a reparse point or is no longer a directory",
        ));
    }
    Ok(directory)
}

/// Results for child directories are retained so overlapping installation roots are read once.
fn measure(
    root: &Path,
    signal: &AtomicBool,
    cache: &mut HashMap<PathBuf, Result<u64, String>>,
) -> PortResult<Result<u64, String>> {
    let root = match fs::canonicalize(root) {
        Ok(path) => path,
        Err(error) => return Ok(Err(error.to_string())),
    };
    if let Some(result) = cache.get(&root) {
        return Ok(result.clone());
    }
    let anchor = match open_directory(&root) {
        Ok(anchor) => anchor,
        Err(error) => return Ok(Err(error.to_string())),
    };
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) => return Ok(Err(error.to_string())),
    };
    let mut stack = vec![Frame {
        path: root.clone(),
        entries,
        _anchor: anchor,
        bytes: 0,
        failure: None,
    }];
    while let Some(frame) = stack.last_mut() {
        cancelled(signal)?;
        match frame.entries.next() {
            Some(Ok(entry)) => {
                let meta = match fs::symlink_metadata(entry.path()) {
                    Ok(meta) => meta,
                    Err(error) => {
                        frame.failure.get_or_insert_with(|| error.to_string());
                        continue;
                    }
                };
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    frame.failure.get_or_insert_with(|| {
                        "Directory contains an unmeasured reparse point".into()
                    });
                    continue;
                }
                if meta.is_dir() {
                    let path = entry.path();
                    if let Some(value) = cache.get(&path) {
                        match value {
                            Ok(value) => match frame.bytes.checked_add(*value) {
                                Some(total) => frame.bytes = total,
                                None => {
                                    frame
                                        .failure
                                        .get_or_insert_with(|| "Directory size overflow".into());
                                }
                            },
                            Err(error) => {
                                frame.failure.get_or_insert_with(|| error.clone());
                            }
                        }
                    } else {
                        match open_directory(&path)
                            .and_then(|anchor| fs::read_dir(&path).map(|entries| (anchor, entries)))
                        {
                            Ok((anchor, entries)) => stack.push(Frame {
                                path,
                                entries,
                                _anchor: anchor,
                                bytes: 0,
                                failure: None,
                            }),
                            Err(error) => {
                                frame.failure.get_or_insert_with(|| error.to_string());
                            }
                        }
                    }
                } else if meta.is_file() {
                    match frame.bytes.checked_add(meta.len()) {
                        Some(total) => frame.bytes = total,
                        None => {
                            frame
                                .failure
                                .get_or_insert_with(|| "Directory size overflow".into());
                        }
                    }
                }
            }
            Some(Err(error)) => {
                frame.failure.get_or_insert_with(|| error.to_string());
            }
            None => {
                let frame = stack.pop().expect("frame exists");
                let value = frame.failure.map_or(Ok(frame.bytes), Err);
                cache.insert(frame.path, value.clone());
                if let Some(parent) = stack.last_mut() {
                    match value {
                        Ok(bytes) => match parent.bytes.checked_add(bytes) {
                            Some(total) => parent.bytes = total,
                            None => {
                                parent
                                    .failure
                                    .get_or_insert_with(|| "Directory size overflow".into());
                            }
                        },
                        Err(error) => {
                            parent.failure.get_or_insert(error);
                        }
                    }
                }
            }
        }
    }
    Ok(cache.get(&root).expect("root result is recorded").clone())
}

pub struct WinStorageBackend;

impl StorageBackend for WinStorageBackend {
    fn summarize(
        &self,
        installed_games: &[InstalledGameSize],
        signal: &AtomicBool,
    ) -> PortResult<StorageSummary> {
        let volumes = volumes(signal, installed_games)?;
        let mut cache = HashMap::new();
        let mut games = Vec::with_capacity(installed_games.len());
        // Scan ancestors first so descendant installations reuse the cached traversal.
        let mut ordered: Vec<_> = installed_games.iter().collect();
        ordered.sort_by_key(|game| game.install_root.components().count());
        for game in ordered {
            cancelled(signal)?;
            let value = match game.known_bytes {
                Some(bytes) => StorageGameSize {
                    game_id: game.game_id.clone(),
                    drive_id: drive_id(&game.install_root),
                    size_bytes: Some(bytes),
                    size_source: StorageSizeSource::Manifest,
                    unavailable_reason: None,
                },
                None => match measure(&game.install_root, signal, &mut cache)? {
                    Ok(bytes) => StorageGameSize {
                        game_id: game.game_id.clone(),
                        drive_id: drive_id(&game.install_root),
                        size_bytes: Some(bytes),
                        size_source: StorageSizeSource::Measured,
                        unavailable_reason: None,
                    },
                    Err(reason) => StorageGameSize {
                        game_id: game.game_id.clone(),
                        drive_id: drive_id(&game.install_root),
                        size_bytes: None,
                        size_source: StorageSizeSource::Unknown,
                        unavailable_reason: Some(reason),
                    },
                },
            };
            games.push(value);
        }
        Ok(StorageSummary { volumes, games })
    }
    fn downloads_control(&self, action: DownloadAction) -> PortResult<ExternalOperation> {
        let target = match action {
            DownloadAction::Pause { .. }
            | DownloadAction::Resume { .. }
            | DownloadAction::Prioritize { .. } => {
                return Err(PortError::new(
                    ErrorCode::Unsupported,
                    "The platform does not expose a verified download control API",
                    false,
                ))
            }
            DownloadAction::OpenPlatform {
                platform: Platform::Steam,
            } => "steam://open/downloads",
            DownloadAction::OpenPlatform {
                platform: Platform::Epic,
            } => "com.epicgames.launcher://library",
            DownloadAction::OpenPlatform {
                platform: Platform::Xbox,
            } => "ms-windows-store://downloadsandupdates",
            DownloadAction::OpenPlatform {
                platform: Platform::Local,
            } => {
                return Err(PortError::new(
                    ErrorCode::Unsupported,
                    "Local games do not have a download platform",
                    false,
                ))
            }
        };
        open_official(OsStr::new(target), ExternalOperation::OpenedOfficialEntry)
    }
    fn uninstall(&self, plan: UninstallPlan) -> PortResult<ExternalOperation> {
        match plan {
            UninstallPlan::Steam { app_id } => {
                if app_id.is_empty() || !app_id.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(PortError::new(
                        ErrorCode::InvalidArgument,
                        "Invalid Steam application ID",
                        false,
                    ));
                }
                open_official(
                    OsStr::new(&format!("steam://uninstall/{app_id}")),
                    ExternalOperation::OpenedOfficialEntry,
                )
            }
            UninstallPlan::Epic { .. } => open_official(
                OsStr::new("com.epicgames.launcher://library"),
                ExternalOperation::OpenedOfficialEntry,
            ),
            UninstallPlan::Xbox { .. } => open_official(
                OsStr::new("ms-settings:appsfeatures"),
                ExternalOperation::OpenedOfficialEntry,
            ),
            UninstallPlan::Local {
                installation_directory,
            } => {
                if !installation_directory.is_absolute() || !installation_directory.is_dir() {
                    return Err(PortError::new(
                        ErrorCode::InvalidArgument,
                        "Installation directory is not available",
                        false,
                    ));
                }
                open_official(
                    installation_directory.as_os_str(),
                    ExternalOperation::OpenedDirectory,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::ids::GameId;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn official_open_rejects_nul_before_shell_activation() {
        let error = open_official(
            OsStr::new("bad\0target"),
            ExternalOperation::OpenedOfficialEntry,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
    }

    struct TestDirectory(PathBuf);
    impl TestDirectory {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("shell-storage-{}-{nonce}", std::process::id()));
            fs::create_dir_all(path.join("child")).unwrap();
            fs::write(path.join("parent.bin"), [1u8; 5]).unwrap();
            fs::write(path.join("child").join("child.bin"), [2u8; 3]).unwrap();
            Self(path)
        }
    }
    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn overlapping_installations_reuse_child_traversal() {
        let dir = TestDirectory::new();
        let signal = AtomicBool::new(false);
        let mut cache = HashMap::new();
        assert_eq!(measure(&dir.0, &signal, &mut cache).unwrap().unwrap(), 8);
        fs::remove_file(dir.0.join("child").join("child.bin")).unwrap();
        assert_eq!(
            measure(&dir.0.join("child"), &signal, &mut cache)
                .unwrap()
                .unwrap(),
            3
        );
    }

    #[test]
    fn opened_directory_cannot_be_replaced_during_traversal() {
        let dir = TestDirectory::new();
        let child = dir.0.join("child");
        let anchor = open_directory(&child).unwrap();
        assert!(fs::rename(&child, dir.0.join("replaced")).is_err());
        drop(anchor);
        fs::rename(&child, dir.0.join("replaced")).unwrap();
    }

    #[test]
    fn junction_makes_measured_size_unknown() {
        let dir = TestDirectory::new();
        let link = dir.0.join("child").join("junction");
        let output = std::process::Command::new("cmd.exe")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&dir.0)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "junction creation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let signal = AtomicBool::new(false);
        let mut cache = HashMap::new();
        let reason = measure(&dir.0, &signal, &mut cache).unwrap().unwrap_err();
        assert!(reason.contains("reparse point"));
        let games = [InstalledGameSize {
            game_id: GameId("junction".into()),
            install_root: dir.0.clone(),
            known_bytes: None,
        }];
        let summary = WinStorageBackend.summarize(&games, &signal).unwrap();
        assert_eq!(summary.games[0].size_source, StorageSizeSource::Unknown);
        assert_eq!(summary.games[0].size_bytes, None);
        assert!(summary.games[0]
            .unavailable_reason
            .as_deref()
            .unwrap()
            .contains("reparse point"));
        fs::remove_dir(link).unwrap();
    }

    #[test]
    fn summary_reports_sources_unknown_and_cancellation() {
        let dir = TestDirectory::new();
        let signal = AtomicBool::new(false);
        let games = [
            InstalledGameSize {
                game_id: GameId("known".into()),
                install_root: dir.0.clone(),
                known_bytes: Some(123),
            },
            InstalledGameSize {
                game_id: GameId("measured".into()),
                install_root: dir.0.clone(),
                known_bytes: None,
            },
            InstalledGameSize {
                game_id: GameId("missing".into()),
                install_root: dir.0.join("missing"),
                known_bytes: None,
            },
        ];
        let summary = WinStorageBackend.summarize(&games, &signal).unwrap();
        let game = |name: &str| summary.games.iter().find(|g| g.game_id.0 == name).unwrap();
        assert_eq!(game("known").size_source, StorageSizeSource::Manifest);
        assert_eq!(game("known").size_bytes, Some(123));
        assert_eq!(game("measured").size_source, StorageSizeSource::Measured);
        assert_eq!(game("measured").size_bytes, Some(8));
        assert_eq!(game("missing").size_source, StorageSizeSource::Unknown);
        assert!(game("missing").unavailable_reason.is_some());
        signal.store(true, Ordering::Relaxed);
        assert!(WinStorageBackend.summarize(&games, &signal).is_err());
    }

    #[test]
    fn missing_game_volume_is_reported_without_hiding_fixed_volumes() {
        let mask = unsafe { GetLogicalDrives() };
        let drive = (0..26)
            .find(|i| mask & (1 << i) == 0)
            .expect("test needs an unused drive letter");
        let root = format!("{}:\\", (b'A' + drive) as char);
        let game = InstalledGameSize {
            game_id: GameId("offline".into()),
            install_root: PathBuf::from(&root).join("game"),
            known_bytes: Some(100),
        };
        let result = WinStorageBackend
            .summarize(&[game], &AtomicBool::new(false))
            .unwrap();
        let unavailable = result
            .volumes
            .iter()
            .find(|volume| volume.path == Path::new(&root))
            .unwrap();
        assert_eq!(unavailable.total_bytes, None);
        assert_eq!(unavailable.available_bytes, None);
        assert!(unavailable.unavailable_reason.is_some());
        assert!(result
            .volumes
            .iter()
            .any(|volume| volume.total_bytes.is_some()));
        assert_eq!(result.games[0].drive_id.as_deref(), Some(root.as_str()));
    }

    #[test]
    fn unsupported_download_controls_do_not_open_a_launcher() {
        let backend = WinStorageBackend;
        for action in [
            DownloadAction::Pause { game_id: None },
            DownloadAction::Resume { game_id: None },
            DownloadAction::Prioritize {
                game_id: GameId("steam:1".into()),
            },
        ] {
            assert_eq!(
                backend.downloads_control(action).unwrap_err().code,
                ErrorCode::Unsupported
            );
        }
        assert_eq!(
            backend
                .uninstall(UninstallPlan::Steam {
                    app_id: "1?bad".into()
                })
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
    }
}
