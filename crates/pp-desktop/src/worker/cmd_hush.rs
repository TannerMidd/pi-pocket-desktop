use std::sync::Arc;

use pp_protocol::{PocketClient, ProtocolError};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `extensions.hush` lane: Pocket Models local model routes (Hush dictation and
/// Pulse Nano local classifier status, setup, removal, and Hush tier setting).
///
/// A failed request emits the server's sentence for the sheet and returns the error so the
/// worker records it. None of these commands names a conversation.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), ProtocolError> {
    match cmd {
        BackendCommand::LoadLocalClassifier
        | BackendCommand::SetupLocalClassifier
        | BackendCommand::RemoveLocalClassifier => {
            let result = match cmd {
                BackendCommand::LoadLocalClassifier => client.get_local_classifier().await,
                BackendCommand::SetupLocalClassifier => client.setup_local_classifier().await,
                BackendCommand::RemoveLocalClassifier => client.remove_local_classifier().await,
                _ => unreachable!(),
            };
            return match result {
                Ok(status) => {
                    emit(BackendEvent::LocalClassifierLoaded(Box::new(status)));
                    Ok(())
                }
                Err(err) => {
                    emit(BackendEvent::LocalClassifierFailed {
                        error: user_facing_error(&err),
                    });
                    Err(err)
                }
            };
        }
        _ => {}
    }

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
