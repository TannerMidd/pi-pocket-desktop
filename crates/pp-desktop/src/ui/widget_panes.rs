//! The frames around running widgets: 4 docks with tabs, the floats, the pills and the own windows.
//!
//! 1 layer over all sessions draws them, with the same keys in every place. A new place changes only the
//! rectangle, so the page glides there and runs on. The page itself is under the app's drawing
//! (`native_view_under`): menus and dialogs draw over it.

use super::icons;
use super::motion;
use super::sheets_settings::widgets::{compact_btn, kit_focus_ring};
use crate::app_state::DesktopState;
use crate::app_state::widget_panes::places::{
    DOCKS, Grip, PEEK, Rect, Rooms, anchor, dock_rect, dock_size, docks_that_fit, first_float, float_rect,
    resize, time_left,
};
use crate::app_state::widget_panes::{Loss, Pane, Part, Place, now_ms, window_pane};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
use rune::{Align, Anim, Color, Cursor, Cx, El, Icon, Key, KeyEvent, Phase, Shadow, Side, Tx, col, el, row, text};
use rune_kit::{Kit, headless};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

pub(crate) const LEFT: Place = Place::Left;
pub(crate) const RIGHT: Place = Place::Right;
pub(crate) const BOTTOM: Place = Place::Bottom;
pub(crate) const SIDEBAR: Place = Place::Sidebar;

/// What a press on a menu item does.
type Press = Box<dyn Fn(&mut DesktopState, &mut Tx)>;

const BAR_H: f32 = 30.0;
/// The part of the edge of a dock or a float that changes its size.
const EDGE_W: f32 = 8.0;
/// Above this the pills are 1 pill with a number.
const PILLS: usize = 4;

macro_rules! place_picture {
    ($ident:ident, $name:literal, $frame:literal, $fill:literal) => {
        static $ident: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                r#"<path d=""#, $frame,
                r#"" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d=""#, $fill,
                r#"" fill="currentColor"/>"#
            ),
        };
    };
}
place_picture!(AT_LEFT, "place-left", "M4 5h16v14H4z", "M4 5h5v14H4z");
place_picture!(AT_RIGHT, "place-right", "M4 5h16v14H4z", "M15 5h5v14h-5z");
place_picture!(AT_BOTTOM, "place-bottom", "M4 5h16v14H4z", "M4 14h16v5H4z");
place_picture!(IN_SIDEBAR, "place-sidebar", "M4 5h16v14H4zM9 5v14", "M4 13h5v6H4z");
place_picture!(FLOATING, "place-float", "M4 5h16v14H4z", "M11 10h6v6h-6z");
place_picture!(OWN_WINDOW, "place-window", "M10 6H4v13h13v-6", "M13 4h7v7h-7z");

