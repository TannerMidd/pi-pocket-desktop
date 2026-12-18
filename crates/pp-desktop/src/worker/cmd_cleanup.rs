use std::sync::Arc;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ServerEvent};
use pp_state::format_bytes;
use serde_json::Value;

use super::{BackendCommand, BackendEvent, user_facing_error};

fn plural(count: u64, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

fn summarize_worktree_outcomes(val: &Value) -> (String, String) {
    let outcomes = val
        .get("outcomes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut done_count: u64 = 0;
    let mut freed_bytes: u64 = 0;
    let mut failed_count: u64 = 0;
    let mut first_why: Option<&str> = None;

    for outcome in outcomes {
        let done = outcome.get("done").and_then(Value::as_bool).unwrap_or(false);
        if done {
            done_count += 1;
            freed_bytes = freed_bytes
                .saturating_add(outcome.get("bytes").and_then(Value::as_u64).unwrap_or(0));
        } else {
            failed_count += 1;
            if first_why.is_none() {
                first_why = outcome
                    .get("why")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
            }
        }
    }

    if failed_count == 0 {
        (
            "info".to_string(),
            format!(
                "Removed {}, {}. Sessions and branches stay.",
                plural(done_count, "worktree", "worktrees"),
                format_bytes(freed_bytes as f64),
            ),
        )
    } else {
        let why = first_why.unwrap_or("could not be removed");
        (
            "warning".to_string(),
            format!(
                "Removed {}. {} stayed: {why}",
                plural(done_count, "worktree", "worktrees"),
                plural(failed_count, "worktree", "worktrees"),
            ),
        )
    }
}

/// Runs the cleanup extras `BackendCommand`s of the `sessions.actions` lane (P-018):
/// worktree inventory, auto clean-up status/preview/config, and purge schedule/cancel.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::CleanupWorktreeInventory => {
            match client.cleanup_worktree_inventory().await {
                Ok(inventory) => {
                    emit(BackendEvent::CleanupWorktreeInventoryLoaded(inventory));
                }
                Err(err) => {
                    emit(BackendEvent::CleanupWorktreeInventoryFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::CleanupInventoryRemoveWorktrees {
            ids,
            older_than_days,
        } => match client.cleanup_worktrees(&ids).await {
            Ok(resp) => {
                let (level, message) = summarize_worktree_outcomes(&resp);
                emit_srv(ServerEvent::Notice(NoticeEvent {
                    level,
                    message,
                    link: None,
                    server_origin: super::server_origin_of(client.base_url()),
                }));
                if let Ok(plan) = client.cleanup_plan(None, older_than_days).await {
                    emit(BackendEvent::CleanupPlanLoaded(plan));
                }
                match client.cleanup_worktree_inventory().await {
                    Ok(inventory) => {
                        emit(BackendEvent::CleanupWorktreeInventoryLoaded(inventory));
                    }
                    Err(err) => {
                        emit(BackendEvent::CleanupWorktreeInventoryFailed {
                            error: user_facing_error(&err),
                        });
                    }
                }
                emit(BackendEvent::CleanupInventoryRemoveDone);
            }
            Err(err) => {
                emit(BackendEvent::CleanupWorktreeInventoryFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::CleanupAutoStatus => match client.cleanup_auto_status().await {
            Ok(status) => {
                emit(BackendEvent::CleanupAutoStatusLoaded(status));
            }
            Err(err) => {
                emit(BackendEvent::CleanupAutoFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::CleanupAutoPreview {
            idle_days,
            open_confirm,
        } => match client.cleanup_auto_preview(idle_days).await {
            Ok(preview) => {
                emit(BackendEvent::CleanupAutoPreviewLoaded {
                    preview,
                    open_confirm,
                });
            }
            Err(err) => {
                emit(BackendEvent::CleanupAutoFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::CleanupAutoConfig { enabled, idle_days } => {
            match client.cleanup_auto_config(enabled, idle_days).await {
                Ok(status) => {
                    let days = status.config.idle_days;
                    let notice = match enabled {
                        Some(true) => format!(
                            "Automatic worktree cleanup enabled (idle ≥ {days} days)."
                        ),
                        Some(false) => "Automatic worktree cleanup disabled.".to_string(),
                        None => format!(
                            "Automatic worktree cleanup threshold updated to {days} days."
                        ),
                    };
                    emit(BackendEvent::CleanupAutoStatusLoaded(status));
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".to_string(),
                        message: notice,
                        link: None,
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                }
                Err(err) => {
                    emit(BackendEvent::CleanupAutoFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        BackendCommand::CleanupSchedulePurge {
            compact,
            older_than_days,
        } => match client.cleanup_schedule_purge(compact).await {
            Ok(scheduled) => {
                let kind = if scheduled.compact {
                    "purge & compaction"
                } else {
                    "purge"
                };
                let notice = format!(
                    "Scheduled database {kind} for next restart ({}). Restart the server from Menu → Restart server.",
                    plural(scheduled.sessions, "session", "sessions"),
                );
                emit(BackendEvent::CleanupPurgeScheduled(scheduled));
                emit_srv(ServerEvent::Notice(NoticeEvent {
                    level: "info".to_string(),
                    message: notice,
                    link: None,
                    server_origin: super::server_origin_of(client.base_url()),
                }));
                if let Ok(plan) = client.cleanup_plan(None, older_than_days).await {
                    emit(BackendEvent::CleanupPlanLoaded(plan));
                }
            }
            Err(err) => {
                emit(BackendEvent::CleanupPurgeFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
        BackendCommand::CleanupCancelPurge { older_than_days } => {
            match client.cleanup_cancel_purge().await {
                Ok(cancelled) => {
                    emit(BackendEvent::CleanupPurgeCancelled { cancelled });
                    if cancelled {
                        emit_srv(ServerEvent::Notice(NoticeEvent {
                            level: "info".to_string(),
                            message: "Cancelled scheduled database purge.".to_string(),
                            link: None,
                            server_origin: super::server_origin_of(client.base_url()),
                        }));
                    }
                    if let Ok(plan) = client.cleanup_plan(None, older_than_days).await {
                        emit(BackendEvent::CleanupPlanLoaded(plan));
                    }
                }
                Err(err) => {
                    emit(BackendEvent::CleanupPurgeFailed {
                        error: user_facing_error(&err),
                    });
                    return Err(err);
                }
            }
        }
        other => unreachable!("cmd_cleanup got a command of another area: {other:?}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::{PocketClient, ServerEvent};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::worker::dispatch::execute_command;
    use crate::worker::{BackendCommand, BackendEvent};

    type RecordedCalls = Arc<Mutex<Vec<(String, String, serde_json::Value)>>>;

    async fn spawn_cleanup_mock_server(
        responder: impl Fn(&str, &str, &serde_json::Value) -> (&'static str, String)
            + Send
            + Sync
            + 'static,
    ) -> (String, RecordedCalls, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let calls: RecordedCalls = Arc::new(Mutex::new(Vec::new()));
        let calls_srv = calls.clone();
        let responder = Arc::new(responder);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let calls = calls_srv.clone();
                let responder = responder.clone();
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end;
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        raw.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_text = String::from_utf8_lossy(&raw[..header_end]).to_string();
                    let content_len: usize = header_text
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    while raw.len() < header_end + content_len {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&chunk[..n]);
                    }
                    let first_line = header_text.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let body_slice = &raw[header_end..raw.len().min(header_end + content_len)];
                    let body_json = if body_slice.is_empty() {
                        serde_json::Value::Null
                    } else {
                        serde_json::from_slice(body_slice).unwrap_or(serde_json::Value::Null)
                    };
                    calls
                        .lock()
                        .unwrap()
                        .push((method.clone(), path.clone(), body_json.clone()));

                    let (status, resp_body) = responder(&method, &path, &body_json);
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        (format!("http://{addr}"), calls, handle)
    }

    #[tokio::test]
    async fn b326f_p018_auto_config_save_sends_config() {
        let (base_url, calls, server_task) = spawn_cleanup_mock_server(|method, path, body| {
            if method == "POST" && path == "/api/x/session-cleanup/auto-cleanup-config" {
                let enabled = body
                    .get("enabled")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let idle_days = body
                    .get("idleDays")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(30);
                return (
                    "200 OK",
                    serde_json::json!({
                        "autoCleanup": {
                            "config": { "enabled": enabled, "idleDays": idle_days },
                            "running": false,
                            "lastOutcome": null,
                            "minIdleDays": 7,
                            "maxIdleDays": 365,
                            "maxRemovalsPerSweep": 10,
                            "maxEvaluationsPerRun": 50
                        }
                    })
                    .to_string(),
                );
            }
            if method == "POST" && path == "/api/x/session-cleanup/auto-cleanup-preview" {
                let idle_days = body
                    .get("idleDays")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(30);
                return (
                    "200 OK",
                    serde_json::json!({
                        "preview": {
                            "idleDays": idle_days,
                            "eligible": [
                                {
                                    "sessionId": 42,
                                    "title": "Old feature branch",
                                    "branch": "pocket/old-feature",
                                    "path": "/tmp/wt/42",
                                    "updatedAt": 1700000000000u64,
                                    "bytes": 4096,
                                    "bytesTruncated": false
                                }
                            ],
                            "skipped": [],
                            "skippedTotal": 0,
                            "estimatedBytes": 4096,
                            "bytesTruncated": false,
                            "maxRemovalsPerSweep": 10,
                            "evaluatedCount": 1,
                            "totalCandidates": 1,
                            "truncated": false,
                            "timedOut": false
                        }
                    })
                    .to_string(),
                );
            }
            (
                "501 Not Implemented",
                r#"{"error":"Restart the server to configure automatic worktree cleanup."}"#
                    .to_string(),
            )
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        let bg_map = Arc::new(Mutex::new(HashMap::new()));

        // 1. Preview request
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            BackendCommand::CleanupAutoPreview {
                idle_days: Some(60),
                open_confirm: true,
            },
            &emit,
            &emit_srv,
        )
        .await;

        // 2. Save config request
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            2,
            bg_map.clone(),
            BackendCommand::CleanupAutoConfig {
                enabled: Some(true),
                idle_days: Some(60),
            },
            &emit,
            &emit_srv,
        )
        .await;

        // 3. Error path uses user_facing_error (not raw ProtocolError Debug/Display)
        execute_command(
            client.clone(),
            Some("conn-1".into()),
            3,
            bg_map,
            BackendCommand::CleanupAutoStatus,
            &emit,
            &emit_srv,
        )
        .await;

        let recorded = calls.lock().unwrap().clone();
        assert_eq!(recorded.len(), 3);
        assert_eq!(recorded[0].0, "POST");
        assert_eq!(recorded[0].1, "/api/x/session-cleanup/auto-cleanup-preview");
        assert_eq!(recorded[0].2["idleDays"], 60);

        assert_eq!(recorded[1].0, "POST");
        assert_eq!(recorded[1].1, "/api/x/session-cleanup/auto-cleanup-config");
        assert_eq!(recorded[1].2["enabled"], true);
        assert_eq!(recorded[1].2["idleDays"], 60);

        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::CleanupAutoPreviewLoaded { preview, open_confirm: true }
                    if preview.idle_days == 60 && preview.eligible.len() == 1
            )),
            "expected CleanupAutoPreviewLoaded, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::CleanupAutoStatusLoaded(status)
                    if status.config.enabled && status.config.idle_days == 60
            )),
            "expected CleanupAutoStatusLoaded with enabled=true idle_days=60, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::Server(ServerEvent::Notice(n))
                    if n.level == "info" && n.message.contains("60 days")
            )),
            "expected info Notice after saving auto config, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::CleanupAutoFailed { error }
                    if error == "Restart the server to configure automatic worktree cleanup."
            )),
            "expected user_facing_error on 501, got {evs:?}"
        );

        server_task.abort();
    }

    #[tokio::test]
    async fn b326f_p018_schedule_and_cancel_purge() {
        let (base_url, calls, server_task) = spawn_cleanup_mock_server(|method, path, body| {
            if method == "POST" && path == "/api/x/session-cleanup/schedule-purge" {
                let compact = body
                    .get("compact")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                return (
                    "200 OK",
                    serde_json::json!({
                        "scheduled": {
                            "sessions": 5,
                            "compact": compact,
                            "requestedAt": 1765000000000u64
                        }
                    })
                    .to_string(),
                );
            }
            if method == "POST" && path == "/api/x/session-cleanup/cancel-purge" {
                return (
                    "200 OK",
                    serde_json::json!({ "cancelled": true }).to_string(),
                );
            }
            if method == "POST" && path == "/api/x/session-cleanup/plan" {
                return (
                    "200 OK",
                    serde_json::json!({
                        "sessions": [],
                        "storage": { "fileBytes": 2048, "pendingPurge": 5 }
                    })
                    .to_string(),
                );
            }
            ("404 Not Found", r#"{"error":"Not found"}"#.to_string())
        })
        .await;

        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        let bg_map = Arc::new(Mutex::new(HashMap::new()));

        execute_command(
            client.clone(),
            Some("conn-1".into()),
            1,
            bg_map.clone(),
            BackendCommand::CleanupSchedulePurge {
                compact: true,
                older_than_days: Some(30),
            },
            &emit,
            &emit_srv,
        )
        .await;

        execute_command(
            client.clone(),
            Some("conn-1".into()),
            2,
            bg_map,
            BackendCommand::CleanupCancelPurge {
                older_than_days: Some(30),
            },
            &emit,
            &emit_srv,
        )
        .await;

        let recorded = calls.lock().unwrap().clone();
        assert_eq!(recorded.len(), 4);
        assert_eq!(recorded[0].0, "POST");
        assert_eq!(recorded[0].1, "/api/x/session-cleanup/schedule-purge");
        assert_eq!(recorded[0].2["compact"], true);
        assert_eq!(recorded[1].1, "/api/x/session-cleanup/plan");
        assert_eq!(recorded[2].0, "POST");
        assert_eq!(recorded[2].1, "/api/x/session-cleanup/cancel-purge");
        assert_eq!(recorded[3].1, "/api/x/session-cleanup/plan");

        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::CleanupPurgeScheduled(sched)
                    if sched.sessions == 5 && sched.compact && sched.requested_at == 1765000000000
            )),
            "expected CleanupPurgeScheduled, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::CleanupPurgeCancelled { cancelled: true }
            )),
            "expected CleanupPurgeCancelled, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::Server(ServerEvent::Notice(n))
                    if n.message.contains("Scheduled database purge & compaction for next restart")
            )),
            "expected scheduled purge notice, got {evs:?}"
        );
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                BackendEvent::Server(ServerEvent::Notice(n))
                    if n.message.contains("Cancelled scheduled database purge.")
            )),
            "expected cancelled purge notice, got {evs:?}"
        );

        server_task.abort();
    }
}
