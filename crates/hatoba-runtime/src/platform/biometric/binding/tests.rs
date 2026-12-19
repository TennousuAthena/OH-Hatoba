use super::*;
use crate::{
    host::SystemServices,
    state::{AppState, state},
};
use hatoba_core::{KdfParams, Vault, crypto::random_key, platform::MemorySecretStore};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

// Stand in for HUKS and UserAuth, with one-use session handles. The test backend
// keeps generated keys in memory and writes only opaque fixture bytes to disk.
#[derive(Default)]
struct Device(Mutex<Simulated>);

#[derive(Default)]
struct Simulated {
    slots: [Option<Key32>; 2],
    sequence: u64,
    session: Option<(u64, u8)>,
    aborts: usize,
    retired: usize,
    asset_outage: bool,
    response: Option<AppResult<Value>>,
}

impl Backend for Device {
    fn exists(&self, slot: u8) -> bool {
        self.0.lock().unwrap().slots[usize::from(slot)].is_some()
    }

    fn delete(&self, slot: u8) -> AppResult<()> {
        self.0.lock().unwrap().slots[usize::from(slot)] = None;
        Ok(())
    }

    fn retire_legacy(&self) -> AppResult<()> {
        let mut device = self.0.lock().unwrap();
        if device.asset_outage {
            return Err(unavailable());
        }
        device.retired += 1;
        Ok(())
    }

    fn seal(&self, record: &mut Record, key: &Key32) -> AppResult<()> {
        self.0.lock().unwrap().slots[usize::from(record.slot)] = Some(key.clone());
        record.nonce.copy_from_slice(&random_key()?[..12]);
        record.cipher[..32].copy_from_slice(random_key()?.as_slice());
        Ok(())
    }

    fn begin(&self, record: &Record, challenge: &mut [u8; 32]) -> AppResult<u64> {
        if !self.exists(record.slot) {
            return Err(stale());
        }
        let mut device = self.0.lock().unwrap();
        device.sequence += 1;
        let handle = device.sequence;
        assert!(device.session.replace((handle, record.mask)).is_none());
        challenge[..8].copy_from_slice(&handle.to_le_bytes());
        Ok(handle)
    }

    fn open(&self, handle: u64, record: &Record, token: &[u8]) -> AppResult<Key32> {
        let mut device = self.0.lock().unwrap();
        assert_eq!(device.session.take(), Some((handle, record.mask)));
        if token != handle.to_le_bytes() {
            return Err(unavailable());
        }
        device.slots[usize::from(record.slot)]
            .clone()
            .ok_or_else(stale)
    }

    fn abort(&self, handle: u64) {
        let mut device = self.0.lock().unwrap();
        assert_eq!(device.session.take().unwrap().0, handle);
        device.aborts += 1;
    }
}

#[async_trait::async_trait]
impl SystemServices for Device {
    async fn call(&self, method: &str, args: Value) -> AppResult<Value> {
        assert_eq!(method, "biometric_auth");
        // Let the test suspend, lock the vault, or cancel while the prompt is open.
        tokio::task::yield_now().await;
        let mut device = self.0.lock().unwrap();
        let (handle, mask) = device.session.unwrap();
        assert_eq!(args["mask"], mask);
        let challenge: [u8; 32] = serde_json::from_value(args["challenge"].clone()).unwrap();
        assert!(challenge[..8] == handle.to_le_bytes());
        device
            .response
            .take()
            .unwrap_or_else(|| Ok(json!(&challenge[..8])))
    }
}

