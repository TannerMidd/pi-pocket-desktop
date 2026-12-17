use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pp_protocol::{PocketClient, ServerEvent};
use serde_json::Value;
use tracing::warn;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `tools` and `boards` areas.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    conn_id: Option<String>,
    tab_id: String,
    subagents_seq: Arc<AtomicU64>,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::DismissSubagent { conv_id, at } => {
            let resp = client.dismiss_subagent(conv_id, at).await?;
            if resp.get("newer").and_then(Value::as_bool) == Some(true) {
                emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                    level: "info".into(),
                    message: "Not dismissed: subagent failed again since.".into(),
                }));
            }
        }
        BackendCommand::SetSubagentHidden {
            conv_id,
            hidden,
            at,
        } => {
            client.set_subagent_hidden(conv_id, hidden, at).await?;
        }
        BackendCommand::SubscribeSubagents { on } => {
            let my_seq = subagents_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let connection = conn_id.as_deref().unwrap_or(tab_id.as_str());
            if subagents_seq.load(Ordering::SeqCst) == my_seq {
                client.subscribe_subagents(connection, on).await?;
            }
        }
        BackendCommand::LoadRunningBoard => {
            let board = client.get_running_board().await?;
            emit_srv(ServerEvent::RunningBoardLoaded(board));
        }
        BackendCommand::LoadSubagentsBoard => {
            let entries = client.get_subagents_board().await?;
            emit_srv(ServerEvent::SubagentsBoardLoaded(entries));
        }
        BackendCommand::LoadArtifactContent {
            conv_id,
            artifact_id,
            version,
        } => {
            let key = format!("{conv_id}:{artifact_id}:{version}");
            match client
                .get_artifact_content(conv_id, &artifact_id, &version)
                .await
            {
                Ok(content) => {
                    emit(BackendEvent::ArtifactContentLoaded { key, content });
                }
                Err(err) => {
                    warn!("LoadArtifactContent failed for {key}: {err}");
                    emit(BackendEvent::ArtifactContentFailed { key });
                }
            }
        }
        BackendCommand::LoadShares { conv_id } => {
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        BackendCommand::CreateShare {
            conv_id,
            artifact_id,
            version,
            hours,
        } => {
            let _ = client
                .create_share(conv_id, &artifact_id, version, hours)
                .await?;
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        BackendCommand::RevokeShare { conv_id, token } => {
            client.revoke_share(conv_id, &token).await?;
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        other => unreachable!("cmd_tools got a command of another area: {other:?}"),
    }
    Ok(())
}
