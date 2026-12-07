//! Windows media handles and directory-change notifications for the filesystem adapter.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{
        AssetDescriptor, DirectoryEntry, DirectoryPage, EventSink, FileChange, PortResult,
        StorageFs, Subscription, VerifiedMediaFile, MAX_MEDIA_READ,
    },
};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{FileExt, MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::TrySendError,
        Arc,
    },
    thread::{self, JoinHandle},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{ERROR_UNABLE_TO_MOVE_REPLACEMENT_2, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::{
            FileDispositionInfo, FileRenameInfo, FindCloseChangeNotification,
            FindFirstChangeNotificationW, FindNextChangeNotification, GetFileInformationByHandle,
            GetFinalPathNameByHandleW, MoveFileExW, ReplaceFileW, SetFileInformationByHandle,
            BY_HANDLE_FILE_INFORMATION, FILE_DISPOSITION_INFO, FILE_NOTIFY_CHANGE_DIR_NAME,
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
            FILE_RENAME_INFO, MOVEFILE_WRITE_THROUGH, REPLACE_FILE_FLAGS, VOLUME_NAME_DOS,
        },
        System::Threading::WaitForSingleObject,
    },
};

fn io_error(error: std::io::Error) -> PortError {
    let code = match error.raw_os_error() {
        Some(2 | 3) => ErrorCode::NotFound,
        Some(5) => ErrorCode::AccessDenied,
        Some(32 | 33) => ErrorCode::FileBusy,
        _ => ErrorCode::Io,
    };
    PortError::new(
        code,
        format!("Windows file operation failed: {error}"),
        code == ErrorCode::FileBusy,
    )
}
fn invalid(message: &'static str) -> PortError {
    PortError::new(ErrorCode::InvalidArgument, message, false)
}
fn final_path(file: &File) -> PortResult<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let mut buf = vec![0; 512];
    loop {
        let len = unsafe { GetFinalPathNameByHandleW(handle, &mut buf, VOLUME_NAME_DOS) } as usize;
        if len == 0 {
            return Err(io_error(std::io::Error::last_os_error()));
        }
        if len < buf.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buf[..len])));
        }
        if len > 32767 {
            return Err(invalid("File path exceeds Windows limit"));
        }
        buf.resize(len + 1, 0);
    }
}

const SHARE_READ_WRITE: u32 = 3;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_POINT: u32 = 0x400;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn wide_path(path: &Path) -> PortResult<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(invalid("Path contains NUL"));
    }
    value.push(0);
    Ok(value)
}

fn backup_path(path: &Path) -> PortResult<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Missing file name"))?;
    let mut backup = OsString::from(name);
    backup.push(OsStr::new(".bak"));
    Ok(path.with_file_name(backup))
}

fn replacement_error(error: windows::core::Error) -> PortError {
    if error.code() == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2.to_hresult() {
        return PortError::new(ErrorCode::Io, "Atomic replacement failed; the original remains available at the .bak path for recovery", true);
    }
    let code = error.code().0 as u32;
    if code & 0xffff_0000 == 0x8007_0000 {
        io_error(std::io::Error::from_raw_os_error((code & 0xffff) as i32))
    } else {
        PortError::new(
            ErrorCode::Io,
            format!("Windows file operation failed (HRESULT 0x{code:08X})"),
            false,
        )
    }
}

fn finish_temporary(temp_path: &Path, result: PortResult<()>) -> PortResult<()> {
    if let Err(original) = result {
        match fs::remove_file(temp_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(PortError::new(
                    ErrorCode::Io,
                    format!(
                        "{}; temporary file cleanup failed: {error}",
                        original.message
                    ),
                    true,
                ))
            }
        }
        return Err(original);
    }
    Ok(())
}

fn checked_directory(path: &Path) -> PortResult<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)
        .map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(PortError::new(
            ErrorCode::AccessDenied,
            "Data directory is a reparse point",
            false,
        ));
    }
    Ok(file)
}

