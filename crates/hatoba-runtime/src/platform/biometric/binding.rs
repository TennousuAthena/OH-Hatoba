//! A single atomically replaced file selects one of two device key aliases.
//! Until the new unlock has actually succeeded, cancellation only deletes the
//! candidate. A stale v1 Asset is never consulted to unlock a vault.
use super::{AppError, AppHandle, AppResult, ErrorCode, Key32, unavailable};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

const RECORD: &str = "biometric-v2.bin";
const SIZE: usize = 2 + 12 + 48; // slot, policy, GCM nonce, sealed vault key + tag
static OPERATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) fn stale() -> AppError {
    AppError::new(
        ErrorCode::BiometricStale,
        "The local biometric binding is no longer valid",
    )
}

pub(super) struct Record {
    pub slot: u8,
    pub mask: u8,
    pub nonce: [u8; 12],
    pub cipher: [u8; 48],
}
impl Record {
    fn load(dir: &Path) -> AppResult<Option<Self>> {
        let path = dir.join(RECORD);
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(unavailable()),
            Ok(meta) => meta,
        };
        if !meta.is_file() || meta.len() != SIZE as u64 {
            return Err(stale());
        }
        let mut bytes = [0; SIZE];
        File::open(path)
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|_| unavailable())?;
        if bytes[0] > 1 || !(1..=3).contains(&bytes[1]) {
            return Err(stale());
        }
        Ok(Some(Self {
            slot: bytes[0],
            mask: bytes[1],
            nonce: bytes[2..14].try_into().unwrap(),
            cipher: bytes[14..].try_into().unwrap(),
        }))
    }

    fn save(&self, dir: &Path) -> AppResult<()> {
        let tmp = dir.join(format!(".biometric-{}.tmp", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|_| unavailable())?;
        let result = (|| {
            file.write_all(&[self.slot, self.mask])?;
            file.write_all(&self.nonce)?;
            file.write_all(&self.cipher)?;
            file.sync_all()?;
            fs::rename(&tmp, dir.join(RECORD))
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.map_err(|_| unavailable())
    }
}

pub(super) trait Backend: Sync {
    fn exists(&self, slot: u8) -> bool;
    fn delete(&self, slot: u8) -> AppResult<()>;
    fn retire_legacy(&self) -> AppResult<()>;
    fn seal(&self, record: &mut Record, key: &Key32) -> AppResult<()>;
    fn begin(&self, record: &Record, challenge: &mut [u8; 32]) -> AppResult<u64>;
    /// Takes ownership of the session, including on token rejection.
    fn open(&self, handle: u64, record: &Record, token: &[u8]) -> AppResult<Key32>;
    fn abort(&self, handle: u64);
}

struct Session<'a> {
    keys: &'a dyn Backend,
    handle: Option<u64>,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.handle.take() {
            self.keys.abort(id);
        }
    }
}
struct Candidate<'a> {
    keys: &'a dyn Backend,
    slot: u8,
    committed: bool,
}
impl Drop for Candidate<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.keys.delete(self.slot);
        }
    }
}

async fn authenticate(keys: &dyn Backend, app: &AppHandle, record: &Record) -> AppResult<Key32> {
    let mut challenge = [0; 32];
    let handle = keys.begin(record, &mut challenge)?;
    let mut session = Session {
        keys,
        handle: Some(handle),
    };
    let mut result = app
        .service(
            "biometric_auth",
            serde_json::json!({"challenge": challenge, "mask": record.mask}),
        )
        .await
        .map_err(|_| unavailable())?;
    let bytes = result
        .as_array_mut()
        .filter(|a| (1..=1024).contains(&a.len()))
        .ok_or_else(unavailable)?;
    let mut token = Zeroizing::new(Vec::with_capacity(bytes.len()));
    for byte in bytes {
        token.push(
            byte.take()
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(unavailable)?,
        );
    }
    keys.open(session.handle.take().unwrap(), record, &token)
}

