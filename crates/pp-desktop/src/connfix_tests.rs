//! CONN-FIX: the connection path in the real window.
//!
//! - SB-04: an unreachable address that the person submits keeps the Connect dialog open with a
//!   readable error, until the first connection to it succeeds.
//! - SC-02: no raw transport text or internal URL in the connection status that a person sees.
//! - SC-01: a server switch clears the notices (and their Undo and links) of the old server.

use pp_protocol::ServerEvent;
use pp_protocol::types::{NoticeEvent, NoticeLink};
use pp_state::{ActiveModal, ConnectionStatus, SidebarTab};
use rune::{Env, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::DesktopState;
use crate::text_flow::check::assert_no_horizontal_overflow;
use crate::worker::{BackendCommand, BackendEvent};

/// The raw text that `reqwest` gives for a refused `/api/events` connect (sweep SW-C, SC-02).
const RAW_CONNECT_ERROR: &str = "error sending request for url \
    (http://127.0.0.2:9/api/events?tab=196fe701-2e29-4af5-98d7-21484fa32793&p=4&embedder=notify)";

const UNREACHABLE: &str = "http://127.0.0.2:9";

fn view_runtime(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    settle(&mut rt, 4);
    rt
}

fn settle(rt: &mut Runtime<DesktopState>, frames: usize) {
    for _ in 0..frames {
        rt.frame(0.1);
    }
}

fn texts(rt: &Runtime<DesktopState>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect()
}

fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    texts(rt).iter().any(|t| t.contains(needle))
}

/// Fails when any text on screen holds raw transport text or an internal URL.
fn assert_no_raw_transport_text(rt: &Runtime<DesktopState>, label: &str) {
    for t in texts(rt) {
        let lower = t.to_ascii_lowercase();
        for raw in [
            "error sending request",
            "for url",
            "/api/events",
            "tab=",
            "embedder=",
            "reqwest",
            "http request failed",
        ] {
            assert!(
                !lower.contains(raw),
                "{label}: raw transport text {raw:?} on screen: {t:?}"
            );
        }
    }
}

/// Hands one worker event to the window the way `poll` does, so the view builds again.
fn deliver(rt: &mut Runtime<DesktopState>, ev: BackendEvent) {
    rt.update(move |s, _tx| s.take_backend_event(ev));
}

fn server(ev: ServerEvent) -> BackendEvent {
    BackendEvent::Server(ev)
}

fn hello(user: &str) -> BackendEvent {
    server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: format!("conn-{user}"),
            user: pp_protocol::types::UserInfo {
                id: user.into(),
                name: user.into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server: pp_protocol::types::ServerMeta::default(),
            folder_favorites: Vec::new(),
            themes: Vec::new(),
        },
    )))
}

/// A live (not demo) window with a worker channel, connected to server A as `alice`.
fn on_server_a() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(hello("alice"));
    (st, rx)
}

/// Opens the Connect dialog, types `url` in the Server URL field, and presses Connect.
fn submit_in_dialog(rt: &mut Runtime<DesktopState>, url: &str) {
    rt.update(|s, _tx| s.run_named_action("connect"));
    settle(rt, 2);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    let url = url.to_string();
    rt.update(move |s, _tx| {
        s.connect_url_edit.replace_text(&url);
        s.sync_connect_url_origin();
    });
    settle(rt, 1);
    rt.click("connect-submit");
    settle(rt, 3);
}

fn sent_connect(rx: &mut UnboundedReceiver<BackendCommand>, url: &str) -> bool {
    let mut found = false;
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::App(pp_state::AppAction::Connect { url: u, .. }) = cmd {
            found |= u == url;
        }
    }
    found
}

// ── SB-04 ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn connfix_sb04_unreachable_submit_keeps_dialog_open_with_readable_error() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    assert!(
        sent_connect(&mut rx, UNREACHABLE),
        "Connect goes to the worker"
    );
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Connect),
        "SB-04: the dialog stays open while the first connection is under way"
    );

    // The worker's event stream fails to connect.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 3);

    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Connect),
        "SB-04: the dialog is open after the first failure"
    );
    assert!(
        has_text(&rt, "Cannot reach 127.0.0.2:9"),
        "SB-04: the dialog names the host it cannot reach: {:?}",
        texts(&rt)
    );
    assert_no_raw_transport_text(&rt, "SB-04 first failure");
    assert_eq!(
        rt.state.connect_url_edit.text, UNREACHABLE,
        "the address stays"
    );

    // More retries do not change it.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 2,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"));

    // The server comes up: the first connection succeeds and the dialog closes.
    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: UNREACHABLE.into(),
        }),
    );
    settle(&mut rt, 3);
    assert_eq!(
        rt.state.app.active_modal, None,
        "SB-04: a successful first connection closes the dialog"
    );
    assert!(!has_text(&rt, "Cannot reach"));
}