static FOLD: Icon = Icon {
    name: "widget-fold",
    view: 24.0,
    body: r#"<path d="M6 12h12" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};
static DETACH: Icon = Icon {
    name: "widget-detach",
    view: 24.0,
    body: r#"<path d="M14 5h5v5M19 5l-8 8M11 6H5v13h13v-6" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const PLACES: [(Place, &str, &Icon); 6] = [
    (Place::Left, "Left", &AT_LEFT),
    (Place::Right, "Right", &AT_RIGHT),
    (Place::Bottom, "Bottom", &AT_BOTTOM),
    (Place::Sidebar, "Sidebar", &IN_SIDEBAR),
    (Place::Float, "Float", &FLOATING),
    (Place::Window, "Own window", &OWN_WINDOW),
];

// The look of a page ---------------------------------------------------------------------------

/// The ground of a widget: that of the conversation, or of the session list.
fn ground(t: &PocketTokens, sidebar: bool) -> Color {
    if sidebar { super::sidebar_surface(t) } else { t.pane }
}

/// The theme for a page of the widget kit. The kit makes its other colours from these.
pub(crate) fn page_look(k: &Kit, sidebar: bool) -> Value {
    use rune_kit::syntax::{Syntax, SyntaxTheme};
    let t = k.ext::<PocketTokens>();
    let code = SyntaxTheme::from_kit(k);
    json!({
        "mode": if k.dark { "dark" } else { "light" },
        "motion": if motion::reduced() { "reduced" } else { "full" },
        "vars": {
            "bg": ground(&t, sidebar).hex(),
            "text": t.text.hex(),
            "body": t.body.hex(),
            "muted": t.muted.hex(),
            "field": t.field.hex(),
            "accent": t.brand.hex(),
            "accent-fill": t.brand_fill.hex(),
            "accent-ink": t.brand_fill_ink.hex(),
            "focus": t.focus_ring.hex(),
            "ok": t.ok.hex(),
            "warn": t.warn.hex(),
            "err": t.err.hex(),
            "blue": code.color(Syntax::Function).hex(),
            "green": code.color(Syntax::String).hex(),
            "violet": code.color(Syntax::Keyword).hex(),
            "yellow": t.warn.hex(),
            "radius": format!("{}px", t.r_control),
            "radius-card": format!("{}px", t.r_card),
        },
    })
}

/// The app's text font, for a page that can load nothing from the app.
pub(crate) fn page_fonts() -> Value {
    use base64::Engine;
    static FACES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    FACES
        .get_or_init(|| {
            let bytes = include_bytes!("../../../../assets/fonts/Geist.woff2");
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            json!([{"family": "Geist", "weight": "100 900", "data": format!("url(data:font/woff2;base64,{data})")}])
        })
        .clone()
}

// The room -------------------------------------------------------------------------------------

/// What the root view knows of its own columns.
pub(crate) struct Columns {
    /// Where the conversation starts, right of the sidebar.
    pub main_x: f32,
    pub top: f32,
    /// The space around the panes, and between them.
    pub pad: f32,
    pub gap: f32,
    pub list: Option<(f32, f32)>,
    /// The width that a docked panel takes from the conversation.
    pub panel: f32,
    /// How far down the window's own buttons reach.
    pub buttons: f32,
}

/// The docks of this drawing.
pub(crate) struct Shell {
    rooms: Rooms,
    shown: [bool; 4],
    size: [f32; 4],
    peek: Option<Place>,
    tiled: bool,
}

/// `None` with no open widget: the app then looks and works as before.
pub(crate) fn shell(s: &DesktopState, cx: &Cx<DesktopState>, at: &Columns, tiled: bool) -> Option<Shell> {
    let panes = &s.panes;
    if panes.list.is_empty() {
        return None;
    }
    let (w, h) = cx.window_size();
    let high = h - at.top - at.pad;
    let rooms = Rooms {
        main: Rect::new(at.main_x, at.top, w - at.main_x - at.pad, high),
        list: at.list.map(|(x, w)| Rect::new(x, at.top, w, high)),
        area: Rect::new(0.0, at.buttons, w, h - at.buttons),
        panel: at.panel,
        gap: at.gap,
        chat: cx.layout("composer-card").map(|[x, y, w, h]| Rect::new(x, y, w, h)),
    };
    panes.rooms.set(rooms);
    let held = panes.held.as_ref().filter(|h| h.moved);
    let wanted = DOCKS.map(|dock| {
        panes.list.iter().any(|p| p.place == dock && !p.folded && held.is_none_or(|h| h.id != p.id))
    });
    let shown = docks_that_fit(&panes.sizes, wanted, &rooms);
    let size = DOCKS.map(|dock| dock_size(&panes.sizes, dock, &rooms));
    Some(Shell { rooms, shown, size, peek: held.and_then(|h| h.dock), tiled })
}

impl Shell {
    fn shows(&self, dock: Place) -> bool {
        DOCKS.iter().zip(self.shown).any(|(d, on)| *d == dock && on)
    }

    /// The room that a dock takes now, without the gap beside it.
    pub(crate) fn room(&self, dock: Place) -> f32 {
        let size = DOCKS.iter().zip(self.size).find(|(d, _)| **d == dock).map_or(0.0, |(_, size)| size);
        if self.shows(dock) {
            size
        } else if self.peek == Some(dock) {
            PEEK
        } else {
            0.0
        }
    }

    /// The same, with the gap.
    pub(crate) fn taken(&self, dock: Place) -> f32 {
        match self.room(dock) {
            0.0 => 0.0,
            size => size + self.rooms.gap,
        }
    }

    /// The height of the conversation and its panels, above the bottom dock.
    pub(crate) fn high(&self) -> f32 {
        self.rooms.main.h - self.taken(Place::Bottom)
    }

    /// The empty column beside the conversation that a side dock covers.
    pub(crate) fn slot(&self, dock: Place) -> Option<El> {
        let size = self.room(dock);
        (size > 0.0).then(|| el().key(format!("pane-slot-{}", dock.key())).w(size).h_full())
    }

    fn rect(&self, s: &DesktopState, dock: Place) -> Option<Rect> {
        let side = (self.taken(Place::Left), self.taken(Place::Right));
        dock_rect(&s.panes.sizes, dock, &self.rooms, side)
    }

    /// Where the pane is now. `None`: a pill, a hidden tab, or its own window.
    fn place(&self, s: &DesktopState, pane: &Pane) -> Option<(Place, Rect)> {
        if let Some(held) = s.panes.held.as_ref().filter(|h| h.moved && h.id == pane.id) {
            return Some((Place::Float, held.rect));
        }
        if pane.folded {
            return None;
        }
        match pane.place {
            Place::Window => None,
            Place::Float => {
                let rect = pane.float.map_or_else(|| first_float(&self.rooms), |f| float_rect(f, self.rooms.area));
                Some((Place::Float, rect))
            }
            // No room, and the person wants to see it.
            dock if pane.over.is_some() && !self.shows(dock) => {
                let rect = pane.float.map_or_else(|| first_float(&self.rooms), |f| float_rect(f, self.rooms.area));
                Some((Place::Float, rect))
            }
            dock => (self.shows(dock) && s.active_pane(dock) == Some(&pane.id))
                .then(|| self.rect(s, dock).map(|rect| (dock, rect)))?,
        }
    }

    fn is_pill(&self, s: &DesktopState, pane: &Pane) -> bool {
        // The pill that the person drags stays until the end: it has the pointer.
        let away = s.panes.held.as_ref().is_some_and(|h| h.moved && h.id == pane.id && h.part != Part::Pill);
        pane.place != Place::Window && !away && (pane.folded || (pane.place.is_dock() && !self.shows(pane.place) && pane.over.is_none()))
    }
}

// The parts ------------------------------------------------------------------------------------

/// The soft light under a float: near and far, as the web app.
fn float_shadows(t: &PocketTokens) -> [Shadow; 2] {
    let shade = if t.is_light { 0.06 } else { 0.12 };
    let one = |y, blur, spread, alpha| Shadow { x: 0.0, y, blur, spread, color: Color::BLACK.alpha(alpha), inset: false };
    [one(2.0, 8.0, 0.0, shade), one(24.0, 72.0, -8.0, shade * 3.0)]
}

fn glide() -> Anim {
    if motion::reduced() { Anim::INSTANT } else { motion::ease(0.24) }
}

fn button(key: String, label: &str, icon: &'static Icon, k: &Kit, t: &PocketTokens, press: impl Fn(&mut DesktopState, &mut Tx) + 'static) -> El {
    let body = row()
        .key(key)
        .size(26.0, 26.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(icon, 15.0, t.muted).a11y_hidden());
    headless::Button::new(kit_focus_ring(body, k))
        .label(label.to_owned())
        .on_press(press)
        .build()
        .help(label.to_owned())
}

fn dot(t: &PocketTokens, color: Color) -> El {
    t.status_dot(6.0, color).a11y_hidden()
}

fn short_text(pane: &Pane) -> Option<String> {
    let short = pane.short.as_ref()?;
    Some(short.until.map_or_else(|| short.text.clone(), |until| time_left(until, now_ms())))
}

/// The pointer on a bar, a tab or a pill: a drag moves the widget.
fn grabs(part: El, id: &str, rooms: Rooms, part_of: Part) -> El {
    let id = id.to_owned();
    part.on_drag(move |st: &mut DesktopState, drag, tx| {
        tx.instant();
        let [x, y] = drag.window_point();
        match drag.phase {
            Phase::Down => st.press_pane(&id, (drag.x, drag.y), drag.w, rooms, part_of),
            _ if drag.cancelled || drag.escaped => st.panes.held = None,
            Phase::Up => {
                let scale = f64::from(tx.scale()).max(0.1);
                let screen = drag.screen_point().map(|(x, y)| (f64::from(x) / scale, f64::from(y) / scale));
                tx.animated();
                st.drop_pane(screen, tx);
            }
            _ => st.drag_pane((x, y), drag.dx.hypot(drag.dy), drag.press_mods.alt),
        }
    })
}

/// The keys on a bar: Enter or Space for the menu, F to fold, the arrows to move or to change the tab.
fn bar_key(st: &mut DesktopState, id: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    let step = match &ev.key {
        Key::Enter => {
            st.panes.menu = Some(id.to_owned());
            tx.focus_next_in("pane-menu", true);
            return true;
        }
        Key::Text(text) if text == " " => {
            st.panes.menu = Some(id.to_owned());
            tx.focus_next_in("pane-menu", true);
            return true;
        }
        Key::Text(text) if text.eq_ignore_ascii_case("f") => {
            st.fold_pane(id, true, tx);
            tx.focus_when_shown(format!("pane-pill-{id}"), true);
            return true;
        }
        Key::Escape => {
            tx.focus("composer-card-inner", false);
            return true;
        }
        Key::Left => (-16.0, 0.0),
        Key::Right => (16.0, 0.0),
        Key::Up => (0.0, -16.0),
        Key::Down => (0.0, 16.0),
        _ => return false,
    };
    let rooms = st.panes.rooms.get();
    let Some(pane) = st.pane_mut(id) else { return false };
    if pane.place == Place::Float {
        let now = pane.float.map_or_else(|| first_float(&rooms), |f| float_rect(f, rooms.area));
        let next = if ev.mods.shift {
            resize(now, (1, 1), step.0, step.1, rooms.area)
        } else {
            Rect { x: now.x + step.0, y: now.y + step.1, ..now }
        };
        pane.float = Some(anchor(next, rooms.area));
        return true;
    }
    if pane.over.is_some() {
        return false;
    }
    let dock = pane.place;
    let tabs: Vec<String> = in_dock(st, dock).map(|p| p.id.clone()).collect();
    let Some(at) = tabs.iter().position(|t| t == id).filter(|_| tabs.len() > 1) else { return false };
    let next = if step.0 + step.1 > 0.0 { at + 1 } else { at + tabs.len() - 1 } % tabs.len();
    if let Some(next) = tabs.get(next) {
        st.raise_pane(next);
        tx.focus_when_shown(format!("pane-bar-{next}"), true);
    }
    true
}

fn in_dock(s: &DesktopState, dock: Place) -> impl Iterator<Item = &Pane> {
    let held = s.panes.held.as_ref().filter(|h| h.moved).map(|h| h.id.as_str());
    s.panes.list.iter().filter(move |p| p.place == dock && !p.folded && held != Some(p.id.as_str()))
}

/// `front`: the name of 1 of several tabs that shows now. `behind`: the page is not in view, so its short value helps.
fn name(pane: &Pane, front: bool, behind: bool, k: &Kit, t: &PocketTokens) -> El {
    let mut out = row().h_full().w_full().min_w(0.0).gap(6.0).items_center();
    if pane.wants() {
        out = out.child(dot(t, t.brand));
    }
    let label = text(pane.title().to_owned()).font(k.ty.small).truncate().min_w(0.0);
    out = out.child(if front { label.color(t.text) } else { label.color(t.muted).group_color(t.text) });
    if let Some(short) = short_text(pane).filter(|_| behind) {
        out = out.child(text(short).font(k.ty.small).color(t.text));
    }
    out
}

/// The bar of a widget in the app. At rest it shows only the name. `tab` is its number of all tabs in the dock.
fn bar(pane: &Pane, rect: Rect, tab: (usize, usize), rooms: Rooms, held_tab: bool, k: &Kit, t: &PocketTokens) -> El {
    let id = &pane.id;
    let (at, tabs) = tab;
    let wide = tab_width(rect.w, tabs);
    let (fold, out, menu, keys) = (id.clone(), id.clone(), id.clone(), id.clone());
    let tools = row()
        .items_center()
        .group_opacity(0.0, 1.0)
        .child(button(format!("pane-fold-{id}"), "Fold", &FOLD, k, t, move |st, tx| st.fold_pane(&fold, true, tx)))
        .child(button(format!("pane-detach-{id}"), "Open in its own window", &DETACH, k, t, move |st, tx| {
            st.place_pane(&out, Place::Window, tx);
        }))
        .child(button(format!("pane-menu-{id}"), "Widget menu", &icons::MORE, k, t, move |st, _| {
            let open = st.panes.menu.as_ref() == Some(&menu);
            st.panes.menu = (!open).then(|| menu.clone());
        }));
    let title = row().h_full().min_w(0.0).ml(at as f32 * wide).child(name(pane, tabs > 1, false, k, t));
    let title = if tabs > 1 { title.w(wide - 14.0) } else { title.grow(1.0) };
    let mut bar = row()
        .key(if held_tab { format!("pane-tab-{id}") } else { format!("pane-bar-{id}") })
        .absolute(rect.x, rect.y)
        .size(rect.w, BAR_H)
        .pl(12.0)
        .pr(6.0)
        .items_center()
        .hover_group()
        .hit()
        .cursor(Cursor::Grab)
        .role(if tabs > 1 { "tab" } else { "group" })
        .label(pane.title().to_owned())
        .focusable(true)
        .on_key(move |st: &mut DesktopState, ev, tx| bar_key(st, &keys, ev, tx))
        .mount_whole()
        .frame_motion(glide())
        .child(title);
    if tabs > 1 {
        bar = bar.a11y_selected(true).child(el().grow(1.0));
    }
    grabs(kit_focus_ring(bar.child(tools), k), id, rooms, if held_tab { Part::Tab } else { Part::Bar })
}

fn tab_width(wide: f32, tabs: usize) -> f32 {
    ((wide - 108.0) / tabs.max(1) as f32).clamp(24.0, 150.0)
}

/// The name of a widget behind the one that shows in a dock.
fn back_tab(pane: &Pane, rect: Rect, tab: (usize, usize), rooms: Rooms, k: &Kit, t: &PocketTokens) -> El {
    let wide = tab_width(rect.w, tab.1);
    let press = pane.id.clone();
    let body = row()
        .key(format!("pane-tab-{}", pane.id))
        .absolute(rect.x + 12.0 + tab.0 as f32 * wide, rect.y)
        .size(wide - 14.0, BAR_H)
        .hover_group()
        .hit()
        .cursor(Cursor::Grab)
        .role("tab")
        .a11y_selected(false)
        .label(pane.title().to_owned())
        .focusable(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| st.press_tab(&press, tx))
        .child(name(pane, false, wide > 120.0, k, t));
    grabs(kit_focus_ring(body, k), &pane.id, rooms, Part::Tab)
}

fn question(title: String, body: Option<&str>, yes: El, no: El, k: &Kit, t: &PocketTokens) -> El {
    let mut card = col()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(6.0)
        .fill(t.card_raised)
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .child(text(title).font(k.ty.small_medium).color(t.text).flow());
    if let Some(body) = body {
        card = card.child(
            col().w_full().max_h(96.0).scroll(rune::ScrollSpec::default()).padding(6.0).radius(t.r_control).fill(t.well)
                .child(text(body.to_owned()).font(k.ty.small.mono()).color(t.text).flow()),
        );
    }
    card.child(row().w_full().gap(6.0).child(no).child(yes))
}

/// A line above the page with something for the person.
fn strip(t: &PocketTokens) -> El {
    row().w_full().pl(12.0).pr(6.0).py(6.0).gap(6.0).items_center().fill(t.card_raised).border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
}

/// All of a pane below its bar: questions to the person, a notice, and the page.
fn body(s: &DesktopState, pane: &Pane, k: &Kit, t: &PocketTokens, corner: f32, line: [f32; 3]) -> El {
    let id = &pane.id;
    let mut out = col().w_full().grow(1.0).min_h(0.0);
    if let Some(failed) = s.revoke_failed(id) {
        let reason = if !failed {
            "Revoking live access… Data is blocked on this device."
        } else if s.widgets_online() {
            "Revocation not confirmed. Live data is blocked here, but the server may still allow it. Retry to finish."
        } else {
            "Revocation not confirmed. Reconnect and retry. Live data is blocked here."
        };
        let mut warning = strip(t).key(format!("pane-revoking-{id}"))
            .child(text(reason).font(k.ty.small).color(t.warn).flow().min_w(0.0).grow(1.0));
        if failed && s.widgets_online() {
            let id = id.clone();
            warning = warning.child(compact_btn(format!("pane-retry-revoke-{id}"), "Retry", k, t, move |st| st.retry_revoke(&id)));
        }
        out = out.child(warning);
    } else if pane.checking_memory() {
        out = out.child(strip(t).child(text("Checking permission for saved live data…").font(k.ty.small).color(t.muted).flow()));
    } else if let Some(sub) = pane.subscription.as_ref().filter(|s| s.asking) {
        // Keep both answers reachable in a short dock. Nothing on the page can cover the question.
        let (yes, no, page) = (id.clone(), id.clone(), sub.page());
        let title = format!("Let “{}” version {} read all you can see here, live: {}?", pane.name, pane.version, sub.topics());
        return out.key(format!("pane-live-review-{id}")).role("alertdialog").label("Let it read live data?")
            .fill(t.card_raised).px(12.0).py(8.0).gap(8.0)
            .child(col().w_full().min_h(0.0).gap(6.0).scroll(rune::ScrollSpec::default())
                .child(text(title).font(k.ty.small_medium).color(t.text).flow())
                .child(text("Its scripts could send this to others. Allow it only if you trust them.").font(k.ty.small).color(t.warn).flow()))
            .child(row().w_full().gap(6.0).min_h(30.0)
                .child(compact_btn(format!("pane-live-no-{id}"), "Not now", k, t, move |st| st.answer_live(&no, page, false)))
                .child(compact_btn(format!("pane-live-yes-{id}"), "Allow", k, t, move |st| st.answer_live(&yes, page, true))));
    }
    if let Some(ask) = &pane.ask {
        let switch = id.clone();
        let choose = compact_btn(format!("pane-choose-{id}"), if ask.choosing { "Back" } else { "Choose session…" }, k, t, move |st| {
            if let Some(a) = st.pane_mut(&switch).and_then(|p| p.ask.as_mut()).filter(|a| !a.busy) {
                a.choosing = !a.choosing;
            }
        });
        if ask.choosing {
            let mut list = col().w_full().min_h(0.0).grow(1.0).gap(4.0).scroll(rune::ScrollSpec::default());
            for session in s.app.sessions.iter().filter(|s| !s.is_archived()) {
                let (widget, target) = (id.clone(), session.id);
                let label = format!("{} (#{target})", session.display_title());
                list = list.child(compact_btn(format!("pane-target-{id}-{target}"), &label, k, t, move |st| {
                    st.pick_send_session(&widget, target);
                }));
            }
            return out.fill(t.card_raised).padding(8.0).gap(6.0).child(choose).child(list);
        }
        if !ask.busy && s.app.sessions.iter().any(|s| !s.is_archived()) {
            out = out.child(strip(t).child(choose));
        }
        let title = ask.session.map(|n| match s.send_target(n) {
            (name, true) => format!("Send to Pi in the archived session “{name}” (#{n})?"),
            (name, false) => format!("Send to Pi in “{name}” (#{n})?"),
        });
        let (yes, no) = (id.clone(), id.clone());
        let send = if ask.session.is_some() && !ask.busy {
            compact_btn(format!("pane-send-{id}"), "Send to Pi", k, t, move |st| st.answer_ask(&yes, true))
        } else {
            text(if ask.busy { "Sending…" } else { "Open the session that gets it" }).font(k.ty.small).color(t.muted)
        };
        out = out.child(question(
            title.unwrap_or_else(|| "Send this message?".into()),
            Some(&ask.json),
            send,
            compact_btn(format!("pane-cancel-{id}"), "Cancel", k, t, move |st| st.answer_ask(&no, false)),
            k,
            t,
        ));
    }
    if let Some(url) = &pane.link {
        let (yes, no) = (id.clone(), id.clone());
        let open = headless::Button::new(
            row().key(format!("pane-link-open-{id}")).px(10.0).h(26.0).items_center().radius(t.r_control).border(1.0, t.hair_strong)
                .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit().child(text("Open in browser").font(k.ty.small_medium).color(t.text)),
        )
        .label("Open in browser")
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| st.answer_link(&yes, true, tx))
        .build();
        out = out.child(question(
            "This link goes to another site.".into(),
            Some(url),
            open,
            compact_btn(format!("pane-link-stay-{id}"), "Cancel", k, t, move |st| {
                if let Some(pane) = st.pane_mut(&no) {
                    pane.link = None;
                }
            }),
            k,
            t,
        ));
    }
    if let Some(loss) = pane.asks_loss {
        let (yes, no) = (id.clone(), id.clone());
        let (key, verb) = match loss {
            Loss::Load => ("load", "Load"),
            Loss::Close => ("close", "Close"),
        };
        let ask = if pane.may_lose() {
            format!("The app cannot keep what you typed if the widget did not save it. {verb}?")
        } else {
            format!("Some of what you entered cannot be kept. {verb} and lose it?")
        };
        out = out.child(
            strip(t)
                .child(text(ask).font(k.ty.small).color(t.text).flow().grow(1.0).min_w(0.0))
                .child(compact_btn(format!("pane-{key}-no-{id}"), "Cancel", k, t, move |st| st.answer_loss(&no, false)))
                .child(compact_btn(format!("pane-{key}-yes-{id}"), &format!("{verb} anyway"), k, t, move |st| st.answer_loss(&yes, true))),
        );
    } else if pane.offer {
        let load = id.clone();
        let label = pane.pinned.map_or_else(|| "New version ready".to_owned(), |v| format!("Version {v} is ready"));
        out = out.child(
            strip(t)
                .child(text(label).font(k.ty.small).color(t.text).flow().grow(1.0).min_w(0.0))
                .child(compact_btn(format!("pane-version-{id}"), "Load", k, t, move |st| st.reload_pane(&load))),
        );
    }
    if pane.asks_alert {
        let (yes, no) = (id.clone(), id.clone());
        out = out.child(
            strip(t)
                .child(text("Let it alert you with a sound?").font(k.ty.small).color(t.text).flow().grow(1.0).min_w(0.0))
                .child(compact_btn(format!("pane-alert-no-{id}"), "No", k, t, move |st| st.allow_alerts(&no, false)))
                .child(compact_btn(format!("pane-alert-yes-{id}"), "Allow", k, t, move |st| st.allow_alerts(&yes, true))),
        );
    }
    if let Some((words, here)) = pane.aside() {
        let (keep, away, copy) = (id.clone(), id.clone(), words.clone());
        let keep_it = if here {
            compact_btn(format!("pane-text-back-{id}"), "Put back", k, t, move |st| st.answer_aside(&keep, true))
        } else {
            headless::Button::new(
                row().key(format!("pane-text-copy-{id}")).px(10.0).h(26.0).items_center().radius(t.r_control).border(1.0, t.hair_strong)
                    .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit().child(text("Copy").font(k.ty.small_medium).color(t.text)),
            )
            .label("Copy")
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(copy.clone());
                st.answer_aside(&keep, false);
            })
            .build()
        };
        out = out.child(
            strip(t)
                .child(text(format!("Not saved: {words}")).font(k.ty.small).color(t.text).truncate().grow(1.0).min_w(0.0))
                .child(keep_it)
                .child(compact_btn(format!("pane-text-drop-{id}"), "Drop", k, t, move |st| st.answer_aside(&away, false))),
        );
    }
    if let Some(notice) = &pane.notice {
        let (again, hide) = (id.clone(), id.clone());
        out = out.child(
            row().w_full().pl(12.0).pr(6.0).py(6.0).gap(6.0).items_center().fill(t.warn_soft)
                .child(text(notice.clone()).font(k.ty.small).color(t.text).flow().grow(1.0).min_w(0.0))
                .child(compact_btn(format!("pane-reload-{id}"), "Reload", k, t, move |st| st.reload_pane(&again)))
                .child(button(format!("pane-notice-{id}"), "Dismiss", &icons::CLOSE, k, t, move |st, _| {
                    if let Some(pane) = st.pane_mut(&hide) {
                        pane.notice = None;
                    }
                })),
        );
    }
    // The page makes a hole in the drawing: it stays inside the line of the frame.
    let [right, bottom, left] = line;
    // The system rounds a page at all 4 corners, so the hole has them too.
    let inner = (corner - bottom).max(0.0);
    out.child(
        col().w_full().grow(1.0).min_h(0.0).pr(right).pb(bottom).pl(left).child(
            el().key(format!("pane-page-{id}"))
                .role("group")
                .label(format!("{}, widget", pane.title()))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(inner)
                .native_view_under(&pane.slot),
        ),
    )
}

