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
        } => {
            let exported = client
                .export_design(conv_id, &artifact_id, version, "png", Some(&viewport))
                .await;
            match exported {
                Ok(res) => {
                    match client.download_session_file(conv_id, &res.relative).await {
                        Ok(bytes) => {
                            let ver = version.unwrap_or(0);
                            let key = format!("design:{conv_id}:{artifact_id}:{ver}:{viewport}");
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
                                error: user_facing_error(&err),
                            });
                        }
                    }
                }
                Err(err) => {
                    emit(BackendEvent::DesignPreviewFailed {
                        conv_id,
                        artifact_id,
                        viewport,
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
        } => {
            let export = client
                .export_design(
                    conv_id,
                    &artifact_id,
                    version,
                    &format,
                    viewport.as_deref(),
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
                .add_design_comment(
                    conv_id,
                    &artifact_id,
                    version,
                    &text,
                    selector.as_deref(),
                )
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
        BackendCommand::LoadDesignSystem { conv_id } => {
            match client.get_design_system(conv_id).await {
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
        other => unreachable!("cmd_design got a command of another area: {other:?}"),
    }
    Ok(())
}
