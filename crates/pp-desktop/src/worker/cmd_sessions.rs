use std::path::Path;
use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `sessions` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::MarkSeen { items } => {
            if !items.is_empty() {
                client.mark_seen(&items).await?;
            }
        }
        BackendCommand::SetVisibility { tab, visible } => {
            client.set_visibility(&tab, visible).await?;
        }
        BackendCommand::LoadPiSessionPreview { path } => {
            match client.pi_session_preview(&path).await {
                Ok(preview) => emit(BackendEvent::PiSessionPreviewLoaded {
                    path,
                    preview: Box::new(preview),
                }),
                Err(err) => emit(BackendEvent::PiSessionPreviewFailed {
                    path,
                    error: super::user_facing_error(&err),
                }),
            }
        }
        BackendCommand::SetFolderFavorite { path, starred } => {
            client.set_folder_favorite(&path, starred).await?;
        }
        BackendCommand::CreateFolder { path } => {
            client.create_folder(&path).await?;
            let parent = Path::new(&path)
                .parent()
                .and_then(|p| p.to_str())
                .filter(|s| !s.is_empty());
            if let Ok(fs) = client.browse_fs(parent, false).await {
                emit_srv(ServerEvent::FsLoaded(fs));
            }
        }
        other => unreachable!("cmd_sessions got a command of another area: {other:?}"),
    }
    Ok(())
}
