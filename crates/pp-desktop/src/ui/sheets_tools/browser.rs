use std::cell::RefCell;
use std::rc::Rc;

use pp_protocol::types::{
    BrowserConsoleEntry,
    ConversationId,
};
use pp_state::{AppAction, RoomState};
use rune::{
    Color, Cursor, Drag, El, Icon, Key, KeyEvent, KeyPlatform, Phase, PhysicalKeyCode,
    PointerEvent, ScrollSpec, SurfaceFit, SurfacePlace, TextEdit, Tx, WheelEvent, col, el, row,
    text,
};
use rune_kit::{Kit, TextInput};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::motion::loaded;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::worker::BackendCommand;

use super::widgets::{badge_pill, primary_icon_button, secondary_button, secondary_icon_button};

// ---------------------------------------------------------------------------
// 9. Docked Browser Inspector Panel
// ---------------------------------------------------------------------------

pub fn render_browser_inspector(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let cid = room.header.id;
    let bstate = room.browser.as_ref();

    let can_back = bstate.is_some_and(|b| b.can_go_back);
    let can_fwd = bstate.is_some_and(|b| b.can_go_forward);
    let is_loading = bstate.is_some_and(|b| b.loading);
    let current_preset = bstate.and_then(|b| b.preset.as_deref()).unwrap_or("");

    let nav_btn =
        |key: &str, icon: &'static Icon, icon_size: f32, tooltip: &'static str, enabled: bool, action: &'static str| -> El {
            let mut btn = row()
                .key(key)
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, if enabled { t.hair_strong } else { t.hair })
                .help(tooltip)
                .child(
                    icons::svg(
                        icon,
                        icon_size,
                        if enabled { t.text } else { t.faint },
                    )
                    .a11y_hidden(),
                );
            if enabled {
                btn = btn.hover_fill(k.c.hover);
            }
            sheet_button(btn, tooltip, !enabled, k, move |st: &mut DesktopState| {
                st.dispatch(AppAction::BrowserAction {
                    id: cid,
                    action: action.to_string(),
                    body: json!({}),
                });
            })
        };

    let nav_row = row()
        .key("browser-nav-row")
        .w_full()
        .gap(5.0)
        .items_center()
        .child(nav_btn(
            "browser-back",
            &icons::ARROW_LEFT,
            14.0,
            "Back",
            can_back,
            "back",
        ))
        .child(nav_btn(
            "browser-fwd",
            &icons::ARROW_RIGHT,
            14.0,
            "Forward",
            can_fwd,
            "forward",
        ))
        .child(nav_btn(
            "browser-reload",
            &icons::RELOAD,
            13.5,
            "Reload",
            true,
            "reload",
        ))
        .child(nav_btn(
            "browser-stop",
            &icons::STOP,
            13.0,
            "Stop",
            is_loading || bstate.is_some_and(|b| b.open),
            "stop",
        ))
        .child(el().grow(1.0))
        .child(secondary_icon_button(
            "browser-sync",
            &icons::RELOAD,
            13.0,
            "Sync",
            k,
            &t,
            move |st| {
                st.dispatch(AppAction::LoadBrowser(cid));
            },
        ));

    let url_input = TextInput::new(&s.browser_url_edit)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder(
            bstate
                .map(|b| b.url.as_str())
                .filter(|u| !u.is_empty() && *u != "about:blank")
                .unwrap_or("https://… or localhost:5173"),
        )
        .width(None)
        .height(40.0)
        .on_edit(|st: &mut DesktopState| &mut st.browser_url_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_browser_url(st, cid);
        })
        .build(k);

    let go_btn = primary_icon_button(
        "browser-go-btn",
        &icons::ARROW_RIGHT,
        13.0,
        "Go",
        k,
        &t,
        move |st| {
            submit_browser_url(st, cid);
        },
    );

    let url_row = row()
        .key("browser-url-row")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(&icons::GLOBE, 14.0, t.muted))
        .child(
            el().key("browser-url-slot")
                .grow(1.0)
                .fluid()
                .child(url_input),
        )
        .child(go_btn);

    let preset_pill = |id: &'static str, label: &'static str| -> El {
        let active = current_preset.eq_ignore_ascii_case(id);
        let body = row()
            .key(format!("browser-preset-{id}"))
            .min_w(24.0)
            .min_h(34.0)
            .px(11.0)
            .py(5.0)
            .items_center()
            .justify_center()
            .radius(t.r_row)
            .fill(if active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.5)
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }));
        sheet_toggle(body, label, None, active, k, move |st: &mut DesktopState| {
            st.dispatch(AppAction::BrowserAction {
                id: cid,
                action: "viewport".to_string(),
                body: json!({ "viewport": id }),
            });
        })
    };

    let fit_on = s.browser_fit;
    let fit_body = row()
        .key("browser-fit-toggle")
        .min_w(24.0)
        .min_h(34.0)
        .px(11.0)
        .py(5.0)
        .items_center()
        .justify_center()
        .radius(t.r_control)
        .fill(if fit_on { t.brand_soft } else { t.well })
        .border(
            1.0,
            if fit_on {
                t.brand.alpha(0.5)
            } else {
                t.hair
            },
        )
        .hover_fill(if fit_on { t.brand_soft } else { k.c.hover })
        .child(
            text("Fit")
                .font(k.ty.small_medium)
                .color(if fit_on { t.brand } else { t.muted }),
        );
    let fit_toggle = sheet_toggle(
        fit_body,
        "Fit",
        Some("Scale the page image to the panel width"),
        fit_on,
        k,
        |st: &mut DesktopState| {
            st.browser_fit = !st.browser_fit;
        },
    );

    let presets_row = row()
        .key("browser-presets-row")
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(text("Viewport").font(k.ty.small).color(t.muted))
        .child(
            row()
                .role("group")
                .label("Viewport")
                .padding(2.0)
                .gap(2.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(preset_pill("desktop", "Desktop"))
                .child(preset_pill("tablet", "Tablet"))
                .child(preset_pill("mobile", "Mobile")),
        )
        .child(fit_toggle);

    let mut controls = col()
        .key("browser-controls")
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(nav_row)
        .child(url_row)
        .child(presets_row);

    // Detected local dev servers quick-open chips
    if !room.browser_servers.is_empty() {
        let mut srv_chips = row()
            .key("browser-servers-row")
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .items_center()
            .child(text("Local").font(k.ty.small).color(t.muted));

        for (idx, srv) in room.browser_servers.iter().enumerate() {
            let chip_label = if srv.title.trim().is_empty() {
                format!(":{}", srv.port)
            } else {
                format!(":{} · {}", srv.port, srv.title.trim())
            };
            let url_go = srv.url.clone();
            let chip_body = row()
                .key(format!("browser-srv-{idx}-{}", srv.port))
                .fluid()
                .min_w(24.0)
                .min_h(32.0)
                .px(10.0)
                .py(4.0)
                .items_center()
                .justify_center()
                .radius(t.r_pill)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.4))
                .hover_fill(k.c.hover)
                .child(
                    text(&chip_label)
                        .font(k.ty.small_medium)
                        .color(t.ok)
                        .truncate(),
                );
            srv_chips = srv_chips.child(sheet_button(
                chip_body,
                chip_label,
                false,
                k,
                move |st: &mut DesktopState| {
                    st.browser_url_edit.replace_text(&url_go);
                    st.dispatch(AppAction::BrowserAction {
                        id: cid,
                        action: "navigate".to_string(),
                        body: json!({ "url": url_go.clone() }),
                    });
                },
            ));
        }
        controls = controls.child(srv_chips);
    }

    // Status banner
    let browser_error = room.browser_error.as_deref();
    let status_banner = render_browser_status_banner(cid, bstate, browser_error, k, &t);

    // Live interactive JPEG Frame Viewport Stage
    let live_stage = render_browser_live_stage(s, cid, bstate, browser_error, k, &t);

    // Console log entries (bounded scroll)
    let console_header = row()
        .key("browser-console-header")
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .fill(t.card)
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::TERMINAL, 13.5, t.muted))
                .child(
                    text(format!("Console ({})", room.browser_console.len()))
                        .font(k.ty.small_medium)
                        .color(t.muted),
                ),
        )
        .child(secondary_icon_button(
            "browser-console-clear",
            &icons::TRASH,
            13.0,
            "Clear",
            k,
            &t,
            move |st| {
                st.dispatch(AppAction::BrowserAction {
                    id: cid,
                    action: "clear".to_string(),
                    body: json!({}),
                });
            },
        ));

    let mut console_inner = col().w_full().padding(12.0).gap(6.0);
    if room.browser_console.is_empty() {
        console_inner = console_inner.child(
            col().w_full().py(20.0).center().child(
                text("No console output captured yet.")
                    .font(k.ty.small)
                    .color(t.faint),
            ),
        );
    } else {
        for (idx, entry) in room.browser_console.iter().enumerate() {
            console_inner = console_inner.child(render_console_entry(idx, entry, k, &t));
        }
    }

    let console_scroll = col()
        .key("browser-console-scroll")
        .w_full()
        .grow(1.0)
        .min_h(120.0)
        .scroll(ScrollSpec::default())
        .child(console_inner)
        .pocket_scroll_bar(k);

    col()
        .key("browser-inspector")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(controls)
        .child(status_banner)
        .child(live_stage)
        .child(console_header)
        .child(console_scroll)
        .pocket_scroll_bar(k)
}

fn map_browser_local_to_frame(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frame_w: u32,
    frame_h: u32,
) -> Option<(i32, i32)> {
    let fw = frame_w.max(1);
    let fh = frame_h.max(1);
    if let Some([sx, sy]) = SurfaceFit::Fit.source_point(
        SurfacePlace::CENTRED,
        [w, h],
        (fw, fh),
        [x, y],
    ) {
        Some((
            (sx.round() as i32).clamp(0, fw as i32),
            (sy.round() as i32).clamp(0, fh as i32),
        ))
    } else if w > 0.0 && h > 0.0 {
        let nx = (x / w).clamp(0.0, 1.0);
        let ny = (y / h).clamp(0.0, 1.0);
        Some((
            (nx * fw as f32).round() as i32,
            (ny * fh as f32).round() as i32,
        ))
    } else {
        None
    }
}

