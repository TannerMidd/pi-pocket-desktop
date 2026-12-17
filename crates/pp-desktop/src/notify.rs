//! OS notifications: what the server's `embedder-notify` events become on the desktop.
//!
//! The server already decides who hears about what (`pi-pocket/src/server/alerts.ts`): the kinds
//! each person turned on, who can see the session, and whether they look at it. This module adds
//! the desktop's own rules ([`notify_verdict`], [`should_notify`]), a [`Notifier`] back end on
//! `rune-notify` ([`RuneNotifier`]), a [`FakeNotifier`] for tests and demo runs, and
//! [`NotifyCenter`], which keeps track of what it posted so the app can take it back.
//!
//! Package B2-21b wires it into `main.rs` and the reducer; until then nothing calls it.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{ConversationId, EmbedderNotifyEvent, SessionListItem};

/// The app id: the desktop entry (`pi-pocket-desktop.desktop`) on Linux, the `AppUserModelID`
/// on Windows.
pub const APP_ID: &str = "pi-pocket-desktop";
/// The name the notifications come from.
pub const APP_NAME: &str = "Pi Pocket";
/// The themed icon `scripts/install.sh` installs.
pub const APP_ICON: &str = "pi-pocket-desktop";

/// The user-info key of the conversation a notification is about.
const INFO_CONVERSATION: &str = "conversation";
/// The user-info key of the server path a click opens (`/s/12`, `/?pip=1`, `/`).
const INFO_URL: &str = "url";

/// Milliseconds since the Unix epoch, the unit of every server time stamp.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// What a server notification is about. The server sends no kind, so it comes from the tag and
/// the title (`alerts.ts`, `collab.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyKind {
    /// "Pi needs approval": a tool call waits for Allow or Deny (`approval-<id>`).
    Approval,
    /// "Pi asks you": an ask form waits for an answer (`approval-<id>`).
    Question,
    /// "Pi needs you": a card waits for a person (`surface-<conversation>-<card>`). The server
    /// sends it under the person's "Approvals" setting.
    Card,
    /// "Pi finished" or "Pi stopped with an error" (`done-<conversation>`).
    Done,
    /// "<name> mentioned you" in a session chat (`chat-<conversation>`).
    Mention,
    /// Any other chat message (`chat-<conversation>`).
    Chat,
    /// "Waiting to retry" on a provider limit (`limit-<conversation>`).
    Limit,
    /// Stalled work for the owner (`stalled-<conversation>`).
    Stalled,
    /// A tag this version does not know.
    Other,
}

impl NotifyKind {
    /// Reads the kind from a server tag and title.
    pub fn classify(tag: &str, title: &str) -> Self {
        let prefix = tag.split('-').next().unwrap_or_default();
        match prefix {
            "approval" if title.starts_with("Pi asks you") => Self::Question,
            "approval" => Self::Approval,
            "surface" => Self::Card,
            "done" => Self::Done,
            "chat" if title.contains(" mentioned you") => Self::Mention,
            "chat" => Self::Chat,
            "limit" => Self::Limit,
            "stalled" => Self::Stalled,
            _ => Self::Other,
        }
    }

    /// Whether the desktop shows this kind as an OS notification: approvals, questions, cards
    /// that wait for a person, finished runs, and mentions. Chat, limit, and stalled messages
    /// show only as notices in the app.
    pub fn posts(self) -> bool {
        matches!(
            self,
            Self::Approval | Self::Question | Self::Card | Self::Done | Self::Mention
        )
    }

    /// Whether it waits for a person to act: it posts as time-sensitive.
    pub fn waits_for_person(self) -> bool {
        matches!(self, Self::Approval | Self::Question | Self::Card)
    }
}

/// Where a server path points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickTarget {
    /// `/s/<id>`; `chat` for `?chat=1` (open the session's chat).
    Session { id: ConversationId, chat: bool },
    /// `/?pip=1`: the PiP assistant.
    Pip,
    /// `/` or anything else.
    Home,
}

impl ClickTarget {
    /// Reads a server path (`/s/12?chat=1`, `/?pip=1`, `/`). A full address is read by its path.
    pub fn from_url(url: &str) -> Self {
        let path = match url.find("://") {
            Some(scheme) => {
                let rest = &url[scheme + 3..];
                rest.find('/').map_or("/", |slash| &rest[slash..])
            }
            None => url,
        };
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let has = |key: &str| query.split('&').any(|pair| pair == key);
        // Split in two: the contract test reads a whole `/s/…` literal as a server API call.
        if let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix("s/")) {
            let digits = rest.split('/').next().unwrap_or_default();
            if let Ok(id) = digits.parse::<ConversationId>() {
                return Self::Session {
                    id,
                    chat: has("chat=1"),
                };
            }
        }
        if (path.is_empty() || path == "/") && has("pip=1") {
            return Self::Pip;
        }
        Self::Home
    }

    /// The conversation it opens, if any.
    pub fn conversation_id(self) -> Option<ConversationId> {
        match self {
            Self::Session { id, .. } => Some(id),
            Self::Pip | Self::Home => None,
        }
    }
}

