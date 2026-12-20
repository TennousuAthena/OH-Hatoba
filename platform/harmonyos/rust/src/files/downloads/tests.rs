use super::{Grants, MAX_BATCH};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    os::fd::AsRawFd,
    path::Path,
    time::Duration,
};

fn grants() -> Grants {
    Grants::new(&std::env::temp_dir()).unwrap()
}

fn select(files: &Grants, names: &[&str], uris: &[&str]) -> Vec<String> {
    let names = Grants::save_names(&json!({"names": names})).unwrap();
    serde_json::from_value(files.save_targets(&names, json!(uris)).unwrap()).unwrap()
}

fn request(handle: &str, name: &str) -> Value {
    json!({"localPath": handle, "remotePath": format!("/remote/{name}")})
}

#[test]
fn names_must_be_unique_bounded_file_components() {
    let longest = "界".repeat(85);
    let names = json!({"names": ["log (1).txt", longest]});
    assert_eq!(
        Grants::save_names(&names).unwrap(),
        ["log (1).txt", &longest]
    );
    for invalid in [
        "",
        "  ",
        ".",
        "..",
        "a/b",
        "a\\b",
        "a\0b",
        "a\nb",
        "a\u{7f}",
        &"界".repeat(86),
    ] {
        assert!(Grants::save_names(&json!({"names": [invalid]})).is_err());
    }
    for names in [json!([]), json!(null), json!([1]), json!(["a", "a"])] {
        assert!(Grants::save_names(&json!({"names": names})).is_err());
    }
    let too_many: Vec<_> = (0..=MAX_BATCH).map(|i| i.to_string()).collect();
    assert!(Grants::save_names(&json!({"names": too_many})).is_err());
}

#[test]
fn cancelled_and_malformed_responses_leave_no_partial_grants() {
    let files = grants();
    let names = Grants::save_names(&json!({"names": ["one", "two"]})).unwrap();
    assert_eq!(files.save_targets(&names, json!([])).unwrap(), json!([]));
    for bad in [
        json!(null),
        json!(["file://one"]),
        json!(["file://one", "file://one"]),
        json!(["file://one", "file://"]),
        json!(["file://one", "/raw"]),
        json!(["file://one", "file://two\0"]),
        json!(["file://one", false]),
    ] {
        assert!(files.save_targets(&names, bad).is_err());
    }
    assert!(files.downloads.lock().unwrap().waiting.is_empty());
}

#[test]
fn five_hundred_transfers_preserve_picker_order_without_holding_descriptors() {
    let files = grants();
    let names: Vec<_> = (0..500).map(|i| format!("file-{i}.log")).collect();
    let uris: Vec<_> = (0..500)
        .rev()
        .map(|i| format!("file://private/renamed-{i}"))
        .collect();
    let names = Grants::save_names(&json!({"names": names})).unwrap();
    let response = files.save_targets(&names, json!(uris)).unwrap();
    assert!(!response.to_string().contains("file://"));
    let handles: Vec<String> = serde_json::from_value(response).unwrap();
    assert_eq!(handles.len(), 500);
    let mut paths = Vec::new();
    for ((name, uri), handle) in names.iter().zip(&uris).zip(&handles) {
        assert!(handle.starts_with("grant://") && handle.ends_with(name));
        let mut args = request(handle, name);
        files.start_download(&mut args).unwrap().handoff();
        let path = args["localPath"].as_str().unwrap();
        assert_eq!(files.output_uri(path).as_ref(), Some(uri));
        assert_eq!(Path::new(path).parent(), Some(files.directory.as_path()));
        paths.push(path.to_owned());
    }
    assert!(files.entries.lock().unwrap().is_empty());
    assert_eq!(fs::read_dir(&files.directory).unwrap().count(), 0);
    for path in paths {
        files.release(&path);
    }
    assert!(files.downloads.lock().unwrap().running.is_empty());
}

