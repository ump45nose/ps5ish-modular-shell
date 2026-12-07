//! Document loading never treats inaccessible, busy or future-version files as absent.
use crate::{
    error::{CoreError, ErrorCode},
    ports::StorageFs,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub const DOCUMENT_SIZE_LIMIT: usize = 8 * 1024 * 1024;
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DocumentHeader {
    pub schema: u32,
}
pub trait Document: Serialize + DeserializeOwned {
    fn schema(&self) -> u32;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentSource {
    Primary,
    Backup,
}
#[derive(Debug, Clone)]
pub enum LoadedDocument<T> {
    Missing,
    Loaded {
        value: T,
        source: DocumentSource,
        diagnostics: Vec<String>,
    },
}
fn suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
fn err(code: ErrorCode, message: &str) -> CoreError {
    CoreError::new(code, message, false)
}
fn decode<T: Document>(bytes: &[u8], supported_schema: u32) -> Result<T, CoreError> {
    let header: DocumentHeader = serde_json::from_slice(bytes)
        .map_err(|_| err(ErrorCode::Corrupt, "Invalid document header"))?;
    if header.schema > supported_schema {
        return Err(err(
            ErrorCode::FutureSchema,
            "Document schema is newer than supported",
        ));
    }
    if header.schema == 0 {
        return Err(err(ErrorCode::Corrupt, "Invalid document schema"));
    }
    let value: T = serde_json::from_slice(bytes)
        .map_err(|_| err(ErrorCode::Corrupt, "Invalid document content"))?;
    if value.schema() != header.schema {
        return Err(err(ErrorCode::Corrupt, "Document schema mismatch"));
    }
    Ok(value)
}
fn read<T: Document>(fs: &dyn StorageFs, path: &Path, schema: u32) -> Result<T, CoreError> {
    let bytes = fs.read_limited(path, DOCUMENT_SIZE_LIMIT)?;
    decode(&bytes, schema)
}
/// A valid backup is returned with a diagnostic; malformed sources remain untouched.
/// If both copies are corrupt, preserve their original bytes in .corrupt files before reporting failure.
pub fn load_document<T: Document>(
    fs: &dyn StorageFs,
    path: &Path,
    supported_schema: u32,
) -> Result<LoadedDocument<T>, CoreError> {
    match read(fs, path, supported_schema) {
        Ok(value) => Ok(LoadedDocument::Loaded {
            value,
            source: DocumentSource::Primary,
            diagnostics: Vec::new(),
        }),
        Err(e) if e.code == ErrorCode::NotFound => {
            match read(fs, &suffix(path, ".bak"), supported_schema) {
                Err(e) if e.code == ErrorCode::NotFound => Ok(LoadedDocument::Missing),
                Ok(value) => Ok(LoadedDocument::Loaded {
                    value,
                    source: DocumentSource::Backup,
                    diagnostics: vec!["Primary document missing; backup loaded".into()],
                }),
                Err(e) => Err(e),
            }
        }
        Err(e) if e.code == ErrorCode::Corrupt => {
            let backup = suffix(path, ".bak");
            match read(fs, &backup, supported_schema) {
                Ok(value) => Ok(LoadedDocument::Loaded {
                    value,
                    source: DocumentSource::Backup,
                    diagnostics: vec!["Primary document corrupt; backup loaded".into()],
                }),
                Err(b) if b.code == ErrorCode::Corrupt || b.code == ErrorCode::NotFound => {
                    let bytes = fs.read_limited(path, DOCUMENT_SIZE_LIMIT)?;
                    fs.replace_synced_atomic(&suffix(path, ".corrupt"), &bytes)?;
                    if b.code == ErrorCode::Corrupt {
                        let bytes = fs.read_limited(&backup, DOCUMENT_SIZE_LIMIT)?;
                        fs.replace_synced_atomic(&suffix(&backup, ".corrupt"), &bytes)?;
                    }
                    Err(err(
                        ErrorCode::Corrupt,
                        "Document and available backup are corrupt; copies preserved",
                    ))
                }
                Err(b) => Err(b),
            }
        }
        Err(e) => Err(e),
    }
}
/// The caller is the sole writer. Recovery retains a valid backup even if writing is interrupted.
pub fn save_document<T: Document>(
    fs: &dyn StorageFs,
    path: &Path,
    value: &T,
) -> Result<(), CoreError> {
    let schema = value.schema();
    if schema == 0 {
        return Err(err(ErrorCode::InvalidArgument, "Invalid document schema"));
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|_| err(ErrorCode::InvalidArgument, "Unable to serialize document"))?;
    if bytes.len() > DOCUMENT_SIZE_LIMIT {
        return Err(err(
            ErrorCode::InvalidArgument,
            "Document exceeds size limit",
        ));
    }
    // Also verify the serialized header is the value's declared schema before any I/O.
    decode::<T>(&bytes, schema)?;
    match read::<T>(fs, path, schema) {
        Ok(_) => match read::<T>(fs, &suffix(path, ".bak"), schema) {
            Ok(_) => (),
            Err(e) if matches!(e.code, ErrorCode::NotFound | ErrorCode::Corrupt) => (),
            Err(e) => return Err(e),
        },
        Err(e) if e.code == ErrorCode::NotFound => {
            // A missing primary does not authorize replacing an existing newer backup.
            match read::<T>(fs, &suffix(path, ".bak"), schema) {
                Ok(_) => (),
                Err(e) if e.code == ErrorCode::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Err(e) if e.code == ErrorCode::Corrupt => {
            // Replacing a corrupt primary directly would replace the valid .bak with
            // corrupt bytes. Preserve the original, then remove only the primary;
            // throughout the gap load_document can still read the verified backup.
            match read::<T>(fs, &suffix(path, ".bak"), schema) {
                Ok(_) => (),
                Err(b) if b.code == ErrorCode::NotFound => return Err(e),
                Err(b) => return Err(b),
            }
            let corrupt = fs.read_limited(path, DOCUMENT_SIZE_LIMIT)?;
            fs.replace_synced_atomic(&suffix(path, ".corrupt"), &corrupt)?;
            fs.remove_file(path)?;
        }
        Err(e) => return Err(e),
    }
    fs.replace_synced_atomic(path, &bytes)
}
