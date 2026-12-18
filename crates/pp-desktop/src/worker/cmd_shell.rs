use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::BackendCommand;

/// Runs transcript `!` shell commands (`StopShell`, P-088).
pub(super) async fn handle(
    client: PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::StopShell { conv_id, task_id } => {
            client.stop_shell(conv_id, task_id).await?;
            match client.get_running_board().await {
                Ok(board) => emit_srv(ServerEvent::RunningBoardLoaded(board)),
                Err(err) => warn!("Running board reload after StopShell failed: {err}"),
            }
        }
        other => unreachable!("cmd_shell got a command of another area: {other:?}"),
    }
    Ok(())
}
