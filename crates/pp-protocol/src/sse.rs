use crate::client::PocketClient;
use crate::types::{
    AuthEventPayload, BrowserState, ChatEvent, ConversationId, EmbedderNotifyEvent, ExtSseEvent,
    HelloPayload, MissingEvent, ModelSummary, NotesEvent, NoticeEvent, PeekSummary, PersonSummary,
    PipStatus, PresenceEvent, ServerEvent, SessionListItem, SubagentBoardEntry, SwitchedEvent,
    UsageSnapshot, ViewPayload,
};
use futures_util::StreamExt;
use reqwest::header::{ACCEPT, CACHE_CONTROL};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::watch;
use tracing::{debug, trace, warn};

const INITIAL_BACKOFF_MS: u64 = 500;
const MAX_BACKOFF_MS: u64 = 10_000;
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub event: String,
    pub data: String,
    pub id: Option<String>,
}

/// Incremental WHATWG Server-Sent Events parser.
///
/// Handles arbitrary byte chunking (including splits across UTF-8 code points and `\r\n`),
/// multi-line `data:` concatenation, `event:`, `id:`, `retry:`, and `:` comment lines.
#[derive(Debug, Default)]
pub struct SseParser {
    line_buf: Vec<u8>,
    pending_cr: bool,
    started: bool,
    current_event: Option<String>,
    data_lines: Vec<String>,
    last_event_id: Option<String>,
    retry_ms: Option<u64>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn retry_ms(&self) -> Option<u64> {
        self.retry_ms
    }

    pub fn push_str(&mut self, chunk: &str) -> Vec<SseFrame> {
        self.push_bytes(chunk.as_bytes())
    }

    pub fn push_bytes(&mut self, mut chunk: &[u8]) -> Vec<SseFrame> {
        let mut frames = Vec::new();

        if !self.started && !chunk.is_empty() {
            self.started = true;
            if let Some(stripped) = chunk.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
                chunk = stripped;
            }
        }

        for &byte in chunk {
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    continue;
                }
            }

            match byte {
                b'\r' => {
                    self.pending_cr = true;
                    if let Some(frame) = self.flush_line() {
                        frames.push(frame);
                    }
                }
                b'\n' => {
                    if let Some(frame) = self.flush_line() {
                        frames.push(frame);
                    }
                }
                other => {
                    self.line_buf.push(other);
                }
            }
        }

        frames
    }

    fn flush_line(&mut self) -> Option<SseFrame> {
        let raw_line = std::mem::take(&mut self.line_buf);
        let line = String::from_utf8_lossy(&raw_line);

        if line.is_empty() {
            let event_name = self.current_event.take();
            if self.data_lines.is_empty() {
                return None;
            }

            let data = self.data_lines.join("\n");
            self.data_lines.clear();

            let event = event_name
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "message".to_string());

            return Some(SseFrame {
                event,
                data,
                id: self.last_event_id.clone(),
            });
        }

        // Comment line: ignored.
        if line.starts_with(':') {
            return None;
        }

        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line.as_ref(), ""),
        };

        match field {
            "event" => {
                self.current_event = Some(value.to_string());
            }
            "data" => {
                self.data_lines.push(value.to_string());
            }
            "id" => {
                if !value.contains('\0') {
                    self.last_event_id = Some(value.to_string());
                }
            }
            "retry" => {
                if let Ok(ms) = value.parse::<u64>() {
                    self.retry_ms = Some(ms);
                }
            }
            _ => {}
        }

        None
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserSsePayload {
    conversation_id: ConversationId,
    #[serde(flatten)]
    state: BrowserState,
}