/// A data root anchored by open, non-delete-sharing directory handles.
pub struct WinStorageFs {
    root: PathBuf,
    supplied_root: PathBuf,
    _root_anchors: Vec<File>,
}
/// A newly created data-root file whose directory entries cannot be renamed while open.
pub(crate) struct GuardedNewFile {
    file: File,
    _anchors: Vec<File>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    pub(crate) volume: u32,
    pub(crate) index: u64,
    pub(crate) created: u64,
}
fn identity(file: &File) -> PortResult<FileIdentity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(|_| io_error(std::io::Error::last_os_error()))?;
    Ok(FileIdentity {
        volume: info.dwVolumeSerialNumber,
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        created: (u64::from(info.ftCreationTime.dwHighDateTime) << 32)
            | u64::from(info.ftCreationTime.dwLowDateTime),
    })
}
impl Write for GuardedNewFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.file.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}
impl GuardedNewFile {
    pub(crate) fn identity(&self) -> PortResult<FileIdentity> {
        identity(&self.file)
    }
    pub(crate) fn sync_all(&self) -> PortResult<()> {
        self.file.sync_all().map_err(io_error)
    }
    pub(crate) fn delete(&mut self) -> PortResult<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(self.file.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| io_error(std::io::Error::last_os_error()))
    }
}
impl WinStorageFs {
    pub fn new(data_root: PathBuf) -> PortResult<Self> {
        if !data_root.is_absolute() {
            return Err(invalid("Data root must be absolute"));
        }
        if data_root
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(invalid("Data root cannot contain parent traversal"));
        }
        let ancestors = data_root.ancestors().collect::<Vec<_>>();
        let mut anchors = Vec::with_capacity(ancestors.len());
        for path in ancestors.into_iter().rev() {
            let directory = match checked_directory(path) {
                Ok(file) => file,
                Err(error) if error.code == ErrorCode::NotFound => {
                    match fs::create_dir(path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(io_error(error)),
                    }
                    checked_directory(path)?
                }
                Err(error) => return Err(error),
            };
            anchors.push(directory);
        }
        let root = final_path(anchors.last().ok_or_else(|| invalid("Invalid data root"))?)?;
        Ok(Self {
            root,
            supplied_root: data_root,
            _root_anchors: anchors,
        })
    }
    fn relative(&self, path: &Path) -> Option<PathBuf> {
        fn strip(path: &Path, root: &Path) -> Option<PathBuf> {
            let mut path_parts = path.components();
            for root_part in root.components() {
                let path_part = path_parts.next()?;
                if path_part.as_os_str().to_string_lossy().to_lowercase()
                    != root_part.as_os_str().to_string_lossy().to_lowercase()
                {
                    return None;
                }
            }
            Some(path_parts.collect())
        }
        strip(path, &self.root).or_else(|| strip(path, &self.supplied_root))
    }
    fn data_path(&self, path: &Path) -> PortResult<PathBuf> {
        let relative = self.relative(path).ok_or_else(|| {
            PortError::new(ErrorCode::AccessDenied, "Path is outside data root", false)
        })?;
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(invalid("Invalid data path component"));
        }
        Ok(self.root.join(relative))
    }
    fn directories(&self, path: &Path, create: bool) -> PortResult<Vec<File>> {
        let path = self.data_path(path)?;
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| invalid("Invalid data directory"))?;
        let mut current = self.root.clone();
        let mut anchors = Vec::new();
        for part in relative.components() {
            current.push(part);
            if create {
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(io_error(error)),
                }
            }
            anchors.push(checked_directory(&current)?);
        }
        Ok(anchors)
    }
    fn opened_data_file(&self, path: &Path) -> PortResult<(File, Vec<File>)> {
        let path = self.data_path(path)?;
        let anchors = self.directories(
            path.parent().ok_or_else(|| invalid("Missing parent"))?,
            false,
        )?;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(io_error)?;
        let metadata = file.metadata().map_err(io_error)?;
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(PortError::new(
                ErrorCode::AccessDenied,
                "Data file is a reparse point",
                false,
            ));
        }
        Ok((file, anchors))
    }
    fn opened_for_delete(&self, path: &Path) -> PortResult<(File, Vec<File>)> {
        let path = self.data_path(path)?;
        let anchors = self.directories(
            path.parent().ok_or_else(|| invalid("Missing parent"))?,
            false,
        )?;
        let file = OpenOptions::new()
            .access_mode(0x10000 | 0x80)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(io_error)?;
        let metadata = file.metadata().map_err(io_error)?;
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(PortError::new(
                ErrorCode::AccessDenied,
                "Data file is a reparse point",
                false,
            ));
        }
        Ok((file, anchors))
    }
    pub(crate) fn create_new_file(&self, path: &Path) -> PortResult<GuardedNewFile> {
        let path = self.data_path(path)?;
        let parent = path.parent().ok_or_else(|| invalid("Missing parent"))?;
        let mut anchors = self
            ._root_anchors
            .iter()
            .map(File::try_clone)
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(io_error)?;
        anchors.extend(self.directories(parent, true)?);
        let file = OpenOptions::new()
            .access_mode(0x4000_0000 | 0x10000 | 0x80)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT)
            .create_new(true)
            .open(path)
            .map_err(io_error)?;
        Ok(GuardedNewFile {
            file,
            _anchors: anchors,
        })
    }
    pub(crate) fn open_append_log(&self, path: &Path) -> PortResult<File> {
        let path = self.data_path(path)?;
        let parent = path.parent().ok_or_else(|| invalid("Missing log parent"))?;
        let _anchors = self.directories(parent, true)?;
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .share_mode(7)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(io_error)?;
        let metadata = file.metadata().map_err(io_error)?;
        if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(PortError::new(
                ErrorCode::AccessDenied,
                "Log file is a reparse point",
                false,
            ));
        }
        Ok(file)
    }
    pub(crate) fn rename_created(&self, file: &mut GuardedNewFile, to: &Path) -> PortResult<()> {
        let to = self.data_path(to)?;
        let parent = to
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?;
        let anchors = self.directories(parent, true)?;
        rename_open_file(&file.file, &to)?;
        file._anchors.extend(anchors);
        Ok(())
    }
    pub(crate) fn remove_if_identity(
        &self,
        path: &Path,
        expected: FileIdentity,
    ) -> PortResult<bool> {
        let (file, _anchors) = self.opened_for_delete(path)?;
        if identity(&file)? != expected {
            return Ok(false);
        }
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| io_error(std::io::Error::last_os_error()))?;
        Ok(true)
    }
}
struct Media {
    file: File,
    path: PathBuf,
    len: u64,
    mime: String,
}
impl VerifiedMediaFile for Media {
    fn len(&self) -> u64 {
        self.len
    }
    fn mime(&self) -> &str {
        &self.mime
    }
    fn canonical_path(&self) -> &Path {
        &self.path
    }
    fn read_at(&self, offset: u64, length: usize) -> PortResult<Vec<u8>> {
        if length > MAX_MEDIA_READ {
            return Err(invalid("Media read exceeds 2 MiB"));
        }
        let mut bytes = vec![0; length];
        let read = self.file.seek_read(&mut bytes, offset).map_err(io_error)?;
        bytes.truncate(read);
        Ok(bytes)
    }
}