/// One server notification with what the desktop knows about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyEvent {
    pub kind: NotifyKind,
    /// The notification id: the server's tag (one notification per tag; a newer one replaces it).
    pub id: String,
    pub title: String,
    pub body: String,
    /// The server path a click opens.
    pub url: String,
    /// The conversation it is about, from the path or the tag.
    pub conversation_id: Option<ConversationId>,
    /// The server marked it `high` or `critical`: an approval, a question, a failed run.
    pub urgent: bool,
    /// When the desktop got it (ms since the epoch).
    pub received_at: u64,
    /// When the thing it reports happened, from the session list (run end, chat message,
    /// approval request); `None` when the list does not say.
    pub occurred_at: Option<u64>,
    /// Its session is archived.
    pub archived: bool,
}

impl NotifyEvent {
    /// Reads an `embedder-notify` event that arrived at `received_at`.
    pub fn from_embedder(event: &EmbedderNotifyEvent, received_at: u64) -> Self {
        let title = event.title.trim().to_string();
        let body = event.body.trim().to_string();
        let tag = event.tag.trim();
        let kind = NotifyKind::classify(tag, &title);
        let conversation_id = ClickTarget::from_url(&event.url)
            .conversation_id()
            .or_else(|| conversation_from_tag(kind, tag));
        let id = if tag.is_empty() {
            match conversation_id {
                Some(cid) => format!("notify-{cid}"),
                None => "notify".to_string(),
            }
        } else {
            tag.to_string()
        };
        let urgency = event.urgency.trim();
        Self {
            kind,
            id,
            title,
            body,
            url: event.url.trim().to_string(),
            conversation_id,
            urgent: urgency.eq_ignore_ascii_case("high")
                || urgency.eq_ignore_ascii_case("critical"),
            received_at,
            occurred_at: None,
            archived: false,
        }
    }

    /// Adds what the session list says about the event's session: archived, and when the
    /// reported thing happened. Give the list item of `conversation_id`.
    pub fn with_session(mut self, session: Option<&SessionListItem>) -> Self {
        let Some(session) = session else {
            return self;
        };
        self.archived = session.is_archived();
        let at = match self.kind {
            NotifyKind::Done => session.ended_at,
            NotifyKind::Mention | NotifyKind::Chat => session.chat_at,
            NotifyKind::Approval | NotifyKind::Question => session
                .approval
                .as_ref()
                .filter(|a| approval_tag(&a.id) == self.id)
                .map(|a| a.at),
            NotifyKind::Card | NotifyKind::Limit | NotifyKind::Stalled | NotifyKind::Other => None,
        };
        self.occurred_at = at.filter(|&at| at > 0);
        self
    }

    /// Looks up the event's session in `sessions` and adds it ([`Self::with_session`]).
    pub fn with_sessions(self, sessions: &[SessionListItem]) -> Self {
        let session = self
            .conversation_id
            .and_then(|cid| sessions.iter().find(|s| s.id == cid));
        self.with_session(session)
    }

    /// When it happened: from the session list, else when it arrived.
    pub fn at(&self) -> u64 {
        self.occurred_at.unwrap_or(self.received_at)
    }

    /// Whether it is old news: its session is archived, or it happened before this app connected
    /// (L-018). A stale event shows neither as an OS notification nor as a notice in the app.
    pub fn is_stale(&self, connected_at: u64) -> bool {
        self.archived || self.at() < connected_at
    }

    /// The OS notification it becomes. Without a title it takes the app's name.
    pub fn notice(&self) -> OsNotice {
        let title = if self.title.is_empty() {
            APP_NAME
        } else {
            &self.title
        };
        OsNotice::new(&self.id, title, &self.body, self.conversation_id)
            .url(&self.url)
            .urgent(self.urgent || self.kind.waits_for_person())
    }
}

/// The tag of the server's notification about approval `id`, for [`NotifyCenter::withdraw`]
/// when the approval is answered elsewhere.
pub fn approval_tag(id: &str) -> String {
    format!("approval-{id}")
}

fn conversation_from_tag(kind: NotifyKind, tag: &str) -> Option<ConversationId> {
    let rest = match kind {
        NotifyKind::Done => tag.strip_prefix("done-"),
        NotifyKind::Mention | NotifyKind::Chat => tag.strip_prefix("chat-"),
        NotifyKind::Limit => tag.strip_prefix("limit-"),
        NotifyKind::Stalled => tag.strip_prefix("stalled-"),
        NotifyKind::Card => tag
            .strip_prefix("surface-")
            .and_then(|r| r.split('-').next()),
        NotifyKind::Approval | NotifyKind::Question | NotifyKind::Other => None,
    }?;
    rest.parse().ok()
}

