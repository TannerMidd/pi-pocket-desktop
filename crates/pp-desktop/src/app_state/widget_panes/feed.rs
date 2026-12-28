//! The open pages use the tab protocol on Desktop's existing SSE (or poll) connection.
//! Only the server can start an online feed. Never derive it from Desktop's cached sessions.
use super::{Call, DesktopState, Pane, Reply, Request, State, WidgetError};
use pp_protocol::client::widgets::{LiveWish, WidgetEvent};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const TOPICS: [(&str, &str); 4] = [
    ("agents", "session and agent names, models and states"),
    ("usage", "tokens and cost"),
    ("jobs", "running jobs"),
    ("events", "who hands work to whom"),
];

/// A new number for each page, change of topics and connection. Fits a JavaScript safe integer.
fn page_number() -> u64 {
    Uuid::new_v4().as_u128() as u64 & ((1 << 53) - 1)
}

#[derive(Default)]
pub(super) struct Feed {
    connection: Option<String>,
    seq: u64,
    sent: BTreeMap<String, Option<LiveWish>>,
    fresh: BTreeSet<String>,
    pub(super) ticket: Option<Uuid>,
    retry: Option<f64>,
    pub(super) unsupported: bool,
}

#[derive(Default)]
pub(super) struct Activity {
    pub(super) ready: bool,
    // Check the full cached topic set before the page gets its first byte of memory.
    restore: Option<LiveWish>,
    restore_ok: bool,
    topics: Vec<String>,
    revoked: bool,
    presence: Option<Value>,
    publish: bool,
    presence_at: f64,
    errors: Vec<Value>,
    reported: usize,
    report_at: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Waiting,
    Permission,
    Online,
    Denied,
    Unsupported,
}

pub(crate) struct Subscription {
    wish: LiveWish,
    status: Status,
    pub asking: bool,
    pub busy: bool,
}

impl Subscription {
    pub(crate) fn page(&self) -> u64 {
        self.wish.page
    }

    pub(crate) fn online(&self) -> bool {
        self.status == Status::Online
    }

    pub(crate) fn can_ask(&self) -> bool {
        !self.busy && matches!(self.status, Status::Permission | Status::Denied)
    }

