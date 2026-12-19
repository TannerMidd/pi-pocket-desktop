//! Long-poll transport (`GET /api/poll`): the same events as SSE, for connections that hold
//! event streams back (a tunnel). Each answer carries every event after the last acknowledged
//! `seq`, so a lost answer is sent again, and a duplicate is skipped.

use std::time::Duration;

use reqwest::header::{ACCEPT, CACHE_CONTROL};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::client::PocketClient;
use crate::sse::{
    AUTH_REFUSED_REASON, SSE_PROTOCOL_VERSION, SseErrorKind, SseLink, backoff_delay,
    classify_reqwest_error, parse_sse_event,
};
use crate::types::ServerEvent;

/// How long the server holds a poll with nothing to say, until an answer names its own.
pub const POLL_HOLD_MS: u64 = 25_000;

/// A first poll waits for its session's first view to be built, which can take long on a large session.
const FIRST_POLL_MS: u64 = 60_000;

/// One event in a poll answer.
#[derive(Debug, Clone, Deserialize)]
pub struct PollEvent {
    pub seq: u64,
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

/// The answer of one `GET /api/poll`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PollResponse {
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub hold: u64,
    #[serde(default)]
    pub events: Vec<PollEvent>,
}

fn is_shutdown(shutdown: &watch::Receiver<bool>) -> bool {
    *shutdown.borrow()
}

/// A poll that hears nothing past its hold, and a margin for a slow link, hangs on a half-open connection.
fn poll_stall_ms(hold_ms: u64) -> u64 {
    hold_ms.saturating_mul(3) / 2 + 2000
}

enum PollEnd {
    AuthRefused,
    Dropped(String),
}

async fn send_poll(request: reqwest::RequestBuilder) -> Result<PollResponse, PollEnd> {
    let response = request.send().await.map_err(|err| {
        let kind = classify_reqwest_error(&err);
        PollEnd::Dropped(kind.reason().to_string())
    })?;
    let status = response.status();

    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(PollEnd::AuthRefused);
    }

    if !status.is_success() {
        return Err(PollEnd::Dropped(format!("HTTP {}", status.as_u16())));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|_| PollEnd::Dropped(SseErrorKind::Stream.reason().to_string()))?;

    if bytes.len() > crate::client::MAX_JSON_BODY_BYTES {
        return Err(PollEnd::Dropped(SseErrorKind::Stream.reason().to_string()));
    }

    serde_json::from_slice(&bytes)
        .map_err(|_| PollEnd::Dropped(SseErrorKind::Stream.reason().to_string()))
}

/// Asks the server to forget the poll session (best effort, as the web app's `close=1`).
fn close_session(client: PocketClient, session: String) {
    tokio::spawn(async move {
        if let Ok(url) = client.build_url(
            "/api/poll",
            &[("session", session.as_str()), ("close", "1")],
        ) {
            let _ = client
                .http()
                .get(url)
                .headers(client.auth_headers(true, false))
                .send()
                .await;
        }
    });
}