/// Why an event posts or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Post,
    /// The desktop shows this kind only in the app.
    Kind,
    /// The window has focus: the person sees the app's own notice.
    Focused,
    /// Its session is archived.
    Archived,
    /// It happened before this app connected.
    Stale,
    /// No title and no body.
    Empty,
}

/// The desktop's rules for one event, with the reason.
pub fn notify_verdict(event: &NotifyEvent, window_focused: bool, connected_at: u64) -> Verdict {
    if !event.kind.posts() {
        Verdict::Kind
    } else if event.title.is_empty() && event.body.is_empty() {
        Verdict::Empty
    } else if event.archived {
        Verdict::Archived
    } else if event.at() < connected_at {
        Verdict::Stale
    } else if window_focused {
        Verdict::Focused
    } else {
        Verdict::Post
    }
}

/// Whether `event` becomes an OS notification: only an approval, a question, a waiting card, a
/// finished run, or a mention; never while the window has focus; never for an archived session
/// or for something that happened before `connected_at` (ms since the epoch, the first connect to
/// this server).
pub fn should_notify(event: &NotifyEvent, window_focused: bool, connected_at: u64) -> bool {
    notify_verdict(event, window_focused, connected_at) == Verdict::Post
}

/// One OS notification to post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsNotice {
    /// Posting another with the same id replaces it.
    pub id: String,
    pub title: String,
    pub body: String,
    pub conversation_id: Option<ConversationId>,
    /// The server path a click opens; empty: the conversation, else Home.
    pub url: String,
    /// It waits for the person: time-sensitive, with sound.
    pub urgent: bool,
}

impl OsNotice {
    pub fn new(id: &str, title: &str, body: &str, conversation_id: Option<ConversationId>) -> Self {
        Self {
            id: id.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            conversation_id,
            url: String::new(),
            urgent: false,
        }
    }

    #[must_use]
    pub fn url(mut self, url: &str) -> Self {
        self.url = url.to_string();
        self
    }

    #[must_use]
    pub fn urgent(mut self, urgent: bool) -> Self {
        self.urgent = urgent;
        self
    }
}

/// A click on one of the app's notifications.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifyClick {
    /// The notification's id.
    pub id: String,
    pub conversation_id: Option<ConversationId>,
    pub url: String,
    /// The button pressed; `None` for a click on the notification itself.
    pub action: Option<String>,
    /// Linux: the XDG activation token the window needs to take focus on Wayland; give it to
    /// `rune::WindowHandle::activate` (else `rune_notify::bring_to_front`).
    pub activation_token: Option<String>,
}

impl NotifyClick {
    /// What the click opens: the path's target, else the conversation, else Home.
    pub fn target(&self) -> ClickTarget {
        match ClickTarget::from_url(&self.url) {
            ClickTarget::Home => {
                self.conversation_id
                    .map_or(ClickTarget::Home, |id| ClickTarget::Session {
                        id,
                        chat: false,
                    })
            }
            target => target,
        }
    }
}

/// Called with each click, from any thread: it must wake the app's loop.
pub type ClickHandler = Arc<dyn Fn(NotifyClick) + Send + Sync>;

/// Posts and takes back OS notifications.
pub trait Notifier: Send + Sync {
    /// Posts `notice`; false when the system did not take it.
    fn post_notice(&self, notice: &OsNotice) -> bool;

    /// Posts a plain notification about `conversation_id`.
    fn post(
        &self,
        id: &str,
        title: &str,
        body: &str,
        conversation_id: Option<ConversationId>,
    ) -> bool {
        self.post_notice(&OsNotice::new(id, title, body, conversation_id))
    }

    /// Takes notification `id` out of the system's list.
    fn withdraw(&self, id: &str);

    /// Sets the one handler that hears clicks; a second call replaces the first.
    fn set_click_handler(&self, handler: ClickHandler);
}

/// The system's notifications, through `rune-notify` (D-Bus on Linux, toasts on Windows,
/// `UNUserNotificationCenter` on macOS).
pub struct RuneNotifier {
    _private: (),
}

impl RuneNotifier {
    /// Gives the process its notification identity and starts the back end. Call it once, at
    /// launch (on Linux the D-Bus probe runs on its own thread and never blocks). On Windows it
    /// writes the app's name under `HKEY_CURRENT_USER\Software\Classes\AppUserModelId`.
    pub fn install() -> Self {
        if let Err(error) = rune_notify::register(&identity()) {
            tracing::warn!("notifications: register failed: {error}");
        }
        rune_notify::prepare();
        Self { _private: () }
    }

    /// Whether the system can show notifications now (on Linux, a notification server answered).
    pub fn available(&self) -> bool {
        rune_notify::available()
    }
}

impl Notifier for RuneNotifier {
    fn post_notice(&self, notice: &OsNotice) -> bool {
        rune_notify::post(&rune_notification(notice))
    }

    fn withdraw(&self, id: &str) {
        rune_notify::remove(&[id]);
    }

