use pp_protocol::types::{
    BrowserConsoleEntry,
    ConversationId,
};
use pp_state::{AppAction, RoomState};
use rune::{
    Color, Cursor, El, Icon, PointerEvent, ScrollSpec, SurfaceFit, SurfacePlace, TextEdit, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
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
                .radius(7.0)
                .fill(t.card)
                .border(1.0, if enabled { t.hair_strong } else { t.hair })
                .help(tooltip)
                .child(icons::svg(
                    icon,
                    icon_size,
                    if enabled { t.text } else { t.faint },
                ));
            if enabled {
                btn = btn
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: action.to_string(),
                            body: json!({}),
                        });
                    });
            }
            btn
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
        .placeholder(
            bstate
                .map(|b| b.url.as_str())
                .filter(|u| !u.is_empty() && *u != "about:blank")
                .unwrap_or("https://… or localhost:5173"),
        )
        .width(None)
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
        .radius(8.0)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(icons::svg(&icons::GLOBE, 14.0, t.muted))
        .child(
            el().key("browser-url-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(url_input),
        )
        .child(go_btn);

    let preset_pill = |id: &'static str, label: &'static str| -> El {
        let active = current_preset.eq_ignore_ascii_case(id);
        row()
            .key(format!("browser-preset-{id}"))
            .px(9.0)
            .py(4.0)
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
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                st.dispatch(AppAction::BrowserAction {
                    id: cid,
                    action: "viewport".to_string(),
                    body: json!({ "viewport": id }),
                });
            })
            .child(text(label).font(k.ty.small_medium).color(if active {
                t.brand
            } else {
                t.muted
            }))
    };

    let presets_row = row()
        .key("browser-presets-row")
        .w_full()
        .gap(8.0)
        .items_center()
        .child(text("Viewport").font(k.ty.small).color(t.muted))
        .child(
            row()
                .padding(2.0)
                .gap(2.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(preset_pill("desktop", "Desktop"))
                .child(preset_pill("tablet", "Tablet"))
                .child(preset_pill("mobile", "Mobile")),
        );

    let mut controls = col()
        .key("browser-controls")
        .w_full()
        .padding(10.0)
        .gap(8.0)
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
            srv_chips = srv_chips.child(
                row()
                    .key(format!("browser-srv-{idx}-{}", srv.port))
                    .fluid()
                    .px(8.0)
                    .py(3.0)
                    .radius(t.r_pill)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.4))
                    .hover_fill(k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .on_press(move |st: &mut DesktopState| {
                        st.browser_url_edit.replace_text(&url_go);
                        st.dispatch(AppAction::BrowserAction {
                            id: cid,
                            action: "navigate".to_string(),
                            body: json!({ "url": url_go.clone() }),
                        });
                    })
                    .child(text(chip_label).font(k.ty.small_medium).color(t.ok).truncate()),
            );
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
        .px(10.0)
        .py(7.0)
        .gap(6.0)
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

    let mut console_inner = col().w_full().padding(8.0).gap(5.0);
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
        .scroll_bar(k);

    col()
        .key("browser-inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(controls)
        .child(status_banner)
        .child(live_stage)
        .child(console_header)
        .child(console_scroll)
}

