use crate::client::PocketClient;
use crate::types::{
    AuthEventPayload, BrowserState, ChatEvent, ClientBlock, ClientEntry, ConversationId,
    EmbedderNotifyEvent, ExtSseEvent, HelloPayload, MissingEvent, ModelSummary, NotesEvent,
    NoticeEvent, PeekSummary, PersonSummary, PersonWorkspaces, PipStatus, PresenceEvent, ServerEvent,
    SessionListItem, SubagentBoardEntry, SwitchedEvent, UsageSnapshot, ViewPayload,
};
use futures_util::{FutureExt, StreamExt};
use reqwest::header::{ACCEPT, CACHE_CONTROL};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, watch};
use tracing::{debug, trace, warn};

const INITIAL_BACKOFF_MS: u64 = 500;
const MAX_BACKOFF_MS: u64 = 10_000;
pub(crate) const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// The longest SSE line that the parser keeps (SEC-11). The largest real events (the `view` of a
/// long session) are a few MB.
pub const MAX_SSE_LINE_BYTES: usize = 16 * 1024 * 1024;

/// The largest SSE event (its `data` lines joined) that the parser keeps (SEC-11).
pub const MAX_SSE_EVENT_BYTES: usize = 16 * 1024 * 1024;

/// Disconnect reason emitted when `/api/events` answers HTTP 401 or 403 (TR-07).
pub const AUTH_REFUSED_REASON: &str = "The server refused this key";

/// Event protocol version sent on `/api/events?p=<version>` (P-272).
///
/// Protocol 5 enables light (`partial`) first views followed by full entry updates; protocol 6
/// adds `orderFrom` incremental updates and `have` resume on reconnect.
pub const SSE_PROTOCOL_VERSION: &str = "6";

/// Short 53-bit cyrb53 fingerprint encoded as lowercase base-36, matching
/// `pi-pocket/web/text-hash.js` (`fingerprint`) and `Room.#kept`.
pub fn fingerprint_text(text: &str) -> String {
    let mut a: u32 = 0xdead_beef;
    let mut b: u32 = 0x41c6_ce57;

    for code in text.encode_utf16() {
        a = (a ^ u32::from(code)).wrapping_mul(2_654_435_761);
        b = (b ^ u32::from(code)).wrapping_mul(1_597_334_677);
    }

    a = (a ^ (a >> 16)).wrapping_mul(2_246_822_507)
        ^ (b ^ (b >> 13)).wrapping_mul(3_266_489_909);
    b = (b ^ (b >> 16)).wrapping_mul(2_246_822_507)
        ^ (a ^ (a >> 13)).wrapping_mul(3_266_489_909);

    let val: u64 = (u64::from(b & 0x001f_ffff) << 32) | u64::from(a);
    encode_base36(val)
}

fn encode_base36(mut n: u64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut buf = Vec::with_capacity(13);
    while n > 0 {
        buf.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    buf.reverse();
    String::from_utf8(buf).unwrap_or_default()
}

/// Computes the `have` order fingerprint for a slice of entry IDs (`order.join(",")`).
pub fn order_fingerprint(order: &[u64]) -> String {
    use std::fmt::Write as _;

    let mut joined = String::with_capacity(order.len().saturating_mul(6));
    for (idx, id) in order.iter().enumerate() {
        if idx > 0 {
            joined.push(',');
        }
        let _ = write!(joined, "{id}");
    }
    fingerprint_text(&joined)
}

/// Returns `true` when `entry` is a light (`partial`) protocol-5/6 entry awaiting its full update.
pub fn is_entry_partial(entry: &ClientEntry) -> bool {
    match entry {
        ClientEntry::Assistant {
            partial, blocks, ..
        } => {
            *partial == Some(true)
                || blocks.iter().any(|block| match block {
                    ClientBlock::Thinking { partial, .. }
                    | ClientBlock::ToolCall { partial, .. } => *partial == Some(true),
                    ClientBlock::Text { .. } | ClientBlock::Unknown => false,
                })
        }
        ClientEntry::ToolResult { partial, .. } => *partial == Some(true),
        _ => false,
    }
}

/// Resume cursor sent on `/api/events?…&have=<from>.<count>.<key>.<build>` (protocol 6,
/// web `view-cache.js` `haveOf`, server `http/events.ts` `keptPart`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseHave {
    pub conversation_id: ConversationId,
    pub from: usize,
    pub count: usize,
    pub key: String,
    pub build: String,
}

impl SseHave {
    /// Formats `self` for the `have` query parameter if it matches the server's `keptPart`
    /// grammar (`^(\d{1,9})\.(\d{1,9})\.([0-9a-z]{1,16})\.([0-9a-f]{1,16})$`).
    pub fn to_query_value(&self) -> Option<String> {
        if self.count == 0
            || self.from >= self.count
            || self.count > 999_999_999
            || self.key.is_empty()
            || self.key.len() > 16
            || !self
                .key
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
            || self.build.is_empty()
            || self.build.len() > 16
            || !self
                .build
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return None;
        }
        Some(format!(
            "{}.{}.{}.{}",
            self.from, self.count, self.key, self.build
        ))
    }
}

/// Classified cause of an SSE transport error (X-135).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseErrorKind {
    /// The host refused the TCP connection (`ECONNREFUSED`).
    Refused,
    /// Host name lookup failed (DNS).
    Dns,
    /// The connection or request timed out.
    Timeout,
    /// Another connection failure (unreachable network, TLS, reset, etc.).
    Connect,
    /// The open stream failed while reading chunks.
    Stream,
    /// Any other transport error.
    Other,
}

impl SseErrorKind {
    /// Short stable kind token (`"refused"`, `"dns"`, `"timeout"`, `"connect"`, `"stream"`, `"other"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Dns => "dns",
            Self::Timeout => "timeout",
            Self::Connect => "connect",
            Self::Stream => "stream",
            Self::Other => "other",
        }
    }

    /// Short human-readable reason carried on `ServerEvent::Reconnecting` (never contains a URL).
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Refused => "connection refused",
            Self::Dns => "no such host",
            Self::Timeout => "timed out",
            Self::Connect => "cannot reach the server",
            Self::Stream => "stream error",
            Self::Other => "connection failed",
        }
    }
}