/// The frame of a widget in the app, with an empty place for its bar.
fn frame(s: &DesktopState, pane: &Pane, place: Place, rect: Rect, tiled: bool, k: &Kit, t: &PocketTokens) -> El {
    let sidebar = place == Place::Sidebar;
    // The lines beside and below the page: right, bottom, left.
    let (corner, line) = match place {
        Place::Float => (t.r_window, [1.0; 3]),
        Place::Sidebar => (if tiled { t.r_window - 1.0 } else { 0.0 }, [0.0; 3]),
        _ if tiled => (t.r_window, [1.0; 3]),
        Place::Left => (0.0, [1.0, 0.0, 0.0]),
        Place::Right => (0.0, [0.0, 0.0, 1.0]),
        _ => (0.0, [0.0; 3]),
    };
    let mut out = col()
        .key(format!("pane-box-{}", pane.id))
        .absolute(rect.x, rect.y)
        .size(rect.w, rect.h)
        .fill(ground(t, sidebar))
        .hit()
        // A page below the drawing cannot show through a frame that fades in.
        .mount_whole()
        .frame_motion(glide());
    out = match place {
        Place::Float => {
            let [near, far] = float_shadows(t);
            out.radius(corner).border(1.0, t.hair_strong).box_shadow(near).box_shadow(far)
        }
        Place::Sidebar => out.corners([0.0, 0.0, corner, 0.0]).border_sides([1.0, 0.0, 0.0, 0.0], t.hair),
        _ if tiled => out.radius(corner).border(1.0, t.window_border),
        Place::Left => out.border_sides([0.0, 1.0, 0.0, 0.0], t.hair),
        Place::Right => out.border_sides([0.0, 0.0, 0.0, 1.0], t.hair),
        _ => out.border_sides([1.0, 0.0, 0.0, 0.0], t.hair),
    };
    out.child(el().w_full().h(BAR_H).min_h(BAR_H)).child(body(s, pane, k, t, corner, line))
}

