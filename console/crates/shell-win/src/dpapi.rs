//! Per-user encrypted credentials. Neither plaintext nor DPAPI errors enter logs.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{PortResult, StorageFs},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    },
};

const LIMIT: usize = 8 * 1024 * 1024;

fn crypto(input: &[u8], encrypt: bool) -> PortResult<Vec<u8>> {
    let len = u32::try_from(input.len()).map_err(|_| {
        PortError::new(
            ErrorCode::InvalidArgument,
            "Credential exceeds size limit",
            false,
        )
    })?;
    let source = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: input.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let result = unsafe {
        if encrypt {
            CryptProtectData(
                &source,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    result.map_err(|_| {
        PortError::new(
            ErrorCode::AccessDenied,
            "Unable to process encrypted credentials",
            false,
        )
    })?;
    let bytes = if output.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
    };
    if !output.pbData.is_null() {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        }
    }
    Ok(bytes)
}

pub fn protect(plaintext: &[u8]) -> PortResult<Vec<u8>> {
    crypto(plaintext, true)
}
pub fn unprotect(ciphertext: &[u8]) -> PortResult<Vec<u8>> {
    crypto(ciphertext, false)
}

static VAULT_GATE: Mutex<()> = Mutex::new(());

pub struct SecretVault {
    storage: Arc<dyn StorageFs>,
    path: PathBuf,
}
impl SecretVault {
    pub fn new(storage: Arc<dyn StorageFs>, root: PathBuf) -> Self {
        Self {
            storage,
            path: root.join("accounts/vault.bin"),
        }
    }
    fn load_from(
        storage: &dyn StorageFs,
        path: &std::path::Path,
    ) -> PortResult<BTreeMap<String, Vec<u8>>> {
        let encrypted = match storage.read_limited(path, LIMIT) {
            Ok(bytes) => bytes,
            Err(e) if e.code == ErrorCode::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e),
        };
        serde_json::from_slice(&unprotect(&encrypted)?)
            .map_err(|_| PortError::new(ErrorCode::Corrupt, "Invalid encrypted vault", false))
    }
    fn save_to(
        storage: &dyn StorageFs,
        path: &std::path::Path,
        entries: &BTreeMap<String, Vec<u8>>,
    ) -> PortResult<()> {
        let bytes = serde_json::to_vec(entries).map_err(|_| {
            PortError::new(ErrorCode::InvalidArgument, "Unable to encode vault", false)
        })?;
        if bytes.len() > LIMIT {
            return Err(PortError::new(
                ErrorCode::InvalidArgument,
                "Vault exceeds size limit",
                false,
            ));
        }
        storage.replace_synced_atomic(path, &protect(&bytes)?)?;
        // The generic atomic writer keeps a previous version; it must not retain
        // a removed credential after a successful vault update.
        let backup = path.with_file_name("vault.bin.bak");
        match storage.remove_file(&backup) {
            Ok(()) => Ok(()),
            Err(e) if e.code == ErrorCode::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn get_from(
        storage: &dyn StorageFs,
        root: &std::path::Path,
        key: &str,
    ) -> PortResult<Option<Vec<u8>>> {
        let _guard = VAULT_GATE
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Vault lock unavailable", false))?;
        Ok(Self::load_from(storage, &root.join("accounts/vault.bin"))?.remove(key))
    }
    pub(crate) fn update_from(
        storage: &dyn StorageFs,
        root: &std::path::Path,
        key: &str,
        secret: Option<&[u8]>,
    ) -> PortResult<()> {
        let _guard = VAULT_GATE
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Vault lock unavailable", false))?;
        let path = root.join("accounts/vault.bin");
        let mut entries = Self::load_from(storage, &path)?;
        match secret {
            Some(value) => {
                entries.insert(key.to_owned(), value.to_vec());
            }
            None => {
                if entries.remove(key).is_none() {
                    return Ok(());
                }
            }
        }
        Self::save_to(storage, &path, &entries)
    }
    pub fn get(&self, key: &str) -> PortResult<Option<Vec<u8>>> {
        let _guard = VAULT_GATE
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Vault lock unavailable", false))?;
        Ok(Self::load_from(self.storage.as_ref(), &self.path)?.remove(key))
    }
    pub fn has(&self, key: &str) -> PortResult<bool> {
        Ok(self.get(key)?.is_some())
    }
    pub fn set(&self, key: &str, secret: &[u8]) -> PortResult<()> {
        let _guard = VAULT_GATE
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Vault lock unavailable", false))?;
        let mut entries = Self::load_from(self.storage.as_ref(), &self.path)?;
        entries.insert(key.to_owned(), secret.to_vec());
        Self::save_to(self.storage.as_ref(), &self.path, &entries)
    }
    pub fn remove(&self, key: &str) -> PortResult<()> {
        let _guard = VAULT_GATE
            .lock()
            .map_err(|_| PortError::new(ErrorCode::Io, "Vault lock unavailable", false))?;
        let mut entries = Self::load_from(self.storage.as_ref(), &self.path)?;
        if entries.remove(key).is_some() {
            Self::save_to(self.storage.as_ref(), &self.path, &entries)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpapi_round_trip() {
        let secret = b"round trip secret";
        let encrypted = protect(secret).unwrap();
        assert_ne!(encrypted, secret);
        assert_eq!(unprotect(&encrypted).unwrap(), secret);
        assert!(unprotect(b"invalid").is_err());
    }
    #[test]
    fn vault_persists_and_removes() {
        let root = std::env::temp_dir().join(format!(
            "shell-vault-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let storage = Arc::new(crate::fs::WinStorageFs::new(root.clone()).unwrap());
        let vault = SecretVault::new(storage.clone(), root.clone());
        vault.set("session", b"secret").unwrap();
        assert!(!std::fs::read(root.join("accounts/vault.bin"))
            .unwrap()
            .windows(6)
            .any(|w| w == b"secret"));
        assert_eq!(
            SecretVault::new(storage.clone(), root.clone())
                .get("session")
                .unwrap()
                .unwrap(),
            b"secret"
        );
        vault.remove("session").unwrap();
        assert!(!vault.has("session").unwrap());
        assert!(!root.join("accounts/vault.bin.bak").exists());
        drop(vault);
        drop(storage);
        std::fs::remove_dir_all(root).unwrap();
    }
}
