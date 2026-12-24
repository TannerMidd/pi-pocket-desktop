//! The frames around running widgets: the right dock, the floats, the pills and the own windows.
//!
//! The page itself is under the app's drawing (`native_view_under`), so menus and dialogs draw over it.

use super::icons;
use super::sheets_settings::widgets::{compact_btn, kit_focus_ring};
use crate::app_state::DesktopState;
use crate::app_state::widget_panes::{DOCK_MIN, FLOAT_MIN, Pane, Place, window_pane};
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
use crate::text_flow::TextFlow;
use rune::{Align, Cursor, Cx, El, Phase, Side, col, el, row, text};
use rune_kit::{Kit, headless};

/// What a press on a menu item does.
type Press = Box<dyn Fn(&mut DesktopState, &mut rune::Tx)>;

const BAR_H: f32 = 28.0;
const DOCK_WIDTH: f32 = 340.0;
/// The chat keeps this width. A dock that does not fit shows its widgets as pills.
const CHAT_MIN: f32 = 420.0;
const SNAP_EDGE: f32 = 72.0;

fn button(key: String, label: &str, icon: &'static rune::Icon, k: &Kit, t: &PocketTokens, press: impl Fn(&mut DesktopState, &mut rune::Tx) + 'static) -> El {
    let body = row()
        .key(key)
        .size(24.0, 24.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(icon, 14.0, t.muted).a11y_hidden());
    headless::Button::new(kit_focus_ring(body, k))
        .label(label.to_owned())
        .on_press(press)
        .build()
        .help(label.to_owned())
}

/// The name, and on hover or focus: fold, detach, and the menu.
fn bar(pane: &Pane, k: &Kit, t: &PocketTokens, lead: f32) -> El {
    let id = &pane.id;
    let own = pane.place == Place::Window;
    let mut tools = row().items_center().gap(2.0).group_opacity(if own { 0.55 } else { 0.0 }, 1.0);
    if own {
        let (pin, on) = (id.clone(), !pane.top);
        tools = tools.child(compact_btn(format!("pane-top-{id}"), if pane.top { "On top" } else { "Stay on top" }, k, t, move |st| {
            st.pane_on_top(&pin, on);
        }));
    } else {
        let (fold, out) = (id.clone(), id.clone());
        tools = tools
            .child(button(format!("pane-fold-{id}"), "Fold", &icons::CHEVRON_DOWN, k, t, move |st, _| {
                if let Some(pane) = st.pane_mut(&fold) {
                    pane.folded = true;
                }
            }))
            .child(button(format!("pane-detach-{id}"), "Open in its own window", &icons::ARROW_UP_RIGHT, k, t, move |st, tx| {
                st.place_pane(&out, Place::Window, tx);
            }));
    }
    let menu = id.clone();
    tools = tools.child(button(format!("pane-menu-{id}"), "Widget menu", &icons::MORE, k, t, move |st, _| {
        let open = st.panes.menu.as_ref() == Some(&menu);
        st.panes.menu = (!open).then(|| menu.clone());
    }));
    row()
        .key(format!("pane-bar-{id}"))
        .w_full()
        .h(BAR_H)
        .min_h(BAR_H)
        .pl(10.0 + lead)
        .pr(4.0)
        .gap(6.0)
        .items_center()
        .hover_group()
        .child(text(pane.name.clone()).font(k.ty.small_medium).color(t.muted).group_color(t.text).truncate().grow(1.0).min_w(0.0))
        .child(tools)
}

