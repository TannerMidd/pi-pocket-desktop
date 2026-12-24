//! Widgets that run in the app: docked, floating, folded, or in a window of their own.
//!
//! A pane belongs to the person and not to a session, so a session change never touches it. Its page
//! starts 1 time. A move to another place moves the live page.

use super::{BackendCommand, DesktopState};
use crate::webview::{Event, Page, WebView};
use crate::worker::WidgetError;
use pp_protocol::client::widgets::{Reply, Request, State};
use rune::{NativeView, SharedWindowSpec, Tx, WakeKey, Waker, WindowHandle, WindowOptions};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use uuid::Uuid;

#[cfg(test)]
mod tests;

const CHANNEL: &str = "pocket-html-widget";
pub(crate) const FLOAT_MIN: (f32, f32) = (220.0, 140.0);
pub(crate) const DOCK_MIN: f32 = 260.0;
/// The most widgets that are open at a time.
const MAX_PANES: usize = 32;
const WINDOW_PREFIX: &str = "widget:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Right,
    Float,
    Window,
}

/// A message that the widget wants to send. Nothing goes before the person says yes.
pub(crate) struct Ask {
    pub reply_to: String,
    pub json: String,
    /// The session on the screen when the widget asked. It does not change after that.
    pub session: Option<u64>,
    pub key: Uuid,
    pub busy: bool,
}

struct Change {
    id: String,
    ops: Value,
    key: Uuid,
    revision: u64,
}

pub(crate) struct Pane {
    pub id: String,
    pub name: String,
    pinned: Option<u64>,
    pub version: u64,
    pub place: Place,
    /// The last place in the main window.
    pub back: Place,
    pub folded: bool,
    pub at: (f32, f32),
    /// Where a drag of the bar or the corner started.
    pub grab: (f32, f32),
    pub size: (f32, f32),
    pub top: bool,
    pub slot: NativeView,
    pub web: Option<WebView>,
    page: Option<Page>,
    pub live: bool,
    state: Option<State>,
    shown: Option<u64>,
    people: Value,
    queue: VecDeque<Change>,
    pub ask: Option<Ask>,
    /// A link to another site that waits for a yes.
    pub link: Option<String>,
    pub notice: Option<String>,
    inbox: Rc<RefCell<Vec<Event>>>,
    window: Option<WindowHandle>,
    due: f64,
    watching: bool,
    look: Option<bool>,
}

enum Call {
    Frame,
    Watch,
    Change,
    Send,
}

#[derive(Default)]
pub(crate) struct Panes {
    /// Floats draw in this order: the last one is in front.
    pub list: Vec<Pane>,
    pub dock_width: Option<f32>,
    pub menu: Option<String>,
    calls: HashMap<Uuid, (String, Call)>,
    pub waker: Option<Waker>,
}

impl Pane {
    fn say(&self, mut message: Value) {
        message["channel"] = json!(CHANNEL);
        if let Some(web) = self.web.as_ref().filter(|_| self.live) {
            web.reply(&message.to_string());
        }
    }

    /// The newest state, when no change of the page itself is on its way.
    fn show_state(&mut self) {
        let Some(state) = self.state.as_ref().filter(|s| self.live && self.queue.is_empty() && self.shown < Some(s.revision)) else {
            return;
        };
        self.shown = Some(state.revision);
        self.say(json!({"kind": "state", "revision": state.revision, "value": state.value}));
    }

    fn drop_page(&mut self) {
        self.web = None;
        self.page = None;
        self.live = false;
        self.shown = None;
        self.queue.clear();
        self.ask = None;
        self.link = None;
    }
}

/// `pane` runs in the window with this key.
pub(crate) fn window_pane(key: &str) -> Option<&str> {
    key.strip_prefix(WINDOW_PREFIX)
}

impl DesktopState {
    pub(crate) fn pane_mut(&mut self, id: &str) -> Option<&mut Pane> {
        self.panes.list.iter_mut().find(|p| p.id == id)
    }

    /// Opens a widget at the right. An open one comes to the front.
    pub(crate) fn open_pane(&mut self, id: String, version: Option<u64>) {
        if let Some(pane) = self.pane_mut(&id) {
            pane.folded = false;
            return;
        }
        if self.panes.list.len() >= MAX_PANES {
            self.app.push_notice("error", "Close a widget first: 32 widgets are open.");
            return;
        }
        let n = self.panes.list.len() as f32;
        self.panes.list.push(Pane {
            id: id.clone(),
            name: "Widget".into(),
            pinned: version,
            version: 0,
            place: Place::Right,
            back: Place::Right,
            folded: false,
            at: (420.0 + n * 28.0, 150.0 + n * 28.0),
            grab: (0.0, 0.0),
            size: (340.0, 420.0),
            top: true,
            slot: NativeView::new(),
            web: None,
            page: None,
            live: false,
            state: None,
            shown: None,
            people: json!([]),
            queue: VecDeque::new(),
            ask: None,
            link: None,
            notice: None,
            inbox: Rc::default(),
            window: None,
            due: 0.0,
            watching: false,
            look: None,
        });
        self.pane_call(&id, Call::Frame, Request::Frame { id: id.clone(), version });
    }