#[tokio::test]
async fn binding_changes_only_after_authorized_readback_of_the_current_vault() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let device = Arc::new(Device::default());
    let keys = device.as_ref();
    let mut vault = Vault::open_in_memory().unwrap();
    vault
        .create_with_params("generated fixture only", KdfParams::for_tests())
        .unwrap();
    let key = vault.vault_key_copy().unwrap();
    let app = AppHandle::new(
        AppState::with_secrets(vault, false, Arc::new(MemorySecretStore::new())),
        device.clone(),
    );

    assert!(!enrolled(keys, dir));
    for mask in [0, 4] {
        assert!(enroll(keys, dir, &app, mask, &key).await.is_err());
    }
    enroll(keys, dir, &app, 1, &key).await.unwrap();
    assert!(enrolled(keys, dir) && keys.exists(0) && !keys.exists(1));
    let original = fs::read(dir.join(RECORD)).unwrap();
    assert!(!original.windows(32).any(|bytes| bytes == key.as_slice()));
    let unchanged = || {
        assert!(keys.exists(0) && !keys.exists(1));
        assert!(fs::read(dir.join(RECORD)).unwrap() == original);
        let sim = device.0.lock().unwrap();
        assert!(sim.session.is_none());
        assert_eq!(sim.retired, 1);
    };

    // Malformed replies and cancellation abort before handing ownership to open.
    for response in [
        Err(unavailable()),
        Ok(Value::Null),
        Ok(json!([])),
        Ok(json!([256])),
        Ok(json!([1, -1])),
        Ok(json!([1.5])),
        Ok(json!(vec![1; 1025])),
    ] {
        let before = device.0.lock().unwrap().aborts;
        device.0.lock().unwrap().response = Some(response);
        assert!(enroll(keys, dir, &app, 3, &key).await.is_err());
        assert_eq!(device.0.lock().unwrap().aborts, before + 1);
        unchanged();
    }
    // A well-formed rejected token consumes the session without a second abort.
    device.0.lock().unwrap().response = Some(Ok(json!([0])));
    assert!(enroll(keys, dir, &app, 2, &key).await.is_err());
    unchanged();
    assert!(
        enroll(keys, dir, &app, 2, &random_key().unwrap())
            .await
            .is_err()
    );
    unchanged();

    let mut pending = Box::pin(enroll(keys, dir, &app, 3, &key));
    assert!(futures::poll!(&mut pending).is_pending());
    assert!(keys.exists(1) && device.0.lock().unwrap().session.is_some());
    assert!(remove(keys, dir).is_err());
    assert!(unlock(keys, dir, &app).await.is_err());
    drop(pending);
    unchanged();

    let mut pending = Box::pin(enroll(keys, dir, &app, 3, &key));
    assert!(futures::poll!(&mut pending).is_pending());
    state(&app).vault().lock();
    assert_eq!(pending.await.unwrap_err().code, ErrorCode::Locked);
    unchanged();
    for _ in 0..2 {
        state(&app).vault().lock();
        let verified = unlock(keys, dir, &app).await.unwrap();
        assert!(verified.as_slice() == key.as_slice());
        state(&app).vault().unlock_with_vault_key(verified).unwrap();
    }
    enroll(keys, dir, &app, 3, &key).await.unwrap();
    assert!(enrolled(keys, dir) && !keys.exists(0) && keys.exists(1));
    assert_eq!(Record::load(dir).unwrap().unwrap().mask, 3);
    assert!(unlock(keys, dir, &app).await.unwrap().as_slice() == key.as_slice());

    keys.delete(1).unwrap();
    assert!(!enrolled(keys, dir));
    assert!(matches!(unlock(keys, dir, &app).await, Err(e) if e.code == ErrorCode::BiometricStale));
    fs::write(dir.join(RECORD), [0; 4]).unwrap();
    assert!(matches!(unlock(keys, dir, &app).await, Err(e) if e.code == ErrorCode::BiometricStale));
    enroll(keys, dir, &app, 2, &key).await.unwrap();
    // Failure after rename is a cleanup retry, not a failed enrollment.
    let retired = keys.0.lock().unwrap().retired;
    keys.0.lock().unwrap().asset_outage = true;
    enroll(keys, dir, &app, 1, &key).await.unwrap();
    assert!(enrolled(keys, dir));
    assert!(remove(keys, dir).is_err());
    assert!(enrolled(keys, dir));
    assert_eq!(keys.0.lock().unwrap().retired, retired);
    keys.0.lock().unwrap().asset_outage = false;
    assert!(enrolled(keys, dir));
    assert_eq!(keys.0.lock().unwrap().retired, retired + 1);
    assert!(unlock(keys, dir, &app).await.unwrap().as_slice() == key.as_slice());
    remove(keys, dir).unwrap();
    assert!(!dir.join(RECORD).exists() && !keys.exists(0) && !keys.exists(1));
    assert!(!enrolled(keys, dir));
    remove(keys, dir).unwrap();
}