    pub(crate) fn topics(&self) -> String {
        TOPICS
            .iter()
            .filter(|(name, _)| self.wish.topics.iter().any(|t| t == name))
            .map(|(_, text)| *text)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Pane {
    pub(super) fn check_memory(&mut self, topics: Option<&[String]>) {
        self.activity.restore_ok = false;
        self.activity.restore = topics.map(|topics| LiveWish {
            version: self.version, topics: topics.to_vec(), page: page_number(),
        });
    }

    pub(crate) fn checking_memory(&self) -> bool {
        self.activity.restore.is_some() && !self.activity.restore_ok
    }

    pub(super) fn take_memory(&mut self, memory: &super::kept::Memory) -> Value {
        let Some(hash) = self.live_hash.as_deref() else {
            return memory.get(&self.id, None);
        };
        if self.activity.restore_ok
            && let Some(allowed) = self.activity.restore.take()
            && allowed.version == self.version
            && memory.live_topics(&self.id, hash) == Some(allowed.topics.as_slice())
        {
            self.activity.topics = allowed.topics;
            self.activity.restore_ok = false;
            return memory.get(&self.id, Some(hash));
        }
        Value::Null
    }

    pub(super) fn memory_topics(&self) -> Option<&[String]> {
        (!self.activity.revoked && self.subscription.as_ref().is_some_and(Subscription::online))
            .then_some(self.activity.topics.as_slice())
    }

    pub(super) fn block_live(&mut self) {
        self.check_memory(None);
        self.activity.revoked = true;
        if let Some(sub) = self.subscription.as_mut() {
            sub.status = Status::Denied;
            sub.wish.page = page_number();
            sub.asking = false;
            sub.busy = false;
            self.say(json!({"kind":"live", "now":{"status":"denied"}}));
        }
    }

    pub(super) fn ask_live(&mut self, raw: &Value, offline: bool, unsupported: bool) {
        let Some(topics) = raw
            .as_array()
            .filter(|a| a.iter().all(|t| TOPICS.iter().any(|(name, _)| t == name)))
        else {
            return;
        };
        if self.live_hash.is_none() || !self.live {
            return;
        }
        let topics: Vec<_> = TOPICS
            .iter()
            .filter(|(name, _)| topics.iter().any(|t| t == name))
            .map(|(name, _)| name.to_string())
            .collect();
        self.subscription = (!topics.is_empty()).then(|| Subscription {
            wish: LiveWish {
                version: self.version,
                topics,
                page: page_number(),
            },
            status: Status::Waiting,
            asking: false,
            busy: false,
        });
        if unsupported || offline {
            self.reset_live(unsupported);
        }
    }

    fn reset_live(&mut self, unsupported: bool) {
        self.activity.restore_ok = false;
        if unsupported {
            self.activity.restore = None;
        } else if let Some(wish) = &mut self.activity.restore {
            wish.page = page_number();
        }
        if let Some(sub) = self.subscription.as_mut() {
            sub.wish.page = page_number();
            sub.asking = false;
            sub.busy = false;
            sub.status = if unsupported { Status::Unsupported } else { Status::Waiting };
            self.say(json!({"kind":"live", "now":{"status": if unsupported { "unsupported" } else { "offline" }}}));
        }
    }

    fn hear_live(&mut self, data: Value, memory: &mut super::kept::Memory) {
        let page = data["page"].as_u64();
        if let Some(wish) = &self.activity.restore {
            if page == Some(wish.page) {
                match data["status"].as_str() {
                    Some("online") => self.activity.restore_ok = true,
                    Some("denied" | "permission") => {
                        self.check_memory(None);
                        memory.clear_live(&self.id);
                    }
                    _ => {}
                }
            }
            // The preflight snapshot is not the page's subscription.
            return;
        }
        let Some(sub) = self
            .subscription
            .as_mut()
            .filter(|s| page == Some(s.page()))
        else {
            return;
        };
        sub.status = match data["status"].as_str() {
            Some("online") => {
                // A script can combine data across multiple watches during its lifetime.
                for topic in &sub.wish.topics {
                    if !self.activity.topics.contains(topic) {
                        self.activity.topics.push(topic.clone());
                    }
                }
                Status::Online
            }
            // The fresh follow after a revoke is not another request by the person.
            Some("permission") if sub.status == Status::Denied => return,
            Some("permission") => Status::Permission,
            Some("denied") => {
                memory.clear_live(&self.id);
                self.activity.revoked = true;
                Status::Denied
            },
            _ => return,
        };
        sub.asking = sub.status == Status::Permission;
        // The signed bridge folds full snapshots and deltas, checks epoch/seq and filters each watcher.
        self.say(json!({"kind":"live", "now":data}));
    }

    pub(super) fn people(&mut self, raw: &Value, me: &str) {
        let people = Value::Array(
            raw.as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    let person = p["personId"].as_str()?;
                    Some(json!({"person":person, "me":person == me, "name":p["name"], "since":p["since"], "value":p["value"]}))
                })
                .collect(),
        );
        if people != self.people {
            self.people = people;
            self.say(json!({"kind":"presence", "people":self.people}));
        }
    }

    pub(super) fn set_presence(&mut self, value: Value) {
        self.activity.presence = Some(value);
        self.activity.publish = true;
    }

    pub(super) fn page_error(&mut self, message: &Value, now: f64) {
        let Some(source @ ("console" | "uncaught" | "blocked")) = message["source"].as_str() else {
            return;
        };
        let Some(text) = message["text"].as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        let text: String = text.chars().take(2000).collect();
        let activity = &mut self.activity;
        if activity.errors.len() >= 20 || activity.errors.iter().any(|e| e["text"] == text) {
            return;
        }
        self.notice = Some(text.clone());
        if activity.errors.len() == activity.reported {
            activity.report_at = now + 0.25;
        }
        activity.errors.push(json!({"kind":source,"text":text}));
    }