// One regular vault per OHOS process. Also recover after a restart between
// publishing the new record and retiring the previous key.
static CLEANUP_PENDING: AtomicBool = AtomicBool::new(true);

fn retire_previous(keys: &dyn Backend, dir: &Path, active: u8) {
    let retired = File::open(dir).and_then(|f| f.sync_all()).is_ok()
        && keys.delete(active ^ 1).is_ok()
        && keys.retire_legacy().is_ok();
    CLEANUP_PENDING.store(!retired, Ordering::Release);
    if !retired {
        tracing::warn!("Biometric binding committed. Previous key cleanup will retry.");
    }
}

pub(super) fn enrolled(keys: &dyn Backend, dir: &Path) -> bool {
    // Read the active slot under the same guard as a cleanup attempt. A stale
    // read must never delete the new alias while enrollment is in progress.
    let guard = OPERATION.try_lock().ok();
    let Ok(Some(record)) = Record::load(dir) else {
        return false;
    };
    if !keys.exists(record.slot) {
        return false;
    }
    if guard.is_some() && CLEANUP_PENDING.load(Ordering::Acquire) {
        retire_previous(keys, dir, record.slot);
    }
    true
}

pub(super) async fn unlock(keys: &dyn Backend, dir: &Path, app: &AppHandle) -> AppResult<Key32> {
    let _guard = OPERATION.try_lock().map_err(|_| unavailable())?;
    let record = Record::load(dir)?.ok_or_else(stale)?;
    authenticate(keys, app, &record).await
}

pub(super) async fn enroll(
    keys: &dyn Backend,
    dir: &Path,
    app: &AppHandle,
    mask: u8,
    key: &Key32,
) -> AppResult<()> {
    let _guard = OPERATION.try_lock().map_err(|_| unavailable())?;
    if !(1..=3).contains(&mask) {
        return Err(unavailable());
    }
    let slot = match Record::load(dir) {
        Ok(Some(previous)) => previous.slot ^ 1,
        Ok(None) => 0,
        Err(e) if e.code == ErrorCode::BiometricStale => 0,
        Err(e) => return Err(e),
    };
    // Reclaim a candidate left by an interrupted rebind, never the active alias.
    keys.delete(slot)?;
    let mut candidate = Candidate {
        keys,
        slot,
        committed: false,
    };
    let mut record = Record {
        slot,
        mask,
        nonce: [0; 12],
        cipher: [0; 48],
    };
    keys.seal(&mut record, key)?;
    let verified = authenticate(keys, app, &record)
        .await
        .map_err(|_| unavailable())?;
    if verified.as_slice() != key.as_slice() {
        return Err(unavailable());
    }
    // A lock or vault replacement while the system prompt was open cancels enrollment.
    crate::state::state(app).with_unlocked(|vault| {
        if vault.vault_key_copy()?.as_slice() != verified.as_slice() {
            return Err(unavailable());
        }
        record.save(dir)?;
        candidate.committed = true;
        Ok(())
    })?;
    // The rename committed this binding. A cleanup failure cannot undo it.
    retire_previous(keys, dir, slot);
    Ok(())
}

pub(super) fn remove(keys: &dyn Backend, dir: &Path) -> AppResult<()> {
    let _guard = OPERATION.try_lock().map_err(|_| unavailable())?;
    // Revoke the active alias last so a failed disable leaves the switch accurate.
    let active = match Record::load(dir) {
        Ok(Some(r)) => r.slot,
        Ok(None) => 0,
        Err(e) if e.code == ErrorCode::BiometricStale => 0,
        Err(e) => return Err(e),
    };
    keys.retire_legacy()?;
    keys.delete(active ^ 1)?;
    keys.delete(active)?;
    // Both HUKS aliases have been revoked. Leftover ciphertext cannot unlock.
    CLEANUP_PENDING.store(false, Ordering::Release);
    if let Err(e) = fs::remove_file(dir.join(RECORD))
        && e.kind() != ErrorKind::NotFound
    {
        tracing::warn!("Revoked biometric binding left an unreadable record.");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