#[test]
fn a_batch_handle_cannot_be_forged_repurposed_or_replayed() {
    let files = grants();
    let handles = select(&files, &["one", "two"], &["file://a", "file://b"]);
    for handle in ["file://a", "/raw", "grant://fake/one"] {
        assert!(files.start_download(&mut request(handle, "one")).is_err());
    }
    assert!(files.resolve(&handles[0], false).is_err());
    assert!(files.resolve(&handles[0], true).is_err());
    assert!(
        files
            .start_download(&mut request(&handles[0], "two"))
            .is_err()
    );
    assert!(
        files
            .start_download(&mut request(&handles[0], "one"))
            .is_err()
    );
    let mut args = request(&handles[1], "two");
    files.start_download(&mut args).unwrap().handoff();
    assert!(
        files
            .start_download(&mut request(&handles[1], "two"))
            .is_err()
    );
    assert!(files.start_download(&mut args).is_err());
    let path = args["localPath"].as_str().unwrap();
    files.release(path);
    assert!(
        files
            .start_download(&mut request(&handles[1], "two"))
            .is_err()
    );
}

#[test]
fn dropped_dispatch_removes_staging_and_discard_only_revokes_waiting_handles() {
    let files = grants();
    let handles = select(
        &files,
        &["one", "two", "three"],
        &["file://a", "file://b", "file://c"],
    );
    let mut args = request(&handles[0], "one");
    let pending = files.start_download(&mut args).unwrap();
    let path = args["localPath"].as_str().unwrap();
    fs::write(path, b"partial").unwrap();
    drop(pending);
    assert!(!Path::new(path).exists());
    assert!(files.output_uri(path).is_none());
    let mut args = request(&handles[1], "two");
    files.start_download(&mut args).unwrap().handoff();
    let path = args["localPath"].as_str().unwrap();
    files.discard_targets(&json!({"handles": handles})).unwrap();
    assert_eq!(files.output_uri(path).as_deref(), Some("file://b"));
    assert!(
        files
            .start_download(&mut request(&handles[2], "three"))
            .is_err()
    );
    files.release(path);
}

fn expire(files: &Grants, handle: &str) {
    let mut jobs = files.downloads.lock().unwrap();
    let (_, created) = jobs.waiting.get_mut(handle).unwrap();
    *created -= Duration::from_secs(301);
}

#[test]
fn an_expired_handle_fails_without_waiting_for_another_selection() {
    let files = grants();
    let handles = select(&files, &["one"], &["file://a"]);
    expire(&files, &handles[0]);
    let mut args = request(&handles[0], "one");
    assert!(files.start_download(&mut args).is_err());
    assert_eq!(args["localPath"], handles[0]);
    let jobs = files.downloads.lock().unwrap();
    assert!(jobs.waiting.is_empty() && jobs.running.is_empty());
}

#[test]
fn another_batch_cannot_reserve_a_waiting_or_running_target_until_release() {
    let files = grants();
    let first = select(&files, &["one"], &["file://reserved"]);
    let conflicting_batch = || {
        files.save_targets(
            &["two".to_string(), "renamed".to_string()],
            json!(["file://free", "file://reserved"]),
        )
    };
    assert!(conflicting_batch().is_err());
    assert_eq!(files.downloads.lock().unwrap().waiting.len(), 1);
    let mut args = request(&first[0], "one");
    files.start_download(&mut args).unwrap().handoff();
    let path = args["localPath"].as_str().unwrap();
    assert!(conflicting_batch().is_err());
    assert!(files.downloads.lock().unwrap().waiting.is_empty());
    assert_eq!(files.output_uri(path).as_deref(), Some("file://reserved"));
    files.release(path);
    assert_eq!(conflicting_batch().unwrap().as_array().unwrap().len(), 2);
}

#[test]
fn the_next_selection_reclaims_expired_waiting_handles() {
    let files = grants();
    let handles = select(&files, &["one", "two"], &["file://a", "file://b"]);
    expire(&files, &handles[0]);
    select(&files, &["new"], &["file://a"]);
    let jobs = files.downloads.lock().unwrap();
    assert!(!jobs.waiting.contains_key(&handles[0]));
    assert!(jobs.waiting.contains_key(&handles[1]));
}

