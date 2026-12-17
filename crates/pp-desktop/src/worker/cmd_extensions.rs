use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::{BackendCommand, BackendEvent, parse_session_tags_map, user_facing_error};

/// Runs the `BackendCommand`s of the `extensions` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadSessionTags => {
            let resp = client.get_session_tags().await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::UpdateSessionTags { ids, add, remove } => {
            let resp = client.update_session_tags(&ids, &add, &remove).await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::LoadAskSomeone { conv_id } => {
            match client.get_ask_someone_questions(conv_id).await {
                Ok(resp) => {
                    emit_srv(ServerEvent::AskSomeoneLoaded {
                        conversation_id: conv_id,
                        questions: resp.questions,
                    });
                }
                Err(err) => {
                    warn!("LoadAskSomeone failed for {conv_id}: {err}");
                    emit(BackendEvent::AskSomeoneFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::CreateAskSomeoneLink {
            conv_id,
            qid,
            hours,
        } => {
            let _ = client.create_ask_someone_link(conv_id, &qid, hours).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeoneLink { conv_id, qid } => {
            client.delete_ask_someone_link(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeone { conv_id, qid } => {
            client.delete_ask_someone_question(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::MarkAskSomeoneUsed { conv_id, qid } => {
            client.mark_ask_someone_used(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::LoadUpdatesStatus => {
            let status = client.get_updates_status().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::CheckUpdates => {
            let status = client.check_updates().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::ApplyUpdates { confirm_warning } => {
            let _ = client.apply_updates(confirm_warning).await?;
            if let Ok(status) = client.get_updates_status().await {
                emit_srv(ServerEvent::UpdatesStatusLoaded(status));
            }
            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: "Update started.".into(),
            }));
        }
        BackendCommand::CleanupPlan {
            ids,
            older_than_days,
        } => {
            let plan = client
                .cleanup_plan(ids.as_deref(), older_than_days)
                .await?;
            emit(BackendEvent::CleanupPlanLoaded(plan));
        }
        BackendCommand::CleanupWorktrees { ids } => {
            let _ = client.cleanup_worktrees(&ids).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupRemove { ids } => {
            let _ = client.cleanup_remove(&ids, true).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupJob => {
            let job = client.cleanup_job().await?;
            emit(BackendEvent::CleanupJobLoaded(job));
        }
        other => unreachable!("cmd_extensions got a command of another area: {other:?}"),
    }
    Ok(())
}
