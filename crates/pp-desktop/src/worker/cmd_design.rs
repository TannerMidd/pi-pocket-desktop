use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use pp_protocol::{DesignSnapshot, NoticeEvent, PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

pub(super) fn decode_snapshot(
    mut snapshot: DesignSnapshot,
) -> Result<(rune::Image, Box<DesignSnapshot>), String> {
    const MAX_BYTES: usize = 12 * 1024 * 1024;
    const MAX_SIDE: u32 = 16_384;
    const MAX_PIXELS: u64 = 24 * 1024 * 1024;
    let frame = &mut snapshot.frame;
    if frame.mime != "image/png"
        || frame.encoding != "base64"
        || frame.bytes > MAX_BYTES
        || frame.data.len() > MAX_BYTES / 3 * 4
    {
        return Err("Invalid or oversized Design PNG".into());
    }
    if [frame.width, frame.height, frame.css_width, frame.css_height]
        .iter()
        .any(|side| !(1..=MAX_SIDE).contains(side))
        || u64::from(frame.width) * u64::from(frame.height) > MAX_PIXELS
    {
        return Err(
            "Invalid or oversized Design dimensions. Try a smaller viewport or scale.".into(),
        );
    }
    let bytes = STANDARD
        .decode(std::mem::take(&mut frame.data))
        .map_err(|_| "Invalid Design frame encoding")?;
    if bytes.len() != frame.bytes
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || bytes.get(16..20) != Some(frame.width.to_be_bytes().as_slice())
        || bytes.get(20..24) != Some(frame.height.to_be_bytes().as_slice())
    {
        return Err("Design PNG does not match the frame metadata".into());
    }
    let limits = rune::ImageLimits::new()
        .with_max_encoded_bytes(MAX_BYTES as u64)
        .with_max_side(MAX_SIDE)
        .with_max_pixels(MAX_PIXELS)
        .with_max_alloc(MAX_PIXELS * 8)
        .with_first_frame_only(true);
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    let image = cache.load_with_limits(bytes, limits);
    let dimensions = image.wait().map_err(|_| "Cannot decode Design PNG")?;
    if dimensions != [frame.width, frame.height] {
        return Err("Unexpected Design image dimensions".into());
    }
    Ok((image, Box::new(snapshot)))
}

pub(super) fn offline(cmd: &BackendCommand) -> Option<BackendEvent> {
    let error = "Not connected to a Pi Pocket server".to_owned();
    match *cmd {
        BackendCommand::RenderDesign {
            conv_id,
            serial,
            point: None,
            ..
        } => Some(BackendEvent::DesignRendered {
            conv_id,
            serial,
            result: Err(error),
        }),
        BackendCommand::RenderDesign {
            conv_id,
            serial,
            point: Some(_),
            ..
        } => Some(BackendEvent::DesignHitTested {
            conv_id,
            serial,
            result: Err(error),
        }),
        BackendCommand::StartDesignLive {
            conv_id, serial, ..
        } => Some(BackendEvent::DesignLive {
            conv_id,
            serial,
            update: Box::new(super::DesignLiveUpdate::Closed(Some(error))),
        }),
        _ => None,
    }
}

/// Runs the `BackendCommand`s of the `design` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::StartDesignLive {
            conv_id,
            serial,
            request,
            present,
            lease,
        } => {
            super::cmd_design_live::start(
                client,
                emit.clone(),
                conv_id,
                serial,
                *request,
                present,
                lease,
            )
            .await;
        }
        BackendCommand::RenderDesign {
            conv_id,
            serial,
            request,
            point,
        } => {
            if let Some(point) = point {
                let result = client
                    .get_design_hit_test(conv_id, &request, point)
                    .await
                    .map(Box::new)
                    .map_err(|err| user_facing_error(&err));
                emit(BackendEvent::DesignHitTested {
                    conv_id,
                    serial,
                    result,
                });
            } else {
                let result = match client.get_design_snapshot(conv_id, &request).await {
                    Ok(snapshot) => tokio::task::spawn_blocking(move || decode_snapshot(snapshot))
                        .await
                        .unwrap_or_else(|_| Err("Design frame decoder stopped".into())),
                    Err(err) => Err(user_facing_error(&err)),
                };
                emit(BackendEvent::DesignRendered {
                    conv_id,
                    serial,
                    result,
                });
            }
        }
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
            // Only an explicit PNG export can populate the static snapshot cache.
            let snapshot = (format == "png").then(|| {
                (
                    crate::app_state::design_preview_cache_key(
                        conv_id,
                        &artifact_id,
                        version.unwrap_or_default(),
                        viewport.as_deref().unwrap_or("desktop"),
                        slide,
                        tweaks.as_ref(),
                    ),
                    export.relative.clone(),
                )
            });
            emit(BackendEvent::DesignExported {
                conv_id,
                artifact_id,
                version,
                export,
            });
            if let Some((key, path)) = snapshot
                && let Ok(bytes) = client.download_session_file(conv_id, &path).await
            {
                emit(BackendEvent::ImageBytesReady { key, bytes });
            }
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
            picked,
        } => {
            if let Some(target) = picked {
                client
                    .add_design_comment_at(conv_id, &artifact_id, version, &text, &target)
                    .await?;
            } else {
                client
                    .add_design_comment(conv_id, &artifact_id, version, &text, selector.as_deref())
                    .await?;
            }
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
        BackendCommand::RunDesignCheck { target, request } => {
            match client
                .check_design_in_mode(
                    target.conv_id,
                    &target.artifact_id,
                    Some(target.version),
                    Some(&target.viewport),
                    Some(&target.color_scheme),
                    target.mode.as_deref(),
                )
                .await
            {
                Ok(response) => emit(BackendEvent::DesignCheckLoaded { request, response }),
                Err(err) => emit(BackendEvent::DesignCheckFailed {
                    request,
                    error: user_facing_error(&err),
                }),
            }
        }
        BackendCommand::FixDesignExact {
            conv_id,
            artifact_id,
            version,
            viewport,
            color_scheme,
            mode,
        } => {
            let made = client
                .fix_design_in_mode(
                    conv_id,
                    &artifact_id,
                    version,
                    Some(&viewport),
                    color_scheme.as_deref(),
                    mode.as_deref(),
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

    #[test]
    fn design_offline_completes_every_pending_request() {
        let render = |point| BackendCommand::RenderDesign {
            conv_id: 7,
            serial: 12,
            request: Box::default(),
            point,
        };
        assert!(matches!(
            super::offline(&render(None)),
            Some(BackendEvent::DesignRendered {
                conv_id: 7,
                serial: 12,
                result: Err(_)
            })
        ));
        let point = pp_protocol::types::DesignPoint { x: 2., y: 4. };
        assert!(matches!(
            super::offline(&render(Some(point))),
            Some(BackendEvent::DesignHitTested {
                conv_id: 7,
                serial: 12,
                result: Err(_)
            })
        ));
        let (_, lease) = crate::worker::LiveGate::default().lease();
        let start = BackendCommand::StartDesignLive {
            conv_id: 7,
            serial: 13,
            request: Box::default(),
            present: false,
            lease,
        };
        assert!(
            matches!(super::offline(&start), Some(BackendEvent::DesignLive { conv_id: 7, serial: 13, update }) if matches!(*update, crate::worker::DesignLiveUpdate::Closed(Some(_))))
        );
    }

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

    const SNAPSHOT: &str = r#"{
        "renderKey":"rnd:1","revision":"art:1","scroll":{"x":0,"y":0},
        "geometry":[],"geometryTruncated":false,"textBlocks":[],"textBlocksTruncated":false,
        "errors":[],"failedRequests":[],
        "frame":{"mime":"image/png","encoding":"base64","bytes":68,
        "width":1,"height":1,"cssWidth":1,"cssHeight":1,
        "data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII="}
    }"#;

    async fn render(
        status: &'static str,
        body: &'static str,
        point: Option<pp_protocol::DesignPoint>,
    ) -> BackendEvent {
        let (base_url, _) = answer_once(status, body).await;
        let client = PocketClient::new(&base_url, "test-token").unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> =
            Arc::new(move |ev| tx.send(ev).unwrap());
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> =
            Arc::new(|_| panic!("unexpected server event"));
        let cmd = BackendCommand::RenderDesign {
            conv_id: 12,
            serial: 3,
            point,
            request: Box::new(pp_protocol::DesignRenderRequest {
                id: Some("card".into()),
                viewport: "mobile".into(),
                scale: 1.0,
                color_scheme: "light".into(),
                ..Default::default()
            }),
        };
        assert!(cmd.is_passive());
        super::handle(client, &emit, &emit_srv, cmd).await.unwrap();
        rx.try_recv().unwrap()
    }

    #[tokio::test]
    async fn design_render_returns_ready_image_without_encoded_data() {
        let BackendEvent::DesignRendered {
            conv_id: 12,
            serial: 3,
            result,
        } = render("200 OK", SNAPSHOT, None).await
        else {
            panic!("expected snapshot")
        };
        let (image, snapshot) = result.unwrap();
        assert_eq!(image.size(), Some([1, 1]));
        assert!(snapshot.frame.data.is_empty());
    }

    #[tokio::test]
    async fn design_hit_reports_server_error_with_serial() {
        let event = render(
            "403 Forbidden",
            r#"{"error":"Access denied"}"#,
            Some(Default::default()),
        )
        .await;
        assert!(
            matches!(event,BackendEvent::DesignHitTested{conv_id:12,serial:3,result:Err(message)} if message=="Access denied")
        );
    }

    #[test]
    fn design_frame_rejects_invalid_or_excessive_data() {
        let mut snapshot: pp_protocol::DesignSnapshot = serde_json::from_str(SNAPSHOT).unwrap();
        snapshot.frame.width = 2;
        assert!(
            super::decode_snapshot(snapshot.clone())
                .unwrap_err()
                .contains("metadata")
        );
        snapshot.frame.width = 16_385;
        assert!(
            super::decode_snapshot(snapshot.clone())
                .unwrap_err()
                .contains("dimensions")
        );
        snapshot.frame.width = 1;
        snapshot.frame.data = "??".into();
        assert!(
            super::decode_snapshot(snapshot.clone())
                .unwrap_err()
                .contains("encoding")
        );
        snapshot.frame.bytes = 12 * 1024 * 1024 + 1;
        assert!(
            super::decode_snapshot(snapshot)
                .unwrap_err()
                .contains("oversized")
        );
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