fn map_browser_pointer_to_frame(
    ev: PointerEvent,
    frame_w: u32,
    frame_h: u32,
) -> Option<(i32, i32)> {
    map_browser_local_to_frame(ev.x, ev.y, ev.w, ev.h, frame_w, frame_h)
}

fn browser_physical_alnum(code: PhysicalKeyCode) -> Option<char> {
    use PhysicalKeyCode as P;

    const KEYS: [(PhysicalKeyCode, char); 36] = [
        (P::KeyA, 'a'),
        (P::KeyB, 'b'),
        (P::KeyC, 'c'),
        (P::KeyD, 'd'),
        (P::KeyE, 'e'),
        (P::KeyF, 'f'),
        (P::KeyG, 'g'),
        (P::KeyH, 'h'),
        (P::KeyI, 'i'),
        (P::KeyJ, 'j'),
        (P::KeyK, 'k'),
        (P::KeyL, 'l'),
        (P::KeyM, 'm'),
        (P::KeyN, 'n'),
        (P::KeyO, 'o'),
        (P::KeyP, 'p'),
        (P::KeyQ, 'q'),
        (P::KeyR, 'r'),
        (P::KeyS, 's'),
        (P::KeyT, 't'),
        (P::KeyU, 'u'),
        (P::KeyV, 'v'),
        (P::KeyW, 'w'),
        (P::KeyX, 'x'),
        (P::KeyY, 'y'),
        (P::KeyZ, 'z'),
        (P::Digit0, '0'),
        (P::Digit1, '1'),
        (P::Digit2, '2'),
        (P::Digit3, '3'),
        (P::Digit4, '4'),
        (P::Digit5, '5'),
        (P::Digit6, '6'),
        (P::Digit7, '7'),
        (P::Digit8, '8'),
        (P::Digit9, '9'),
    ];
    KEYS.iter().find(|(k, _)| *k == code).map(|&(_, c)| c)
}

/// The lowercase letter or digit of an Alt/Option chord: matches single ASCII characters first,
/// then the key's unmodified character (`Tx::key_base`) and physical key (`Tx::physical_key`),
/// as `keys.rs::alt_chord_char` and web `browser-panel.js` (`event.code`) do (X-344).
fn browser_alt_chord_char(ev: &KeyEvent, tx: &Tx) -> Option<char> {
    let alnum = |c: char| c.is_ascii_alphanumeric().then(|| c.to_ascii_lowercase());
    if let Key::Text(t) = &ev.key {
        let mut chars = t.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && let Some(c) = alnum(c)
        {
            return Some(c);
        }
    }
    tx.key_base()
        .and_then(alnum)
        .or_else(|| tx.physical_key().and_then(browser_physical_alnum))
}

fn is_cmd_shortcut_char(ev: &KeyEvent, ch: char, platform: KeyPlatform) -> bool {
    if ev.is_command(ch) {
        return true;
    }
    // The app's Mod key: ⌘ on macOS, where Control+letter goes to the page (CIFIX-1).
    if !crate::keys::mod_held(ev.mods, platform) || ev.mods.alt {
        return false;
    }
    if let Key::Text(c) = &ev.key
        && c.len() == 1
    {
        let lower = ch.to_ascii_lowercase();
        let b = c.as_bytes()[0];
        if (b as char).to_ascii_lowercase() == lower {
            return true;
        }
        if lower.is_ascii_lowercase() && b == (lower as u8 - b'a' + 1) {
            return true;
        }
    }
    false
}

/// Keys the app keeps even while the browser stage has keyboard focus: capture-phase shortcuts
/// (`Cmd/Ctrl` + `K/B/F/M///R/N`) and `Alt` navigation/panel shortcuts (`keys.rs` & web `appKey`).
fn is_browser_stage_app_shortcut(ev: &KeyEvent, tx: &Tx) -> bool {
    let platform = tx.key_platform();
    if !ev.mods.alt
        && ['k', 'b', 'f', 'm', '/', 'r', 'n']
            .into_iter()
            .any(|ch| is_cmd_shortcut_char(ev, ch, platform))
    {
        return true;
    }

    let mod_key = crate::keys::mod_held(ev.mods, platform) || matches!(ev.key, Key::Command(_));
    if ev.mods.alt && !mod_key {
        if matches!(ev.key, Key::Up | Key::Down) {
            return true;
        }
        if let Some(c) = browser_alt_chord_char(ev, tx)
            && (('1'..='9').contains(&c) || matches!(c, 'n' | 'e' | 'p' | 'b' | 'a' | 't' | 'v'))
        {
            return true;
        }
    }

    false
}

fn is_browser_stage_paste_chord(ev: &KeyEvent, platform: KeyPlatform) -> bool {
    let is_mac = platform == KeyPlatform::Mac;
    let extra_mod = if is_mac { ev.mods.ctrl } else { ev.mods.logo };
    if !ev.mods.shift && !ev.mods.alt && !extra_mod && is_cmd_shortcut_char(ev, 'v', platform) {
        return true;
    }
    !is_mac
        && matches!(ev.key, Key::Insert)
        && ev.mods.shift
        && !ev.mods.ctrl
        && !ev.mods.cmd
        && !ev.mods.alt
        && !ev.mods.logo
}