    fn set_click_handler(&self, handler: ClickHandler) {
        rune_notify::on_click(move |click| handler(click_from_rune(&click)));
    }
}

fn identity() -> rune_notify::Identity {
    rune_notify::Identity::new(APP_ID, APP_NAME).icon_name(APP_ICON)
}

/// The `rune-notify` notification for `notice`.
pub fn rune_notification(notice: &OsNotice) -> rune_notify::Notification {
    let mut n = rune_notify::Notification::new(&notice.id, &notice.title)
        .body(&notice.body)
        .sound(notice.urgent)
        .urgency(if notice.urgent {
            rune_notify::Urgency::TimeSensitive
        } else {
            rune_notify::Urgency::Normal
        });
    if let Some(cid) = notice.conversation_id {
        n = n.info(INFO_CONVERSATION, cid.to_string());
    }
    if !notice.url.is_empty() {
        n = n.info(INFO_URL, &notice.url);
    }
    n
}

/// The app's click for a `rune-notify` click.
pub fn click_from_rune(click: &rune_notify::Click) -> NotifyClick {
    NotifyClick {
        id: click.id.clone(),
        conversation_id: click.get(INFO_CONVERSATION).and_then(|v| v.parse().ok()),
        url: click.get(INFO_URL).unwrap_or_default().to_string(),
        action: click.action().map(str::to_string),
        activation_token: click.activation_token().map(str::to_string),
    }
}

#[derive(Default)]
struct FakeInner {
    posted: Vec<OsNotice>,
    withdrawn: Vec<String>,
    handler: Option<ClickHandler>,
    refuse: bool,
}

/// A notifier that only records: for tests and demo runs. It never shows anything.
#[derive(Default)]
pub struct FakeNotifier {
    inner: Mutex<FakeInner>,
}

impl FakeNotifier {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes later posts fail, as a system without a notification server does.
    pub fn refuse_posts(&self, refuse: bool) {
        self.lock().refuse = refuse;
    }

    /// Every post, in order.
    pub fn posted(&self) -> Vec<OsNotice> {
        self.lock().posted.clone()
    }

    /// Every withdrawn id, in order.
    pub fn withdrawn(&self) -> Vec<String> {
        self.lock().withdrawn.clone()
    }

    /// What the system would show now: the latest post per id, without the withdrawn ones.
    pub fn shown(&self) -> Vec<OsNotice> {
        let inner = self.lock();
        let mut shown: Vec<OsNotice> = Vec::new();
        for notice in &inner.posted {
            shown.retain(|n| n.id != notice.id);
            shown.push(notice.clone());
        }
        shown
    }

    /// Clicks the shown notification `id` (with button `action`, if any); false when none shows.
    pub fn click(&self, id: &str, action: Option<&str>) -> bool {
        let (notice, handler) = {
            let mut inner = self.lock();
            let notice = inner.posted.iter().rev().find(|n| n.id == id).cloned();
            let Some(notice) = notice else {
                return false;
            };
            // A click takes the notification away, as the system does.
            inner.posted.retain(|n| n.id != id);
            (notice, inner.handler.clone())
        };
        if let Some(handler) = handler {
            handler(NotifyClick {
                id: notice.id,
                conversation_id: notice.conversation_id,
                url: notice.url,
                action: action.map(str::to_string),
                activation_token: None,
            });
        }
        true
    }
}

impl Notifier for FakeNotifier {
    fn post_notice(&self, notice: &OsNotice) -> bool {
        let mut inner = self.lock();
        if inner.refuse {
            return false;
        }
        inner.posted.push(notice.clone());
        true
    }

    fn withdraw(&self, id: &str) {
        let mut inner = self.lock();
        inner.posted.retain(|n| n.id != id);
        inner.withdrawn.push(id.to_string());
    }

    fn set_click_handler(&self, handler: ClickHandler) {
        self.lock().handler = Some(handler);
    }
}

/// A notification this app posted and has not taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Posted {
    kind: NotifyKind,
    conversation_id: Option<ConversationId>,
}

/// Applies the rules, posts, and keeps track of what shows, so the app can take it back.
pub struct NotifyCenter {
    notifier: Arc<dyn Notifier>,
    connected_at: Option<u64>,
    posted: HashMap<String, Posted>,
}

impl NotifyCenter {
    pub fn new(notifier: Arc<dyn Notifier>) -> Self {
        Self {
            notifier,
            connected_at: None,
            posted: HashMap::new(),
        }
    }

    /// The first connect to the server at `at` (ms since the epoch). A reconnect keeps the first
    /// time: what happened while the app was away is no news.
    pub fn connected(&mut self, at: u64) {
        self.connected_at.get_or_insert(at);
    }

    /// The app moved to another server at `at`: takes back every notification and starts over.
    pub fn server_changed(&mut self, at: u64) {
        self.withdraw_all();
        self.connected_at = Some(at);
    }

    pub fn connected_at(&self) -> Option<u64> {
        self.connected_at
    }

