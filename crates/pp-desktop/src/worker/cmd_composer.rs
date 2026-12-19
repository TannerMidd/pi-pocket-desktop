use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use serde_json::{Value, json};

use super::{BackendCommand, BackendEvent, infer_mime_from_path};

const MAX_UPLOAD_PREVIEW_BYTES: usize = 5 * 1024 * 1024;

/// Runs the `BackendCommand`s of the `composer` area.
///
/// `ForkSession` and `ResendEntry` do not switch here: they emit
/// `BackendEvent::SwitchedToNewSession`, and `select_session` sends the one switch (TR-13).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::ForkSession {
            id,
            entry_id,
            worktree,
        } => {
            let new_id = client.fork(id, entry_id, worktree).await?;
            emit(BackendEvent::SwitchedToNewSession(new_id));
            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                link: None,
                message: "Opened the new session. The original is unchanged.".into(),
                server_origin: super::server_origin_of(client.base_url()),
            }));
        }
        BackendCommand::ResendEntry {
            id,
            entry_id,
            text,
            model,
            worktree,
        } => {
            let new_id = if model.is_some() || worktree {
                let mut body = serde_json::Map::new();
                body.insert("entryId".into(), json!(entry_id));
                if let Some(t) = text.as_deref() {
                    body.insert("text".into(), json!(t));
                }
                if let Some((provider, model_id)) = model.as_ref() {
                    body.insert(
                        "model".into(),
                        json!({ "provider": provider, "modelId": model_id }),
                    );
                }
                if worktree {
                    body.insert("worktree".into(), json!(true));
                }
                let resp: Value = client
                    .post_json(&format!("/api/c/{id}/resend"), &Value::Object(body))
                    .await?;
                resp.get("id")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| pp_protocol::ProtocolError::Api {
                        status: 500,
                        message: "Missing conversation id in resend response".into(),
                    })?
            } else {
                client.resend(id, entry_id, text.as_deref()).await?
            };
            emit(BackendEvent::SwitchedToNewSession(new_id));
        }
        BackendCommand::SubmitWithAttachments {
            id,
            text,
            mode,
            attachments,
            request_id,
            inline_files,
        } => {
            // The answer goes to the composer, which gives the text back on a failure (P-121):
            // so a failure is no `ActionError` banner too.
            let sent = client
                .submit_with_inline_files(
                    id,
                    &text,
                    &request_id,
                    Some(mode.as_api_str()),
                    &attachments,
                    inline_files,
                )
                .await;
            emit(match sent {
                Ok(_) => BackendEvent::SubmitAccepted {
                    conv_id: id,
                    request_id,
                },
                Err(err) => BackendEvent::SubmitFailed {
                    conv_id: id,
                    request_id,
                    error: super::user_facing_error(&err),
                },
            });
        }
        BackendCommand::SubmitToPip {
            id,
            text,
            mode,
            about,
            request_id,
            attachments,
        } => {
            // The answer goes to PiP's box, which gives words and quote back on a failure (X-297):
            // so a failure is no `ActionError` banner too.
            let sent = client
                .submit_about_with_attachments(
                    id,
                    &text,
                    &request_id,
                    Some(mode.as_api_str()),
                    about,
                    &attachments,
                )
                .await;
            emit(match sent {
                Ok(_) => BackendEvent::SubmitAccepted {
                    conv_id: id,
                    request_id,
                },
                Err(err) => BackendEvent::SubmitFailed {
                    conv_id: id,
                    request_id,
                    error: super::user_facing_error(&err),
                },
            });
        }
        BackendCommand::UploadAttachment {
            conv_id,
            local_id,
            path,
        } => {
            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment")
                .to_string();
            let mime = infer_mime_from_path(&path);
            match tokio::fs::read(&path).await {
                Ok(bytes) => {
                    let preview_bytes = if mime.starts_with("image/")
                        && bytes.len() <= MAX_UPLOAD_PREVIEW_BYTES
                    {
                        Some(bytes.clone())
                    } else {
                        None
                    };
                    let res = client
                        .upload_attachment(conv_id, &filename, mime, bytes)
                        .await
                        .map_err(|e| super::user_facing_error(&e));
                    emit(BackendEvent::AttachmentUploaded {
                        conv_id,
                        local_id,
                        result: res,
                        preview_bytes,
                    });
                }
                Err(e) => {
                    emit(BackendEvent::AttachmentUploaded {
                        conv_id,
                        local_id,
                        result: Err(format!("Failed to read {}: {e}", path.display())),
                        preview_bytes: None,
                    });
                }
            }
        }
        other => unreachable!("cmd_composer got a command of another area: {other:?}"),
    }
    Ok(())
}