/// Maps a Rune `KeyEvent` on the focused browser stage into a `/browser/input` payload, or `None`
/// when the key must stay with the app (Tab navigation, app shortcuts, paste chord, or unmapped).
fn browser_stage_key_event(ev: &KeyEvent, tx: &Tx) -> Option<serde_json::Value> {
    let platform = tx.key_platform();
    if matches!(ev.key, Key::Tab)
        || is_browser_stage_app_shortcut(ev, tx)
        || is_browser_stage_paste_chord(ev, platform)
    {
        return None;
    }

    let is_mac = platform == KeyPlatform::Mac;
    let alt_graph = tx.key_modifier_state().alt_graph();
    let ctrl = ev.mods.ctrl || (!is_mac && ev.mods.cmd);
    let meta = ev.mods.logo || (is_mac && ev.mods.cmd);
    let modifiers = if ev.mods.alt { 1 } else { 0 }
        | if ctrl { 2 } else { 0 }
        | if meta { 4 } else { 0 }
        | if ev.mods.shift { 8 } else { 0 };

    match &ev.key {
        Key::Text(s) => {
            if s.is_empty() {
                return None;
            }
            // Web `browser-panel.js:440-450`: AltGr (Ctrl+Alt), Option on macOS, or multi-unit
            // composed text inserts text directly rather than sending a key chord.
            let option_mac = is_mac && ev.mods.alt && !ev.mods.ctrl && !meta;
            let is_altgr = alt_graph || (ctrl && ev.mods.alt);
            if s.encode_utf16().count() > 1 || option_mac || is_altgr {
                return Some(json!({ "type": "text", "text": s }));
            }
            Some(json!({ "type": "key", "key": s, "modifiers": modifiers }))
        }
        Key::Command(ch) => Some(json!({
            "type": "key",
            "key": ch.to_string(),
            "modifiers": modifiers
        })),
        Key::Enter => Some(json!({ "type": "key", "key": "Enter", "modifiers": modifiers })),
        Key::Backspace => Some(json!({ "type": "key", "key": "Backspace", "modifiers": modifiers })),
        Key::Delete => Some(json!({ "type": "key", "key": "Delete", "modifiers": modifiers })),
        Key::Escape => Some(json!({ "type": "key", "key": "Escape", "modifiers": modifiers })),
        Key::Left => Some(json!({ "type": "key", "key": "ArrowLeft", "modifiers": modifiers })),
        Key::Right => Some(json!({ "type": "key", "key": "ArrowRight", "modifiers": modifiers })),
        Key::Up => Some(json!({ "type": "key", "key": "ArrowUp", "modifiers": modifiers })),
        Key::Down => Some(json!({ "type": "key", "key": "ArrowDown", "modifiers": modifiers })),
        Key::Home => Some(json!({ "type": "key", "key": "Home", "modifiers": modifiers })),
        Key::End => Some(json!({ "type": "key", "key": "End", "modifiers": modifiers })),
        Key::PageUp => Some(json!({ "type": "key", "key": "PageUp", "modifiers": modifiers })),
        Key::PageDown => Some(json!({ "type": "key", "key": "PageDown", "modifiers": modifiers })),
        Key::Insert => Some(json!({ "type": "key", "key": "Insert", "modifiers": modifiers })),
        Key::Function(n) if (1..=12).contains(n) => {
            Some(json!({ "type": "key", "key": format!("F{n}"), "modifiers": modifiers }))
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct PendingBrowserWheel {
    local_x: f32,
    local_y: f32,
    stage_size: Option<(f32, f32)>,
    dx: f64,
    dy: f64,
}

fn clean_wheel_delta(v: f64) -> f64 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        v
    }
}

fn flush_pending_browser_wheel(
    st: &mut DesktopState,
    cid: ConversationId,
    pending: &Rc<RefCell<Option<PendingBrowserWheel>>>,
) {
    let Some(p) = pending.borrow_mut().take() else {
        return;
    };
    let dx = clean_wheel_delta(p.dx);
    let dy = clean_wheel_delta(p.dy);
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    let (_, fw, fh) = st
        .browser_frame_meta
        .get(&cid)
        .copied()
        .unwrap_or((0, 1280, 800));
    let (x, y) = p
        .stage_size
        .and_then(|(w, h)| map_browser_local_to_frame(p.local_x, p.local_y, w, h, fw, fh))
        .unwrap_or(((fw / 2) as i32, (fh / 2) as i32));
    st.send_command(BackendCommand::SendBrowserInput {
        conv_id: cid,
        events: vec![json!({
            "type": "wheel",
            "x": x,
            "y": y,
            "dx": dx,
            "dy": dy
        })],
    });
}

/// Routes root paste events into the focused browser stage as `{ "type": "text", "text" }`
/// (matching web `browser-panel.js:306-324` and `browser-paste.js`).
pub(crate) fn handle_browser_stage_paste(st: &mut DesktopState, text: &str, tx: &mut Tx) {
    tx.live_only();
    if text.is_empty()
        || tx.focused() != Some("browser-live-frame")
        || st.app.inspector != pp_state::InspectorTab::Browser
        || st.app.active_modal.is_some()
        || st.overlay.is_some()
        || st.app.launcher_open
    {
        return;
    }
    let Some(cid) = st.app.active_session else {
        return;
    };
    st.send_command(BackendCommand::SendBrowserInput {
        conv_id: cid,
        events: vec![json!({ "type": "text", "text": text })],
    });
}

fn render_browser_live_stage(
    s: &DesktopState,
    cid: ConversationId,
    bstate: Option<&pp_protocol::types::BrowserState>,
    browser_error: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let frame_key = format!("browser:{cid}");
    let frame_meta = s.browser_frame_meta.get(&cid).copied();
    let (_, frame_w, frame_h) = frame_meta
        .or_else(|| {
            s.decoded_images
                .get(&frame_key)
                .and_then(|img| img.size())
                .map(|[w, h]| (0, w.max(1), h.max(1)))
        })
        .unwrap_or_else(|| match bstate.and_then(|b| b.preset.as_deref()) {
            Some("mobile") => (0, 390, 844),
            Some("tablet") => (0, 820, 1180),
            _ => (0, 1280, 800),
        });
    let is_open = bstate.is_some_and(|b| b.open);
    let unavailable = bstate.is_some_and(|b| !b.available);
    let pending = !unavailable && browser_error.is_none() && bstate.is_none_or(|b| b.open || b.loading);

    let meta_badge = if let Some((_seq, w, h)) = frame_meta {
        row()
            .px(8.0)
            .py(2.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.ok_soft)
            .border(1.0, t.ok.alpha(0.32))
            .fluid()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok))
            .child(text(format!("{w}×{h}")).font(k.ty.mono).color(t.ok).truncate())
    } else if pending {
        badge_pill("Waiting…", t.warn, t.warn_soft, k, t)
    } else {
        badge_pill("Offline", t.muted, t.card_raised, k, t)
    };

    let cx = (frame_w / 2) as i32;
    let cy = (frame_h / 2) as i32;

    let scroll_icon_btn =
        |key: &'static str, icon: &'static Icon, icon_size: f32, help_txt: &'static str, dy: i32| -> El {
            let body = row()
                .key(key)
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .help(help_txt)
                .child(icons::svg(icon, icon_size, t.text).a11y_hidden());
            sheet_button(body, help_txt, false, k, move |st: &mut DesktopState| {
                st.send_command(BackendCommand::SendBrowserInput {
                    conv_id: cid,
                    events: vec![json!({
                        "type": "wheel",
                        "x": cx,
                        "y": cy,
                        "dx": 0,
                        "dy": dy
                    })],
                });
            })
        };

    let stage_title = row()
        .gap(6.0)
        .items_center()
        .fluid()
        .child(icons::svg(&icons::GLOBE, 13.5, t.brand))
        .child(
            text("Live Viewport")
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate(),
        )
        .child(meta_badge);

    let stage_actions = row()
        .gap(6.0)
        .items_center()
        .child(scroll_icon_btn(
            "browser-scroll-up",
            &icons::SEND,
            13.0,
            "Scroll up",
            -360,
        ))
        .child(scroll_icon_btn(
            "browser-scroll-down",
            &icons::CHEVRON_DOWN,
            14.0,
            "Scroll down",
            360,
        ))
        .child(secondary_icon_button(
            "browser-reconnect-stream",
            &icons::RELOAD,
            13.0,
            "Reconnect",
            k,
            t,
            move |st| {
                st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
            },
        ));

    let stage_header = row()
        .key("browser-stage-header")
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .fill(t.card)
        .child(stage_title)
        .child(stage_actions);

    let aspect = frame_w.max(1) as f32 / frame_h.max(1) as f32;
    let container = col()
        .key("browser-stage-scroll")
        .w_full()
        .min_h(0.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.desk)
        .border(1.0, t.hair_strong)
        .clip_rounded(k.ext::<pp_design::DesignTokens>().radius.card);
    let container = if s.browser_fit {
        container.max_h(440.0).scroll(ScrollSpec::default())
    } else {
        container.h(300.0).scroll_xy()
    };
    let viewport_box = if let Some(img) = s.decoded_images.get(&frame_key) {
        let base = if s.browser_fit {
            el().key("browser-live-frame")
                .w_full()
                .aspect_ratio(aspect)
        } else {
            el().key("browser-live-frame")
                .w(frame_w.max(1) as f32)
                .h(frame_h.max(1) as f32)
        };
        let pending_wheel: Rc<RefCell<Option<PendingBrowserWheel>>> = Rc::new(RefCell::new(None));
        let interactive_stage = kit_focus_ring(
            base.role("region")
                .label("Live browser page")
                .fill(t.desk)
                .pixels_fit(img.pixels(), SurfaceFit::Fit)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .focus_on_press()
                .hit()
                .help("Click, scroll, or drag on the page; once focused, keys and paste go to the page (Tab leaves)"),
            k,
        )
        .on_wheel(move |_st: &mut DesktopState, ev: WheelEvent, tx: &mut Tx| -> bool {
            tx.live_only();
            if !ev.dx.is_finite() || !ev.dy.is_finite() {
                return true;
            }
            // Rune wheel deltas move content (+dx right, +dy down); web/CDP wheel deltas move
            // the viewport (+dx right, +dy down), so negate both axes.
            let ddx = clean_wheel_delta(-f64::from(ev.dx));
            let ddy = clean_wheel_delta(-f64::from(ev.dy));
            if ddx == 0.0 && ddy == 0.0 {
                return true;
            }
            let schedule_flush = {
                let mut slot = pending_wheel.borrow_mut();
                if let Some(p) = slot.as_mut() {
                    p.local_x = ev.x;
                    p.local_y = ev.y;
                    p.dx += ddx;
                    p.dy += ddy;
                    false
                } else {
                    *slot = Some(PendingBrowserWheel {
                        local_x: ev.x,
                        local_y: ev.y,
                        stage_size: None,
                        dx: ddx,
                        dy: ddy,
                    });
                    true
                }
            };
            if schedule_flush {
                let pending_for_layout = Rc::clone(&pending_wheel);
                tx.read_layout(
                    "browser-live-frame",
                    move |_st: &mut DesktopState, rect, tx| {
                        tx.live_only();
                        if let Some(r) = rect
                            && let Some(p) = pending_for_layout.borrow_mut().as_mut()
                        {
                            p.stage_size = Some((r[2], r[3]));
                        }
                    },
                );
                let pending_for_flush = Rc::clone(&pending_wheel);
                tx.read_highlights_after_layout(
                    "browser-stage-scroll",
                    std::iter::empty::<&str>(),
                    move |st: &mut DesktopState, _batch, tx| {
                        tx.live_only();
                        flush_pending_browser_wheel(st, cid, &pending_for_flush);
                    },
                );
            }
            true
        })
        .on_drag(move |st: &mut DesktopState, d: &mut Drag, tx: &mut Tx| {
            let (_, fw, fh) = st
                .browser_frame_meta
                .get(&cid)
                .copied()
                .unwrap_or((0, 1280, 800));
            let Some((x, y)) = map_browser_local_to_frame(d.x, d.y, d.w, d.h, fw, fh) else {
                return;
            };
            let count = d.clicks.clamp(1, 3);
            let frame_tag = (d.frame_id() & 0x00ff_ffff) as f32;
            match d.phase {
                Phase::Down => {
                    tx.focus("browser-live-frame", false);
                    d.set_data_rect([0.0, 0.0, x as f32, y as f32]);
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "mouse",
                            "action": "down",
                            "x": x,
                            "y": y,
                            "count": count
                        })],
                    });
                }
                Phase::Move => {
                    let [has_moved, last_frame, last_x, last_y] = d.data_rect();
                    if has_moved > 0.5 && last_frame == frame_tag {
                        return;
                    }
                    if last_x as i32 == x && last_y as i32 == y {
                        return;
                    }
                    d.set_data_rect([1.0, frame_tag, x as f32, y as f32]);
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "mouse",
                            "action": "move",
                            "x": x,
                            "y": y,
                            "pressed": true
                        })],
                    });
                }
                Phase::Up => {
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "mouse",
                            "action": "up",
                            "x": x,
                            "y": y,
                            "count": count
                        })],
                    });
                }
            }
        })
        .on_secondary_press_local(move |st: &mut DesktopState, ev: PointerEvent, tx: &mut Tx| {
            tx.focus("browser-live-frame", false);
            let (_, fw, fh) = st
                .browser_frame_meta
                .get(&cid)
                .copied()
                .unwrap_or((0, 1280, 800));
            if let Some((x, y)) = map_browser_pointer_to_frame(ev, fw, fh) {
                st.send_command(BackendCommand::SendBrowserInput {
                    conv_id: cid,
                    events: vec![json!({
                        "type": "click",
                        "x": x,
                        "y": y,
                        "button": "right"
                    })],
                });
            }
        })
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| -> bool {
            let Some(payload) = browser_stage_key_event(ev, tx) else {
                return false;
            };
            st.send_command(BackendCommand::SendBrowserInput {
                conv_id: cid,
                events: vec![payload],
            });
            true
        });

        // Keep the entrance on the stable stage key, never on a frame sequence number.
        container.child(loaded(interactive_stage))
    } else {
        let placeholder = col().key("browser-live-placeholder").w_full();
        let placeholder = if s.browser_fit {
            placeholder.aspect_ratio(aspect).max_h(440.0)
        } else {
            placeholder.h_full()
        };
        let placeholder = placeholder
            .padding(12.0)
            .gap(8.0)
            .center()
            .child(if pending {
                working_mark(WorkingKind::Spinner, 16.0, t.brand, "browser-spinner", t)
            } else {
                icons::svg(&icons::GLOBE, 22.0, t.muted)
            })
            .child(
                text(if browser_error.is_some() {
                    "Reconnect to the server browser."
                } else if unavailable {
                    "Browser unavailable"
                } else if pending {
                    "Waiting for the first frame…"
                } else {
                    "Start the server browser to view and click live frames"
                })
                .font(k.ty.small)
                .color(t.muted)
                .wrap()
                .wrap_anywhere(),
            )
            .child(if unavailable || (pending && !is_open) {
                el()
            } else if is_open {
                secondary_icon_button(
                    "browser-retry-stream",
                    &icons::RELOAD,
                    13.0,
                    "Reconnect stream",
                    k,
                    t,
                    move |st| {
                        st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
                    },
                )
            } else {
                primary_icon_button(
                    "browser-open-and-stream",
                    &icons::GLOBE,
                    13.5,
                    "Open browser & stream",
                    k,
                    t,
                    move |st| {
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: "open".to_string(),
                            body: json!({}),
                        });
                        st.send_command(BackendCommand::StartBrowserFrames { conv_id: cid });
                    },
                )
            });
        container.child(placeholder)
    };

    // Quick text-type & key forwarding bar
    let type_key = format!("__browser_type:{cid}");
    let fallback_edit = TextEdit::default();
    let edit_ref = s.surface_text_edits.get(&type_key).unwrap_or(&fallback_edit);
    let tk_edit = type_key.clone();
    let tk_sub = type_key.clone();
    let tk_send = type_key;

    let type_input = TextInput::new(edit_ref)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder("Type into the page…")
        .width(None)
        .height(40.0)
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits.entry(tk_edit.clone()).or_default()
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            send_browser_text_input(st, cid, &tk_sub);
        })
        .build(k);

    let key_btn = |id: &'static str, label: &'static str, key_name: &'static str| -> El {
        secondary_button(id, label, k, t, move |st| {
            st.send_command(BackendCommand::SendBrowserInput {
                conv_id: cid,
                events: vec![json!({ "type": "key", "key": key_name })],
            });
        })
    };

    let input_bar = row()
        .key("browser-input-bar")
        .w_full()
        .px(10.0)
        .pb(8.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(
            el().key("browser-type-slot")
                .grow(1.0)
                .min_w(150.0)
                .child(type_input),
        )
        .child(primary_icon_button(
            "browser-type-send",
            &icons::SEND,
            13.0,
            "Type",
            k,
            t,
            move |st| {
                send_browser_text_input(st, cid, &tk_send);
            },
        ))
        .child(key_btn("browser-key-enter", "Enter", "Enter"))
        .child(key_btn("browser-key-tab", "Tab", "Tab"))
        .child(secondary_icon_button(
            "browser-key-bs",
            &icons::ARROW_LEFT,
            12.5,
            "Bksp",
            k,
            t,
            move |st| {
                st.send_command(BackendCommand::SendBrowserInput {
                    conv_id: cid,
                    events: vec![json!({ "type": "key", "key": "Backspace" })],
                });
            },
        ));

    col()
        .key("browser-live-stage")
        .w_full()
        .gap(6.0)
        .child(stage_header)
        .child(col().w_full().px(10.0).child(viewport_box))
        .child(input_bar)
}

