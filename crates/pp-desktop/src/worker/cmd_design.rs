use std::sync::Arc;

use pp_protocol::{NoticeEvent, PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `design` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadDesignArtifacts { conv_id } => {
            match client.get_design_artifacts(conv_id).await {
                Ok(artifacts) => {
                    emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
                }
                Err(err) => {
                    emit(BackendEvent::DesignArtifactsFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::LoadDesignDetail {
            conv_id,
            artifact_id,
        } => match client.get_design_detail(conv_id, &artifact_id).await {
            Ok(detail) => {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
            Err(err) => {
                warn!("LoadDesignDetail failed for {conv_id}/{artifact_id}: {err}");
                emit(BackendEvent::DesignDetailFailed {
                    conv_id,
                    artifact_id,
                    error: user_facing_error(&err),
                });
            }
        },
        BackendCommand::RenderDesignPreview {
            conv_id,
            artifact_id,
            version,
            viewport,
            tweaks,
            slide,
            cache_key,
        } => {
            let exported = client
                .export_design_with_options(
                    conv_id,
                    &artifact_id,
                    version,
                    "png",
                    Some(&viewport),
                    tweaks.as_ref(),
                    slide,
                )
                .await;
            let ver = version.unwrap_or(0);
            let key = if cache_key.is_empty() {
                format!("design:{conv_id}:{artifact_id}:{ver}:{viewport}")
            } else {
                cache_key
            };
            match exported {
                Ok(res) => match client.download_session_file(conv_id, &res.relative).await {
                    Ok(bytes) => {
                        emit(BackendEvent::DesignPreviewReady {
                            conv_id,
                            artifact_id,
                            version: ver,
                            viewport,
                            key,
                            bytes,
                        });
                    }
                    Err(err) => {
                        emit(BackendEvent::DesignPreviewFailed {
                            conv_id,
                            artifact_id,
                            viewport,
                            key,
                            error: user_facing_error(&err),
                        });
                    }
                },
                Err(err) => {
                    emit(BackendEvent::DesignPreviewFailed {
                        conv_id,
                        artifact_id,
                        viewport,
                        key,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::ExportDesign {
            conv_id,
            artifact_id,
            version,
            format,
            viewport,
            tweaks,
            slide,
        } => {
            let export = client
                .export_design_with_options(
                    conv_id,
                    &artifact_id,
                    version,
                    &format,
                    viewport.as_deref(),
                    tweaks.as_ref(),
                    slide,
                )
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                link: None,
                message: format!("Exported {} to {}", export.name, export.path),
                server_origin: super::server_origin_of(client.base_url()),
            }));
            emit(BackendEvent::DesignExported {
                conv_id,
                artifact_id,
                export,
            });
        }
        BackendCommand::RestoreDesignVersion {
            conv_id,
            artifact_id,
            version,
        } => {
            let new_version = client
                .restore_design_version(conv_id, &artifact_id, version)
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                link: None,
                message: format!("Restored v{version} as new version v{new_version}"),
                server_origin: super::server_origin_of(client.base_url()),
            }));
            emit(BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id: artifact_id.clone(),
                new_version,
            });
            if let Ok(artifacts) = client.get_design_artifacts(conv_id).await {
                emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
            }
        }
        BackendCommand::AddDesignComment {
            conv_id,
            artifact_id,
            version,
            text,
            selector,
        } => {
            let _ = client
                .add_design_comment(conv_id, &artifact_id, version, &text, selector.as_deref())
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::ToggleDesignComment {
            conv_id,
            artifact_id,
            comment_id,
            resolved,
        } => {
            let _ = client
                .resolve_design_comment(conv_id, &artifact_id, &comment_id, resolved)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::DeleteDesignComment {
            conv_id,
            artifact_id,
            comment_id,
        } => {
            client
                .delete_design_comment(conv_id, &artifact_id, &comment_id)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::AcceptDesignFinding {
            conv_id,
            artifact_id,
            finding_id,
            rule,
            message,
        } => {
            client
                .accept_design_finding(conv_id, &artifact_id, &finding_id, &rule, &message)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::UnacceptDesignFinding {
            conv_id,
            artifact_id,
            finding_id,
        } => {
            client
                .unaccept_design_finding(conv_id, &artifact_id, &finding_id)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::LoadDesignSystem { conv_id, revision } => {
            match client
                .get_design_system_with_revision(conv_id, revision.as_deref())
                .await
            {
                Ok(response) => {
                    emit(BackendEvent::DesignSystemLoaded { conv_id, response });
                }
                Err(err) => {
                    emit(BackendEvent::DesignSystemFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::RunDesignCheck {
            conv_id,
            artifact_id,
            version,
            viewport,
            color_scheme,
        } => {
            match client
                .check_design(
                    conv_id,
                    &artifact_id,
                    version,
                    Some(&viewport),
                    color_scheme.as_deref(),
                )
                .await
            {
                Ok(response) => {
                    emit(BackendEvent::DesignCheckLoaded {
                        conv_id,
                        artifact_id,
                        response,
                    });
                }
                Err(err) => {
                    emit(BackendEvent::DesignCheckFailed {
                        conv_id,
                        artifact_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::FixDesignExact {
            conv_id,
            artifact_id,
            version,
            viewport,
            color_scheme,
        } => {
            let made = client
                .fix_design(
                    conv_id,
                    &artifact_id,
                    version,
                    Some(&viewport),
                    color_scheme.as_deref(),
                )
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                link: None,
                message: format!(
                    "Fixed {} exact match{} → v{}",
                    made.fixed,
                    if made.fixed == 1 { "" } else { "es" },
                    made.version
                ),
                server_origin: super::server_origin_of(client.base_url()),
            }));
            emit(BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id: artifact_id.clone(),
                new_version: made.version,
            });
            if let Ok(artifacts) = client.get_design_artifacts(conv_id).await {
                emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
            }
        }
        BackendCommand::SaveDesignSystem {
            conv_id,
            change,
            kind,
        } => {
            let base_revision = change.base_revision.clone();
            match client.save_design_system(conv_id, &change).await {
                Ok(resp) => match resp.system {
                    Some(system) if resp.ok => {
                        emit(BackendEvent::DesignSystemSaved {
                            conv_id,
                            kind,
                            base_revision,
                            system: Box::new(system),
                        });
                    }
                    _ => {
                        emit(BackendEvent::DesignSystemSaveRefused {
                            conv_id,
                            kind,
                            error: resp
                                .error
                                .filter(|e| !e.trim().is_empty())
                                .unwrap_or_else(|| "The save failed.".to_string()),
                            problems: resp.problems,
                        });
                    }
                },
                Err(err) => {
                    let error = user_facing_error(&err);
                    if matches!(err, pp_protocol::ProtocolError::Api { status: 409, .. }) {
                        emit(BackendEvent::DesignSystemSaveConflict {
                            conv_id,
                            kind,
                            error,
                        });
                    } else {
                        emit(BackendEvent::DesignSystemSaveRefused {
                            conv_id,
                            kind,
                            error,
                            problems: Vec::new(),
                        });
                    }
                }
            }
        }
        BackendCommand::PublishDesignSystemDocs { conv_id } => {
            match client.publish_design_system_docs(conv_id).await {
                Ok(docs) => {
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        link: None,
                        message: format!("Published as {}, version {}.", docs.id, docs.version),
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                    emit(BackendEvent::DesignSystemDocsPublished { conv_id, docs });
                    if let Ok(artifacts) = client.get_design_artifacts(conv_id).await {
                        emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
                    }
                }
                Err(err) => {
                    emit(BackendEvent::DesignSystemDocsFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::ExportDesignSystem { conv_id } => {
            match client.export_design_system(conv_id).await {
                Ok(export) => {
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        link: None,
                        message: format!("Saved {}. It is also at {}", export.name, export.path),
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                    emit(BackendEvent::DesignSystemExported { conv_id, export });
                }
                Err(err) => {
                    emit(BackendEvent::DesignSystemExportFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::ResolveDesignCommentsBatch {
            conv_id,
            artifact_id,
            ids,
        } => {
            let _ = client
                .resolve_design_comments_batch(conv_id, &artifact_id, &ids)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::SaveDesignTweaks {
            conv_id,
            artifact_id,
            values,
        } => {
            match client
                .save_design_tweaks(conv_id, &artifact_id, values.clone())
                .await
            {
                Ok(()) => {
                    emit(BackendEvent::DesignTweaksSaved {
                        conv_id,
                        artifact_id: artifact_id.clone(),
                        values,
                    });
                    if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                        emit(BackendEvent::DesignDetailLoaded {
                            conv_id,
                            artifact_id,
                            detail,
                        });
                    }
                }
                Err(err) => {
                    emit(BackendEvent::DesignTweaksSaveFailed {
                        conv_id,
                        artifact_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::LoadDesignSource {
            conv_id,
            artifact_id,
            version,
        } => {
            let ver_str = version.to_string();
            if let Ok(html) = client
                .get_artifact_content(conv_id, &artifact_id, &ver_str)
                .await
            {
                emit(BackendEvent::DesignSourceLoaded {
                    conv_id,
                    artifact_id,
                    version,
                    html,
                });
            }
        }
        other => unreachable!("cmd_design got a command of another area: {other:?}"),
    }
    Ok(())
}

#[cfg(test)]
mod t139_tests {
    //! P-226: `SaveDesignSystem` posts the change and maps the answers to events.

    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::{DesignSystemChange, DesignTokenSet};
    use pp_protocol::{PocketClient, ServerEvent};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::worker::{BackendCommand, BackendEvent, DesignSaveKind, dispatch::execute_command};

    /// A server that answers 1 request with `status` and `body`, and gives back the JSON body
    /// that it got.
    async fn answer_once(status: &'static str, body: &'static str) -> (String, Arc<Mutex<Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().unwrap();
        let got = Arc::new(Mutex::new(Value::Null));
        let got_srv = got.clone();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let len = text[..pos]
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= pos + 4 + len {
                        let req_body = &buf[pos + 4..pos + 4 + len];
                        *got_srv.lock().unwrap() =
                            serde_json::from_slice(req_body).unwrap_or(Value::Null);
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });
        (format!("http://{addr}"), got)
    }

    async fn save(status: &'static str, body: &'static str) -> (Vec<BackendEvent>, Value) {
        let (base_url, got) = answer_once(status, body).await;
        let client = PocketClient::new(&base_url, "test-token").expect("client");
        let events = Arc::new(Mutex::new(Vec::<BackendEvent>::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        let change = DesignSystemChange {
            set: vec![DesignTokenSet {
                mode: "light".into(),
                token: "color.brand".into(),
                value: json!("#e85d3c"),
            }],
            guidelines: Some("Be calm.".into()),
            base_revision: Some("rev1".into()),
            ..DesignSystemChange::default()
        };
        execute_command(
            client,
            None,
            1,
            Arc::new(Mutex::new(HashMap::new())),
            BackendCommand::SaveDesignSystem {
                conv_id: 12,
                change: Box::new(change),
                kind: DesignSaveKind::Edits { count: 2 },
            },
            &emit,
            &emit_srv,
        )
        .await;
        let out = events.lock().unwrap().clone();
        let body = got.lock().unwrap().clone();
        (out, body)
    }

    fn design_events(events: &[BackendEvent]) -> Vec<&BackendEvent> {
        events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    BackendEvent::DesignSystemSaved { .. }
                        | BackendEvent::DesignSystemSaveRefused { .. }
                        | BackendEvent::DesignSystemSaveConflict { .. }
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn t139_worker_save_posts_change_and_emits_saved() {
        let (events, body) = save(
            "200 OK",
            r#"{"ok":true,"legacy":null,"system":{"name":"Pocket UI","modes":["light"],"tokens":[],"components":[],"guidelines":"Be calm.","problems":[],"revision":"rev2"}}"#,
        )
        .await;
        assert_eq!(
            body,
            json!({
                "set": [{ "mode": "light", "token": "color.brand", "value": "#e85d3c" }],
                "guidelines": "Be calm.",
                "baseRevision": "rev1"
            })
        );
        let ev = design_events(&events);
        assert_eq!(ev.len(), 1, "{events:?}");
        assert!(matches!(
            ev[0],
            BackendEvent::DesignSystemSaved {
                conv_id: 12,
                kind: DesignSaveKind::Edits { count: 2 },
                base_revision: Some(base),
                system,
            } if base == "rev1" && system.revision == "rev2"
        ));
    }

    #[tokio::test]
    async fn t139_worker_save_409_is_a_conflict() {
        let (events, _) = save(
            "409 Conflict",
            r#"{"error":"The design system changed since you opened it. Load it again; your edits stay."}"#,
        )
        .await;
        let ev = design_events(&events);
        assert_eq!(ev.len(), 1, "{events:?}");
        assert!(matches!(
            ev[0],
            BackendEvent::DesignSystemSaveConflict { conv_id: 12, error, .. }
                if error.starts_with("The design system changed since you opened it")
        ));
    }

    #[tokio::test]
    async fn t139_worker_save_refusal_keeps_problems() {
        let (events, _) = save(
            "200 OK",
            r#"{"ok":false,"error":"Bad token","problems":[{"level":"error","message":"x is not a color"}]}"#,
        )
        .await;
        let ev = design_events(&events);
        assert_eq!(ev.len(), 1, "{events:?}");
        assert!(matches!(
            ev[0],
            BackendEvent::DesignSystemSaveRefused { error, problems, .. }
                if error == "Bad token" && problems.len() == 1
        ));
        let (events, _) = save("400 Bad Request", r#"{"error":"There is no token “x”."}"#).await;
        let ev = design_events(&events);
        assert!(matches!(
            ev[0],
            BackendEvent::DesignSystemSaveRefused { error, problems, .. }
                if error == "There is no token “x”." && problems.is_empty()
        ));
    }

    /// Runs a single command against a mock server that captures `(method, target, body)`.
    async fn run_one_cmd(
        status: &'static str,
        resp_body: &'static str,
        cmd: BackendCommand,
    ) -> (Vec<BackendEvent>, String, String, Value) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new((String::new(), String::new(), Value::Null)));
        let cap_srv = captured.clone();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let head = &text[..pos];
                    let first_line = head.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let target = parts.next().unwrap_or("").to_string();
                    let len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= pos + 4 + len {
                        let req_body = &buf[pos + 4..pos + 4 + len];
                        let body = serde_json::from_slice(req_body).unwrap_or(Value::Null);
                        *cap_srv.lock().unwrap() = (method, target, body);
                        break;
                    }
                }
            }
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });
        let client = PocketClient::new(format!("http://{addr}"), "test-token").expect("client");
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
        let out = events.lock().unwrap().clone();
        let (m, t, b) = captured.lock().unwrap().clone();
        (out, m, t, b)
    }

    #[tokio::test]
    async fn par1_x325_load_design_system_sends_revision_query() {
        let (events, method, target, _) = run_one_cmd(
            "200 OK",
            r#"{"unchanged":true,"revision":"rev1"}"#,
            BackendCommand::LoadDesignSystem {
                conv_id: 12,
                revision: Some("rev1".into()),
            },
        )
        .await;
        assert_eq!(method, "GET");
        assert_eq!(target, "/api/x/design/c/12/system?revision=rev1");
        assert!(events.iter().any(|e| matches!(
            e,
            BackendEvent::DesignSystemLoaded { conv_id: 12, response }
                if response.unchanged && response.revision.as_deref() == Some("rev1")
        )));
    }

    #[tokio::test]
    async fn par1_p227_publish_docs_and_export_code_worker_commands() {
        let (events, method, target, body) = run_one_cmd(
            "200 OK",
            r#"{"id":"design-system-docs","version":2}"#,
            BackendCommand::PublishDesignSystemDocs { conv_id: 12 },
        )
        .await;
        assert_eq!(method, "POST");
        assert_eq!(target, "/api/x/design/c/12/system/docs");
        assert!(body["key"].as_str().is_some_and(|k| k.len() >= 8));
        assert!(events.iter().any(|e| matches!(
            e,
            BackendEvent::DesignSystemDocsPublished { conv_id: 12, docs }
                if docs.id == "design-system-docs" && docs.version == 2
        )));

        let (events, method, target, body) = run_one_cmd(
            "200 OK",
            r#"{"path":"/w/exports/ui-tokens.zip","relative":"exports/ui-tokens.zip","name":"ui-tokens.zip","size":1024}"#,
            BackendCommand::ExportDesignSystem { conv_id: 12 },
        )
        .await;
        assert_eq!(method, "POST");
        assert_eq!(target, "/api/x/design/c/12/system/export");
        assert_eq!(body, json!({}));
        assert!(events.iter().any(|e| matches!(
            e,
            BackendEvent::DesignSystemExported { conv_id: 12, export }
                if export.name == "ui-tokens.zip" && export.size == 1024
        )));
    }

    #[tokio::test]
    async fn par1_p223_p225_batch_resolve_and_save_tweaks_worker_commands() {
        let (_events, method, target, body) = run_one_cmd(
            "200 OK",
            r#"{"resolved":2}"#,
            BackendCommand::ResolveDesignCommentsBatch {
                conv_id: 12,
                artifact_id: "hero".into(),
                ids: vec!["c1".into(), "c2".into()],
            },
        )
        .await;
        assert_eq!(method, "POST");
        assert_eq!(target, "/api/x/design/c/12/designs/hero/resolve");
        assert_eq!(body, json!({ "ids": ["c1", "c2"] }));

        let (events, method, target, body) = run_one_cmd(
            "200 OK",
            r#"{}"#,
            BackendCommand::SaveDesignTweaks {
                conv_id: 12,
                artifact_id: "hero".into(),
                values: Some(json!({ "--accent": "#e85d3c" })),
            },
        )
        .await;
        assert_eq!(method, "POST");
        assert_eq!(target, "/api/x/design/c/12/designs/hero/tweaks");
        assert_eq!(body, json!({ "values": { "--accent": "#e85d3c" } }));
        assert!(events.iter().any(|e| matches!(
            e,
            BackendEvent::DesignTweaksSaved { conv_id: 12, artifact_id, .. }
                if artifact_id == "hero"
        )));
    }
}
