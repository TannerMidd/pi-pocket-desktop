use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent, parse_session_tags_map, user_facing_error};

/// Runs the `BackendCommand`s of the `extensions` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadSessionTags => {
            let resp = client.get_session_tags().await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::UpdateSessionTags { ids, add, remove } => {
            let resp = client.update_session_tags(&ids, &add, &remove).await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::LoadAskSomeone { conv_id } => {
            match client.get_ask_someone_questions(conv_id).await {
                Ok(resp) => {
                    emit_srv(ServerEvent::AskSomeoneLoaded {
                        conversation_id: conv_id,
                        questions: resp.questions,
                    });
                }
                Err(err) => {
                    warn!("LoadAskSomeone failed for {conv_id}: {err}");
                    emit(BackendEvent::AskSomeoneFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::CreateAskSomeoneLink {
            conv_id,
            qid,
            hours,
        } => {
            let _ = client.create_ask_someone_link(conv_id, &qid, hours).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeoneLink { conv_id, qid } => {
            client.delete_ask_someone_link(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeone { conv_id, qid } => {
            client.delete_ask_someone_question(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::MarkAskSomeoneUsed { conv_id, qid } => {
            client.mark_ask_someone_used(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::LoadUpdatesStatus => {
            let status = client.get_updates_status().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::CheckUpdates => {
            let status = client.check_updates().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::ApplyUpdates { confirm_warning } => {
            let _ = client.apply_updates(confirm_warning).await?;
            if let Ok(status) = client.get_updates_status().await {
                emit_srv(ServerEvent::UpdatesStatusLoaded(status));
            }
            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                link: None,
                message: "Update started.".into(),
            }));
        }
        BackendCommand::CleanupPlan {
            ids,
            older_than_days,
        } => {
            let plan = client
                .cleanup_plan(ids.as_deref(), older_than_days)
                .await?;
            emit(BackendEvent::CleanupPlanLoaded(plan));
        }
        BackendCommand::CleanupWorktrees { ids } => {
            let _ = client.cleanup_worktrees(&ids).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupRemove { ids } => {
            let _ = client.cleanup_remove(&ids, true).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupJob => {
            let job = client.cleanup_job().await?;
            emit(BackendEvent::CleanupJobLoaded(job));
        }
        BackendCommand::OpenInWebApp { target, owner } => {
            open_in_web_app_with(
                &client,
                &target,
                owner,
                emit_srv,
                crate::ext_ui::open_in_system_browser,
            )
            .await;
        }
        other => unreachable!("cmd_extensions got a command of another area: {other:?}"),
    }
    Ok(())
}

/// Fetches a one-time sign-in link for owners (skipping it for non-owners), builds the web-app
/// URL with `ext_ui::open_in_web_url`, and hands it to `opener`. Any failure becomes an error
/// notice; the link and token are never logged.
pub(super) async fn open_in_web_app_with<F>(
    client: &PocketClient,
    target: &str,
    owner: bool,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    opener: F,
) where
    F: FnOnce(&str) -> Result<(), String>,
{
    let sign_in_path = if owner {
        match client.sign_in_link().await {
            Ok(link) => Some(link.path),
            Err(err) => {
                // Never log a sign-in link or token.
                warn!("OpenInWebApp: sign-in link request failed");
                emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                    level: "error".into(),
                    link: None,
                    message: format!("Could not open web app: {}", user_facing_error(&err)),
                }));
                return;
            }
        }
    } else {
        None
    };

    let Some(url) =
        crate::ext_ui::open_in_web_url(client.base_url(), target, sign_in_path.as_deref())
    else {
        warn!("OpenInWebApp: server address is not http or https");
        emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
            level: "error".into(),
            link: None,
            message: "Could not open web app: invalid server address.".into(),
        }));
        return;
    };

    if let Err(err) = opener(&url) {
        // Never log `url`: it may carry a one-time sign-in code.
        warn!("OpenInWebApp: browser opener failed");
        emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
            level: "error".into(),
            link: None,
            message: err,
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use pp_protocol::{PocketClient, ServerEvent};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::open_in_web_app_with;

    async fn mock_sign_in_server(
        sign_in_status: &'static str,
        sign_in_body: &'static str,
    ) -> (
        String,
        Arc<Mutex<Vec<(String, String)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_srv = seen.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let seen_srv = seen_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = req.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    seen_srv.lock().unwrap().push((method, path.clone()));
                    let (status, body) = if path == "/api/sign-in-link" {
                        (sign_in_status, sign_in_body)
                    } else {
                        ("404 Not Found", r#"{"error":"Not found"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), seen, task)
    }

    #[tokio::test]
    async fn b222b_open_in_web_app_owner_fetches_sign_in_link_and_non_owner_skips_it() {
        let (base_url, seen, server_task) = mock_sign_in_server(
            "200 OK",
            r#"{"path":"/login?once=once-code-xyz","expiresInMs":60000}"#,
        )
        .await;
        let client = PocketClient::new(&base_url, "owner-tok").expect("client");

        let events: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |sev| events.lock().unwrap().push(sev))
        };

        // Owner: fetches POST /api/sign-in-link and builds /login?once=...&next=/s/42.
        let mut opened_owner = None;
        open_in_web_app_with(&client, "/s/42", true, &emit_srv, |url| {
            opened_owner = Some(url.to_string());
            Ok(())
        })
        .await;
        assert_eq!(
            opened_owner.as_deref(),
            Some(format!("{base_url}/login?once=once-code-xyz&next=/s/42").as_str())
        );
        assert_eq!(
            *seen.lock().unwrap(),
            vec![("POST".to_string(), "/api/sign-in-link".to_string())]
        );
        assert!(events.lock().unwrap().is_empty());

        // Non-owner: skips POST /api/sign-in-link and opens /s/42 directly.
        seen.lock().unwrap().clear();
        let mut opened_member = None;
        open_in_web_app_with(&client, "/s/42", false, &emit_srv, |url| {
            opened_member = Some(url.to_string());
            Ok(())
        })
        .await;
        assert_eq!(
            opened_member.as_deref(),
            Some(format!("{base_url}/s/42").as_str())
        );
        assert!(
            seen.lock().unwrap().is_empty(),
            "non-owner must skip POST /api/sign-in-link"
        );
        assert!(events.lock().unwrap().is_empty());

        // Opener failure: emits error notice without leaking the one-time code.
        open_in_web_app_with(&client, "/", true, &emit_srv, |_url| {
            Err("Could not open web app in browser: xdg-open not found".to_string())
        })
        .await;
        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                ServerEvent::Notice(n) if n.level == "error"
                    && n.message.contains("xdg-open")
                    && !n.message.contains("once-code-xyz")
            )),
            "opener failure must become an error notice without leaking the code: {evs:?}"
        );

        server_task.abort();
    }

    #[tokio::test]
    async fn b222b_open_in_web_app_sign_in_link_http_error_becomes_notice() {
        let (base_url, _seen, server_task) =
            mock_sign_in_server("403 Forbidden", r#"{"error":"Owner only"}"#).await;
        let client = PocketClient::new(&base_url, "test-token").expect("client");

        let events: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |sev| events.lock().unwrap().push(sev))
        };

        let mut opener_called = false;
        open_in_web_app_with(&client, "/s/7", true, &emit_srv, |_| {
            opener_called = true;
            Ok(())
        })
        .await;

        assert!(!opener_called, "opener must not run when sign-in link fails");
        let evs = events.lock().unwrap().clone();
        assert!(
            evs.iter().any(|ev| matches!(
                ev,
                ServerEvent::Notice(n) if n.level == "error" && n.message.contains("Owner only")
            )),
            "sign-in link failure must emit an error notice: {evs:?}"
        );

        server_task.abort();
    }
}