/// The edge of a dock that faces the conversation.
fn dock_edge(s: &DesktopState, shell: &Shell, dock: Place, rect: Rect, t: &PocketTokens) -> El {
    let _ = s;
    let upright = matches!(dock, Place::Left | Place::Right);
    let sign = if dock == Place::Left { 1.0 } else { -1.0 };
    let size = if upright { rect.w } else { rect.h };
    // In the middle of the gap between the panes.
    let gap = if dock == Place::Sidebar { 0.0 } else { shell.rooms.gap / 2.0 };
    let half = EDGE_W / 2.0;
    let at = match dock {
        Place::Left => Rect::new(rect.right() + gap - half, rect.y, EDGE_W, rect.h),
        Place::Right => Rect::new(rect.x - gap - half, rect.y, EDGE_W, rect.h),
        _ => Rect::new(rect.x, rect.y - gap - half, rect.w, EDGE_W),
    };
    let line = el().radius(1.0).group_opacity(0.0, 1.0).fill(t.brand.alpha(0.55)).a11y_hidden();
    let line = if upright { line.w(2.0).h_full() } else { line.h(2.0).w_full() };
    row()
        .key(format!("pane-edge-{}", dock.key()))
        .absolute(at.x, at.y)
        .size(at.w, at.h)
        .items_center()
        .justify_center()
        .hover_group()
        .hit()
        .cursor(if upright { Cursor::ResizeColumn } else { Cursor::ResizeRow })
        .role("separator")
        .label("Widget size")
        .focusable(true)
        .focus_ring(2.0, 0.0, t.focus_ring)
        .on_key(move |st: &mut DesktopState, ev, _| {
            let step = match ev.key {
                Key::Left | Key::Up => -16.0,
                Key::Right | Key::Down => 16.0,
                _ => return false,
            };
            st.size_dock(dock, size + sign * step);
            true
        })
        .on_drag(move |st: &mut DesktopState, drag, tx| {
            tx.instant();
            if drag.phase == Phase::Down {
                drag.data = size;
            }
            let far = if drag.cancelled || drag.escaped { 0.0 } else if upright { drag.dx } else { drag.dy };
            if drag.phase != Phase::Down {
                st.size_dock(dock, drag.data + sign * far);
            }
        })
        .child(line)
}

