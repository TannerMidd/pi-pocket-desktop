use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{ConversationId, PocketClient, ServerEvent};
use serde_json::Value;
use tokio::sync::watch;
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `agy` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadAgyRuns { conv_id } => match client.get_agy_runs(conv_id).await {
            Ok(resp) => {
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: resp.eligible,
                    runs: resp.runs,
                    error: None,
                });
            }
            Err(pp_protocol::ProtocolError::Api { status: 404, .. }) => {
                // PiP boards and subagents are not ordinary sessions: mark ineligible quietly.
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: false,
                    runs: Vec::new(),
                    error: None,
                });
            }
            Err(err) => {
                warn!("LoadAgyRuns failed for {conv_id}: {err}");
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: true,
                    runs: Vec::new(),
                    error: Some(user_facing_error(&err)),
                });
            }
        },
        BackendCommand::LoadAgySteps {
            conv_id,
            run_id,
            since,
            r#gen,
            tail,
        } => {
            let steps = client
                .get_agy_steps(conv_id, &run_id, since, &r#gen, tail)
                .await?;
            emit(BackendEvent::AgyStepsLoaded {
                conv_id,
                run_id,
                steps,
            });
        }
        BackendCommand::LoadAgyDiff {
            conv_id,
            run_id,
            path,
        } => {
            let diff = client.get_agy_diff(conv_id, &run_id, &path).await?;
            emit(BackendEvent::AgyDiffLoaded {
                conv_id,
                run_id,
                path,
                diff,
            });
        }
        BackendCommand::LoadAgyRawOutput { conv_id, run_id } => {
            let resp = client
                .get_background_output(conv_id, &run_id, None, Some(20_000))
                .await?;
            emit(BackendEvent::AgyRawOutputLoaded {
                conv_id,
                run_id,
                output: resp.text,
            });
        }
        BackendCommand::LoadAgyCatalogs { refresh } => {
            let (models, agents) = tokio::join!(
                client.get_agy_models(refresh),
                client.get_agy_agents(refresh)
            );
            match (models, agents) {
                (Ok(models), Ok(agents)) => {
                    emit(BackendEvent::AgyCatalogsLoaded { models, agents });
                }
                (Err(err), _) | (_, Err(err)) => {
                    warn!("LoadAgyCatalogs failed: {err}");
                    emit(BackendEvent::AgyCatalogsFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::StopAgyRun { conv_id, run_id } => {
            let _ = client.stop_agy_run(conv_id, &run_id).await?;
            if let Ok(resp) = client.get_agy_runs(conv_id).await {
                emit_srv(ServerEvent::AgyRunsLoaded {
                    conversation_id: conv_id,
                    runs: resp.runs,
                });
            }
        }
        BackendCommand::SteerAgyRun {
            conv_id,
            run_id,
            message,
        } => {
            client.steer_agy_run(conv_id, &run_id, &message).await?;
        }
        other => unreachable!("cmd_agy got a command of another area: {other:?}"),
    }
    Ok(())
}

/// Polls the steps of Antigravity run `run_id` until `sd_rx` turns `true` or the run ends.
pub(super) fn spawn_agy_polling(
    client: PocketClient,
    conv_id: ConversationId,
    run_id: String,
    mut sd_rx: watch::Receiver<bool>,
    emit_agy: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut since: u64 = 0;
        let mut gen_id = String::new();
        loop {
            if *sd_rx.borrow() {
                break;
            }
            let fetch_res = tokio::select! {
                _ = sd_rx.changed() => break,
                res = client.get_agy_steps(conv_id, &run_id, since, &gen_id, 300) => res,
            };
            match fetch_res {
                Ok(steps) => {
                    let more = steps.more;
                    let run_status = steps
                        .run
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let live = matches!(
                        run_status,
                        "running" | "starting"
                    );
                    gen_id = steps.r#gen.clone();
                    since = if more { 0 } else { steps.rev };
                    emit_agy(BackendEvent::AgyStepsLoaded {
                        conv_id,
                        run_id: run_id.clone(),
                        steps,
                    });
                    if more {
                        tokio::select! {
                            _ = sd_rx.changed() => break,
                            _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                        }
                    } else if !live {
                        break;
                    } else {
                        tokio::select! {
                            _ = sd_rx.changed() => break,
                            _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                        }
                    }
                }
                Err(pp_protocol::ProtocolError::Api {
                    status: 401 | 403 | 404,
                    ..
                }) => {
                    break;
                }
                Err(_) => {
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(3000)) => {}
                    }
                }
            }
        }
    })
}