#[test]
fn connfix_sb04_failure_opens_a_closed_dialog_again_once() {
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    // The person closes the dialog while it connects.
    rt.update(|s, _tx| s.app.active_modal = None);
    settle(&mut rt, 1);

    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 3);
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Connect),
        "SB-04: the first failure opens the dialog again"
    );
    assert_eq!(rt.state.connect_url_edit.text, UNREACHABLE);
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"));

    // The person closes it again: the next retries do not open it.
    rt.update(|s, _tx| s.app.active_modal = None);
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 2,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, None);
}

#[test]
fn connfix_sb04_reconnect_of_a_working_connection_keeps_the_status_line_retry() {
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 3,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.active_modal, None, "no dialog for a reconnect");
    assert!(matches!(
        rt.state.app.connection,
        ConnectionStatus::Reconnecting { attempt: 3, .. }
    ));
    assert!(has_text(&rt, "Reconnecting"), "{:?}", texts(&rt));
}

#[test]
fn connfix_sb04_long_host_error_wraps_inside_the_dialog_at_900x700() {
    let host = format!("{}.example.internal", "very-long-server-name".repeat(12));
    let url = format!("https://{host}:8443");
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (900.0, 700.0));
    submit_in_dialog(&mut rt, &url);
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: format!("error sending request for url ({url}/api/events?tab=x&p=4)"),
        }),
    );
    settle(&mut rt, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(has_text(&rt, "Cannot reach "), "{:?}", texts(&rt));
    assert_no_raw_transport_text(&rt, "SB-04 long host");
    assert_no_horizontal_overflow(&rt, "", "SB-04 long host error at 900x700");
}

// ── SC-02 ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn connfix_sc02_reconnecting_banner_shows_no_raw_transport_text() {
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 4,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    rt.update(|s, _tx| s.run_named_action("connect"));
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert_no_raw_transport_text(&rt, "SC-02 Reconnecting banner");
    assert!(
        has_text(&rt, "Cannot reach the server"),
        "SC-02: the banner gives the readable reason: {:?}",
        texts(&rt)
    );
}

#[test]
fn connfix_sc02_stopped_connection_reasons_are_readable_in_dialog_and_status_line() {
    for raw in [
        "HTTP request failed: error sending request for url (http://10.0.0.9:8787/api/views?c=4)",
        "Invalid server URL: Invalid URL: 127.0.0.2:9: relative URL without a base",
        "HTTP 502 Bad Gateway: <html><body>bad gateway</body></html>",
    ] {
        let (st, _rx) = on_server_a();
        let mut rt = view_runtime(st, (1280.0, 800.0));
        deliver(
            &mut rt,
            server(ServerEvent::Disconnected { reason: raw.into() }),
        );
        rt.update(|s, _tx| s.run_named_action("connect"));
        settle(&mut rt, 3);
        let ConnectionStatus::Error { message } = &rt.state.app.connection else {
            panic!("{raw}: expected Error, got {:?}", rt.state.app.connection);
        };
        assert!(
            !message.contains("://")
                && !message.contains("<html")
                && !message.contains("relative URL"),
            "SC-02: raw reason kept in the status: {message:?}"
        );
        assert_no_raw_transport_text(&rt, raw);
        assert!(!has_text(&rt, "<html"), "{raw}");
        assert!(!has_text(&rt, "relative URL"), "{raw}");
    }
}

// ── SC-01 ────────────────────────────────────────────────────────────────────────────────────

fn notice(message: &str, link: Option<NoticeLink>) -> BackendEvent {
    server(ServerEvent::Notice(NoticeEvent {
        level: "info".into(),
        message: message.into(),
        link,
    }))
}

#[test]
fn connfix_sc01_connect_to_another_server_clears_the_old_server_notices() {
    let (mut st, _rx) = on_server_a();
    st.take_backend_event(notice(
        "Pi finished · Rune Text Wrapping Investigation",
        None,
    ));
    st.take_backend_event(notice(
        "Ada mentioned you in the chat",
        Some(NoticeLink {
            conversation_id: 7,
            sheet: Some("chat".into()),
        }),
    ));
    st.record_undo_archive(vec![7]);
    assert_eq!(st.app.notices.len(), 3);
    let mut rt = view_runtime(st, (1280.0, 800.0));
    assert!(has_text(&rt, "Archived 1 session") || has_text(&rt, "Pi finished"));

    submit_in_dialog(&mut rt, "http://127.0.0.1:4002");
    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: "http://127.0.0.1:4002".into(),
        }),
    );
    deliver(&mut rt, hello("alice"));
    settle(&mut rt, 3);

    let left: Vec<&str> = rt
        .state
        .app
        .notices
        .iter()
        .map(|n| n.message.as_str())
        .collect();
    assert!(left.is_empty(), "SC-01: notices of server A stay: {left:?}");
    assert!(
        rt.state.undo_archive_ids.is_empty(),
        "SC-01: the Undo of server A stays"
    );
    assert!(!has_text(&rt, "Pi finished"));
    assert!(!has_text(&rt, "Ada mentioned"));
    assert!(!has_text(&rt, "Archived 1 session"));
}

