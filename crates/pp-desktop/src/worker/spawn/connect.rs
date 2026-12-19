use std::sync::{Arc, Mutex};
use std::time::Duration;

use pp_protocol::{ConversationId, PocketClient, ProtocolError, ServerEvent, sse::SseLink};
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::warn;

use super::super::events_loop;
use super::start_guard::ServerStops;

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

/// The token for a Connect that the person submits (SD-01).
///
/// The key field of the Connect dialog is empty for a server that the app found by itself
/// (`config.json` or a remembered `connection.json`): the app never shows that token. An empty key
/// to the origin of the open connection or the remembered server keeps that token, so a Connect
/// to the same server does not send no key and break a working connection. A key that the person
/// typed always wins.
pub(super) fn token_for_connect(
    url: &str,
    token: String,
    active: Option<&PocketClient>,
    saved: Option<&pp_state::SavedConnection>,
) -> String {
    if !token.trim().is_empty() {
        return token;
    }
    let origin = pp_state::normalize_origin(url);
    if let Some(client) = active
        && origin.is_some()
        && origin == pp_state::normalize_origin(client.base_url())
    {
        return client.token().to_string();
    }
    if let Some(saved) = saved
        && !saved.token.is_empty()
        && origin.is_some()
        && origin == pp_state::normalize_origin(&saved.url)
    {
        return saved.token.clone();
    }
    token
}

/// How long the probe of a new address waits for its answer (SF-01).
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Asks `url` with `token` who the person is (`GET /api/me`: the answer that the `hello` of a
/// new connection gives), before the worker leaves a working connection (SF-01). One request, no
/// retry. `Ok` holds the id of the person that the key names. `Err` holds the reason, in words
/// that `pp_state::readable_connection_error` keeps.
pub(super) async fn probe_server(url: &str, token: &str) -> Result<Option<String>, String> {
    let client = PocketClient::new(url, token).map_err(|e| format!("Invalid server URL: {e}"))?;
    match tokio::time::timeout(PROBE_TIMEOUT, client.me()).await {
        Err(_) => Err(pp_state::REQUEST_TIMED_OUT.to_string()),
        Ok(Ok(hello)) => Ok(Some(hello.user.id)),
        Ok(Err(ProtocolError::Api {
            status: 401 | 403, ..
        })) => Err(pp_protocol::sse::AUTH_REFUSED_REASON.to_string()),
        Ok(Err(ProtocolError::Api { status, .. })) => {
            Err(format!("Request failed (HTTP {status})"))
        }
        Ok(Err(err)) => Err(super::super::user_facing_error(&err)),
    }
}

/// The answer of one probe, with the number of its try.
#[derive(Debug)]
pub(super) struct ProbeOutcome {
    number: u64,
    result: Result<Option<String>, String>,
}

/// What the worker does when a probe answers.
#[derive(PartialEq, Eq)]
pub(super) enum ConnectStep {
    /// The new address answered and took the key: switch to it now. `person` is the id that
    /// the key names.
    Switch {
        url: String,
        token: String,
        person: Option<String>,
    },
    /// The new address did not answer or refused the key. The working connection stays.
    Failed {
        url: String,
        token: String,
        reason: String,
    },
}

/// The key never shows in a log or a panic text (X-224).
impl std::fmt::Debug for ConnectStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Switch { url, person, .. } => f
                .debug_struct("Switch")
                .field("url", url)
                .field("token", &crate::worker::HiddenToken(String::new()))
                .field("person", person)
                .finish(),
            Self::Failed { url, reason, .. } => f
                .debug_struct("Failed")
                .field("url", url)
                .field("token", &crate::worker::HiddenToken(String::new()))
                .field("reason", reason)
                .finish(),
        }
    }
}

/// A probe under way.
struct PendingTry {
    number: u64,
    url: String,
    token: String,
    task: tokio::task::JoinHandle<()>,
}

/// The Connect tries that keep a working connection (SF-01).
///
/// The worker keeps one event stream. A Connect while that stream works does not end it: the
/// worker first sends one probe ([`probe_server`]) to the new address. Only an answer switches
/// (the worker then runs the normal connect). A failure leaves the working connection as it is,
/// and nothing tries the new address again. A newer try, a cancel (the person closed the
/// dialog), or another server choice ends the try: its answer is then dropped.
#[derive(Default)]
pub(super) struct ConnectAttempts {
    number: u64,
    pending: Option<PendingTry>,
}

