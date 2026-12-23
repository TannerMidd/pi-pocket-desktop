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
        BackendCommand::CleanupPlan {
            ids,
            older_than_days,
        } => match client.cleanup_plan(ids.as_deref(), older_than_days).await {
            Ok(plan) => {
                emit(BackendEvent::CleanupPlanLoaded(plan));
            }
            Err(err) => {
                emit(BackendEvent::CleanupPlanFailed {
                    error: user_facing_error(&err),
                });
                return Err(err);
            }
        },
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
        BackendCommand::LoadFeatures { load } => {
            let result = client.get_extensions().await;
            emit(BackendEvent::FeaturesLoaded {
                load,
                result: result.map_err(|err| user_facing_error(&err)),
            });
        }
        BackendCommand::SwitchFeature { file, enabled } => {
            let result = client.set_extension_enabled(&file, enabled).await;
            emit(BackendEvent::FeatureSwitched {
                file,
                enabled,
                error: result.err().map(|err| user_facing_error(&err)),
            });
        }
        BackendCommand::FinishSetup => {
            let result = client.finish_onboarding().await;
            emit(BackendEvent::SetupFinished(
                result.map_err(|err| user_facing_error(&err)),
            ));
        }
        BackendCommand::LoadGallerySource { name } => match client.gallery_source(&name).await {
            Ok(source) => {
                emit(BackendEvent::GallerySourceLoaded { name, source });
            }
            Err(err) => {
                warn!("LoadGallerySource failed for {name}: {err}");
                emit(BackendEvent::GallerySourceFailed {
                    name,
                    error: user_facing_error(&err),
                });
            }
        },
        BackendCommand::StartGalleryReview { name } => {
            start_gallery_review_with(&client, &name, emit).await;
        }
        BackendCommand::LoadGallerySettings => {
            if let Ok(settings) = client.gallery_settings().await {
                emit(BackendEvent::GallerySettingsLoaded(settings));
            }
        }
        BackendCommand::SaveGallerySettings { index } => {
            match client.gallery_set_index(&index).await {
                Ok(settings) => {
                    emit(BackendEvent::GallerySettingsSaved(settings));
                    if let Ok(listing) = client.gallery_index(true).await {
                        emit_srv(ServerEvent::GalleryIndexLoaded(listing));
                    }
                    if let Ok(reach) = client.gallery_reach().await {
                        emit_srv(ServerEvent::GalleryReachLoaded(reach));
                    }
                }
                Err(err) => {
                    warn!("SaveGallerySettings failed: {err}");
                    emit(BackendEvent::GallerySettingsFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::LoadGalleryShare { file } => match client.gallery_share(&file).await {
            Ok(draft) => {
                emit(BackendEvent::GalleryShareLoaded {
                    file,
                    draft: Box::new(draft),
                });
            }
            Err(err) => {
                warn!("LoadGalleryShare failed for {file}: {err}");
                emit(BackendEvent::GalleryShareFailed {
                    file,
                    error: user_facing_error(&err),
                });
            }
        },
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
                    server_origin: super::server_origin_of(client.base_url()),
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
            server_origin: super::server_origin_of(client.base_url()),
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
            server_origin: super::server_origin_of(client.base_url()),
        }));
    }
}

