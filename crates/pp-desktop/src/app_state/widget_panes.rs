//! Widgets that run in the app: docked, floating, folded, or in a window of their own.
//!
//! A pane belongs to the person and not to a session, so a session change never touches it. Its page
//! starts 1 time. A move to another place moves the live page. The places survive a quit (`kept`), and above 10
//! pages the hidden ones sleep (`rest`).

use super::{BackendCommand, DesktopState};
use crate::webview::{Event, Page, WebView};
use crate::worker::WidgetError;
use pp_protocol::client::widgets::{Reply, Request, State};
use rune::{LiveRegion, NativeView, SharedWindowSpec, Tx, WakeKey, Waker, WindowHandle, WindowOptions, WindowPlacement};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use uuid::Uuid;

pub(crate) mod alerts;
mod kept;
pub(crate) mod places;
pub(crate) mod quit;
mod rest;
#[cfg(test)]
mod tests;

use places::{Anchor, FLOAT, FLOAT_MIN, Rect, Rooms, Sizes, anchor, dock_at, dock_index, outside, snap};

const CHANNEL: &str = "pocket-html-widget";
/// The most widgets that are open at a time.
const MAX_PANES: usize = pp_state::MAX_KEPT_WIDGETS;
const WINDOW_PREFIX: &str = "widget:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Left,
    Right,
    Bottom,
    Sidebar,
    Float,
    Window,
}

impl Place {
    /// The name in the bridge and in the stored layout of the web app.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Sidebar => "sidebar",
            Self::Float => "float",
            Self::Window => "window",
        }
    }

    /// What a screen reader hears after a move.
    const fn said(self) -> &'static str {
        match self {
            Self::Left => "docked at the left",
            Self::Right => "docked at the right",
            Self::Bottom => "docked at the bottom",
            Self::Sidebar => "docked in the sidebar",
            Self::Float => "floating",
            Self::Window => "in its own window",
        }
    }

    pub(crate) fn is_dock(self) -> bool {
        dock_index(self).is_some()
    }
}

/// The short value of a widget, for its pill and its tab.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Short {
    pub text: String,
    /// `ok`, `warn` or `accent`.
    pub tone: Option<&'static str>,
    /// A time in milliseconds. The app counts down itself.
    pub until: Option<f64>,
    /// What the app says at that time.
    alert: Option<String>,
    /// The time is near enough for the app to ring.
    rings: bool,
}

/// A value from a page is not trusted: 16 characters, a known tone, a real time.
fn read_short(value: &Value, now: f64) -> Option<Short> {
    let text = value.as_str().or_else(|| value["text"].as_str()).unwrap_or_default();
    let text: String = one_line(text).chars().take(16).collect();
    let until = value["until"].as_f64().filter(|at| at.is_finite() && *at > now);
    if text.is_empty() && until.is_none() {
        return None;
    }
    let tone = value["tone"].as_str();
    let tone = ["ok", "warn", "accent"].into_iter().find(|t| Some(*t) == tone);
    let alert = until.and(alerts::read_alert(value["alert"].as_str()));
    Some(Short { text, tone, until, alert, rings: until.is_some_and(|at| at - now < alerts::LONGEST_MS) })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// What the person took to move a widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Bar,
    /// The name of a widget behind another one in its dock.
    Tab,
    Pill,
}

/// A widget under the pointer.
pub(crate) struct Held {
    pub id: String,
    /// The part of the widget that the pointer holds.
    grab: (f32, f32),
    /// The room before the app opened a place for the widget: a place must not move away from the pointer.
    rooms: Rooms,
    pub rect: Rect,
    pub dock: Option<Place>,
    pub out: bool,
    /// The part that has the pointer: it stays in the drawing until the end.
    pub part: Part,
    /// Before a move of 4 it is only a press.
    pub moved: bool,
}

/// A message that the widget wants to send. Nothing goes before the person says yes.
pub(crate) struct Ask {
    pub reply_to: String,
    pub json: String,
    /// The session on the screen when the widget asked, or the first one after that. Then it does not change.
    pub session: Option<u64>,
    pub key: Uuid,
    pub busy: bool,
}

struct Change {
    id: String,
    ops: Value,
    key: Uuid,
    revision: u64,
    /// What the person typed before this moment is in it.
    at: u64,
}

