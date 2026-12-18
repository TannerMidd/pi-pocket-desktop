use std::sync::Arc;

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `transcript.live` lane (`RetryLimit`, P-087 / P-243).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::RetryLimit { conv_id } => match client.retry_limit(conv_id).await {
            Ok(accepted) => {
                emit(BackendEvent::LimitRetryResult { conv_id, accepted });
                Ok(())
            }
            Err(err) => {
                emit(BackendEvent::LimitRetryFailed { conv_id });
                Err(err)
            }
        },
        other => unreachable!("cmd_limits got a command of another area: {other:?}"),
    }
}
