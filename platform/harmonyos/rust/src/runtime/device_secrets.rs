//! The portable vault can open with its master password or recovery code even
//! while Asset Store cannot provide the key for this device's local credentials.
use hatoba_core::{Error, Key32, Result, SecretStore};
use hatoba_runtime::secrets::EnvelopeSecretStore;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use zeroize::Zeroizing;

pub(super) struct DeviceSecrets {
    directory: PathBuf,
    diagnostics: bool,
    load_key: fn(bool, bool) -> Result<Key32>,
    store: Mutex<Option<EnvelopeSecretStore>>,
}

impl DeviceSecrets {
    pub(super) fn new(root: &Path, diagnostics: bool) -> Self {
        // Older diagnostic sessions used the production alias. Leave those
        // files alone and use a fresh namespace with the diagnostic alias.
        Self {
            directory: root.join(if diagnostics {
                "diagnostic-secrets"
            } else {
                "secrets"
            }),
            diagnostics,
            load_key: device_key,
            store: Mutex::new(None),
        }
    }

    fn with_store<T>(
        &self,
        operation: impl FnOnce(&EnvelopeSecretStore) -> Result<T>,
    ) -> Result<T> {
        let mut cached = self.store.lock().map_err(|_| Error::Poisoned)?;
        if cached.is_none() {
            // A missing alias with existing ciphertext is not first use.
            // Fail closed and retry on the next request, including after I/O errors.
            let allow_create = match fs::symlink_metadata(&self.directory) {
                Ok(meta) if meta.is_dir() => {
                    fs::read_dir(&self.directory)?.next().transpose()?.is_none()
                }
                Ok(_) => return Err(unavailable()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                Err(e) => return Err(e.into()),
            };
            let key = (self.load_key)(allow_create, self.diagnostics)?;
            *cached = Some(EnvelopeSecretStore::new(&self.directory, key)?);
        }
        let result = operation(cached.as_ref().ok_or_else(unavailable)?);
        if result.is_err() {
            *cached = None;
        }
        result
    }
}

impl SecretStore for DeviceSecrets {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>> {
        self.with_store(|store| store.get(key))
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.with_store(|store| {
            // A restored directory may belong to a different device key.
            // Never overwrite a record this key cannot authenticate.
            drop(store.get(key)?);
            store.set(key, value)
        })
    }

    fn delete(&self, key: &str) -> Result<()> {
        self.with_store(|store| {
            drop(store.get(key)?);
            store.delete(key)
        })
    }
}

fn unavailable() -> Error {
    Error::Io(std::io::Error::other(
        "Native secure key storage is unavailable",
    ))
}

#[cfg(target_env = "ohos")]
fn device_key(allow_create: bool, diagnostics: bool) -> Result<Key32> {
    unsafe extern "C" {
        fn hatoba_device_key(out: *mut u8, candidate: *const u8, diagnostic: u32) -> i32;
    }
    let candidate = allow_create
        .then(hatoba_core::crypto::random_key)
        .transpose()?;
    let mut key = Zeroizing::new([0; 32]);
    // A null candidate requests lookup only, even if the alias is missing.
    let status = unsafe {
        hatoba_device_key(
            key.as_mut_ptr(),
            candidate.as_ref().map_or(std::ptr::null(), |k| k.as_ptr()),
            u32::from(diagnostics),
        )
    };
    if status != 0 {
        return Err(unavailable());
    }
    Ok(key)
}

#[cfg(not(target_env = "ohos"))]
fn device_key(_: bool, _: bool) -> Result<Key32> {
    Err(unavailable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hatoba_core::{Vault, platform::secret_keys::SYNC_SESSION};
    use hatoba_runtime::state::AppState;
    use std::sync::Arc;

    fn area() -> PathBuf {
        let path = std::env::temp_dir().join(format!("hatoba-secrets-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn unavailable_asset_does_not_prevent_master_unlock() {
        let root = area();
        let mut secrets = DeviceSecrets::new(&root, false);
        secrets.load_key = |_, _| Err(unavailable());
        let mut vault = Vault::open_in_memory().unwrap();
        let passphrase = uuid::Uuid::new_v4().to_string();
        vault.create(&passphrase).unwrap();
        vault.lock();
        let state = AppState::with_secrets(vault, false, Arc::new(secrets));
        assert!(state.secrets.get(SYNC_SESSION).is_err());
        assert!(state.secrets.set(SYNC_SESSION, "fixture").is_err());
        state.vault().unlock(&passphrase).unwrap();
        assert!(state.vault().is_unlocked());
        assert!(!root.join("secrets").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lookup_only_with_existing_records_and_retry_after_failure() {
        let root = area();
        let old = EnvelopeSecretStore::new(&root.join("secrets"), Zeroizing::new([1; 32])).unwrap();
        old.set(SYNC_SESSION, "initial").unwrap();
        let mut secrets = DeviceSecrets::new(&root, false);
        secrets.load_key = |allow_create, diagnostics| {
            assert!(!allow_create && !diagnostics);
            Err(unavailable())
        };
        assert!(secrets.get(SYNC_SESSION).is_err());
        assert!(secrets.set(SYNC_SESSION, "replacement").is_err());
        assert!(secrets.delete(SYNC_SESSION).is_err());
        secrets.load_key = |_, _| Ok(Zeroizing::new([2; 32]));
        assert!(secrets.set(SYNC_SESSION, "replacement").is_err());
        assert!(secrets.delete(SYNC_SESSION).is_err());
        secrets.load_key = |_, _| Ok(Zeroizing::new([1; 32]));
        assert!(secrets.get(SYNC_SESSION).unwrap().unwrap().as_str() == "initial");
        secrets.set(SYNC_SESSION, "replacement").unwrap();
        assert!(old.get(SYNC_SESSION).unwrap().unwrap().as_str() == "replacement");
        secrets.delete(SYNC_SESSION).unwrap();
        assert!(old.get(SYNC_SESSION).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn diagnostics_has_its_own_directory_and_alias() {
        let root = area();
        let mut diagnostics = DeviceSecrets::new(&root, true);
        diagnostics.load_key = |allow_create, diagnostic| {
            assert!(allow_create && diagnostic);
            Ok(Zeroizing::new([3; 32]))
        };
        diagnostics.set(SYNC_SESSION, "fixture").unwrap();
        assert!(!root.join("secrets").exists());
        let mut reopened = DeviceSecrets::new(&root, true);
        reopened.load_key = |allow_create, diagnostic| {
            assert!(!allow_create && diagnostic);
            Ok(Zeroizing::new([3; 32]))
        };
        assert!(reopened.get(SYNC_SESSION).unwrap().unwrap().as_str() == "fixture");
        fs::remove_dir_all(root).unwrap();
    }
}
