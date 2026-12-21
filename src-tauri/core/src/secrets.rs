//! API-key storage. Keys never go into the SQLite database or any log.
//!
//! [`auto`] prefers the operating system's credential store (Windows Credential Manager, macOS
//! Keychain, Linux Secret Service). If that is unavailable it falls back to a file readable only
//! by the current user and reports [`Backend::File`] so the UI can tell the user honestly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde::Serialize;

use crate::{Error, Result};

const SERVICE: &str = "AiMitra";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Keychain,
    /// Plain file with owner-only permissions: weaker than the OS keychain.
    File,
    Memory,
}

pub trait SecretStore: Send + Sync {
    fn backend(&self) -> Backend;
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 100
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
    {
        return Err(Error::Invalid("invalid secret name".into()));
    }
    Ok(())
}

/// Secret name for a provider's API key.
pub fn provider_key_name(provider_id: &str) -> String {
    format!("provider:{provider_id}")
}

// ------------------------------------------------------------------ keychain
pub struct KeychainStore;

impl KeychainStore {
    fn entry(name: &str) -> Result<keyring::Entry> {
        check_name(name)?;
        keyring::Entry::new(SERVICE, name).map_err(|e| Error::Other(format!("keychain: {e}")))
    }
}

impl SecretStore for KeychainStore {
    fn backend(&self) -> Backend {
        Backend::Keychain
    }
    fn get(&self, name: &str) -> Result<Option<String>> {
        match Self::entry(name)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Error::Other(format!("keychain: {e}"))),
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        Self::entry(name)?
            .set_password(value)
            .map_err(|e| Error::Other(format!("keychain: {e}")))
    }
    fn delete(&self, name: &str) -> Result<()> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Other(format!("keychain: {e}"))),
        }
    }
}

// ---------------------------------------------------------------------- file
pub struct FileStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn write(&self, map: &BTreeMap<String, String>) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        write_private(&tmp, serde_json::to_string(map)?.as_bytes())?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    // Files under the user's profile are already private to that account on Windows.
    std::fs::write(path, data)?;
    Ok(())
}

impl SecretStore for FileStore {
    fn backend(&self) -> Backend {
        Backend::File
    }
    fn get(&self, name: &str) -> Result<Option<String>> {
        check_name(name)?;
        let _g = self.lock.lock();
        Ok(self.read().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        check_name(name)?;
        let _g = self.lock.lock();
        let mut m = self.read();
        m.insert(name.into(), value.into());
        self.write(&m)
    }
    fn delete(&self, name: &str) -> Result<()> {
        check_name(name)?;
        let _g = self.lock.lock();
        let mut m = self.read();
        m.remove(name);
        self.write(&m)
    }
}

// -------------------------------------------------------------------- memory
#[derive(Default)]
pub struct MemoryStore(Mutex<BTreeMap<String, String>>);

impl SecretStore for MemoryStore {
    fn backend(&self) -> Backend {
        Backend::Memory
    }
    fn get(&self, name: &str) -> Result<Option<String>> {
        check_name(name)?;
        Ok(self.0.lock().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        check_name(name)?;
        self.0.lock().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        check_name(name)?;
        self.0.lock().remove(name);
        Ok(())
    }
}

/// OS keychain if a write/read/delete round trip works, otherwise a private file in `dir`.
pub fn auto(dir: &Path) -> Box<dyn SecretStore> {
    let kc = KeychainStore;
    let probe = "probe.aimitra";
    let works =
        kc.set(probe, "ok").is_ok() && matches!(kc.get(probe), Ok(Some(ref v)) if v == "ok");
    let _ = kc.delete(probe);
    if works {
        Box::new(kc)
    } else {
        tracing::warn!("OS keychain unavailable; API keys will be kept in a private file");
        Box::new(FileStore::new(dir.join("secrets.json")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exercise(s: &dyn SecretStore) {
        assert_eq!(s.get("provider:a").unwrap(), None);
        s.set("provider:a", "sk-one").unwrap();
        s.set("provider:a", "sk-two").unwrap();
        s.set("provider:b", "k").unwrap();
        assert_eq!(s.get("provider:a").unwrap().as_deref(), Some("sk-two"));
        s.delete("provider:a").unwrap();
        s.delete("provider:a").unwrap();
        assert_eq!(s.get("provider:a").unwrap(), None);
        assert_eq!(s.get("provider:b").unwrap().as_deref(), Some("k"));
        for bad in ["", "a b", "../x", "a/b", &"x".repeat(200)] {
            assert!(s.set(bad, "v").is_err(), "{bad:?}");
        }
    }

    #[test]
    fn memory_and_file_stores_behave_the_same() {
        exercise(&MemoryStore::default());
        let dir = tempfile::tempdir().unwrap();
        let f = FileStore::new(dir.path().join("nested/secrets.json"));
        exercise(&f);
        // survives a new instance
        f.set("provider:z", "persisted").unwrap();
        assert_eq!(
            FileStore::new(dir.path().join("nested/secrets.json"))
                .get("provider:z")
                .unwrap()
                .as_deref(),
            Some("persisted")
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_store_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        FileStore::new(&p).set("a", "b").unwrap();
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn auto_always_returns_a_working_store() {
        let dir = tempfile::tempdir().unwrap();
        let s = auto(dir.path());
        s.set("provider:test-auto", "v").unwrap();
        assert_eq!(s.get("provider:test-auto").unwrap().as_deref(), Some("v"));
        s.delete("provider:test-auto").unwrap();
        assert_ne!(s.backend(), Backend::Memory);
    }
}
