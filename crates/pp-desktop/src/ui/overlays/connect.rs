use pp_state::{AppAction, ConnectionStatus};
use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::text_flow::TextFlow;
use crate::ui::icons;

use crate::ui::overlays_parity;
use crate::ui::sheets_settings::widgets::sheet_button;
use super::widgets::{
    close_active_modal, modal_header_with_icon, primary_button, push_modal, secondary_button,
    secondary_icon_button,
};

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
        .gap(6.0)
        .child(text("Server URL").font(k.ty.ui_medium).color(t.muted))
        .child(
            TextInput::new(&s.connect_url_edit)
                .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
                .placeholder("http://127.0.0.1:8787")
                .width(None)
                .height(40.0)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.connect_url_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.sync_connect_url_origin();
                })
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k)
                .key("connect-url-field"),
        );

    let url_field = match plain_http_warning(&s.connect_url_edit.text) {
        Some(warning) => url_field.child(
            col()
                .key("connect-plain-http-warning")
                .w_full()
                .min_w(0.0)
                .child(text(warning).font(k.ty.ui).color(t.warn).wrap()),
        ),
        None => url_field,
    };

    let mut token_field = col()
        .w_full()
        .gap(6.0)
        .child(
            text("Access key (optional)")
                .font(k.ty.ui_medium)
                .color(t.muted),
        )
        .child(
            TextInput::new(&s.connect_token_edit)
                .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
                .secure()
                .placeholder("Paste the server's access key…")
                .width(None)
                .height(40.0)
                .on_edit(|st: &mut DesktopState| &mut st.connect_token_edit)
                .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                    st.on_connect_token_changed();
                })
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_connect(st);
                })
                .build(k)
                .key("connect-token-field"),
        );

    if s.connect_token_hint && s.connect_token_edit.text.trim().is_empty() {
        token_field = token_field.child(
            col()
                .key("connect-token-origin-hint")
                .w_full()
                .min_w(0.0)
                .child(
                    text("Enter the access key for this server")
                        .font(k.ty.ui)
                        .color(t.warn)
                        .wrap(),
                ),
        );
    }

    let actions = row()
        .key("connect-actions")
        .w_full()
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .flex_wrap()
        .items_center()
        .justify_end()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            secondary_icon_button(&icons::QR_CODE, "Invite / Phone QR", k, t, |st| {
                st.access_switch_from_connect = false;
                st.app.active_modal = None;
                st.open_overlay(Overlay::Invite);
            })
            .key("connect-open-invite-qr"),
        )
        .child(
            secondary_button("Start Local Pi Pocket Server", k, t, |st| {
                st.app.connect_trial = None;
                st.app.connect_error = None;
                st.dispatch(AppAction::SpawnLocalServer);
            })
            .key("connect-start-local"),
        )
        .child(primary_button("Connect", k, t, submit_connect).key("connect-submit"));

    let access_panel = overlays_parity::render_access_mode_panel("connect-access", false, s, k, t);

    let hint = col()
        .w_full()
        .padding(16.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text("Auto-discovery")
                .font(k.ty.ui_medium)
                .color(t.text),
        )
        .child(
            col().w_full().min_w(0.0).child(
                text("Pi Pocket Desktop automatically discovers local server settings and tokens from ~/.pi-pocket/config.json when available.")
                    .font(k.ty.ui)
                    .color(t.muted)
                    .wrap(),
            ),
        );

    let mut body = col()
        .w_full()
        .px(28.0)
        .py(24.0)
        .gap(16.0)
        .child(status_banner)
        .child(url_field)
        .child(token_field)
        .child(access_panel);

    if let Some(saved_url) = s.saved_server_url.as_deref() {
        body = body.child(saved_server_card(saved_url, k, t));
    }

    let body = body.child(hint);

    // X-205: Connect follows the T-74 rule — return focus to its opener when one had focus, or
    // to the composer when a session is open (`ui/mod.rs`). Only on Home with nothing focused
    // (no composer) fall back to `status-connection-pill` (`connfix4_sh02_*`).
    let mut card = col().w_full().min_h(0.0);
    if !s.workspace_had_focus && s.app.active_session.is_none() {
        card = card.focus_return(CONNECT_OPENER);
    }
    let card = card
        .child(header)
        .child(
            col()
                .key("connect-scroll")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(actions);

    push_modal(
        overlays,
        "connect",
        680.0,
        800.0,
        false,
        t,
        card,
        close_active_modal,
    );
}

