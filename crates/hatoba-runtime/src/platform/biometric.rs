//! HUKS binds this device's optional unlock copy. Password and recovery envelopes
//! stay in the shared vault. A diagnostic WebView never receives a binding directory.
use crate::{
    error::{AppError, AppResult, ErrorCode},
    host::AppHandle,
};
use hatoba_core::{crypto::Key32, platform::SecretStore};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(test, target_env = "ohos"))]
mod binding;
#[cfg(target_env = "ohos")]
mod native;

static AVAILABLE: AtomicBool = AtomicBool::new(false);
pub(crate) fn configure(available: bool) {
    AVAILABLE.store(available, Ordering::Relaxed);
}
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}
fn unavailable() -> AppError {
    AppError::new(
        ErrorCode::BiometricUnavailable,
        "Biometric unlock unavailable or cancelled",
    )
}

async fn types(app: &AppHandle) -> AppResult<u8> {
    if app.biometric_directory().is_none() {
        return Err(unavailable());
    }
    let mask = app
        .service("biometric_types", serde_json::json!({}))
        .await
        .map_err(|_| unavailable())?;
    match mask.as_u64() {
        Some(n @ 1..=3) => Ok(n as u8),
        _ => Err(unavailable()),
    }
}

/// Recheck on vault status reads, including return from system enrollment.
/// Availability affects the UI only. HUKS independently authorizes every unwrap.
pub async fn refresh(app: &AppHandle) {
    if app.biometric_directory().is_some() {
        configure(types(app).await.is_ok());
    }
}

pub fn enrolled(app: &AppHandle, _: &dyn SecretStore) -> bool {
    #[cfg(target_env = "ohos")]
    if let Some(dir) = app.biometric_directory() {
        return binding::enrolled(&native::Huks, dir);
    }
    let _ = app;
    false
}

pub fn remove(app: &AppHandle, _: &dyn SecretStore) -> AppResult<()> {
    #[cfg(target_env = "ohos")]
    if let Some(dir) = app.biometric_directory() {
        return binding::remove(&native::Huks, dir);
    }
    let _ = app;
    Err(unavailable())
}

pub async fn enroll(app: &AppHandle, _: &dyn SecretStore, key: &Key32) -> AppResult<()> {
    #[cfg(target_env = "ohos")]
    if let Some(dir) = app.biometric_directory() {
        let mask = types(app).await?;
        return binding::enroll(&native::Huks, dir, app, mask, key).await;
    }
    let _ = (app, key);
    Err(unavailable())
}

pub async fn unlock(app: &AppHandle, _: &dyn SecretStore) -> AppResult<Key32> {
    #[cfg(target_env = "ohos")]
    if let Some(dir) = app.biometric_directory() {
        return binding::unlock(&native::Huks, dir, app).await;
    }
    let _ = app;
    Err(unavailable())
}
