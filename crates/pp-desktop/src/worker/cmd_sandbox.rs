use std::sync::Arc;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `extensions.sandbox` lane (B3-33a + B3-33b: P-231).
///
/// All sandbox commands have no `conv_id`, so non-passive mutations serialize in the worker's
/// global lane (`Lane::Global`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadSandboxStatus => match client.gondolin_status().await {
            Ok(status) => {
                emit(BackendEvent::SandboxStatusLoaded(Box::new(status)));
            }
            Err(err) => {
                emit(BackendEvent::SandboxStatusFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::StartSandboxSetup => match client.gondolin_setup().await {
            Ok(setup) => {
                emit(BackendEvent::SandboxSetupStarted(setup));
            }
            Err(err) => {
                emit(BackendEvent::SandboxSetupFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::CreateSandbox { request } => {
            match client.gondolin_create_sandbox(&request).await {
                Ok(resp) => {
                    emit(BackendEvent::SandboxCreated(Box::new(resp)));
                }
                Err(err) => {
                    emit(BackendEvent::SandboxCreateFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::StopSandbox { id } => match client.gondolin_stop_sandbox(&id).await {
            Ok(_) => {
                emit(BackendEvent::SandboxStopped { id });
            }
            Err(err) => {
                emit(BackendEvent::SandboxActionFailed {
                    id,
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::ResetSandbox { id } => match client.gondolin_reset_sandbox(&id).await {
            Ok(_) => {
                emit(BackendEvent::SandboxReset { id });
            }
            Err(err) => {
                emit(BackendEvent::SandboxActionFailed {
                    id,
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::DeleteSandbox { id } => match client.gondolin_delete_sandbox(&id).await {
            Ok(_) => {
                emit(BackendEvent::SandboxDeleted { id });
            }
            Err(err) => {
                emit(BackendEvent::SandboxActionFailed {
                    id,
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::LoadSandboxDiff { id } => match client.gondolin_sandbox_diff(&id).await {
            Ok(diff) => {
                emit(BackendEvent::SandboxDiffLoaded {
                    id,
                    diff: Box::new(diff),
                });
            }
            Err(err) => {
                emit(BackendEvent::SandboxDiffFailed {
                    id,
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::ApplySandbox { id, request } => {
            match client.gondolin_apply_sandbox(&id, &request).await {
                Ok(result) => {
                    let branch = result.branch.clone();
                    emit(BackendEvent::SandboxApplied { id, result });
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        message: format!("Applied to new branch {branch}."),
                        link: None,
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                }
                Err(err) => {
                    emit(BackendEvent::SandboxApplyFailed {
                        id,
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        _ => unreachable!("cmd_sandbox got a command of another area"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::GondolinCreateSandbox;
    use pp_protocol::{PocketClient, ServerEvent};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::worker::dispatch::execute_command;
    use crate::worker::spawn::{Lane, lane_of};
    use crate::worker::{BackendCommand, BackendEvent};

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        body: Option<Value>,
    }

    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = match sock.read(&mut tmp).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                header_end = Some(pos + 4);
            }
            if let Some(end) = header_end
                && buf.len() >= end + content_len
            {
                break;
            }
        }
        let end = header_end.unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let body = String::from_utf8_lossy(&buf[end..]).into_owned();
        (head, body)
    }

    async fn spawn_sandbox_mock(
        responder: impl Fn(&str, &str, Option<&Value>) -> (&'static str, String)
        + Send
        + Sync
        + 'static,
    ) -> (
        String,
        Arc<Mutex<Vec<RecordedRequest>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback sandbox mock");
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::<RecordedRequest>::new()));
        let recorded_srv = recorded.clone();
        let responder = Arc::new(responder);

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let recorded = recorded_srv.clone();
                let responder = responder.clone();
                tokio::spawn(async move {
                    let (head, raw_body) = read_http_request(&mut sock).await;
                    let first = head.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let body = if raw_body.trim().is_empty() {
                        None
                    } else {
                        serde_json::from_str::<Value>(&raw_body).ok()
                    };
                    recorded.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        path: path.clone(),
                        body: body.clone(),
                    });
                    let (status, json_body) = responder(&method, &path, body.as_ref());
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
                        json_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), recorded, task)
    }

    type BackendEmit = Arc<dyn Fn(BackendEvent) + Send + Sync>;
    type ServerEmit = Arc<dyn Fn(ServerEvent) + Send + Sync>;

    fn run_emitters() -> (Arc<Mutex<Vec<BackendEvent>>>, BackendEmit, ServerEmit) {
        let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
        let ev1 = events.clone();
        let emit: BackendEmit = Arc::new(move |e| {
            ev1.lock().unwrap().push(e);
        });
        let ev2 = events.clone();
        let emit_srv: ServerEmit = Arc::new(move |se| {
            ev2.lock().unwrap().push(BackendEvent::Server(se));
        });
        (events, emit, emit_srv)
    }

    #[test]
    fn b333a_p231_sandbox_commands_use_global_lane() {
        assert_eq!(lane_of(&BackendCommand::LoadSandboxStatus), None);
        assert_eq!(
            lane_of(&BackendCommand::StartSandboxSetup),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::CreateSandbox {
                request: Box::new(GondolinCreateSandbox {
                    source: "empty".into(),
                    ..Default::default()
                }),
            }),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::StopSandbox { id: "sb-1".into() }),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::ResetSandbox { id: "sb-1".into() }),
            Some(Lane::Global)
        );
        assert_eq!(
            lane_of(&BackendCommand::DeleteSandbox { id: "sb-1".into() }),
            Some(Lane::Global)
        );
    }

    #[tokio::test]
    async fn b333a_p231_sandbox_worker_commands_hit_gondolin_routes() {
        let (url, recorded, task) = spawn_sandbox_mock(|method, path, _body| {
            match (method, path) {
                ("GET", "/api/x/gondolin/status") => (
                    "200 OK",
                    json!({
                        "installed": true,
                        "check": { "ok": true, "lines": [{ "name": "kvm", "ok": true, "detail": "ok" }] },
                        "settings": { "backend": "auto", "image": "default", "networkMode": "allowlist",
                                      "allowedHosts": [], "memoryMb": 1024, "cpus": 2, "diskMb": 4096,
                                      "idleMinutes": 30 },
                        "sandboxes": [{
                            "id": "sb-1", "cwd": "gondolin://sb-1/workspace", "name": "demo",
                            "createdAt": 1765000000000u64, "source": { "kind": "empty" },
                            "networkMode": "allowlist", "allowedHosts": [], "state": "running", "hasSnapshot": false
                        }],
                        "sandboxByConversation": {},
                        "conversationBySandbox": {},
                        "cwdByConversation": {},
                        "folders": [],
                        "setup": { "running": false }
                    })
                    .to_string(),
                ),
                ("POST", "/api/x/gondolin/setup") => (
                    "200 OK",
                    json!({ "running": true, "lines": ["Downloading image"] }).to_string(),
                ),
                ("POST", "/api/x/gondolin/sandboxes") => (
                    "200 OK",
                    json!({
                        "sandbox": {
                            "id": "sb-2", "cwd": "gondolin://sb-2/workspace", "name": "new-vm",
                            "createdAt": 1765000000001u64, "source": { "kind": "empty" },
                            "networkMode": "off", "allowedHosts": [], "state": "stopped", "hasSnapshot": false
                        },
                        "conversationId": 77
                    })
                    .to_string(),
                ),
                ("POST", "/api/x/gondolin/sandboxes/sb-1/stop") => {
                    ("200 OK", json!({ "ok": true }).to_string())
                }
                ("POST", "/api/x/gondolin/sandboxes/sb-1/reset") => {
                    ("200 OK", json!({ "ok": true }).to_string())
                }
                ("DELETE", "/api/x/gondolin/sandboxes/sb-1") => {
                    ("200 OK", json!({ "ok": true, "archivedSessions": [12] }).to_string())
                }
                _ => ("404 Not Found", r#"{"error":"Sandbox not found."}"#.to_string()),
            }
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        for cmd in [
            BackendCommand::LoadSandboxStatus,
            BackendCommand::StartSandboxSetup,
            BackendCommand::CreateSandbox {
                request: Box::new(GondolinCreateSandbox {
                    title: Some("new-vm".into()),
                    source: "empty".into(),
                    network_mode: Some("off".into()),
                    ..Default::default()
                }),
            },
            BackendCommand::StopSandbox { id: "sb-1".into() },
            BackendCommand::ResetSandbox { id: "sb-1".into() },
            BackendCommand::DeleteSandbox { id: "sb-1".into() },
        ] {
            execute_command(
                client.clone(),
                None,
                0,
                bg.clone(),
                cmd,
                &emit,
                &emit_srv,
            )
            .await;
        }

        task.abort();

        let calls = recorded.lock().unwrap();
        assert_eq!(calls.len(), 6);
        assert_eq!((calls[0].method.as_str(), calls[0].path.as_str()), ("GET", "/api/x/gondolin/status"));
        assert_eq!((calls[1].method.as_str(), calls[1].path.as_str()), ("POST", "/api/x/gondolin/setup"));
        assert_eq!((calls[2].method.as_str(), calls[2].path.as_str()), ("POST", "/api/x/gondolin/sandboxes"));
        assert_eq!(
            calls[2].body.as_ref().and_then(|b| b.get("source")),
            Some(&Value::String("empty".into()))
        );
        assert_eq!((calls[3].method.as_str(), calls[3].path.as_str()), ("POST", "/api/x/gondolin/sandboxes/sb-1/stop"));
        assert_eq!((calls[4].method.as_str(), calls[4].path.as_str()), ("POST", "/api/x/gondolin/sandboxes/sb-1/reset"));
        assert_eq!((calls[5].method.as_str(), calls[5].path.as_str()), ("DELETE", "/api/x/gondolin/sandboxes/sb-1"));

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxStatusLoaded(s) if s.sandboxes.len() == 1
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxSetupStarted(s) if s.running && s.lines == vec!["Downloading image".to_string()]
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxCreated(r) if r.conversation_id == 77
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxStopped { id } if id == "sb-1"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxReset { id } if id == "sb-1"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxDeleted { id } if id == "sb-1"
        )));
    }

    #[tokio::test]
    async fn b333a_p231_sandbox_load_failure_is_passive_and_user_facing() {
        let (url, _recorded, task) = spawn_sandbox_mock(|_, _, _| {
            (
                "500 Internal Server Error",
                r#"{"error":"Gondolin driver unavailable"}"#.to_string(),
            )
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        execute_command(
            client,
            None,
            0,
            bg,
            BackendCommand::LoadSandboxStatus,
            &emit,
            &emit_srv,
        )
        .await;

        task.abort();

        let evs = events.lock().unwrap();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                BackendEvent::SandboxStatusFailed { error } if error == "Gondolin driver unavailable"
            )),
            "expected SandboxStatusFailed with user-facing error, got {evs:?}"
        );
        assert!(
            !evs.iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "passive LoadSandboxStatus must not emit global ActionError toast"
        );
    }

    #[tokio::test]
    async fn b333b_p231_diff_and_apply_worker_lanes_and_routes() {
        use pp_protocol::types::GondolinApplyRequest;

        assert_eq!(
            lane_of(&BackendCommand::LoadSandboxDiff { id: "sb-1".into() }),
            None
        );
        assert_eq!(
            lane_of(&BackendCommand::ApplySandbox {
                id: "sb-1".into(),
                request: Box::new(GondolinApplyRequest {
                    repo_path: Some("/src/app".into()),
                    branch_name: Some("sandbox/sb-1".into()),
                    commit_message: None,
                    patch_hash: "a".repeat(64),
                }),
            }),
            Some(Lane::Global)
        );

        let patch_hash = "0123456789abcdef".repeat(4);
        let patch_hash_resp = patch_hash.clone();
        let (url, recorded, task) = spawn_sandbox_mock(move |method, path, _body| {
            match (method, path) {
                ("GET", "/api/x/gondolin/sandboxes/sb-1/diff") => (
                    "200 OK",
                    json!({
                        "ok": true,
                        "patch": "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n",
                        "patchHash": patch_hash_resp,
                        "files": [{ "path": "src/lib.rs", "added": 1, "removed": 1, "status": "modified" }],
                        "blocked": [],
                        "riskyFiles": [],
                        "totalAdded": 1,
                        "totalRemoved": 1,
                        "sourceRepo": "/src/app"
                    })
                    .to_string(),
                ),
                ("POST", "/api/x/gondolin/sandboxes/sb-1/apply") => (
                    "200 OK",
                    json!({
                        "branch": "sandbox/sb-1",
                        "commit": "abcdef1234567890",
                        "filesChanged": 1
                    })
                    .to_string(),
                ),
                _ => ("404 Not Found", r#"{"error":"Sandbox not found."}"#.to_string()),
            }
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        for cmd in [
            BackendCommand::LoadSandboxDiff { id: "sb-1".into() },
            BackendCommand::ApplySandbox {
                id: "sb-1".into(),
                request: Box::new(GondolinApplyRequest {
                    repo_path: Some("/src/app".into()),
                    branch_name: Some("sandbox/sb-1".into()),
                    commit_message: Some("Apply sandbox patch".into()),
                    patch_hash: patch_hash.clone(),
                }),
            },
        ] {
            execute_command(
                client.clone(),
                None,
                0,
                bg.clone(),
                cmd,
                &emit,
                &emit_srv,
            )
            .await;
        }

        task.abort();

        let calls = recorded.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            (calls[0].method.as_str(), calls[0].path.as_str()),
            ("GET", "/api/x/gondolin/sandboxes/sb-1/diff")
        );
        assert_eq!(
            (calls[1].method.as_str(), calls[1].path.as_str()),
            ("POST", "/api/x/gondolin/sandboxes/sb-1/apply")
        );
        let apply_body = calls[1].body.as_ref().expect("apply JSON body");
        assert_eq!(
            apply_body.get("repoPath"),
            Some(&Value::String("/src/app".into()))
        );
        assert_eq!(
            apply_body.get("branchName"),
            Some(&Value::String("sandbox/sb-1".into()))
        );
        assert_eq!(
            apply_body.get("commitMessage"),
            Some(&Value::String("Apply sandbox patch".into()))
        );
        assert_eq!(
            apply_body.get("patchHash"),
            Some(&Value::String(patch_hash))
        );

        let expected_origin = crate::worker::server_origin_of(&url);
        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxDiffLoaded { id, diff } if id == "sb-1" && diff.files.len() == 1
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxApplied { id, result }
                if id == "sb-1" && result.branch == "sandbox/sb-1" && result.files_changed == 1
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::Server(ServerEvent::Notice(n))
                if n.level == "info"
                    && n.message == "Applied to new branch sandbox/sb-1."
                    && n.server_origin == expected_origin
        )));
    }

    #[tokio::test]
    async fn b333b_p231_diff_and_apply_errors_are_readable() {
        use pp_protocol::types::GondolinApplyRequest;

        let (url, _recorded, task) = spawn_sandbox_mock(|method, path, _| match (method, path) {
            ("GET", "/api/x/gondolin/sandboxes/sb-1/diff") => (
                "409 Conflict",
                r#"{"error":"Sandbox VM is busy inspecting changes."}"#.to_string(),
            ),
            ("POST", "/api/x/gondolin/sandboxes/sb-1/apply") => (
                "409 Conflict",
                r#"{"error":"Sandbox changes were modified after you opened the review."}"#
                    .to_string(),
            ),
            _ => ("404 Not Found", r#"{"error":"Not found"}"#.to_string()),
        })
        .await;

        let client = PocketClient::new(&url, "tok").expect("client");
        let (events, emit, emit_srv) = run_emitters();
        let bg = Arc::new(Mutex::new(HashMap::new()));

        execute_command(
            client.clone(),
            None,
            0,
            bg.clone(),
            BackendCommand::LoadSandboxDiff { id: "sb-1".into() },
            &emit,
            &emit_srv,
        )
        .await;

        {
            let evs = events.lock().unwrap();
            assert!(evs.iter().any(|e| matches!(
                e,
                BackendEvent::SandboxDiffFailed { id, error }
                    if id == "sb-1" && error == "Sandbox VM is busy inspecting changes."
            )));
            assert!(
                !evs.iter()
                    .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
                "passive LoadSandboxDiff failure must not emit global ActionError toast"
            );
        }

        execute_command(
            client,
            None,
            0,
            bg,
            BackendCommand::ApplySandbox {
                id: "sb-1".into(),
                request: Box::new(GondolinApplyRequest {
                    repo_path: Some("/src/app".into()),
                    branch_name: Some("sandbox/sb-1".into()),
                    commit_message: None,
                    patch_hash: "a".repeat(64),
                }),
            },
            &emit,
            &emit_srv,
        )
        .await;

        task.abort();

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            BackendEvent::SandboxApplyFailed { id, error }
                if id == "sb-1"
                    && error == "Sandbox changes were modified after you opened the review."
                    && !error.contains("HTTP ")
                    && !error.contains("ProtocolError")
        )));
    }
}
