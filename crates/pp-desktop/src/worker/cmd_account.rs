//! Worker handlers for account actions: display name, profile photo (upload, remove, fetch),
//! and sign out (P-041, P-042, P-048).

use std::sync::{Arc, Mutex};

use pp_protocol::{PocketClient, ServerEvent, sse::SseLink};
use tokio::sync::watch;
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Maximum profile photo upload size in bytes, matching Pi Pocket server `MAX_AVATAR` (512 KiB).
pub(crate) const MAX_AVATAR_BYTES: usize = 512 * 1024;

/// Normalizes a person's display name the same way the Pi Pocket server does (`api.ts`):
/// collapses internal whitespace runs to single spaces, trims, and limits to 40 characters.
pub(crate) fn normalize_account_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out.chars().take(40).collect()
}

/// Sniffs PNG or JPEG magic bytes for profile photo uploads (P-048).
pub(crate) fn sniff_avatar_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    None
}

/// Validates raw avatar file bytes against the web/server format and size limits.
pub(crate) fn validate_avatar_bytes(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("The selected image file is empty.".to_string());
    }
    if bytes.len() > MAX_AVATAR_BYTES {
        return Err("That image is too large. Choose a PNG or JPEG under 512 KB.".to_string());
    }
    sniff_avatar_mime(bytes).ok_or_else(|| "Choose a PNG or JPEG image.".to_string())
}

/// Ends the active server connection in the worker loop and notifies the server via `POST /api/logout`.
/// Never writes or logs any access key (P-042).
pub(crate) fn sign_out_worker(
    client: Option<PocketClient>,
    sse_shutdown: Option<watch::Sender<bool>>,
    sse_link: &SseLink,
    shared_connection_id: &Arc<Mutex<Option<String>>>,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    if let Some(sd) = sse_shutdown {
        let _ = sd.send(true);
    }
    sse_link.reset();
    if let Ok(mut guard) = shared_connection_id.lock() {
        *guard = None;
    }
    let emit = emit.clone();
    let emit_srv = emit_srv.clone();
    tokio::spawn(async move {
        if let Some(c) = client
            && let Err(err) = c.logout().await
        {
            warn!("Sign out request failed: {}", user_facing_error(&err));
        }
        emit_srv(ServerEvent::Disconnected {
            reason: String::new(),
        });
        emit(BackendEvent::SignedOut);
    });
}

/// Runs the `BackendCommand`s of the account area (`SetMyName`, `UploadAvatar`, `RemoveAvatar`,
/// `FetchAvatar`, `SignOut`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::SetMyName { name } => {
            let clean = normalize_account_name(&name);
            if clean.is_empty() {
                emit(BackendEvent::MyNameSaveFailed);
                emit_srv(ServerEvent::ActionError("Enter a name.".to_string()));
                return Ok(());
            }
            match client.set_my_name(&clean).await {
                Ok(()) => {
                    emit(BackendEvent::MyNameSaved { name: clean });
                }
                Err(err) => {
                    emit(BackendEvent::MyNameSaveFailed);
                    return Err(err);
                }
            }
        }
        BackendCommand::UploadAvatar { path } => {
            let bytes = match tokio::fs::read(&path).await {
                Ok(b) => b,
                Err(_) => {
                    emit(BackendEvent::AvatarActionFailed);
                    emit_srv(ServerEvent::ActionError(
                        "Could not read that image file.".to_string(),
                    ));
                    return Ok(());
                }
            };
            let mime = match validate_avatar_bytes(&bytes) {
                Ok(m) => m,
                Err(msg) => {
                    emit(BackendEvent::AvatarActionFailed);
                    emit_srv(ServerEvent::ActionError(msg));
                    return Ok(());
                }
            };
            match client.upload_avatar(mime, bytes).await {
                Ok(()) => {
                    emit(BackendEvent::AvatarUpdated);
                }
                Err(err) => {
                    emit(BackendEvent::AvatarActionFailed);
                    return Err(err);
                }
            }
        }
        BackendCommand::RemoveAvatar => match client.remove_avatar().await {
            Ok(()) => {
                emit(BackendEvent::AvatarRemoved);
            }
            Err(err) => {
                emit(BackendEvent::AvatarActionFailed);
                return Err(err);
            }
        },
        BackendCommand::FetchAvatar { user_id, version } => {
            let key = format!("avatar:{user_id}:{version}");
            let ver = version.to_string();
            match client.fetch_avatar(&user_id, Some(&ver)).await {
                Ok(bytes) if !bytes.is_empty() => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                _ => {
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::SignOut => {
            if let Err(err) = client.logout().await {
                warn!("Sign out request failed: {}", user_facing_error(&err));
            }
            emit_srv(ServerEvent::Disconnected {
                reason: String::new(),
            });
            emit(BackendEvent::SignedOut);
        }
        other => unreachable!("cmd_account got a command of another area: {other:?}"),
    }
    Ok(())
}
