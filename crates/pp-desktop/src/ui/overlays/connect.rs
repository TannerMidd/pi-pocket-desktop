use pp_state::{
    AppAction, ConnectionStatus,
};
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use crate::ui::overlays_parity;
use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, primary_button, secondary_button};

// ---------------------------------------------------------------------------
// Connect to Server Modal
// ---------------------------------------------------------------------------

pub(super) fn push_connect(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let header = modal_header_with_icon(
        &icons::GLOBE,
        "Connect to Pi Pocket Server",
        Some("Link Pi Pocket Desktop to a local or remote Pi Pocket server."),
        k,
        t,
        close_active_modal,
    );

    let (status_dot, status_bg, status_detail) = match &s.app.connection {
        ConnectionStatus::Connected { url } => (t.ok, t.ok_soft, format!("Connected to {url}")),
        ConnectionStatus::Connecting { url } => (t.link, t.card, format!("Connecting to {url}…")),
        ConnectionStatus::Discovering => (
            t.link,
            t.card,
            "Discovering local Pi Pocket server…".to_string(),
        ),
        ConnectionStatus::Reconnecting {
            url,
            attempt,
            reason,
        } => (
            t.warn,
            t.warn_soft,
            format!("Reconnecting to {url} (attempt {attempt}): {reason}"),
        ),
        ConnectionStatus::Error { message } => (t.err, t.err_soft, message.clone()),
        ConnectionStatus::Disconnected => (
            t.faint,
            t.card,
            "Not connected to a server".to_string(),
        ),
    };

    let status_banner = row()
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_card)
        .fill(status_bg)
        .border(1.0, status_dot.alpha(0.35))
        .child(el().size(8.0, 8.0).radius(t.r_pill).fill(status_dot))
        .child(
            text(status_detail)
                .font(k.ty.small_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        );

    let url_field = col()
        .w_full()
        .gap(4.0)
        .child(text("Server URL").font(k.ty.small_medium).color(t.muted))
        .child(
            TextInput::new(&s.connect_url_edit)
                .placeholder("http://127.0.0.1:8787")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.connect_url_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.sync_connect_url_origin();
                })
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k),
        );

    let mut token_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("Bearer Token (optional)")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.connect_token_edit)
                .secure()
                .placeholder("Paste server access token…")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.connect_token_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.on_connect_token_changed();
                })
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k),
        );

    if s.connect_token_hint && s.connect_token_edit.text.trim().is_empty() {
        token_field = token_field.child(
            col()
                .key("connect-token-origin-hint")
                .w_full()
                .min_w(0.0)
                .child(
                    text("Enter the key for this server")
                        .font(k.ty.small)
                        .color(t.warn)
                        .wrap(),
                ),
        );
    }

    let actions = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(primary_button("Connect", k, t, submit_connect).key("connect-submit"))
        .child(secondary_button(
            "Start Local Pi Pocket Server",
            k,
            t,
            |st: &mut DesktopState| {
                st.dispatch(AppAction::SpawnLocalServer);
            },
        ))
        .child(
            row()
                .key("connect-open-invite-qr")
                .px(10.0)
                .py(5.5)
                .gap(5.5)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.open_overlay(Overlay::Invite);
                })
                .child(icons::svg(&icons::QR_CODE, 13.0, t.brand))
                .child(text("Invite / Phone QR").font(k.ty.small_medium).color(t.text)),
        );

    let access_panel = overlays_parity::render_access_mode_panel("connect-access", false, s, k, t);

    let hint = col()
        .w_full()
        .padding(10.0)
        .gap(3.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text("Auto-discovery")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(
            col().w_full().min_w(0.0).child(
                text("Pi Pocket Desktop automatically discovers local server settings and tokens from ~/.pi-pocket/config.json when available.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );

    let body = col()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .child(status_banner)
        .child(access_panel)
        .child(url_field)
        .child(token_field)
        .child(actions)
        .child(hint);

    let card = col().w_full().min_h(0.0).child(header).child(
        col()
            .key("connect-scroll")
            .w_full()
            .max_h(520.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "connect",
        560.0,
        620.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

fn submit_connect(st: &mut DesktopState) {
    st.sync_connect_url_origin();
    let url = st.connect_url_edit.text.trim().to_string();
    if url.is_empty() {
        st.app.push_notice("warning", "Enter a server URL");
        return;
    }
    let target_origin = pp_state::normalize_origin(&url);
    let token = if st.connect_token_origin.is_some() && st.connect_token_origin != target_origin {
        st.connect_token_edit.clear();
        st.connect_token_origin = None;
        st.connect_token_hint = true;
        String::new()
    } else {
        st.connect_token_edit.text.trim().to_string()
    };
    st.dispatch(AppAction::Connect { url, token });
    st.app.active_modal = None;
}