#[tokio::test]
async fn a_late_picker_descriptor_is_consumed_once_and_release_preserves_the_saved_document() {
    let files = grants();
    let name = "a".repeat(255);
    let handles = select(&files, &[&name], &["file://renamed"]);
    let mut args = request(&handles[0], &name);
    files.start_download(&mut args).unwrap().handoff();
    let path = args["localPath"].as_str().unwrap();
    assert!(!path.contains(&name));
    fs::write(path, b"complete").unwrap();
    let target = files.directory.join("picker-document");
    fs::write(&target, b"old data with extra bytes").unwrap();
    let file = File::options().write(true).open(&target).unwrap();
    let output = unsafe { files.register(file.as_raw_fd(), "renamed", true) }.unwrap();
    drop(file);
    let fd = files.take_output(&output).unwrap();
    assert!(files.take_output(&output).is_err());
    files.commit_to(path, fd).await.unwrap();
    files.release(path);
    assert_eq!(fs::read(target).unwrap(), b"complete");
    assert!(!Path::new(path).exists());
    assert!(files.output_uri(path).is_none());
}

#[tokio::test]
async fn closing_before_commit_keeps_existing_bytes_and_blocks_new_downloads() {
    let files = grants();
    let handles = select(&files, &["one", "two"], &["file://a", "file://b"]);
    let mut args = request(&handles[0], "one");
    files.start_download(&mut args).unwrap().handoff();
    let path = args["localPath"].as_str().unwrap();
    fs::write(path, b"replacement").unwrap();
    let target = files.directory.join("untouched");
    fs::write(&target, b"previous").unwrap();
    let file = File::options().write(true).open(&target).unwrap();
    files.close();
    assert!(files.commit_to(path, file.into()).await.is_err());
    assert_eq!(fs::read(target).unwrap(), b"previous");
    assert!(
        files
            .start_download(&mut request(&handles[1], "two"))
            .is_err()
    );
    assert!(
        files
            .save_targets(&["new".to_owned()], json!(["file://new"]))
            .is_err()
    );
    files.release(path);
    assert!(!Path::new(path).exists());
}

#[tokio::test]
async fn single_document_download_still_uses_the_original_write_descriptor() {
    let files = grants();
    let target = files.directory.join("single");
    let file = File::create(&target).unwrap();
    let handle = unsafe { files.register(file.as_raw_fd(), "local.txt", true) }.unwrap();
    drop(file);
    let mut args = request(&handle, "remote.txt");
    files.start_download(&mut args).unwrap().handoff();
    let path = args["localPath"].as_str().unwrap();
    assert!(files.output_uri(path).is_none());
    fs::write(path, b"single").unwrap();
    files.commit(path).await.unwrap();
    files.release(path);
    assert_eq!(fs::read(target).unwrap(), b"single");
    assert!(files.resolve(&handle, true).is_err());
    assert!(!Path::new(path).exists());
}

#[test]
fn the_pending_limit_resets_when_the_page_discards_unused_batches() {
    let files = grants();
    let names: Vec<_> = (0..MAX_BATCH).map(|i| format!("entry-{i}")).collect();
    let batch = |n| {
        let uris: Vec<_> = names
            .iter()
            .map(|name| format!("file://batch-{n}/{name}"))
            .collect();
        files.save_targets(&names, json!(uris))
    };
    let first = batch(0).unwrap();
    let second = batch(1).unwrap();
    assert!(batch(2).is_err());
    files.discard_targets(&json!({"handles":first})).unwrap();
    let third = batch(2).unwrap();
    for handles in [second, third] {
        files.discard_targets(&json!({"handles":handles})).unwrap();
    }
    assert!(files.downloads.lock().unwrap().waiting.is_empty());
}
