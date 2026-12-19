use std::sync::Arc;

use pp_protocol::PocketClient;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the project-trust commands of the `conversation` lane (`LoadTrust`, `SetTrust`, P-050).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadTrust { id } => match client.get_trust(id).await {
            Ok(trust) => {
                emit(BackendEvent::TrustLoaded { conv_id: id, trust });
                Ok(())
            }
            Err(err) => {
                emit(BackendEvent::TrustLoadFailed {
                    conv_id: id,
                    error: user_facing_error(&err),
                });
                Err(err)
            }
        },
        BackendCommand::SetTrust { id, choice } => match client.set_trust(id, choice).await {
            Ok(trust) => {
                emit(BackendEvent::TrustUpdated {
                    conv_id: id,
                    choice,
                    trust,
                });
                Ok(())
            }
            Err(err) => {
                emit(BackendEvent::TrustUpdateFailed { conv_id: id });
                Err(err)
            }
        },
        other => unreachable!("cmd_trust got a command of another area: {other:?}"),
    }
}