fn send_browser_text_input(st: &mut DesktopState, cid: ConversationId, edit_key: &str) {
    let text_val = st
        .surface_text_edits
        .get_mut(edit_key)
        .map(|ed| {
            let v = ed.text.clone();
            ed.clear();
            v
        })
        .unwrap_or_default();
    if text_val.is_empty() {
        return;
    }
    st.send_command(BackendCommand::SendBrowserInput {
        conv_id: cid,
        events: vec![json!({ "type": "text", "text": text_val })],
    });
}

fn submit_browser_url(st: &mut DesktopState, cid: ConversationId) {
    let url = st.browser_url_edit.text.trim().to_string();
    if url.is_empty() {
        return;
    }
    st.dispatch(AppAction::BrowserAction {
        id: cid,
        action: "navigate".to_string(),
        body: json!({ "url": url }),
    });
}

fn render_browser_status_banner(
    cid: ConversationId,
    bstate: Option<&pp_protocol::types::BrowserState>,
    browser_error: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let Some(b) = bstate else {
        if let Some(err) = browser_error {
            return col()
                .key("browser-status-error")
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(
                    text(err)
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
        }
        return row()
            .key("browser-status-unloaded")
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                text("Loading browser session…")
                    .font(k.ty.small)
                    .color(t.muted)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(primary_icon_button(
                "browser-open-btn",
                &icons::GLOBE,
                13.5,
                "Open Browser",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::BrowserAction {
                        id: cid,
                        action: "open".to_string(),
                        body: json!({}),
                    });
                },
            ));
    };

    if !b.available {
        return col()
            .key("browser-status-unavail")
            .w_full()
            .padding(10.0)
            .fill(t.warn_soft)
            .child(
                col().w_full().min_w(0.0).child(
                    text("No server browser available. Install Chromium/Chrome or enable pocket-browser.")
                        .font(k.ty.small)
                        .color(t.warn)
                        .wrap(),
                ),
            );
    }

    let mut banner = col()
        .key("browser-status-banner")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(5.0)
        .fill(t.well);

    let title_str = if b.title.trim().is_empty() {
        if b.loading && !b.open {
            "Opening browser…"
        } else if b.open {
            "Untitled page"
        } else {
            "Browser closed"
        }
    } else {
        b.title.as_str()
    };

    let mut head = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            el().size(7.0, 7.0)
                .radius(t.r_pill)
                .fill(if b.open { t.ok } else { t.faint }),
        )
        .child(
            text(title_str)
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );

    if b.loading {
        head = head.child(badge_pill("Loading", t.link, t.card_raised, k, t));
    }
    if b.errors > 0 {
        head = head.child(badge_pill(
            &format!("{} errors", b.errors),
            t.err,
            t.err_soft,
            k,
            t,
        ));
    }

    banner = banner.child(head);

    if !b.url.is_empty() {
        banner = banner.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(&b.url).font(k.ty.mono).color(t.muted).truncate()),
        );
    }

    if let Some(ref prob) = b.problem
        && !prob.trim().is_empty()
    {
        banner = banner.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(prob).font(k.ty.small).color(t.err).wrap()),
        );
    }

    banner
}

fn render_console_entry(idx: usize, entry: &BrowserConsoleEntry, k: &Kit, t: &PocketTokens) -> El {
    let lvl = entry.level.to_ascii_lowercase();
    let (fg, bg) = match lvl.as_str() {
        "error" => (t.err, t.err_soft),
        "warn" | "warning" => (t.warn, t.warn_soft),
        "info" => (t.link, t.card_raised),
        _ => (t.muted, t.card_raised),
    };

    let mut box_el = col()
        .key(format!("browser-con-{idx}-{}", entry.seq))
        .w_full()
        .min_w(0.0)
        .px(8.0)
        .py(6.0)
        .gap(4.0)
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(badge_pill(
                    if entry.level.is_empty() {
                        "log"
                    } else {
                        entry.level.as_str()
                    },
                    fg,
                    bg,
                    k,
                    t,
                ))
                .child(
                    text(entry.source.as_deref().unwrap_or(""))
                        .font(k.ty.small)
                        .color(t.faint)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(&entry.text).font(k.ty.mono).color(t.body).wrap()),
        );

    if lvl == "error" {
        box_el = box_el.border(1.0, t.err.alpha(0.35));
    }

    box_el
}

#[cfg(test)]
mod b213c_tests {
    use std::sync::Arc;

    use pp_protocol::types::BrowserState;
    use pp_state::InspectorTab;
    use rune::{Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::Value;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xffff_ffff;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for &b in data {
            s1 = (s1 + u32::from(b)) % 65_521;
            s2 = (s2 + s1) % 65_521;
        }
        (s2 << 16) | s1
    }

    fn png_chunk(tag: &[u8; 4], payload: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let mut crc_buf = Vec::with_capacity(4 + payload.len());
        crc_buf.extend_from_slice(tag);
        crc_buf.extend_from_slice(payload);
        out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
    }

    /// Minimal valid RGB PNG with the given dimensions (small enough to decode in <1 ms).
    fn make_solid_png(width: u32, height: u32) -> Vec<u8> {
        let mut row_bytes = Vec::with_capacity(width as usize * 3 + 1);
        row_bytes.push(0); // filter: None
        for _ in 0..width {
            row_bytes.extend_from_slice(&[0x33, 0x66, 0x99]);
        }
        let mut raw = Vec::with_capacity(row_bytes.len() * height as usize);
        for _ in 0..height {
            raw.extend_from_slice(&row_bytes);
        }
        let mut zlib = Vec::with_capacity(raw.len() + 16);
        zlib.push(0x78);
        zlib.push(0x01);
        for (idx, chunk) in raw.chunks(65_535).enumerate() {
            let is_last = (idx + 1) * 65_535 >= raw.len();
            zlib.push(if is_last { 0x01 } else { 0x00 });
            let len = chunk.len() as u16;
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(chunk);
        }
        zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB

        let mut out = Vec::with_capacity(zlib.len() + 64);
        out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        png_chunk(b"IHDR", &ihdr, &mut out);
        png_chunk(b"IDAT", &zlib, &mut out);
        png_chunk(b"IEND", &[], &mut out);
        out
    }