/// Classifies a `reqwest::Error` by walking its `std::error::Error::source()` chain together with
/// `is_connect()` and `is_timeout()`, preserving the failure kind without leaking any URL or
/// query string (X-135).
pub fn classify_reqwest_error(err: &reqwest::Error) -> SseErrorKind {
    if err.is_timeout() {
        return SseErrorKind::Timeout;
    }

    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(err);
    let mut saw_dns = false;
    let mut saw_connect = err.is_connect();
    while let Some(source) = cur {
        if let Some(io_err) = source.downcast_ref::<std::io::Error>() {
            match io_err.kind() {
                std::io::ErrorKind::ConnectionRefused => return SseErrorKind::Refused,
                std::io::ErrorKind::TimedOut => return SseErrorKind::Timeout,
                std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::NotConnected
                | std::io::ErrorKind::AddrNotAvailable => {
                    saw_connect = true;
                }
                _ => {}
            }
        }
        let lower = source.to_string().to_ascii_lowercase();
        if lower.contains("connection refused") {
            return SseErrorKind::Refused;
        }
        if lower.contains("timed out") || lower.contains("timeout") {
            return SseErrorKind::Timeout;
        }
        if is_dns_error_text(&lower) {
            saw_dns = true;
        }
        cur = source.source();
    }

    if saw_dns {
        SseErrorKind::Dns
    } else if saw_connect {
        SseErrorKind::Connect
    } else if err.is_body() || err.is_decode() {
        SseErrorKind::Stream
    } else {
        SseErrorKind::Other
    }
}

fn is_dns_error_text(lower: &str) -> bool {
    lower.contains("dns error")
        || lower.contains("failed to lookup")
        || lower.contains("no such host")
        || lower.contains("name or service not known")
        || lower.contains("nodename nor servname")
        || lower.contains("temporary failure in name resolution")
        || lower.contains("lookup address")
}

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
/// A line longer than [`MAX_SSE_LINE_BYTES`] or an event larger than [`MAX_SSE_EVENT_BYTES`] is
/// dropped with 1 warning, and the parser goes on with the next event (SEC-11).
#[derive(Debug, Default)]
pub struct SseParser {
    line_buf: Vec<u8>,
    /// The current line passed [`MAX_SSE_LINE_BYTES`]: its bytes are skipped up to its end.
    line_too_long: bool,
    pending_cr: bool,
    started: bool,
    current_event: Option<String>,
    data_lines: Vec<String>,
    /// The size of the current event's data, with the `\n` between its lines.
    data_len: usize,
    /// The current event passed a limit: it is dropped at its end.
    dropping_event: bool,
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

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<SseFrame> {
        self.push_bytes_with_limits(chunk, MAX_SSE_LINE_BYTES, MAX_SSE_EVENT_BYTES)
    }

