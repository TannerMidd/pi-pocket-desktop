use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `tools.hooks_background` lane for background output
/// live tailing and job supervision paging (B2-28b: P-197, P-198).
pub(super) async fn handle(
    client: PocketClient,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::PollBackgroundOutput {
            conv_id,
            task_id,
            attempt_id,
            from,
            chars,
        } => {
            let resolved_attempt = resolve_attempt_id(
                &client,
                &bg_attempt_ids,
                emit_srv,
                conv_id,
                task_id,
                attempt_id,
            )
            .await;

            match client
                .get_background_output(conv_id, &resolved_attempt, from, Some(chars))
                .await
            {
                Ok(output) => {
                    emit(BackendEvent::BackgroundOutputPolled {
                        conv_id,
                        task_id,
                        attempt_id: resolved_attempt,
                        requested_from: from,
                        output,
                    });
                }
                Err(err) => {
                    emit(BackendEvent::BackgroundOutputFailed {
                        conv_id,
                        task_id,
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::LoadBackgroundJobs { conv_id, after } => {
            match client
                .get_background_jobs(conv_id, after.as_deref())
                .await
            {
                Ok(page) => {
                    emit(BackendEvent::BackgroundJobsLoaded {
                        conv_id,
                        after,
                        page,
                    });
                }
                Err(err) => {
                    emit(BackendEvent::BackgroundJobsFailed {
                        conv_id,
                        after,
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        _ => unreachable!("cmd_background got a command of another area"),
    }
    Ok(())
}

/// Resolves the string attempt ID needed by `/background/:attemptId/output`, using an explicit
/// caller-supplied attempt ID first, then the cached `bg_attempt_ids` map, then a fresh
/// `get_background` lookup.
async fn resolve_attempt_id(
    client: &PocketClient,
    bg_attempt_ids: &Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    conv_id: ConversationId,
    task_id: u64,
    explicit_attempt_id: Option<String>,
) -> String {
    if let Some(aid) = explicit_attempt_id.filter(|s| !s.is_empty()) {
        if let Ok(mut map) = bg_attempt_ids.lock() {
            map.insert((conv_id, task_id), aid.clone());
        }
        return aid;
    }

    if let Some(cached) = bg_attempt_ids
        .lock()
        .ok()
        .and_then(|map| map.get(&(conv_id, task_id)).cloned())
        .filter(|s| !s.is_empty())
    {
        return cached;
    }

    let mut resolved = None;
    if let Ok(resp) = client.get_background(conv_id).await {
        if let Ok(mut map) = bg_attempt_ids.lock() {
            for t in &resp.tasks {
                if t.task_id == task_id && !t.id.is_empty() {
                    resolved = Some(t.id.clone());
                }
                if !t.id.is_empty() {
                    map.insert((conv_id, t.task_id), t.id.clone());
                }
            }
        }
        emit_srv(ServerEvent::BackgroundLoaded {
            conversation_id: conv_id,
            tasks: resp.tasks,
        });
    }
    resolved.unwrap_or_else(|| task_id.to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::{BackgroundTaskItem, ServerEvent};
    use pp_protocol::PocketClient;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::app_state::DesktopState;
    use crate::worker::{BackendCommand, BackendEvent, dispatch::execute_command};

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
    }

    async fn read_http_head(sock: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = match sock.read(&mut tmp).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&tmp[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    async fn spawn_bg_mock(
        responder: impl Fn(&str, &str) -> (&'static str, String) + Send + Sync + 'static,
    ) -> (
        String,
        Arc<Mutex<Vec<RecordedRequest>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback background mock");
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
                    let head = read_http_head(&mut sock).await;
                    let first = head.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    recorded.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        path: path.clone(),
                    });
                    let (status, json_body) = responder(&method, &path);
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

    async fn run_cmd(
        client: PocketClient,
        bg_attempt_ids: Arc<Mutex<HashMap<(u64, u64), String>>>,
        cmd: BackendCommand,
    ) -> Vec<BackendEvent> {
        let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        execute_command(client, None, 1, bg_attempt_ids, cmd, &emit, &emit_srv).await;
        events.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn b228b_p197_worker_two_polls_with_from_zero_then_len_append_text_and_skipped() {
        let first_chunk = "line 1\nline 2\n";
        let first_len = first_chunk.len() as u64;
        let second_chunk = "line 3\ndone\n";
        let total_len = first_len + second_chunk.len() as u64;

        let (base_url, recorded, task) = spawn_bg_mock(move |method, path| {
            if method == "GET" && path.contains("from=0") {
                (
                    "200 OK",
                    json!({
                        "text": first_chunk,
                        "from": 0,
                        "to": first_len,
                        "skipped": 512,
                        "item": {
                            "id": "000202",
                            "status": "running",
                            "outcome": "running",
                            "code": null,
                            "startedAt": 1000,
                            "endedAt": null
                        }
                    })
                    .to_string(),
                )
            } else if method == "GET" && path.contains(&format!("from={first_len}")) {
                (
                    "200 OK",
                    json!({
                        "text": second_chunk,
                        "from": first_len,
                        "to": total_len,
                        "skipped": 128,
                        "item": {
                            "id": "000202",
                            "status": "exited",
                            "outcome": "exited 0",
                            "code": 0,
                            "startedAt": 1000,
                            "endedAt": 5000
                        }
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Unexpected request"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let attempt_cache = Arc::new(Mutex::new(HashMap::new()));

        let mut st = DesktopState::new(None, None);
        st.app.active_session = Some(7);
        let room = st.app.rooms.entry(7).or_default();
        room.header.id = 7;
        room.background = vec![BackgroundTaskItem {
            id: "000202".into(),
            task_id: 42,
            command: "cargo test".into(),
            status: "running".into(),
            ..Default::default()
        }];
        room.selected_bg_task = Some(42);

        // Poll 1: from=0
        let ev1 = run_cmd(
            client.clone(),
            attempt_cache.clone(),
            BackendCommand::PollBackgroundOutput {
                conv_id: 7,
                task_id: 42,
                attempt_id: Some("000202".into()),
                from: Some(0),
                chars: 20_000,
            },
        )
        .await;
        for ev in ev1 {
            st.apply_backend_event(ev);
        }

        assert_eq!(
            st.app.rooms[&7].selected_bg_output.as_deref(),
            Some(first_chunk)
        );
        assert_eq!(st.background_ui.tail_from, Some(first_len));
        assert_eq!(st.background_ui.tail_skipped, 512);
        assert!(!st.background_ui.tail_ended);

        // Poll 2: from=<len>
        let ev2 = run_cmd(
            client,
            attempt_cache,
            BackendCommand::PollBackgroundOutput {
                conv_id: 7,
                task_id: 42,
                attempt_id: Some("000202".into()),
                from: st.background_ui.tail_from,
                chars: 20_000,
            },
        )
        .await;
        task.abort();

        for ev in ev2 {
            st.apply_backend_event(ev);
        }

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].method, "GET");
        assert!(reqs[0].path.contains("/c/7/background/000202/output"));
        assert!(reqs[0].path.contains("from=0"));
        assert_eq!(reqs[1].method, "GET");
        assert!(reqs[1].path.contains("/c/7/background/000202/output"));
        assert!(reqs[1].path.contains(&format!("from={first_len}")));

        assert_eq!(
            st.app.rooms[&7].selected_bg_output.as_deref(),
            Some("line 1\nline 2\nline 3\ndone\n"),
            "second poll must append onto the first poll's output"
        );
        assert_eq!(st.background_ui.tail_from, Some(total_len));
        assert_eq!(st.background_ui.tail_skipped, 640);
        assert!(
            st.background_ui.tail_ended,
            "ended task item must stop live tailing"
        );
        assert_eq!(st.app.rooms[&7].background[0].status, "exited");
        assert_eq!(st.app.rooms[&7].background[0].code, Some(0));
    }

    #[tokio::test]
    async fn b228b_p198_worker_loads_two_pages_of_background_jobs_with_after_cursor() {
        let (base_url, recorded, task) = spawn_bg_mock(|method, path| {
            if method == "GET" && path.contains("after=worker-2") {
                (
                    "200 OK",
                    json!({
                        "current": [{
                            "worker": "worker-2",
                            "jobId": "job-p2",
                            "attemptId": "000301",
                            "attempt": 2,
                            "resumedFrom": "000300",
                            "startedAt": 1700001000000u64,
                            "status": "running",
                            "processObservedAt": 1700001005000u64,
                            "processFreshness": "fresh",
                            "processAlive": true,
                            "lastOutputAt": 1700001004000u64
                        }],
                        "failures": [],
                        "truncated": false,
                        "next": null
                    })
                    .to_string(),
                )
            } else if method == "GET" && path.ends_with("/background/jobs") {
                (
                    "200 OK",
                    json!({
                        "current": [{
                            "worker": "self",
                            "jobId": "job-p1",
                            "attemptId": "000101",
                            "attempt": 1,
                            "startedAt": 1700000000000u64,
                            "status": "running",
                            "processObservedAt": 1700000005000u64,
                            "processFreshness": "fresh",
                            "processAlive": true
                        }],
                        "failures": [{
                            "worker": "self",
                            "jobId": "job-fail",
                            "attemptId": "000099",
                            "attempt": 1,
                            "startedAt": 1699999000000u64,
                            "endedAt": 1699999500000u64,
                            "status": "exited",
                            "outcome": "timeout",
                            "code": 124,
                            "processFreshness": "unknown"
                        }],
                        "truncated": true,
                        "next": "worker-2"
                    })
                    .to_string(),
                )
            } else {
                ("404 Not Found", r#"{"error":"Not found"}"#.into())
            }
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let cache = Arc::new(Mutex::new(HashMap::new()));

        let ev1 = run_cmd(
            client.clone(),
            cache.clone(),
            BackendCommand::LoadBackgroundJobs {
                conv_id: 9,
                after: None,
            },
        )
        .await;
        let next_cursor = ev1.iter().find_map(|e| match e {
            BackendEvent::BackgroundJobsLoaded {
                conv_id: 9,
                after: None,
                page,
            } => {
                assert_eq!(page.current.len(), 1);
                assert_eq!(page.failures.len(), 1);
                assert!(page.truncated);
                page.next.clone()
            }
            _ => None,
        });
        assert_eq!(next_cursor.as_deref(), Some("worker-2"));

        let ev2 = run_cmd(
            client,
            cache,
            BackendCommand::LoadBackgroundJobs {
                conv_id: 9,
                after: next_cursor,
            },
        )
        .await;
        task.abort();

        assert!(ev2.iter().any(|e| matches!(
            e,
            BackendEvent::BackgroundJobsLoaded {
                conv_id: 9,
                after: Some(c),
                page,
            } if c == "worker-2"
                && page.current.len() == 1
                && page.current[0].job_id == "job-p2"
                && page.next.is_none()
        )));

        let reqs = recorded.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].path.ends_with("/c/9/background/jobs"));
        assert!(reqs[1].path.contains("/c/9/background/jobs?after=worker-2"));
    }

    #[tokio::test]
    async fn b228b_worker_passive_errors_use_user_facing_error_and_no_global_toast() {
        let (base_url, _recorded, task) = spawn_bg_mock(|_method, _path| {
            (
                "404 Not Found",
                r#"{"error":"No such background task here."}"#.into(),
            )
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let cache = Arc::new(Mutex::new(HashMap::new()));

        let out_events = run_cmd(
            client.clone(),
            cache.clone(),
            BackendCommand::PollBackgroundOutput {
                conv_id: 5,
                task_id: 1,
                attempt_id: Some("missing".into()),
                from: None,
                chars: 20_000,
            },
        )
        .await;
        let jobs_events = run_cmd(
            client,
            cache,
            BackendCommand::LoadBackgroundJobs {
                conv_id: 5,
                after: None,
            },
        )
        .await;
        task.abort();

        assert!(out_events.iter().any(|e| matches!(
            e,
            BackendEvent::BackgroundOutputFailed {
                conv_id: 5,
                task_id: 1,
                error,
            } if error == "No such background task here."
        )));
        assert!(
            !out_events
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "passive background output poll must not emit global ActionError toast"
        );

        assert!(jobs_events.iter().any(|e| matches!(
            e,
            BackendEvent::BackgroundJobsFailed {
                conv_id: 5,
                after: None,
                error,
            } if error == "No such background task here."
        )));
        assert!(
            !jobs_events
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "passive background jobs load must not emit global ActionError toast"
        );
    }
}