    fn pane_call(&mut self, id: &str, call: Call, request: Request) {
        let ticket = Uuid::new_v4();
        self.panes.calls.insert(ticket, (id.to_owned(), call));
        self.send_command(BackendCommand::Widget { ticket, request: Box::new(request) });
    }

    pub(crate) fn reload_pane(&mut self, id: &str) {
        let Some(pane) = self.pane_mut(id) else { return };
        pane.drop_page();
        pane.notice = None;
        let version = pane.pinned;
        self.pane_call(id, Call::Frame, Request::Frame { id: id.to_owned(), version });
    }

    pub(crate) fn close_pane(&mut self, id: &str) {
        self.panes.menu = None;
        if let Some(at) = self.panes.list.iter().position(|p| p.id == id) {
            let pane = self.panes.list.remove(at);
            if let Some(window) = &pane.window {
                window.close();
            }
        }
        self.panes.calls.retain(|_, (pane, _)| pane != id);
    }

    /// Sign-out or another server: no widget, page or window stays.
    pub(crate) fn close_all_panes(&mut self) {
        let waker = self.panes.waker.take();
        for pane in self.panes.list.drain(..) {
            if let Some(window) = &pane.window {
                window.close();
            }
        }
        *self.panes = Panes { waker, ..Default::default() };
    }

    /// Moves the live page. It does not load again.
    pub(crate) fn place_pane(&mut self, id: &str, place: Place, tx: &mut Tx) {
        self.panes.menu = None;
        let Some(at) = self.panes.list.iter().position(|p| p.id == id) else { return };
        if place == Place::Float {
            // The newest float is in front.
            let pane = self.panes.list.remove(at);
            self.panes.list.push(pane);
        }
        let Some(pane) = self.pane_mut(id) else { return };
        pane.folded = false;
        if pane.place == Place::Window && place != Place::Window && let Some(window) = pane.window.take() {
            window.close();
        }
        if place == Place::Window && pane.place != Place::Window {
            let spec = SharedWindowSpec::new(
                format!("{WINDOW_PREFIX}{id}"),
                pane.name.clone(),
                pane.size,
                crate::ui::widget_panes::render_window,
            )
            .options(WindowOptions::default().always_on_top(pane.top).min_size(FLOAT_MIN))
            .on_close(|st: &mut DesktopState, tx: &mut Tx| {
                if let Some(id) = tx.window_key().and_then(window_pane).map(str::to_owned) {
                    st.window_closed(&id);
                }
            });
            pane.window = Some(tx.open_shared_window(spec));
        }
        pane.place = place;
        if place != Place::Window {
            pane.back = place;
        }
    }

    fn window_closed(&mut self, id: &str) {
        if let Some(pane) = self.pane_mut(id).filter(|p| p.place == Place::Window) {
            pane.window = None;
            pane.place = pane.back;
        }
    }

    pub(crate) fn pane_on_top(&mut self, id: &str, on: bool) {
        self.panes.menu = None;
        if let Some(pane) = self.pane_mut(id) {
            pane.top = on;
            if let Some(window) = &pane.window {
                window.set_always_on_top(on);
            }
        }
    }

    pub(crate) fn answer_ask(&mut self, id: &str, yes: bool) {
        let request = {
            let Some(pane) = self.pane_mut(id) else { return };
            let version = pane.version;
            let Some(ask) = pane.ask.as_mut().filter(|a| !a.busy) else { return };
            match (yes, ask.session) {
                (true, Some(session)) => {
                    ask.busy = true;
                    Request::Send {
                        id: id.to_owned(),
                        version,
                        session,
                        key: ask.key.to_string(),
                        json: ask.json.clone(),
                    }
                }
                (true, None) => return,
                (false, _) => {
                    let to = ask.reply_to.clone();
                    pane.ask = None;
                    pane.say(json!({"kind": "sent", "id": to, "ok": false, "error": "Cancelled."}));
                    return;
                }
            }
        };
        self.pane_call(id, Call::Send, request);
    }

