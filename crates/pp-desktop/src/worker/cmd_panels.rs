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