/// Open the file once and validate the final path of that exact file handle.
pub fn open_media(asset: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
    let root = fs::canonicalize(&asset.allowed_root).map_err(io_error)?;
    if root != asset.allowed_root {
        return Err(PortError::new(
            ErrorCode::AccessDenied,
            "Media root changed after validation",
            false,
        ));
    }
    let file = File::open(&asset.canonical_path).map_err(io_error)?;
    let path = final_path(&file)?;
    if !path.starts_with(&root) {
        return Err(PortError::new(
            ErrorCode::AccessDenied,
            "Media file escaped its allowed root",
            false,
        ));
    }
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() {
        return Err(invalid("Media is not a regular file"));
    }
    Ok(Box::new(Media {
        file,
        path,
        len: metadata.len(),
        mime: asset.mime.clone(),
    }))
}

struct Watch {
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}
impl Subscription for Watch {}
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// Watch each supplied file's parent or the supplied directory itself. Notifications
/// identify the watched path; callers should rescan it after receiving an event.
pub fn watch(paths: &[PathBuf], sink: EventSink<FileChange>) -> PortResult<Box<dyn Subscription>> {
    if paths.len() > 64 {
        return Err(invalid("Too many watched paths"));
    }
    let mut watch = Watch {
        stop: Arc::new(AtomicBool::new(false)),
        workers: Vec::new(),
    };
    for path in paths {
        let path = path.clone();
        let directory = if path.is_dir() {
            path.clone()
        } else {
            path.parent()
                .ok_or_else(|| invalid("Invalid watched path"))?
                .to_path_buf()
        };
        let mut wide: Vec<u16> = directory.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(invalid("Path contains NUL"));
        }
        wide.push(0);
        let stop = watch.stop.clone();
        let sink = sink.clone();
        let (ready, result) = std::sync::mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let notification = unsafe {
                FindFirstChangeNotificationW(
                    PCWSTR(wide.as_ptr()),
                    false,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                )
            };
            let handle = match notification {
                Ok(handle) => {
                    let _ = ready.send(Ok(()));
                    handle
                }
                Err(e) => {
                    let _ = ready.send(Err(io_error(std::io::Error::from_raw_os_error(
                        e.code().0 & 0xffff,
                    ))));
                    return;
                }
            };
            let mut pending = false;
            while !stop.load(Ordering::Relaxed) {
                match unsafe { WaitForSingleObject(handle, 100) } {
                    WAIT_OBJECT_0 => {
                        pending = true;
                        if unsafe { FindNextChangeNotification(handle) }.is_err() {
                            break;
                        }
                    }
                    WAIT_TIMEOUT => {}
                    _ => break,
                }
                if pending {
                    match sink.try_send(FileChange { path: path.clone() }) {
                        Ok(()) => pending = false,
                        Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => break,
                    }
                }
            }
            let _ = unsafe { FindCloseChangeNotification(handle) };
        });
        watch.workers.push(worker);
        result.recv().map_err(|_| {
            PortError::new(ErrorCode::Io, "Directory watcher failed to start", false)
        })??;
    }
    Ok(Box::new(watch))
}

