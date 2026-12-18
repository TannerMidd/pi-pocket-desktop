use pp_protocol::PocketClient;

use super::BackendCommand;

/// Runs the typing indicator command (`POST /api/c/:id/typing`, P-049).
/// Errors are silent so a lost typing ping never raises a banner.
pub(super) async fn handle(
    client: PocketClient,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::SendTyping { id, place } => {
            let _ = client.send_typing(id, place).await;
        }
        other => unreachable!("cmd_typing got a command of another area: {other:?}"),
    }
    Ok(())
}