    #[inline(never)]
    pub(super) fn build_browser_runtime(
        inspector_width: f32,
        frame_dims: Option<(u32, u32)>,
        png_dims: Option<(u32, u32)>,
    ) -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.init_image_cache(Arc::new(|| {}));
        st.inspector_pane.set_width(inspector_width);
        st.open_inspector(InspectorTab::Browser);

        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.browser = Some(BrowserState {
                available: true,
                open: true,
                url: "http://localhost:5173".into(),
                title: "Demo Page".into(),
                preset: Some("desktop".into()),
                ..BrowserState::default()
            });
        }

        if let Some((fw, fh)) = frame_dims {
            let (pw, ph) = png_dims.unwrap_or((16, 10));
            let bytes = make_solid_png(pw, ph);
            st.apply_backend_event(BackendEvent::BrowserFrame {
                conv_id: 101,
                seq: 1,
                width: fw,
                height: fh,
                jpeg: bytes,
            });
            if let Some(img) = st.decoded_images.get("browser:101") {
                let _ = img.wait();
            }
        }

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        (rt, rx)
    }

    pub(super) fn drain_browser_inputs(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::SendBrowserInput { conv_id: 101, events } = cmd {
                out.extend(events);
            }
        }
        out
    }

    fn is_descendant(elements: &[rune::ElementInfo], mut idx: usize, ancestor: usize) -> bool {
        loop {
            if idx == ancestor {
                return true;
            }
            match elements[idx].parent {
                Some(p) => idx = p,
                None => return false,
            }
        }
    }

    pub(super) fn find_el(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn browser_reserves_the_frame_and_does_not_fade_replacements() {
        let (mut rt, _rx) = build_browser_runtime(460.0, None, None);
        assert!(find_el(&rt, "browser-spinner").is_some());
        let height = rect_of(&rt, "browser-stage-scroll")[3];
        for seq in 1..=2 {
            rt.update(|s, _| {
                s.apply_backend_event(BackendEvent::BrowserFrame {
                    conv_id: 101,
                    seq,
                    width: 1280,
                    height: 800,
                    jpeg: make_solid_png(16, 10),
                });
                let _ = s.decoded_images["browser:101"].wait();
            });
            rt.frame(seq as f64);
            assert!(find_el(&rt, "browser-spinner").is_none());
            assert!((rect_of(&rt, "browser-stage-scroll")[3] - height).abs() <= 1.0);
            if seq == 2 {
                assert!(find_el(&rt, "browser-live-frame").unwrap().opacity > 0.99);
            }
            rt.frame(seq as f64 + 0.5);
        }
    }

    #[test]
    fn b213c_l031_placeholder_fits_at_1280() {
        let (mut rt, _rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        assert_no_horizontal_overflow(&rt, "browser-inspector", "L-031 browser inspector at 1280x800");

        let elements = rt.elements();
        let slot_idx = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("browser-type-slot"))
            .expect("browser-type-slot must exist");
        let slot_rect = elements[slot_idx].rect;

        // Find the clipped `value` row inside the TextInput under `browser-type-slot`.
        let value_rect = elements
            .iter()
            .enumerate()
            .find(|(idx, e)| {
                !e.exiting
                    && e.key.as_deref() == Some("value")
                    && is_descendant(&elements, *idx, slot_idx)
            })
            .map(|(_, e)| e.rect)
            .unwrap_or(slot_rect);

        let snap = rt.frame_snapshot(1.5);
        let placeholder_run = snap
            .snapshot
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                PaintCommand::Text(run)
                    if run.placeholder
                        && run
                            .element_index
                            .is_some_and(|i| i < elements.len() && is_descendant(&elements, i, slot_idx)) =>
                {
                    Some(run)
                }
                _ => None,
            })
            .expect("browser page-text input must paint a placeholder run");

        let last = placeholder_run
            .clusters
            .last()
            .expect("placeholder run must have shaped clusters");
        let text_right = placeholder_run.baseline_origin[0] + last.x + last.advance;
        let box_right = value_rect[0] + value_rect[2];

        assert!(
            text_right <= box_right + 0.5,
            "L-031: browser page-text placeholder {:?} clips at 1280x800 \
             (text_right={text_right:.1} > value_box_right={box_right:.1}, value_rect={value_rect:?})",
            placeholder_run.display
        );
    }

    #[test]
    fn b213c_p199_drag_sends_down_move_up() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        let _ = drain_browser_inputs(&mut rx);

        let frame = rect_of(&rt, "browser-live-frame");
        let x0 = frame[0] + frame[2] * 0.2;
        let y0 = frame[1] + frame[3] * 0.3;
        let x1 = frame[0] + frame[2] * 0.4;
        let y1 = frame[1] + frame[3] * 0.4;
        let x2 = frame[0] + frame[2] * 0.55;
        let y2 = frame[1] + frame[3] * 0.5;
        let x3 = frame[0] + frame[2] * 0.7;
        let y3 = frame[1] + frame[3] * 0.6;
        let x4 = frame[0] + frame[2] * 0.85;
        let y4 = frame[1] + frame[3] * 0.75;

        // Frame 1: pointer down
        rt.pointer_down(x0, y0);
        rt.frame(2.0);
        // Frame 2: three rapid moves inside a single frame (must throttle to 1 move for this frame)
        rt.pointer_move(x1, y1);
        rt.pointer_move(x2, y2);
        rt.pointer_move(x3, y3);
        rt.frame(2.016);
        // Frame 3: another move on the next frame
        rt.pointer_move(x4, y4);
        rt.frame(2.032);
        // Frame 4: pointer up
        rt.pointer_up(x4, y4);
        rt.frame(2.048);

        let events = drain_browser_inputs(&mut rx);
        assert!(
            events.len() >= 3,
            "P-199: drag must send mouse down, throttled moves, and up; got {events:?}"
        );
        assert_eq!(events[0]["type"], "mouse", "first event must be mouse down: {events:?}");
        assert_eq!(events[0]["action"], "down", "first event action must be down: {events:?}");

        let last = events.last().expect("at least 3 events");
        assert_eq!(last["type"], "mouse", "last event must be mouse up: {events:?}");
        assert_eq!(last["action"], "up", "last event action must be up: {events:?}");

        let moves: Vec<&Value> = events
            .iter()
            .filter(|ev| ev["type"] == "mouse" && ev["action"] == "move")
            .collect();
        assert_eq!(
            moves.len(),
            2,
            "P-199: 3 moves in frame 2 + 1 move in frame 3 must throttle to 2 move events; got {events:?}"
        );
        for mv in &moves {
            assert_eq!(
                mv["pressed"],
                Value::Bool(true),
                "drag move must carry pressed=true: {mv:?}"
            );
        }
        let down_x = events[0]["x"].as_i64().unwrap_or(-1);
        let up_x = last["x"].as_i64().unwrap_or(-1);
        assert!(
            up_x > down_x,
            "drag coordinates must advance across the frame (down_x={down_x}, up_x={up_x})"
        );
    }

    #[test]
    fn b213c_p199_stage_keys_forward_and_respect_tab_and_shortcuts() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        let _ = drain_browser_inputs(&mut rx);

        let frame = rect_of(&rt, "browser-live-frame");
        let cx = frame[0] + frame[2] * 0.5;
        let cy = frame[1] + frame[3] * 0.5;

        // Click the stage so it takes keyboard focus.
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(2.0);
        let _ = drain_browser_inputs(&mut rx);

        let stage = find_el(&rt, "browser-live-frame").expect("stage must exist");
        assert!(stage.focusable, "P-199: browser-live-frame must be focusable");
        assert!(stage.focused, "P-199: clicking browser-live-frame must focus it");

        // Regular key, named key with modifier, and AltGr/Ctrl+Alt typing rule (:444).
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::NONE,
        });
        rt.frame(2.1);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(2.2);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::SHIFT,
        });
        rt.frame(2.3);
        rt.key(KeyEvent {
            key: Key::Text("@".into()),
            mods: Mods::CTRL | Mods::ALT,
        });
        rt.frame(2.4);

        let sent = drain_browser_inputs(&mut rx);
        assert_eq!(sent.len(), 4, "expected 4 forwarded key/text events; got {sent:?}");
        assert_eq!(sent[0]["type"], "key");
        assert_eq!(sent[0]["key"], "a");
        assert_eq!(sent[0]["modifiers"], 0);
        assert_eq!(sent[1]["type"], "key");
        assert_eq!(sent[1]["key"], "Enter");
        assert_eq!(sent[2]["type"], "key");
        assert_eq!(sent[2]["key"], "ArrowDown");
        assert_eq!(sent[2]["modifiers"], 8);
        assert_eq!(
            sent[3]["type"], "text",
            "web :444 typing rule: Ctrl+Alt+char must send type=text; got {:?}",
            sent[3]
        );
        assert_eq!(sent[3]["text"], "@");

        // App shortcuts must NOT be sent to the page.
        for ev in [
            KeyEvent {
                key: Key::Command('k'),
                mods: Mods::CMD,
            },
            KeyEvent {
                key: Key::Command('b'),
                mods: Mods::CMD,
            },
            KeyEvent {
                key: Key::Text("b".into()),
                mods: Mods::ALT,
            },
            KeyEvent {
                key: Key::Text("1".into()),
                mods: Mods::ALT,
            },
        ] {
            rt.key(ev);
            rt.frame(2.5);
        }
        let shortcut_events = drain_browser_inputs(&mut rx);
        assert!(
            shortcut_events.is_empty(),
            "P-199: app shortcuts must not be forwarded to the page; got {shortcut_events:?}"
        );

        // Non-app Command chords (e.g. Ctrl/Cmd+A select all) and Escape go to the page.
        rt.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods::CMD,
        });
        rt.frame(2.55);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        });
        rt.frame(2.58);
        let page_chord_events = drain_browser_inputs(&mut rx);
        assert_eq!(
            page_chord_events.len(),
            2,
            "Cmd/Ctrl+A and Escape must forward to the page: {page_chord_events:?}"
        );
        assert_eq!(page_chord_events[0]["type"], "key");
        assert_eq!(page_chord_events[0]["key"], "a");
        assert!(
            page_chord_events[0]["modifiers"].as_i64().unwrap_or(0) != 0,
            "Cmd/Ctrl+A must carry modifier bits: {:?}",
            page_chord_events[0]
        );
        assert_eq!(page_chord_events[1]["type"], "key");
        assert_eq!(page_chord_events[1]["key"], "Escape");

        // Tab must NOT be forwarded to the page and must move focus away from the stage.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(2.6);
        let tab_events = drain_browser_inputs(&mut rx);
        assert!(
            tab_events.is_empty(),
            "P-199: Tab must not be forwarded to the page; got {tab_events:?}"
        );
        let stage_after_tab = find_el(&rt, "browser-live-frame").expect("stage must exist");
        assert!(
            !stage_after_tab.focused,
            "P-199: Tab must leave browser-live-frame focus"
        );
    }

    #[inline(never)]
    fn assert_fit_case(inspector_w: f32, frame_dims: (u32, u32), png_dims: (u32, u32)) {
        let (mut rt, _rx) = build_browser_runtime(inspector_w, Some(frame_dims), Some(png_dims));
        assert_no_horizontal_overflow(&rt, "browser-inspector", "X-13 browser fit layout");

        let toggle = find_el(&rt, "browser-fit-toggle")
            .expect("X-13: Fit switch (`browser-fit-toggle`) must exist");
        assert_eq!(toggle.role, "button", "Fit switch must have role button");
        assert!(toggle.focusable, "Fit switch must be Tab-focusable");
        assert_eq!(
            toggle.accessible_name.as_deref(),
            Some("Fit"),
            "Fit switch must have accessible name Fit"
        );

        let stage_rect = rect_of(&rt, "browser-live-stage");
        let expected_w = stage_rect[2] - 20.0; // px(10.0) on the stage wrapper
        let snap = rt.frame_snapshot(1.5);
        let elements = rt.elements();
        let frame_idx = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("browser-live-frame"))
            .expect("browser-live-frame must exist");

        let img_rect = snap
            .snapshot
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                PaintCommand::Image {
                    element_index: Some(i),
                    rect,
                    ..
                } if *i == frame_idx => Some(*rect),
                _ => None,
            })
            .expect("browser-live-frame must paint an Image command");

        assert!(
            (img_rect[2] - expected_w).abs() <= 4.0,
            "X-13: with Fit on, image width ({:.1}) must scale to panel stage width ({:.1}) for {:?}",
            img_rect[2],
            expected_w,
            frame_dims
        );

        let expected_ratio = frame_dims.0 as f32 / frame_dims.1 as f32;
        let actual_ratio = img_rect[2] / img_rect[3].max(1.0);
        assert!(
            (actual_ratio - expected_ratio).abs() <= 0.08,
            "X-13: fitted image aspect ratio ({actual_ratio:.3}) must match frame ratio ({expected_ratio:.3})"
        );

        // Toggle Fit OFF and verify the image switches out of fit-to-panel scaling.
        let tx = toggle.rect[0] + toggle.rect[2] * 0.5;
        let ty = toggle.rect[1] + toggle.rect[3] * 0.5;
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(2.0);
        let unscaled_rect = rect_of(&rt, "browser-live-frame");
        assert!(
            (unscaled_rect[2] - frame_dims.0 as f32).abs() <= 4.0,
            "X-13: toggling Fit off must render 1:1 natural frame width ({}) instead of {:.1}",
            frame_dims.0,
            unscaled_rect[2]
        );

        // Toggle Fit back ON and verify it scales back to panel width.
        let toggle2 = find_el(&rt, "browser-fit-toggle").expect("Fit switch must stay present");
        rt.pointer_down(
            toggle2.rect[0] + toggle2.rect[2] * 0.5,
            toggle2.rect[1] + toggle2.rect[3] * 0.5,
        );
        rt.pointer_up(
            toggle2.rect[0] + toggle2.rect[2] * 0.5,
            toggle2.rect[1] + toggle2.rect[3] * 0.5,
        );
        rt.frame(2.5);
        let refit_rect = rect_of(&rt, "browser-live-frame");
        assert!(
            (refit_rect[2] - expected_w).abs() <= 4.0,
            "X-13: toggling Fit back on must scale frame width ({:.1}) back to panel width ({:.1})",
            refit_rect[2],
            expected_w
        );
    }

    #[test]
    fn b213c_x13_fit_scales_to_panel() {
        assert_fit_case(640.0, (1280, 800), (16, 10));
        assert_fit_case(460.0, (390, 844), (13, 28));
    }
}

