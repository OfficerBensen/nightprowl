//! OS keyring access for passwords and key passphrases. SQLite stores only the keyring
//! account name (`secret_ref`). Secret values are held in `Zeroizing` buffers and never
//! appear in errors or logs.

use std::sync::Arc;

use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

/// Keyring service name; matches the Tauri bundle identifier.
pub const SERVICE: &str = "dev.nightprowl.app";

/// Keyring account that holds the secret of a saved connection.
pub fn connection_account(connection_id: &str) -> String {
    format!("connection:{connection_id}")
}

pub trait SecretStore: Send + Sync {
    fn set(&self, account: &str, secret: &str) -> AppResult<()>;
    /// `Ok(None)` when no secret is stored for the account.
    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>>;
    /// Removes the secret. Succeeds if none was stored.
    fn delete(&self, account: &str) -> AppResult<()>;
}

pub type SharedSecretStore = Arc<dyn SecretStore>;

/// Windows Credential Manager, macOS Keychain or Linux Secret Service.
pub struct KeyringStore;

/// Maps keyring errors by kind only: some variants (BadEncoding) carry the secret bytes,
/// so their Display output must never reach a message or log.
fn map_err(op: &str, e: &keyring::Error) -> AppError {
    let reason = match e {
        keyring::Error::NoStorageAccess(_) => "the OS keyring is locked or not accessible",
        keyring::Error::PlatformFailure(_) => "the OS keyring reported a failure",
        keyring::Error::NoDefaultStore => "no OS keyring is available on this system",
        keyring::Error::TooLong(..) => "the secret or its name is too long for the OS keyring",
        keyring::Error::BadEncoding(_) => "the stored secret is not valid UTF-8",
        _ => "unexpected keyring error",
    };
    AppError::SecretStore(format!("could not {op} secret: {reason}"))
}

fn entry(account: &str) -> AppResult<keyring::Entry> {
    keyring::Entry::new(SERVICE, account).map_err(|e| map_err("open", &e))
}

impl SecretStore for KeyringStore {
    fn set(&self, account: &str, secret: &str) -> AppResult<()> {
        entry(account)?
            .set_password(secret)
            .map_err(|e| map_err("store", &e))
    }

    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>> {
        match entry(account)?.get_password() {
            Ok(s) => Ok(Some(Zeroizing::new(s))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err("read", &e)),
        }
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err("delete", &e)),
        }
    }
}

/// In-memory store for tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    pub map: std::sync::Mutex<std::collections::HashMap<String, Zeroizing<String>>>,
    pub fail: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl MemoryStore {
    fn check(&self) -> AppResult<()> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::SecretStore("simulated failure".into()));
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap().len()
    }
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn set(&self, account: &str, secret: &str) -> AppResult<()> {
        self.check()?;
        self.map
            .lock()
            .unwrap()
            .insert(account.into(), Zeroizing::new(secret.into()));
        Ok(())
    }

    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>> {
        self.check()?;
        Ok(self.map.lock().unwrap().get(account).cloned())
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        self.check()?;
        self.map.lock().unwrap().remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_never_include_secret_bytes() {
        let err = map_err("read", &keyring::Error::BadEncoding(b"hunter2".to_vec()));
        assert!(!err.to_string().contains("hunter2"));
        assert!(!format!("{err:?}").contains("hunter2"));
    }

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryStore::default();
        s.set("a", "pw").unwrap();
        assert_eq!(
            s.get("a").unwrap().as_deref().map(String::as_str),
            Some("pw")
        );
        s.delete("a").unwrap();
        s.delete("a").unwrap();
        assert!(s.get("a").unwrap().is_none());
    }

    /// Talks to the real OS keyring; run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "uses the real OS keyring"]
    fn keyring_round_trip() {
        let account = format!("test:{}", uuid::Uuid::new_v4());
        let s = KeyringStore;
        s.set(&account, "pw").unwrap();
        assert_eq!(
            s.get(&account).unwrap().as_deref().map(String::as_str),
            Some("pw")
        );
        s.delete(&account).unwrap();
        assert!(s.get(&account).unwrap().is_none());
    }
}