impl ConnectAttempts {
    /// Starts a try of `url` with `token`; it ends the try before it. The answer comes on `tx`.
    pub(super) fn try_connect(
        &mut self,
        url: String,
        token: String,
        tx: tokio_mpsc::UnboundedSender<ProbeOutcome>,
    ) {
        self.cancel();
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        let (probe_url, probe_token) = (url.clone(), token.clone());
        let task = tokio::spawn(async move {
            let result = probe_server(&probe_url, &probe_token).await;
            let _ = tx.send(ProbeOutcome { number, result });
        });
        self.pending = Some(PendingTry {
            number,
            url,
            token,
            task,
        });
    }

    /// Ends the try under way. Returns `true` when there was one.
    pub(super) fn cancel(&mut self) -> bool {
        match self.pending.take() {
            Some(pending) => {
                pending.task.abort();
                true
            }
            None => false,
        }
    }

    /// `true` while a try waits for its answer.
    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// What to do with `outcome`, or `None` when its try ended before (stale or cancelled).
    pub(super) fn finish(&mut self, outcome: ProbeOutcome) -> Option<ConnectStep> {
        let pending = self.pending.take_if(|p| p.number == outcome.number)?;
        Some(match outcome.result {
            Ok(person) => ConnectStep::Switch {
                url: pending.url,
                token: pending.token,
                person,
            },
            Err(reason) => ConnectStep::Failed {
                url: pending.url,
                token: pending.token,
                reason,
            },
        })
    }
}

