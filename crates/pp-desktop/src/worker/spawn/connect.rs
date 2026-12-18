use std::sync::{Arc, Mutex};

use pp_protocol::{ConversationId, PocketClient, ServerEvent, sse::SseLink};
use tokio::sync::watch;
use tracing::warn;

use super::super::events_loop;
use super::launcher::shutdown_managed_child;

/// Opens a new event stream to `url` and stops the one before it.
///
/// The new stream names the session of `link` at each connect (TR-02). The worker keeps one
/// `link` for all connections, and each `SwitchSession` sets it, so it always holds the
/// session on screen: a Connect, a local start, an access switch, or a bootstrap opens it again.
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
    link: &SseLink,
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
                link.clone(),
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

/// What came of a `POST /api/switch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::worker) enum SwitchPost {
    /// The open connection shows the session now.
    Shown,
    /// There is no open connection, or the server did not take the switch (409 "This
    /// connection is not open" after a restart or a dropped stream): a new connection must name
    /// the session.
    NeedsConnection,
}

/// Asks the server to show `id` on connection `conn_id`. A failure is no error for the person:
/// as in the web app (`web/store.js` `show`), a new connection then names the session.
pub(in crate::worker) async fn post_switch(
    client: &PocketClient,
    conn_id: Option<&str>,
    id: Option<ConversationId>,
    seq: u64,
) -> SwitchPost {
    let Some(conn_id) = conn_id else {
        return SwitchPost::NeedsConnection;
    };
    match client.switch_conversation(conn_id, id, seq).await {
        Ok(()) => SwitchPost::Shown,
        Err(err) => {
            warn!("Switch on connection {conn_id} failed ({err}); connecting again");
            SwitchPost::NeedsConnection
        }
    }
}

/// Runs `SwitchSession(id)` for the worker loop (TR-02).
///
/// It sets the wanted session of `link` first, so every later connection names `id`. With an
/// open connection it posts the switch; with none (a reconnect, a restart), or when the switch
/// fails and `id` is still the wanted session, it clears the connection id and wakes the event
/// loop, which connects again at once and names `id`. With no server it only keeps `id` for the
/// next connection.
pub(super) fn switch_session(
    client: Option<PocketClient>,
    id: Option<ConversationId>,
    seq: u64,
    link: &SseLink,
    shared_conn_id: &Arc<Mutex<Option<String>>>,
) -> Option<tokio::task::JoinHandle<()>> {
    link.want(id);
    let client = client?;
    let Some(conn_id) = shared_conn_id.lock().ok().and_then(|g| g.clone()) else {
        link.reconnect();
        return None;
    };
    let link = link.clone();
    let slot = shared_conn_id.clone();
    Some(tokio::spawn(async move {
        if post_switch(&client, Some(&conn_id), id, seq).await == SwitchPost::NeedsConnection
            && link.wanted() == id
        {
            if let Ok(mut guard) = slot.lock()
                && guard.as_deref() == Some(conn_id.as_str())
            {
                *guard = None;
            }
            link.reconnect();
        }
    }))
}

/// Numbers the server choices of the person (TR-18). Each Connect, local start, and access
/// switch starts a new choice, and each start task carries the number of its choice. A task
/// result with another number comes from a choice that the person left.
#[derive(Debug, Default)]
pub(super) struct ServerChoice {
    current: u64,
}

impl ServerChoice {
    /// Starts a new choice and returns its number: from now on, every older result is stale.
    pub(super) fn next(&mut self) -> u64 {
        self.current = self.current.wrapping_add(1);
        self.current
    }

    /// What the worker does with a server that the start task of choice `number` made.
    /// `have_child`: the worker already manages a server process.
    pub(super) fn place(&self, number: u64, have_child: bool) -> StartedServer {
        if number == self.current {
            StartedServer::Connect
        } else if have_child {
            StartedServer::Stop
        } else {
            StartedServer::Keep
        }
    }
}

/// See [`ServerChoice::place`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartedServer {
    /// The result of the current choice: connect to it.
    Connect,
    /// A stale result and no managed server: keep its process (stopped when the app ends, or
    /// at the next start), but do not connect. It can be the server that the person connected
    /// to after the start (a local start that finds it running).
    Keep,
    /// A stale result and the worker already manages another server: stop this one.
    Stop,
}