    pub(crate) fn answer_link(&mut self, id: &str, yes: bool, tx: &mut Tx) {
        let Some(url) = self.pane_mut(id).and_then(|p| p.link.take()) else { return };
        if yes
            && let Some(url) = crate::links::safe_web_url(&url)
            && let Err(err) = tx.open_url(url.as_str())
        {
            self.app.push_notice("error", format!("Could not open the link: {err:?}"));
        }
    }

    /// Takes the answers that belong to a pane. Gives the others back.
    pub(super) fn pane_result(
        &mut self,
        ticket: Uuid,
        result: Result<Box<Reply>, WidgetError>,
    ) -> Option<Result<Box<Reply>, WidgetError>> {
        let Some((id, call)) = self.panes.calls.remove(&ticket) else { return Some(result) };
        let gone = matches!(&result, Err(e) if matches!(e.status, Some(401 | 403 | 404)));
        if gone && !matches!(call, Call::Send) {
            self.close_pane(&id);
            self.app.push_notice("error", "The widget closed: it was deleted, or you have no access now.");
            return None;
        }
        let now = self.now_secs;
        let pane = self.pane_mut(&id)?;
        match (call, result.map(|r| *r)) {
            (_, Ok(Reply::Frame { detail, version, path, html, csp, state })) => {
                pane.name = detail.thing.name;
                pane.version = version;
                pane.state = Some(state);
                pane.page = Some(Page { path, html, csp });
                pane.due = now + 2.0;
            }
            (_, Ok(Reply::Watch { detail, state, people })) => {
                pane.watching = false;
                pane.due = now + 2.0;
                pane.name = detail.thing.name;
                if people != pane.people {
                    pane.people = people;
                    pane.say(json!({"kind": "presence", "people": pane.people}));
                }
                if pane.state.as_ref().is_none_or(|old| old.revision <= state.revision) {
                    pane.state = Some(state);
                }
                pane.show_state();
                if pane.pinned.is_none() && detail.thing.newest_version != pane.version && pane.version != 0 {
                    self.reload_pane(&id);
                }
            }
            (_, Ok(Reply::Changed(state))) => {
                if let Some(done) = pane.queue.pop_front() {
                    pane.shown = Some(state.revision);
                    pane.say(json!({"kind": "state", "requestId": done.id, "revision": state.revision, "value": state.value}));
                    pane.say(json!({"kind": "changed", "id": done.id, "ok": true, "revision": state.revision}));
                    pane.state = Some(state);
                }
                self.send_next_change(&id);
            }
            (_, Ok(_)) => {
                if let Some(ask) = pane.ask.take() {
                    pane.say(json!({"kind": "sent", "id": ask.reply_to, "ok": true}));
                }
            }
            (Call::Change, Err(error)) => {
                // Every later change of the page depends on this one.
                let first = pane.queue.pop_front();
                pane.queue.clear();
                let message = if error.status == Some(409) {
                    "Shared data changed. Check the latest value and try again.".to_owned()
                } else {
                    error.message
                };
                if let Some(change) = first {
                    pane.say(json!({"kind": "changed", "id": change.id, "ok": false, "error": message}));
                }
                pane.notice = Some(message);
                pane.shown = None;
                pane.due = 0.0;
            }
            (Call::Send, Err(error)) => {
                if let Some(ask) = pane.ask.as_mut() {
                    ask.busy = false;
                }
                pane.notice = Some(error.message);
            }
            (Call::Watch, Err(_)) => {
                pane.watching = false;
                pane.due = now + 5.0;
            }
            (Call::Frame, Err(error)) => pane.notice = Some(error.message),
        }
        None
    }

    fn send_next_change(&mut self, id: &str) {
        let Some(pane) = self.pane_mut(id) else { return };
        let Some(next) = pane.queue.front() else {
            pane.show_state();
            return;
        };
        let request = Request::Change {
            id: id.to_owned(),
            ops: next.ops.clone(),
            expected: next.revision,
            key: next.key.to_string(),
        };
        self.pane_call(id, Call::Change, request);
    }