/// Converts a raw SSE `(event_name, data)` pair into a typed [`ServerEvent`].
pub fn parse_sse_event(event_name: &str, data: &str) -> Option<ServerEvent> {
    match event_name {
        "ping" => None,
        "closing" => Some(ServerEvent::Closing),
        "hello" => parse_json::<HelloPayload>(event_name, data)
            .map(|payload| ServerEvent::Hello(Box::new(payload))),
        "sessions" => parse_json::<Vec<SessionListItem>>(event_name, data)
            .map(ServerEvent::Sessions),
        "switched" => parse_json::<SwitchedEvent>(event_name, data).map(ServerEvent::Switched),
        "view" => parse_json::<ViewPayload>(event_name, data)
            .map(|payload| ServerEvent::View(Box::new(payload))),
        "chat" => parse_json::<ChatEvent>(event_name, data).map(ServerEvent::Chat),
        "notes" => parse_json::<NotesEvent>(event_name, data).map(ServerEvent::Notes),
        "presence" => parse_json::<PresenceEvent>(event_name, data).map(ServerEvent::Presence),
        "peek" => parse_json::<PeekSummary>(event_name, data).map(ServerEvent::Peek),
        "users" => parse_json::<Vec<PersonSummary>>(event_name, data).map(ServerEvent::Users),
        "models" => parse_json::<Vec<ModelSummary>>(event_name, data).map(ServerEvent::Models),
        "folder-favorites" => {
            parse_json::<Vec<String>>(event_name, data).map(ServerEvent::FolderFavorites)
        }
        "seen" => parse_json::<HashMap<String, u64>>(event_name, data).map(ServerEvent::Seen),
        "usage" => parse_json::<Value>(event_name, data).map(|val| {
            let has_snapshot_shape = val
                .as_object()
                .is_some_and(|obj| obj.contains_key("providers") || obj.contains_key("at"));
            if has_snapshot_shape
                && let Ok(snap) = serde_json::from_value::<UsageSnapshot>(val.clone())
            {
                return ServerEvent::UsageSnapshotLoaded(snap);
            }
            ServerEvent::Usage(val)
        }),
        "notice" => parse_json::<NoticeEvent>(event_name, data).map(ServerEvent::Notice),
        "missing" => parse_json::<MissingEvent>(event_name, data).map(ServerEvent::Missing),
        "embedder-notify" | "desktop-notify" | "notify" => {
            parse_json::<EmbedderNotifyEvent>(event_name, data).map(ServerEvent::Notify)
        }
        "auth" => parse_json::<AuthEventPayload>(event_name, data).map(ServerEvent::AuthEvent),
        "ext" => parse_json::<ExtSseEvent>(event_name, data).map(ServerEvent::ExtEvent),
        "memory" => Some(ServerEvent::MemoryChanged),
        "pip" => parse_json::<Option<PipStatus>>(event_name, data).map(ServerEvent::PipUpdated),
        "pipview" => parse_json::<ViewPayload>(event_name, data)
            .map(|payload| ServerEvent::PipView(Box::new(payload))),
        "subagents" => parse_json::<Vec<SubagentBoardEntry>>(event_name, data)
            .map(ServerEvent::SubagentsBoardLoaded),
        "browser" => parse_json::<BrowserSsePayload>(event_name, data).map(|payload| {
            ServerEvent::BrowserStateLoaded {
                conversation_id: payload.conversation_id,
                state: payload.state,
            }
        }),
        other => {
            trace!(event = other, "Ignoring unrecognized SSE event");
            None
        }
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(event_name: &str, data: &str) -> Option<T> {
    match serde_json::from_str::<T>(data) {
        Ok(val) => Some(val),
        Err(err) => {
            warn!(event = event_name, error = %err, "Failed to parse SSE event payload");
            None
        }
    }
}

fn backoff_delay(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(5);
    let ms = INITIAL_BACKOFF_MS
        .saturating_mul(1u64 << shift)
        .min(MAX_BACKOFF_MS);
    Duration::from_millis(ms)
}

fn is_shutdown(shutdown: &watch::Receiver<bool>) -> bool {
    *shutdown.borrow()
}

/// Connects to `/api/events?tab=<tab>&p=4&embedder=notify` (plus `&c=<id>` when a conversation is
/// active), streams events via `reqwest::Response::bytes_stream()`, reconnects with exponential
/// backoff (500ms..10s) on disconnect, and exits cleanly when `shutdown` becomes `true` (or closes).
pub async fn run_sse_loop(
    client: PocketClient,
    tab_id: String,
    initial_conversation: Option<ConversationId>,
    mut shutdown: watch::Receiver<bool>,
    on_event: impl Fn(ServerEvent) + Send + Sync + 'static,
) {
    let mut attempt: u32 = 0;
    let mut active_conversation = initial_conversation;

    loop {
        if is_shutdown(&shutdown) {
            return;
        }

        let conv_str = active_conversation.map(|id| id.to_string());
        let mut query: Vec<(&str, &str)> = vec![
            ("tab", tab_id.as_str()),
            ("p", "4"),
            ("embedder", "notify"),
        ];
        if let Some(ref c) = conv_str {
            query.push(("c", c.as_str()));
        }

        let url = match client.build_url("/api/events", &query) {
            Ok(u) => u,
            Err(err) => {
                on_event(ServerEvent::Disconnected {
                    reason: err.to_string(),
                });
                return;
            }
        };

        let headers = client.auth_headers(true, false);
        let req = client
            .http()
            .get(url)
            .headers(headers)
            .header(ACCEPT, "text/event-stream")
            .header(CACHE_CONTROL, "no-cache");

        let connect_result = tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    return;
                }
                continue;
            }
            res = req.send() => res,
        };

        let disconnect_reason = match connect_result {
            Ok(resp) if resp.status().is_success() => {
                attempt = 0;
                on_event(ServerEvent::Connected {
                    url: client.base_url().to_string(),
                });

                let mut parser = SseParser::new();
                let mut stream = resp.bytes_stream();

                loop {
                    let next_chunk = tokio::select! {
                        changed = shutdown.changed() => {
                            if changed.is_err() || is_shutdown(&shutdown) {
                                return;
                            }
                            continue;
                        }
                        chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()) => chunk,
                    };

                    match next_chunk {
                        Ok(Some(Ok(bytes))) => {
                            for frame in parser.push_bytes(&bytes) {
                                if let Some(ev) = parse_sse_event(&frame.event, &frame.data) {
                                    if let ServerEvent::Switched(ref switched) = ev {
                                        active_conversation = switched.conversation_id;
                                    }
                                    on_event(ev);
                                }
                            }
                        }
                        Ok(Some(Err(err))) => {
                            break format!("stream error: {err}");
                        }
                        Ok(None) => {
                            break "stream closed by server".to_string();
                        }
                        Err(_) => {
                            break "stream timed out waiting for server ping".to_string();
                        }
                    }
                }
            }
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    format!("HTTP {status}")
                } else {
                    format!("HTTP {status}: {trimmed}")
                }
            }
            Err(err) => err.to_string(),
        };

        if is_shutdown(&shutdown) {
            return;
        }

        attempt = attempt.saturating_add(1);
        let delay = backoff_delay(attempt);
        debug!(attempt, delay_ms = delay.as_millis() as u64, reason = %disconnect_reason, "SSE disconnected; scheduling reconnect");
        on_event(ServerEvent::Reconnecting {
            attempt,
            reason: disconnect_reason,
        });

        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    return;
                }
            }
            _ = tokio::time::sleep(delay) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LiveBlockItem;

    #[test]
    fn sse_parser_handles_chunked_frames_crlf_comments_and_multiline_data() {
        let stream = concat!(
            "\u{feff}",
            ": initial comment\r\n",
            "retry: 1500\r\n\r\n",
            "event: hello\r\n",
            "id: 7\r\n",
            "data: {\"a\": 1,\r\n",
            "data: \"b\": \"café\"}\r\n",
            "\r\n",
            "data: default-event-line1\n",
            "data: default-event-line2\n\n"
        );

        // Feed 1 byte at a time to stress-test chunk boundary handling (including \r\n and UTF-8).
        let mut parser = SseParser::new();
        let mut frames = Vec::new();
        for b in stream.as_bytes() {
            frames.extend(parser.push_bytes(&[*b]));
        }

        assert_eq!(parser.retry_ms(), Some(1500));
        assert_eq!(frames.len(), 2);

        assert_eq!(frames[0].event, "hello");
        assert_eq!(frames[0].id.as_deref(), Some("7"));
        assert_eq!(frames[0].data, "{\"a\": 1,\n\"b\": \"café\"}");

        assert_eq!(frames[1].event, "message");
        assert_eq!(frames[1].id.as_deref(), Some("7"));
        assert_eq!(frames[1].data, "default-event-line1\ndefault-event-line2");
    }

    #[test]
    fn parse_sse_event_hello() {
        let json = r#"{
            "connection": "conn-123",
            "user": {"id": "u1", "name": "Tanner", "role": "owner"},
            "users": [{"id": "u1", "name": "Tanner", "role": "owner", "online": true}],
            "models": [{"provider": "anthropic", "id": "claude-sonnet-4", "name": "Sonnet 4", "contextWindow": 200000, "reasoning": true}],
            "guard": {"enabled": true, "ready": true},
            "server": {"pocketVersion": "0.36.1", "supervised": true, "worktreesEnabled": true},
            "folderFavorites": ["/home/tanner/Work"],
            "themes": [{"id": "pocket", "name": "Pocket"}]
        }"#;

        let ev = parse_sse_event("hello", json).expect("should parse hello");
        match ev {
            ServerEvent::Hello(payload) => {
                assert_eq!(payload.connection, "conn-123");
                assert_eq!(payload.user.name, "Tanner");
                assert_eq!(payload.user.role, "owner");
                assert_eq!(payload.models.len(), 1);
                assert!(payload.guard.enabled);
                assert_eq!(payload.folder_favorites, vec!["/home/tanner/Work"]);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn parse_sse_event_sessions() {
        let json = r#"[
            {
                "id": 42,
                "title": "Build pp-protocol",
                "cwd": "/mnt/games/Development/pi-pocket-rune",
                "busy": true,
                "waiting": false,
                "queued": 2
            }
        ]"#;

        let ev = parse_sse_event("sessions", json).expect("should parse sessions");
        match ev {
            ServerEvent::Sessions(list) => {
                assert_eq!(list.len(), 1);
                assert_eq!(list[0].id, 42);
                assert_eq!(list[0].display_title(), "Build pp-protocol");
                assert!(list[0].busy);
                assert_eq!(list[0].queued, Some(2));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn parse_sse_event_view_with_live_message_delta() {
        let json = r#"{
            "full": false,
            "conversation": {
                "id": 9,
                "kind": "session",
                "title": "Rune client",
                "cwd": "/tmp/proj"
            },
            "entries": [
                {"kind": "user", "id": 101, "text": "Hello Pi"}
            ],
            "order": [101],
            "live": {
                "busy": true,
                "generation": {
                    "attempt": 1,
                    "message": {
                        "keep": 1,
                        "blocks": [
                            {"type": "thinking", "from": 12, "text": "more thought", "partial": true},
                            {"type": "text", "from": 5, "text": " world"}
                        ]
                    }
                },
                "tools": [
                    {"callId": "tc1", "name": "bash", "status": "running"}
                ]
            },
            "agent": {
                "thinkingLevel": "high",
                "cwd": "/tmp/proj",
                "available": true
            },
            "stats": {"cost": 0.042, "contextTokens": 12345},
            "clients": 2,
            "viewers": ["Tanner"]
        }"#;

        let ev = parse_sse_event("view", json).expect("should parse view");
        match ev {
            ServerEvent::View(view) => {
                assert!(!view.full);
                assert_eq!(view.conversation.id, 9);
                assert_eq!(view.entries.len(), 1);
                assert!(view.live.busy);
                let generation = view.live.generation.expect("generation present");
                assert_eq!(generation.attempt, 1);
                let msg = generation.message.expect("live message delta present");
                assert_eq!(msg.keep, Some(1));
                assert_eq!(msg.blocks.len(), 2);
                match &msg.blocks[0] {
                    LiveBlockItem::Thinking {
                        from,
                        text,
                        partial,
                        ..
                    } => {
                        assert_eq!(*from, Some(12));
                        assert_eq!(text, "more thought");
                        assert_eq!(*partial, Some(true));
                    }
                    other => panic!("unexpected block: {other:?}"),
                }
                match &msg.blocks[1] {
                    LiveBlockItem::Text { from, text } => {
                        assert_eq!(*from, Some(5));
                        assert_eq!(text, " world");
                    }
                    other => panic!("unexpected block: {other:?}"),
                }
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn parse_sse_event_chat_and_presence() {
        let chat_json = r#"{
            "conversationId": 9,
            "full": true,
            "messages": [
                {
                    "id": "m1",
                    "userId": "u1",
                    "name": "Tanner",
                    "text": "looks good",
                    "at": 1700000000000,
                    "quote": {"entryId": 101, "text": "Hello Pi"}
                }
            ]
        }"#;

        match parse_sse_event("chat", chat_json).expect("should parse chat") {
            ServerEvent::Chat(ev) => {
                assert_eq!(ev.conversation_id, 9);
                assert_eq!(ev.full, Some(true));
                assert_eq!(ev.messages.len(), 1);
                assert_eq!(ev.messages[0].quote.as_ref().unwrap().entry_id, 101);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let presence_json = r#"{
            "conversationId": 9,
            "people": [
                {"id": "u1", "name": "Tanner", "role": "owner", "tabs": 2, "typing": "chat", "away": false}
            ]
        }"#;

        match parse_sse_event("presence", presence_json).expect("should parse presence") {
            ServerEvent::Presence(ev) => {
                assert_eq!(ev.conversation_id, 9);
                assert_eq!(ev.people.len(), 1);
                assert_eq!(ev.people[0].typing.as_deref(), Some("chat"));
                assert_eq!(ev.people[0].tabs, 2);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("ping", r#"{"every":15000}"#).is_none());
        assert!(matches!(
            parse_sse_event("closing", "{}"),
            Some(ServerEvent::Closing)
        ));
    }

    #[test]
    fn parse_sse_parity_events() {
        // auth
        let auth_json = r#"{
            "flowId": "flow-1",
            "providerId": "anthropic",
            "providerName": "Anthropic",
            "step": "prompt",
            "promptId": "p1",
            "ok": true
        }"#;
        match parse_sse_event("auth", auth_json).expect("should parse auth") {
            ServerEvent::AuthEvent(ev) => {
                assert_eq!(ev.flow_id, "flow-1");
                assert_eq!(ev.provider_id, "anthropic");
                assert_eq!(ev.step, "prompt");
                assert_eq!(ev.prompt_id.as_deref(), Some("p1"));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // ext
        let ext_json = r#"{"module":"gallery","event":"updated","data":{"count":3}}"#;
        match parse_sse_event("ext", ext_json).expect("should parse ext") {
            ServerEvent::ExtEvent(ev) => {
                assert_eq!(ev.module, "gallery");
                assert_eq!(ev.event, "updated");
                assert_eq!(ev.data["count"], 3);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // memory
        assert!(matches!(
            parse_sse_event("memory", "{}"),
            Some(ServerEvent::MemoryChanged)
        ));

        // pip (null and object)
        assert!(matches!(
            parse_sse_event("pip", "null"),
            Some(ServerEvent::PipUpdated(None))
        ));
        match parse_sse_event("pip", r#"{"id":12,"busy":true,"endedAt":999}"#)
            .expect("should parse pip")
        {
            ServerEvent::PipUpdated(Some(status)) => {
                assert_eq!(status.id, 12);
                assert!(status.busy);
                assert_eq!(status.ended_at, Some(999));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // pipview
        let pipview_json = r#"{
            "full": true,
            "conversation": {"id": 12, "kind": "pip", "title": "PiP", "cwd": "/tmp"},
            "entries": []
        }"#;
        match parse_sse_event("pipview", pipview_json).expect("should parse pipview") {
            ServerEvent::PipView(view) => {
                assert!(view.full);
                assert_eq!(view.conversation.id, 12);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // subagents
        let subagents_json = r#"[{"id":5,"name":"helper","conversationId":9,"busy":true}]"#;
        match parse_sse_event("subagents", subagents_json).expect("should parse subagents") {
            ServerEvent::SubagentsBoardLoaded(entries) => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id, 5);
                assert_eq!(entries[0].conversation_id, 9);
                assert!(entries[0].busy);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // browser
        let browser_json = r#"{
            "conversationId": 7,
            "available": true,
            "open": true,
            "url": "http://localhost:5173",
            "title": "App",
            "canGoBack": true,
            "canGoForward": false,
            "errors": 1,
            "logs": 4
        }"#;
        match parse_sse_event("browser", browser_json).expect("should parse browser") {
            ServerEvent::BrowserStateLoaded {
                conversation_id,
                state,
            } => {
                assert_eq!(conversation_id, 7);
                assert!(state.available);
                assert!(state.open);
                assert_eq!(state.url, "http://localhost:5173");
                assert!(state.can_go_back);
                assert!(!state.can_go_forward);
                assert_eq!(state.errors, 1);
                assert_eq!(state.logs, 4);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // usage (snapshot + fallback)
        let usage_snap_json = r#"{
            "at": 1700000000000,
            "providers": [
                {"id": "anthropic", "name": "Anthropic", "kind": "subscription", "status": "ok", "windows": []}
            ]
        }"#;
        match parse_sse_event("usage", usage_snap_json).expect("should parse usage snapshot") {
            ServerEvent::UsageSnapshotLoaded(snap) => {
                assert_eq!(snap.at, 1700000000000);
                assert_eq!(snap.providers.len(), 1);
                assert_eq!(snap.providers[0].id, "anthropic");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let usage_fallback_json = r#"{"legacyMetric": 42}"#;
        match parse_sse_event("usage", usage_fallback_json).expect("should parse usage fallback") {
            ServerEvent::Usage(val) => {
                assert_eq!(val["legacyMetric"], 42);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn backoff_clamps_between_500ms_and_10s() {
        assert_eq!(backoff_delay(1), Duration::from_millis(500));
        assert_eq!(backoff_delay(2), Duration::from_millis(1000));
        assert_eq!(backoff_delay(3), Duration::from_millis(2000));
        assert_eq!(backoff_delay(4), Duration::from_millis(4000));
        assert_eq!(backoff_delay(5), Duration::from_millis(8000));
        assert_eq!(backoff_delay(6), Duration::from_millis(10_000));
        assert_eq!(backoff_delay(99), Duration::from_millis(10_000));
    }

    #[tokio::test]
    async fn run_sse_loop_streams_events_and_shuts_down_cleanly() {
        use std::sync::{Arc, Mutex};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut req_buf = Vec::new();
            let mut tmp = [0u8; 1024];
            loop {
                stream.readable().await.unwrap();
                match stream.try_read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        req_buf.extend_from_slice(&tmp[..n]);
                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    Err(e) => panic!("read failed: {e}"),
                }
            }
            let req = String::from_utf8_lossy(&req_buf).to_string();
            assert!(req.contains("GET /api/events?tab=tab-1&p=4&embedder=notify&c=7 HTTP/1.1"));
            assert!(req.to_ascii_lowercase().contains("authorization: bearer test-tok"));

            let response = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Cache-Control: no-cache\r\n",
                "Connection: close\r\n\r\n",
                "event: ping\ndata: {\"every\":15000}\n\n",
                "event: switched\ndata: {\"seq\":1,\"conversationId\":7}\n\n",
                "event: closing\ndata: {}\n\n"
            );
            let mut written = 0;
            while written < response.len() {
                stream.writable().await.unwrap();
                match stream.try_write(&response.as_bytes()[written..]) {
                    Ok(k) => written += k,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    Err(e) => panic!("write failed: {e}"),
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        });

        let client = PocketClient::new(format!("http://{addr}"), "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        let events_clone = Arc::clone(&events);
        let tx_clone = tx.clone();

        let loop_task = tokio::spawn(run_sse_loop(
            client,
            "tab-1".to_string(),
            Some(7),
            rx,
            move |ev| {
                let label = match &ev {
                    ServerEvent::Connected { .. } => "connected",
                    ServerEvent::Switched(s) if s.conversation_id == Some(7) => "switched:7",
                    ServerEvent::Closing => {
                        let _ = tx_clone.send(true);
                        "closing"
                    }
                    _ => "other",
                };
                events_clone.lock().unwrap().push(label.to_string());
            },
        ));

        tokio::time::timeout(Duration::from_secs(5), loop_task)
            .await
            .expect("SSE loop should exit cleanly on shutdown")
            .unwrap();
        server_task.await.unwrap();

        let seen = events.lock().unwrap().clone();
        assert_eq!(seen, vec!["connected", "switched:7", "closing"]);
    }

    #[test]
    fn parse_view_subagent_approval_form_artifacts_and_builtin_ext_events() {
        let view_json = r#"{
            "full": true,
            "conversation": {"id": 12, "kind": "session", "title": "Parity", "cwd": "/tmp"},
            "entries": [],
            "approvals": [
                {
                    "id": "call_9/0",
                    "conversationId": 12,
                    "callId": "call_9",
                    "tool": "ask",
                    "subject": "Pick DB",
                    "reason": "Need user choice",
                    "score": 0.42,
                    "createdAt": 1700000100000,
                    "ownerOnly": true,
                    "form": {
                        "title": "Choose database",
                        "text": "Pick one engine",
                        "submit": "Continue",
                        "fields": [
                            {
                                "name": "db",
                                "label": "Database engine",
                                "header": "Database",
                                "choices": [
                                    {"label": "SQLite", "description": "Embedded"},
                                    {"label": "Postgres"}
                                ],
                                "multiple": false,
                                "other": true
                            }
                        ]
                    }
                }
            ],
            "subagents": [
                {
                    "conversationId": 99,
                    "name": "worker-1",
                    "busy": false,
                    "failed": true,
                    "dealt": false,
                    "error": "build failed",
                    "runsOn": {"name": "Sonnet 4.6", "thinking": "high", "other": true},
                    "asked": "Run cargo check",
                    "askedAt": 1700000000000
                }
            ],
            "subagentsHeld": "budget limit reached",
            "linkedReportsHeld": null,
            "artifacts": [
                {
                    "id": "art-1",
                    "title": "Design Spec",
                    "type": "text/markdown",
                    "kind": "doc",
                    "group": "specs",
                    "versions": [
                        {"version": 1, "size": 512, "createdAt": 1700000001000},
                        {"version": 2, "size": 1024, "createdAt": 1700000002000}
                    ]
                }
            ],
            "trust": {"state": "trusted"}
        }"#;

        match parse_sse_event("view", view_json).expect("should parse parity view") {
            ServerEvent::View(v) => {
                assert_eq!(v.subagents_held, Some(true));
                assert_eq!(v.linked_reports_held, Some(false));
                assert!(v.trust.is_some());

                let art = &v.artifacts.as_ref().unwrap()[0];
                assert_eq!(art.id, "art-1");
                assert_eq!(art.versions, 2);
                assert_eq!(art.current, 2);
                assert_eq!(art.size, 1024);
                assert_eq!(art.updated_at, 1700000002000);

                let sub = &v.subagents.as_ref().unwrap()[0];
                assert_eq!(sub.derived_state(), "failed");
                assert!(sub.is_unresolved_failure());
                assert_eq!(sub.runs_on.as_ref().unwrap().name, "Sonnet 4.6");

                let appr = &v.approvals[0];
                assert_eq!(appr.call_id.as_deref(), Some("call_9"));
                assert_eq!(appr.owner_only, Some(true));
                let form = appr.parsed_form().expect("should parse AskForm");
                assert_eq!(form.title, "Choose database");
                assert_eq!(form.fields[0].choices.as_ref().unwrap().len(), 2);
                assert!(form.fields[0].other);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // Built-in extension SSE events (session-tags, antigravity, ask-someone, updates)
        for (module, event, data) in [
            ("session-tags", "changed", "{}"),
            ("antigravity", "runs", r#"{"conversationId":12}"#),
            ("ask-someone", "changed", r#"{"conversation":12}"#),
            ("updates", "status", r#"{"version":"0.36.1","available":true,"busy":0}"#),
        ] {
            let raw = format!(r#"{{"module":"{module}","event":"{event}","data":{data}}}"#);
            match parse_sse_event("ext", &raw).expect("ext should parse") {
                ServerEvent::ExtEvent(ext) => {
                    assert_eq!(ext.module, module);
                    assert_eq!(ext.event, event);
                }
                other => panic!("unexpected: {other:?}"),
            }
        }
    }
}
