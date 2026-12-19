use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};

use super::BackendCommand;

/// Runs the `BackendCommand`s of the `settings`, `people`, and `appearance` areas.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::CreateInvite {
            role,
            session,
            minutes,
        } => {
            let invite = client
                .create_invite(role.as_deref(), session, minutes)
                .await?;
            emit_srv(ServerEvent::InviteCreated(invite));
        }
        BackendCommand::CancelInvite { code } => {
            client.cancel_invite(&code).await?;
        }
        BackendCommand::ListUsers => {
            let users = client.list_users().await?;
            emit_srv(ServerEvent::Users(users));
        }
        BackendCommand::UpdateUser { user_id, patch } => {
            let users = client.update_user(&user_id, patch).await?;
            emit_srv(ServerEvent::Users(users));
        }
        BackendCommand::RemoveUser { user_id } => {
            client.remove_user(&user_id).await?;
            let users = client.list_users().await?;
            emit_srv(ServerEvent::Users(users));
        }
        BackendCommand::LoadDesktopTheme => {
            let resp = client.get_desktop_theme().await?;
            emit_srv(ServerEvent::DesktopThemeLoaded(resp.theme));
        }
        other => unreachable!("cmd_settings got a command of another area: {other:?}"),
    }
    Ok(())
}
