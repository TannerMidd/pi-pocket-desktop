use std::sync::Arc;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the goal and PR-watch commands of the `composer.slash` lane
/// (`SetGoal`, `ClearGoal`, `WatchPr`, `UnwatchPr`; P-130, P-132).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::SetGoal {
            id,
            command,
            request_id,
        } => match client.set_goal(id, &command).await {
            Ok(()) => {
                if let Some(request_id) = request_id {
                    emit(BackendEvent::SlashCommandAccepted {
                        conv_id: id,
                        request_id,
                    });
                }
                emit_srv(ServerEvent::Notice(NoticeEvent {
                    level: "info".into(),
                    message: format!(
                        "Pi keeps going until {command} passes, checked after each answer."
                    ),
                    link: None,
                    server_origin: super::server_origin_of(client.base_url()),
                }));
                Ok(())
            }
            Err(err) => {
                if let Some(request_id) = request_id {
                    emit(BackendEvent::SlashCommandFailed {
                        conv_id: id,
                        request_id,
                        error: user_facing_error(&err),
                    });
                    Ok(())
                } else {
                    Err(err)
                }
            }
        },
        BackendCommand::ClearGoal { id } => {
            client.clear_goal(id).await?;
            Ok(())
        }
        BackendCommand::WatchPr { id, pr, request_id } => {
            match client.watch_pr(id, pr.as_deref()).await {
                Ok(started) => {
                    if let Some(request_id) = request_id {
                        emit(BackendEvent::SlashCommandAccepted {
                            conv_id: id,
                            request_id,
                        });
                    }
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        message: format!(
                            "Watching PR #{}: Pi hears when its checks fail, it has conflicts, or reviewers comment, until it is merged.",
                            started.number
                        ),
                        link: None,
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                    Ok(())
                }
                Err(err) => {
                    if let Some(request_id) = request_id {
                        emit(BackendEvent::SlashCommandFailed {
                            conv_id: id,
                            request_id,
                            error: user_facing_error(&err),
                        });
                        Ok(())
                    } else {
                        Err(err)
                    }
                }
            }
        }
        BackendCommand::UnwatchPr { id } => {
            client.unwatch_pr(id).await?;
            Ok(())
        }
        other => unreachable!("cmd_goal got a command of another area: {other:?}"),
    }
}
