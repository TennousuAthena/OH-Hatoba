use crate::{
    dispatch,
    host::{
        self, AppHandle, Message, SystemServices,
        ipc::{InvokeResponseBody, IpcResponse},
    },
    state::AppState,
};
use hatoba_core::{KdfParams, Vault, platform::MemorySecretStore};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Services {
    quits: AtomicUsize,
}

#[async_trait::async_trait]
impl SystemServices for Services {
    async fn call(&self, method: &str, _: Value) -> crate::error::AppResult<Value> {
        if method == "window_zoom" {
            return Ok(json!({"zoom": 125, "max": 200}));
        }
        if method == "app_quit" {
            self.quits.fetch_add(1, Ordering::Relaxed);
            return Ok(Value::Null);
        }
        Err(crate::error::AppError::internal(
            "No OS services in this test",
        ))
    }
}
fn app() -> AppHandle {
    app_with_services(Arc::default())
}

fn app_with_services(services: Arc<Services>) -> AppHandle {
    let mut vault = Vault::open_in_memory().unwrap();
    vault
        .create_with_params("generated portable test only", KdfParams::for_tests())
        .unwrap();
    AppHandle::new(
        AppState::with_secrets(vault, false, Arc::new(MemorySecretStore::new())),
        services,
    )
}
#[tokio::test]
async fn generated_dispatch_uses_real_vault_commands_and_preserves_agent_configuration() {
    let app = app();
    assert!(crate::SUPPORTED_COMMANDS.len() > 170);
    for name in [
        "workspace_snapshot",
        "terminal_ack",
        "hosts_delete",
        "hosts_set_favorite",
        "sftp_stat",
        "known_hosts_list",
        "known_host_delete",
        "known_hosts_import_preview",
        "known_hosts_import",
        "deploy_sign_in",
        "deploy_sign_in_again",
        "deploy_sign_in_cancel",
        "ai_suggest_message",
        "ai_suggest_stop",
        "star_prompt_get",
        "star_prompt_done",
    ] {
        assert!(crate::SUPPORTED_COMMANDS.contains(&name), "{name}");
    }
    for name in [
        "local_open",
        "sftp_download_into",
        "sftp_edit_open",
        "app_menu_set",
        "autostart_get",
        "autostart_set",
        "update_download",
        "update_install",
        "update_take_upgrade",
        "update_take_failed",
    ] {
        assert!(!crate::SUPPORTED_COMMANDS.contains(&name), "{name}");
    }
    let info = dispatch(&app, "app_info", json!({})).await.unwrap();
    assert_eq!(info["platform"], "harmonyos");
    assert_eq!(info["installs_on_quit"], false);
    assert_eq!(
        dispatch(&app, "window_zoom", json!({"percent": 127}))
            .await
            .unwrap(),
        json!({"zoom": 125, "max": 200})
    );
    assert_eq!(
        dispatch(&app, "vault_status", json!({})).await.unwrap()["state"],
        "unlocked"
    );
    let saved = dispatch(&app, "host_save", json!({"input":{
        "name":"generated fixture", "address":"127.0.0.1", "port":22, "username":"fixture", "auth_kind":"agent",
        "tags":["device-test"], "favorite":false, "proxy_mode":"direct", "note":"", "ai_notes":"", "env":[]
    }})).await.unwrap();
    assert_eq!(saved["auth_kind"], "agent");
    let listed = dispatch(&app, "hosts_list", json!({})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["auth_kind"], "agent");
    assert!(
        dispatch(&app, "host_save", json!({"input":{}}))
            .await
            .is_err()
    );
    assert!(dispatch(&app, "local_open", json!({})).await.is_err());
    dispatch(&app, "vault_lock", json!({})).await.unwrap();
    assert!(dispatch(&app, "hosts_list", json!({})).await.is_err());
}