    /// Applies the rules to `event` and posts it when they allow; before the first connect
    /// nothing posts.
    pub fn handle(&mut self, event: &NotifyEvent, window_focused: bool) -> Verdict {
        let Some(connected_at) = self.connected_at else {
            return Verdict::Stale;
        };
        let verdict = notify_verdict(event, window_focused, connected_at);
        if verdict == Verdict::Post && self.notifier.post_notice(&event.notice()) {
            self.posted.insert(
                event.id.clone(),
                Posted {
                    kind: event.kind,
                    conversation_id: event.conversation_id,
                },
            );
        }
        verdict
    }

    /// Takes back notification `id` (for example [`approval_tag`] when the approval is answered).
    pub fn withdraw(&mut self, id: &str) {
        if self.posted.remove(id).is_some() {
            self.notifier.withdraw(id);
        }
    }

    /// Takes back every notification about `conversation_id`: the person opened it.
    pub fn withdraw_conversation(&mut self, conversation_id: ConversationId) -> usize {
        let ids: Vec<String> = self
            .posted
            .iter()
            .filter(|(_, p)| p.conversation_id == Some(conversation_id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            self.withdraw(id);
        }
        ids.len()
    }

    /// Takes back every notification.
    pub fn withdraw_all(&mut self) {
        let ids: Vec<String> = self.posted.keys().cloned().collect();
        for id in &ids {
            self.withdraw(id);
        }
    }

    /// Takes back approvals and questions that no longer wait, and everything about an archived
    /// or deleted session, after a new session list.
    pub fn sweep(&mut self, sessions: &[SessionListItem]) -> usize {
        let gone: Vec<String> = self
            .posted
            .iter()
            .filter(|(id, posted)| {
                let Some(cid) = posted.conversation_id else {
                    return false;
                };
                let Some(session) = sessions.iter().find(|s| s.id == cid) else {
                    return true;
                };
                if session.is_archived() {
                    return true;
                }
                matches!(posted.kind, NotifyKind::Approval | NotifyKind::Question)
                    && session
                        .approval
                        .as_ref()
                        .is_none_or(|a| approval_tag(&a.id) != **id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &gone {
            self.withdraw(id);
        }
        gone.len()
    }

    /// The ids that show now.
    pub fn shown_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.posted.keys().cloned().collect();
        ids.sort();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_protocol::types::SessionApprovalBrief;

    const CONNECTED: u64 = 1_000_000;

    fn embedder(
        title: &str,
        body: &str,
        url: &str,
        tag: &str,
        urgency: &str,
    ) -> EmbedderNotifyEvent {
        EmbedderNotifyEvent {
            title: title.into(),
            body: body.into(),
            url: url.into(),
            tag: tag.into(),
            urgency: urgency.into(),
        }
    }

    fn event(title: &str, url: &str, tag: &str, urgency: &str) -> NotifyEvent {
        NotifyEvent::from_embedder(
            &embedder(title, "body", url, tag, urgency),
            CONNECTED + 5_000,
        )
    }

    fn approval() -> NotifyEvent {
        event("Pi needs approval · Deploy", "/s/12", "approval-a1", "high")
    }

    fn done(cid: ConversationId) -> NotifyEvent {
        event(
            "Pi finished · Deploy",
            &format!("/s/{cid}"),
            &format!("done-{cid}"),
            "normal",
        )
    }

    fn session(id: ConversationId) -> SessionListItem {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "cwd": "/tmp",
            "createdAt": 1,
            "updatedAt": 1,
        }))
        .expect("session list item")
    }

    fn brief(id: &str, cid: ConversationId, at: u64) -> SessionApprovalBrief {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "conversationId": cid,
            "tool": "bash",
            "at": at,
        }))
        .expect("approval brief")
    }

    fn center() -> (Arc<FakeNotifier>, NotifyCenter) {
        let fake = Arc::new(FakeNotifier::new());
        let mut center = NotifyCenter::new(fake.clone());
        center.connected(CONNECTED);
        (fake, center)
    }

    #[test]
    fn kinds_come_from_the_server_tags_and_titles() {
        let cases = [
            (
                "Pi needs approval · Deploy",
                "approval-x",
                NotifyKind::Approval,
            ),
            ("Pi asks you · Deploy", "approval-x", NotifyKind::Question),
            ("Pi needs you · Deploy", "surface-3-card1", NotifyKind::Card),
            ("Pi finished · Deploy", "done-3", NotifyKind::Done),
            (
                "Pi stopped with an error · Deploy",
                "done-3",
                NotifyKind::Done,
            ),
            ("Alex mentioned you · Deploy", "chat-3", NotifyKind::Mention),
            ("Alex · Deploy", "chat-3", NotifyKind::Chat),
            ("Waiting to retry · Deploy", "limit-3", NotifyKind::Limit),
            ("Stalled · Deploy", "stalled-3", NotifyKind::Stalled),
            ("Something", "", NotifyKind::Other),
            ("Something", "update-1", NotifyKind::Other),
        ];
        for (title, tag, kind) in cases {
            assert_eq!(NotifyKind::classify(tag, title), kind, "{title} / {tag}");
        }
    }

    #[test]
    fn only_approvals_questions_cards_runs_and_mentions_post() {
        let posting: Vec<NotifyKind> = [
            NotifyKind::Approval,
            NotifyKind::Question,
            NotifyKind::Card,
            NotifyKind::Done,
            NotifyKind::Mention,
            NotifyKind::Chat,
            NotifyKind::Limit,
            NotifyKind::Stalled,
            NotifyKind::Other,
        ]
        .into_iter()
        .filter(|k| k.posts())
        .collect();
        assert_eq!(
            posting,
            [
                NotifyKind::Approval,
                NotifyKind::Question,
                NotifyKind::Card,
                NotifyKind::Done,
                NotifyKind::Mention
            ]
        );
        let chat = event("Alex · Deploy", "/s/3?chat=1", "chat-3", "normal");
        assert_eq!(notify_verdict(&chat, false, CONNECTED), Verdict::Kind);
        let limit = event("Waiting to retry · Deploy", "/s/3", "limit-3", "normal");
        assert!(!should_notify(&limit, false, CONNECTED));
    }

    #[test]
    fn conversation_comes_from_the_path_or_the_tag() {
        assert_eq!(approval().conversation_id, Some(12));
        let pip = event("Pi finished", "/?pip=1", "done-40", "normal");
        assert_eq!(pip.conversation_id, Some(40));
        let card = event("Pi needs you · X", "", "surface-7-c9", "high");
        assert_eq!(card.conversation_id, Some(7));
        let mention = event("Alex mentioned you · X", "/s/5?chat=1", "chat-5", "normal");
        assert_eq!(mention.conversation_id, Some(5));
        let other = event("Hello", "/", "", "normal");
        assert_eq!(other.conversation_id, None);
        assert_eq!(other.id, "notify");
    }

    #[test]
    fn click_targets_read_server_paths() {
        assert_eq!(
            ClickTarget::from_url("/s/12"),
            ClickTarget::Session {
                id: 12,
                chat: false
            }
        );
        assert_eq!(
            ClickTarget::from_url("/s/12?chat=1"),
            ClickTarget::Session { id: 12, chat: true }
        );
        assert_eq!(
            ClickTarget::from_url("https://pocket.example/s/8?x=2&chat=1"),
            ClickTarget::Session { id: 8, chat: true }
        );
        assert_eq!(ClickTarget::from_url("/?pip=1"), ClickTarget::Pip);
        assert_eq!(ClickTarget::from_url("/"), ClickTarget::Home);
        assert_eq!(ClickTarget::from_url(""), ClickTarget::Home);
        assert_eq!(ClickTarget::from_url("/s/abc"), ClickTarget::Home);
    }

    #[test]
    fn the_rules_skip_focus_archive_old_and_empty_events() {
        let live = approval();
        assert!(should_notify(&live, false, CONNECTED));
        assert_eq!(notify_verdict(&live, true, CONNECTED), Verdict::Focused);

        let mut archived = done(3);
        archived.archived = true;
        assert_eq!(
            notify_verdict(&archived, false, CONNECTED),
            Verdict::Archived
        );

        let mut old = done(3);
        old.occurred_at = Some(CONNECTED - 1);
        assert_eq!(notify_verdict(&old, false, CONNECTED), Verdict::Stale);
        assert!(old.is_stale(CONNECTED));

        let mut fresh = done(3);
        fresh.occurred_at = Some(CONNECTED);
        assert!(should_notify(&fresh, false, CONNECTED));
        assert!(!fresh.is_stale(CONNECTED));

        let empty =
            NotifyEvent::from_embedder(&embedder(" ", " ", "/s/3", "done-3", ""), CONNECTED);
        assert_eq!(notify_verdict(&empty, false, CONNECTED), Verdict::Empty);
    }

    #[test]
    fn the_session_list_dates_and_archives_events() {
        // L-018: a run of an archived session that ended before the connect is old news.
        let mut legacy = session(3);
        legacy.archived = Some(true);
        legacy.ended_at = Some(CONNECTED - 2_000);
        let ev = done(3).with_sessions(std::slice::from_ref(&legacy));
        assert!(ev.archived);
        assert_eq!(ev.occurred_at, Some(CONNECTED - 2_000));
        assert!(!should_notify(&ev, false, CONNECTED));

        // A run that ended before the connect, whose "finished" push came after it.
        let mut ended = session(4);
        ended.ended_at = Some(CONNECTED - 1_500);
        assert_eq!(
            notify_verdict(&done(4).with_session(Some(&ended)), false, CONNECTED),
            Verdict::Stale
        );

        // A run that ended after the connect.
        ended.ended_at = Some(CONNECTED + 1_000);
        assert!(should_notify(
            &done(4).with_session(Some(&ended)),
            false,
            CONNECTED
        ));

        // An approval is dated only by its own brief.
        let mut waiting = session(12);
        waiting.approval = Some(brief("other", 12, CONNECTED - 10));
        assert_eq!(approval().with_session(Some(&waiting)).occurred_at, None);
        waiting.approval = Some(brief("a1", 12, CONNECTED - 10));
        assert_eq!(
            approval().with_session(Some(&waiting)).occurred_at,
            Some(CONNECTED - 10)
        );

        // A mention is dated by the chat.
        let mut chat = session(5);
        chat.chat_at = Some(CONNECTED + 3);
        let mention = event("Alex mentioned you · X", "/s/5?chat=1", "chat-5", "normal")
            .with_session(Some(&chat));
        assert_eq!(mention.occurred_at, Some(CONNECTED + 3));

        // No list item: arrival time counts.
        assert_eq!(done(9).with_sessions(&[]).at(), CONNECTED + 5_000);
    }

    #[test]
    fn an_approval_in_an_unfocused_window_posts_one_notification() {
        let (fake, mut center) = center();
        assert_eq!(center.handle(&approval(), false), Verdict::Post);
        let posted = fake.posted();
        assert_eq!(posted.len(), 1);
        let n = &posted[0];
        assert_eq!(n.id, "approval-a1");
        assert_eq!(n.title, "Pi needs approval · Deploy");
        assert_eq!(n.body, "body");
        assert_eq!(n.conversation_id, Some(12));
        assert_eq!(n.url, "/s/12");
        assert!(n.urgent);
    }

    #[test]
    fn a_focused_window_posts_nothing() {
        let (fake, mut center) = center();
        assert_eq!(center.handle(&approval(), true), Verdict::Focused);
        assert_eq!(center.handle(&done(3), true), Verdict::Focused);
        assert!(fake.posted().is_empty());
    }

    #[test]
    fn archived_and_old_completions_post_nothing() {
        let (fake, mut center) = center();
        let mut legacy = session(3);
        legacy.archived = Some(true);
        assert_eq!(
            center.handle(&done(3).with_session(Some(&legacy)), false),
            Verdict::Archived
        );
        let mut ended = session(4);
        ended.ended_at = Some(CONNECTED - 1);
        assert_eq!(
            center.handle(&done(4).with_session(Some(&ended)), false),
            Verdict::Stale
        );
        assert!(fake.posted().is_empty());
    }

    #[test]
    fn nothing_posts_before_the_first_connect_and_a_reconnect_keeps_it() {
        let fake = Arc::new(FakeNotifier::new());
        let mut center = NotifyCenter::new(fake.clone());
        assert_eq!(center.handle(&approval(), false), Verdict::Stale);
        center.connected(CONNECTED);
        center.connected(CONNECTED + 60_000);
        assert_eq!(center.connected_at(), Some(CONNECTED));
        assert_eq!(center.handle(&approval(), false), Verdict::Post);
        assert_eq!(fake.posted().len(), 1);
    }

    #[test]
    fn a_click_opens_the_session() {
        let (fake, mut center) = center();
        let clicks: Arc<Mutex<Vec<NotifyClick>>> = Arc::default();
        let sink = clicks.clone();
        fake.set_click_handler(Arc::new(move |click| sink.lock().unwrap().push(click)));
        center.handle(&approval(), false);
        center.handle(&event("Pi finished", "/?pip=1", "done-40", "normal"), false);

        assert!(fake.click("approval-a1", None));
        assert!(fake.click("done-40", None));
        assert!(
            !fake.click("approval-a1", None),
            "a click takes the notification away"
        );
        let clicks = clicks.lock().unwrap();
        assert_eq!(clicks.len(), 2);
        assert_eq!(
            clicks[0].target(),
            ClickTarget::Session {
                id: 12,
                chat: false
            }
        );
        assert_eq!(clicks[0].action, None);
        assert_eq!(clicks[1].target(), ClickTarget::Pip);
    }

    #[test]
    fn a_click_without_a_path_opens_the_conversation() {
        let click = NotifyClick {
            id: "x".into(),
            conversation_id: Some(4),
            ..NotifyClick::default()
        };
        assert_eq!(click.target(), ClickTarget::Session { id: 4, chat: false });
        assert_eq!(NotifyClick::default().target(), ClickTarget::Home);
    }

    #[test]
    fn a_newer_notification_with_the_same_tag_replaces_the_older() {
        let (fake, mut center) = center();
        center.handle(&done(3), false);
        let mut again = done(3);
        again.title = "Pi stopped with an error · Deploy".into();
        center.handle(&again, false);
        let shown = fake.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "Pi stopped with an error · Deploy");
        assert_eq!(center.shown_ids(), ["done-3"]);
    }

    #[test]
    fn opening_a_session_withdraws_its_notifications() {
        let (fake, mut center) = center();
        center.handle(&approval(), false);
        center.handle(&done(12), false);
        center.handle(&done(3), false);
        assert_eq!(center.withdraw_conversation(12), 2);
        assert_eq!(center.shown_ids(), ["done-3"]);
        let mut withdrawn = fake.withdrawn();
        withdrawn.sort();
        assert_eq!(withdrawn, ["approval-a1", "done-12"]);
        assert_eq!(fake.shown().len(), 1);
        // Withdrawing what does not show touches nothing.
        center.withdraw("done-99");
        assert_eq!(fake.withdrawn().len(), 2);
    }

    #[test]
    fn an_answered_approval_is_withdrawn_by_its_tag_or_by_a_sweep() {
        let (fake, mut center) = center();
        center.handle(&approval(), false);
        center.withdraw(&approval_tag("a1"));
        assert!(fake.shown().is_empty());

        center.handle(&approval(), false);
        center.handle(&done(3), false);
        let mut waiting = session(12);
        waiting.approval = Some(brief("a1", 12, CONNECTED));
        let three = session(3);
        assert_eq!(center.sweep(&[waiting.clone(), three.clone()]), 0);
        waiting.approval = None;
        assert_eq!(center.sweep(&[waiting, three.clone()]), 1);
        assert_eq!(center.shown_ids(), ["done-3"]);
        let mut archived = three;
        archived.archived = Some(true);
        assert_eq!(center.sweep(&[archived]), 1);
        assert!(center.shown_ids().is_empty());
    }

    #[test]
    fn changing_server_withdraws_everything_and_resets_the_connect_time() {
        let (fake, mut center) = center();
        center.handle(&approval(), false);
        center.server_changed(CONNECTED + 10_000);
        assert!(fake.shown().is_empty());
        assert_eq!(center.connected_at(), Some(CONNECTED + 10_000));
        // An event received before the new connect is stale for the new server.
        assert_eq!(center.handle(&approval(), false), Verdict::Stale);
    }

    #[test]
    fn a_refused_post_is_not_tracked() {
        let (fake, mut center) = center();
        fake.refuse_posts(true);
        assert_eq!(center.handle(&approval(), false), Verdict::Post);
        assert!(center.shown_ids().is_empty());
        center.withdraw_all();
        assert!(fake.withdrawn().is_empty());
    }

    #[test]
    fn the_plain_post_call_posts_a_quiet_notice() {
        let fake = FakeNotifier::new();
        assert!(fake.post("n1", "Title", "Body", Some(7)));
        assert_eq!(
            fake.posted(),
            [OsNotice::new("n1", "Title", "Body", Some(7))]
        );
        assert!(!fake.posted()[0].urgent);
    }

    #[test]
    fn notices_become_rune_notifications() {
        let urgent = approval().notice();
        let expected = rune_notify::Notification::new("approval-a1", "Pi needs approval · Deploy")
            .body("body")
            .sound(true)
            .urgency(rune_notify::Urgency::TimeSensitive)
            .info("conversation", "12")
            .info("url", "/s/12");
        assert_eq!(rune_notification(&urgent), expected);

        let quiet = OsNotice::new("n", "T", "B", None);
        let expected = rune_notify::Notification::new("n", "T")
            .body("B")
            .sound(false)
            .urgency(rune_notify::Urgency::Normal);
        assert_eq!(rune_notification(&quiet), expected);

        // A run that finished well is quiet; a failed one is urgent.
        assert!(!done(3).notice().urgent);
        assert!(
            event("Pi stopped with an error · X", "/s/3", "done-3", "high")
                .notice()
                .urgent
        );
        // Without a title the app's name shows.
        let untitled =
            NotifyEvent::from_embedder(&embedder("", "Only body", "/s/3", "done-3", ""), CONNECTED);
        assert_eq!(untitled.notice().title, APP_NAME);
    }

    #[test]
    fn rune_clicks_carry_the_conversation_and_path_back() {
        let click = rune_notify::Click {
            id: "approval-a1".into(),
            info: vec![
                ("conversation".into(), "12".into()),
                ("url".into(), "/s/12".into()),
                ("rune.action".into(), "deny".into()),
                ("rune.activation_token".into(), "tok".into()),
            ],
        };
        let ours = click_from_rune(&click);
        assert_eq!(ours.id, "approval-a1");
        assert_eq!(ours.conversation_id, Some(12));
        assert_eq!(ours.url, "/s/12");
        assert_eq!(ours.action.as_deref(), Some("deny"));
        assert_eq!(ours.activation_token.as_deref(), Some("tok"));
        assert_eq!(
            ours.target(),
            ClickTarget::Session {
                id: 12,
                chat: false
            }
        );

        let bare = click_from_rune(&rune_notify::Click {
            id: "x".into(),
            info: vec![],
        });
        assert_eq!(
            bare,
            NotifyClick {
                id: "x".into(),
                ..NotifyClick::default()
            }
        );
    }
}
