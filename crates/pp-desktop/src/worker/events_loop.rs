use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use pp_protocol::{
    ConversationId, PocketClient, ServerEvent,
    sse::{SseHave, SseLink, is_entry_partial, order_fingerprint, run_linked_sse_loop},
    types::ViewPayload,
};
use tokio::sync::watch;
use tracing::warn;

use super::{parse_conv_id_from_value, parse_session_tags_map};

#[derive(Debug, Default)]
struct TrackedRoom {
    order: Vec<u64>,
    whole_entries: HashSet<u64>,
    partial_entries: HashSet<u64>,
    build: Option<String>,
}

impl TrackedRoom {
    fn loaded_from(&self) -> usize {
        let mut at = self.order.len();
        while at > 0 && self.whole_entries.contains(&self.order[at - 1]) {
            at -= 1;
        }
        at
    }

    fn is_non_empty(&self) -> bool {
        !self.order.is_empty()
            || !self.whole_entries.is_empty()
            || !self.partial_entries.is_empty()
    }

    fn have_for(&self, conv_id: ConversationId, server_build: Option<&str>) -> Option<SseHave> {
        if !self.partial_entries.is_empty() {
            return None;
        }
        let build = server_build?;
        if self.build.as_deref() != Some(build) {
            return None;
        }
        let from = self.loaded_from();
        let count = self.order.len();
        if from >= count {
            return None;
        }
        let candidate = SseHave {
            conversation_id: conv_id,
            from,
            count,
            key: order_fingerprint(&self.order),
            build: build.to_string(),
        };
        candidate.to_query_value().map(|_| candidate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResumeDecision {
    Forward,
    FallbackFullView,
}

/// Tracks kept session views across SSE frames so reconnects can send `have` (protocol 6) and
/// falls back cleanly to a full view on any mismatch (gap or unknown key).
#[derive(Debug, Default)]
struct ResumeTracker {
    user_id: Option<String>,
    server_build: Option<String>,
    rooms: HashMap<ConversationId, TrackedRoom>,
    fallback_logged: bool,
}

impl ResumeTracker {
    fn on_hello(&mut self, user_id: &str, build: Option<&str>, link: &SseLink) {
        let user_changed = self
            .user_id
            .as_deref()
            .is_some_and(|prev| prev != user_id);
        let build_changed = self.server_build.as_deref() != build;
        if user_changed || build_changed || build.is_none() {
            self.rooms.clear();
            link.clear_have();
        }
        self.user_id = Some(user_id.to_string());
        self.server_build = build.map(str::to_string);
    }

    fn on_missing(&mut self, conv_id: ConversationId, link: &SseLink) {
        self.rooms.remove(&conv_id);
        if link.have_for(conv_id).is_some() {
            link.clear_have();
        }
    }

    fn log_fallback_once(&mut self, conv_id: ConversationId, reason: &str) -> bool {
        if self.fallback_logged {
            return false;
        }
        self.fallback_logged = true;
        warn!(
            conversation_id = conv_id,
            reason,
            "SSE resume mismatch; dropping have and falling back to a full view"
        );
        true
    }

    fn on_view(&mut self, view: &ViewPayload, link: &SseLink) -> ResumeDecision {
        let conv_id = view.conversation.id;
        let sent_have = if view.full {
            link.take_sent_have()
        } else {
            None
        };

        // Validate `orderFrom` against what we hold before updating any tracked state.
        if let Some(from) = view.order_from {
            let mismatch = if view.order.is_none() {
                Some(format!("orderFrom={from} arrived without an order array"))
            } else if from > 0 {
                match self.rooms.get(&conv_id) {
                    None => Some(format!("orderFrom={from} with no kept view for session")),
                    Some(tracked) => {
                        let fits = if view.full {
                            tracked.order.len() >= from
                        } else {
                            tracked.order.len() == from
                        };
                        if !fits {
                            Some(format!(
                                "orderFrom={from} does not fit kept order length {} (full={})",
                                tracked.order.len(),
                                view.full
                            ))
                        } else if view.full
                            && tracked.build.as_deref() != self.server_build.as_deref()
                        {
                            Some("orderFrom on full view does not match server build".to_string())
                        } else if let Some(ref sent) = sent_have
                            && sent.conversation_id == conv_id
                            && (sent.count != from
                                || order_fingerprint(&tracked.order[..from]) != sent.key)
                        {
                            Some(format!(
                                "orderFrom={from} does not match sent have key/count"
                            ))
                        } else {
                            None
                        }
                    }
                }
            } else {
                None
            };

            if let Some(reason) = mismatch {
                self.rooms.remove(&conv_id);
                link.clear_have();
                self.log_fallback_once(conv_id, &reason);
                return ResumeDecision::FallbackFullView;
            }
        }

        // If we sent `have` on this connection and the server answered with a full view without
        // `orderFrom`, the server rejected the key/build and fell back to a full view: drop the
        // old tracked room, log once, and adopt the fresh full view.
        let server_fell_back = view.full
            && view.order_from.is_none()
            && sent_have
                .as_ref()
                .is_some_and(|sent| sent.conversation_id == conv_id);
        if server_fell_back {
            self.rooms.remove(&conv_id);
            link.clear_have();
            self.log_fallback_once(
                conv_id,
                "server rejected have cursor (unknown key or changed order) and sent a full view",
            );
        } else {
            self.fallback_logged = false;
        }

        let tracked = self.rooms.entry(conv_id).or_default();
        let same_room = tracked.is_non_empty();
        let nothing_new = view.full
            && same_room
            && view.order_from == Some(tracked.order.len())
            && view.order.as_ref().is_some_and(Vec::is_empty)
            && view.entries.is_empty();

        if view.full && view.order.is_none() {
            tracked.order.clear();
            tracked.whole_entries.clear();
            tracked.partial_entries.clear();
            for entry in &view.entries {
                let id = entry.id();
                if is_entry_partial(entry) {
                    tracked.partial_entries.insert(id);
                } else {
                    tracked.whole_entries.insert(id);
                }
            }
            let mut ids: Vec<u64> = tracked
                .whole_entries
                .iter()
                .chain(tracked.partial_entries.iter())
                .copied()
                .collect();
            ids.sort_unstable();
            tracked.order = ids;
            tracked.build = self.server_build.clone();
        } else if !nothing_new {
            if view.full && same_room {
                tracked.partial_entries.clear();
            }
            for entry in &view.entries {
                let id = entry.id();
                if is_entry_partial(entry) {
                    if !tracked.whole_entries.contains(&id) {
                        tracked.partial_entries.insert(id);
                    }
                } else {
                    tracked.partial_entries.remove(&id);
                    tracked.whole_entries.insert(id);
                }
            }
            if let Some(order_slice) = &view.order {
                if let Some(from) = view.order_from {
                    let start = from.min(tracked.order.len());
                    tracked.order.truncate(start);
                    tracked.order.extend_from_slice(order_slice);
                } else {
                    tracked.order.clone_from(order_slice);
                }
                let keep: HashSet<u64> = tracked.order.iter().copied().collect();
                tracked.whole_entries.retain(|id| keep.contains(id));
                tracked.partial_entries.retain(|id| keep.contains(id));
            }
            if view.full {
                tracked.build = if !same_room
                    || tracked.build == self.server_build
                    || view.order_from.is_some()
                {
                    self.server_build.clone()
                } else {
                    None
                };
            }
        }

        if link.wanted() == Some(conv_id) {
            let next_have = tracked.have_for(conv_id, self.server_build.as_deref());
            link.set_have(next_have);
        }

        ResumeDecision::Forward
    }
}

type EventCallback = Arc<dyn Fn(ServerEvent) + Send + Sync>;

/// Builds the event callback shared by both transports: keeps the resume cursor in step, tracks
/// the connection id and the server build stamp, and refreshes extension data on its events.
fn make_event_callback(
    link: SseLink,
    resume: Arc<Mutex<ResumeTracker>>,
    conn_id_slot: Arc<Mutex<Option<String>>>,
    stamp_slot: Arc<Mutex<Option<String>>>,
    sse_client: PocketClient,
    emit_cb: EventCallback,
) -> EventCallback {
    let link_for_cb = link.clone();
    Arc::new(move |ev: ServerEvent| {
            match &ev {
                ServerEvent::Reconnecting { .. } | ServerEvent::Disconnected { .. } => {
                    if let Ok(mut guard) = conn_id_slot.lock() {
                        *guard = None;
                    }
                }
                ServerEvent::Missing(m) => {
                    if let Ok(mut tracker) = resume.lock() {
                        tracker.on_missing(m.conversation_id, &link_for_cb);
                    }
                }
                ServerEvent::View(v) => {
                    let decision = match resume.lock() {
                        Ok(mut tracker) => tracker.on_view(v, &link_for_cb),
                        Err(_) => ResumeDecision::Forward,
                    };
                    if decision == ResumeDecision::FallbackFullView {
                        if let Ok(mut guard) = conn_id_slot.lock() {
                            *guard = None;
                        }
                        link_for_cb.reconnect();
                        return;
                    }
                }
                ServerEvent::Hello(h) => {
                    if let Ok(mut tracker) = resume.lock() {
                        tracker.on_hello(&h.user.id, h.server.build.as_deref(), &link_for_cb);
                    }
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
}

/// What the SSE side of a remote connection tells the transport watchdog.
enum SseStatus {
    /// The first view, the session list, or a missing session arrived: SSE works.
    Settled,
    /// The stream dropped and is backing off.
    Reconnecting,
}

/// Runs the event loop of `client`, choosing SSE or long polling (P-254). On this computer SSE is
/// always used. Away from it, SSE is used until it fails (no first batch in 6 s, or two dropped
/// streams in a row) or the link asks for polling; then `/api/poll` carries the same events and
/// the link keeps that choice for later connections to the same server.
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
        let resume = Arc::new(Mutex::new(ResumeTracker::default()));
        let handle = make_event_callback(
            link.clone(),
            resume,
            conn_id_slot.clone(),
            stamp_slot,
            sse_client,
            emit_cb,
        );
        let local = pp_protocol::poll::is_local_address(client.base_url());

        if local {
            let cb = handle;
            run_linked_sse_loop(client, tab, link, sd_rx, move |ev| cb(ev)).await;
            return;
        }

        if link.prefer_poll() {
            let cb = handle;
            pp_protocol::poll::run_linked_poll_loop(client, tab, link, sd_rx, move |ev| cb(ev))
                .await;
            return;
        }

        let (inner_tx, inner_rx) = watch::channel(false);
        let mut outer_sd = sd_rx;
        let mut forward_rx = outer_sd.clone();
        let forwarder = tokio::spawn(async move {
            loop {
                if *forward_rx.borrow() {
                    let _ = inner_tx.send(true);
                    return;
                }

                if forward_rx.changed().await.is_err() {
                    let _ = inner_tx.send(true);
                    return;
                }
            }
        });

        let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel::<SseStatus>();
        let sse_client_loop = client.clone();
        let tab_sse = tab.clone();
        let link_sse = link.clone();
        let cb_sse = handle.clone();
        let mut sse_task = tokio::spawn(async move {
            run_linked_sse_loop(
                sse_client_loop,
                tab_sse,
                link_sse,
                inner_rx,
                move |ev| {
                    match &ev {
                        ServerEvent::View(_)
                        | ServerEvent::Missing(_)
                        | ServerEvent::Sessions(_) => {
                            let _ = status_tx.send(SseStatus::Settled);
                        }
                        ServerEvent::Reconnecting { .. } => {
                            let _ = status_tx.send(SseStatus::Reconnecting);
                        }
                        _ => {}
                    }
                    cb_sse(ev);
                },
            )
            .await;
        });

        let mut settled = false;
        let mut failures: u32 = 0;
        let first_deadline = tokio::time::sleep(std::time::Duration::from_secs(6));
        tokio::pin!(first_deadline);
        loop {
            tokio::select! {
                biased;
                changed = outer_sd.changed() => {
                    if changed.is_err() || *outer_sd.borrow() {
                        sse_task.abort();
                        forwarder.abort();
                        return;
                    }
                }
                _ = &mut sse_task => {
                    forwarder.abort();
                    return;
                }
                msg = status_rx.recv() => {
                    match msg {
                        Some(SseStatus::Settled) => {
                            settled = true;
                            failures = 0;
                        }
                        Some(SseStatus::Reconnecting) => {
                            failures += 1;
                            if failures >= 2 {
                                break;
                            }
                        }
                        None => {}
                    }
                }
                _ = &mut first_deadline, if !settled => {
                    break;
                }
            }
        }

        sse_task.abort();
        let _ = sse_task.await;
        forwarder.abort();
        if let Ok(mut guard) = conn_id_slot.lock() {
            *guard = None;
        }
        link.set_prefer_poll(true);
        let cb = handle;
        pp_protocol::poll::run_linked_poll_loop(client, tab, link, outer_sd, move |ev| cb(ev))
            .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    /// P-272: On reconnect, `events_loop` sends `&have=<from>.<count>.<key>.<build>` once light
    /// (`partial`) entries have completed; if the server answers with a mismatched `orderFrom`
    /// gap, it drops `have`, logs once, and immediately reconnects without `have` for a full view.
    #[tokio::test]
    async fn b210a_p272_have_resume_mismatch_falls_back_to_full_view() {
        const BUILD: &str = "0123456789abcdef";
        let hello = format!(
            "event: hello\ndata: {{\"connection\":\"c1\",\"user\":{{\"id\":\"u1\",\"name\":\"Ada\",\"role\":\"owner\"}},\"server\":{{\"build\":\"{BUILD}\"}}}}\n\n"
        );
        // Connection 1: light first view (partial assistant) followed immediately by whole entry.
        let stream1 = format!(
            "{hello}\
event: view\ndata: {{\"full\":true,\"conversation\":{{\"id\":7,\"title\":\"S\",\"cwd\":\"/w\"}},\"order\":[1,2],\"entries\":[{{\"kind\":\"user\",\"id\":1,\"text\":\"hi\"}},{{\"kind\":\"assistant\",\"id\":2,\"partial\":true,\"blocks\":[{{\"type\":\"thinking\",\"text\":\"\",\"partial\":true}}]}}]}}\n\n\
event: view\ndata: {{\"full\":false,\"conversation\":{{\"id\":7,\"title\":\"S\",\"cwd\":\"/w\"}},\"entries\":[{{\"kind\":\"assistant\",\"id\":2,\"blocks\":[{{\"type\":\"thinking\",\"text\":\"thought\"}},{{\"type\":\"text\",\"text\":\"hello\"}}]}}]}}\n\n"
        );
        // Connection 2: client sends `have`, server replies with a gap (`orderFrom: 9` > len 2).
        let stream2 = format!(
            "{hello}\
event: view\ndata: {{\"full\":true,\"conversation\":{{\"id\":7,\"title\":\"S\",\"cwd\":\"/w\"}},\"order\":[10],\"orderFrom\":9,\"entries\":[{{\"kind\":\"user\",\"id\":10,\"text\":\"gap\"}}]}}\n\n"
        );
        // Connection 3: client dropped `have` and receives a clean full view + closing.
        let stream3 = format!(
            "{hello}\
event: view\ndata: {{\"full\":true,\"conversation\":{{\"id\":7,\"title\":\"S\",\"cwd\":\"/w\"}},\"order\":[1,2,10],\"entries\":[{{\"kind\":\"user\",\"id\":1,\"text\":\"hi\"}},{{\"kind\":\"assistant\",\"id\":2,\"blocks\":[{{\"type\":\"thinking\",\"text\":\"thought\"}},{{\"type\":\"text\",\"text\":\"hello\"}}]}},{{\"kind\":\"user\",\"id\":10,\"text\":\"after-fallback\"}}]}}\n\n\
event: closing\ndata: {{}}\n\n"
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let sse_requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let sse_requests_srv = sse_requests.clone();
        let bodies = [stream1, stream2, stream3];

        let server = tokio::spawn(async move {
            let mut idx = 0usize;
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let line = req.lines().next().unwrap_or("").to_string();
                if line.starts_with("GET /api/events") {
                    sse_requests_srv.lock().unwrap().push(line);
                    let body = bodies.get(idx).cloned().unwrap_or_default();
                    idx += 1;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    let _ = sock
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
                let _ = sock.shutdown().await;
            }
        });

        let client = PocketClient::new(format!("http://{addr}"), "test-tok").unwrap();
        let sse_client = client.clone();
        let link = SseLink::new(Some(7));
        let link_check = link.clone();
        let (sd_tx, sd_rx) = watch::channel(false);
        let done = Arc::new(Notify::new());
        let done_cb = done.clone();
        let received = Arc::new(Mutex::new(Vec::<ServerEvent>::new()));
        let received_cb = received.clone();
        let saw_partial_cleared_have = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let partial_flag = saw_partial_cleared_have.clone();

        let emit_cb: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(move |ev| {
            if let ServerEvent::View(ref v) = ev
                && v.entries.iter().any(is_entry_partial)
                && link_check.have().is_none()
            {
                partial_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            let is_closing = matches!(ev, ServerEvent::Closing);
            received_cb.lock().unwrap().push(ev);
            if is_closing {
                let _ = sd_tx.send(true);
                done_cb.notify_one();
            }
        });

        spawn_sse_loop(
            client,
            "tab-resume".to_string(),
            link,
            sd_rx,
            emit_cb,
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            sse_client,
        );

        tokio::time::timeout(Duration::from_secs(5), done.notified())
            .await
            .expect("SSE loop must recover from mismatch and receive closing");
        server.abort();

        assert!(
            saw_partial_cleared_have.load(std::sync::atomic::Ordering::SeqCst),
            "light partial first view must not publish a have cursor before whole entries arrive"
        );

        let expected_key = order_fingerprint(&[1, 2]);
        let expected_have = format!("0.2.{expected_key}.{BUILD}");
        let reqs = sse_requests.lock().unwrap().clone();
        assert_eq!(
            reqs,
            vec![
                "GET /api/events?tab=tab-resume&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                format!(
                    "GET /api/events?tab=tab-resume&p=6&embedder=notify&c=7&have={expected_have} HTTP/1.1"
                ),
                "GET /api/events?tab=tab-resume&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
            ]
        );

        // Replaying the forwarded events into AppState yields the clean full view without the gap frame.
        let mut state = pp_state::AppState::default();
        for ev in received.lock().unwrap().drain(..) {
            pp_state::apply_server_event(&mut state, ev);
        }
        assert!(!state.resync_needed);
        let room = state.rooms.get(&7).expect("room 7");
        assert_eq!(room.order, vec![1, 2, 10]);
        assert_eq!(room.entries.len(), 3);
        assert!(room.entries.values().all(|e| !is_entry_partial(e)));
    }

    /// P-272: ResumeTracker logs fallback only once across repeated mismatches, resets after a
    /// clean full view, and handles a server-rejected unknown `have` key cleanly.
    #[test]
    fn b210a_p272_unknown_key_and_log_once_fallback() {
        let mut tracker = ResumeTracker::default();
        let link = SseLink::new(Some(7));
        tracker.on_hello("u1", Some("aabbccdd11223344"), &link);

        // 1. Seed a complete view so `have` is published.
        let full_v: ViewPayload = serde_json::from_value(serde_json::json!({
            "full": true,
            "conversation": {"id": 7, "title": "S", "cwd": "/w"},
            "order": [1, 2],
            "entries": [
                {"kind": "user", "id": 1, "text": "one"},
                {"kind": "user", "id": 2, "text": "two"}
            ]
        }))
        .unwrap();
        assert_eq!(tracker.on_view(&full_v, &link), ResumeDecision::Forward);
        assert!(link.have_for(7).is_some());

        // 2. Two consecutive `orderFrom` gaps drop `have` and only log the fallback once.
        let gap_v: ViewPayload = serde_json::from_value(serde_json::json!({
            "full": false,
            "conversation": {"id": 7, "title": "S", "cwd": "/w"},
            "order": [9],
            "orderFrom": 5,
            "entries": [{"kind": "user", "id": 9, "text": "gap"}]
        }))
        .unwrap();
        assert_eq!(
            tracker.on_view(&gap_v, &link),
            ResumeDecision::FallbackFullView
        );
        assert!(link.have().is_none());
        assert!(tracker.fallback_logged);
        assert!(!tracker.log_fallback_once(7, "second consecutive mismatch"));

        // 3. Clean full view resets `fallback_logged` and publishes fresh `have`.
        assert_eq!(tracker.on_view(&full_v, &link), ResumeDecision::Forward);
        assert!(!tracker.fallback_logged);
        assert!(link.have_for(7).is_some());

        // 4. Unknown key: if a bad `have` was sent and the server replies with `full: true` and
        //    no `orderFrom`, tracker drops old state, logs once, and accepts the fresh full view.
        let bad_have = SseHave {
            conversation_id: 7,
            from: 0,
            count: 2,
            key: "unknownkey".to_string(),
            build: "aabbccdd11223344".to_string(),
        };
        link.set_have(Some(bad_have));
        // Simulate a server-rejected full view (no orderFrom).
        let compacted_v: ViewPayload = serde_json::from_value(serde_json::json!({
            "full": true,
            "conversation": {"id": 7, "title": "S", "cwd": "/w"},
            "order": [20, 21],
            "entries": [
                {"kind": "user", "id": 20, "text": "after compaction"},
                {"kind": "user", "id": 21, "text": "next"}
            ]
        }))
        .unwrap();
        assert_eq!(tracker.on_view(&compacted_v, &link), ResumeDecision::Forward);
        let new_have = link.have_for(7).expect("fresh have after full view");
        assert_eq!(new_have.key, order_fingerprint(&[20, 21]));
        assert_eq!(new_have.count, 2);
    }
}