#[tokio::test]
async fn quit_prompts_for_unfinished_work_and_only_exits_after_confirmation_or_when_idle() {
    let services = Arc::new(Services::default());
    let app = app_with_services(services.clone());
    crate::commands::app::request_quit(app.clone(), vec!["ongoing".into()])
        .await
        .unwrap();
    assert_eq!(services.quits.load(Ordering::Relaxed), 0);
    let Some(Message::Json(event)) = app.outbox().pop() else {
        panic!("missing quit prompt")
    };
    let prompt: Value = serde_json::from_str(&event).unwrap();
    assert_eq!(prompt["event"], "app://quit");
    assert_eq!(prompt["payload"]["conversations"], json!(["ongoing"]));
    dispatch(&app, "app_quit_confirmed", json!({}))
        .await
        .unwrap();
    assert_eq!(services.quits.load(Ordering::Relaxed), 1);
    dispatch(&app, "app_quit", json!({})).await.unwrap();
    assert_eq!(services.quits.load(Ordering::Relaxed), 2);
    assert!(app.outbox().pop().is_none());
}

#[tokio::test]
async fn serial_hosts_are_manageable_without_enumerating_or_opening_a_device() {
    let app = app();
    for command in [
        "serial_ports",
        "serial_open",
        "serial_write",
        "serial_write_bytes",
        "serial_send_break",
        "serial_close",
    ] {
        assert!(!crate::SUPPORTED_COMMANDS.contains(&command));
        assert!(dispatch(&app, command, json!({})).await.is_err());
    }
    let saved = dispatch(
        &app,
        "serial_host_save",
        json!({"input":{
            "name":"rack", "baud_rate":115200, "data_bits":8, "parity":"even", "stop_bits":1,
            "flow_control":"none", "tags":["test"], "favorite":false, "note":"", "ai_notes":""
        }}),
    )
    .await
    .unwrap();
    assert!(saved["serial_port"].is_null());
    let id = saved["id"].as_str().unwrap();
    let edited = dispatch(
        &app,
        "serial_host_set_port",
        json!({"id":id,"serialPort":"fixture"}),
    )
    .await
    .unwrap();
    assert_eq!(edited["serial_port"], "fixture");
    let duplicate = dispatch(&app, "serial_host_duplicate", json!({"id":id}))
        .await
        .unwrap();
    assert_ne!(duplicate["id"], id);
    dispatch(&app, "serial_host_delete", json!({"id":duplicate["id"]}))
        .await
        .unwrap();
    let list = dispatch(&app, "serial_hosts_list", json!({}))
        .await
        .unwrap();
    assert_eq!(list, json!([edited]));
    let snapshot = dispatch(&app, "workspace_snapshot", json!({}))
        .await
        .unwrap();
    assert_eq!(snapshot["serial_hosts"], list);
    dispatch(&app, "vault_lock", json!({})).await.unwrap();
    assert!(
        dispatch(&app, "serial_hosts_list", json!({}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn snippets_round_trip_through_the_workspace_without_terminal_control_characters() {
    let app = app();
    let snippet = dispatch(
        &app,
        "snippet_save",
        json!({"input":{
            "name":"check", "command":"df\u{1b} -h\r\n", "tags":["disk"]
        }}),
    )
    .await
    .unwrap();
    assert_eq!(snippet["command"], "df -h");
    let snapshot = dispatch(&app, "workspace_snapshot", json!({}))
        .await
        .unwrap();
    assert_eq!(snapshot["snippets"], json!([snippet]));
    dispatch(&app, "snippet_delete", json!({"id":snippet["id"]}))
        .await
        .unwrap();
    let snapshot = dispatch(&app, "workspace_snapshot", json!({}))
        .await
        .unwrap();
    assert_eq!(snapshot["snippets"], json!([]));
}

#[tokio::test]
async fn known_hosts_dispatch_requires_a_selection_and_imports_only_previewed_keys() {
    let app = app();
    let preview = "known_hosts_import_preview";
    assert!(
        dispatch(&app, preview, json!({"path": null}))
            .await
            .is_err()
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("known_hosts");
    let public = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMDrH13nfHYU2Tvc1Bl+Vy2Z0/zHm/ipfzRBhJDDBlE3";
    std::fs::write(
        &path,
        format!("a.example.test {public}\nb.example.test {public}\n"),
    )
    .unwrap();
    let input = dispatch(&app, preview, json!({"path": path}))
        .await
        .unwrap();
    assert_eq!(input["candidates"].as_array().unwrap().len(), 2);
    let id = input["candidates"][0]["id"].as_str().unwrap();
    assert_eq!(
        dispatch(
            &app,
            "known_hosts_import",
            json!({"path": path, "ids": [id]})
        )
        .await
        .unwrap(),
        1
    );
    let keys = dispatch(&app, "known_hosts_list", json!({})).await.unwrap();
    assert_eq!(keys.as_array().unwrap().len(), 1);
    assert_eq!(keys[0]["host"], "a.example.test");
    dispatch(
        &app,
        "known_host_delete",
        json!({"host": "a.example.test", "port": 22}),
    )
    .await
    .unwrap();
    assert_eq!(
        dispatch(&app, "known_hosts_list", json!({})).await.unwrap(),
        json!([])
    );
}

struct Frame(Vec<u8>);
impl IpcResponse for Frame {
    fn body(self) -> host::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}
#[tokio::test]
async fn terminal_credits_require_exact_ack_and_channel_close_follows_frames() {
    let app = app();
    let channel = app.channel::<Frame>(17).unwrap();
    assert!(app.channel::<Frame>(17).is_err());
    channel
        .send_frame(Frame(vec![0xff; 256 * 1024]))
        .await
        .unwrap();
    channel
        .send_frame(Frame(vec![0; 256 * 1024]))
        .await
        .unwrap();
    {
        let blocked = channel.send_frame(Frame(vec![1; 1]));
        tokio::pin!(blocked);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), &mut blocked)
                .await
                .is_err()
        );
        assert!(app.ack(17, 1).is_err()); // A forged credit cannot release the producer.
        app.ack(17, 256 * 1024).unwrap();
        blocked.await.unwrap();
    }
    let Message::Binary(frame) = app.outbox().pop().unwrap() else {
        panic!("binary frame")
    };
    assert_eq!(&frame[..4], &17u32.to_le_bytes());
    assert_eq!(&frame[4..], vec![0xff; 256 * 1024]);
    app.ack(17, 256 * 1024).unwrap();
    app.ack(17, 1).unwrap();
    assert!(app.ack(17, 1).is_err());
    app.outbox().pop();
    app.outbox().pop();
    drop(channel);
    let Message::Json(close) = app.outbox().pop().unwrap() else {
        panic!("close message")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&close).unwrap()["type"],
        "channel_close"
    );
}
#[tokio::test]
async fn queues_are_bounded_and_closed_queues_fail_visibly() {
    let app = app();
    let out = app.outbox();
    assert!(
        out.json(json!({"generated":"x".repeat(1024 * 1024 + 1)}))
            .is_err()
    );
    for _ in 0..512 {
        out.json(Value::Null).unwrap();
    }
    assert!(out.json(Value::Null).is_err());
    out.close();
    assert!(out.pop().is_none());
    assert!(out.json(Value::Null).is_err());
    assert!(
        app.channel::<Frame>(1)
            .unwrap()
            .send(Frame(vec![0; 1]))
            .is_err()
    );
}

#[tokio::test]
async fn synced_stdio_configuration_is_preserved_but_never_started() {
    let app = app();
    assert!(!host::supports_local_processes());
    let saved = dispatch(&app, "mcp_server_save", json!({"input":{
        "name":"generated-stdio-fixture", "transport":{"kind":"stdio", "command":"a-command-that-must-never-run", "args":["fixture"], "env":[{"key":"GENERATED_VALUE", "value":"generated-test-only"}]}, "always_ask":true
    }})).await.unwrap();
    let id = saved["id"].as_str().unwrap();
    assert_eq!(saved["enabled"], false);
    dispatch(
        &app,
        "mcp_server_set_enabled",
        json!({"id":id, "enabled":true}),
    )
    .await
    .unwrap();
    let status = dispatch(&app, "mcp_server_start", json!({"id":id}))
        .await
        .unwrap();
    assert_eq!(status["state"], "failed");
    let servers = dispatch(&app, "mcp_servers_list", json!({})).await.unwrap();
    assert_eq!(servers[0]["enabled"], false);
    assert_eq!(
        servers[0]["transport"]["command"],
        "a-command-that-must-never-run"
    );
    assert_eq!(
        servers[0]["transport"]["env_keys"],
        json!(["GENERATED_VALUE"])
    );
    assert!(!servers.to_string().contains("generated-test-only"));
    let vault = crate::state::state(&app);
    let vault = vault.vault();
    let (_, stored) = vault
        .mcp_servers()
        .into_iter()
        .find(|(key, _)| key == id)
        .unwrap();
    let hatoba_core::model::McpTransport::Stdio { env, .. } = stored.transport else {
        panic!("preserve transport");
    };
    assert_eq!(env["GENERATED_VALUE"].as_str(), "generated-test-only");
}

#[tokio::test]
async fn telnet_dispatch_streams_bytes_and_rejects_input_while_locked() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::time::{Duration, timeout};

    let app = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 9];
        stream.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"fixture\r\n");
        stream.write_all(b"server-ok").await.unwrap();
        let mut extra = [0; 1];
        assert_eq!(stream.read(&mut extra).await.unwrap(), 0);
    });
    let session = dispatch(
        &app,
        "telnet_open_target",
        json!({"address":"127.0.0.1", "port":port, "options":{"cols":80,"rows":24}, "channel":{"channel":71}}),
    )
    .await
    .unwrap();
    dispatch(
        &app,
        "telnet_write_bytes",
        json!({"sessionId":session,"data":b"fixture\n".to_vec()}),
    )
    .await
    .unwrap();
    let output = timeout(Duration::from_secs(5), async {
        let mut output = Vec::new();
        let mut saw_session = false;
        loop {
            while let Some(message) = app.outbox().pop() {
                if let Message::Binary(bytes) = message {
                    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 71);
                    app.ack(71, bytes.len() - 4).unwrap();
                    if !saw_session {
                        assert_eq!(bytes[4], crate::terminal::FRAME_SESSION);
                        assert_eq!(&bytes[5..], session.as_str().unwrap().as_bytes());
                        saw_session = true;
                        continue;
                    }
                    assert_eq!(bytes[4], crate::terminal::FRAME_DATA);
                    output.extend_from_slice(&bytes[5..]);
                    dispatch(
                        &app,
                        "terminal_ack",
                        json!({"sessionId":session, "bytes":bytes.len()-5}),
                    )
                    .await
                    .unwrap();
                    if output.ends_with(b"server-ok") {
                        return output;
                    }
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(output.ends_with(b"server-ok"));
    dispatch(&app, "vault_lock", json!({})).await.unwrap();
    let error = dispatch(
        &app,
        "telnet_write",
        json!({"sessionId":session,"data":"must not reach fixture"}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, crate::error::ErrorCode::Locked);
    dispatch(&app, "telnet_close", json!({"sessionId":session}))
        .await
        .unwrap();
    timeout(Duration::from_secs(5), fixture)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn desktop_editor_commands_are_unavailable_to_portable_dispatch() {
    let app = app();
    for command in ["sftp_edit_open", "sftp_edit_reopen", "sftp_edit_quit"] {
        assert!(!crate::SUPPORTED_COMMANDS.contains(&command));
        assert!(dispatch(&app, command, json!({})).await.is_err());
    }
}