#[cfg(test)]
mod t97_tests {
    use rune::{ClipboardContent, Key, KeyEvent, Mods};

    use super::b213c_tests::{build_browser_runtime, drain_browser_inputs, find_el};
    use crate::text_flow::check::rect_of;

    #[test]
    fn t97_x219_scroll_buttons_send_dx_dy() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        let _ = drain_browser_inputs(&mut rx);

        let up = rect_of(&rt, "browser-scroll-up");
        let ux = up[0] + up[2] * 0.5;
        let uy = up[1] + up[3] * 0.5;
        rt.pointer_down(ux, uy);
        rt.pointer_up(ux, uy);
        rt.frame(2.0);

        let up_events = drain_browser_inputs(&mut rx);
        assert_eq!(
            up_events.len(),
            1,
            "X-219: Scroll up must emit 1 wheel event; got {up_events:?}"
        );
        let ev_up = &up_events[0];
        assert_eq!(ev_up["type"], "wheel", "expected wheel event: {ev_up:?}");
        assert_eq!(
            ev_up.get("dx").and_then(|v| v.as_f64()),
            Some(0.0),
            "X-219: Scroll up must send dx=0: {ev_up:?}"
        );
        assert_eq!(
            ev_up.get("dy").and_then(|v| v.as_f64()),
            Some(-360.0),
            "X-219: Scroll up must send dy=-360: {ev_up:?}"
        );
        assert!(
            ev_up.get("deltaX").is_none() && ev_up.get("deltaY").is_none(),
            "X-219: wheel event must not use deltaX/deltaY: {ev_up:?}"
        );
        assert_eq!(ev_up["x"], 640);
        assert_eq!(ev_up["y"], 400);

        let down = rect_of(&rt, "browser-scroll-down");
        let dx = down[0] + down[2] * 0.5;
        let dy = down[1] + down[3] * 0.5;
        rt.pointer_down(dx, dy);
        rt.pointer_up(dx, dy);
        rt.frame(2.1);

        let down_events = drain_browser_inputs(&mut rx);
        assert_eq!(
            down_events.len(),
            1,
            "X-219: Scroll down must emit 1 wheel event; got {down_events:?}"
        );
        let ev_down = &down_events[0];
        assert_eq!(ev_down["type"], "wheel", "expected wheel event: {ev_down:?}");
        assert_eq!(
            ev_down.get("dx").and_then(|v| v.as_f64()),
            Some(0.0),
            "X-219: Scroll down must send dx=0: {ev_down:?}"
        );
        assert_eq!(
            ev_down.get("dy").and_then(|v| v.as_f64()),
            Some(360.0),
            "X-219: Scroll down must send dy=360: {ev_down:?}"
        );
        assert!(
            ev_down.get("deltaX").is_none() && ev_down.get("deltaY").is_none(),
            "X-219: wheel event must not use deltaX/deltaY: {ev_down:?}"
        );
        assert_eq!(ev_down["x"], 640);
        assert_eq!(ev_down["y"], 400);
    }

    #[inline(never)]
    fn assert_stage_wheel_joins_one_frame() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        let _ = drain_browser_inputs(&mut rx);

        let frame = rect_of(&rt, "browser-live-frame");
        let px1 = frame[0] + frame[2] * 0.25;
        let py1 = frame[1] + frame[3] * 0.25;
        let px2 = frame[0] + frame[2] * 0.75;
        let py2 = frame[1] + frame[3] * 0.5;

        // Three wheel events in one frame must merge into one wheel event with summed dx/dy.
        // Rune wheel deltas are positive for content moving right/down (scroll left/up), so
        // negative Rune deltas scroll the remote page right/down (positive DOM/CDP dx/dy).
        rt.wheel_xy(px1, py1, -10.0, -40.0);
        rt.wheel_xy(px1, py1, -5.0, -60.0);
        rt.wheel_xy(px2, py2, 0.0, -20.0);
        rt.frame(2.0);

        let frame1 = drain_browser_inputs(&mut rx);
        assert_eq!(
            frame1.len(),
            1,
            "X-219: 3 wheel events in one frame must merge into 1 wheel event; got {frame1:?}"
        );
        let ev1 = &frame1[0];
        assert_eq!(ev1["type"], "wheel", "expected wheel event: {ev1:?}");
        assert!(
            ev1.get("deltaX").is_none() && ev1.get("deltaY").is_none(),
            "X-219: wheel event must not use deltaX/deltaY: {ev1:?}"
        );
        let got_dx = ev1.get("dx").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
        let got_dy = ev1.get("dy").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
        assert!(
            (got_dx - 15.0).abs() < 0.01 && (got_dy - 120.0).abs() < 0.01,
            "X-219: expected merged dx=15, dy=120; got {ev1:?}"
        );
        let got_x = ev1["x"].as_i64().unwrap_or(-1);
        let got_y = ev1["y"].as_i64().unwrap_or(-1);
        assert!(
            (got_x - 960).abs() <= 4 && (got_y - 400).abs() <= 4,
            "X-219: expected pointer position mapped near (960, 400); got ({got_x}, {got_y}) in {ev1:?}"
        );

        // A wheel event on the next frame sends a separate event (accumulator reset cleanly).
        rt.wheel_xy(px1, py1, 0.0, 50.0);
        rt.frame(2.016);

        let frame2 = drain_browser_inputs(&mut rx);
        assert_eq!(
            frame2.len(),
            1,
            "X-219: next frame's wheel must emit 1 new wheel event; got {frame2:?}"
        );
        let ev2 = &frame2[0];
        assert_eq!(ev2["type"], "wheel");
        let got_dx2 = ev2.get("dx").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
        let got_dy2 = ev2.get("dy").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
        assert!(
            got_dx2.abs() < 0.01 && (got_dy2 + 50.0).abs() < 0.01,
            "X-219: expected dx=0, dy=-50 on scroll up; got {ev2:?}"
        );
        let got_x2 = ev2["x"].as_i64().unwrap_or(-1);
        let got_y2 = ev2["y"].as_i64().unwrap_or(-1);
        assert!(
            (got_x2 - 320).abs() <= 4 && (got_y2 - 200).abs() <= 4,
            "X-219: expected pointer position mapped near (320, 200); got ({got_x2}, {got_y2}) in {ev2:?}"
        );
    }

    #[inline(never)]
    fn assert_stage_wheel_consumes_without_scrolling_panel() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        // Toggle Fit off so `browser-stage-scroll` has real scroll range, proving the stage
        // claims the wheel before the enclosing scroll viewport moves.
        let toggle = rect_of(&rt, "browser-fit-toggle");
        let tx = toggle[0] + toggle[2] * 0.5;
        let ty = toggle[1] + toggle[3] * 0.5;
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(2.0);
        let _ = drain_browser_inputs(&mut rx);

        let scroll_box = rect_of(&rt, "browser-stage-scroll");
        let sx = scroll_box[0] + scroll_box[2] * 0.5;
        let sy = scroll_box[1] + scroll_box[3] * 0.5;
        rt.wheel_xy(sx, sy, 0.0, -120.0);
        rt.frame(2.05);

        let sent = drain_browser_inputs(&mut rx);
        assert_eq!(sent.len(), 1, "X-219: wheel over unscaled stage must send 1 event; got {sent:?}");
        let off = rt.scroll_offset_f64("browser-stage-scroll").unwrap_or((0.0, 0.0));
        assert!(
            off.0.abs() < 0.5 && off.1.abs() < 0.5,
            "X-219: wheel over stage must scroll the page, not browser-stage-scroll (offset={off:?})"
        );
    }

    #[test]
    fn t97_x219_wheel_on_stage_sends_one_event_per_frame() {
        assert_stage_wheel_joins_one_frame();
        assert_stage_wheel_consumes_without_scrolling_panel();
    }

    #[test]
    fn t97_x220_paste_with_stage_focus_goes_to_page() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        let _ = drain_browser_inputs(&mut rx);

        let frame = rect_of(&rt, "browser-live-frame");
        let cx = frame[0] + frame[2] * 0.5;
        let cy = frame[1] + frame[3] * 0.5;

        // Click the stage so it takes keyboard focus.
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(2.0);
        let _ = drain_browser_inputs(&mut rx);

        let stage = find_el(&rt, "browser-live-frame").expect("stage must exist");
        assert!(stage.focused, "X-220: clicking browser-live-frame must focus it");

        // Pressing Cmd/Ctrl+V must trigger Rune's root paste flow instead of forwarding a raw 'v' key.
        rt.key(KeyEvent {
            key: Key::Command('v'),
            mods: Mods::CMD,
        });
        rt.frame(2.1);

        let key_events = drain_browser_inputs(&mut rx);
        assert!(
            key_events.is_empty(),
            "X-220: Cmd/Ctrl+V must not forward raw 'v' key to the page; got {key_events:?}"
        );
        let paste_reqs = rt.take_paste_requests();
        assert_eq!(
            paste_reqs.len(),
            1,
            "X-220: Cmd/Ctrl+V with focused browser-live-frame must request a root paste; got {paste_reqs:?}"
        );
        assert_eq!(
            paste_reqs[0].target, None,
            "X-220: paste request for browser stage must target root on_paste"
        );

        assert!(
            rt.complete_paste(
                paste_reqs[0].id,
                Some(ClipboardContent::from("pasted from clipboard")),
            ),
            "complete_paste must accept the pending request"
        );
        rt.frame(2.2);

        let pasted = drain_browser_inputs(&mut rx);
        assert_eq!(
            pasted.len(),
            1,
            "X-220: completing paste with focused stage must send 1 text event; got {pasted:?}"
        );
        assert_eq!(pasted[0]["type"], "text", "X-220: web sends type=text: {:?}", pasted[0]);
        assert_eq!(pasted[0]["text"], "pasted from clipboard");

        // Direct paste while stage has focus also routes as type=text.
        rt.paste("second paste");
        rt.frame(2.3);
        let pasted2 = drain_browser_inputs(&mut rx);
        assert_eq!(pasted2.len(), 1, "expected 1 text event; got {pasted2:?}");
        assert_eq!(pasted2[0]["type"], "text");
        assert_eq!(pasted2[0]["text"], "second paste");

        // Empty paste must send nothing.
        rt.paste("");
        rt.frame(2.35);
        assert!(
            drain_browser_inputs(&mut rx).is_empty(),
            "X-220: empty paste must send no browser input"
        );

        // Once focus leaves the stage (Tab), root paste must NOT go to the page.
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        rt.frame(2.4);
        assert!(
            !find_el(&rt, "browser-live-frame")
                .expect("stage must exist")
                .focused,
            "Tab must leave browser-live-frame focus"
        );
        let _ = drain_browser_inputs(&mut rx);

        rt.paste("not for page");
        rt.frame(2.5);
        let after_blur = drain_browser_inputs(&mut rx);
        assert!(
            after_blur.is_empty(),
            "X-220: paste without stage focus must not go to the page; got {after_blur:?}"
        );
    }
}

