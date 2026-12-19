use std::sync::Arc;

use pp_protocol::{PocketClient, ProtocolError};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `extensions.hush` lane: Hush's status, setup, removal, and tier setting.
///
/// A failed request emits the server's sentence for the sheet and returns the error so the
/// worker records it. None of these commands names a conversation.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), ProtocolError> {
    let result = match cmd {
        BackendCommand::LoadHushStatus => client.hush_status().await,
        BackendCommand::HushSetup => client.hush_setup().await,
        BackendCommand::HushRemove => client.hush_remove().await,
        BackendCommand::HushSetTier { tier } => match client.hush_set_tier(&tier).await {
            Ok(_) => client.hush_status().await,
            Err(err) => Err(err),
        },
        _ => return Ok(()),
    };

    match result {
        Ok(status) => {
            emit(BackendEvent::HushStatusLoaded(Box::new(status)));
            Ok(())
        }
        Err(err) => {
            emit(BackendEvent::HushFailed {
                error: user_facing_error(&err),
            });
            Err(err)
        }
    }
}
