use std::sync::{Arc, Mutex};

use pp_protocol::{
    PocketClient, ServerEvent,
    sse::{SseLink, run_linked_sse_loop},
};
use tokio::sync::watch;

use super::{parse_conv_id_from_value, parse_session_tags_map};

/// Runs the SSE event loop of `client`: it forwards every event to `emit_cb` and refetches
/// extension data (theme, tags, updates, Antigravity runs, ask-someone) on the events that need it.
/// Each connect names the session of `link` (TR-02). `conn_id_slot` holds the id of the open
/// connection only: a dropped stream clears it, so no switch goes to a closed connection.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_sse_loop(
    client: PocketClient,
    tab: String,
    link: SseLink,
    sd_rx: watch::Receiver<bool>,
    emit_cb: Arc<dyn Fn(ServerEvent) + Send + Sync>,
    conn_id_slot: Arc<Mutex<Option<String>>>,
    stamp_slot: Arc<Mutex<Option<String>>>,
    sse_client: PocketClient,
) {
    tokio::spawn(async move {
        run_linked_sse_loop(client, tab, link, sd_rx, move |ev| {
            match &ev {
                ServerEvent::Reconnecting { .. } | ServerEvent::Disconnected { .. } => {
                    if let Ok(mut guard) = conn_id_slot.lock() {
                        *guard = None;
                    }
                }
                ServerEvent::Hello(h) => {
                    if let Ok(mut guard) = conn_id_slot.lock() {
                        *guard = Some(h.connection.clone());
                    }
                    // Auto-load Omarchy desktop theme, session tags, and updates status on connect.
                    let c = sse_client.clone();
                    let emit_init = emit_cb.clone();
                    let stamps = stamp_slot.clone();
                    tokio::spawn(async move {
                        if let Ok(resp) = c.get_desktop_theme().await {
                            if let Ok(mut guard) = stamps.lock() {
                                *guard = resp
                                    .theme
                                    .as_ref()
                                    .map(|t| t.stamp.clone());
                            }
                            emit_init(ServerEvent::DesktopThemeLoaded(
                                resp.theme,
                            ));
                        }
                        if let Ok(tags) = c.get_session_tags().await {
                            emit_init(ServerEvent::SessionTagsLoaded(
                                parse_session_tags_map(tags.tags),
                            ));
                        }
                        if let Ok(status) = c.get_updates_status().await {
                            emit_init(ServerEvent::UpdatesStatusLoaded(status));
                        }
                    });
                }
                ServerEvent::ExtEvent(ext) => {
                    if ext.module == "session-tags" && ext.event == "changed" {
                        let c = sse_client.clone();
                        let emit_ext = emit_cb.clone();
                        tokio::spawn(async move {
                            if let Ok(tags) = c.get_session_tags().await {
                                emit_ext(ServerEvent::SessionTagsLoaded(
                                    parse_session_tags_map(tags.tags),
                                ));
                            }
                        });
                    } else if (ext.module == "antigravity"
                        || ext.module == "pocket-antigravity"
                        || ext.module.ends_with("-antigravity"))
                        && ext.event == "runs"
                        && let Some(cid) =
                            parse_conv_id_from_value(ext.data.get("session"))
                    {
                        let c = sse_client.clone();
                        let emit_ext = emit_cb.clone();
                        tokio::spawn(async move {
                            if let Ok(resp) = c.get_agy_runs(cid).await {
                                emit_ext(ServerEvent::AgyRunsLoaded {
                                    conversation_id: cid,
                                    runs: resp.runs,
                                });
                            }
                        });
                    } else if (ext.module == "ask-someone"
                        || ext.module == "pocket-ask-someone"
                        || ext.module.ends_with("-ask-someone"))
                        && let Some(cid) = parse_conv_id_from_value(
                            ext.data.get("conversation"),
                        )
                    {
                        let c = sse_client.clone();
                        let emit_ext = emit_cb.clone();
                        tokio::spawn(async move {
                            if let Ok(resp) =
                                c.get_ask_someone_questions(cid).await
                            {
                                emit_ext(ServerEvent::AskSomeoneLoaded {
                                    conversation_id: cid,
                                    questions: resp.questions,
                                });
                            }
                        });
                    }
                }
                _ => {}
            }
            emit_cb(ev);
        })
        .await;
    });
}