fn map_browser_pointer_to_frame(
    ev: PointerEvent,
    frame_w: u32,
    frame_h: u32,
) -> Option<(i32, i32)> {
    let fw = frame_w.max(1);
    let fh = frame_h.max(1);
    if let Some([sx, sy]) = SurfaceFit::Fit.source_point(
        SurfacePlace::CENTRED,
        [ev.w, ev.h],
        (fw, fh),
        [ev.x, ev.y],
    ) {
        Some((sx.round() as i32, sy.round() as i32))
    } else if ev.w > 0.0 && ev.h > 0.0 {
        let nx = (ev.x / ev.w).clamp(0.0, 1.0);
        let ny = (ev.y / ev.h).clamp(0.0, 1.0);
        Some(((nx * fw as f32).round() as i32, (ny * fh as f32).round() as i32))
    } else {
        None
    }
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
    let (frame_seq, frame_w, frame_h) = frame_meta.unwrap_or((0, 1280, 800));
    let is_open = bstate.is_some_and(|b| b.open);

    let meta_badge = if let Some((_seq, w, h)) = frame_meta {
        row()
            .px(8.0)
            .py(2.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.ok_soft)
            .border(1.0, t.ok.alpha(0.32))
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok))
            .child(text(format!("{w}×{h}")).font(k.ty.mono).color(t.ok))
    } else if is_open {
        badge_pill("Waiting…", t.warn, t.warn_soft, k, t)
    } else {
        badge_pill("1280×800 · Offline", t.muted, t.card_raised, k, t)
    };

    let cx = (frame_w / 2) as i32;
    let cy = (frame_h / 2) as i32;

    let scroll_icon_btn =
        |key: &'static str, icon: &'static Icon, icon_size: f32, help_txt: &'static str, dy: i32| -> El {
            row()
                .key(key)
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .help(help_txt)
                .on_press(move |st: &mut DesktopState| {
                    st.send_command(BackendCommand::SendBrowserInput {
                        conv_id: cid,
                        events: vec![json!({
                            "type": "wheel",
                            "x": cx,
                            "y": cy,
                            "deltaX": 0,
                            "deltaY": dy
                        })],
                    });
                })
                .child(icons::svg(icon, icon_size, t.text))
        };

    let stage_header = row()
        .key("browser-stage-header")
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .fill(t.card)
        .child(icons::svg(&icons::GLOBE, 13.5, t.brand))
        .child(text("Live Viewport").font(k.ty.small_medium).color(t.text))
        .child(meta_badge)
        .child(el().grow(1.0))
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

    let viewport_box = if let Some(img) = s.decoded_images.get(&frame_key) {
        let _ = frame_seq;
        el().key("browser-live-frame")
            .w_full()
            .h(300.0)
            .radius(10.0)
            .fill(t.desk)
            .border(1.0, t.hair_strong)
            .clip_rounded(10.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fit)
            .cursor(Cursor::Pointer)
            .hit()
            .help("Click to interact with live browser page (right-click for context click)")
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                if let Some(ev) = tx.press_point() {
                    let (_, fw, fh) = st
                        .browser_frame_meta
                        .get(&cid)
                        .copied()
                        .unwrap_or((0, 1280, 800));
                    if let Some((x, y)) = map_browser_pointer_to_frame(ev, fw, fh) {
                        st.send_command(BackendCommand::SendBrowserInput {
                            conv_id: cid,
                            events: vec![json!({ "type": "click", "x": x, "y": y })],
                        });
                    }
                }
            })
            .on_secondary_press_local(move |st: &mut DesktopState, ev: PointerEvent, _tx: &mut Tx| {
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
    } else {
        col()
            .key("browser-live-placeholder")
            .w_full()
            .h(220.0)
            .padding(16.0)
            .gap(10.0)
            .center()
            .radius(10.0)
            .fill(t.desk)
            .border(1.0, t.hair_strong)
            .child(icons::svg(&icons::GLOBE, 22.0, t.faint))
            .child(
                text(if let Some(err) = browser_error {
                    err
                } else if is_open {
                    "Waiting for live JPEG frame…"
                } else {
                    "Start the server browser to view and click live frames"
                })
                .font(k.ty.small)
                .color(t.muted)
                .wrap()
                .wrap_anywhere(),
            )
            .child(if is_open {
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
            })
    };

    // Quick text-type & key forwarding bar
    let type_key = format!("__browser_type:{cid}");
    let fallback_edit = TextEdit::default();
    let edit_ref = s.surface_text_edits.get(&type_key).unwrap_or(&fallback_edit);
    let tk_edit = type_key.clone();
    let tk_sub = type_key.clone();
    let tk_send = type_key;

    let type_input = TextInput::new(edit_ref)
        .placeholder("Type text into focused page element…")
        .width(None)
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
        .gap(5.0)
        .items_center()
        .child(
            el().key("browser-type-slot")
                .grow(1.0)
                .min_w(0.0)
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
            .items_center()
            .justify_between()
            .child(
                text("Browser session not loaded")
                    .font(k.ty.small)
                    .color(t.muted),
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
        if b.open {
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