/// The 8 edges and corners of a float.
fn float_grips(id: &str, rect: Rect, area: Rect) -> Vec<El> {
    const GRIPS: [(Grip, &str, Cursor); 8] = [
        ((0, -1), "n", Cursor::ResizeNs),
        ((0, 1), "s", Cursor::ResizeNs),
        ((1, 0), "e", Cursor::ResizeEw),
        ((-1, 0), "w", Cursor::ResizeEw),
        ((1, -1), "ne", Cursor::ResizeNesw),
        ((-1, 1), "sw", Cursor::ResizeNesw),
        ((-1, -1), "nw", Cursor::ResizeNwse),
        ((1, 1), "se", Cursor::ResizeNwse),
    ];
    let along = |g: i8, from: f32, size: f32, corner: bool| match (g, corner) {
        (0, _) => (from + EDGE_W, size - 2.0 * EDGE_W),
        (-1, true) => (from - 5.0, 14.0),
        (-1, false) => (from - 5.0, EDGE_W),
        (_, true) => (from + size - 9.0, 14.0),
        (_, false) => (from + size - 3.0, EDGE_W),
    };
    GRIPS
        .into_iter()
        .map(|(grip, name, cursor)| {
            let corner = grip.0 != 0 && grip.1 != 0;
            let (x, w) = along(grip.0, rect.x, rect.w, corner);
            let (y, h) = along(grip.1, rect.y, rect.h, corner);
            let owner = id.to_owned();
            el().key(format!("pane-grip-{name}-{id}")).absolute(x, y).size(w, h).hit().cursor(cursor).a11y_hidden().on_drag(
                move |st: &mut DesktopState, drag, tx| {
                    tx.instant();
                    if drag.phase == Phase::Down {
                        drag.data_rect = [rect.x, rect.y, rect.w, rect.h];
                        st.raise_pane(&owner);
                        return;
                    }
                    let [x, y, w, h] = drag.data_rect;
                    let from = Rect::new(x, y, w, h);
                    let stop = drag.cancelled || drag.escaped;
                    let now = if stop { from } else { resize(from, grip, drag.dx, drag.dy, area) };
                    if let Some(pane) = st.pane_mut(&owner) {
                        pane.float = Some(anchor(now, area));
                    }
                },
            )
        })
        .collect()
}