pub(crate) struct Pane {
    pub id: String,
    pub name: String,
    pub pinned: Option<u64>,
    pub version: u64,
    pub place: Place,
    /// The last place in the main window.
    pub back: Place,
    pub folded: bool,
    /// Its dock has no room, and the person opened it: it floats until there is room, or until they fold it.
    /// The value is `folded` from before.
    pub over: Option<bool>,
    /// `None`: the person never placed it.
    pub float: Option<Anchor>,
    window_size: (f32, f32),
    window_at: Option<(f64, f64)>,
    pub top: bool,
    /// What the widget says of itself. It is text only, from an unsafe page.
    title: Option<String>,
    pub short: Option<Short>,
    /// The widget wants the person. The mark goes away when the person sees the widget.
    needs: bool,
    /// It rang, and the person did not see it yet.
    rang: bool,
    /// The last sound of its alerts, in milliseconds.
    rang_at: f64,
    /// It wants to alert the person, who did not say yet if it may.
    pub asks_alert: bool,
    /// The device memory: it lives as long as the widget is open.
    kept: Value,
    /// Counts the changes of the device memory.
    kept_at: u64,
    /// Its page is closed because too many run.
    pub asleep: bool,
    /// When the person last had it in view.
    last_seen: f64,
    /// It has something that a new page would not, so it stays awake until then.
    stay_until: f64,
    /// When its page last played a sound.
    sound_at: f64,
    leaving: Option<rest::Leaving>,
    /// Another version waits for the person's click: the page has something that a change could lose.
    pub offer: bool,
    /// The page has a text that the app cannot keep, because it is too long. The number changes with the text.
    long: Option<u64>,
    /// Counts what the person types and what the page asks to save, in their order.
    moment: u64,
    typed_at: u64,
    stored_at: u64,
    /// The person wants a new start, which would lose something. They must say yes first.
    pub asks_load: bool,
    /// The person typed in this page.
    typed: bool,
    /// The page says which texts nothing saved. A page of Pi Pocket 0.37 or older does not.
    tells: bool,
    /// What the last page left for the next one, and when that one takes it at the latest.
    carry: Option<Value>,
    arrive_at: Option<f64>,
    /// The person's texts that nothing saved, as the page last told them.
    drafts: Value,
    kit: bool,
    /// Where the last drawing showed the page. `None`: folded, or behind another tab.
    pub seen: Cell<Option<Place>>,
    told: Option<(Option<Place>, (f64, f64))>,
    pub slot: NativeView,
    pub web: Option<WebView>,
    /// The page is in its slot. One that started hidden has no slot yet.
    attached: bool,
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
    /// Its own window has the keyboard.
    focused: bool,
    due: f64,
    watching: bool,
    look: Option<Value>,
    /// What a live page heard. Tests have no page.
    #[cfg(test)]
    said: RefCell<Vec<Value>>,
}

enum Call {
    Frame,
    Watch,
    /// With the key and the moment of the change: the page that made it can be gone.
    Change(Uuid, u64),
    Send,
}

/// What a widget offers when the person opens it again.
struct Closed {
    id: String,
    name: String,
    drafts: Value,
    unsaved: bool,
}

#[derive(Default)]
pub(crate) struct Panes {
    /// Floats draw in this order: the last one is in front.
    pub list: Vec<Pane>,
    /// The size that the person gave each dock.
    pub sizes: Sizes,
    active: [Option<String>; 4],
    pub held: Option<Held>,
    /// The last drag moved something: the press that ends it opens nothing.
    dragged: bool,
    /// Show each pill, also when there are more than 4.
    pub all_pills: bool,
    /// The room at the last drawing, for moves with the keyboard.
    pub rooms: Cell<Rooms>,
    pub menu: Option<String>,
    /// Whether a widget may make a sound: only what the person answered.
    pub alerts: BTreeMap<String, bool>,
    pub saved: kept::Saved,
    /// The main window closed, so each own window closes with it. That is not the person's wish for the widget.
    pub app_closes: bool,
    /// The texts of widgets that the person closed. In memory only.
    closed: Vec<Closed>,
    pub quit_ask: Option<quit::QuitAsk>,
    quit_answer: quit::QuitAnswer,
    calls: HashMap<Uuid, (String, Call)>,
    pub waker: Option<Waker>,
}

