use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `tools.hooks_background` lane for webhooks and repository
/// watches (B2-28a: P-180, P-182, P-183, P-184).
///
/// Never logs hook secrets or unsigned webhook paths.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::CreateHookWith(new_hook) => {
            match client.create_hook_with(&new_hook).await {
                Ok(created) => {
                    emit(BackendEvent::HookCreated(created));
                    match client.get_hooks().await {
                        Ok(hooks) => emit_srv(ServerEvent::HooksLoaded(hooks)),
                        Err(err) => warn!("Reloading webhooks after create failed: {err}"),
                    }
                }
                Err(err) => {
                    emit(BackendEvent::HookCreateFailed);
                    return Err(err);
                }
            }
        }
        BackendCommand::UpdateHookInstructions {
            hook_id,
            instructions,
        } => {
            match client
                .update_hook_instructions(&hook_id, &instructions)
                .await
            {
                Ok(updated) => {
                    emit(BackendEvent::HookUpdated(updated));
                }
                Err(err) => {
                    emit(BackendEvent::HookUpdateFailed { hook_id });
                    return Err(err);
                }
            }
        }
        BackendCommand::RotateHookSecret { hook_id } => {
            match client.rotate_hook_secret(&hook_id).await {
                Ok(rotated) => {
                    emit(BackendEvent::HookRotated(rotated));
                    match client.get_hooks().await {
                        Ok(hooks) => emit_srv(ServerEvent::HooksLoaded(hooks)),
                        Err(err) => warn!("Reloading webhooks after secret rotation failed: {err}"),
                    }
                }
                Err(err) => {
                    emit(BackendEvent::HookRotateFailed { hook_id });
                    return Err(err);
                }
            }
        }
        BackendCommand::SetRepoWatchAnyone { watch_id, anyone } => {
            let result = client.set_repo_watch_anyone(&watch_id, anyone).await;
            match client.get_hooks().await {
                Ok(hooks) => emit_srv(ServerEvent::HooksLoaded(hooks)),
                Err(err) => warn!("Reloading webhooks after watch update failed: {err}"),
            }
            result?;
        }
        _ => unreachable!("cmd_hooks got a command of another area"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::{HookTarget, NewHook};
    use pp_protocol::{PocketClient, ServerEvent};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::worker::{BackendCommand, BackendEvent, dispatch::execute_command};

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

    async fn spawn_hooks_mock(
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
            .expect("bind loopback hooks mock");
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

    async fn run_cmd(client: PocketClient, cmd: BackendCommand) -> Vec<BackendEvent> {
        let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        execute_command(
            client,
            None,
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
        events.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn b228a_p180_worker_create_hook_with_sends_signed_anyone_and_pip() {
        let (base_url, recorded, task) = spawn_hooks_mock(|method, path, _body| {
            if method == "POST" && path.ends_with("/hooks") {
                (
                    "200 OK",
                    json!({
                        "id": "h-new",
                        "name": "GitHub PRs",
                        "instructions": "Triage incoming PRs",
                        "target": "pip",
                        "pip": true,
                        "signed": true,
                        "anyone": true,
                        "path": "/hook/h-new",
                        "secret": "mock-created-secret",
                        "count": 0
                    })
                    .to_string(),
                )
            } else if method == "GET" && path.ends_with("/hooks") {
                (
                    "200 OK",
                    json!({
                        "base": "https://hooks.example.test",
                        "hooks": [{
                            "id": "h-new",
                            "name": "GitHub PRs",
                            "instructions": "Triage incoming PRs",
                            "target": "pip",
                            "pip": true,
                            "signed": true,
                            "anyone": true,
                            "path": "/hook/h-new",
                            "secret": "mock-created-secret",
                            "count": 0
                        }],
                        "repoWatches": []
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Not found"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = run_cmd(
            client,
            BackendCommand::CreateHookWith(NewHook {
                target: HookTarget::Pip,
                name: "GitHub PRs".into(),
                instructions: "Triage incoming PRs".into(),
                signed: true,
                anyone: true,
            }),
        )
        .await;
        task.abort();

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "create + reload hooks");
        assert_eq!(reqs[0].method, "POST");
        assert!(reqs[0].path.ends_with("/hooks"));
        let body = reqs[0].body.as_ref().expect("POST body");
        assert_eq!(body["target"], "pip");
        assert_eq!(body["name"], "GitHub PRs");
        assert_eq!(body["instructions"], "Triage incoming PRs");
        assert_eq!(body["signed"], true);
        assert_eq!(body["anyone"], true);

        assert!(
            events
                .iter()
                .any(|e| matches!(e, BackendEvent::HookCreated(h) if h.id == "h-new" && h.signed && h.anyone)),
            "expected HookCreated event"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::HooksLoaded(r)) if r.hooks.len() == 1)),
            "expected HooksLoaded reload"
        );
    }

    #[tokio::test]
    async fn b228a_p182_worker_update_hook_instructions_posts_new_instructions() {
        let (base_url, recorded, task) = spawn_hooks_mock(|method, path, body| {
            if method == "POST" && path.ends_with("/hooks/h-edit") {
                let instr = body
                    .and_then(|b| b.get("instructions"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                (
                    "200 OK",
                    json!({
                        "id": "h-edit",
                        "name": "Deploys",
                        "instructions": instr,
                        "target": 7,
                        "signed": true,
                        "anyone": false,
                        "path": "/hook/h-edit",
                        "secret": "mock-secret",
                        "count": 3
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Not found"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = run_cmd(
            client,
            BackendCommand::UpdateHookInstructions {
                hook_id: "h-edit".into(),
                instructions: "Only inspect failed builds.".into(),
            },
        )
        .await;
        task.abort();

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, "POST");
        assert!(reqs[0].path.ends_with("/hooks/h-edit"));
        assert_eq!(
            reqs[0].body.as_ref().unwrap()["instructions"],
            "Only inspect failed builds."
        );
        assert!(
            events.iter().any(|e| matches!(
                e,
                BackendEvent::HookUpdated(h)
                    if h.id == "h-edit" && h.instructions == "Only inspect failed builds."
            )),
            "expected HookUpdated with updated instructions"
        );
    }

    #[tokio::test]
    async fn b228a_p183_worker_rotate_hook_secret_returns_new_secret_and_reloads() {
        let (base_url, recorded, task) = spawn_hooks_mock(|method, path, _body| {
            if method == "POST" && path.ends_with("/hooks/h-rot/rotate") {
                (
                    "200 OK",
                    json!({
                        "id": "h-rot",
                        "name": "CI",
                        "instructions": "Check CI",
                        "target": 4,
                        "signed": true,
                        "anyone": false,
                        "path": "/hook/h-rot",
                        "secret": "mock-rotated-secret-2",
                        "count": 1
                    })
                    .to_string(),
                )
            } else if method == "GET" && path.ends_with("/hooks") {
                (
                    "200 OK",
                    json!({
                        "base": "https://hooks.example.test",
                        "hooks": [{
                            "id": "h-rot",
                            "name": "CI",
                            "instructions": "Check CI",
                            "target": 4,
                            "targetTitle": "Build room",
                            "signed": true,
                            "anyone": false,
                            "path": "/hook/h-rot",
                            "secret": "mock-rotated-secret-2",
                            "count": 1
                        }],
                        "repoWatches": []
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Not found"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = run_cmd(
            client,
            BackendCommand::RotateHookSecret {
                hook_id: "h-rot".into(),
            },
        )
        .await;
        task.abort();

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "rotate + reload hooks");
        assert_eq!(reqs[0].method, "POST");
        assert!(reqs[0].path.ends_with("/hooks/h-rot/rotate"));

        assert!(
            events.iter().any(|e| matches!(
                e,
                BackendEvent::HookRotated(h)
                    if h.id == "h-rot" && h.secret.as_deref() == Some("mock-rotated-secret-2")
            )),
            "expected HookRotated carrying the rotated secret"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::Notice(n)) if n.message.contains("mock-rotated-secret-2"))),
            "notices must never contain a hook secret"
        );
    }

    #[tokio::test]
    async fn b228a_p184_worker_set_repo_watch_anyone_posts_flag_and_reloads() {
        let (base_url, recorded, task) = spawn_hooks_mock(|method, path, _body| {
            if method == "POST" && path.ends_with("/repo-watches/w-1/anyone") {
                ("200 OK", r#"{"ok":true}"#.into())
            } else if method == "GET" && path.ends_with("/hooks") {
                (
                    "200 OK",
                    json!({
                        "base": "https://hooks.example.test",
                        "hooks": [],
                        "repoWatches": [{
                            "id": "w-1",
                            "repo": "owner/repo",
                            "events": ["issues", "prs"],
                            "branch": "main",
                            "targetTitle": "Triage",
                            "count": 2,
                            "errors": 0,
                            "anyone": true
                        }]
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Not found"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = run_cmd(
            client,
            BackendCommand::SetRepoWatchAnyone {
                watch_id: "w-1".into(),
                anyone: true,
            },
        )
        .await;
        task.abort();

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "set anyone + reload hooks");
        assert_eq!(reqs[0].method, "POST");
        assert!(reqs[0].path.ends_with("/repo-watches/w-1/anyone"));
        assert_eq!(reqs[0].body.as_ref().unwrap()["anyone"], true);
        assert!(
            events.iter().any(|e| matches!(
                e,
                BackendEvent::Server(ServerEvent::HooksLoaded(resp))
                    if resp.repo_watches.first().is_some_and(|w| w.id == "w-1" && w.anyone)
            )),
            "expected reloaded repo watch with anyone=true"
        );
    }

    #[tokio::test]
    async fn b228a_worker_errors_emit_user_facing_action_error_and_clear_busy() {
        let (base_url, _recorded, task) = spawn_hooks_mock(|_method, _path, _body| {
            (
                "409 Conflict",
                r#"{"error":"Triggers are turned off in Extensions."}"#.into(),
            )
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = run_cmd(
            client,
            BackendCommand::CreateHookWith(NewHook {
                target: HookTarget::Session(1),
                name: "CI".into(),
                instructions: String::new(),
                signed: true,
                anyone: false,
            }),
        )
        .await;
        task.abort();

        assert!(
            events
                .iter()
                .any(|e| matches!(e, BackendEvent::HookCreateFailed)),
            "expected HookCreateFailed to clear busy state"
        );
        assert!(
            events.iter().any(|e| matches!(
                e,
                BackendEvent::Server(ServerEvent::ActionError(msg))
                    if msg == "Triggers are turned off in Extensions."
            )),
            "expected user_facing_error ActionError"
        );
    }
}