/// `true` when a switch to `url` with `token` names another person than the open connection,
/// so the first connection must not name the session of the person before (X-132). `person` is
/// the id that the probe got for the key; without it, another key on the same server counts as
/// another person. Another server resets the link anyway (`ConnectionScope::begin`).
pub(super) fn switch_names_other_person(
    url: &str,
    token: &str,
    person: Option<&str>,
    active: Option<&PocketClient>,
    last_person: Option<&str>,
) -> bool {
    let Some(active) = active else {
        return false;
    };
    if pp_state::normalize_server_url(url) != pp_state::normalize_server_url(active.base_url()) {
        return false;
    }
    match (person, last_person) {
        (Some(new), Some(old)) => new != old,
        _ => token != active.token(),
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

/// Runs `Resync` for the worker loop (ST-08, web `view-merge.js` `mergeLive`).
///
/// A live message delta did not fit what the window has. The event loop of the current
/// connection ends its stream and connects again at once, naming the same session: the server
/// then sends a full view. The connection id of the old stream is cleared, as its stream is
/// closed. This is a reconnect inside the current connection scope (T-18): it starts no new
/// event loop and changes no command queue. With no server, there is nothing to resync.
pub(super) fn resync(connected: bool, link: &SseLink, shared_conn_id: &Arc<Mutex<Option<String>>>) {
    if !connected {
        return;
    }
    warn!("A live message update did not fit; connecting again for a full view");
    if let Ok(mut guard) = shared_conn_id.lock() {
        *guard = None;
    }
    link.reconnect();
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

    /// The number of the current choice; it starts no new one (X-161).
    pub(super) fn current(&self) -> u64 {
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

/// Keeps or stops the process of a stale start result, as `place` says (TR-18). A kept process
/// keeps its address `url` in `spawned_url` (X-207): a later Connect to that address is a
/// connection to the managed server.
pub(super) fn set_aside(
    place: StartedServer,
    child: tokio::process::Child,
    url: String,
    spawned_child: &mut Option<tokio::process::Child>,
    spawned_url: &mut Option<String>,
    stops: &ServerStops,
) {
    if place == StartedServer::Keep && spawned_child.is_none() {
        *spawned_child = Some(child);
        *spawned_url = Some(url);
    } else {
        stops.stop_child(child);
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

    /// A mock event server: it keeps each `/api/events` stream open and sends each request line.
    async fn event_server() -> (
        String,
        tokio::sync::mpsc::UnboundedReceiver<String>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 2048];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let line = String::from_utf8_lossy(&buf)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: ping\ndata: {}\n\n",
                    )
                    .await;
                open.push(sock);
                let _ = tx.send(line);
            }
        });
        (format!("http://{addr}"), rx, task)
    }

    async fn next_request(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> String {
        tokio::time::timeout(std::time::Duration::from_secs(5), requests.recv())
            .await
            .expect("an /api/events request in time")
            .expect("the mock server runs")
    }

    /// ST-08: `Resync` (the worker loop arm calls `resync`) ends the open stream of the current
    /// connection and makes a second `/api/events` request for the same session at once: the
    /// server sends a full view to a new connection. No `Reconnecting` shows, no new event loop
    /// starts, and the closed connection id is cleared.
    #[tokio::test]
    async fn t13_st08_resync_makes_a_second_events_request() {
        let (base, mut requests, server) = event_server().await;
        let link = SseLink::new(Some(7));
        let conn = Arc::new(Mutex::new(None));
        let stamp = Arc::new(Mutex::new(None));
        let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev: ServerEvent| {
                let label = match ev {
                    ServerEvent::Connected { .. } => "connected",
                    ServerEvent::Reconnecting { .. } => "reconnecting",
                    ServerEvent::Disconnected { .. } => "disconnected",
                    _ => "other",
                };
                events.lock().unwrap().push(label);
            })
        };
        let mut sse_shutdown = None;
        let mut active_client = None;
        start_connection(
            base,
            "test-token".into(),
            "tab-1",
            &mut sse_shutdown,
            &mut active_client,
            &conn,
            &stamp,
            &emit_srv,
            &link,
        );
        let first = next_request(&mut requests).await;
        *conn.lock().unwrap() = Some("conn-1".to_string());

        resync(active_client.is_some(), &link, &conn);
        let second = next_request(&mut requests).await;
        if let Some(shutdown) = sse_shutdown.take() {
            let _ = shutdown.send(true);
        }
        server.abort();

        for line in [&first, &second] {
            assert!(
                line.starts_with("GET /api/events?") && line.contains("c=7"),
                "each request names the session: {line}"
            );
        }
        assert!(requests.try_recv().is_err(), "exactly two requests");
        assert_eq!(
            *conn.lock().unwrap(),
            None,
            "the closed connection id is cleared"
        );
        let events = events.lock().unwrap().clone();
        assert!(
            !events.contains(&"reconnecting") && !events.contains(&"disconnected"),
            "a resync shows no reconnect: {events:?}"
        );
    }

    /// ST-08: with no server there is no stream to resync: nothing is asked.
    #[test]
    fn t13_st08_resync_without_a_server_asks_nothing() {
        let link = SseLink::new(Some(7));
        let conn = Arc::new(Mutex::new(Some("conn-1".to_string())));
        resync(false, &link, &conn);
        assert!(!link.take_reconnect());
        assert_eq!(conn.lock().unwrap().as_deref(), Some("conn-1"));
    }

    #[test]
    fn connfix_sd01_empty_key_to_the_open_origin_keeps_its_token() {
        let active = PocketClient::new("http://127.0.0.1:8787", "disc-tok").unwrap();
        // Same origin, other spellings: the found token stays.
        for url in [
            "http://127.0.0.1:8787",
            "HTTP://127.0.0.1:8787/",
            " http://127.0.0.1:8787 ",
        ] {
            assert_eq!(
                token_for_connect(url, String::new(), Some(&active), None),
                "disc-tok",
                "{url}"
            );
        }
        assert_eq!(
            token_for_connect("http://127.0.0.1:8787", "  ".into(), Some(&active), None),
            "disc-tok"
        );
        // A typed key wins.
        assert_eq!(
            token_for_connect("http://127.0.0.1:8787", "typed".into(), Some(&active), None),
            "typed"
        );
        // Another origin never gets the token of this one.
        assert_eq!(
            token_for_connect("http://127.0.0.1:9999", String::new(), Some(&active), None),
            ""
        );
        assert_eq!(
            token_for_connect("https://127.0.0.1:8787", String::new(), Some(&active), None),
            ""
        );
        // No open connection: nothing to keep.
        assert_eq!(
            token_for_connect("http://127.0.0.1:8787", String::new(), None, None),
            ""
        );
        // A saved server's key is used for its own origin only, never another origin.
        let saved = pp_state::SavedConnection::new("https://remote.ts.net", "saved-tok").unwrap();
        assert_eq!(
            token_for_connect(
                "https://remote.ts.net/",
                String::new(),
                Some(&active),
                Some(&saved)
            ),
            "saved-tok"
        );
        assert_eq!(
            token_for_connect(
                "https://remote.ts.net",
                "typed".into(),
                Some(&active),
                Some(&saved)
            ),
            "typed"
        );
        assert_eq!(
            token_for_connect(
                "https://other.ts.net",
                String::new(),
                Some(&active),
                Some(&saved)
            ),
            ""
        );
    }

    // ── CONN-FIX-2 ───────────────────────────────────────────────────────────────────────

    /// A mock Pi Pocket server for the probe: it answers the `me` request with a `hello` of
    /// `alice` when the key is `Bearer <key>`, else 401. It sends each request line and its
    /// `Authorization` header. With `hold`, it reads the request and never answers.
    async fn me_server(
        key: &'static str,
        hold: bool,
    ) -> (
        String,
        tokio::sync::mpsc::UnboundedReceiver<(String, Option<String>)>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 2048];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let line = head.lines().next().unwrap_or("").to_string();
                let auth = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("authorization")
                        .then(|| v.trim().to_string())
                });
                let ok = auth.as_deref() == Some(format!("Bearer {key}").as_str());
                let _ = tx.send((line, auth));
                if hold {
                    held.push(sock);
                    continue;
                }
                let (status, json) = if ok {
                    (
                        "200 OK",
                        r#"{"connection":"","user":{"id":"alice","name":"Alice","role":"owner"}}"#,
                    )
                } else {
                    ("401 Unauthorized", r#"{"error":"Unauthorized"}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), rx, task)
    }

    /// The next request that the mock server got.
    async fn next_seen(
        seen: &mut tokio::sync::mpsc::UnboundedReceiver<(String, Option<String>)>,
    ) -> (String, Option<String>) {
        tokio::time::timeout(std::time::Duration::from_secs(20), seen.recv())
            .await
            .expect("the probe reached the server")
            .expect("the mock server runs")
    }

    async fn next_outcome(
        rx: &mut tokio_mpsc::UnboundedReceiver<ProbeOutcome>,
    ) -> Option<ProbeOutcome> {
        tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv())
            .await
            .expect("the probe ends")
    }

    /// SF-01 (1), worker side: the probe of an address where no server answers fails once with
    /// the T-09 words; nothing tries the address again and no switch comes.
    #[tokio::test]
    async fn connfix2_sf01_probe_of_an_unreachable_address_fails_once() {
        let (reserved, url) = crate::worker::tests::reserve_refused_loopback_url().await;
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut attempts = ConnectAttempts::default();
        attempts.try_connect(url.clone(), "tok".into(), tx);
        let outcome = next_outcome(&mut rx).await.expect("one answer");
        let step = attempts.finish(outcome);
        assert_eq!(
            step,
            Some(ConnectStep::Failed {
                url,
                token: "tok".into(),
                reason: pp_state::CANNOT_REACH_SERVER.into()
            }),
            "SF-01: an unreachable address must not switch"
        );
        assert!(!attempts.is_pending());
        assert!(
            next_outcome(&mut rx).await.is_none(),
            "SF-01: one request, no retry"
        );
        drop(reserved);
    }

    /// SF-01 (2), worker side: a server that answers with the key gives a switch, with the key
    /// and the person that the key names. The probe sends the key.
    #[tokio::test]
    async fn connfix2_sf01_probe_of_a_reachable_server_switches_with_its_key() {
        let (url, mut seen, server) = me_server("tok-b", false).await;
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut attempts = ConnectAttempts::default();
        attempts.try_connect(url.clone(), "tok-b".into(), tx);
        let outcome = next_outcome(&mut rx).await.expect("one answer");
        assert_eq!(
            attempts.finish(outcome),
            Some(ConnectStep::Switch {
                url,
                token: "tok-b".into(),
                person: Some("alice".into()),
            })
        );
        let (line, auth) = next_seen(&mut seen).await;
        server.abort();
        assert!(line.starts_with("GET ") && line.contains("/me "), "{line}");
        assert_eq!(auth.as_deref(), Some("Bearer tok-b"));
    }

    /// SF-01: a server that refuses the key gives the T-09 words of a refused key, no switch.
    #[tokio::test]
    async fn connfix2_sf01_probe_with_a_refused_key_does_not_switch() {
        let (url, _seen, server) = me_server("right", false).await;
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut attempts = ConnectAttempts::default();
        attempts.try_connect(url.clone(), "wrong".into(), tx);
        let outcome = next_outcome(&mut rx).await.expect("one answer");
        server.abort();
        assert_eq!(
            attempts.finish(outcome),
            Some(ConnectStep::Failed {
                url,
                token: "wrong".into(),
                reason: pp_protocol::sse::AUTH_REFUSED_REASON.into()
            })
        );
    }

    /// SF-01 (3), worker side: the person closes the dialog while the probe waits. The try ends:
    /// its task stops, and no answer and no switch come.
    #[tokio::test]
    async fn connfix2_sf01_cancel_ends_the_waiting_try() {
        let (url, mut seen, server) = me_server("tok", true).await;
        let (tx, mut rx) = tokio_mpsc::unbounded_channel();
        let mut attempts = ConnectAttempts::default();
        attempts.try_connect(url, "tok".into(), tx);
        next_seen(&mut seen).await;
        assert!(attempts.is_pending());

        assert!(attempts.cancel(), "a try was under way");
        assert!(!attempts.is_pending());
        assert!(
            next_outcome(&mut rx).await.is_none(),
            "SF-01: a cancelled try sends no answer (its task ended)"
        );
        assert!(!attempts.cancel(), "nothing is left to cancel");
        server.abort();
    }

    /// SF-01: a newer try ends the older one. An answer of the older try that was on its way
    /// is dropped; the answer of the newer one counts.
    #[tokio::test]
    async fn connfix2_sf01_answer_of_an_older_try_is_dropped() {
        let (url, mut seen, server) = me_server("tok", true).await;
        let (tx, _rx) = tokio_mpsc::unbounded_channel();
        let mut attempts = ConnectAttempts::default();
        attempts.try_connect(url.clone(), "old".into(), tx.clone());
        next_seen(&mut seen).await;
        let first = attempts.number;
        attempts.try_connect(url.clone(), "new".into(), tx);
        let second = attempts.number;
        server.abort();

        assert_eq!(
            attempts.finish(ProbeOutcome {
                number: first,
                result: Ok(Some("alice".into())),
            }),
            None,
            "the older try ended"
        );
        assert!(attempts.is_pending(), "the newer try still waits");
        assert_eq!(
            attempts.finish(ProbeOutcome {
                number: second,
                result: Ok(Some("alice".into())),
            }),
            Some(ConnectStep::Switch {
                url,
                token: "new".into(),
                person: Some("alice".into()),
            })
        );
    }

    /// SF-02 (5), worker side: the found key that the window gives for an empty key field reaches
    /// the server, and the server takes it: no 401. With no key, the server refuses.
    #[tokio::test]
    async fn connfix2_sf02_probe_carries_the_found_key() {
        let (url, mut seen, server) = me_server("disc-tok", false).await;
        assert_eq!(probe_server(&url, "disc-tok").await, Ok(Some("alice".into())));
        let (_, auth) = next_seen(&mut seen).await;
        assert_eq!(auth.as_deref(), Some("Bearer disc-tok"));
        assert_eq!(
            probe_server(&url, "").await,
            Err(pp_protocol::sse::AUTH_REFUSED_REASON.to_string()),
            "without the found key the server refuses (the SF-02 defect)"
        );
        server.abort();
    }

    /// X-132: a switch to the same server with the key of another person names no session of the
    /// person before. The same person (or a probe that names them) keeps the session.
    #[test]
    fn connfix2_x132_another_person_on_the_same_server_starts_with_no_session() {
        let active = PocketClient::new("http://127.0.0.1:4001", "key-ada").unwrap();
        let url = "http://127.0.0.1:4001/";
        // The probe names another person.
        assert!(switch_names_other_person(
            url,
            "key-bob",
            Some("bob"),
            Some(&active),
            Some("ada")
        ));
        // The probe names the same person with another key.
        assert!(!switch_names_other_person(
            url,
            "key-ada-2",
            Some("ada"),
            Some(&active),
            Some("ada")
        ));
        // No probe (no working connection): another key counts as another person.
        assert!(switch_names_other_person(
            url,
            "key-bob",
            None,
            Some(&active),
            Some("ada")
        ));
        assert!(!switch_names_other_person(
            url,
            "key-ada",
            None,
            Some(&active),
            None
        ));
        // Another server: the scope resets the link anyway.
        assert!(!switch_names_other_person(
            "http://127.0.0.1:4002",
            "key-bob",
            None,
            Some(&active),
            Some("ada")
        ));
        assert!(!switch_names_other_person(url, "key-bob", None, None, None));
    }
}