/// Shows the remembered server address from `connection.json` with a button to forget it.
/// Never displays an access key.
fn saved_server_card(saved_url: &str, k: &Kit, t: &PocketTokens) -> El {
    let forget = sheet_button(
        row()
            .key("connect-forget-saved")
            .px(14.0)
            .py(6.0)
            .min_h(38.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Forget server").font(k.ty.ui_medium).color(t.text)),
        "Forget server",
        false,
        k,
        |st: &mut DesktopState| st.forget_saved_server(),
    );
    row()
        .key("connect-saved-server")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Remembered server").font(k.ty.ui_medium).color(t.text))
                .child(
                    text(format!("Reconnects to {saved_url} on startup"))
                        .font(k.ty.ui)
                        .color(t.muted)
                        .flow(),
                ),
        )
        .child(forget)
}

/// One line of connection status with its colored dot.
fn status_row(dot: rune::Color, bg: rune::Color, detail: String, k: &Kit, t: &PocketTokens) -> El {
    row()
        .key("connect-status")
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_card)
        .fill(bg)
        .border(1.0, dot.alpha(0.35))
        .child(el().size(8.0, 8.0).radius(t.r_pill).fill(dot))
        .child(
            text(detail)
                .font(k.ty.body_medium)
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
            .px(14.0)
            .py(6.0)
            .min_h(38.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Cancel").font(k.ty.ui_medium).color(t.text)),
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
        .px(16.0)
        .py(12.0)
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
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                ),
        )
        .child(
            col().w_full().min_w(0.0).pl(16.0).child(
                text(format!(
                    "{reason}{stop} The current server stays connected."
                ))
                .key("connect-error-detail")
                .font(k.ty.ui)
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
        .px(16.0)
        .py(12.0)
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
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .grow(1.0)
                        .flow(),
                ),
        )
        .child(
            col().w_full().min_w(0.0).pl(16.0).child(
                text(failure.detail)
                    .key("connect-error-detail")
                    .font(k.ty.ui)
                    .color(t.muted)
                    .flow(),
            ),
        )
}