    /// Runs only on ordinary pages. Coalesce frequent presence writes and batch errors as on web.
    pub(super) fn publish(&mut self, now: f64, next: &mut f64, out: &mut Vec<Request>) {
        if !self.live || self.live_hash.is_some() {
            return;
        }
        let a = &mut self.activity;
        if a.ready
            && a.publish
            && let Some(value) = &a.presence
        {
            if now >= a.presence_at {
                out.push(Request::Presence {
                    id: self.id.clone(),
                    value: value.clone(),
                });
                a.publish = false;
                a.presence_at = now + 0.105;
            } else {
                *next = next.min(a.presence_at);
            }
        }
        if a.reported < a.errors.len() {
            if now >= a.report_at {
                let errors = a.errors[a.reported..].to_vec();
                a.reported = a.errors.len();
                out.push(Request::Errors {
                    id: self.id.clone(),
                    version: self.version,
                    errors,
                });
            } else {
                *next = next.min(a.report_at);
            }
        }
    }
}

impl DesktopState {
    /// The button belongs to the exact version and topics the person saw. The page cannot press it.
    pub(crate) fn answer_live(&mut self, id: &str, page: u64, yes: bool) {
        if self.revoke_failed(id).is_some() {
            return;
        }
        let Some(pane) = self.pane_mut(id).filter(|p| p.live && p.seen.get().is_some()) else {
            return;
        };
        let Some(sub) = pane.subscription.as_mut().filter(|s| s.page() == page && s.asking && s.can_ask()) else {
            return;
        };
        sub.asking = false;
        if !yes {
            sub.status = Status::Denied;
            pane.say(json!({"kind":"live", "now":{"status":"denied"}}));
            return;
        }
        sub.busy = true;
        let request = Request::AllowLive {
            id: id.into(),
            version: sub.wish.version,
            topics: sub.wish.topics.clone(),
        };
        self.pane_call(id, Call::Permission(page), request);
    }

    pub(crate) fn live_menu(&mut self, id: &str, page: u64, revoke: bool) {
        self.panes.menu = None;
        if self.revoke_failed(id).is_some() {
            return;
        }
        let Some(pane) = self.pane_mut(id).filter(|p| p.live && p.seen.get().is_some()) else {
            return;
        };
        let Some(sub) = pane.subscription.as_mut().filter(|s| s.page() == page && !s.busy) else {
            return;
        };
        if !revoke {
            sub.asking = sub.can_ask();
        } else if sub.online() {
            self.begin_revoke(id);
        }
    }

    pub(super) fn permission_result(&mut self, id: &str, page: u64, result: Result<Box<Reply>, WidgetError>) {
        let Some(pane) = self.pane_mut(id) else { return };
        let Some(sub) = pane.subscription.as_mut().filter(|s| s.page() == page) else {
            return;
        };
        sub.busy = false;
        if let Err(error) = result {
            pane.notice = Some(error.message);
            sub.asking = sub.can_ask();
        }
    }

    pub(in crate::app_state) fn widget_stream_changed(&mut self) {
        self.panes.revocations.interrupted();
        let feed = &mut self.panes.feed;
        feed.connection = None;
        feed.sent.clear();
        feed.fresh.clear();
        feed.retry = None;
        feed.ticket = None;
        feed.unsupported = false;
        for p in &mut self.panes.list {
            p.activity.ready = false;
            p.people(&Value::Null, "");
            p.reset_live(false);
        }
    }