impl Pane {
    fn new(id: String, version: Option<u64>, now: f64) -> Self {
        Self {
            id,
            name: "Widget".into(),
            pinned: version,
            version: 0,
            place: Place::Right,
            back: Place::Right,
            folded: false,
            over: None,
            float: None,
            window_size: DesktopState::FIRST_WINDOW,
            window_at: None,
            top: true,
            title: None,
            short: None,
            needs: false,
            rang: false,
            rang_at: 0.0,
            asks_alert: false,
            kept: Value::Null,
            kept_at: 0,
            asleep: false,
            last_seen: now,
            stay_until: 0.0,
            sound_at: f64::NEG_INFINITY,
            leaving: None,
            offer: false,
            long: None,
            moment: 1,
            typed_at: 0,
            stored_at: 0,
            asks_load: false,
            typed: false,
            tells: false,
            carry: None,
            arrive_at: None,
            drafts: Value::Null,
            kit: false,
            seen: Cell::new(None),
            told: None,
            slot: NativeView::new(),
            web: None,
            attached: false,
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
            focused: false,
            due: 0.0,
            watching: false,
            look: None,
            #[cfg(test)]
            said: RefCell::default(),
        }
    }

    pub(crate) fn title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    fn say(&self, mut message: Value) {
        message["channel"] = json!(CHANNEL);
        #[cfg(test)]
        if self.live {
            self.said.borrow_mut().push(message.clone());
        }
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
        self.attached = false;
        self.page = None;
        self.live = false;
        self.leaving = None;
        self.arrive_at = None;
        // A page that is gone can say nothing more.
        self.inbox.borrow_mut().clear();
        self.shown = None;
        self.queue.clear();
        self.ask = None;
        self.link = None;
        self.long = None;
        self.asks_load = false;
        self.typed = false;
        self.tells = false;
    }
}

/// `pane` runs in the window with this key.
pub(crate) fn window_pane(key: &str) -> Option<&str> {
    key.strip_prefix(WINDOW_PREFIX)
}

/// The own window of a widget: where it was, on a screen that is there now. `screens` limits its size.
fn window_spec(pane: &Pane, screens: &[(f32, f32)]) -> SharedWindowSpec<DesktopState> {
    let (w, h) = kept::window_size(pane.window_size, screens);
    let spec = SharedWindowSpec::new(
        format!("{WINDOW_PREFIX}{}", pane.id),
        pane.name.clone(),
        (w, h),
        crate::ui::widget_panes::render_window,
    )
    .options(WindowOptions::default().always_on_top(pane.top).min_size(FLOAT_MIN))
    .on_placement(|st: &mut DesktopState, at, tx: &mut Tx| {
        if let Some(pane) = tx.window_key().and_then(window_pane).and_then(|id| st.pane_mut(id)) {
            pane.window_size = at.logical_content_size();
            pane.window_at = Some(at.logical_position());
        }
        false
    })
    .on_focus(|st: &mut DesktopState, focused, tx: &mut Tx| {
        if let Some(pane) = tx.window_key().and_then(window_pane).and_then(|id| st.pane_mut(id)) {
            pane.focused = focused;
        }
    })
    .on_close(|st: &mut DesktopState, tx: &mut Tx| {
        if let Some(id) = tx.window_key().and_then(window_pane).map(str::to_owned) {
            st.window_closed(&id);
        }
    });
    match pane.window_at {
        // Rune drops a place that no screen shows now, and the window opens where a new one would.
        Some((x, y)) => spec.window_placement(WindowPlacement {
            position: (x.round() as i32, y.round() as i32),
            content_size: (w.round() as u32, h.round() as u32),
            scale: 1.0,
            ..Default::default()
        }),
        None => spec,
    }
}

impl DesktopState {
    pub(crate) fn pane_mut(&mut self, id: &str) -> Option<&mut Pane> {
        self.panes.list.iter_mut().find(|p| p.id == id)
    }

    /// Opens a widget at the right. An open one comes to the front, with the version that the person chose now.
    pub(crate) fn open_pane(&mut self, id: String, version: Option<u64>) {
        if self.pane_mut(&id).is_some() {
            self.show_pane(&id);
            self.choose_version(&id, version);
            return;
        }
        if self.panes.list.len() >= MAX_PANES {
            self.app.push_notice("error", "Close a widget first: 32 widgets are open.");
            return;
        }
        let mut pane = Pane::new(id.clone(), version, self.now_secs);
        if let Some(at) = self.panes.closed.iter().position(|c| c.id == id) {
            let closed = self.panes.closed.swap_remove(at);
            pane.drafts = closed.drafts;
            pane.typed_at = u64::from(closed.unsaved);
            pane.carry_texts();
        }
        self.panes.list.push(pane);
        self.show_pane(&id);
        self.pane_call(&id, Call::Frame, Request::Frame { id: id.clone(), version });
    }

