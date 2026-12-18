use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::BackendCommand;

/// Runs Running-Board task commands (stopping a task by kind and reloading the board).
pub(super) async fn handle(
    client: PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::StopTask {
            conv_id,
            kind,
            task_id,
        } => {
            match kind.as_str() {
                "pocket.shell" => client.stop_shell(conv_id, task_id).await?,
                "pocket.background" => client.stop_background(conv_id, task_id).await?,
                "pocket.extension-command" => {
                    client.stop_extension_command(conv_id, task_id).await?;
                }
                _ => client.abort(conv_id).await?,
            }
            match client.get_running_board().await {
                Ok(board) => emit_srv(ServerEvent::RunningBoardLoaded(board)),
                Err(err) => warn!("Running board reload after StopTask failed: {err}"),
            }
        }
        other => unreachable!("cmd_tasks got a command of another area: {other:?}"),
    }
    Ok(())
}
