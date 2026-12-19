use std::sync::Arc;

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the `composer.queue` lane (`EditQueued`, `EditHeld`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::EditQueued {
            conv_id,
            submission_id,
        } => {
            let draft = client.edit_queued(conv_id, submission_id).await?;
            emit(BackendEvent::DraftTakenBack { conv_id, draft });
        }
        BackendCommand::EditHeld { conv_id, key } => {
            let draft = client.edit_held(conv_id, &key).await?;
            emit(BackendEvent::DraftTakenBack { conv_id, draft });
        }
        other => unreachable!("cmd_queue got a command of another area: {other:?}"),
    }
    Ok(())
}
