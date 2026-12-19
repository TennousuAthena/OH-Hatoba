//! The wrapping key and authentication policy stay in HUKS. Only the wrapped
//! bytes, per-operation challenge and authenticated result cross the C ABI.
use super::{
    AppResult, Key32,
    binding::{Backend, Record, stale},
    unavailable,
};
use zeroize::Zeroizing;

unsafe extern "C" {
    fn hatoba_huks_exists(slot: u32) -> i32;
    fn hatoba_huks_delete(slot: u32) -> i32;
    fn hatoba_huks_seal(
        slot: u32,
        mask: u32,
        key: *const u8,
        nonce: *mut u8,
        cipher: *mut u8,
    ) -> i32;
    fn hatoba_huks_begin(
        slot: u32,
        nonce: *const u8,
        cipher: *const u8,
        handle: *mut u64,
        challenge: *mut u8,
    ) -> i32;
    fn hatoba_huks_open(
        handle: u64,
        cipher: *const u8,
        token: *const u8,
        length: u32,
        key: *mut u8,
    ) -> i32;
    fn hatoba_huks_abort(handle: u64);
    fn hatoba_biometric_remove() -> i32;
}

pub(super) struct Huks;
fn check(status: i32) -> AppResult<()> {
    match status {
        0 => Ok(()),
        1 => Err(stale()),
        _ => Err(unavailable()),
    }
}
impl Backend for Huks {
    fn exists(&self, slot: u8) -> bool {
        unsafe { hatoba_huks_exists(slot.into()) == 0 }
    }
    fn delete(&self, slot: u8) -> AppResult<()> {
        match unsafe { hatoba_huks_delete(slot.into()) } {
            0 | 1 => Ok(()),
            _ => Err(unavailable()),
        }
    }
    fn retire_legacy(&self) -> AppResult<()> {
        check(unsafe { hatoba_biometric_remove() })
    }
    fn seal(&self, record: &mut Record, key: &Key32) -> AppResult<()> {
        check(unsafe {
            hatoba_huks_seal(
                record.slot.into(),
                record.mask.into(),
                key.as_ptr(),
                record.nonce.as_mut_ptr(),
                record.cipher.as_mut_ptr(),
            )
        })
        .map_err(|_| unavailable())
    }
    fn begin(&self, record: &Record, challenge: &mut [u8; 32]) -> AppResult<u64> {
        let mut handle = 0;
        check(unsafe {
            hatoba_huks_begin(
                record.slot.into(),
                record.nonce.as_ptr(),
                record.cipher.as_ptr(),
                &mut handle,
                challenge.as_mut_ptr(),
            )
        })?;
        Ok(handle)
    }
    fn open(&self, handle: u64, record: &Record, token: &[u8]) -> AppResult<Key32> {
        let mut key = Zeroizing::new([0; 32]);
        check(unsafe {
            hatoba_huks_open(
                handle,
                record.cipher.as_ptr(),
                token.as_ptr(),
                token.len() as u32,
                key.as_mut_ptr(),
            )
        })?;
        Ok(key)
    }
    fn abort(&self, handle: u64) {
        unsafe { hatoba_huks_abort(handle) }
    }
}