/// Runs the gallery review flow (`web/sheets/gallery-entry.js:82-106`):
/// 1. `GET /api/x/gallery/review/:name` -> `{ cwd, prompt }`
/// 2. `POST /api/c` in `cwd`
/// 3. `POST /api/c/:id/plan { on: true }` — if this fails, navigates to the new session and
///    aborts WITHOUT sending the review prompt (untrusted extension code must only be reviewed
///    in read-only plan mode).
/// 4. `POST /api/c/:id/submit { text: prompt, requestId }`
pub(super) async fn start_gallery_review_with(
    client: &PocketClient,
    name: &str,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
) {
    let review = match client.gallery_review(name).await {
        Ok(r) => r,
        Err(err) => {
            warn!("StartGalleryReview: gallery_review failed for {name}: {err}");
            emit(BackendEvent::GalleryReviewFailed {
                name: name.to_string(),
                conv_id: None,
                error: user_facing_error(&err),
            });
            return;
        }
    };

    let conv_id = match client.create_session(Some(&review.cwd), None, false).await {
        Ok(id) => id,
        Err(err) => {
            warn!("StartGalleryReview: create_session failed for {name}: {err}");
            emit(BackendEvent::GalleryReviewFailed {
                name: name.to_string(),
                conv_id: None,
                error: user_facing_error(&err),
            });
            return;
        }
    };

    if let Err(err) = client.set_plan(conv_id, true).await {
        warn!("StartGalleryReview: set_plan(true) failed for {name} (c={conv_id}): {err}");
        emit(BackendEvent::SwitchedToNewSession(conv_id));
        emit(BackendEvent::GalleryReviewFailed {
            name: name.to_string(),
            conv_id: Some(conv_id),
            error: format!(
                "Plan mode did not turn on ({}), so the review was not sent.",
                user_facing_error(&err)
            ),
        });
        return;
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let request_id = format!("gal-review-{conv_id}-{ts}");
    if let Err(err) = client
        .submit(conv_id, &review.prompt, &request_id, None, &[])
        .await
    {
        warn!("StartGalleryReview: submit failed for {name} (c={conv_id}): {err}");
        emit(BackendEvent::SwitchedToNewSession(conv_id));
        emit(BackendEvent::GalleryReviewFailed {
            name: name.to_string(),
            conv_id: Some(conv_id),
            error: user_facing_error(&err),
        });
        return;
    }

    emit(BackendEvent::GalleryReviewStarted { conv_id });
    emit(BackendEvent::SwitchedToNewSession(conv_id));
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

        assert!(
            !opener_called,
            "opener must not run when sign-in link fails"
        );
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

    async fn mock_gallery_server(
        plan_status: &'static str,
        plan_body: &'static str,
    ) -> (
        String,
        Arc<Mutex<Vec<(String, String, String)>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gallery mock server");
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_srv = seen.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let seen_srv = seen_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = req.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let req_body = req
                        .split_once("\r\n\r\n")
                        .map(|(_, b)| b.to_string())
                        .unwrap_or_default();
                    seen_srv
                        .lock()
                        .unwrap()
                        .push((method.clone(), path.clone(), req_body));

                    let (status, body) = match (method.as_str(), path.as_str()) {
                        ("GET", "/api/x/gallery/review/my-tool") => (
                            "200 OK",
                            r#"{"cwd":"/tmp/dropins","prompt":"Review my-tool safely."}"#,
                        ),
                        ("POST", "/api/sessions") => ("200 OK", r#"{"id":42}"#),
                        ("POST", "/api/c/42/plan") => (plan_status, plan_body),
                        ("POST", "/api/c/42/submit") => {
                            ("200 OK", r#"{"submissionId":1,"requestId":"req-1"}"#)
                        }
                        ("GET", "/api/x/gallery/source/my-tool") => (
                            "200 OK",
                            r#"{"name":"my-tool","title":"My Tool","from":"index","files":[{"name":"my-tool.ts","size":12,"missing":false,"binary":false,"text":"export {};","pinned":true}]}"#,
                        ),
                        ("GET", "/api/x/gallery/settings") => (
                            "200 OK",
                            r#"{"index":"custom/gallery","default":"tannermidd/pi-pocket-gallery"}"#,
                        ),
                        ("POST", "/api/x/gallery/settings") => (
                            "200 OK",
                            r#"{"index":"tannermidd/pi-pocket-gallery","default":"tannermidd/pi-pocket-gallery"}"#,
                        ),
                        ("GET", "/api/x/gallery/index?refresh=1") => (
                            "200 OK",
                            r#"{"address":"tannermidd/pi-pocket-gallery","entries":[],"installed":[]}"#,
                        ),
                        ("GET", "/api/x/gallery/reach") => ("200 OK", r#"{"entries":{}}"#),
                        ("GET", "/api/x/gallery/share/my-tool.ts") => (
                            "200 OK",
                            r#"{"name":"my-tool","entry":{"name":"my-tool","author":{"name":"Owner"},"files":[{"name":"my-tool.ts","size":120}]},"problems":[],"notes":[],"declaresKnown":true,"repoUrl":"https://github.com/o/g","contributingUrl":null,"newEntryPage":"https://github.com/o/g/new/main?filename=entries/my-tool.json"}"#,
                        ),
                        _ => ("404 Not Found", r#"{"error":"Not found"}"#),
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
    async fn par2_p235_gallery_review_happy_path_runs_review_create_plan_submit() {
        let (base_url, seen, server_task) = mock_gallery_server("200 OK", r#"{"ok":true}"#).await;
        let client = PocketClient::new(&base_url, "owner-tok").expect("client");
        let events: Arc<Mutex<Vec<super::BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(super::BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };

        super::start_gallery_review_with(&client, "my-tool", &emit).await;

        let calls: Vec<(String, String)> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|(m, p, _)| (m.clone(), p.clone()))
            .collect();
        assert_eq!(
            calls,
            vec![
                ("GET".into(), "/api/x/gallery/review/my-tool".into()),
                ("POST".into(), "/api/sessions".into()),
                ("POST".into(), "/api/c/42/plan".into()),
                ("POST".into(), "/api/c/42/submit".into()),
            ]
        );
        let submit_body = &seen.lock().unwrap()[3].2;
        assert!(
            submit_body.contains("Review my-tool safely."),
            "submit must carry the review prompt: {submit_body}"
        );

        let evs = events.lock().unwrap();
        assert!(
            evs.iter()
                .any(|e| matches!(e, super::BackendEvent::GalleryReviewStarted { conv_id: 42 })),
            "expected GalleryReviewStarted(42), got {evs:?}"
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, super::BackendEvent::SwitchedToNewSession(42))),
            "expected SwitchedToNewSession(42), got {evs:?}"
        );
        server_task.abort();
    }

    #[tokio::test]
    async fn par2_p235_gallery_review_aborts_without_submit_when_plan_fails() {
        let (base_url, seen, server_task) =
            mock_gallery_server("500 Internal Server Error", r#"{"error":"plan disabled"}"#).await;
        let client = PocketClient::new(&base_url, "owner-tok").expect("client");
        let events: Arc<Mutex<Vec<super::BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(super::BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };

        super::start_gallery_review_with(&client, "my-tool", &emit).await;

        let calls: Vec<(String, String)> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|(m, p, _)| (m.clone(), p.clone()))
            .collect();
        assert_eq!(
            calls,
            vec![
                ("GET".into(), "/api/x/gallery/review/my-tool".into()),
                ("POST".into(), "/api/sessions".into()),
                ("POST".into(), "/api/c/42/plan".into()),
            ],
            "must NEVER submit the review prompt if plan mode failed to turn on"
        );

        let evs = events.lock().unwrap();
        assert!(
            evs.iter().any(|e| matches!(
                e,
                super::BackendEvent::GalleryReviewFailed {
                    conv_id: Some(42),
                    error,
                    ..
                } if error.contains("Plan mode did not turn on")
            )),
            "expected GalleryReviewFailed with plan error, got {evs:?}"
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, super::BackendEvent::SwitchedToNewSession(42)))
        );
        server_task.abort();
    }

    #[tokio::test]
    async fn par2_p236_p237_p233_gallery_source_settings_and_share_commands() {
        let (base_url, _seen, server_task) = mock_gallery_server("200 OK", r#"{"ok":true}"#).await;
        let client = PocketClient::new(&base_url, "owner-tok").expect("client");
        let events: Arc<Mutex<Vec<super::BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let srv_events: Arc<Mutex<Vec<ServerEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(super::BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let srv_events = srv_events.clone();
            Arc::new(move |ev| srv_events.lock().unwrap().push(ev))
        };

        super::handle(
            client.clone(),
            &emit,
            &emit_srv,
            super::BackendCommand::LoadGallerySource {
                name: "my-tool".into(),
            },
        )
        .await
        .unwrap();
        super::handle(
            client.clone(),
            &emit,
            &emit_srv,
            super::BackendCommand::LoadGallerySettings,
        )
        .await
        .unwrap();
        super::handle(
            client.clone(),
            &emit,
            &emit_srv,
            super::BackendCommand::SaveGallerySettings {
                index: String::new(),
            },
        )
        .await
        .unwrap();
        super::handle(
            client,
            &emit,
            &emit_srv,
            super::BackendCommand::LoadGalleryShare {
                file: "my-tool.ts".into(),
            },
        )
        .await
        .unwrap();

        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(
            e,
            super::BackendEvent::GallerySourceLoaded { name, source }
                if name == "my-tool" && source.files.len() == 1
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            super::BackendEvent::GallerySettingsLoaded(s)
                if s.default == "tannermidd/pi-pocket-gallery"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            super::BackendEvent::GallerySettingsSaved(s)
                if s.index == "tannermidd/pi-pocket-gallery"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            super::BackendEvent::GalleryShareLoaded { file, draft }
                if file == "my-tool.ts" && draft.declares_known
        )));
        assert!(
            srv_events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, ServerEvent::GalleryIndexLoaded(_))),
            "saving gallery settings must refresh the gallery index"
        );
        server_task.abort();
    }
}