#[cfg(test)]
mod a11y9_tests {
    use pp_protocol::types::{BrowserServerItem, BrowserState};
    use pp_state::{AppAction, InspectorTab};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use super::b213c_tests::{drain_browser_inputs, find_el};
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const MAX_TABS: usize = 400;

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn build_a11y_browser_runtime(
        with_servers: bool,
    ) -> (Runtime<DesktopState>, mpsc::UnboundedReceiver<BackendCommand>, Color) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.inspector_pane.set_width(460.0);
        st.open_inspector(InspectorTab::Browser);
        let ring = build_kit_cached_for_state(&st).c.border_focus;

        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.browser = Some(BrowserState {
                available: true,
                open: true,
                can_go_back: true,
                can_go_forward: true,
                url: "http://127.0.0.1:5173".into(),
                title: "Demo Page".into(),
                preset: Some("desktop".into()),
                ..BrowserState::default()
            });
            if with_servers {
                room.browser_servers = vec![BrowserServerItem {
                    port: 5173,
                    url: "http://127.0.0.1:5173".into(),
                    title: "Vite".into(),
                }];
            }
        }

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        (rt, rx, ring)
    }

    fn tab_until_focused(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> Option<usize> {
        for count in 0..=MAX_TABS {
            if rt.presented_focus_key() == Some(target_key) {
                eprintln!("A11Y-9 browser tab_until_focused({target_key}): {count} tabs");
                return Some(count);
            }
            if count == MAX_TABS {
                break;
            }
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
        }
        eprintln!(
            "A11Y-9 browser tab_until_focused({target_key}): NOT reached after {MAX_TABS} tabs (last={:?})",
            rt.presented_focus_key()
        );
        None
    }

    #[inline(never)]
    fn check_browser_controls_and_tab_order() {
        let (mut rt, mut rx, _ring) = build_a11y_browser_runtime(true);
        while rx.try_recv().is_ok() {}
        assert_no_horizontal_overflow(&rt, "browser-inspector", "A11Y-9 browser controls");

        // Never press a Local server chip (`browser-srv-*`); only inspect focusability and Tab order.
        let expected: &[(&str, &str)] = &[
            ("browser-back", "Back"),
            ("browser-fwd", "Forward"),
            ("browser-reload", "Reload"),
            ("browser-stop", "Stop"),
            ("browser-sync", "Sync"),
            ("browser-go-btn", "Go"),
            ("browser-preset-desktop", "Desktop"),
            ("browser-preset-tablet", "Tablet"),
            ("browser-preset-mobile", "Mobile"),
            ("browser-fit-toggle", "Fit"),
            ("browser-srv-0-5173", ":5173 · Vite"),
            ("browser-scroll-up", "Scroll up"),
            ("browser-scroll-down", "Scroll down"),
            ("browser-reconnect-stream", "Reconnect"),
            ("browser-console-clear", "Clear"),
        ];

        for &(key, name) in expected {
            let el = find_el(&rt, key)
                .unwrap_or_else(|| panic!("AY-09: expected browser element `{key}`"));
            assert_eq!(
                el.role, "button",
                "AY-09: `{key}` must expose role=\"button\""
            );
            assert!(
                el.focusable,
                "AY-09: `{key}` must be keyboard-focusable (Tab stop)"
            );
            let acc = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert!(
                acc.starts_with(name),
                "AY-09: `{key}` accessible name {acc:?} must start with {name:?}"
            );
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "AY-09: `{key}` hit target {:?} must be at least 24x24 pt",
                el.target
            );
        }

        let mut clock = 2.0;
        let mut browser_stops: Vec<String> = Vec::new();
        let mut total_tabs = 0usize;
        for step in 1..=MAX_TABS {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            total_tabs = step;
            if let Some(k) = rt.presented_focus_key()
                && k.starts_with("browser-")
            {
                if browser_stops.first().map(String::as_str) == Some(k) {
                    break;
                }
                if browser_stops.last().map(String::as_str) != Some(k) {
                    browser_stops.push(k.to_string());
                }
            }
        }
        eprintln!(
            "A11Y-9 browser Tab walk: {total_tabs} tabs, browser stops ({}): {browser_stops:?}",
            browser_stops.len()
        );

        let mut prev_pos = None;
        for &(key, _) in expected {
            let pos = browser_stops.iter().position(|k| k == key).unwrap_or_else(|| {
                panic!(
                    "AY-09: Tab did not reach `{key}` within {MAX_TABS} presses; visited: {browser_stops:?}"
                )
            });
            if let Some(prev) = prev_pos {
                assert!(
                    pos > prev,
                    "AY-09: `{key}` (pos {pos}) must follow previous browser stop (pos {prev}) in {browser_stops:?}"
                );
            }
            prev_pos = Some(pos);
        }

        let audit_bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("browser-")))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            audit_bad.is_empty(),
            "AY-09: populated Browser panel must have zero a11y_audit issues for `browser-*`, got {audit_bad:#?}"
        );
    }

    #[inline(never)]
    fn check_browser_keyboard_activation() {
        let (mut rt, mut rx, ring) = build_a11y_browser_runtime(false);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // Return on Reload dispatches BrowserAction("reload") and paints kit focus ring.
        assert!(
            tab_until_focused(&mut rt, "browser-reload", &mut clock).is_some(),
            "AY-09: Tab must reach `browser-reload`"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "AY-09: focused `browser-reload` must paint the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let mut saw_reload = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::BrowserAction { action, .. }) = cmd
                && action == "reload"
            {
                saw_reload = true;
            }
        }
        assert!(
            saw_reload,
            "AY-09: pressing Return on `browser-reload` must dispatch BrowserAction reload"
        );

        // Space on Tablet preset dispatches BrowserAction("viewport", {"viewport": "tablet"}).
        assert!(
            tab_until_focused(&mut rt, "browser-preset-tablet", &mut clock).is_some(),
            "AY-09: Tab must reach `browser-preset-tablet`"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "AY-09: focused `browser-preset-tablet` must paint the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let mut saw_tablet = false;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::BrowserAction { action, body, .. }) = cmd
                && action == "viewport"
                && body.get("viewport").and_then(|v| v.as_str()) == Some("tablet")
            {
                saw_tablet = true;
            }
        }
        assert!(
            saw_tablet,
            "AY-09: pressing Space on `browser-preset-tablet` must dispatch tablet viewport"
        );

        // Return on Scroll down sends wheel input dy=360.
        assert!(
            tab_until_focused(&mut rt, "browser-scroll-down", &mut clock).is_some(),
            "AY-09: Tab must reach `browser-scroll-down`"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring),
            "AY-09: focused `browser-scroll-down` must paint the kit focus ring"
        );
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let inputs = drain_browser_inputs(&mut rx);
        assert!(
            inputs
                .iter()
                .any(|ev| ev["type"] == "wheel" && ev["dy"] == 360),
            "AY-09: pressing Return on `browser-scroll-down` must send wheel dy=360; got {inputs:?}"
        );
    }

    #[test]
    fn a11y9_browser_presets_and_rows_are_tab_stops() {
        check_browser_controls_and_tab_order();
        check_browser_keyboard_activation();
        let got = measure_prefixes(View::InspectorBrowser, VIEW, &["browser-"]);
        assert_eq!(
            got,
            Counts::default(),
            "AY-09: Browser panel `browser-*` prefix must have zero a11y audit/raw issues"
        );
    }
}

