use std::sync::{Arc, Mutex};

use pp_protocol::{PocketClient, ServerEvent};
use tokio::sync::watch;

use super::super::events_loop;

#[allow(clippy::too_many_arguments)]
pub(super) fn start_connection(
    url: String,
    token: String,
    tab_id: &str,
    sse_shutdown: &mut Option<watch::Sender<bool>>,
    active_client: &mut Option<PocketClient>,
    shared_conn_id: &Arc<Mutex<Option<String>>>,
    last_stamp: &Arc<Mutex<Option<String>>>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    if let Some(prev) = sse_shutdown.take() {
        let _ = prev.send(true);
    }
    if let Ok(mut guard) = shared_conn_id.lock() {
        *guard = None;
    }
    match PocketClient::new(&url, &token) {
        Ok(client) => {
            *active_client = Some(client.clone());
            let (sd_tx, sd_rx) = watch::channel(false);
            *sse_shutdown = Some(sd_tx);

            let emit_cb = emit_srv.clone();
            let conn_id_slot = shared_conn_id.clone();
            let stamp_slot = last_stamp.clone();
            let sse_client = client.clone();
            let tab = tab_id.to_string();
            events_loop::spawn_sse_loop(
                client,
                tab,
                sd_rx,
                emit_cb,
                conn_id_slot,
                stamp_slot,
                sse_client,
            );
        }
        Err(e) => {
            emit_srv(ServerEvent::Disconnected {
                reason: format!("Invalid server URL: {e}"),
            });
        }
    }
}
