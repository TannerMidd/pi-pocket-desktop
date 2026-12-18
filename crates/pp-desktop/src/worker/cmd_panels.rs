use std::sync::Arc;
use std::time::Duration;

use pp_protocol::{BrowserFramePoll, ConversationId, PocketClient, ServerEvent};
use pp_state::AppAction;
use tokio::sync::watch;
use tracing::warn;

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `panels` area.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::App(AppAction::LoadBrowser(id)) => {
            match client.get_browser_state(id).await {
                Ok(state) => {
                    emit_srv(ServerEvent::BrowserStateLoaded {
                        conversation_id: id,
                        state,
                    });
                    if let Ok(entries) = client.get_browser_console(id).await {
                        emit_srv(ServerEvent::BrowserConsoleLoaded {
                            conversation_id: id,
                            entries,
                        });
                    }
                    if let Ok(servers) = client.get_browser_servers(id).await {
                        emit_srv(ServerEvent::BrowserServersLoaded {
                            conversation_id: id,
                            servers,
                        });
                    }
                }
                Err(err) => {
                    warn!("LoadBrowser failed for {id}: {err}");
                    emit(BackendEvent::BrowserLoadFailed {
                        conv_id: id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::FetchFileImage { conv_id, path } => {
            let key = format!("file:{conv_id}:{path}");
            match client.fetch_session_file_bytes(conv_id, &path).await {
                Ok(bytes) => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                Err(err) => {
                    warn!("FetchFileImage failed for {key}: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::SendBrowserInput { conv_id, events } => {
            client.send_browser_input(conv_id, &events).await?;
        }
        other => unreachable!("cmd_panels got a command of another area: {other:?}"),
    }
    Ok(())
}

/// The order numbers of the three connection subscriptions: PiP, peeks, and the subagents board
/// (TR-05).
///
/// Each command runs in its own task, so an "on" can reach the server after a later "off". The
/// server drops a request whose `seq` is not above the last one that it took. The worker loop
/// takes the number here, in the order of the commands, before it starts the task.
#[derive(Debug, Default)]
pub(super) struct SubscriptionSeqs {
    pip: u64,
    peeks: u64,
    subagents: u64,
}

impl SubscriptionSeqs {
    /// The next order number of the kind of `cmd`, or `None` when `cmd` is no subscription.
    pub(super) fn next(&mut self, cmd: &BackendCommand) -> Option<u64> {
        let counter = match cmd {
            BackendCommand::App(AppAction::TogglePip(_)) => &mut self.pip,
            BackendCommand::App(AppAction::SubscribePeeks(_)) => &mut self.peeks,
            BackendCommand::SubscribeSubagents { .. } => &mut self.subagents,
            _ => return None,
        };
        *counter += 1;
        Some(*counter)
    }
}

/// Turns the live subagents board of the open connection on or off, with order number `seq`.
///
/// With no open connection it sends nothing: the next `hello` subscribes again (TR-04).
pub(super) async fn subscribe_subagents(
    client: &PocketClient,
    conn_id: Option<&str>,
    on: bool,
    seq: u64,
) -> Result<(), pp_protocol::ProtocolError> {
    if let Some(connection) = conn_id {
        client.subscribe_subagents(connection, on, seq).await?;
    }
    Ok(())
}

/// Polls live browser JPEG frames for `conv_id` until `sd_rx` turns `true`.
pub(super) fn spawn_browser_frames(
    client: PocketClient,
    conv_id: ConversationId,
    mut sd_rx: watch::Receiver<bool>,
    emit_frames: Arc<dyn Fn(BackendEvent) + Send + Sync>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut seq: u64 = 0;
        let mut backoff_ms: u64 = 400;
        loop {
            if *sd_rx.borrow() {
                break;
            }
            let fetch_res = tokio::select! {
                _ = sd_rx.changed() => break,
                res = client.fetch_browser_frame(conv_id, seq) => res,
            };
            match fetch_res {
                Ok(BrowserFramePoll::Frame(f)) => {
                    seq = f.seq;
                    backoff_ms = 400;
                    emit_frames(BackendEvent::BrowserFrame {
                        conv_id,
                        seq: f.seq,
                        width: f.width,
                        height: f.height,
                        jpeg: f.jpeg,
                    });
                }
                Ok(BrowserFramePoll::NoChange { closed: true }) => {
                    backoff_ms = 400;
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                    }
                }
                Ok(BrowserFramePoll::NoChange { closed: false }) => {
                    backoff_ms = 400;
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                }
                Err(_) => {
                    let wait = Duration::from_millis(backoff_ms);
                    backoff_ms = (backoff_ms * 2).min(5000);
                    tokio::select! {
                        _ = sd_rx.changed() => break,
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
    })
}