/// Keeps or stops the process of a stale start result, as `place` says (TR-18).
pub(super) fn set_aside(
    place: StartedServer,
    child: tokio::process::Child,
    spawned_child: &mut Option<tokio::process::Child>,
) {
    if place == StartedServer::Keep && spawned_child.is_none() {
        *spawned_child = Some(child);
    } else {
        tokio::spawn(shutdown_managed_child(child));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A mock server that answers each `POST /api/switch` with `status` and keeps its body.
    async fn switch_server(
        status: &'static str,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let seen = bodies.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 2048];
                let body = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break String::new();
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if body.len() >= len {
                            break body.to_string();
                        }
                    }
                };
                seen.lock().unwrap().push(body);
                let json = r#"{"error":"This connection is not open"}"#;
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), bodies, task)
    }

    /// TR-02: a switch that the server refuses with 409 raises no error; the worker clears the
    /// closed connection id and asks the event loop for a new connection, which names the session.
    #[tokio::test]
    async fn t02_tr02_switch_409_asks_for_a_reconnect_and_raises_no_error() {
        let (base, bodies, server) = switch_server("409 Conflict").await;
        let client = PocketClient::new(&base, "test-token").unwrap();
        let link = SseLink::new(Some(7));
        let conn = Arc::new(Mutex::new(Some("conn-closed".to_string())));

        let task = switch_session(Some(client.clone()), Some(9), 3, &link, &conn)
            .expect("an open connection id posts the switch");
        task.await.unwrap();
        server.abort();

        let bodies = bodies.lock().unwrap().clone();
        assert_eq!(bodies.len(), 1, "one switch is posted: {bodies:?}");
        assert!(
            bodies[0].contains(r#""connection":"conn-closed""#),
            "{}",
            bodies[0]
        );
        assert!(bodies[0].contains(r#""c":9"#), "{}", bodies[0]);
        assert_eq!(
            link.wanted(),
            Some(9),
            "the next connection names session 9"
        );
        assert_eq!(
            *conn.lock().unwrap(),
            None,
            "the closed connection id is cleared"
        );
        assert!(link.take_reconnect(), "a reconnect is asked");

        // The arm of `execute_command` shares `post_switch`: there is nothing to raise.
        let (base, _bodies, server) = switch_server("409 Conflict").await;
        let client = PocketClient::new(&base, "test-token").unwrap();
        assert_eq!(
            post_switch(&client, Some("conn-closed"), Some(9), 4).await,
            SwitchPost::NeedsConnection
        );
        server.abort();
    }

    /// TR-02: a switch during a reconnect (no connection id) posts nothing and asks for a new
    /// connection at once; with no server, the session is kept for the next connection.
    #[tokio::test]
    async fn t02_tr02_switch_during_a_reconnect_is_not_lost() {
        let link = SseLink::new(Some(7));
        let conn = Arc::new(Mutex::new(None));
        let client = PocketClient::new("http://127.0.0.1:9", "test-token").unwrap();

        assert!(switch_session(Some(client), Some(9), 1, &link, &conn).is_none());
        assert_eq!(link.wanted(), Some(9));
        assert!(link.take_reconnect(), "a reconnect is asked");

        assert!(switch_session(None, Some(11), 2, &link, &conn).is_none());
        assert_eq!(link.wanted(), Some(11));
        assert!(!link.take_reconnect(), "no server: nothing to wake");
    }

    /// TR-02: a switch that the server takes asks for no reconnect and keeps the connection id.
    #[tokio::test]
    async fn t02_tr02_switch_200_keeps_the_connection() {
        let (base, _bodies, server) = switch_server("200 OK").await;
        let client = PocketClient::new(&base, "test-token").unwrap();
        let link = SseLink::new(None);
        let conn = Arc::new(Mutex::new(Some("conn-1".to_string())));

        switch_session(Some(client), Some(9), 1, &link, &conn)
            .unwrap()
            .await
            .unwrap();
        server.abort();

        assert_eq!(link.wanted(), Some(9));
        assert_eq!(conn.lock().unwrap().as_deref(), Some("conn-1"));
        assert!(!link.take_reconnect());
    }

    /// TR-18: a bootstrap result with an old number (the person clicked Connect after the start)
    /// does not connect: no new event loop replaces the server that the person chose.
    #[test]
    fn t02_tr18_stale_start_result_does_not_connect() {
        let mut choice = ServerChoice::default();
        let bootstrap = choice.next();
        let _connect = choice.next();
        assert_eq!(choice.place(bootstrap, false), StartedServer::Keep);
        assert_eq!(choice.place(bootstrap, true), StartedServer::Stop);

        let access_switch = choice.next();
        assert_eq!(choice.place(access_switch, true), StartedServer::Connect);
        assert_eq!(choice.place(bootstrap, true), StartedServer::Stop);
    }
}