fn menu(s: &DesktopState, pane: &Pane, k: &Kit, t: &PocketTokens) -> El {
    let id = &pane.id;
    let alerts = s.panes.alerts.get(id).copied();
    let item = |key: &str, label: &str, on: bool, press: Press| {
        let body = row().key(format!("pane-{key}-{id}")).w_full().h(30.0).px(8.0).gap(8.0).items_center().radius(t.r_control)
            .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit()
            .child(text(label.to_owned()).font(k.ty.small).color(t.text).grow(1.0));
        let body = if on { body.child(icons::svg(&icons::CHECK, 13.0, t.muted).a11y_hidden()) } else { body };
        headless::Button::new(kit_focus_ring(body, k)).label(label.to_owned()).on_press(press).build()
    };
    let mut places = row().w_full().justify_between();
    for (place, label, icon) in PLACES {
        let (id, on) = (id.clone(), pane.place == place);
        let body = row().key(format!("pane-{}-{id}", place.key())).size(28.0, 28.0).items_center().justify_center().radius(t.r_control)
            .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit()
            .child(icons::svg(icon, 20.0, if on { t.brand } else { t.muted }).a11y_hidden());
        let press = move |st: &mut DesktopState, tx: &mut Tx| st.place_pane(&id, place, tx);
        places = places.child(
            headless::Button::new(kit_focus_ring(body, k)).label(label).on_press(press).build().checked(on).help(label),
        );
    }
    let line = || el().w_full().h(1.0).my(4.0).fill(t.hair);
    let (reload, close, top, more) = (id.clone(), id.clone(), id.clone(), id.clone());
    let (on_top, version) = (!pane.top, (pane.version != 0).then_some(pane.version));
    let mut list = col().key("pane-menu").role("menu").label(pane.title().to_owned()).on_key(menu_key(id.clone())).w(196.0).padding(4.0).radius(t.r_window).fill(t.card_raised)
        .border(1.0, t.hair_strong).box_shadow(t.overlay_shadow(2.0)).child(places).child(line());
    if pane.place == Place::Window {
        list = list.child(item("stay", "Stay on top", pane.top, Box::new(move |st, _| st.pane_on_top(&top, on_top))));
    }
    if s.revoke_failed(id).is_none() && let Some(sub) = pane.subscription.as_ref().filter(|s| s.online() || s.can_ask()) {
        let (id, page, on) = (id.clone(), sub.page(), sub.online());
        let label = if on { "Revoke live data" } else { "Live data…" };
        list = list.child(item("live", label, on, Box::new(move |st, _| st.live_menu(&id, page, on))));
    }
    if let Some(on) = alerts {
        let id = id.clone();
        list = list.child(item("alerts", "Alerts with sound", on, Box::new(move |st, _| st.allow_alerts(&id, !on))));
    }
    if pane.version != 0 {
        let (id, name) = (id.clone(), pane.name.clone());
        let on = s.widget_index.favorite(&id);
        let label = if on { "Remove favorite" } else { "Favorite" };
        list = list.child(item("favorite", label, on, Box::new(move |st, _| {
            st.panes.menu = None;
            st.toggle_widget_favorite(&id, &name);
        })));
    }
    let change = id.clone();
    let list = list
        .child(item("change", "Change with Pi…", false, Box::new(move |st, _| {
            st.panes.menu = None;
            if st.workspace_board.is_some() || st.app.active_room().is_none() || st.setup_shown() {
                st.app.push_notice("info", "Open the session where you want to ask for changes first.");
            } else if st.app.active_session.is_some_and(|id| st.is_sending(id)) {
                st.app.push_notice("info", "Wait for the current message to send, then try again.");
            } else if pp_state::is_widget_id(&change) {
                // Include only the validated ID, not instructions from a page-controlled title.
                st.insert_into_composer(format!("Change the [widget](/?widget={change}): "));
                st.app.push_notice("info", "Describe your changes in the message box, then review and send.");
            }
        })))
        .child(item("more", "Versions, share, edit…", false, Box::new(move |st, _| {
            st.panes.menu = None;
            st.open_widget(more.clone(), version);
        })))
        .child(item("again", "Reload", false, Box::new(move |st, _| {
            st.panes.menu = None;
            st.reload_pane(&reload);
        })))
        .child(item("close", "Close", false, Box::new(move |st, tx| st.ask_close(&close, tx))))
        .anchored(format!("pane-menu-{id}"), Side::Bottom, Align::End, 2.0);
    motion::menu(list, -4.0)
}