fn question(title: String, body: Option<&str>, yes: El, no: El, k: &Kit, t: &PocketTokens) -> El {
    let mut card = col()
        .w_full()
        .px(10.0)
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

/// All of a pane below its bar: questions to the person, a notice, and the page.
fn body(s: &DesktopState, pane: &Pane, k: &Kit, t: &PocketTokens, radius: f32) -> El {
    let id = &pane.id;
    let mut out = col().w_full().grow(1.0).min_h(0.0);
    if let Some(ask) = &pane.ask {
        let title = ask.session.map(|n| {
            s.app.sessions.iter().find(|it| it.id == n).and_then(|it| it.title.clone()).unwrap_or_else(|| format!("session {n}"))
        });
        let (yes, no) = (id.clone(), id.clone());
        let send = if ask.session.is_some() && !ask.busy {
            compact_btn(format!("pane-send-{id}"), "Send to Pi", k, t, move |st| st.answer_ask(&yes, true))
        } else {
            text(if ask.busy { "Sending…" } else { "Open a session first" }).font(k.ty.small).color(t.muted)
        };
        out = out.child(question(
            title.map_or("Send this message?".into(), |t| format!("Send to Pi in {t}?")),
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
        .on_press(move |st: &mut DesktopState, tx: &mut rune::Tx| st.answer_link(&yes, true, tx))
        .build();
        let stay = no.clone();
        out = out.child(question(
            "This link goes to another site.".into(),
            Some(url),
            open,
            compact_btn(format!("pane-link-stay-{id}"), "Cancel", k, t, move |st| {
                if let Some(pane) = st.pane_mut(&stay) {
                    pane.link = None;
                }
            }),
            k,
            t,
        ));
    }
    if let Some(notice) = &pane.notice {
        let (again, hide) = (id.clone(), id.clone());
        out = out.child(
            row().w_full().px(10.0).py(6.0).gap(6.0).items_center().fill(t.warn_soft)
                .child(text(notice.clone()).font(k.ty.small).color(t.text).flow().grow(1.0).min_w(0.0))
                .child(compact_btn(format!("pane-reload-{id}"), "Reload", k, t, move |st| st.reload_pane(&again)))
                .child(button(format!("pane-notice-{id}"), "Dismiss", &icons::CLOSE, k, t, move |st, _| {
                    if let Some(pane) = st.pane_mut(&hide) {
                        pane.notice = None;
                    }
                })),
        );
    }
    out.child(
        el().key(format!("pane-page-{id}"))
            .role("group")
            .label(format!("{}, widget", pane.name))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(radius)
            .native_view_under(&pane.slot),
    )
}

fn menu(pane: &Pane, k: &Kit, t: &PocketTokens) -> El {
    let id = &pane.id;
    let item = |key: &str, label: &str, on: bool, press: Press| {
        let body = row().key(format!("pane-{key}-{id}")).w_full().h(30.0).px(10.0).gap(8.0).items_center().radius(t.r_control)
            .hover_fill(k.c.hover).cursor(Cursor::Pointer).hit()
            .child(text(label.to_owned()).font(k.ty.ui).color(t.text).grow(1.0));
        let body = if on { body.child(icons::svg(&icons::CHECK, 13.0, t.muted).a11y_hidden()) } else { body };
        headless::Button::new(kit_focus_ring(body, k)).label(label.to_owned()).on_press(press).build()
    };
    let go = |place: Place| {
        let id = id.clone();
        Box::new(move |st: &mut DesktopState, tx: &mut rune::Tx| st.place_pane(&id, place, tx)) as Press
    };
    let (reload, close, top) = (id.clone(), id.clone(), id.clone());
    let on_top = !pane.top;
    let mut list = col().key("pane-menu").role("menu").w(200.0).padding(5.0).radius(t.r_window).fill(t.card_raised).border(1.0, t.hair_strong)
        .box_shadow(t.overlay_shadow(2.0))
        .child(item("right", "Dock at the right", pane.place == Place::Right, go(Place::Right)))
        .child(item("float", "Float", pane.place == Place::Float, go(Place::Float)))
        .child(item("window", "Own window", pane.place == Place::Window, go(Place::Window)));
    if pane.place == Place::Window {
        list = list.child(item("stay", "Stay on top", pane.top, Box::new(move |st, _| st.pane_on_top(&top, on_top))));
    }
    list.child(el().w_full().h(1.0).fill(t.hair))
        .child(item("again", "Reload", false, Box::new(move |st, _| { st.panes.menu = None; st.reload_pane(&reload); })))
        .child(item("close", "Close", false, Box::new(move |st, _| st.close_pane(&close))))
        .anchored(format!("pane-menu-{id}"), Side::Bottom, Align::End, 4.0)
}

/// The width that the right dock takes from the workspace, or `None` when nothing is docked or it does not fit.
pub(crate) fn dock_width(s: &DesktopState, window_w: f32, sidebar: f32) -> Option<f32> {
    s.panes.list.iter().any(|p| p.place == Place::Right && !p.folded).then_some(())?;
    let most = (window_w / 2.0).min(window_w - sidebar - CHAT_MIN);
    (most >= DOCK_MIN).then(|| s.panes.dock_width.unwrap_or(DOCK_WIDTH).clamp(DOCK_MIN, most))
}

pub(crate) fn render_dock(s: &DesktopState, width: f32, tiled: bool, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let gutter = el().key("pane-dock-resize").w(if tiled { 4.0 } else { 5.0 }).h_full().fill(rune::Color::TRANSPARENT).hover_fill(t.brand.alpha(0.55)).cursor(Cursor::ResizeColumn)
        .on_drag(move |st: &mut DesktopState, drag, tx| {
            tx.instant();
            if drag.phase == Phase::Down {
                drag.data = width;
            }
            st.panes.dock_width = Some((drag.data - drag.dx).max(DOCK_MIN).round());
        });
    let mut dock = col().key("pane-dock").w(width).h_full().min_h(0.0).gap(6.0);
    for pane in s.panes.list.iter().filter(|p| p.place == Place::Right && !p.folded) {
        let mut frame = col().key(format!("pane-right-{}", pane.id)).w_full().grow(1.0).min_h(0.0).fill(t.panel)
            .child(bar(pane, k, t, 0.0))
            .child(body(s, pane, k, t, if tiled { (t.r_window - 1.0).max(0.0) } else { 0.0 }));
        frame = if tiled { frame.radius(t.r_window).border(1.0, t.window_border) } else { frame.border_sides([0.0, 0.0, 0.0, 1.0], t.hair) };
        dock = dock.child(frame);
    }
    vec![gutter, dock]
}

/// The floats, the pills and the open menu, from back to front.
pub(crate) fn render_layer(s: &DesktopState, cx: &Cx<DesktopState>, docked: bool, k: &Kit, t: &PocketTokens) -> Vec<El> {
    let (w, h) = cx.window_size();
    let mut out = Vec::new();
    for pane in s.panes.list.iter().filter(|p| p.place == Place::Float && !p.folded) {
        let id = pane.id.clone();
        let size = (pane.size.0.clamp(FLOAT_MIN.0, (w - 24.0).max(FLOAT_MIN.0)), pane.size.1.clamp(FLOAT_MIN.1, (h - 24.0).max(FLOAT_MIN.1)));
        let at = (pane.at.0.clamp(12.0, (w - size.0 - 12.0).max(12.0)), pane.at.1.clamp(12.0, (h - size.1 - 12.0).max(12.0)));
        let corner = pane.id.clone();
        out.push(
            col().key(format!("pane-float-{id}")).absolute(at.0, at.1).size(size.0, size.1).radius(t.r_window).fill(t.panel).border(1.0, t.hair_strong)
                .box_shadow(t.overlay_shadow(2.0))
                .child(bar(pane, k, t, 0.0).cursor(Cursor::Grab).on_drag(move |st: &mut DesktopState, drag, tx| {
                    tx.instant();
                    if drag.phase == Phase::Down {
                        st.panes.menu = None;
                    }
                    let Some(pane) = st.pane_mut(&id) else { return };
                    match drag.phase {
                        Phase::Down => pane.grab = at,
                        _ if drag.cancelled => pane.at = pane.grab,
                        _ => {
                            let snap = |v: f32, far: f32| if (v - 12.0).abs() < 16.0 { 12.0 } else if (v - far).abs() < 16.0 { far } else { v };
                            pane.at = (snap(pane.grab.0 + drag.dx, w - size.0 - 12.0), snap(pane.grab.1 + drag.dy, h - size.1 - 12.0));
                            if drag.phase == Phase::Up && pane.grab.0 + drag.dx + size.0 > w + SNAP_EDGE {
                                pane.at = pane.grab;
                                st.place_pane(&id, Place::Right, tx);
                            }
                        }
                    }
                }))
                .child(body(s, pane, k, t, (t.r_window - 1.0).max(0.0)))
                .child(el().key(format!("pane-size-{corner}")).pin(None, None, Some(0.0), Some(0.0)).size(14.0, 14.0).cursor(Cursor::ResizeNwse).a11y_hidden()
                    .on_drag(move |st: &mut DesktopState, drag, tx| {
                        tx.instant();
                        if let Some(pane) = st.pane_mut(&corner) {
                            if drag.phase == Phase::Down { pane.grab = size; }
                            pane.size = ((pane.grab.0 + drag.dx).max(FLOAT_MIN.0), (pane.grab.1 + drag.dy).max(FLOAT_MIN.1));
                        }
                    })),
        );
    }
    let folded: Vec<&Pane> = s.panes.list.iter().filter(|p| p.place != Place::Window && (p.folded || (p.place == Place::Right && !docked))).collect();
    if !folded.is_empty() {
        let mut pills = row().key("pane-pills").gap(6.0).items_center();
        for pane in folded.iter().rev().take(4) {
            let id = pane.id.clone();
            let body = row().key(format!("pane-pill-{id}")).h(32.0).max_w(220.0).px(12.0).gap(8.0).items_center().radius(16.0).fill(t.card_raised).border(1.0, t.hair_strong)
                .box_shadow(t.overlay_shadow(1.0)).hover_fill(t.card).cursor(Cursor::Pointer).hit()
                .child(el().size(6.0, 6.0).radius(3.0).fill(if pane.live { t.ok } else { t.muted }).a11y_hidden())
                .child(text(pane.name.clone()).font(k.ty.small_medium).color(t.text).truncate());
            pills = pills.child(headless::Button::new(kit_focus_ring(body, k)).label(format!("Open {}", pane.name)).on_press(move |st: &mut DesktopState, _: &mut rune::Tx| {
                if let Some(pane) = st.pane_mut(&id) { pane.folded = false; }
            }).build());
        }
        // 12 above the message box, at the right of the chat.
        let chat = cx.layout("main-pane").unwrap_or([0.0, 0.0, w, h]);
        let floor = cx.layout("composer-card-inner").map_or(chat[1] + chat[3] - 40.0, |c| c[1]);
        out.push(pills.pin(None, None, Some(w - chat[0] - chat[2] + 16.0), Some(h - floor + 12.0)));
    }
    if let Some(pane) = s.panes.menu.as_ref().and_then(|id| s.panes.list.iter().find(|p| p.id == *id && p.place != Place::Window)) {
        out.push(el().key("pane-menu-scrim").absolute(0.0, 0.0).w_full().h_full().hit().a11y_hidden().on_press(|st: &mut DesktopState| st.panes.menu = None));
        out.push(menu(pane, k, t));
    }
    out
}

/// A window of its own: only the widget, below a thin bar with the system's window buttons.
pub(crate) fn render_window(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
    let k = build_kit_cached_for_state(s);
    crate::theme_kit::apply_view_defaults(cx, &k);
    let t = *k.ext::<PocketTokens>();
    let root = col().key("pane-window").w_full().h_full().fill(t.panel);
    let Some(pane) = cx.window_key().and_then(window_pane).and_then(|id| s.panes.list.iter().find(|p| p.id == id && p.place == Place::Window)) else {
        return root;
    };
    let lead = if cfg!(target_os = "macos") { 66.0 } else { 0.0 };
    let mut layer = Vec::new();
    if s.panes.menu.as_ref() == Some(&pane.id) {
        layer.push(el().key("pane-menu-scrim").absolute(0.0, 0.0).w_full().h_full().hit().a11y_hidden().on_press(|st: &mut DesktopState| st.panes.menu = None));
        layer.push(menu(pane, &k, &t));
    }
    rune_kit::root(root.child(bar(pane, &k, &t, lead).window_drag()).child(body(s, pane, &k, &t, 0.0)), layer)
}
