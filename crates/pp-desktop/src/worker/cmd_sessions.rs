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
        BackendCommand::SaveWorkspace { draft, change } => {
            let result = client
                .save_workspace(&change)
                .await
                .map_err(|err| super::user_facing_error(&err));
            emit(BackendEvent::WorkspaceSaved {
                draft,
                change,
                result,
            });
        }
        BackendCommand::DeleteWorkspace { id, name, folders } => {
            let answer = Box::new(client.delete_workspace(&id).await?);
            emit(BackendEvent::WorkspaceDeleted {
                name,
                folders,
                answer,
            });
        }
        BackendCommand::RestoreWorkspace(deleted) => {
            let result = client
                .restore_workspace(&deleted)
                .await
                .map_err(|err| super::user_facing_error(&err));
            emit(BackendEvent::WorkspaceRestored { deleted, result });
        }
        other => unreachable!("cmd_sessions got a command of another area: {other:?}"),
    }
    Ok(())
}

/// The answer to a command that needs a connection when there is none, so what waits for it goes on.
pub(super) fn offline(cmd: &BackendCommand) -> Option<BackendEvent> {
    let error = || "Not connected to a Pi Pocket server".to_string();

    match cmd {
        BackendCommand::SaveWorkspace { draft, change } => Some(BackendEvent::WorkspaceSaved {
            draft: draft.clone(),
            change: change.clone(),
            result: Err(error()),
        }),
        BackendCommand::RestoreWorkspace(deleted) => Some(BackendEvent::WorkspaceRestored {
            deleted: deleted.clone(),
            result: Err(error()),
        }),
        _ => None,
    }
}