/// Escape goes back to the bar; the arrows go through the menu.
fn menu_key(id: String) -> impl Fn(&mut DesktopState, &KeyEvent, &mut Tx) -> bool + 'static {
    move |st, ev, tx| {
        match ev.key {
            Key::Escape => {
                st.panes.menu = None;
                tx.focus(format!("pane-bar-{id}"), true);
            }
            Key::Down | Key::Right => tx.focus_next_in("pane-menu", true),
            Key::Up | Key::Left => tx.focus_previous_in("pane-menu", true),
            _ => return false,
        }
        true
    }
}

fn menu_scrim() -> El {
    el().key("pane-menu-scrim").absolute(0.0, 0.0).w_full().h_full().hit().a11y_hidden().on_press(|st: &mut DesktopState| st.panes.menu = None)
}

/// While the person drags: a soft fill where the widget would land, and a small mark at each other place.
fn landing(s: &DesktopState, shell: &Shell, t: &PocketTokens) -> Vec<El> {
    let Some(held) = s.panes.held.as_ref().filter(|h| h.moved) else { return Vec::new() };
    DOCKS
        .into_iter()
        .filter_map(|dock| {
            // The other sides without the room that this one opens a little.
            let side = [Place::Left, Place::Right].map(|d| if shell.shows(d) { shell.taken(d) } else { 0.0 });
            let rect = dock_rect(&s.panes.sizes, dock, &shell.rooms, (side[0], side[1]))?;
            let on = held.dock == Some(dock);
            let place = row().key(format!("pane-place-{}", dock.key())).absolute(rect.x, rect.y).size(rect.w, rect.h).inert().a11y_hidden();
            if on {
                return Some(place.radius(t.r_window).fill(t.brand.alpha(0.07)).border(1.0, t.brand.alpha(0.32)));
            }
            let mark = el().radius(2.0).fill(t.brand.alpha(0.4));
            Some(match dock {
                Place::Left => place.items_center().pl(4.0).child(mark.size(3.0, 48.0)),
                Place::Right => place.items_center().justify_end().pr(4.0).child(mark.size(3.0, 48.0)),
                _ => place.items_end().justify_center().pb(4.0).child(mark.size(48.0, 3.0)),
            })
        })
        .collect()
}

/// The docks, the floats and the open menu, from back to front.
pub(crate) fn render_layer(s: &DesktopState, shell: Option<&Shell>, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let Some(shell) = shell else { return Vec::new() };
    let mut out = Vec::new();
    let mut seen: Vec<(&str, Option<Place>)> = Vec::new();
    let held = s.panes.held.as_ref().filter(|h| h.moved).map(|h| h.id.as_str());
    let held_tab = s.panes.held.as_ref().is_some_and(|h| h.part == Part::Tab);
    let order = |p: &&Pane| if held == Some(p.id.as_str()) { 4 } else { u8::from(p.place == Place::Float) + u8::from(p.over.is_some()) * 2 };
    let mut panes: Vec<&Pane> = s.panes.list.iter().collect();
    panes.sort_by_key(order);
    let marks = out.len();
    for pane in panes {
        let Some((place, rect)) = shell.place(s, pane) else {
            if pane.place != Place::Window {
                seen.push((&pane.id, None));
            }
            continue;
        };
        seen.push((&pane.id, Some(place)));
        // The edge of the list has its own line.
        let rect = if place == Place::Sidebar && shell.tiled { Rect { w: rect.w - 1.0, h: rect.h - 1.0, ..rect } } else { rect };
        out.push(frame(s, pane, place, rect, shell.tiled, k, t));
        let tabs: Vec<&Pane> = if place.is_dock() { in_dock(s, place).collect() } else { vec![pane] };
        let at = tabs.iter().position(|p| p.id == pane.id).unwrap_or(0);
        out.push(bar(pane, rect, (at, tabs.len()), shell.rooms, held_tab && held == Some(pane.id.as_str()), k, t));
        for (i, tab) in tabs.iter().enumerate().filter(|(i, _)| *i != at) {
            out.push(back_tab(tab, rect, (i, tabs.len()), shell.rooms, k, t));
        }
        if place.is_dock() {
            out.push(dock_edge(s, shell, place, rect, t));
        } else if held != Some(pane.id.as_str()) && pane.over.is_none() {
            out.extend(float_grips(&pane.id, rect, shell.rooms.area));
        }
    }
    // The marks are under the widget in the hand, and over all else.
    let hand = held.and_then(|_| out.len().checked_sub(2)).unwrap_or(marks);
    for mark in landing(s, shell, t) {
        out.insert(hand, mark);
    }
    if let Some(pane) = s.panes.menu.as_ref().and_then(|id| s.panes.list.iter().find(|p| p.id == *id && p.place != Place::Window)) {
        out.push(menu_scrim());
        out.push(menu(s, pane, k, t));
    }
    tell_seen(s, &seen);
    out
}

/// Before a quit that would lose a text.
pub(crate) fn render_quit(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let ask = s.panes.quit_ask.as_ref()?;
    let first = ask.names.first()?;
    let (who, has) = match ask.names.len() {
        1 => (format!("“{first}”"), "has"),
        2 => (format!("“{first}” and 1 more widget"), "have"),
        n => (format!("“{first}” and {} more widgets", n - 1), "have"),
    };
    let button = |key: &str, label: &str, press: Press| {
        let body = row().key(key.to_owned()).px(14.0).min_h(38.0).items_center().radius(t.r_control).fill(t.card).border(1.0, t.hair_strong)
            .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit().child(text(label.to_owned()).font(k.ty.ui_medium).color(t.text));
        headless::Button::new(kit_focus_ring(body, k)).label(label.to_owned()).on_press(press).build()
    };
    let card = col()
        .label("Quit Pi Pocket?")
        .padding(20.0)
        .gap(16.0)
        .child(text(format!("{who} {has} text that is not saved. Quit and lose it?")).font(k.ty.body_medium).color(t.text).flow())
        .child(
            row().w_full().gap(8.0).justify_end()
                .child(button("widget-quit-cancel", "Cancel", Box::new(|st, _| st.stay_open())))
                .child(button("widget-quit-anyway", "Quit anyway", Box::new(|st, tx| st.quit_anyway(tx)))),
        );
    Some(super::modal::shell("widget-quit", 560.0, 240.0, false, t, card, DesktopState::stay_open))
}