    /// Brings a widget into view. With no room in its dock it floats, and its place stays the same.
    pub(crate) fn show_pane(&mut self, id: &str) {
        for pane in &mut self.panes.list {
            if pane.id == id {
                pane.over = Some(pane.over.unwrap_or(pane.folded));
                pane.folded = false;
                if let Some(window) = &pane.window {
                    window.open();
                }
            } else if let Some(folded) = pane.over.take() {
                // 1 at a time: they would cover each other.
                pane.folded = folded;
            }
        }
        self.raise_pane(id);
    }

    /// The tab in front of its dock, or the float in front of the others.
    pub(crate) fn raise_pane(&mut self, id: &str) {
        let Some(at) = self.panes.list.iter().position(|p| p.id == id) else { return };
        let place = self.panes.list[at].place;
        if let Some(active) = dock_index(place).and_then(|i| self.panes.active.get_mut(i)) {
            *active = Some(id.to_owned());
        } else {
            let pane = self.panes.list.remove(at);
            self.panes.list.push(pane);
        }
    }

    pub(crate) fn fold_pane(&mut self, id: &str, folded: bool, tx: &mut Tx) {
        self.panes.menu = None;
        let Some(pane) = self.pane_mut(id) else { return };
        tx.announce(format!("{}, {}", pane.title(), if folded { "folded" } else { "open" }), LiveRegion::Polite);
        if folded {
            // One that only floats for now goes back to what it was.
            pane.folded = pane.over.take().unwrap_or(true);
        } else {
            self.show_pane(id);
        }
    }

    fn pane_call(&mut self, id: &str, call: Call, request: Request) {
        let ticket = Uuid::new_v4();
        self.panes.calls.insert(ticket, (id.to_owned(), call));
        self.send_command(BackendCommand::Widget { ticket, request: Box::new(request) });
    }

    /// The person asked for a new start. The texts that nothing saved go along.
    pub(crate) fn reload_pane(&mut self, id: &str) {
        let now = self.now_secs;
        let Some(pane) = self.pane_mut(id) else { return };
        if pane.live {
            pane.ask_leave(rest::Why::Reload, now);
            return;
        }
        pane.carry_texts();
        pane.drop_page();
        self.start_pane(id);
    }

    pub(crate) fn close_pane(&mut self, id: &str) {
        self.panes.menu = None;
        self.notify.withdraw(&format!("{}{id}", alerts::NOTICE));
        if let Some(at) = self.panes.list.iter().position(|p| p.id == id) {
            let pane = self.panes.list.remove(at);
            if pane.has_drafts() {
                // The person only closed it: it offers the text when it opens again.
                self.panes.closed.push(Closed {
                    id: pane.id.clone(),
                    name: pane.title().to_owned(),
                    drafts: pane.drafts.clone(),
                    unsaved: pane.unsaved(),
                });
            }
            if let Some(window) = &pane.window {
                window.close();
            }
        }
        self.panes.calls.retain(|_, (pane, _)| pane != id);
    }

    /// Sign-out or another server: no widget, page or window stays.
    pub(crate) fn close_all_panes(&mut self) {
        let waker = self.panes.waker.take();
        for pane in std::mem::take(&mut self.panes.list) {
            self.notify.withdraw(&format!("{}{}", alerts::NOTICE, pane.id));
            if let Some(window) = &pane.window {
                window.close();
            }
        }
        self.stay_open();
        let quit_answer = std::mem::take(&mut self.panes.quit_answer);
        *self.panes = Panes { waker, quit_answer, ..Default::default() };
    }

    /// Moves the live page. It does not load again.
    pub(crate) fn place_pane(&mut self, id: &str, place: Place, tx: &mut Tx) {
        self.panes.menu = None;
        let Some(pane) = self.pane_mut(id) else { return };
        pane.folded = false;
        pane.over = None;
        if pane.place == Place::Window && place != Place::Window && let Some(window) = pane.window.take() {
            window.close();
        }
        if place == Place::Window && pane.window.is_none() {
            pane.window = Some(tx.open_shared_window(window_spec(pane, &Self::screens())));
        }
        pane.place = place;
        if place != Place::Window {
            pane.back = place;
        }
        tx.announce(format!("{}, {}", pane.title(), place.said()), LiveRegion::Polite);
        self.raise_pane(id);
    }

    /// The widget in front of a dock. The others there are tabs.
    pub(crate) fn active_pane(&self, dock: Place) -> Option<&str> {
        let in_dock = |p: &&Pane| p.place == dock && !p.folded;
        let kept = dock_index(dock).and_then(|i| self.panes.active.get(i)?.as_deref());
        let list = &self.panes.list;
        list.iter()
            .filter(in_dock)
            .find(|p| Some(p.id.as_str()) == kept)
            .or_else(|| list.iter().rev().find(in_dock))
            .map(|p| p.id.as_str())
    }