/// Long-polls `/api/poll` with the same events and reconnect rules as [`crate::sse::run_linked_sse_loop`]:
/// `hello` and `c=<id>` name the session of `link`, the first poll carries its `have` cursor when
/// resuming, each answer's events go to `on_event` once in `seq` order, a dropped answer reconnects
/// with exponential backoff (500ms..10s), a 401/403 stops, and `shutdown` ends the loop.
pub async fn run_linked_poll_loop(
    client: PocketClient,
    tab_id: String,
    link: SseLink,
    mut shutdown: watch::Receiver<bool>,
    on_event: impl Fn(ServerEvent) + Send + Sync + 'static,
) {
    let mut attempt: u32 = 0;
    let mut session: Option<String> = None;
    let mut ack: u64 = 0;
    let mut hold_ms = POLL_HOLD_MS;

    loop {
        if is_shutdown(&shutdown) {
            if let Some(id) = session.take() {
                close_session(client.clone(), id);
            }

            return;
        }

        link.take_reconnect();
        let wanted = link.wanted();
        let conv_str = wanted.map(|id| id.to_string());
        let first = session.is_none();
        let mut query: Vec<(&str, String)> = vec![
            ("tab", tab_id.clone()),
            ("p", SSE_PROTOCOL_VERSION.to_string()),
            ("embedder", "notify".to_string()),
        ];

        if let Some(ref c) = conv_str {
            query.push(("c", c.clone()));
        }

        if first {
            let sent_have = wanted.and_then(|id| link.have_for(id));
            let have_str = sent_have.as_ref().and_then(|have| have.to_query_value());
            link.record_sent_have(if have_str.is_some() { sent_have } else { None });

            if let Some(ref have) = have_str {
                query.push(("have", have.clone()));
            }
        }

        if let Some(ref id) = session {
            query.push(("session", id.clone()));
            query.push(("ack", ack.to_string()));
        }

        let pairs: Vec<(&str, &str)> = query
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        let url = match client.build_url("/api/poll", &pairs) {
            Ok(url) => url,
            Err(_) => {
                on_event(ServerEvent::Disconnected {
                    reason: "Invalid server URL".to_string(),
                });
                return;
            }
        };

        let request = client
            .http()
            .get(url)
            .headers(client.auth_headers(true, false))
            .header(ACCEPT, "application/json")
            .header(CACHE_CONTROL, "no-cache");
        let factor = 1u64 << attempt.min(4);
        let timeout_ms = if first {
            FIRST_POLL_MS.saturating_mul(factor)
        } else {
            poll_stall_ms(hold_ms).saturating_mul(factor)
        };

        let outcome = tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    if let Some(id) = session.take() {
                        close_session(client.clone(), id);
                    }

                    return;
                }
                continue;
            }
            () = link.wait_wake() => continue,
            res = tokio::time::timeout(Duration::from_millis(timeout_ms), send_poll(request)) => res,
        };

        let reason = match outcome {
            Ok(Ok(response)) => {
                attempt = 0;

                if response.hold > 0 {
                    hold_ms = response.hold;
                }

                if !response.session.is_empty()
                    && session.as_deref() != Some(response.session.as_str())
                {
                    session = Some(response.session);
                    ack = 0;
                }

                on_event(ServerEvent::Connected {
                    url: client.base_url().to_string(),
                });

                let mut reconnect_now = false;

                for item in response.events {
                    if item.seq <= ack {
                        continue;
                    }

                    ack = item.seq;
                    let text = serde_json::to_string(&item.data).unwrap_or_default();

                    if let Some(event) = parse_sse_event(&item.event, &text) {
                        match &event {
                            ServerEvent::Missing(missing) => {
                                link.forget(missing.conversation_id);
                            }
                            ServerEvent::Hello(hello) => {
                                link.greet(&hello.user.id);
                            }
                            _ => {}
                        }

                        on_event(event);

                        if link.take_reconnect() {
                            reconnect_now = true;
                            break;
                        }
                    }
                }

                if reconnect_now {
                    continue;
                }

                if is_shutdown(&shutdown) {
                    if let Some(id) = session.take() {
                        close_session(client.clone(), id);
                    }

                    return;
                }

                continue;
            }
            Ok(Err(PollEnd::AuthRefused)) => {
                warn!("poll refused credentials; stopping reconnect loop");

                if !is_shutdown(&shutdown) {
                    on_event(ServerEvent::Disconnected {
                        reason: AUTH_REFUSED_REASON.to_string(),
                    });
                }

                return;
            }
            Ok(Err(PollEnd::Dropped(reason))) => reason,
            Err(_) => "stream timed out waiting for server answer".to_string(),
        };

        if is_shutdown(&shutdown) {
            if let Some(id) = session.take() {
                close_session(client.clone(), id);
            }

            return;
        }

        attempt = attempt.saturating_add(1);
        let delay = backoff_delay(attempt);
        debug!(
            attempt,
            delay_ms = delay.as_millis() as u64,
            reason = %reason,
            "poll disconnected; scheduling reconnect"
        );
        on_event(ServerEvent::Reconnecting { attempt, reason });

        tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    if let Some(id) = session.take() {
                        close_session(client.clone(), id);
                    }

                    return;
                }
            }
            () = link.wait_wake() => {}
            _ = tokio::time::sleep(delay) => {}
        }
    }
}