/// The warning for an `http://` address that is not on this computer: the access key and all
/// data go unencrypted (SEC-FIX-1, finding 3). A private network address gets softer words. The
/// connection is never blocked: a LAN server over http is common.
pub(crate) fn plain_http_warning(raw: &str) -> Option<&'static str> {
    let url = url::Url::parse(raw.trim()).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let private = match url.host()? {
        url::Host::Domain(d) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            if d == "localhost" || d.ends_with(".localhost") {
                return None;
            }
            d.ends_with(".local") || d.ends_with(".lan") || d.ends_with(".home.arpa") || !d.contains('.')
        }
        url::Host::Ipv4(ip) => {
            if ip.is_loopback() {
                return None;
            }
            let [a, b, ..] = ip.octets();
            ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        url::Host::Ipv6(ip) => {
            if ip.is_loopback() {
                return None;
            }
            let first = ip.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    };
    Some(if private {
        "Not encrypted (http): others on this network can read the access key. Use https when the network is not yours."
    } else {
        "Not encrypted (http): the access key and all data travel in plain text over the internet. Use https for this server."
    })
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


#[cfg(test)]
mod a11y15_tests {
    use pp_state::{ActiveModal, RailDestination};
    use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::Value;

    use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
    use crate::ui::a11y_budget_tests::{View, measure_prefixes};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    /// The prefixes of package A11Y-15 (`BUDGET_A11Y_15`).
    const PREFIXES: &[&str] = &[
        "find-row-",
        "msg-act-",
        "msg-sheet-wt-toggle",
        "branch-local-",
        "connect-",
        "activity-board-",
        "new-session-worktree-toggle",
    ];

    struct Rig {
        rt: Runtime<DesktopState>,
        clock: f64,
    }

    impl Rig {
        fn new(st: DesktopState) -> Self {
            let rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
            let mut rig = Rig { rt, clock: 0.0 };
            rig.frames(4);
            rig
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.clock += 0.25;
                self.rt.frame(self.clock);
            }
        }

        fn key(&mut self, key: Key) {
            self.rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            self.frames(3);
        }

        fn focus(&self) -> Option<String> {
            self.rt.presented_focus_key().map(str::to_owned)
        }

        fn live(&self, key: &str) -> ElementInfo {
            self.rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("no live element `{key}`"))
        }

        /// Presses Tab until the focus is on `key`; fails after `max` presses.
        fn tab_to(&mut self, key: &str, max: usize) {
            let mut seen = Vec::new();
            for _ in 0..max {
                self.key(Key::Tab);
                let now = self.focus();
                if now.as_deref() == Some(key) {
                    return;
                }
                seen.push(now.unwrap_or_else(|| "<none>".into()));
            }
            panic!(
                "AY-15: {max} Tab presses never reach `{key}`; the focus went to: {}",
                seen.join(", ")
            );
        }

        fn tree(&self) -> Value {
            serde_json::from_str(&self.rt.accessibility_json().to_string())
                .expect("valid accessibility json")
        }

        fn node(&self, key: &str) -> Value {
            fn find(node: &Value, key: &str) -> Option<Value> {
                if node.get("key").and_then(Value::as_str) == Some(key) {
                    return Some(node.clone());
                }
                node.get("children")
                    .and_then(Value::as_array)
                    .and_then(|kids| kids.iter().find_map(|c| find(c, key)))
            }
            find(&self.tree(), key).unwrap_or_else(|| panic!("`{key}` is not in the a11y tree"))
        }

        fn has_state(&self, key: &str, state: &str) -> bool {
            self.node(key)
                .get("states")
                .and_then(Value::as_array)
                .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
        }

        /// The `activeDescendant` of the focused node of the accessibility tree.
        fn active_descendant(&self) -> Option<String> {
            fn find(node: &Value) -> Option<String> {
                let focused = node
                    .get("states")
                    .and_then(Value::as_array)
                    .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("focused")));
                if focused {
                    return node
                        .get("activeDescendant")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                node.get("children")
                    .and_then(Value::as_array)
                    .and_then(|kids| kids.iter().find_map(find))
            }
            find(&self.tree())
        }

        /// `key` is a focusable control of `role`, its name starts with `name`, and its hit
        /// area is at least 24x24 pt.
        fn assert_control(&self, key: &str, role: &str, name: &str) {
            let el = self.live(key);
            assert_eq!(el.role, role, "AY-15: `{key}` must have role {role}");
            assert!(el.focusable, "AY-15: `{key}` must take the keyboard focus");
            let acc = el.accessible_name.clone().unwrap_or_default();
            assert!(acc.starts_with(name), "AY-15: `{key}` name {acc:?} must start with {name:?}");
            assert_min_target(&el);
        }
    }

    fn assert_min_target(el: &ElementInfo) {
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "AY-15: `{:?}` hit area {:?} must be at least 24x24 pt",
            el.key,
            el.target
        );
    }

    fn demo_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st
    }

    fn modal_state(modal: ActiveModal) -> DesktopState {
        let mut st = demo_state();
        st.app.active_modal = Some(modal);
        st
    }

    #[test]
    fn connect_keeps_fields_full_width_and_primary_action_visible() {
        use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

        for viewport in [(860.0, 560.0), (1440.0, 900.0), (1920.0, 1080.0)] {
            let mut st = modal_state(ActiveModal::Connect);
            st.saved_server_url = Some(format!("https://example.test/{}", "a".repeat(400)));
            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.6);
            assert_no_horizontal_overflow(&rt, "connect-panel", "Connect");
            let panel = rect_of(&rt, "connect-panel");
            let scroll = rect_of(&rt, "connect-scroll");
            let footer = rect_of(&rt, "connect-actions");
            let submit = rect_of(&rt, "connect-submit");
            assert!(panel[2] >= 660.0 && scroll[3] >= 200.0);
            assert!(scroll[1] + scroll[3] <= footer[1] + 1.0);
            assert!(footer[1] + footer[3] <= panel[1] + panel[3] + 1.0);
            let right = panel[0] + panel[2] - submit[0] - submit[2];
            assert!((24.0..=32.0).contains(&right), "right inset: {right}");
            for key in ["connect-url-field", "connect-token-field"] {
                let field = rect_of(&rt, key);
                assert!(field[3] >= 40.0 && field[2] >= scroll[2] - 64.0);
            }
            let max = rt.scroll_max_f64("connect-scroll").unwrap().1;
            assert!(max > 0.0);
            rt.update(|_, tx| tx.scroll_to_instant_f64("connect-scroll", 0.0, max));
            rt.frame(1.0);
            assert_eq!(rect_of(&rt, "connect-submit"), submit);
        }
    }

    fn assert_no_issue(view: View) {
        let got = measure_prefixes(view, VIEW, PREFIXES);
        assert_eq!(got, Default::default(), "AY-15: {view:?} must have no A11Y-15 a11y issue");
    }

    /// Message menu: Copy full text is a keyboard button; Return copies and closes the menu.
    #[inline(never)]
    fn message_copy() {
        let mut st = demo_state();
        st.open_overlay(Overlay::MessageActions { entry_id: 7 });
        let mut rig = Rig::new(st);
        rig.tab_to("msg-act-copy", 40);
        rig.assert_control("msg-act-copy", "button", "Copy full text");
        rig.key(Key::Enter);
        assert!(rig.rt.state.overlay.is_none(), "AY-15: Return on `msg-act-copy` must close the menu");
        assert!(
            rig.rt.state.app.notices.iter().any(|n| n.message == "Copied full entry text"),
            "AY-15: Return on `msg-act-copy` must copy the entry"
        );
    }

    /// Message menu: the worktree option is a named switch; Space turns it on.
    #[inline(never)]
    fn message_worktree_switch() {
        let mut st = demo_state();
        st.open_overlay(Overlay::MessageActions { entry_id: 7 });
        let mut rig = Rig::new(st);
        let key = "msg-sheet-wt-toggle-switch";
        rig.tab_to(key, 40);
        rig.assert_control(key, "switch", "Fork / resend into a new git worktree");
        assert!(rig.has_state(key, "unchecked"), "AY-15: `{key}` must start off");
        rig.key(Key::Text(" ".into()));
        assert!(rig.rt.state.message_sheet_worktree, "AY-15: Space on `{key}` must turn it on");
        assert!(rig.has_state(key, "checked"), "AY-15: `{key}` must show the on state");
    }

    /// Branch picker: the rows are a listbox of options; the search field keeps the focus and
    /// names the active branch; Down moves it.
    #[inline(never)]
    fn branch_rows() {
        let mut rig = Rig::new(modal_state(ActiveModal::BranchPicker));
        let first = "branch-local-feat/rune-renderer";
        let second = "branch-local-main";
        for key in [first, second, "branch-local-fix/worktree-cleanup"] {
            let row = rig.live(key);
            assert_eq!(row.role, "option", "AY-15: `{key}` must be an option");
            let acc = row.accessible_name.clone().unwrap_or_default();
            let name = key.trim_start_matches("branch-local-");
            assert!(acc.starts_with(name), "AY-15: `{key}` name {acc:?} must start with {name:?}");
        }
        assert_eq!(rig.live("branch-picker-list").role, "listbox", "AY-15: the branches must be a listbox");
        let field = rig.focus();
        assert!(field.is_some(), "AY-15: the branch search field must have the focus");
        assert_eq!(rig.active_descendant().as_deref(), Some(first), "AY-15: the first branch must be active");
        rig.key(Key::Down);
        assert_eq!(rig.focus(), field, "AY-15: Down must keep the focus in the search field");
        assert_eq!(rig.active_descendant().as_deref(), Some(second), "AY-15: Down must move to the next branch");
        assert!(rig.has_state(second, "selected"), "AY-15: the active branch must be selected");
    }

    /// Connect: Invite / Phone QR is a keyboard button that opens the Invite sheet; each
    /// access mode pill is at least 24x24 pt.
    #[inline(never)]
    fn connect_invite_and_pills() {
        let mut rig = Rig::new(modal_state(ActiveModal::Connect));
        for &(mode, label, _) in pp_protocol::types::ACCESS_MODES {
            let key = format!("connect-access-mode-{mode}");
            rig.assert_control(&key, "button", label);
        }
        rig.tab_to("connect-open-invite-qr", 40);
        rig.assert_control("connect-open-invite-qr", "button", "Invite / Phone QR");
        rig.key(Key::Enter);
        assert_eq!(
            rig.rt.state.overlay,
            Some(Overlay::Invite),
            "AY-15: Return on `connect-open-invite-qr` must open the Invite sheet"
        );
        assert!(rig.rt.state.app.active_modal.is_none(), "AY-15: the Connect dialog must close");
    }

    /// Activity page: both board links are keyboard buttons that open their board.
    #[inline(never)]
    fn activity_board(key: &str, name: &str, press: Key, want: WorkspaceBoard) {
        let mut st = demo_state();
        st.app.rail_dest = RailDestination::Activity;
        st.app.sidebar_folded = false;
        let mut rig = Rig::new(st);
        rig.tab_to(key, 80);
        rig.assert_control(key, "button", name);
        let issues: Vec<String> = rig
            .rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("activity-board-")))
            .map(|i| format!("{:?} {:?}: {}", i.key, i.rule, i.detail))
            .collect();
        assert!(issues.is_empty(), "AY-15: the Activity board links must have no a11y issue: {issues:?}");
        rig.key(press.clone());
        assert_eq!(
            rig.rt.state.workspace_board,
            Some(want),
            "AY-15: {press:?} on `{key}` must open its board"
        );
    }

    /// AY-15: the small dialog controls are keyboard controls: Tab reaches each one (or, in a
    /// listbox, the search field that owns it), it has a role and a name, and the keys press it.
    #[test]
    fn a11y15_small_dialog_controls_are_tab_stops() {
        message_copy();
        message_worktree_switch();
        branch_rows();
        connect_invite_and_pills();
        activity_board(
            "activity-board-subagents",
            "Subagents Board",
            Key::Enter,
            WorkspaceBoard::Subagents,
        );
        activity_board(
            "activity-board-running",
            "Running Board",
            Key::Text(" ".into()),
            WorkspaceBoard::Running,
        );
        for view in [View::MessageMenu, View::BranchPicker, View::Connect, View::Find] {
            assert_no_issue(view);
        }
    }

    /// AY-15 (INBOX T-128): the New Session worktree option is a named switch with its on and
    /// off state; Tab reaches it, and Space and Return turn it on and off.
    #[test]
    fn a11y15_worktree_toggle_is_named_switch() {
        let key = "new-session-worktree-toggle";
        let mut rig = Rig::new(modal_state(ActiveModal::NewSession));
        rig.tab_to(key, 40);
        rig.assert_control(key, "switch", "Create Git Worktree");
        assert!(rig.has_state(key, "unchecked"), "AY-15: `{key}` must start off");
        rig.key(Key::Text(" ".into()));
        assert!(rig.rt.state.app.new_session_worktree, "AY-15: Space on `{key}` must turn it on");
        assert!(rig.has_state(key, "checked"), "AY-15: `{key}` must show the on state");
        assert_eq!(rig.focus().as_deref(), Some(key), "AY-15: the focus must stay on `{key}`");
        rig.key(Key::Enter);
        assert!(!rig.rt.state.app.new_session_worktree, "AY-15: Return on `{key}` must turn it off");
        assert!(rig.has_state(key, "unchecked"), "AY-15: `{key}` must show the off state");
        drop(rig);
        for size in [VIEW, (800.0, 600.0)] {
            let got = measure_prefixes(View::NewSession, size, PREFIXES);
            assert_eq!(got, Default::default(), "AY-15: New Session {size:?} must have no A11Y-15 issue");
        }
    }
}