    /// The pointer went down on a bar, a tab or a pill. `part` is the pointer's place in it, `wide` its width.
    pub(crate) fn press_pane(&mut self, id: &str, part: (f32, f32), wide: f32, rooms: Rooms, from: Part) {
        self.panes.menu = None;
        self.panes.dragged = false;
        let Some(pane) = self.pane_mut(id) else { return };
        let (w, h) = pane.float.map_or(FLOAT, |f| (f.w, f.h));
        // The pointer keeps its part of the bar when a wide dock becomes a small float.
        let grab = ((part.0 / wide.max(1.0) * w).min(w - 20.0), part.1.min(24.0));
        self.panes.held = Some(Held {
            id: id.to_owned(),
            grab,
            rooms,
            rect: Rect::new(0.0, 0.0, w, h),
            dock: None,
            out: false,
            part: from,
            moved: false,
        });
    }

    pub(crate) fn drag_pane(&mut self, at: (f32, f32), far: f32, free: bool) {
        let Some(held) = self.panes.held.as_mut() else { return };
        if !held.moved && far < 4.0 {
            return;
        }
        held.moved = true;
        held.out = outside(at, held.rooms.area);
        held.dock = if held.out { None } else { dock_at(at, &held.rooms) };
        let rect = Rect { x: at.0 - held.grab.0, y: at.1 - held.grab.1, ..held.rect };
        held.rect = if free || held.out { rect } else { snap(rect, &held.rooms) };
        self.panes.dragged = true;
    }

    /// The person lets go. `screen` is the pointer on the desktop, in points.
    pub(crate) fn drop_pane(&mut self, screen: Option<(f64, f64)>, tx: &mut Tx) {
        let Some(held) = self.panes.held.take().filter(|h| h.moved) else { return };
        let place = match held.dock {
            Some(dock) => dock,
            None if held.out => Place::Window,
            None => Place::Float,
        };
        let Some(pane) = self.pane_mut(&held.id) else { return };
        if place == Place::Float {
            pane.float = Some(anchor(held.rect, held.rooms.area));
        }
        if let Some((x, y)) = screen.filter(|_| place == Place::Window) {
            pane.window_at = Some((x - f64::from(held.grab.0), y - f64::from(held.grab.1)));
        }
        self.place_pane(&held.id, place, tx);
    }

    /// A press on a pill or a tab. The end of a drag is not one.
    pub(crate) fn press_tab(&mut self, id: &str, tx: &mut Tx) {
        if !std::mem::take(&mut self.panes.dragged) {
            // The pill or the tab goes away: the keyboard stays with the widget.
            if tx.focused().is_some_and(|key| key.starts_with("pane-") && key.ends_with(id)) {
                tx.focus_when_shown(format!("pane-bar-{id}"), true);
            }
            if self.pane_mut(id).is_some_and(|p| p.folded || p.seen.get().is_none()) {
                self.fold_pane(id, false, tx);
            } else {
                self.raise_pane(id);
            }
        }
    }

    pub(crate) fn size_dock(&mut self, dock: Place, size: f32) {
        if let Some(kept) = dock_index(dock).and_then(|i| self.panes.sizes.get_mut(i)) {
            *kept = Some(size.round());
        }
    }

    /// Alt+W: the bar of the next widget, and after the last one the message box.
    pub(crate) fn next_pane(&mut self, tx: &mut Tx) -> bool {
        // The focus is on a bar, a tab, a pill or the page itself: each key ends with the widget's id.
        let now = tx.focused().map(str::to_owned).unwrap_or_default();
        let ids: Vec<String> = self.panes.list.iter().filter(|p| p.place != Place::Window).map(|p| p.id.clone()).collect();
        let at = ids.iter().position(|id| now.starts_with("pane-") && now.ends_with(id.as_str()));
        match ids.get(at.map_or(0, |i| i + 1)) {
            Some(id) => self.focus_pane(id, tx),
            None if ids.is_empty() => return false,
            None => tx.focus("composer-card-inner", false),
        }
        true
    }

    /// Gives the keyboard to the bar of a widget, or to its pill.
    fn focus_pane(&mut self, id: &str, tx: &mut Tx) {
        let pill = self.panes.list.iter().any(|p| {
            p.id == id && (p.folded || p.seen.get().is_none() && self.active_pane(p.place) == Some(id))
        });
        if pill {
            tx.focus_when_shown(format!("pane-pill-{id}"), true);
        } else {
            self.raise_pane(id);
            tx.focus_when_shown(format!("pane-bar-{id}"), true);
        }
    }