/// The page hears soon where it is, and if anyone can see it.
fn tell_seen(s: &DesktopState, seen: &[(&str, Option<Place>)]) {
    let mut changed = false;
    for (id, place) in seen {
        if let Some(pane) = s.panes.list.iter().find(|p| p.id == *id) {
            changed |= pane.seen.replace(*place) != *place;
        }
    }
    if let Some(wake) = s.panes.waker.as_ref().filter(|_| changed) {
        wake();
    }
}

/// The pills, in a row of their own above the message box: they never cover a line of the chat.
pub(crate) fn render_pills(s: &DesktopState, shell: Option<&Shell>, k: &Kit, t: &PocketTokens) -> Option<El> {
    let shell = shell?;
    let folded: Vec<&Pane> = s.panes.list.iter().filter(|p| shell.is_pill(s, p)).collect();
    if folded.is_empty() {
        return None;
    }
    let shape = |key: String| {
        row().key(key).h(32.0).max_w(220.0).px(12.0).gap(7.0).items_center().radius(16.0).fill(t.card_raised).border(1.0, t.hair_strong)
            .hover_border(t.brand.alpha(0.5)).cursor(Cursor::Pointer).hit()
    };
    let mut pills = row().key("pane-pills").w_full().gap(6.0).justify_end().items_center();
    let many = folded.len() > PILLS;
    if many {
        let label = if s.panes.all_pills { "Show fewer".to_owned() } else { format!("{} widgets", folded.len()) };
        let body = shape("pane-pills-all".into()).child(text(label.clone()).font(k.ty.small).color(t.text));
        pills = pills.flex_wrap().child(
            headless::Button::new(kit_focus_ring(body, k))
                .label(label)
                .on_press(|st: &mut DesktopState, _: &mut Tx| st.panes.all_pills = !st.panes.all_pills)
                .build(),
        );
    }
    // A new pill comes at the left end.
    for pane in folded.iter().rev().filter(|_| !many || s.panes.all_pills) {
        let held = s.panes.held.as_ref().is_some_and(|h| h.moved && h.id == pane.id);
        let tone = match pane.short.as_ref().and_then(|s| s.tone) {
            _ if pane.wants() => t.brand,
            Some("ok") => t.ok,
            Some("warn") => t.warn,
            Some("accent") => t.brand,
            _ => t.muted,
        };
        let press = pane.id.clone();
        let short = short_text(pane);
        let label = format!("Open {}{}", pane.title(), short.as_ref().map(|s| format!(", {s}")).unwrap_or_default());
        let mut body = shape(format!("pane-pill-{}", pane.id))
            .child(dot(t, tone))
            .child(text(pane.title().to_owned()).font(k.ty.small).color(t.body).truncate().min_w(0.0));
        if let Some(short) = short {
            body = body.child(text(short).font(k.ty.small).color(t.text));
        }
        if let Some(progress) = pane.short.as_ref().and_then(|s| s.progress) {
            body = body.child(el().absolute(12.0, 29.0).w_full().pr(24.0).h(2.0).inert()
                .child(el().w_frac(progress).h_full().radius(1.0).fill(tone)));
        }
        let pill = headless::Button::new(kit_focus_ring(body, k))
            .label(label)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| st.press_tab(&press, tx))
            .build()
            .opacity(if held { 0.0 } else { 1.0 });
        pills = pills.child(grabs(pill, &pane.id, shell.rooms, Part::Pill));
    }
    let mut column = col().w_full().child(pills);
    column = match s.app.column_width {
        pp_state::ColumnWidth::Comfortable => column.max_w(860.0),
        pp_state::ColumnWidth::Wide => column.max_w(1200.0),
        pp_state::ColumnWidth::Full => column,
    };
    Some(col().key("pane-pills-wrap").w_full().items_center().px(16.0).pt(6.0).child(column))
}

/// A window of its own: only the widget, below a thin bar with the system's window buttons.
pub(crate) fn render_window(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
    let k = build_kit_cached_for_state(s);
    crate::theme_kit::apply_view_defaults(cx, &k);
    let t = *k.ext::<PocketTokens>();
    let root = col().key("pane-window").w_full().h_full().fill(t.pane);
    let Some(pane) = cx.window_key().and_then(window_pane).and_then(|id| s.panes.list.iter().find(|p| p.id == id && p.place == Place::Window)) else {
        return root;
    };
    tell_seen(s, &[(&pane.id, Some(Place::Window))]);
    let id = &pane.id;
    let (back, more, keys) = (id.clone(), id.clone(), id.clone());
    let tools = row()
        .items_center()
        .group_opacity(0.0, 1.0)
        .child(headless::Button::new(kit_focus_ring(
            row().key(format!("pane-back-{id}")).h(22.0).px(8.0).items_center().radius(t.r_control).hover_fill(k.c.hover).cursor(Cursor::Pointer).hit()
                .child(text("Put back").font(k.ty.small).color(t.text)),
            &k,
        ))
        .label("Put back")
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            if let Some(place) = st.pane_mut(&back).map(|p| p.back) {
                st.place_pane(&back, place, tx);
            }
        })
        .build())
        .child(button(format!("pane-menu-{id}"), "Widget menu", &icons::MORE, &k, &t, move |st, _| {
            let open = st.panes.menu.as_ref() == Some(&more);
            st.panes.menu = (!open).then(|| more.clone());
        }));
    let bar = row()
        .key(format!("pane-bar-{id}"))
        .w_full()
        .h(BAR_H)
        .min_h(BAR_H)
        .pl(if cfg!(target_os = "macos") { 78.0 } else { 12.0 })
        .pr(6.0)
        .items_center()
        .hover_group()
        .role("group")
        .label(pane.title().to_owned())
        .focusable(true)
        .on_key(move |st: &mut DesktopState, ev, tx| matches!(ev.key, Key::Enter | Key::Text(_)) && bar_key(st, &keys, ev, tx))
        .window_drag()
        .child(row().h_full().grow(1.0).min_w(0.0).child(name(pane, false, false, &k, &t)))
        .child(tools);
    let mut layer = Vec::new();
    if s.panes.menu.as_ref() == Some(id) {
        layer.push(menu_scrim());
        layer.push(menu(s, pane, &k, &t));
    }
    rune_kit::root(root.child(bar).child(body(s, pane, &k, &t, 0.0, [0.0; 3])), layer)
}
