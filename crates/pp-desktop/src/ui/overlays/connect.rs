use pp_state::{AppAction, ConnectionStatus};
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::text_flow::TextFlow;
use crate::ui::icons;

use crate::ui::overlays_parity;
use crate::ui::sheets_settings::widgets::sheet_button;
use super::widgets::{push_modal, modal_header_with_icon, close_active_modal, primary_button, secondary_button};

// ---------------------------------------------------------------------------
// Connect to Server Modal
// ---------------------------------------------------------------------------

/// The status-line pill that opens the Connect dialog: focus goes back to it when it closes.
const CONNECT_OPENER: &str = "status-connection-pill";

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
            format!(
                "Reconnecting to {} (attempt {attempt}): {}",
                pp_state::server_host_label(url),
                pp_state::readable_connection_error(reason)
            ),
        ),
        ConnectionStatus::Error { message } => (
            t.err,
            t.err_soft,
            pp_state::readable_connection_error(message),
        ),
        ConnectionStatus::Disconnected => (
            t.faint,
            t.card,
            "Not connected to a server".to_string(),
        ),
    };

    let status_banner = match (&s.app.connect_trial, &s.app.connect_error) {
        // X-161: the working connection stays while the local server starts.
        (_, Some(reason)) if s.local_start_try => local_start_error_banner(reason, k, t),
        _ if s.local_start_try => local_start_row(k, t),
        (Some(url), Some(reason)) => connect_error_banner(url, reason, k, t),
        // SF-01: the working connection stays while the new address is asked.
        (Some(url), None) if s.app.connect_keeps_current => {
            status_row(t.link, t.card, format!("Connecting to {url}…"), k, t)
        }
        _ => status_row(status_dot, status_bg, status_detail, k, t),
    };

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
                st.app.connect_trial = None;
                st.app.connect_error = None;
                st.dispatch(AppAction::SpawnLocalServer);
            },
        ).key("connect-start-local"))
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
                    // The Invite sheet shows the same switch: it goes on there (SL-01).
                    st.access_switch_from_connect = false;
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

    // X-205: Connect follows the T-74 rule — return focus to its opener when one had focus, or
    // to the composer when a session is open (`ui/mod.rs`). Only on Home with nothing focused
    // (no composer) fall back to `status-connection-pill` (`connfix4_sh02_*`).
    let mut card = col().w_full().min_h(0.0);
    if !s.workspace_had_focus && s.app.active_session.is_none() {
        card = card.focus_return(CONNECT_OPENER);
    }
    let card = card.child(header).child(
        col()
            .key("connect-scroll")
            .w_full()
            .max_h(520.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .pocket_scroll_bar(k),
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

/// One line of connection status with its colored dot.
fn status_row(dot: rune::Color, bg: rune::Color, detail: String, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key("connect-status")
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_card)
        .fill(bg)
        .border(1.0, dot.alpha(0.35))
        .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot))
        .child(
            text(detail)
                .font(k.ty.small_medium)
                .color(t.text)
                .grow(1.0)
                .flow(),
        )
}

/// A local start that keeps the working connection (X-161): what runs, and its Cancel.
fn local_start_row(k: &Kit, t: &PocketTokens) -> El {
    let cancel = sheet_button(
        row()
            .key("connect-local-cancel")
            .px(11.0)
            .py(6.0)
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Cancel").font(k.ty.small_medium).color(t.text)),
        "Cancel the local server start",
        false,
        k,
        |st: &mut DesktopState| st.cancel_local_start(),
    );
    status_row(
        t.link,
        t.card,
        "Starting the local Pi Pocket server… The current server stays connected until it answers."
            .to_string(),
        k,
        t,
    )
    .child(cancel)
}

/// The error of a local start that failed while a connection works (X-161). The working
/// connection stays; the person can try again or close the dialog.
fn local_start_error_banner(reason: &str, k: &Kit, t: &PocketTokens) -> El {
    let reason = reason.trim();
    let stop = if reason.ends_with(['.', '!', '?']) { "" } else { "." };
    col()
        .key("connect-error")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(4.0)
        .radius(t.r_card)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.35))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(t.err))
                .child(
                    text("The local Pi Pocket server did not start")
                        .key("connect-error-title")
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                ),
        )
        .child(
            col().w_full().min_w(0.0).pl(16.0).child(
                text(format!("{reason}{stop} The current server stays connected."))
                    .key("connect-error-detail")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        )
}

/// The error of a first connection that failed (SB-04): what went wrong with the host, then a
/// short reason and what to do. It stays until the next submit or a connection.
fn connect_error_banner(url: &str, reason: &str, k: &Kit, t: &PocketTokens) -> El {
    let failure = pp_state::connect_failure(url, reason);
    col()
        .key("connect-error")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(9.0)
        .gap(4.0)
        .radius(t.r_card)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.35))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(el().size(8.0, 8.0).radius(t.r_pill).fill(t.err))
                .child(
                    text(failure.title)
                        .key("connect-error-title")
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                ),
        )
        .child(
            col().w_full().min_w(0.0).pl(16.0).child(
                text(failure.detail)
                    .key("connect-error-detail")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            ),
        )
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
    // SD-01: an empty key field to an origin with a remembered key keeps that key (it does not
    // show in the field). The worker does the same for the key of the open connection.
    let token = if token.is_empty() {
        target_origin
            .as_deref()
            .and_then(|o| st.app.server_tokens.get(o))
            .cloned()
            .unwrap_or_default()
    } else {
        token
    };
    let live = !st.app.demo_mode && st.cmd_tx.is_some();
    st.app.connect_error = None;
    if live {
        // SF-01, SH-01: the worker asks the new address once, and connects only when it
        // answers. A working connection stays until then; with none, the app stays as it was
        // (offline, or the retry of the old address), and nothing retries a bad address.
        st.try_connect(url, token);
        return;
    }
    st.dispatch(AppAction::Connect { url, token });
    st.app.connect_trial = None;
    st.app.active_modal = None;
}