/// Whether a server address is on this computer (`localhost`, `127.x.x.x`, `::1`), where SSE is
/// kept and long polling is not used (the web app's rule).
pub fn is_local_address(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };

    host.eq_ignore_ascii_case("localhost")
        || host == "::1"
        || host == "[::1]"
        || (host.starts_with("127.") && host.split('.').count() == 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    const HELLO: &str = r#"{"connection":"c1","user":{"id":"u1","name":"Ada","role":"owner"},"server":{"build":"0123456789abcdef"}}"#;

    fn response(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn status_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn read_request(sock: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];

        loop {
            let n = sock.read(&mut chunk).await.unwrap_or(0);

            if n == 0 {
                break;
            }

            buf.extend_from_slice(&chunk[..n]);

            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }

        String::from_utf8_lossy(&buf)
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    }

    fn folder_favorites(events: &Arc<Mutex<Vec<Vec<String>>>>, event: &ServerEvent) {
        if let ServerEvent::FolderFavorites(items) = event {
            events.lock().unwrap().push(items.clone());
        }
    }

    #[tokio::test]
    async fn poll_delivers_events_keeps_cursor_across_reconnect_and_skips_duplicates() {
        let bodies = [
            response(&format!(
                r#"{{"session":"s1","hold":25000,"events":[{{"seq":1,"event":"hello","data":{HELLO}}},{{"seq":2,"event":"folder-favorites","data":["/one"]}}]}}"#
            )),
            status_response("502 Bad Gateway", r#"{"error":"tunnel"}"#),
            response(
                r#"{"session":"s1","hold":25000,"events":[{"seq":2,"event":"folder-favorites","data":["/dup"]},{"seq":3,"event":"folder-favorites","data":["/two"]}]}"#,
            ),
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let requests_srv = requests.clone();

        let server = tokio::spawn(async move {
            let mut index = 0usize;

            while let Ok((mut sock, _)) = listener.accept().await {
                let line = read_request(&mut sock).await;

                let reply = if line.contains("close=1") {
                    response(r#"{"ok":true}"#)
                } else {
                    requests_srv.lock().unwrap().push(line);
                    let body = bodies.get(index).cloned().unwrap_or_else(|| {
                        response(r#"{"session":"s1","hold":25000,"events":[]}"#)
                    });
                    index += 1;
                    body
                };
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let client = PocketClient::new(format!("http://{addr}"), "test-tok").unwrap();
        let link = SseLink::new(Some(7));
        let (sd_tx, sd_rx) = watch::channel(false);
        let done = Arc::new(Notify::new());
        let done_cb = done.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_cb = events.clone();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished_cb = finished.clone();

        run_linked_poll_loop(client, "tab-poll".to_string(), link, sd_rx, move |event| {
            folder_favorites(&events_cb, &event);

            if let ServerEvent::FolderFavorites(ref items) = event
                && items.iter().any(|item| item == "/two")
            {
                finished_cb.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = sd_tx.send(true);
                done_cb.notify_one();
            }
        })
        .await;
        server.abort();

        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            events.lock().unwrap().clone(),
            vec![vec!["/one".to_string()], vec!["/two".to_string()]],
            "the wrong cursor must replay only events after ack, and skip duplicates"
        );
        let lines = requests.lock().unwrap().clone();
        assert!(lines.len() >= 3, "expected 3 polls, got {lines:?}");
        assert!(
            lines[0].starts_with("GET /api/poll?")
                && lines[0].contains("tab=tab-poll")
                && lines[0].contains("p=6")
                && lines[0].contains("embedder=notify")
                && lines[0].contains("c=7")
                && !lines[0].contains("session="),
            "first poll names the session and no poll session: {}",
            lines[0]
        );
        assert!(
            lines[1].contains("session=s1")
                && lines[1].contains("ack=2")
                && !lines[1].contains("&have="),
            "second poll acknowledges seq 2: {}",
            lines[1]
        );
        assert!(
            lines[2].contains("session=s1") && lines[2].contains("ack=2"),
            "cursor is kept across the failed poll and reconnect: {}",
            lines[2]
        );
    }

    #[tokio::test]
    async fn poll_accepts_an_empty_answer_and_keeps_the_poll_session() {
        let bodies = [
            r#"{"session":"s2","hold":50,"events":[]}"#.to_string(),
            r#"{"session":"s2","hold":50,"events":[{"seq":1,"event":"folder-favorites","data":["/x"]}]}"#
                .to_string(),
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let requests_srv = requests.clone();

        let server = tokio::spawn(async move {
            let mut index = 0usize;

            while let Ok((mut sock, _)) = listener.accept().await {
                let line = read_request(&mut sock).await;

                let reply = if line.contains("close=1") {
                    response(r#"{"ok":true}"#)
                } else {
                    requests_srv.lock().unwrap().push(line);
                    let body = bodies
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| r#"{"session":"s2","hold":50,"events":[]}"#.to_string());
                    index += 1;
                    response(&body)
                };
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let client = PocketClient::new(format!("http://{addr}"), "test-tok").unwrap();
        let link = SseLink::new(None);
        let (sd_tx, sd_rx) = watch::channel(false);
        let done = Arc::new(Notify::new());
        let done_cb = done.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_cb = events.clone();

        run_linked_poll_loop(client, "tab-empty".to_string(), link, sd_rx, move |event| {
            folder_favorites(&events_cb, &event);

            if matches!(event, ServerEvent::FolderFavorites(_)) {
                let _ = sd_tx.send(true);
                done_cb.notify_one();
            }
        })
        .await;
        server.abort();

        assert_eq!(events.lock().unwrap().clone(), vec![vec!["/x".to_string()]]);
        let lines = requests.lock().unwrap().clone();
        assert!(
            lines.len() >= 2,
            "expected a poll after the empty answer: {lines:?}"
        );
        assert!(
            lines[0].contains("tab=tab-empty") && !lines[0].contains("session="),
            "first poll has no poll session: {}",
            lines[0]
        );
        assert!(
            lines[1].contains("session=s2") && lines[1].contains("ack=0"),
            "an empty answer keeps the session and cursor: {}",
            lines[1]
        );
    }

    #[test]
    fn local_addresses_are_never_switched_to_polling() {
        assert!(is_local_address("http://localhost:8787"));
        assert!(is_local_address("http://127.0.0.1:8787"));
        assert!(is_local_address("http://127.1.2.3"));
        assert!(is_local_address("http://[::1]:8787"));
        assert!(!is_local_address("https://notes.example.com"));
        assert!(!is_local_address("http://10.0.0.5:8787"));
        assert!(!is_local_address("not a url"));
    }
}
