use std::sync::Arc;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ServerEvent};
use tracing::warn;

use super::BackendCommand;

/// The notice after the team bar's "Stop jobs" (X-102).
fn stopped_jobs_words(stopped: usize) -> String {
    match stopped {
        0 => "No background jobs were running.".to_string(),
        1 => "Stopped 1 background job.".to_string(),
        n => format!("Stopped {n} background jobs."),
    }
}

/// Runs Running-Board task commands (stopping a task by kind or a worker's background jobs, and
/// reloading the board).
pub(super) async fn handle(
    client: PocketClient,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::StopTask {
            conv_id,
            kind,
            task_id,
        } => {
            match kind.as_str() {
                "pocket.shell" => client.stop_shell(conv_id, task_id).await?,
                "pocket.background" => client.stop_background(conv_id, task_id).await?,
                "pocket.extension-command" => {
                    client.stop_extension_command(conv_id, task_id).await?;
                }
                _ => client.abort(conv_id).await?,
            }
            match client.get_running_board().await {
                Ok(board) => emit_srv(ServerEvent::RunningBoardLoaded(board)),
                Err(err) => warn!("Running board reload after StopTask failed: {err}"),
            }
        }
        BackendCommand::StopWorkerBackgroundJobs { conv_id } => {
            // X-102: the list is read here, so a confirm before the board's own load still
            // knows the jobs (web `team-bar.js`: the click awaits `c/:id/background`).
            let listed = client.get_background(conv_id).await?;
            let mut stopped = 0usize;
            let mut failed = None;
            for task in listed
                .tasks
                .iter()
                .filter(|t| matches!(t.status.as_str(), "running" | "starting"))
            {
                match client.stop_background(conv_id, task.task_id).await {
                    Ok(()) => stopped += 1,
                    Err(err) => {
                        warn!("Stopping background job {} failed: {err}", task.task_id);
                        failed.get_or_insert(err);
                    }
                }
            }
            if stopped > 0 || failed.is_none() {
                emit_srv(ServerEvent::Notice(NoticeEvent {
                    level: "info".into(),
                    link: None,
                    message: stopped_jobs_words(stopped),
                    server_origin: super::server_origin_of(client.base_url()),
                }));
            }
            match client.get_running_board().await {
                Ok(board) => emit_srv(ServerEvent::RunningBoardLoaded(board)),
                Err(err) => warn!("Running board reload after Stop jobs failed: {err}"),
            }
            if let Some(err) = failed {
                return Err(err);
            }
        }
        other => unreachable!("cmd_tasks got a command of another area: {other:?}"),
    }
    Ok(())
}