    /// A message from the page. It is not trusted: a wrong one does nothing.
    fn pane_message(&mut self, id: &str, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else { return };
        if message["channel"] != CHANNEL {
            return;
        }
        let session = self.app.active_session;
        let Some(pane) = self.pane_mut(id) else { return };
        let reply_to = message["id"].as_str().filter(|v| !v.is_empty() && v.len() <= 200).map(str::to_owned);
        match (message["kind"].as_str(), reply_to) {
            (Some("change"), Some(to)) => {
                let at = pane.shown.unwrap_or(0) + pane.queue.len() as u64;
                let fine = message["ops"].as_array().is_some_and(|ops| (1..=4096).contains(&ops.len()));
                if !fine || pane.queue.len() >= 16 || message["revision"].as_u64() != Some(at) {
                    pane.say(json!({"kind": "changed", "id": to, "ok": false, "error": "Shared data changed. Check the latest value and try again."}));
                    return;
                }
                pane.queue.push_back(Change { id: to, ops: message["ops"].clone(), key: Uuid::new_v4(), revision: at });
                if pane.queue.len() == 1 {
                    self.send_next_change(id);
                }
            }
            (Some("send"), Some(to)) => {
                let json = message["json"].as_str().filter(|v| v.len() <= 65_536 && serde_json::from_str::<Value>(v).is_ok());
                let refused = match json {
                    None => "Invalid widget JSON.",
                    Some(_) if pane.ask.is_some() => "Another message is awaiting review.",
                    Some(json) => {
                        pane.ask = Some(Ask { reply_to: to, json: json.to_owned(), session, key: Uuid::new_v4(), busy: false });
                        return;
                    }
                };
                pane.say(json!({"kind": "sent", "id": to, "ok": false, "error": refused}));
            }
            (Some("error"), _) => {
                if let Some(text) = message["text"].as_str() {
                    tracing::info!("widget error: {}", text.chars().take(200).collect::<String>());
                }
            }
            _ => {}
        }
    }

    /// Starts pages, passes messages on, and asks the server for news. Runs with no pane at no cost.
    pub(crate) fn tick_panes(&mut self, now: f64, tx: &mut Tx) -> bool {
        const WAKE: WakeKey = WakeKey::new(0x5749_4450_414e);
        if self.panes.list.is_empty() {
            return false;
        }
        let online = self.widgets_online();
        let dark = crate::theme_kit::build_kit_cached_for_state(self).dark;
        let mut changed = false;
        let mut next = now + 2.0;
        for i in 0..self.panes.list.len() {
            let waker = self.panes.waker.clone();
            let Some(pane) = self.panes.list.get_mut(i) else { break };
            let id = pane.id.clone();
            if let Some(page) = pane.page.clone().filter(|_| pane.web.is_none()) {
                if pane.slot.in_window() {
                    let inbox = pane.inbox.clone();
                    inbox.borrow_mut().clear();
                    pane.web = WebView::new(page, move |event| {
                        inbox.borrow_mut().push(event);
                        if let Some(wake) = &waker {
                            wake();
                        }
                    });
                    pane.look = None;
                    if let Some(web) = &pane.web {
                        web.attach(&pane.slot);
                    }
                    changed = true;
                } else {
                    next = next.min(now + 0.05);
                }
            }
            if pane.look != Some(dark) && let Some(web) = &pane.web {
                pane.look = Some(dark);
                web.set_dark(dark);
            }
            if online && !pane.watching && pane.web.is_some() && now >= pane.due {
                pane.watching = true;
                self.pane_call(&id, Call::Watch, Request::Watch { id: id.clone() });
            } else if pane.web.is_some() && !pane.watching {
                next = next.min(pane.due);
            }
            let events = self.panes.list.get(i).map(|p| std::mem::take(&mut *p.inbox.borrow_mut())).unwrap_or_default();
            for event in events {
                changed = true;
                self.pane_event(&id, event, tx);
            }
        }
        tx.wake_at_key(WAKE, next);
        changed
    }

    fn pane_event(&mut self, id: &str, event: Event, tx: &mut Tx) {
        match event {
            Event::Ready(data) => {
                let Some(pane) = self.pane_mut(id) else { return };
                let ready: Value = serde_json::from_str(&data).unwrap_or_default();
                let ticket = pane.page.as_ref().and_then(|p| p.path.split_once("?t=")).map(|(_, t)| t.to_owned());
                if pane.live || ready["ticket"].as_str() != ticket.as_deref() || ready["thing"] != *id {
                    return;
                }
                pane.live = true;
                pane.show_state();
                pane.say(json!({"kind": "presence", "people": pane.people}));
            }
            Event::Message(text) => self.pane_message(id, &text),
            Event::Link(url) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.link = crate::links::safe_web_url(&url).map(|u| u.to_string());
                }
            }
            Event::Blocked(_) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.notice = Some("The widget tried to open another page. The app stopped it.".into());
                }
            }
            Event::Crashed => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.drop_page();
                    pane.notice = Some("The widget stopped. Reload it to continue.".into());
                }
            }
            Event::Shortcut(key, shift) => {
                let event = rune::KeyEvent {
                    key: rune::Key::Command(key),
                    mods: rune::Mods { cmd: true, shift, ..Default::default() },
                };
                let _ = crate::keys::on_key_capture(self, &event, tx) || crate::keys::on_key(self, &event, tx);
            }
        }
    }
}