#[test]
fn connfix_sc01_worker_server_change_clears_notices_and_mark_read_undo() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.sidebar_tab = SidebarTab::Priority;
    st.app.server_meta.extra.insert("collab".into(), json!(2));
    st.app.user.id = "me".into();
    st.app.notices.clear();
    let s105 = st
        .app
        .sessions
        .iter_mut()
        .find(|s| s.id == 105)
        .expect("105");
    s105.chat_at = Some(s105.updated_at + 10_000);
    s105.chat_by = Some("other".into());
    st.app.connection_id = Some("conn-a".into());
    st.app.server_url = "http://127.0.0.1:4001".into();

    let mut rt = view_runtime(st, (1280.0, 800.0));
    rt.click("sec-ready-mark-all-read");
    settle(&mut rt, 3);
    assert!(crate::ui::sidebar::has_undo_mark_read());
    deliver(&mut rt, notice("Pi finished · Old server work", None));
    settle(&mut rt, 1);

    // The worker started another server (local start or access switch on another port).
    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: "http://127.0.0.1:4003".into(),
        }),
    );
    settle(&mut rt, 3);

    assert!(
        !crate::ui::sidebar::has_undo_mark_read(),
        "SC-01: the mark-read Undo of the old server must go"
    );
    assert!(!has_text(&rt, "Marked "), "{:?}", texts(&rt));
    assert!(!has_text(&rt, "Pi finished"));
    assert!(
        rt.state.app.notices.is_empty(),
        "{:?}",
        rt.state.app.notices
    );
}

#[test]
fn connfix_sc01_switch_keeps_the_notice_about_the_new_connection() {
    let (mut st, _rx) = on_server_a();
    st.take_backend_event(notice("Pi finished · Old server work", None));
    // The worker starts another server: the stream of A ends, the launcher tells why it waits.
    st.take_backend_event(server(ServerEvent::Reconnecting {
        attempt: 1,
        reason: "stream closed by server".into(),
    }));
    st.take_backend_event(server(ServerEvent::Notice(NoticeEvent {
        level: "error".into(),
        message: "Pi Pocket server did not start in time; retrying".into(),
        link: None,
    })));
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:4003".into(),
    }));
    let left: Vec<&str> = st.app.notices.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(
        left,
        vec!["Pi Pocket server did not start in time; retrying"],
        "SC-01: only the notice about the new connection stays"
    );
}

#[test]
fn connfix_sb04_refused_key_keeps_the_dialog_with_the_t09_words() {
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, "http://127.0.0.1:4002");
    deliver(
        &mut rt,
        server(ServerEvent::Disconnected {
            reason: pp_protocol::sse::AUTH_REFUSED_REASON.into(),
        }),
    );
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "The server refused this key"),
        "{:?}",
        texts(&rt)
    );
    assert_eq!(rt.state.connect_url_edit.text, "http://127.0.0.1:4002");
}

#[test]
fn connfix_sb04_resubmit_after_error_starts_a_new_try() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 2);
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"));

    // The person corrects the address in the open dialog and submits again.
    rt.update(|s, _tx| {
        s.connect_url_edit.replace_text("http://127.0.0.1:4005");
        s.sync_connect_url_origin();
    });
    rt.click("connect-submit");
    settle(&mut rt, 2);
    assert!(sent_connect(&mut rx, "http://127.0.0.1:4005"));
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        !has_text(&rt, "Cannot reach"),
        "the old error goes on a new submit"
    );
    assert!(has_text(&rt, "Connecting to"), "{:?}", texts(&rt));
    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: "http://127.0.0.1:4005".into(),
        }),
    );
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, None);
}

// ── SD-01 ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn connfix_sd01_empty_key_to_a_remembered_origin_keeps_its_key() {
    let (tx, mut rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.dispatch(pp_state::AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "tok-a".into(),
    });
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(hello("alice"));
    while rx.try_recv().is_ok() {}
    let mut rt = view_runtime(st, (1280.0, 800.0));

    // The person opens Connect for the same server and leaves the key field empty.
    rt.update(|s, _tx| {
        s.run_named_action("connect");
        s.connect_token_edit.clear();
        s.on_connect_token_changed();
    });
    settle(&mut rt, 2);
    rt.click("connect-submit");
    settle(&mut rt, 2);

    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::App(pp_state::AppAction::Connect { url, token }) = cmd {
            sent.push((url, token));
        }
    }
    assert_eq!(
        sent,
        vec![("http://127.0.0.1:4001".to_string(), "tok-a".to_string())],
        "SD-01: an empty key to a remembered origin must keep its key"
    );
    assert_eq!(rt.state.connect_token_edit.text, "", "the key does not show");

    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: "http://127.0.0.1:4001".into(),
        }),
    );
    assert_eq!(
        rt.state
            .app
            .server_tokens
            .get("http://127.0.0.1:4001")
            .map(String::as_str),
        Some("tok-a"),
        "SD-01: the remembered key stays after the reconnect"
    );
    assert!(rt.state.app.connection.is_connected());
    assert_eq!(rt.state.app.active_modal, None);
}