    /// Send a complete replacement, including the empty list on last close. No per-page HTTP streams.
    pub(super) fn follow_widgets(&mut self, now: f64) -> Option<f64> {
        let connection = self.app.connection_id.as_ref().filter(|_| self.widgets_online());
        if self.panes.feed.connection.as_ref() != connection {
            let connection = connection.cloned();
            if self.panes.feed.connection.is_some() {
                self.widget_stream_changed();
            }
            self.panes.feed.connection = connection;
        }
        let scope = (!self.panes.revocations.is_empty()).then(|| self.current_person_scope());
        let feed = &mut self.panes.feed;
        let connection = feed.connection.as_ref()?;
        if feed.unsupported {
            return None;
        }
        let wanted: BTreeMap<_, _> = self
            .panes
            .list
            .iter()
            .filter(|p| p.live || p.activity.restore.is_some())
            .map(|p| {
                let wish = if scope.as_ref().is_some_and(|s| self.panes.revocations.blocked(s, &p.id)) {
                    None
                } else {
                    p.activity.restore.clone().or_else(|| p.subscription.as_ref().map(|s| s.wish.clone()))
                };
                (p.id.clone(), wish)
            })
            .collect();
        if let Some(at) = feed.retry {
            if now < at {
                return Some(at);
            }
        } else if wanted == feed.sent && feed.fresh.is_empty() {
            return None;
        }
        let ids: Vec<_> = wanted.keys().cloned().collect();
        let fresh = ids
            .iter()
            .filter(|id| feed.retry.is_some() || !feed.sent.contains_key(*id) || feed.fresh.contains(*id))
            .cloned()
            .collect();
        let live = wanted.iter().filter_map(|(id, sub)| Some((id.clone(), sub.clone()?))).collect();
        feed.sent = wanted;
        feed.fresh.clear();
        feed.seq += 1;
        feed.retry = None;
        let ticket = Uuid::new_v4();
        feed.ticket = Some(ticket);
        let request = Request::Follow {
            connection: connection.clone(),
            seq: feed.seq,
            ids,
            fresh,
            live,
        };
        self.send_widget_command(ticket, request);
        None
    }

    pub(super) fn fresh_page(&mut self, id: &str) {
        // Even if the widget ID stayed open, a replacement bridge needs its own ready event.
        if self.panes.feed.sent.contains_key(id) {
            self.panes.feed.fresh.insert(id.into());
        }
    }

    pub(super) fn follow_result(&mut self, result: Result<Box<Reply>, WidgetError>) {
        self.panes.feed.ticket = None;
        if let Err(error) = result {
            let unsupported = matches!(error.status, Some(404 | 405 | 501));
            self.panes.feed.unsupported = unsupported;
            self.panes.feed.retry = (!unsupported).then_some(self.now_secs + 3.0);
            for p in &mut self.panes.list {
                p.activity.ready = false;
                p.reset_live(unsupported);
            }
        }
    }

    pub(in crate::app_state) fn widget_event(&mut self, event: WidgetEvent) {
        let WidgetEvent { thing: id, event, data } = event;
        let feed = &self.panes.feed;
        if feed.connection != self.app.connection_id || !feed.sent.contains_key(&id) || feed.unsupported {
            return;
        }
        if event == "live" && self.revoke_failed(&id).is_some() {
            return;
        }
        let me = &self.app.user.id;
        let panes = &mut *self.panes;
        let Some(pane) = panes.list.iter_mut().find(|p| p.id == id && (p.live || p.activity.restore.is_some())) else {
            return;
        };
        match event.as_str() {
            "live" => pane.hear_live(data, &mut panes.memory),
            "closed" | "deleted" => {
                self.lost_pane(&id);
            }
            "presence" => pane.people(&data["people"], me),
            "version" | "thing" => pane.due = 0.0,
            "ready" | "state" => {
                let state = if event == "ready" {
                    pane.activity.ready = true;
                    pane.activity.publish = pane.activity.presence.is_some();
                    pane.people(&data["presence"], me);
                    pane.due = 0.0;
                    &data["state"]
                } else {
                    &data
                };
                if let Ok(state) = serde_json::from_value::<State>(state.clone())
                    && pane.state.as_ref().is_none_or(|old| old.revision < state.revision)
                {
                    pane.state = Some(state);
                    pane.show_state();
                }
            }
            _ => {}
        }
    }
}
