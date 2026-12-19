//! FilePicker gives us the destination URIs together. Keep those private and
//! open each file only when its SFTP transfer has finished staging the bytes.
use super::{AppError, AppResult, Grants, HashMap, Ordering, PathBuf, Value};
use std::{collections::HashSet, time::Instant};

const MAX_BATCH: usize = 500;
const PENDING_SECONDS: u64 = 300;

#[derive(Default)]
pub(super) struct Downloads {
    waiting: HashMap<String, (String, Instant)>,
    running: HashMap<String, String>,
}

/// Until dispatch has queued the transfer, the caller owns cleanup, including
/// when the request future is cancelled. Afterwards the transfer releases it.
pub(crate) struct Starting<'a> {
    files: &'a Grants,
    path: Option<String>,
}

impl Starting<'_> {
    pub fn queued(mut self) {
        self.path.take();
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            self.files.release(path);
        }
    }
}

fn invalid() -> AppError {
    AppError::invalid("file", "Invalid batch download selection")
}

impl Grants {
    pub fn save_names(args: &Value) -> AppResult<Vec<String>> {
        let names: Vec<String> =
            serde_json::from_value(args["names"].clone()).map_err(|_| invalid())?;
        if !(1..=MAX_BATCH).contains(&names.len())
            || names.iter().any(|n| {
                n.trim().is_empty()
                    || n.len() > 255
                    || n == "."
                    || n == ".."
                    || n.contains(['/', '\\', '\0'])
                    || n.chars().any(char::is_control)
            })
            || names.iter().collect::<HashSet<_>>().len() != names.len()
        {
            return Err(invalid());
        }
        Ok(names)
    }

    pub fn save_targets(&self, names: &[String], result: Value) -> AppResult<Value> {
        let uris: Vec<String> = serde_json::from_value(result).map_err(|_| invalid())?;
        if uris.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        if uris.len() != names.len()
            || uris
                .iter()
                .any(|u| !u.starts_with("file://") || u.len() <= 7 || u.contains('\0'))
            || uris.iter().collect::<HashSet<_>>().len() != uris.len()
            || self.closed.load(Ordering::Acquire)
        {
            return Err(invalid());
        }
        let mut jobs = self.downloads.lock().unwrap_or_else(|e| e.into_inner());
        // A page may disappear without consuming a response. Never expire an
        // already queued transfer, which may wait behind a large file.
        jobs.waiting
            .retain(|_, (_, at)| at.elapsed().as_secs() < PENDING_SECONDS);
        let requested: HashSet<_> = uris.iter().collect();
        if jobs
            .waiting
            .values()
            .any(|(uri, _)| requested.contains(uri))
            || jobs.running.values().any(|uri| requested.contains(uri))
        {
            return Err(AppError::invalid("file", "Save destination already in use"));
        }
        if jobs.waiting.len() + uris.len() > MAX_BATCH * 2 {
            return Err(AppError::invalid("file", "Too many pending save requests"));
        }
        let mut handles = Vec::with_capacity(names.len());
        for (name, uri) in names.iter().zip(uris) {
            let handle = format!("grant://{}/{name}", uuid::Uuid::new_v4());
            jobs.waiting.insert(handle.clone(), (uri, Instant::now()));
            handles.push(Value::String(handle));
        }
        Ok(Value::Array(handles))
    }

    pub fn discard_targets(&self, args: &Value) -> AppResult<Value> {
        let handles: Vec<String> =
            serde_json::from_value(args["handles"].clone()).map_err(|_| invalid())?;
        if handles.len() > MAX_BATCH {
            return Err(invalid());
        }
        let mut jobs = self.downloads.lock().unwrap_or_else(|e| e.into_inner());
        for handle in handles {
            jobs.waiting.remove(&handle);
        }
        Ok(Value::Null)
    }

    pub fn start_download(&self, args: &mut Value) -> AppResult<Starting<'_>> {
        let handle = args["localPath"].as_str().ok_or_else(invalid)?;
        let mut jobs = self.downloads.lock().unwrap_or_else(|e| e.into_inner());
        let path = if let Some((uri, selected)) = jobs.waiting.remove(handle) {
            let remote = args["remotePath"].as_str().ok_or_else(invalid)?;
            if handle.rsplit('/').next() != remote.rsplit('/').next()
                || selected.elapsed().as_secs() >= PENDING_SECONDS
                || self.closed.load(Ordering::Acquire)
            {
                return Err(invalid());
            }
            // Avoid appending the SFTP .part suffix to a user-supplied long name.
            let path = self
                .directory
                .join(uuid::Uuid::new_v4().to_string())
                .to_string_lossy()
                .into_owned();
            jobs.running.insert(path.clone(), uri);
            path
        } else {
            // Existing single-file selection, already backed by a descriptor.
            self.resolve(handle, true)?
        };
        args["localPath"] = Value::String(path.clone());
        Ok(Starting {
            files: self,
            path: Some(path),
        })
    }

    pub fn output_uri(&self, path: &str) -> Option<String> {
        self.downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .running
            .get(path)
            .cloned()
    }

    pub(super) fn release_download(&self, path: &str) -> bool {
        if self
            .downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .running
            .remove(path)
            .is_some()
        {
            let _ = std::fs::remove_file(PathBuf::from(path));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
