use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `conversation` and `transcript` areas.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::RespondApprovalWithValues { id, allow, values } => {
            client
                .respond_approval_with_values(&id, allow, values)
                .await?;
        }
        BackendCommand::LoadWorktreePreview { conv_id, cwd } => {
            let preview = client.get_worktree_preview(conv_id, cwd.as_deref()).await?;
            emit_srv(ServerEvent::WorktreePreviewLoaded {
                conversation_id: conv_id,
                cwd,
                preview,
            });
        }
        BackendCommand::LoadEarlierContext { id, before, rows } => {
            let rows = rows.unwrap_or(pp_state::EARLIER_CONTEXT_ROWS).clamp(1, 500);
            match client.load_context(id, before, rows).await {
                Ok(entries) => {
                    emit(BackendEvent::ContextPageLoaded {
                        conv_id: id,
                        before,
                        entries,
                    });
                }
                Err(err) => {
                    warn!("LoadEarlierContext failed for {id}: {err}");
                    emit(BackendEvent::ContextPageFailed { conv_id: id });
                }
            }
        }
        BackendCommand::LoadEarlierHistory {
            id,
            before,
            around,
            until,
        } => match client.load_history(id, before, around, until).await {
            Ok(mut page) => {
                pp_state::tag_history_page(&mut page, before, around);
                emit_srv(ServerEvent::HistoryLoaded {
                    conversation_id: id,
                    page,
                });
            }
            Err(err) => {
                warn!("LoadEarlierHistory failed for {id}: {err}");
                emit(BackendEvent::HistoryPageFailed { conv_id: id });
            }
        },
        BackendCommand::LoadFullEntry { id, entry_id } => {
            match client.load_full_entry(id, entry_id).await {
                Ok(entry) => {
                    emit(BackendEvent::FullEntryLoaded { conv_id: id, entry });
                }
                Err(err) => {
                    warn!("LoadFullEntry failed for {id}:{entry_id}: {err}");
                    emit(BackendEvent::FullEntryFailed {
                        conv_id: id,
                        entry_id,
                    });
                }
            }
        }
        BackendCommand::ExportMarkdown { id } => {
            let markdown = client.export_markdown(id).await?;
            emit(BackendEvent::ExportedMarkdown {
                conv_id: id,
                markdown,
            });
        }
        BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        } => {
            let key = format!("entry:{conv_id}:{entry_id}:{index}");
            match client.fetch_entry_image(conv_id, entry_id, index).await {
                Ok(bytes) => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                Err(err) => {
                    warn!("FetchEntryImage failed for {key}: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        other => unreachable!("cmd_conversation got a command of another area: {other:?}"),
    }
    Ok(())
}