#[cfg(test)]
mod t143_tests {
    use pp_protocol::types::BrowserState;
    use pp_state::InspectorTab;
    use rune::{Env, Key, KeyEvent, KeyPlatform, Mods, PhysicalKeyCode, Runtime};

    use super::b213c_tests::{build_browser_runtime, drain_browser_inputs, find_el};
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, horizontal_overflows, rect_of};
    use crate::worker::LaunchConfig;

    #[inline(never)]
    fn check_macos_stage_option_shortcuts_kept() {
        let (mut rt, mut rx) = build_browser_runtime(460.0, Some((1280, 800)), Some((16, 10)));
        rt.set_key_platform(KeyPlatform::Mac);
        let _ = drain_browser_inputs(&mut rx);

        let frame = rect_of(&rt, "browser-live-frame");
        let cx = frame[0] + frame[2] * 0.5;
        let cy = frame[1] + frame[3] * 0.5;
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(2.0);
        let _ = drain_browser_inputs(&mut rx);
        assert!(
            find_el(&rt, "browser-live-frame")
                .expect("stage must exist")
                .focused,
            "X-344: clicking browser-live-frame must focus it"
        );

        // macOS Option+B/A/E/N/P/T/V/1..9 type non-ASCII symbols ("∫", "å", …): the app
        // must keep them by key_base / physical_key rather than forwarding text to the page.
        let chords: [(&str, PhysicalKeyCode, Option<char>); 10] = [
            ("∫", PhysicalKeyCode::KeyB, Some('b')),
            ("∫", PhysicalKeyCode::KeyB, None),
            ("å", PhysicalKeyCode::KeyA, Some('a')),
            ("´", PhysicalKeyCode::KeyE, Some('e')),
            ("˜", PhysicalKeyCode::KeyN, Some('n')),
            ("π", PhysicalKeyCode::KeyP, Some('p')),
            ("†", PhysicalKeyCode::KeyT, Some('t')),
            ("√", PhysicalKeyCode::KeyV, Some('v')),
            ("¡", PhysicalKeyCode::Digit1, Some('1')),
            ("ª", PhysicalKeyCode::Digit9, Some('9')),
        ];
        let mut clock = 2.1;
        for (typed, code, base) in chords {
            rt.key_with(
                KeyEvent {
                    key: Key::Text(typed.into()),
                    mods: Mods::ALT,
                },
                code,
                base,
            );
            clock += 0.05;
            rt.frame(clock);
            let sent = drain_browser_inputs(&mut rx);
            assert!(
                sent.is_empty(),
                "X-344: macOS Option+{code:?} (typed {typed:?}, base {base:?}) must be kept by app, not sent to page; got {sent:?}"
            );
        }

        // Non-shortcut Option+C ("ç") on macOS must still insert text into the page.
        rt.key_with(
            KeyEvent {
                key: Key::Text("ç".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyC,
            Some('c'),
        );
        clock += 0.05;
        rt.frame(clock);
        let typed_sent = drain_browser_inputs(&mut rx);
        assert_eq!(
            typed_sent.len(),
            1,
            "X-344: non-shortcut macOS Option+C must forward to page; got {typed_sent:?}"
        );
        assert_eq!(typed_sent[0]["type"], "text", "got {typed_sent:?}");
        assert_eq!(typed_sent[0]["text"], "ç", "got {typed_sent:?}");

        // On macOS, Control+K is not the app's Mod shortcut and must reach the page,
        // whereas Cmd+K is kept by the app.
        rt.key_with(
            KeyEvent {
                key: Key::Text("k".into()),
                mods: Mods::CTRL,
            },
            PhysicalKeyCode::KeyK,
            Some('k'),
        );
        clock += 0.05;
        rt.frame(clock);
        let ctrl_k = drain_browser_inputs(&mut rx);
        assert_eq!(
            ctrl_k.len(),
            1,
            "X-344: macOS Control+K must forward to page; got {ctrl_k:?}"
        );

        rt.key(KeyEvent {
            key: Key::Command('k'),
            mods: Mods::CMD,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            drain_browser_inputs(&mut rx).is_empty(),
            "X-344: macOS Cmd+K must be kept by app"
        );
    }

    #[inline(never)]
    fn check_macos_stage_option_bubbles_to_app_shortcut() {
        let cfg = LaunchConfig {
            url: None,
            token: None,
            data_dir: None,
            repo_dir: None,
            auto_spawn: false,
            access_mode: None,
            demo_scene: Some("chat".into()),
        };
        let mut rt = crate::build_app(cfg).headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        rt.set_key_platform(KeyPlatform::Mac);
        rt.update(|st, _| {
            st.init_image_cache(std::sync::Arc::new(|| {}));
            st.inspector_pane.set_width(460.0);
            st.open_inspector(InspectorTab::Browser);
            if let Some(room) = st.app.rooms.get_mut(&101) {
                room.browser = Some(BrowserState {
                    available: true,
                    open: true,
                    url: "http://localhost:5173".into(),
                    title: "Demo".into(),
                    preset: Some("desktop".into()),
                    ..BrowserState::default()
                });
            }
            // Insert a tiny 1x1 PNG frame so browser-live-frame mounts.
            let png = [
                137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0,
                0, 1, 8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99,
                96, 96, 96, 0, 0, 0, 4, 0, 1, 39, 52, 39, 10, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
                96, 130,
            ];
            st.apply_backend_event(crate::worker::BackendEvent::BrowserFrame {
                conv_id: 101,
                seq: 1,
                width: 1280,
                height: 800,
                jpeg: png.to_vec(),
            });
            if let Some(img) = st.decoded_images.get("browser:101") {
                let _ = img.wait();
            }
        });
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }

        let frame = rect_of(&rt, "browser-live-frame");
        rt.pointer_down(frame[0] + frame[2] * 0.5, frame[1] + frame[3] * 0.5);
        rt.pointer_up(frame[0] + frame[2] * 0.5, frame[1] + frame[3] * 0.5);
        rt.frame(1.5);
        assert!(
            find_el(&rt, "browser-live-frame")
                .expect("stage must exist")
                .focused
        );

        // Option+A ("å") must bubble out of the browser stage and open PiP.
        rt.key_with(
            KeyEvent {
                key: Key::Text("å".into()),
                mods: Mods::ALT,
            },
            PhysicalKeyCode::KeyA,
            Some('a'),
        );
        rt.frame(1.6);
        assert!(
            rt.state.is_pip_shown() && rt.state.pip_float.open,
            "X-344: macOS Option+A from focused browser stage must bubble and open PiP"
        );
    }

    #[test]
    fn t143_x344_macos_option_keys_kept_by_stage() {
        check_macos_stage_option_shortcuts_kept();
        check_macos_stage_option_bubbles_to_app_shortcut();
    }

    #[inline(never)]
    fn check_browser_at_280(label: &str, browser: Option<BrowserState>, with_frame: bool) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.init_image_cache(std::sync::Arc::new(|| {}));
        st.inspector_pane.set_width(280.0);
        st.open_inspector(InspectorTab::Browser);
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.browser = browser;
            room.browser_error = None;
        }
        if with_frame {
            let png = [
                137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0,
                0, 1, 8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99,
                96, 96, 96, 0, 0, 0, 4, 0, 1, 39, 52, 39, 10, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
                96, 130,
            ];
            st.apply_backend_event(crate::worker::BackendEvent::BrowserFrame {
                conv_id: 101,
                seq: 1,
                width: 1280,
                height: 800,
                jpeg: png.to_vec(),
            });
            if let Some(img) = st.decoded_images.get("browser:101") {
                let _ = img.wait();
            }
        }
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        let overflows: Vec<String> = horizontal_overflows(&rt)
            .into_iter()
            .filter(|o| o.within("browser-inspector"))
            .map(|o| o.to_string())
            .collect();
        eprintln!(
            "T-143 X-346 [{label}]: inspector={:?} stage_header={:?} reconnect={:?} overflows={overflows:?}",
            rect_of(&rt, "browser-inspector"),
            rect_of(&rt, "browser-stage-header"),
            rect_of(&rt, "browser-reconnect-stream"),
        );
        if find_el(&rt, "browser-status-unloaded").is_some() {
            eprintln!(
                "T-143 X-346 [{label}]: unloaded={:?} open_btn={:?}",
                rect_of(&rt, "browser-status-unloaded"),
                rect_of(&rt, "browser-open-btn"),
            );
        }
        assert_no_horizontal_overflow(&rt, "browser-inspector", label);
    }

    #[test]
    fn t143_x346_browser_body_no_overflow_at_280() {
        check_browser_at_280("X-346 unloaded at 280 pt", None, false);
        check_browser_at_280(
            "X-346 closed at 280 pt",
            Some(BrowserState {
                available: true,
                open: false,
                ..BrowserState::default()
            }),
            false,
        );
        check_browser_at_280(
            "X-346 live frame at 280 pt",
            Some(BrowserState {
                available: true,
                open: true,
                url: "http://localhost:5173/dashboard".into(),
                title: "Long Demo Application Title".into(),
                preset: Some("desktop".into()),
                ..BrowserState::default()
            }),
            true,
        );
    }
}