    pub(crate) fn push_bytes_with_limits(
        &mut self,
        mut chunk: &[u8],
        line_limit: usize,
        event_limit: usize,
    ) -> Vec<SseFrame> {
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
                    if let Some(frame) = self.flush_line(event_limit) {
                        frames.push(frame);
                    }
                }
                b'\n' => {
                    if let Some(frame) = self.flush_line(event_limit) {
                        frames.push(frame);
                    }
                }
                other => {
                    if self.line_too_long {
                        continue;
                    }
                    if self.line_buf.len() >= line_limit {
                        self.line_too_long = true;
                        self.line_buf = Vec::new();
                        self.drop_event("a line is too long", line_limit);
                        continue;
                    }
                    self.line_buf.push(other);
                }
            }
        }

        frames
    }

    /// Drops the data of the current event, and keeps dropping it up to its end (SEC-11).
    fn drop_event(&mut self, why: &str, limit: usize) {
        if !self.dropping_event {
            warn!(
                event = self.current_event.as_deref().unwrap_or("message"),
                reason = why,
                limit,
                "Dropped an SSE event over the size limit"
            );
            self.dropping_event = true;
        }
        self.data_lines = Vec::new();
        self.data_len = 0;
    }

    fn flush_line(&mut self, event_limit: usize) -> Option<SseFrame> {
        let raw_line = std::mem::take(&mut self.line_buf);
        if std::mem::take(&mut self.line_too_long) {
            return None;
        }
        let line = String::from_utf8_lossy(&raw_line);

        if line.is_empty() {
            let event_name = self.current_event.take();
            self.data_len = 0;
            if std::mem::take(&mut self.dropping_event) {
                self.data_lines.clear();
                return None;
            }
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
                if !self.dropping_event {
                    let added = value.len() + usize::from(!self.data_lines.is_empty());
                    if self.data_len + added > event_limit {
                        self.drop_event("the event is too large", event_limit);
                    } else {
                        self.data_len += added;
                        self.data_lines.push(value.to_string());
                    }
                }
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
        "sessions" => parse_vec_tolerant::<SessionListItem>(event_name, data)
            .map(ServerEvent::Sessions),
        "switched" => parse_json::<SwitchedEvent>(event_name, data).map(ServerEvent::Switched),
        "view" => parse_json::<ViewPayload>(event_name, data)
            .map(|payload| ServerEvent::View(Box::new(payload))),
        "chat" => parse_json::<ChatEvent>(event_name, data).map(ServerEvent::Chat),
        "notes" => parse_json::<NotesEvent>(event_name, data).map(ServerEvent::Notes),
        "presence" => parse_json::<PresenceEvent>(event_name, data).map(ServerEvent::Presence),
        "peek" => parse_json::<PeekSummary>(event_name, data).map(ServerEvent::Peek),
        "users" => parse_vec_tolerant::<PersonSummary>(event_name, data).map(ServerEvent::Users),
        "models" => parse_vec_tolerant::<ModelSummary>(event_name, data).map(ServerEvent::Models),
        "themes" => parse_vec_tolerant::<crate::types::ThemeInfo>(event_name, data)
            .map(ServerEvent::Themes),
        "folder-favorites" => {
            parse_json::<Vec<String>>(event_name, data).map(ServerEvent::FolderFavorites)
        }
        "workspaces" => {
            parse_json::<PersonWorkspaces>(event_name, data).map(ServerEvent::Workspaces)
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
        "widget" => parse_json(event_name, data).map(ServerEvent::Widget),
        "memory" => Some(ServerEvent::MemoryChanged),
        "pip" => parse_json::<Option<PipStatus>>(event_name, data).map(ServerEvent::PipUpdated),
        "pipview" => parse_json::<ViewPayload>(event_name, data)
            .map(|payload| ServerEvent::PipView(Box::new(payload))),
        "subagents" => parse_vec_tolerant::<SubagentBoardEntry>(event_name, data)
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

fn parse_vec_tolerant<T: serde::de::DeserializeOwned>(
    event_name: &str,
    data: &str,
) -> Option<Vec<T>> {
    let mut de = serde_json::Deserializer::from_str(data);
    match crate::types::de_vec_tolerant(&mut de).and_then(|val| de.end().map(|()| val)) {
        Ok(val) => Some(val),
        Err(err) => {
            warn!(event = event_name, error = %err, "Failed to parse SSE event payload");
            None
        }
    }
}

pub(crate) fn backoff_delay(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(5);
    let ms = INITIAL_BACKOFF_MS
        .saturating_mul(1u64 << shift)
        .min(MAX_BACKOFF_MS);
    Duration::from_millis(ms)
}

fn is_shutdown(shutdown: &watch::Receiver<bool>) -> bool {
    *shutdown.borrow()
}

/// What the owner of an SSE loop shares with the loop (TR-02): the session that each new
/// connection names (`&c=<id>`), and a wake that ends the stream and connects again at once.
///
/// The owner sets the wanted session before it asks the server to switch. So a connection that
/// starts later names the session on screen, also when the switch fails or comes during a
/// reconnect. The loop clears it when the server says that this session is missing (TR-11), and
/// when a `hello` names another person than the last one (X-104).
#[derive(Clone, Debug)]
pub struct SseLink {
    wanted: Arc<watch::Sender<Option<ConversationId>>>,
    wake: Arc<Notify>,
    /// The user id of the last `hello` on this link.
    person: Arc<std::sync::Mutex<Option<String>>>,
    /// Protocol-6 resume cursor for the currently kept session view (`&have=…`).
    have: Arc<std::sync::Mutex<Option<SseHave>>>,
    /// The `have` cursor actually sent on the latest connection attempt, if any.
    sent_have: Arc<std::sync::Mutex<Option<SseHave>>>,
    /// Poll transport (`/api/poll`) instead of SSE for this link, set by a setting or when
    /// SSE failed.
    prefer_poll: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for SseLink {
    fn default() -> Self {
        Self::new(None)
    }
}

impl SseLink {
    pub fn new(wanted: Option<ConversationId>) -> Self {
        Self {
            wanted: Arc::new(watch::Sender::new(wanted)),
            wake: Arc::new(Notify::new()),
            person: Arc::default(),
            have: Arc::default(),
            sent_have: Arc::default(),
            prefer_poll: Arc::default(),
        }
    }

    /// Whether this link asks for the long-poll transport instead of SSE.
    pub fn prefer_poll(&self) -> bool {
        self.prefer_poll
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Sets the long-poll transport for this link (a setting, or SSE failed on this server).
    pub fn set_prefer_poll(&self, on: bool) {
        self.prefer_poll
            .store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// The session that the next connection names.
    pub fn wanted(&self) -> Option<ConversationId> {
        *self.wanted.borrow()
    }

    /// Sets the session that the next connection names.
    pub fn want(&self, id: Option<ConversationId>) {
        self.wanted.send_replace(id);
        let mut have = self
            .have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if have
            .as_ref()
            .is_some_and(|h| id != Some(h.conversation_id))
        {
            *have = None;
        }
    }

    /// Sets or clears the protocol-6 resume cursor for the kept session view.
    pub fn set_have(&self, have: Option<SseHave>) {
        *self
            .have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = have;
    }

    /// Clears any kept protocol-6 resume cursor so the next connection asks for a full view.
    pub fn clear_have(&self) {
        *self
            .have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .sent_have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Returns the stored protocol-6 resume cursor, if any.
    pub fn have(&self) -> Option<SseHave> {
        self.have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Returns the stored protocol-6 resume cursor when it belongs to `id`.
    pub fn have_for(&self, id: ConversationId) -> Option<SseHave> {
        self.have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|h| h.conversation_id == id)
            .cloned()
    }

    pub(crate) fn record_sent_have(&self, have: Option<SseHave>) {
        *self
            .sent_have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = have;
    }

    /// Takes the `have` cursor sent on the most recent connection attempt, if any.
    pub fn take_sent_have(&self) -> Option<SseHave> {
        self.sent_have
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    /// Clears the wanted session when it is `id`. Returns `true` when it was.
    pub fn forget(&self, id: ConversationId) -> bool {
        {
            let mut have = self
                .have
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if have.as_ref().is_some_and(|h| h.conversation_id == id) {
                *have = None;
            }
        }
        self.wanted.send_if_modified(|wanted| {
            if *wanted == Some(id) {
                *wanted = None;
                true
            } else {
                false
            }
        })
    }

    /// Keeps the person of a `hello`. When it is another person than the last one, clears the
    /// wanted session and returns `true`: the new person starts with no session, as in the web
    /// app, so no later connection asks for a session of the old person (X-104).
    pub fn greet(&self, user_id: &str) -> bool {
        let changed = {
            let mut person = self
                .person
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = person.as_deref().is_some_and(|last| last != user_id);
            *person = Some(user_id.to_string());
            changed
        };
        if changed {
            self.want(None);
            self.clear_have();
        }
        changed
    }

    /// Forgets the wanted session, the resume cursor, and the last person: the next connection
    /// goes to another server.
    pub fn reset(&self) {
        self.want(None);
        self.clear_have();
        self.set_prefer_poll(false);
        *self
            .person
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Drops any kept `have` cursor and asks the loop to end its stream (or its wait) and
    /// connect again at once for a full view.
    pub fn reconnect(&self) {
        self.clear_have();
        self.wake.notify_one();
    }

    /// Takes a reconnect that was asked and that no loop took yet. Returns `true` when there was one.
    pub fn take_reconnect(&self) -> bool {
        self.wake.notified().now_or_never().is_some()
    }

    /// Waits until the owner asks for a new connection ([`SseLink::reconnect`]).
    pub async fn wait_wake(&self) {
        self.wake.notified().await;
    }
}

/// Runs [`run_linked_sse_loop`] with a link that only this loop uses: each connection names
/// `initial_conversation` until the server says that it is missing.
pub async fn run_sse_loop(
    client: PocketClient,
    tab_id: String,
    initial_conversation: Option<ConversationId>,
    shutdown: watch::Receiver<bool>,
    on_event: impl Fn(ServerEvent) + Send + Sync + 'static,
) {
    run_linked_sse_loop(
        client,
        tab_id,
        SseLink::new(initial_conversation),
        shutdown,
        on_event,
    )
    .await;
}

/// How one stream ended.
enum StreamEnd {
    /// The owner asked for a new connection ([`SseLink::reconnect`]).
    Woken,
    /// The stream dropped or the connect failed, for this reason.
    Dropped(String),
}

/// Connects to `/api/events?tab=<tab>&p=6&embedder=notify` (plus `&c=<id>` when `link` wants a
/// session, and `&have=<from>.<count>.<key>.<build>` when resuming a kept view: read again before
/// each connect), streams events via `reqwest::Response::bytes_stream()`, reconnects with
/// exponential backoff (500ms..10s) on disconnect, connects again at once when `link` asks for it,
/// and exits cleanly when `shutdown` becomes `true` (or closes).
pub async fn run_linked_sse_loop(
    client: PocketClient,
    tab_id: String,
    link: SseLink,
    mut shutdown: watch::Receiver<bool>,
    on_event: impl Fn(ServerEvent) + Send + Sync + 'static,
) {
    let mut attempt: u32 = 0;

    loop {
        if is_shutdown(&shutdown) {
            return;
        }

        // This connect reads the wanted session now, so it meets every reconnect asked before it.
        link.take_reconnect();
        let wanted = link.wanted();
        let conv_str = wanted.map(|id| id.to_string());
        let sent_have = wanted.and_then(|id| link.have_for(id));
        let have_str = sent_have.as_ref().and_then(SseHave::to_query_value);
        link.record_sent_have(if have_str.is_some() { sent_have } else { None });
        let mut query: Vec<(&str, &str)> = vec![
            ("tab", tab_id.as_str()),
            ("p", SSE_PROTOCOL_VERSION),
            ("embedder", "notify"),
        ];
        if let Some(ref c) = conv_str {
            query.push(("c", c.as_str()));
        }
        if let Some(ref h) = have_str {
            query.push(("have", h.as_str()));
        }

        let url = match client.build_url("/api/events", &query) {
            Ok(u) => u,
            Err(_) => {
                on_event(ServerEvent::Disconnected {
                    reason: "Invalid server URL".to_string(),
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
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    return;
                }
                continue;
            }
            () = link.wake.notified() => continue,
            res = req.send() => res,
        };

        let end = match connect_result {
            Ok(resp) if resp.status().is_success() => {
                attempt = 0;
                on_event(ServerEvent::Connected {
                    url: client.base_url().to_string(),
                });

                let mut parser = SseParser::new();
                let mut stream = resp.bytes_stream();

                'stream: loop {
                    let next_chunk = tokio::select! {
                        biased;
                        changed = shutdown.changed() => {
                            if changed.is_err() || is_shutdown(&shutdown) {
                                return;
                            }
                            continue;
                        }
                        () = link.wake.notified() => break StreamEnd::Woken,
                        chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()) => chunk,
                    };

                    match next_chunk {
                        Ok(Some(Ok(bytes))) => {
                            for frame in parser.push_bytes(&bytes) {
                                if is_shutdown(&shutdown) {
                                    return;
                                }
                                if let Some(ev) = parse_sse_event(&frame.event, &frame.data) {
                                    match ev {
                                        ServerEvent::Missing(ref missing) => {
                                            link.forget(missing.conversation_id);
                                        }
                                        ServerEvent::Hello(ref hello) => {
                                            link.greet(&hello.user.id);
                                        }
                                        _ => {}
                                    }
                                    on_event(ev);
                                    if link.take_reconnect() {
                                        break 'stream StreamEnd::Woken;
                                    }
                                }
                            }
                        }
                        Ok(Some(Err(err))) => {
                            let kind = classify_reqwest_error(&err);
                            let reason = if kind == SseErrorKind::Timeout {
                                kind.reason()
                            } else {
                                SseErrorKind::Stream.reason()
                            };
                            break StreamEnd::Dropped(reason.to_string());
                        }
                        Ok(None) => {
                            break StreamEnd::Dropped("stream closed by server".to_string());
                        }
                        Err(_) => {
                            break StreamEnd::Dropped(
                                "stream timed out waiting for server ping".to_string(),
                            );
                        }
                    }
                }
            }
            Ok(resp)
                if resp.status() == reqwest::StatusCode::UNAUTHORIZED
                    || resp.status() == reqwest::StatusCode::FORBIDDEN =>
            {
                let status = resp.status();
                warn!(%status, "SSE stream refused credentials; stopping reconnect loop");
                if !is_shutdown(&shutdown) {
                    on_event(ServerEvent::Disconnected {
                        reason: AUTH_REFUSED_REASON.to_string(),
                    });
                }
                return;
            }
            Ok(resp) => {
                let status = resp.status();
                StreamEnd::Dropped(format!("HTTP {}", status.as_u16()))
            }
            Err(err) => {
                let kind = classify_reqwest_error(&err);
                StreamEnd::Dropped(kind.reason().to_string())
            }
        };

        if is_shutdown(&shutdown) {
            return;
        }

        let disconnect_reason = match end {
            StreamEnd::Woken => {
                debug!("SSE reconnect asked; connecting again");
                continue;
            }
            StreamEnd::Dropped(reason) => reason,
        };

        attempt = attempt.saturating_add(1);
        let delay = backoff_delay(attempt);
        debug!(attempt, delay_ms = delay.as_millis() as u64, reason = %disconnect_reason, "SSE disconnected; scheduling reconnect");
        on_event(ServerEvent::Reconnecting {
            attempt,
            reason: disconnect_reason,
        });

        tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || is_shutdown(&shutdown) {
                    return;
                }
            }
            () = link.wake.notified() => {}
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
            "user": {"id": "u1", "name": "Jordan", "role": "owner"},
            "users": [{"id": "u1", "name": "Jordan", "role": "owner", "online": true}],
            "models": [{"provider": "anthropic", "id": "claude-sonnet-4", "name": "Sonnet 4", "contextWindow": 200000, "reasoning": true}],
            "guard": {"enabled": true, "ready": true},
            "server": {"pocketVersion": "0.36.1", "supervised": true, "worktreesEnabled": true},
            "folderFavorites": ["/home/user/Work"],
            "themes": [{"id": "pocket", "name": "Pocket"}]
        }"#;

        let ev = parse_sse_event("hello", json).expect("should parse hello");
        match ev {
            ServerEvent::Hello(payload) => {
                assert_eq!(payload.connection, "conn-123");
                assert_eq!(payload.user.name, "Jordan");
                assert_eq!(payload.user.role, "owner");
                assert_eq!(payload.models.len(), 1);
                assert!(payload.guard.enabled);
                assert_eq!(payload.folder_favorites, vec!["/home/user/Work"]);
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
                "cwd": "/home/user/Development/pi-pocket-rune",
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
            "viewers": ["Jordan"]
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
                    "name": "Jordan",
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
                {"id": "u1", "name": "Jordan", "role": "owner", "tabs": 2, "typing": "chat", "away": false}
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
            assert!(req.contains("GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1"));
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

    /// A mock event server for the T-02 tests: it answers one connection for each body in
    /// `bodies`, in order, keeps the request line of each, and closes each stream after its
    /// body (`None`: keeps the stream open until the test ends).
    async fn t02_event_server(
        bodies: Vec<Option<&'static str>>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = requests.clone();
        let task = tokio::spawn(async move {
            let mut open = Vec::new();
            for body in bodies {
                let (stream, _) = listener.accept().await.unwrap();
                let mut req_buf = Vec::new();
                let mut tmp = [0u8; 1024];
                while !req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    stream.readable().await.unwrap();
                    match stream.try_read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => req_buf.extend_from_slice(&tmp[..n]),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                        Err(e) => panic!("read failed: {e}"),
                    }
                }
                let line = String::from_utf8_lossy(&req_buf)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                seen.lock().unwrap().push(line);
                let head = if body.is_some() {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
                };
                let response = format!("{head}{}", body.unwrap_or("event: ping\ndata: {}\n\n"));
                let mut written = 0;
                while written < response.len() {
                    stream.writable().await.unwrap();
                    match stream.try_write(&response.as_bytes()[written..]) {
                        Ok(k) => written += k,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                        Err(e) => panic!("write failed: {e}"),
                    }
                }
                if body.is_none() {
                    open.push(stream);
                }
            }
            std::future::pending::<()>().await;
        });
        (format!("http://{addr}"), requests, task)
    }

    /// TR-02 (+ST-04, TR-03): a reconnect names the session that the owner wants now, not the
    /// session of the first connection.
    #[tokio::test]
    async fn t02_tr02_reconnect_names_the_session_wanted_now() {
        let (base, requests, server) = t02_event_server(vec![
            Some("event: ping\ndata: {}\n\n"),
            Some("event: closing\ndata: {}\n\n"),
        ])
        .await;
        let client = PocketClient::new(base, "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let link = SseLink::new(Some(7));
        let owner = link.clone();
        let loop_task = tokio::spawn(run_linked_sse_loop(
            client,
            "tab-1".to_string(),
            link,
            rx,
            move |ev| match ev {
                // The person opens session 9 while the stream is down.
                ServerEvent::Reconnecting { .. } => owner.want(Some(9)),
                ServerEvent::Closing => {
                    let _ = tx.send(true);
                }
                _ => {}
            },
        ));

        tokio::time::timeout(Duration::from_secs(5), loop_task)
            .await
            .expect("the SSE loop must reconnect and then stop")
            .unwrap();
        server.abort();

        let requests = requests.lock().unwrap().clone();
        assert_eq!(
            requests,
            vec![
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=9 HTTP/1.1".to_string(),
            ]
        );
    }

    /// TR-11: after `missing` for the wanted session, the next connection does not ask for it again.
    #[tokio::test]
    async fn t02_tr11_missing_session_is_not_asked_for_again() {
        let (base, requests, server) = t02_event_server(vec![
            Some("event: missing\ndata: {\"conversationId\":7}\n\n"),
            Some("event: closing\ndata: {}\n\n"),
        ])
        .await;
        let client = PocketClient::new(base, "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let loop_task = tokio::spawn(run_sse_loop(
            client,
            "tab-1".to_string(),
            Some(7),
            rx,
            move |ev| {
                if matches!(ev, ServerEvent::Closing) {
                    let _ = tx.send(true);
                }
            },
        ));

        tokio::time::timeout(Duration::from_secs(5), loop_task)
            .await
            .expect("the SSE loop must reconnect and then stop")
            .unwrap();
        server.abort();

        let requests = requests.lock().unwrap().clone();
        assert_eq!(
            requests,
            vec![
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                "GET /api/events?tab=tab-1&p=6&embedder=notify HTTP/1.1".to_string(),
            ]
        );
    }

    /// TR-11: `missing` for another session keeps the wanted one.
    #[test]
    fn t02_tr11_missing_for_another_session_keeps_the_wanted_one() {
        let link = SseLink::new(Some(7));
        assert!(!link.forget(8));
        assert_eq!(link.wanted(), Some(7));
        assert!(link.forget(7));
        assert_eq!(link.wanted(), None);
    }

    /// X-104: a `hello` of another person clears the wanted session; the same person keeps it,
    /// and a reset forgets the person too.
    #[test]
    fn t50_x104_person_change_clears_the_wanted_session() {
        let link = SseLink::new(Some(7));
        assert!(!link.greet("u1"), "the first hello is no change");
        assert_eq!(link.wanted(), Some(7));
        assert!(!link.greet("u1"));
        assert_eq!(link.wanted(), Some(7));
        assert!(link.greet("u2"), "another person is a change");
        assert_eq!(link.wanted(), None);

        link.want(Some(9));
        link.reset();
        assert_eq!(link.wanted(), None);
        link.want(Some(9));
        assert!(!link.greet("u3"), "after a reset, the first hello is no change");
        assert_eq!(link.wanted(), Some(9));
    }

    /// X-104: through the loop, the connection after a `hello` of another person names no
    /// session.
    #[tokio::test]
    async fn t50_x104_connection_after_person_change_names_no_session() {
        let (base, requests, server) = t02_event_server(vec![
            Some("event: hello\ndata: {\"connection\":\"c1\",\"user\":{\"id\":\"u1\",\"name\":\"A\",\"role\":\"owner\"}}\n\n"),
            Some("event: hello\ndata: {\"connection\":\"c2\",\"user\":{\"id\":\"u2\",\"name\":\"B\",\"role\":\"member\"}}\n\n"),
            Some("event: closing\ndata: {}\n\n"),
        ])
        .await;
        let client = PocketClient::new(base, "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let loop_task = tokio::spawn(run_linked_sse_loop(
            client,
            "tab-1".to_string(),
            SseLink::new(Some(7)),
            rx,
            move |ev| {
                if matches!(ev, ServerEvent::Closing) {
                    let _ = tx.send(true);
                }
            },
        ));

        tokio::time::timeout(Duration::from_secs(10), loop_task)
            .await
            .expect("the SSE loop must reconnect twice and then stop")
            .unwrap();
        server.abort();

        let requests = requests.lock().unwrap().clone();
        assert_eq!(
            requests,
            vec![
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                "GET /api/events?tab=tab-1&p=6&embedder=notify HTTP/1.1".to_string(),
            ]
        );
    }

    /// TR-02: a reconnect that the owner asks for ends an open stream at once (no backoff wait,
    /// no `Reconnecting` event), and the new connection names the session wanted now.
    #[tokio::test]
    async fn t02_tr02_asked_reconnect_ends_an_open_stream_at_once() {
        let (base, requests, server) =
            t02_event_server(vec![None, Some("event: closing\ndata: {}\n\n")]).await;
        let client = PocketClient::new(base, "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let link = SseLink::new(Some(7));
        let owner = link.clone();
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = events.clone();
        let first_done = std::sync::atomic::AtomicBool::new(false);
        let loop_task = tokio::spawn(run_linked_sse_loop(
            client,
            "tab-1".to_string(),
            link,
            rx,
            move |ev| {
                let label = match ev {
                    ServerEvent::Connected { .. } => {
                        if !first_done.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            // The first stream is open: the person opens session 9, and the
                            // switch finds no open connection.
                            owner.want(Some(9));
                            owner.reconnect();
                        }
                        "connected"
                    }
                    ServerEvent::Reconnecting { .. } => "reconnecting",
                    ServerEvent::Closing => {
                        let _ = tx.send(true);
                        "closing"
                    }
                    _ => "other",
                };
                seen.lock().unwrap().push(label.to_string());
            },
        ));

        tokio::time::timeout(Duration::from_millis(400), loop_task)
            .await
            .expect("an asked reconnect must not wait for the backoff")
            .unwrap();
        server.abort();

        let requests = requests.lock().unwrap().clone();
        assert_eq!(
            requests,
            vec![
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                "GET /api/events?tab=tab-1&p=6&embedder=notify&c=9 HTTP/1.1".to_string(),
            ]
        );
        assert_eq!(
            events.lock().unwrap().clone(),
            vec!["connected", "connected", "closing"]
        );
    }

    /// TR-07: HTTP 401 or 403 on `/api/events` stops the SSE loop immediately with one
    /// `Disconnected` event ("The server refused this key") and no `Reconnecting` retry.
    #[tokio::test]
    async fn t09_tr07_sse_stops_on_401_and_403_without_retrying() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        for status_line in ["401 Unauthorized", "403 Forbidden"] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let hits = Arc::new(AtomicUsize::new(0));
            let hits_srv = hits.clone();

            let server = tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    hits_srv.fetch_add(1, Ordering::SeqCst);
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let body = r#"{"error":"Unauthorized"}"#;
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                }
            });

            let client = PocketClient::new(format!("http://{addr}"), "bad-tok").unwrap();
            let (_tx, rx) = watch::channel(false);
            let events = Arc::new(std::sync::Mutex::new(Vec::<ServerEvent>::new()));
            let events_cb = events.clone();

            let loop_task = tokio::spawn(run_sse_loop(
                client,
                "tab-1".to_string(),
                None,
                rx,
                move |ev| {
                    events_cb.lock().unwrap().push(ev);
                },
            ));

            tokio::time::timeout(Duration::from_secs(2), loop_task)
                .await
                .unwrap_or_else(|_| panic!("{status_line}: SSE loop must stop without retrying"))
                .unwrap();
            server.abort();

            assert_eq!(
                hits.load(Ordering::SeqCst),
                1,
                "{status_line}: must not reconnect after auth refusal"
            );
            let seen = events.lock().unwrap();
            assert_eq!(seen.len(), 1, "{status_line}: expected one event, got {seen:?}");
            match &seen[0] {
                ServerEvent::Disconnected { reason } => {
                    assert_eq!(reason, "The server refused this key");
                }
                other => panic!("{status_line}: expected Disconnected, got {other:?}"),
            }
        }
    }

    /// X-135: a refused SSE connection emits a classified reason ("connection refused") with no
    /// internal URL or raw `reqwest` text.
    #[tokio::test]
    async fn t58_x135_refused_connection_emits_refused_reason_without_url() {
        let (reserved, addr) = reserve_refused_loopback_port().await;

        let client = PocketClient::new(format!("http://{addr}"), "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let reasons = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let reasons_cb = reasons.clone();

        let loop_task = tokio::spawn(run_sse_loop(
            client,
            "tab-refused".to_string(),
            None,
            rx,
            move |ev| {
                if let ServerEvent::Reconnecting { reason, .. } = ev {
                    reasons_cb.lock().unwrap().push(reason);
                    let _ = tx.send(true);
                }
            },
        ));

        tokio::time::timeout(Duration::from_secs(5), loop_task)
            .await
            .expect("refused SSE connect must fail promptly and stop")
            .unwrap();
        drop(reserved);

        let seen = reasons.lock().unwrap();
        assert_eq!(seen.len(), 1, "expected 1 reconnecting event, got {seen:?}");
        let reason = &seen[0];
        assert!(
            reason.to_ascii_lowercase().contains("refused"),
            "X-135: refused connection must carry refused kind, got {reason:?}"
        );
        assert!(
            !reason.contains("http://") && !reason.to_ascii_lowercase().contains("error sending request"),
            "X-135: reason must not leak URL or reqwest text, got {reason:?}"
        );
    }

    /// The sockets that hold a [`reserve_refused_loopback_port`] port. Drop it to free the port.
    struct RefusedPort {
        _client: tokio::net::TcpStream,
        _server: tokio::net::TcpStream,
        _listener: tokio::net::TcpListener,
    }

    /// Ports below the ephemeral range of Linux (32768-60999), macOS and Windows (49152-65535): the
    /// system never gives one of them to a `bind("127.0.0.1:0")`, which is how every test gets a port.
    const REFUSED_PORTS: std::ops::Range<u16> = 20_000..32_000;

    /// X-212 / X-234, CIFIX-2, CIFIX-3: a loopback port that refuses connections on every system, and
    /// that no parallel test can get while the returned value lives.
    ///
    /// - Refused: a client socket, bound to the port without `SO_REUSEADDR` and connected to a
    ///   local listener, holds it, and nothing listens on it, so a connect gets a reset
    ///   (`ECONNREFUSED`, `WSAECONNREFUSED`). A bound socket that does not listen is refused on Linux
    ///   only: macOS drops the SYN (CI run 3).
    /// - Reserved: a bind without `SO_REUSEADDR` fails with `AddrInUse` on every system. A bind with
    ///   `SO_REUSEADDR` (tokio and std listeners on Unix) passes over a connected socket on macOS
    ///   (BSD `in_pcbbind`, CI run 4), so the port is taken from [`REFUSED_PORTS`], where no
    ///   OS-assigned port is.
    async fn reserve_refused_loopback_port() -> (RefusedPort, std::net::SocketAddr) {
        use std::sync::atomic::{AtomicU32, Ordering};

        static NEXT: AtomicU32 = AtomicU32::new(0);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let span = u32::from(REFUSED_PORTS.end - REFUSED_PORTS.start);
        let seed = std::process::id().wrapping_mul(2_654_435_761)
            ^ std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
        for _ in 0..512 {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let offset = seed.wrapping_add(n.wrapping_mul(7_919)) % span;
            let port = REFUSED_PORTS.start + u16::try_from(offset).unwrap();
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            // In use, in a reserved range (Windows), or in TIME_WAIT: try the next port.
            if socket.bind(std::net::SocketAddr::from(([127, 0, 0, 1], port))).is_err() {
                continue;
            }
            let (client, accepted) =
                tokio::join!(socket.connect(listener.local_addr().unwrap()), listener.accept());
            let client = client.unwrap();
            let addr = client.local_addr().unwrap();
            let reserved = RefusedPort {
                _client: client,
                _server: accepted.unwrap().0,
                _listener: listener,
            };
            return (reserved, addr);
        }
        panic!("no free loopback port in {REFUSED_PORTS:?}");
    }

    /// X-135: `classify_reqwest_error` reports `"refused"` for a closed port, `"timeout"` for a
    /// timed-out request, and recognizes DNS error chains.
    #[tokio::test]
    async fn t58_x135_classify_reqwest_error_distinguishes_refused_timeout_and_dns() {
        use tokio::net::TcpListener;

        // 1) Refused: bound non-listening loopback port -> kind "refused" without port-reuse races.
        let (reserved, closed_addr) = reserve_refused_loopback_port().await;
        // The guard of the reservation, as strong as each system allows (CIFIX-3).
        assert!(
            REFUSED_PORTS.contains(&closed_addr.port()),
            "X-212: the reserved port must lie outside every ephemeral range"
        );
        let plain = tokio::net::TcpSocket::new_v4().unwrap();
        assert_eq!(
            plain
                .bind(closed_addr)
                .expect_err("X-212: reserved refused port must not be reusable by parallel tests")
                .kind(),
            std::io::ErrorKind::AddrInUse,
        );
        // A listener sets `SO_REUSEADDR` on Unix (not on Windows). macOS lets it bind over a connected
        // socket; Linux and Windows do not.
        if !cfg!(target_os = "macos") {
            assert_eq!(
                tokio::net::TcpListener::bind(closed_addr)
                    .await
                    .expect_err("X-212: reserved refused port must not be reusable by a listener")
                    .kind(),
                std::io::ErrorKind::AddrInUse,
            );
        }
        let err = reqwest::Client::new()
            .get(format!("http://{closed_addr}/"))
            .send()
            .await
            .expect_err("closed port must fail");
        drop(reserved);
        let kind = classify_reqwest_error(&err);
        assert_eq!(kind, SseErrorKind::Refused);
        assert_eq!(kind.as_str(), "refused");
        assert_eq!(kind.reason(), "connection refused");

        // 2) Timeout: listening socket that accepts and never responds -> kind "timeout".
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let silent_addr = silent.local_addr().unwrap();
        let hold = tokio::spawn(async move {
            let (_sock, _) = silent.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let timeout_client = reqwest::Client::builder()
            .timeout(Duration::from_millis(80))
            .build()
            .unwrap();
        let err = timeout_client
            .get(format!("http://{silent_addr}/"))
            .send()
            .await
            .expect_err("silent socket must time out");
        hold.abort();
        let kind = classify_reqwest_error(&err);
        assert_eq!(kind, SseErrorKind::Timeout);
        assert_eq!(kind.as_str(), "timeout");
        assert_eq!(kind.reason(), "timed out");

        // 3) DNS text matcher covers platform lookup messages.
        for sample in [
            "dns error: failed to lookup address information: Name or service not known",
            "failed to lookup address information: nodename nor servname provided",
            "no such host",
        ] {
            assert!(
                is_dns_error_text(&sample.to_ascii_lowercase()),
                "expected DNS match for {sample:?}"
            );
        }
        assert_eq!(SseErrorKind::Dns.as_str(), "dns");
        assert_eq!(SseErrorKind::Dns.reason(), "no such host");
    }

    /// P-272: SSE connections request protocol version `p=6` while keeping `embedder=notify` and `c=`,
    /// and attach `&have=<from>.<count>.<key>.<build>` when resuming a kept view.
    #[tokio::test]
    async fn b210a_p272_requests_p6() {
        let (base, requests, server) = t02_event_server(vec![
            Some("event: ping\ndata: {}\n\n"),
            Some("event: closing\ndata: {}\n\n"),
        ])
        .await;
        let client = PocketClient::new(base, "test-tok").unwrap();
        let (tx, rx) = watch::channel(false);
        let link = SseLink::new(Some(7));
        let owner = link.clone();
        let key = order_fingerprint(&[1, 2, 3]);
        let expected_have = format!("0.3.{key}.0123456789abcdef");

        let loop_task = tokio::spawn(run_linked_sse_loop(
            client,
            "tab-p6".to_string(),
            link,
            rx,
            move |ev| match ev {
                ServerEvent::Reconnecting { .. } => {
                    owner.set_have(Some(SseHave {
                        conversation_id: 7,
                        from: 0,
                        count: 3,
                        key: order_fingerprint(&[1, 2, 3]),
                        build: "0123456789abcdef".to_string(),
                    }));
                }
                ServerEvent::Closing => {
                    let _ = tx.send(true);
                }
                _ => {}
            },
        ));

        tokio::time::timeout(Duration::from_secs(5), loop_task)
            .await
            .expect("the SSE loop must reconnect and then stop")
            .unwrap();
        server.abort();

        let requests = requests.lock().unwrap().clone();
        assert_eq!(
            requests,
            vec![
                "GET /api/events?tab=tab-p6&p=6&embedder=notify&c=7 HTTP/1.1".to_string(),
                format!(
                    "GET /api/events?tab=tab-p6&p=6&embedder=notify&c=7&have={expected_have} HTTP/1.1"
                ),
            ]
        );
    }

    /// P-272: `fingerprint_text` and `order_fingerprint` match `pi-pocket/web/text-hash.js`.
    #[test]
    fn b210a_p272_fingerprint_matches_web_reference() {
        assert_eq!(fingerprint_text(""), "wvjl67o803");
        assert_eq!(fingerprint_text("1"), "emhgni9yrs");
        assert_eq!(fingerprint_text("1,2,3"), "kksd0plupn");
        assert_eq!(order_fingerprint(&[1, 2, 3]), "kksd0plupn");
        assert_eq!(order_fingerprint(&[101, 102, 103, 104, 105]), "nidiwx9mbe");
        assert_eq!(
            order_fingerprint(&[42, 43, 44, 45, 46, 47, 48, 49, 50]),
            "256rswhwitl"
        );

        let valid = SseHave {
            conversation_id: 7,
            from: 10,
            count: 50,
            key: "kksd0plupn".to_string(),
            build: "deadbeef01234567".to_string(),
        };
        assert_eq!(
            valid.to_query_value().as_deref(),
            Some("10.50.kksd0plupn.deadbeef01234567")
        );

        // `from >= count` or non-hex build must not produce a query value.
        let invalid_from = SseHave {
            from: 50,
            ..valid.clone()
        };
        assert_eq!(invalid_from.to_query_value(), None);
        let invalid_build = SseHave {
            build: "not-hex!".to_string(),
            ..valid
        };
        assert_eq!(invalid_build.to_query_value(), None);
    }

    /// X-32: one bad item in a `sessions` SSE event is skipped instead of dropping the whole list.
    #[test]
    fn t85_x32_one_bad_session_keeps_the_rest() {
        let json = r#"[
            {"id": 10, "title": "First", "cwd": "/tmp/a", "busy": false},
            {"id": "not-a-number", "title": "Broken"},
            {"id": 20, "title": "Second", "cwd": "/tmp/b", "busy": true}
        ]"#;

        match parse_sse_event("sessions", json).expect("should keep valid sessions") {
            ServerEvent::Sessions(list) => {
                assert_eq!(list.len(), 2);
                assert_eq!(list[0].id, 10);
                assert_eq!(list[0].display_title(), "First");
                assert!(!list[0].busy);
                assert_eq!(list[1].id, 20);
                assert_eq!(list[1].display_title(), "Second");
                assert!(list[1].busy);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("sessions", "{}").is_none());
        assert!(parse_sse_event("sessions", "[{").is_none());
    }

    /// X-32: one bad item in a `users` SSE event is skipped instead of dropping the whole list.
    #[test]
    fn t85_x32_one_bad_user_keeps_the_rest() {
        let json = r#"[
            {"id": "u1", "name": "Ada", "role": "owner", "online": true},
            {"name": 42},
            {"id": "u2", "name": "Bo", "role": "member", "avatar": 1765970000000}
        ]"#;

        match parse_sse_event("users", json).expect("should keep valid users") {
            ServerEvent::Users(list) => {
                assert_eq!(list.len(), 2);
                assert_eq!(list[0].id, "u1");
                assert_eq!(list[0].name, "Ada");
                assert!(list[0].online);
                assert_eq!(list[1].id, "u2");
                assert_eq!(list[1].name, "Bo");
                assert_eq!(list[1].avatar, Some(1_765_970_000_000));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("users", "{}").is_none());
        assert!(parse_sse_event("users", "not json").is_none());
    }

    // T-94: X-211 (tolerant list events), SEC-11 (SSE line and event size limits).

    #[test]
    fn t94_x211_one_bad_model_keeps_the_rest() {
        let json = r#"[
            {"provider": "anthropic", "id": "claude-a", "name": "A", "contextWindow": 200000},
            {"provider": "anthropic", "id": 7},
            {"provider": "openai", "id": "gpt-b", "name": "B", "reasoning": true}
        ]"#;

        match parse_sse_event("models", json).expect("should keep valid models") {
            ServerEvent::Models(list) => {
                let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
                assert_eq!(ids, vec!["claude-a", "gpt-b"]);
                assert_eq!(list[0].context_window, 200_000);
                assert!(list[1].reasoning);
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("models", "{}").is_none());
        assert!(parse_sse_event("models", "[{").is_none());
    }

    #[test]
    fn t94_x211_one_bad_theme_keeps_the_rest() {
        let json = r#"[
            {"id": "lantern", "name": "Lantern", "builtIn": true},
            {"id": 5, "name": "Broken"},
            {"id": "pocket", "name": "Pocket"}
        ]"#;

        match parse_sse_event("themes", json).expect("should keep valid themes") {
            ServerEvent::Themes(list) => {
                let ids: Vec<&str> = list.iter().map(|t| t.id.as_str()).collect();
                assert_eq!(ids, vec!["lantern", "pocket"]);
                assert!(list[0].built_in);
                assert_eq!(list[1].name.as_deref(), Some("Pocket"));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("themes", "{}").is_none());
        assert!(parse_sse_event("themes", "not json").is_none());
    }

    #[test]
    fn t94_x211_one_bad_subagent_keeps_the_rest() {
        let json = r#"[
            {"id": 11, "name": "scout", "conversationId": 3, "busy": true},
            {"id": "eleven", "conversationId": 3},
            {"id": 12, "name": "tester", "conversationId": 3}
        ]"#;

        match parse_sse_event("subagents", json).expect("should keep valid subagents") {
            ServerEvent::SubagentsBoardLoaded(list) => {
                let ids: Vec<ConversationId> = list.iter().map(|s| s.id).collect();
                assert_eq!(ids, vec![11, 12]);
                assert_eq!(list[0].name, "scout");
                assert!(list[0].busy);
                assert_eq!(list[1].name, "tester");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        assert!(parse_sse_event("subagents", "{}").is_none());
        assert!(parse_sse_event("subagents", "[{").is_none());
    }

    /// Feeds `bytes` in chunks of 64 KiB, as a network stream does.
    fn t94_feed(parser: &mut SseParser, bytes: &[u8]) -> Vec<SseFrame> {
        let mut frames = Vec::new();
        for chunk in bytes.chunks(64 * 1024) {
            frames.extend(parser.push_bytes(chunk));
        }
        frames
    }

    /// SEC-11: a line above the limit is dropped with its event; it does not stay in memory, and
    /// the next event on the same stream still arrives.
    #[test]
    fn t94_sec11_oversized_sse_line_is_dropped_and_stream_continues() {
        let mut parser = SseParser::new();
        let mut frames = t94_feed(&mut parser, b"event: notice\ndata: ");
        let filler = vec![b'x'; 1024 * 1024];
        let mut peak = 0usize;
        for _ in 0..17 {
            frames.extend(t94_feed(&mut parser, &filler));
            peak = peak.max(parser.line_buf.len());
        }
        assert!(
            peak <= 16 * 1024 * 1024,
            "the line buffer grew to {peak} bytes"
        );
        frames.extend(t94_feed(&mut parser, b"\n\n"));
        frames.extend(t94_feed(
            &mut parser,
            b"event: closing\ndata: {}\n\nevent: memory\ndata: 1\n\n",
        ));

        let names: Vec<&str> = frames.iter().map(|f| f.event.as_str()).collect();
        assert_eq!(names, vec!["closing", "memory"], "frames: {}", frames.len());
        assert!(frames.iter().all(|f| f.data.len() < 16));
        assert!(parser.line_buf.capacity() <= 16 * 1024 * 1024 + 64 * 1024);
    }

    /// SEC-11: an event whose data lines together pass the limit is dropped; the stream goes on.
    #[test]
    fn t94_sec11_oversized_sse_event_is_dropped_and_stream_continues() {
        let mut parser = SseParser::new();
        let mut line = b"data: ".to_vec();
        line.extend(std::iter::repeat_n(b'y', 1024 * 1024));
        line.push(b'\n');
        let mut frames = t94_feed(&mut parser, b"event: view\n");
        let mut peak = 0usize;
        for _ in 0..17 {
            frames.extend(t94_feed(&mut parser, &line));
            peak = peak.max(parser.data_lines.iter().map(String::len).sum());
        }
        assert!(peak <= 16 * 1024 * 1024, "the event grew to {peak} bytes");
        frames.extend(t94_feed(&mut parser, b"\nevent: closing\ndata: {}\n\n"));

        let names: Vec<&str> = frames.iter().map(|f| f.event.as_str()).collect();
        assert_eq!(names, vec!["closing"], "frames: {}", frames.len());
    }

    /// SEC-11: an event just under the limit still arrives whole.
    #[test]
    fn t94_sec11_large_event_under_the_limit_is_kept() {
        let mut parser = SseParser::new();
        let mut raw = b"event: view\ndata: ".to_vec();
        raw.extend(std::iter::repeat_n(b'z', 8 * 1024 * 1024));
        raw.extend_from_slice(b"\ndata: ");
        raw.extend(std::iter::repeat_n(b'z', 7 * 1024 * 1024));
        raw.extend_from_slice(b"\n\n");
        let frames = t94_feed(&mut parser, &raw);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].event, "view");
        assert_eq!(frames[0].data.len(), 15 * 1024 * 1024 + 1);
    }
}