    fn window_closed(&mut self, id: &str) {
        // A quit closes the windows. The widget keeps its place for the next start.
        if self.panes.app_closes || rune::quitting() {
            return;
        }
        if let Some(pane) = self.pane_mut(id).filter(|p| p.place == Place::Window) {
            pane.window = None;
            pane.focused = false;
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
            // The person has no right to it now, so its text goes too.
            self.panes.closed.retain(|c| c.id != id);
            self.app.push_notice("error", "The widget closed: it was deleted, or you have no access now.");
            return None;
        }
        let now = self.now_secs;
        let pane = self.pane_mut(&id)?;
        match (call, result.map(|r| *r)) {
            (_, Ok(Reply::Frame { detail, version, path, html, csp, state })) => {
                pane.name = detail.thing.name;
                pane.version = version;
                pane.offer = false;
                if pane.state.as_ref().is_none_or(|old| old.revision <= state.revision) {
                    pane.state = Some(state);
                }
                pane.page = Some(Page { path, html, csp, start: String::new(), ground: String::new() });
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
                if pane.version != 0 && pane.pinned.unwrap_or(detail.thing.newest_version) != pane.version {
                    self.change_version(&id);
                }
            }
            // A save of a page that is gone. It does not answer for a change of the page that runs now.
            (Call::Change(key, at), result) if pane.queue.front().is_none_or(|c| c.key != key) => match result {
                Ok(Reply::Changed(state)) => {
                    pane.stored_at = pane.stored_at.max(at);
                    if pane.state.as_ref().is_none_or(|old| old.revision < state.revision) {
                        pane.state = Some(state);
                        pane.show_state();
                    }
                }
                Ok(_) => {}
                Err(error) => pane.notice = Some(error.message),
            },
            (_, Ok(Reply::Changed(state))) => {
                if let Some(done) = pane.queue.pop_front() {
                    pane.stored_at = pane.stored_at.max(done.at);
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
            (Call::Change(..), Err(error)) => {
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
        let call = Call::Change(next.key, next.at);
        self.pane_call(id, call, request);
    }

    /// Where a widget's message can go: only to a session that the person sees. A board, the home screen, and the
    /// setup have none.
    fn session_on_screen(&self) -> Option<u64> {
        if self.workspace_board.is_some() || self.setup_shown() {
            return None;
        }
        self.app.active_room().map(|room| room.header.id)
    }

    /// The name of the session that gets a message, as in the list, and whether it is archived.
    pub(crate) fn send_target(&self, session: u64) -> (String, bool) {
        let room = self.app.rooms.get(&session).filter(|room| room.header.id == session);
        match (self.app.session_by_id(session), room) {
            (Some(it), _) => (it.display_title().to_owned(), it.is_archived()),
            (None, Some(room)) => (room.display_title().to_owned(), room.header.archived),
            (None, None) => (format!("Session {session}"), false),
        }
    }

    /// A message with no session gets the one that the person opens.
    fn aim_messages(&mut self) -> bool {
        if !self.panes.list.iter().any(|p| p.ask.as_ref().is_some_and(|a| a.session.is_none())) {
            return false;
        }
        let session = self.session_on_screen();
        for ask in self.panes.list.iter_mut().filter_map(|p| p.ask.as_mut()) {
            ask.session = ask.session.or(session);
        }
        session.is_some()
    }

    /// A message from the page. It is not trusted: a wrong one does nothing.
    fn pane_message(&mut self, id: &str, text: &str, tx: &mut Tx) {
        let Ok(message) = serde_json::from_str::<Value>(text) else { return };
        if message["channel"] != CHANNEL {
            return;
        }
        let session = self.session_on_screen();
        let (now, secs) = (now_ms(), self.now_secs);
        let Some(pane) = self.pane_mut(id) else { return };
        let reply_to = message["id"].as_str().filter(|v| !v.is_empty() && v.len() <= 200).map(str::to_owned);
        match (message["kind"].as_str(), reply_to) {
            (Some("change"), Some(to)) => {
                pane.heard_more(secs);
                let at = pane.shown.unwrap_or(0) + pane.queue.len() as u64;
                let fine = message["ops"].as_array().is_some_and(|ops| (1..=4096).contains(&ops.len()));
                if !fine || pane.queue.len() >= 16 || message["revision"].as_u64() != Some(at) {
                    pane.say(json!({"kind": "changed", "id": to, "ok": false, "error": "Shared data changed. Check the latest value and try again."}));
                    return;
                }
                pane.moment += 1;
                pane.queue.push_back(Change { id: to, ops: message["ops"].clone(), key: Uuid::new_v4(), revision: at, at: pane.moment });
                if pane.queue.len() == 1 {
                    self.send_next_change(id);
                }
            }
            (Some("send"), Some(to)) => {
                pane.heard_more(secs);
                let json = message["json"].as_str().filter(|v| v.len() <= 65_536 && serde_json::from_str::<Value>(v).is_ok());
                let refused = match json {
                    None => "Invalid widget JSON.",
                    Some(_) if pane.seen.get().is_none() => "Open the widget first: only a widget in view can ask.",
                    Some(_) if pane.ask.is_some() => "Another message is awaiting review.",
                    Some(json) => {
                        pane.ask = Some(Ask { reply_to: to, json: json.to_owned(), session, key: Uuid::new_v4(), busy: false });
                        return;
                    }
                };
                pane.say(json!({"kind": "sent", "id": to, "ok": false, "error": refused}));
            }
            (Some("title"), _) => {
                let text: String = one_line(message["text"].as_str().unwrap_or_default()).chars().take(60).collect();
                pane.title = (!text.is_empty()).then_some(text);
            }
            (Some("short"), _) => pane.short = read_short(&message["value"], now),
            (Some("needs"), _) => pane.needs = message["on"] == true && pane.seen.get().is_none(),
            (Some("alert"), _) => {
                if let Some(text) = alerts::read_alert(message["text"].as_str()) {
                    self.ring(id, Some(&text));
                }
            }
            (Some("left"), _) => {
                pane.heard_left(&message["carry"], secs);
                // At once: nothing can come between a last answer and the end of the page.
                self.finish_leave(id, secs);
            }
            (Some("drafts"), _) => pane.heard_drafts(&message["value"]),
            (Some("drawn"), _) => pane.arrive(),
            (Some("memory"), _) => {
                if let Some(kept) = message["json"].as_str().filter(|v| v.len() <= 65_536).and_then(|v| serde_json::from_str(v).ok()) {
                    pane.kept = kept;
                    pane.kept_at += 1;
                }
            }
            // The page did not use the key: it is for the app. A page without the keyboard cannot move the focus.
            (Some("key"), _) if tx.focused() != Some(format!("pane-page-{id}").as_str()) => {}
            (Some("key"), _) if message["key"] == "Escape" => self.focus_pane(id, tx),
            (Some("key"), _) => {
                self.next_pane(tx);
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
        let again = self.follow_places(now);
        self.tell_quit_answer(tx);
        if self.panes.list.is_empty() {
            if let Some(at) = again {
                tx.wake_at_key(WAKE, at);
            }
            return false;
        }
        // The press that ends a drag came before this.
        self.panes.dragged &= self.panes.held.is_some();
        let online = self.widgets_online();
        let kit = crate::theme_kit::build_kit_cached_for_state(self);
        let looks = [false, true].map(|sidebar| crate::ui::widget_panes::page_look(&kit, sidebar));
        let clock = now_ms();
        let mut changed = self.aim_messages();
        let mut next = again.map_or(now + 2.0, |at| at.min(now + 2.0));
        let (rested, at) = self.rest_panes(now);
        changed |= rested;
        next = at.map_or(next, |at| next.min(at));
        for i in 0..self.panes.list.len() {
            let waker = self.panes.waker.clone();
            let Some(pane) = self.panes.list.get_mut(i) else { break };
            let id = pane.id.clone();
            let look = &looks[usize::from(pane.place == Place::Sidebar)];
            if pane.place == Place::Window && pane.window.is_none() && !self.panes.app_closes {
                // It comes back after a start: behind the window that has the keyboard.
                pane.window = Some(tx.open_shared_window(window_spec(pane, &Self::screens()).open_inactive()));
            }
            let in_view = pane.seen.get().is_some();
            if let Some(mut page) = pane.page.clone().filter(|_| pane.web.is_none()) {
                // A folded widget starts with no slot. One in view waits for the first drawing.
                if pane.slot.in_window() || !in_view {
                    let inbox = pane.inbox.clone();
                    inbox.borrow_mut().clear();
                    page.start = json!({"channel": CHANNEL, "theme": look, "kept": pane.kept}).to_string();
                    page.ground = look["vars"]["bg"].as_str().unwrap_or_default().to_owned();
                    pane.kit = page.html.contains("id=\"pocket-kit\"");
                    pane.web = WebView::new(page, move |event| {
                        inbox.borrow_mut().push(event);
                        if let Some(wake) = &waker {
                            wake();
                        }
                    });
                    pane.look = None;
                    pane.attached = false;
                    changed = true;
                } else {
                    next = next.min(now + 0.05);
                }
            }
            if let Some(web) = pane.web.as_ref().filter(|_| !pane.attached) {
                if pane.slot.in_window() {
                    pane.attached = web.attach(&pane.slot);
                } else if in_view {
                    next = next.min(now + 0.05);
                }
            }
            if pane.look.as_ref() != Some(look) && let Some(web) = &pane.web {
                web.set_dark(kit.dark);
                pane.say(json!({"kind": "theme", "value": look}));
                // A page that is not ready yet has the look from its start.
                pane.look = Some(look.clone());
            }
            if pane.live && let Some(web) = &pane.web {
                let seen = pane.seen.get();
                let size = web.size();
                if pane.told != Some((seen, size)) {
                    pane.told = Some((seen, size));
                    pane.say(json!({"kind": "view", "value": {
                        "place": seen.unwrap_or(pane.place).key(),
                        "width": size.0.round(), "height": size.1.round(), "visible": seen.is_some(),
                    }}));
                }
            }
            if pane.over.is_some() && pane.seen.get() == Some(pane.place) {
                // There is room in its dock.
                pane.over = None;
                changed = true;
            }
            if pane.needs && pane.seen.get().is_some() {
                pane.needs = false;
                changed = true;
            }
            let done = pane.short.as_ref().and_then(|s| s.until).map(|until| until <= clock);
            if done.is_some() {
                changed = true;
                next = next.min(now + 1.0);
            }
            let rings = if done == Some(true) { pane.short.take().filter(|s| s.rings) } else { None };
            let due = online && !pane.watching && pane.web.is_some() && now >= pane.due;
            if due {
                pane.watching = true;
            } else if pane.web.is_some() && !pane.watching {
                next = next.min(pane.due);
            }
            if let Some(short) = rings {
                self.ring(&id, short.alert.as_deref());
            }
            changed |= self.see_alert(&id);
            if due {
                self.pane_call(&id, Call::Watch, Request::Watch { id: id.clone() });
            }
            let events = self.panes.list.get(i).map(|p| std::mem::take(&mut *p.inbox.borrow_mut())).unwrap_or_default();
            for event in events {
                changed = true;
                self.pane_event(&id, event, tx);
            }
        }
        if self.panes.list.iter().any(|p| p.leaving.is_some()) {
            next = next.min(now + 0.1);
        }
        tx.wake_at_key(WAKE, next);
        changed
    }

    fn pane_event(&mut self, id: &str, event: Event, tx: &mut Tx) {
        let now = self.now_secs;
        match event {
            Event::Ready(data) => {
                let Some(pane) = self.pane_mut(id) else { return };
                let ready: Value = serde_json::from_str(&data).unwrap_or_default();
                let ticket = pane.page.as_ref().and_then(|p| p.path.split_once("?t=")).map(|(_, t)| t.to_owned());
                if pane.live || ready["ticket"].as_str() != ticket.as_deref() || ready["thing"] != *id {
                    return;
                }
                pane.live = true;
                pane.told = None;
                pane.arrive_at = pane.carry.is_some().then_some(now + rest::DRAWN);
                if pane.kit {
                    let faces = crate::ui::widget_panes::page_fonts();
                    pane.say(json!({"kind": "fonts", "faces": faces}));
                }
                pane.show_state();
                pane.say(json!({"kind": "presence", "people": pane.people}));
            }
            Event::Message(text) => self.pane_message(id, &text, tx),
            Event::Link(url) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.link = crate::links::safe_web_url(&url).map(|u| u.to_string());
                }
            }
            Event::Typed => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.typed = true;
                }
            }
            Event::Blocked(_) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.notice = Some("The widget tried to open another page. The app stopped it.".into());
                }
            }
            Event::Crashed => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.carry_texts();
                    pane.drop_page();
                    pane.notice = Some("The widget stopped. Reload it to continue.".into());
                }
            }
            // In the main window, the app has this key. The own window has no other use for it.
            Event::Shortcut('m', false) if self.pane_mut(id).is_some_and(|p| p.place == Place::Window) => {
                if let Some(web) = self.pane_mut(id).and_then(|p| p.web.as_ref()) {
                    web.minimize_window();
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