fn rename_open_file(file: &File, to: &Path) -> PortResult<()> {
    let name: Vec<u16> = to.as_os_str().encode_wide().collect();
    if name.is_empty() || name.contains(&0) {
        return Err(invalid("Invalid destination path"));
    }
    let offset = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let byte_len = name
        .len()
        .checked_mul(2)
        .ok_or_else(|| invalid("Destination path too long"))?;
    let total = offset
        .checked_add(byte_len)
        .and_then(|value| value.checked_add(std::mem::size_of::<u16>()))
        .ok_or_else(|| invalid("Destination path too long"))?;
    let total_u32 = u32::try_from(total).map_err(|_| invalid("Destination path too long"))?;
    let mut storage = vec![0usize; total.div_ceil(std::mem::size_of::<usize>())];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = HANDLE::default();
        (*info).FileNameLength = byte_len as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
            name.len(),
        );
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileRenameInfo,
            info.cast(),
            total_u32,
        )
    }
    .map_err(|_| io_error(std::io::Error::last_os_error()))
}

impl StorageFs for WinStorageFs {
    fn read_limited(&self, path: &Path, limit: usize) -> PortResult<Vec<u8>> {
        let (file, _anchors) = if self.relative(path).is_some() {
            self.opened_data_file(path)?
        } else {
            (File::open(path).map_err(io_error)?, Vec::new())
        };
        let mut bytes = Vec::new();
        file.take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() > limit {
            return Err(PortError::new(
                ErrorCode::Corrupt,
                "File exceeds read limit",
                false,
            ));
        }
        Ok(bytes)
    }
    fn list_dir(
        &self,
        path: &Path,
        cursor: Option<&str>,
        limit: usize,
    ) -> PortResult<DirectoryPage> {
        if limit == 0 || limit > 1024 {
            return Err(invalid("Invalid directory page size"));
        }
        let offset = match cursor {
            Some(c) => c
                .parse::<usize>()
                .map_err(|_| invalid("Invalid directory cursor"))?,
            None => 0,
        };
        let (path, _anchors) = if self.relative(path).is_some() {
            (self.data_path(path)?, self.directories(path, false)?)
        } else {
            (path.to_path_buf(), Vec::new())
        };
        let mut source = fs::read_dir(&path).map_err(io_error)?;
        for _ in 0..offset {
            if source.next().transpose().map_err(io_error)?.is_none() {
                return Err(invalid("Directory cursor beyond end"));
            }
        }
        let mut entries = Vec::with_capacity(limit);
        for _ in 0..limit {
            let Some(entry) = source.next().transpose().map_err(io_error)? else {
                break;
            };
            entries.push(DirectoryEntry {
                is_dir: entry.file_type().map_err(io_error)?.is_dir(),
                path: entry.path(),
            });
        }
        let next_cursor = if source.next().transpose().map_err(io_error)?.is_some() {
            Some((offset + entries.len()).to_string())
        } else {
            None
        };
        Ok(DirectoryPage {
            parent: path.parent().map(Path::to_path_buf),
            path,
            entries,
            next_cursor,
        })
    }
    fn canonicalize(&self, path: &Path) -> PortResult<PathBuf> {
        if self.relative(path).is_some() {
            let normalized = self.data_path(path)?;
            match self.directories(path, false) {
                Ok(_anchors) => return fs::canonicalize(normalized).map_err(io_error),
                Err(error) if error.code == ErrorCode::AccessDenied => {
                    let (file, _anchors) = self.opened_data_file(path)?;
                    return final_path(&file);
                }
                Err(error) => return Err(error),
            }
        }
        fs::canonicalize(path).map_err(io_error)
    }
    fn replace_synced_atomic(&self, path: &Path, bytes: &[u8]) -> PortResult<()> {
        let path = self.data_path(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Missing file parent"))?;
        let _anchors = self.directories(parent, true)?;
        let backup = backup_path(&path)?;
        let original_exists = match self.opened_data_file(&path) {
            Ok(_) => true,
            Err(error) if error.code == ErrorCode::NotFound => false,
            Err(error) => return Err(error),
        };
        // First creation does not touch an existing backup at all.
        if original_exists {
            match self.opened_data_file(&backup) {
                Ok(_) => {}
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let mut temp = None;
        for _ in 0..64 {
            let id = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".shell-write-{}-{id}.tmp", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .open(&candidate)
            {
                Ok(file) => {
                    temp = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error(error)),
            }
        }
        let (temp_path, mut file) = temp.ok_or_else(|| {
            PortError::new(ErrorCode::Io, "Unable to allocate a temporary file", true)
        })?;
        let result = (|| {
            file.write_all(bytes).map_err(io_error)?;
            file.sync_all().map_err(io_error)?;
            drop(file);
            let old = wide_path(&path)?;
            let new = wide_path(&temp_path)?;
            if original_exists {
                let bak = wide_path(&backup)?;
                match unsafe {
                    ReplaceFileW(
                        PCWSTR(old.as_ptr()),
                        PCWSTR(new.as_ptr()),
                        PCWSTR(bak.as_ptr()),
                        REPLACE_FILE_FLAGS(0),
                        None,
                        None,
                    )
                } {
                    Ok(()) => Ok(()),
                    Err(error) => Err(replacement_error(error)),
                }
            } else {
                unsafe {
                    MoveFileExW(
                        PCWSTR(new.as_ptr()),
                        PCWSTR(old.as_ptr()),
                        MOVEFILE_WRITE_THROUGH,
                    )
                }
                .map_err(replacement_error)
            }
        })();
        finish_temporary(&temp_path, result)
    }
    fn rename_same_volume(&self, from: &Path, to: &Path) -> PortResult<()> {
        let to = self.data_path(to)?;
        let parent = to
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?;
        let _destination_anchors = self.directories(parent, true)?;
        let (file, _source_anchors) = self.opened_for_delete(from)?;
        rename_open_file(&file, &to)
    }
    fn remove_file(&self, path: &Path) -> PortResult<()> {
        let (file, _anchors) = self.opened_for_delete(path)?;
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|_| io_error(std::io::Error::last_os_error()))?;
        Ok(())
    }
    fn watch(
        &self,
        paths: &[PathBuf],
        sink: EventSink<FileChange>,
    ) -> PortResult<Box<dyn Subscription>> {
        watch(paths, sink)
    }
    fn open_media(&self, asset: &AssetDescriptor) -> PortResult<Box<dyn VerifiedMediaFile>> {
        open_media(asset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::ports::AssetKind;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "shell-win-fs-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn asset(path: PathBuf, root: PathBuf) -> AssetDescriptor {
        AssetDescriptor {
            canonical_path: path,
            allowed_root: fs::canonicalize(root).unwrap(),
            kind: AssetKind::Png,
            mime: "image/png".into(),
        }
    }

    #[test]
    fn atomic_write_creates_parents_preserves_backup_then_replaces_it() {
        let root = TestDir::new();
        let data = root.0.join("new").join("data");
        let adapter = WinStorageFs::new(data.clone()).unwrap();
        let path = data.join("nested").join("settings.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let backup = backup_path(&path).unwrap();
        fs::write(&backup, b"older").unwrap();
        adapter.replace_synced_atomic(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(fs::read(&backup).unwrap(), b"older");
        adapter.replace_synced_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read(&backup).unwrap(), b"first");
        let nested = data.join("automatically-created").join("other.json");
        adapter.replace_synced_atomic(&nested, b"value").unwrap();
        assert_eq!(fs::read(nested).unwrap(), b"value");
    }

    #[test]
    fn atomic_write_denied_by_open_target_preserves_bytes_and_removes_temporary() {
        let root = TestDir::new();
        let adapter = WinStorageFs::new(root.0.clone()).unwrap();
        let path = root.0.join("settings.json");
        let backup = backup_path(&path).unwrap();
        fs::write(&path, b"original").unwrap();
        fs::write(&backup, b"backup").unwrap();
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert_eq!(
            adapter
                .replace_synced_atomic(&path, b"replacement")
                .unwrap_err()
                .code,
            ErrorCode::FileBusy
        );
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read(&backup).unwrap(), b"backup");
        assert!(fs::read_dir(&root.0).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")));
        drop(guard);
    }

    #[test]
    fn replacement_1177_reports_backup_and_cleans_staged_file() {
        let root = TestDir::new();
        let backup = root.0.join("settings.json.bak");
        let temp = root.0.join("staged.tmp");
        fs::write(&backup, b"original").unwrap();
        fs::write(&temp, b"new").unwrap();
        let error = windows::core::Error::from(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2.to_hresult());
        let result = finish_temporary(&temp, Err(replacement_error(error))).unwrap_err();
        assert!(result.retryable && result.message.contains(".bak"));
        assert_eq!(fs::read(&backup).unwrap(), b"original");
        assert!(!temp.exists());
    }
    #[test]
    fn media_checks_final_path_and_reads_the_open_handle() {
        let root = TestDir::new();
        let outside = TestDir::new();
        let path = root.0.join("asset.png");
        let foreign = outside.0.join("outside.png");
        fs::write(&path, b"original").unwrap();
        fs::write(&foreign, b"outside").unwrap();
        let media = open_media(&asset(path.clone(), root.0.clone())).unwrap();
        assert_eq!(media.len(), 8);
        assert_eq!(media.read_at(2, 4).unwrap(), b"igin");
        assert_eq!(
            media.read_at(0, MAX_MEDIA_READ + 1).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(
            open_media(&asset(foreign, root.0.clone()))
                .err()
                .unwrap()
                .code,
            ErrorCode::AccessDenied
        );
        fs::rename(&path, root.0.join("old.png")).unwrap();
        fs::write(path, b"replacement").unwrap();
        assert_eq!(media.read_at(0, 20).unwrap(), b"original");
    }
    #[test]
    fn watcher_notifies_and_drop_stops_worker() {
        let dir = TestDir::new();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let subscription = watch(std::slice::from_ref(&dir.0), tx).unwrap();
        fs::write(dir.0.join("changed"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap().path, dir.0);
        drop(subscription);
    }

    #[test]
    fn bounded_read_pagination_and_handle_mutations() {
        let dir = TestDir::new();
        let fs_adapter = WinStorageFs::new(dir.0.clone()).unwrap();
        let source = dir.0.join("a");
        let target = dir.0.join("nested").join("a");
        fs::write(&source, b"content").unwrap();
        assert_eq!(fs_adapter.read_limited(&source, 7).unwrap(), b"content");
        assert_eq!(
            fs_adapter.read_limited(&source, 6).unwrap_err().code,
            ErrorCode::Corrupt
        );
        fs_adapter.rename_same_volume(&source, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"content");
        fs::write(&source, b"other").unwrap();
        assert!(fs_adapter.rename_same_volume(&source, &target).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"other");
        assert_eq!(fs::read(&target).unwrap(), b"content");
        let first = fs_adapter.list_dir(&dir.0, None, 1).unwrap();
        assert_eq!(first.entries.len(), 1);
        let second = fs_adapter
            .list_dir(&dir.0, first.next_cursor.as_deref(), 1)
            .unwrap();
        assert_eq!(second.entries.len(), 1);
        assert_ne!(first.entries[0].path, second.entries[0].path);
        fs_adapter.remove_file(&target).unwrap();
        assert!(!target.exists());
        drop(fs_adapter);
    }

    #[test]
    fn new_file_is_exclusive_and_can_be_deleted_by_its_handle() {
        let root = TestDir::new();
        let adapter = WinStorageFs::new(root.0.clone()).unwrap();
        let path = root.0.join("nested").join("capture.png");
        let mut created = adapter.create_new_file(&path).unwrap();
        created.write_all(b"capture").unwrap();
        created.sync_all().unwrap();
        assert!(adapter.create_new_file(&path).is_err());
        assert!(fs::rename(&path, path.with_extension("other")).is_err());
        created.delete().unwrap();
        drop(created);
        assert!(!path.exists());
    }
    #[test]
    fn created_file_can_be_published_and_deleted_only_by_matching_identity() {
        let root = TestDir::new();
        let adapter = WinStorageFs::new(root.0.clone()).unwrap();
        let temporary = root.0.join("temporary");
        let final_path = root.0.join("nested").join("final");
        let mut file = adapter.create_new_file(&temporary).unwrap();
        file.write_all(b"capture").unwrap();
        file.sync_all().unwrap();
        let id = file.identity().unwrap();
        adapter.rename_created(&mut file, &final_path).unwrap();
        assert!(!temporary.exists());
        drop(file);
        let mut wrong = id;
        wrong.index ^= 1;
        assert!(!adapter.remove_if_identity(&final_path, wrong).unwrap());
        assert_eq!(fs::read(&final_path).unwrap(), b"capture");
        assert!(adapter.remove_if_identity(&final_path, id).unwrap());
        assert!(!final_path.exists());
    }
    #[test]
    fn rename_handles_all_filename_alignments() {
        let root = TestDir::new();
        let adapter = WinStorageFs::new(root.0.clone()).unwrap();
        for length in 1..=16 {
            let temporary = root.0.join(format!("temp-{length}"));
            let destination = root.0.join(format!("{}.png", "x".repeat(length)));
            let mut file = adapter.create_new_file(&temporary).unwrap();
            adapter.rename_created(&mut file, &destination).unwrap();
            assert_eq!(
                final_path(&file.file).unwrap(),
                adapter.data_path(&destination).unwrap()
            );
            assert!(destination.exists());
            file.delete().unwrap();
        }
    }
    #[test]
    fn rename_info_layout_matches_windows_x64() {
        assert_eq!(std::mem::offset_of!(FILE_RENAME_INFO, Anonymous), 0);
        assert_eq!(std::mem::offset_of!(FILE_RENAME_INFO, RootDirectory), 8);
        assert_eq!(std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength), 16);
        assert_eq!(std::mem::offset_of!(FILE_RENAME_INFO, FileName), 20);
        assert_eq!(std::mem::align_of::<FILE_RENAME_INFO>(), 8);
    }
    #[test]
    fn data_directory_junction_escape_is_rejected() {
        let root = TestDir::new();
        let outside = TestDir::new();
        let link = root.0.join("redirect");
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference = 'Stop'; $null = New-Item -ItemType Junction -Path $env:SHELL_FS_LINK -Target $env:SHELL_FS_TARGET"])
            .env("SHELL_FS_LINK", &link)
            .env("SHELL_FS_TARGET", &outside.0)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            WinStorageFs::new(link.clone()).err().unwrap().code,
            ErrorCode::AccessDenied
        );
        fs::write(outside.0.join("external"), b"outside").unwrap();
        let fs_adapter = WinStorageFs::new(root.0.clone()).unwrap();
        assert_eq!(
            fs_adapter
                .read_limited(&link.join("external"), 20)
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(
            fs_adapter
                .remove_file(&link.join("external"))
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(
            fs_adapter
                .replace_synced_atomic(&link.join("external"), b"changed")
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(
            fs_adapter
                .replace_synced_atomic(&link.join("created"), b"changed")
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(
            fs_adapter
                .open_append_log(&link.join("system.log"))
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(fs::read(outside.0.join("external")).unwrap(), b"outside");
        assert!(!outside.0.join("created").exists());
        assert!(!outside.0.join("system.log").exists());
        let _anchors = fs_adapter.directories(&root.0, false).unwrap();
        assert!(fs::rename(&root.0, root.0.with_extension("moved")).is_err());
    }

    #[test]
    fn replacefile_rejects_no_delete_share_on_existing_file() {
        use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
        let root = TestDir::new();
        let primary = root.0.join("primary.json");
        let temporary = root.0.join("temporary.json");
        let backup = root.0.join("primary.json.bak");
        fs::write(&primary, b"before").unwrap();
        fs::write(&temporary, b"after").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .open(&primary)
            .unwrap();
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>()
        };
        let primary_wide = wide(&primary);
        let temporary_wide = wide(&temporary);
        let backup_wide = wide(&backup);
        let replace = || unsafe {
            ReplaceFileW(
                PCWSTR(primary_wide.as_ptr()),
                PCWSTR(temporary_wide.as_ptr()),
                PCWSTR(backup_wide.as_ptr()),
                REPLACE_FILE_FLAGS(0),
                None,
                None,
            )
        };
        assert!(replace().is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"before");
        assert_eq!(fs::read(&temporary).unwrap(), b"after");
        drop(lock);
        replace().unwrap();
        assert_eq!(fs::read(&primary).unwrap(), b"after");
        assert_eq!(fs::read(&backup).unwrap(), b"before");
    }

    #[test]
    fn directory_share_restriction_blocks_entry_rename() {
        let root = TestDir::new();
        let directory = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(BACKUP_SEMANTICS)
            .open(&root.0)
            .unwrap();
        let file = root.0.join("entry");
        fs::write(&file, b"entry").unwrap();
        assert!(fs::rename(&file, root.0.join("renamed")).is_err());
        drop(directory);
    }

    #[test]
    fn replacefile_existing_backup_and_busy_backup_behavior() {
        use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
        let root = TestDir::new();
        let primary = root.0.join("primary.json");
        let temporary = root.0.join("temporary.json");
        let backup = root.0.join("primary.json.bak");
        fs::write(&primary, b"before").unwrap();
        fs::write(&temporary, b"after").unwrap();
        fs::write(&backup, b"older").unwrap();
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>()
        };
        let primary_wide = wide(&primary);
        let temporary_wide = wide(&temporary);
        let backup_wide = wide(&backup);
        let replace = || unsafe {
            ReplaceFileW(
                PCWSTR(primary_wide.as_ptr()),
                PCWSTR(temporary_wide.as_ptr()),
                PCWSTR(backup_wide.as_ptr()),
                REPLACE_FILE_FLAGS(0),
                None,
                None,
            )
        };
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .open(&backup)
            .unwrap();
        assert!(replace().is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"before");
        assert_eq!(fs::read(&backup).unwrap(), b"older");
        drop(lock);
        replace().unwrap();
        assert_eq!(fs::read(&primary).unwrap(), b"after");
        assert_eq!(fs::read(&backup).unwrap(), b"before");
    }

    #[test]
    fn replacefile_cannot_run_under_directory_rename_lock() {
        use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
        let root = TestDir::new();
        let primary = root.0.join("primary");
        let temp = root.0.join("temp");
        let backup = root.0.join("backup");
        fs::write(&primary, b"old").unwrap();
        fs::write(&temp, b"new").unwrap();
        let directory = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(BACKUP_SEMANTICS)
            .open(&root.0)
            .unwrap();
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>()
        };
        let primary_wide = wide(&primary);
        let temp_wide = wide(&temp);
        let backup_wide = wide(&backup);
        let result = unsafe {
            ReplaceFileW(
                PCWSTR(primary_wide.as_ptr()),
                PCWSTR(temp_wide.as_ptr()),
                PCWSTR(backup_wide.as_ptr()),
                REPLACE_FILE_FLAGS(0),
                None,
                None,
            )
        };
        assert!(result.is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"old");
        assert_eq!(fs::read(&temp).unwrap(), b"new");
        drop(directory);
    }

    #[test]
    fn media_rejects_final_target_outside_root() {
        let root = TestDir::new();
        let outside = TestDir::new();
        let foreign = outside.0.join("outside.png");
        let link = root.0.join("link.png");
        fs::write(&foreign, b"outside").unwrap();
        if let Err(error) = std::os::windows::fs::symlink_file(&foreign, &link) {
            eprintln!("symlink test skipped: {error}");
            return;
        }
        assert_eq!(
            open_media(&asset(link, root.0.clone())).err().unwrap().code,
            ErrorCode::AccessDenied
        );
    }
}
