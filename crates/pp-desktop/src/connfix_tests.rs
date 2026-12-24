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
            "api/events",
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
            workspaces: None,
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

/// Server A of [`on_server_a`] after its stream dropped: no connection works, so a Connect goes
/// to the new address at once and its failures show in the dialog (SB-04). With a working
/// connection, a Connect asks the new address first (SF-01, the `connfix2_*` tests).
fn on_server_a_offline() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (mut st, rx) = on_server_a();
    st.take_backend_event(server(ServerEvent::Reconnecting {
        attempt: 1,
        reason: "stream closed by server".into(),
    }));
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

/// `true` when the window asked the worker to try `url` (SF-01, SH-01: every Connect of the
/// dialog asks the address first).
fn sent_try(rx: &mut UnboundedReceiver<BackendCommand>, url: &str) -> bool {
    let mut found = false;
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::TryConnect { url: u, .. } = cmd {
            found |= u == url;
        }
    }
    found
}

/// The worker's answer to a try of `url` that failed (`ConnectProbeFailed`).
fn probe_failed(url: &str, reason: &str) -> BackendEvent {
    BackendEvent::ConnectProbeFailed {
        url: url.into(),
        reason: reason.into(),
    }
}

// ── SB-04 ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn connfix_sb04_unreachable_submit_keeps_dialog_open_with_readable_error() {
    let (st, mut rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    assert!(sent_try(&mut rx, UNREACHABLE), "the try goes to the worker");
    assert_eq!(
        rt.state.app.active_modal,
        Some(ActiveModal::Connect),
        "SB-04: the dialog stays open while the first connection is under way"
    );

    // The worker's try of the address fails.
    deliver(&mut rt, probe_failed(UNREACHABLE, RAW_CONNECT_ERROR));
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

    // A retry of the old server does not change it.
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

    // The server comes up and the person tries again: the first connection succeeds and the
    // dialog closes.
    rt.click("connect-submit");
    settle(&mut rt, 2);
    assert!(sent_try(&mut rx, UNREACHABLE));
    deliver(&mut rt, started(UNREACHABLE, ""));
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
    let (st, _rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    // The address answered the try: the worker starts its connection (SF-01, SH-01).
    deliver(&mut rt, started(UNREACHABLE, ""));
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
    let (st, _rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (900.0, 700.0));
    submit_in_dialog(&mut rt, &url);
    deliver(
        &mut rt,
        probe_failed(
            &url,
            &format!("error sending request for url ({url}/api/events?tab=x&p=4)"),
        ),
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
        server_origin: None,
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
    // The new address answered: the worker switches (SF-01).
    deliver(
        &mut rt,
        BackendEvent::ConnectionStarted {
            url: "http://127.0.0.1:4002".into(),
            token: crate::worker::HiddenToken(String::new()),
        },
    );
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
        server_origin: None,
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
    let (st, _rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, "http://127.0.0.1:4002");
    deliver(
        &mut rt,
        probe_failed("http://127.0.0.1:4002", pp_protocol::sse::AUTH_REFUSED_REASON),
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
    let (st, mut rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    deliver(&mut rt, probe_failed(UNREACHABLE, RAW_CONNECT_ERROR));
    settle(&mut rt, 2);
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"));

    // The person corrects the address in the open dialog and submits again.
    rt.update(|s, _tx| {
        s.connect_url_edit.replace_text("http://127.0.0.1:4005");
        s.sync_connect_url_origin();
    });
    rt.click("connect-submit");
    settle(&mut rt, 2);
    assert!(sent_try(&mut rx, "http://127.0.0.1:4005"));
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        !has_text(&rt, "Cannot reach"),
        "the old error goes on a new submit"
    );
    assert!(has_text(&rt, "Connecting to"), "{:?}", texts(&rt));
    deliver(&mut rt, started("http://127.0.0.1:4005", ""));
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

    // The connection works: the Connect asks the server first (SF-01).
    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::TryConnect { url, token } = cmd {
            sent.push((url, token.0));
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
        BackendEvent::ConnectionStarted {
            url: "http://127.0.0.1:4001".into(),
            token: crate::worker::HiddenToken("tok-a".into()),
        },
    );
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

// ── CONN-FIX-2 ───────────────────────────────────────────────────────────────────────────────
//
// SF-01: a Connect while a connection works keeps that connection until the new address
// answers. The worker asks the new address first (`TryConnect`), then switches
// (`ConnectionStarted`), or tells why it could not (`ConnectProbeFailed`). The tests below give
// the window the events that the worker gives; `worker/spawn/connect.rs` tests the worker side
// against mock servers.
//
// SF-02: every key that connects is kept in memory for its origin, also a key that the app
// found itself, and the dialog never shows a found key.

const SERVER_A: &str = "http://127.0.0.1:4001";

/// Server A of [`on_server_a`] with session 7 in the list and open.
fn on_server_a_with_a_session() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (mut st, rx) = on_server_a();
    st.take_backend_event(server(ServerEvent::Sessions(vec![
        pp_protocol::SessionListItem {
            id: 7,
            title: Some("Polish audit on server A".into()),
            updated_at: 1_765_970_000_000,
            ..Default::default()
        },
    ])));
    st.take_backend_event(server(ServerEvent::FilesLoaded {
        conversation_id: 7,
        files: Vec::new(),
    }));
    st.app.active_session = Some(7);
    (st, rx)
}

fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn tries(cmds: &[BackendCommand]) -> Vec<(String, String)> {
    cmds.iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::TryConnect { url, token } => Some((url.clone(), token.0.clone())),
            _ => None,
        })
        .collect()
}

fn connects(cmds: &[BackendCommand]) -> Vec<String> {
    cmds.iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::App(pp_state::AppAction::Connect { url, .. }) => Some(url.clone()),
            _ => None,
        })
        .collect()
}

fn started(url: &str, token: &str) -> BackendEvent {
    BackendEvent::ConnectionStarted {
        url: url.into(),
        token: crate::worker::HiddenToken(token.into()),
    }
}

#[test]
fn file_preview_replacement_keeps_the_target_for_retry() {
    let (mut st, _rx) = on_server_a_with_a_session();
    st.open_file_in_viewer(7, "slow.rs", Some(42));
    st.try_connect(SERVER_A.into(), String::new());
    assert!(st.app.rooms[&7].file_view_request.is_some());
    let mut rt = view_runtime(st, (1280.0, 800.0));
    connected_to(&mut rt, SERVER_A, "");
    let room = &rt.state.app.rooms[&7];
    assert!(room.file_view_request.is_none() && room.file_view_error.is_some());
    assert_eq!(room.selected_file_path.as_deref(), Some("slow.rs"));
    assert_eq!(room.selected_file_line, Some(42));
    assert!(rt.find("file-viewer-retry").is_some());
}

#[test]
fn file_preview_preserves_the_server_filename() {
    let (mut st, mut rx) = on_server_a_with_a_session();
    st.open_file_in_viewer(7, " notes.txt ", None);
    assert!(drain(&mut rx).iter().any(|cmd| matches!(cmd,
        BackendCommand::App(pp_state::AppAction::ViewFile { path, .. }) if path == " notes.txt "
    )));
}

/// Fails unless the window still shows server A as it was: connected, session 7 listed and open.
fn assert_still_on_a(rt: &Runtime<DesktopState>, label: &str) {
    let app = &rt.state.app;
    assert_eq!(
        app.connection,
        ConnectionStatus::Connected {
            url: SERVER_A.into()
        },
        "{label}: the status stays on A"
    );
    assert_eq!(app.server_url, SERVER_A, "{label}");
    assert!(
        app.sessions.iter().any(|s| s.id == 7),
        "{label}: the sessions of A stay: {:?}",
        app.sessions.iter().map(|s| s.id).collect::<Vec<_>>()
    );
    assert_eq!(app.active_session, Some(7), "{label}: the open session stays");
    assert!(app.rooms.contains_key(&7), "{label}: the room of A stays");
    assert_eq!(
        app.connection_id.as_deref(),
        Some("conn-alice"),
        "{label}: the connection of A stays"
    );
}

/// SF-01 (1): connected to A, the person submits an unreachable address. A stays as it is, the
/// dialog shows the error, and nothing tries the address again.
#[test]
fn connfix2_sf01_unreachable_try_keeps_the_working_connection() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);

    let cmds = drain(&mut rx);
    assert!(
        connects(&cmds).is_empty(),
        "SF-01: no Connect may tear down A before the new address answers"
    );
    assert_eq!(tries(&cmds).len(), 1, "one try of the new address");
    assert_eq!(tries(&cmds)[0].0, UNREACHABLE);
    assert_still_on_a(&rt, "SF-01 while the try waits");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "Connecting to http://127.0.0.2:9"),
        "the dialog shows the try: {:?}",
        texts(&rt)
    );

    // A stays usable while the try waits: its events still count.
    deliver(
        &mut rt,
        server(ServerEvent::FilesLoaded {
            conversation_id: 8,
            files: Vec::new(),
        }),
    );
    assert!(rt.state.app.rooms.contains_key(&8), "A's events still apply");

    // The worker's probe found no server.
    deliver(
        &mut rt,
        BackendEvent::ConnectProbeFailed {
            url: UNREACHABLE.into(),
            reason: RAW_CONNECT_ERROR.into(),
        },
    );
    settle(&mut rt, 3);
    assert_still_on_a(&rt, "SF-01 after the failure");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "Cannot reach 127.0.0.2:9"),
        "SF-01: the dialog shows the error: {:?}",
        texts(&rt)
    );
    assert_no_raw_transport_text(&rt, "SF-01 failure");
    assert!(
        !has_text(&rt, "Reconnecting"),
        "SF-01: the status line does not retry the new address: {:?}",
        texts(&rt)
    );
    assert!(
        has_text(&rt, "Polish audit on server A"),
        "SF-01: the session list of A shows behind the dialog"
    );
    assert_eq!(rt.state.connect_url_edit.text, UNREACHABLE, "the address stays");
    let cmds = drain(&mut rx);
    assert!(
        connects(&cmds).is_empty() && tries(&cmds).is_empty(),
        "SF-01: nothing tries the address again"
    );

    // A blip of A's own stream is A's state, not the error of the try.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: "stream closed by server".into(),
        }),
    );
    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: SERVER_A.into(),
        }),
    );
    settle(&mut rt, 2);
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"));
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(rt.state.app.connection.is_connected());
}

/// SF-01 (2): after a failed try, a reachable address answers: only then the window forgets A,
/// and the dialog closes when B says `connected`.
#[test]
fn connfix2_sf01_reachable_try_switches_only_when_the_new_server_answers() {
    let (mut st, mut rx) = on_server_a_with_a_session();
    st.take_backend_event(notice("Pi finished · Work on A", None));
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    deliver(
        &mut rt,
        BackendEvent::ConnectProbeFailed {
            url: UNREACHABLE.into(),
            reason: "Cannot reach the server".into(),
        },
    );
    assert_eq!(tries(&drain(&mut rx)).len(), 1);

    // The person corrects the address in the open dialog.
    let server_b = "http://127.0.0.1:4002";
    rt.update(move |s, _tx| {
        s.connect_url_edit.replace_text(server_b);
        s.sync_connect_url_origin();
        s.connect_token_edit.replace_text("tok-b");
        s.on_connect_token_changed();
    });
    rt.click("connect-submit");
    settle(&mut rt, 2);
    let cmds = drain(&mut rx);
    assert!(connects(&cmds).is_empty());
    assert_eq!(
        tries(&cmds),
        vec![(server_b.to_string(), "tok-b".to_string())]
    );
    assert!(!has_text(&rt, "Cannot reach"), "a new submit clears the old error");
    assert_still_on_a(&rt, "SF-01 while B is asked");

    // B answered: the worker switches.
    deliver(&mut rt, started(server_b, "tok-b"));
    settle(&mut rt, 2);
    let app = &rt.state.app;
    assert!(app.sessions.is_empty(), "the switch forgets A's sessions");
    assert_eq!(app.active_session, None);
    assert!(app.rooms.is_empty());
    assert_eq!(app.connection_id, None);
    assert!(
        app.notices.iter().all(|n| !n.message.contains("Work on A")),
        "SC-01: the notices of A go at the switch"
    );
    assert_eq!(
        app.connection,
        ConnectionStatus::Connecting {
            url: server_b.into()
        }
    );
    assert_eq!(app.active_modal, Some(ActiveModal::Connect), "open until B connects");

    deliver(
        &mut rt,
        server(ServerEvent::Connected {
            url: server_b.into(),
        }),
    );
    deliver(&mut rt, hello("alice"));
    settle(&mut rt, 3);
    let app = &rt.state.app;
    assert_eq!(app.active_modal, None, "B connected: the dialog closes");
    assert_eq!(
        app.connection,
        ConnectionStatus::Connected {
            url: server_b.into()
        }
    );
    assert_eq!(app.server_url, server_b);
    assert_eq!(
        app.server_tokens.get(server_b).map(String::as_str),
        Some("tok-b"),
        "the key of B is kept for B"
    );
    assert!(!app.connect_keeps_current && app.connect_trial.is_none());
}

/// SF-01 (3): the person closes the dialog while the try waits. The try ends in the worker, A
/// stays, and a late answer of the try changes nothing.
#[test]
fn connfix2_sf01_closing_the_dialog_ends_the_try_and_keeps_a() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    assert_eq!(tries(&drain(&mut rx)).len(), 1);

    // The close button of the dialog.
    rt.update(|s, _tx| crate::ui::overlays::close_active_modal(s));
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(&mut rt, 2);
    let cmds = drain(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::CancelConnect)),
        "SF-01: the worker is told to end the try: {cmds:?}"
    );
    assert!(connects(&cmds).is_empty() && tries(&cmds).is_empty());
    assert_still_on_a(&rt, "SF-01 after close");
    assert_eq!(rt.state.app.connect_trial, None);
    assert!(!rt.state.app.connect_keeps_current);

    // A late failure or a late reconnect of A opens nothing.
    deliver(
        &mut rt,
        BackendEvent::ConnectProbeFailed {
            url: UNREACHABLE.into(),
            reason: "Cannot reach the server".into(),
        },
    );
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: RAW_CONNECT_ERROR.into(),
        }),
    );
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, None, "a closed try opens no dialog");
    assert_eq!(rt.state.app.connect_error, None);
    let cmds = drain(&mut rx);
    assert!(
        connects(&cmds).is_empty() && tries(&cmds).is_empty(),
        "no command for the address stays: {cmds:?}"
    );
    assert!(rt.state.app.sessions.iter().any(|s| s.id == 7));
}

/// SF-01 (4): with no working connection (A dropped), a Connect asks the new address first too
/// (SH-01, CONN-FIX-4). The error shows in the dialog; nothing connects to the address.
#[test]
fn connfix2_sf01_no_working_connection_asks_the_address_first() {
    let (st, mut rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    let cmds = drain(&mut rx);
    assert!(connects(&cmds).is_empty(), "SH-01: no direct Connect: {cmds:?}");
    assert_eq!(tries(&cmds).len(), 1);
    assert!(rt.state.app.connect_keeps_current);

    deliver(&mut rt, probe_failed(UNREACHABLE, RAW_CONNECT_ERROR));
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"), "{:?}", texts(&rt));
    assert_no_raw_transport_text(&rt, "SH-01 dialog error");
}

/// X-131: after a Connect to another server and before the worker starts the new connection, a
/// late notice of the old server's work is dropped; the notices of the new connection show.
#[test]
fn connfix2_x131_late_notice_of_the_old_server_does_not_show() {
    let (mut st, _rx) = on_server_a_offline();
    st.dispatch(pp_state::AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });
    st.take_backend_event(notice("Saved notes of session 7 on A", None));
    assert!(
        st.app.notices.iter().all(|n| !n.message.contains("on A")),
        "X-131: a late notice of A must not show: {:?}",
        st.app.notices
    );

    st.take_backend_event(started("http://127.0.0.1:4002", "tok-b"));
    st.take_backend_event(server(ServerEvent::Notice(NoticeEvent {
        level: "error".into(),
        message: "Pi Pocket server did not start in time; retrying".into(),
        link: None,
        server_origin: None,
    })));
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002".into(),
    }));
    st.take_backend_event(notice("Pi finished · Work on B", None));
    let left: Vec<&str> = st.app.notices.iter().map(|n| n.message.as_str()).collect();
    assert!(left.contains(&"Pi finished · Work on B"), "{left:?}");
    assert!(
        left.contains(&"Pi Pocket server did not start in time; retrying"),
        "{left:?}"
    );
}

/// SF-02 (5): the app found the key of the local server (auto-discovery). A failed try of another
/// address, then a submit of the local address with an empty key field: the try carries the
/// found key, and the switch keeps the window on the local server with no refused key.
#[test]
fn connfix2_sf02_found_key_is_used_for_an_empty_key_field_after_a_failed_try() {
    let local = "http://127.0.0.2:45903";
    let (tx, mut rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    // What the worker gives after auto-discovery.
    st.take_backend_event(started(local, "disc-tok"));
    st.take_backend_event(server(ServerEvent::Connected { url: local.into() }));
    st.take_backend_event(hello("owner"));
    assert_eq!(
        st.app
            .server_tokens
            .get("http://127.0.0.2:45903")
            .map(String::as_str),
        Some("disc-tok"),
        "SF-02: the found key is kept for its origin"
    );
    let mut rt = view_runtime(st, (1280.0, 800.0));

    submit_in_dialog(&mut rt, UNREACHABLE);
    deliver(
        &mut rt,
        BackendEvent::ConnectProbeFailed {
            url: UNREACHABLE.into(),
            reason: "Cannot reach the server".into(),
        },
    );
    drain(&mut rx);

    // Back to the local address: the key field is empty, the found key is not shown.
    rt.update(move |s, _tx| {
        s.connect_url_edit.replace_text(local);
        s.sync_connect_url_origin();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.connect_token_edit.text, "", "a found key never shows");
    assert!(
        !has_text(&rt, "Enter the access key for this server"),
        "the app knows the key: no hint"
    );
    rt.click("connect-submit");
    settle(&mut rt, 2);
    assert_eq!(
        tries(&drain(&mut rx)),
        vec![(local.to_string(), "disc-tok".to_string())],
        "SF-02: the empty key field uses the found key"
    );

    deliver(&mut rt, started(local, "disc-tok"));
    deliver(&mut rt, server(ServerEvent::Connected { url: local.into() }));
    settle(&mut rt, 3);
    assert!(rt.state.app.connection.is_connected());
    assert_eq!(rt.state.app.active_modal, None, "connected: the dialog closes");
    assert!(!has_text(&rt, "The server refused this key"));
    assert!(
        rt.state
            .app
            .found_token_origins
            .contains("http://127.0.0.2:45903"),
        "the key stays a found key"
    );
}

/// SF-02 (6): a found key is in memory only: not in the saved prefs, not in the key field, not in
/// the debug text of the worker event. A local start never takes the key of a remote origin.
#[test]
fn connfix2_sf02_found_key_is_never_saved_or_shown() {
    let (tx, _rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    // A remote server that the person typed a key for.
    st.dispatch(pp_state::AppAction::Connect {
        url: "https://remote.example.com".into(),
        token: "remote-secret".into(),
    });
    st.take_backend_event(started("https://remote.example.com", "remote-secret"));
    st.take_backend_event(server(ServerEvent::Connected {
        url: "https://remote.example.com".into(),
    }));
    // Then the person starts the local server: the launcher's key.
    st.dispatch(pp_state::AppAction::SpawnLocalServer);
    let ev = started("http://127.0.0.1:8787", "spawn-secret-77");
    assert!(
        !format!("{ev:?}").contains("spawn-secret-77"),
        "the debug text of the event hides the key"
    );
    st.take_backend_event(ev);
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:8787".into(),
    }));
    assert_eq!(
        st.app
            .server_tokens
            .get("http://127.0.0.1:8787")
            .map(String::as_str),
        Some("spawn-secret-77"),
        "SF-02: the launcher's key is kept for the local origin"
    );
    assert_eq!(
        st.app
            .server_tokens
            .get("https://remote.example.com:443")
            .map(String::as_str),
        Some("remote-secret")
    );
    assert_eq!(st.app.server_token, "spawn-secret-77", "never the remote key");

    let prefs = serde_json::to_string(&st.to_local_prefs()).expect("prefs");
    assert!(
        !prefs.contains("spawn-secret-77") && !prefs.contains("remote-secret"),
        "SF-02: keys are never saved: {prefs}"
    );

    st.run_named_action("connect");
    assert_eq!(st.connect_url_edit.text, "http://127.0.0.1:8787");
    assert_eq!(st.connect_token_edit.text, "", "SF-02: a found key never shows");
    st.connect_url_edit.replace_text("https://remote.example.com");
    st.sync_connect_url_origin();
    assert_eq!(
        st.connect_token_edit.text, "remote-secret",
        "T-22: a typed key comes back for its origin"
    );
    st.connect_url_edit.replace_text("http://127.0.0.1:8787/");
    st.sync_connect_url_origin();
    assert_eq!(st.connect_token_edit.text, "");
    assert!(!st.connect_token_hint);
}

// ── CONN-FIX-3: Start Local Pi Pocket Server keeps the working connection (X-161) ─────────
//
// The rule of SF-01 for the local start: while a connection works, "Start Local Pi Pocket
// Server" changes nothing of it. The worker starts the server and waits until it answers; only
// then it switches (`ConnectionStarted`). A failure shows in the dialog, and Cancel or a close of
// the dialog ends the wait. With no working connection, the present behavior stays.

const LOCAL: &str = "http://127.0.0.1:8787";

/// Opens the Connect dialog on server A and presses "Start Local Pi Pocket Server".
fn start_local_in_dialog(rt: &mut Runtime<DesktopState>) {
    rt.update(|s, _tx| s.run_named_action("connect"));
    settle(rt, 2);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    rt.click("connect-start-local");
    settle(rt, 3);
}

fn local_starts(cmds: &[BackendCommand]) -> usize {
    cmds.iter()
        .filter(|cmd| {
            matches!(
                cmd,
                BackendCommand::App(pp_state::AppAction::SpawnLocalServer)
            )
        })
        .count()
}

#[test]
fn connfix3_x161_local_start_keeps_working_connection_until_connected() {
    let (mut st, mut rx) = on_server_a_with_a_session();
    st.take_backend_event(notice("Pi finished · Work on A", None));
    let mut rt = view_runtime(st, (1280.0, 800.0));
    drain(&mut rx);
    start_local_in_dialog(&mut rt);

    let cmds = drain(&mut rx);
    assert_eq!(local_starts(&cmds), 1, "the worker starts the local server");
    assert!(connects(&cmds).is_empty() && tries(&cmds).is_empty());
    assert_still_on_a(&rt, "X-161 while the local server starts");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "Starting the local Pi Pocket server"),
        "the dialog shows the start: {:?}",
        texts(&rt)
    );
    assert!(
        !has_text(&rt, "Discovering"),
        "X-161: the status of A stays: {:?}",
        texts(&rt)
    );
    assert!(
        has_text(&rt, "Polish audit on server A"),
        "X-161: the session list of A shows behind the dialog"
    );

    // A stays usable while the local server starts: its events still count.
    deliver(
        &mut rt,
        server(ServerEvent::FilesLoaded {
            conversation_id: 8,
            files: Vec::new(),
        }),
    );
    assert!(rt.state.app.rooms.contains_key(&8), "A's events still apply");
    // A blip of A's own stream does not end the start, and is no error of it.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: "stream closed by server".into(),
        }),
    );
    deliver(&mut rt, server(ServerEvent::Connected { url: SERVER_A.into() }));
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.connect_error, None);
    assert!(has_text(&rt, "Starting the local Pi Pocket server"));
    assert_still_on_a(&rt, "X-161 after a blip of A");

    // The local server answered: the worker switches, with the launcher's key only.
    deliver(&mut rt, started(LOCAL, "tok-local"));
    settle(&mut rt, 2);
    let app = &rt.state.app;
    assert!(app.sessions.is_empty(), "the switch forgets A's sessions");
    assert_eq!(app.active_session, None);
    assert!(
        app.notices.iter().all(|n| !n.message.contains("Work on A")),
        "SC-01: the notices of A go at the switch"
    );
    assert_eq!(
        app.connection,
        ConnectionStatus::Connecting { url: LOCAL.into() }
    );
    assert_eq!(app.active_modal, Some(ActiveModal::Connect), "open until connected");

    deliver(&mut rt, server(ServerEvent::Connected { url: LOCAL.into() }));
    deliver(&mut rt, hello("alice"));
    settle(&mut rt, 3);
    let app = &rt.state.app;
    assert_eq!(app.active_modal, None, "the local server connected: the dialog closes");
    assert_eq!(app.connection, ConnectionStatus::Connected { url: LOCAL.into() });
    assert_eq!(app.server_token, "tok-local");
    assert_eq!(
        app.server_tokens.get(LOCAL).map(String::as_str),
        Some("tok-local"),
        "T-22: the local origin keeps the launcher's key"
    );
    assert!(!app.connect_keeps_current && app.connect_trial.is_none());
    assert!(!rt.state.local_start_try);
}

#[test]
fn connfix3_x161_failed_local_start_stays_on_old_server() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (900.0, 700.0));
    drain(&mut rx);
    start_local_in_dialog(&mut rt);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    assert_still_on_a(&rt, "X-161 while the local server starts");

    deliver(
        &mut rt,
        BackendEvent::LocalStartFailed {
            reason: "Timed out waiting for Pi Pocket server (Local) to start".into(),
        },
    );
    settle(&mut rt, 3);
    assert_still_on_a(&rt, "X-161 after the failure");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "The local Pi Pocket server did not start"),
        "the dialog shows the error: {:?}",
        texts(&rt)
    );
    assert!(
        has_text(&rt, "Timed out waiting for Pi Pocket server (Local) to start."),
        "the dialog shows why: {:?}",
        texts(&rt)
    );
    assert!(!has_text(&rt, "Starting the local Pi Pocket server"));
    assert!(
        has_text(&rt, "Polish audit on server A"),
        "X-161: no empty session list behind the dialog"
    );
    assert!(
        rt.state
            .app
            .notices
            .iter()
            .all(|n| !n.message.contains("Timed out")),
        "the error shows in the dialog only: {:?}",
        rt.state.app.notices
    );
    assert_no_horizontal_overflow(&rt, "", "X-161 local start error at 900x700");
    let cmds = drain(&mut rx);
    assert!(
        local_starts(&cmds) == 0 && connects(&cmds).is_empty() && tries(&cmds).is_empty(),
        "nothing starts again in the background: {cmds:?}"
    );

    // The person closes the dialog: A stays, and nothing opens again.
    rt.update(|s, _tx| crate::ui::overlays::close_active_modal(s));
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, None);
    assert_eq!(rt.state.app.connect_error, None);
    assert!(!rt.state.local_start_try && !rt.state.app.connect_keeps_current);
    assert_still_on_a(&rt, "X-161 after the dialog closed");

    // A failed download names its address: the dialog shows no raw transport text.
    start_local_in_dialog(&mut rt);
    deliver(
        &mut rt,
        BackendEvent::LocalStartFailed {
            reason: RAW_CONNECT_ERROR.into(),
        },
    );
    settle(&mut rt, 3);
    assert!(has_text(&rt, "The local Pi Pocket server did not start"));
    assert_no_raw_transport_text(&rt, "X-161 raw failure");
    assert_still_on_a(&rt, "X-161 after a raw failure");
}

#[test]
fn connfix3_x161_cancel_during_local_start_keeps_a() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    drain(&mut rx);
    start_local_in_dialog(&mut rt);
    assert_eq!(local_starts(&drain(&mut rx)), 1);

    // Cancel in the dialog: the wait ends, in the worker too; the dialog stays open on A.
    rt.click("connect-local-cancel");
    settle(&mut rt, 2);
    let cmds = drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(c, BackendCommand::CancelConnect)),
        "X-161: the worker is told to stop waiting: {cmds:?}"
    );
    assert!(connects(&cmds).is_empty() && local_starts(&cmds) == 0);
    assert_still_on_a(&rt, "X-161 after Cancel");
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(!rt.state.local_start_try && !rt.state.app.connect_keeps_current);
    assert!(
        has_text(&rt, "Connected to http://127.0.0.1:4001"),
        "the dialog shows A again: {:?}",
        texts(&rt)
    );
    // A late failure of the cancelled start changes nothing.
    deliver(
        &mut rt,
        BackendEvent::LocalStartFailed {
            reason: "Timed out waiting for Pi Pocket server (Local) to start".into(),
        },
    );
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.connect_error, None);
    assert_still_on_a(&rt, "X-161 after a late failure");

    // A close of the dialog during a start ends it the same way.
    start_local_in_dialog(&mut rt);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    rt.update(|s, _tx| crate::ui::overlays::close_active_modal(s));
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(&mut rt, 2);
    let cmds = drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(c, BackendCommand::CancelConnect)),
        "X-161: a close ends the start: {cmds:?}"
    );
    assert_eq!(rt.state.app.active_modal, None);
    assert!(!rt.state.local_start_try);
    assert_still_on_a(&rt, "X-161 after close");
}

/// A guard: with no working connection, the local start keeps its present behavior (status
/// Discovering, the notice, and a failure in the status line).
#[test]
fn connfix3_x161_no_working_connection_keeps_the_present_behavior() {
    let (st, mut rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    drain(&mut rx);
    start_local_in_dialog(&mut rt);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    assert!(!rt.state.local_start_try && !rt.state.app.connect_keeps_current);
    assert_eq!(rt.state.app.connection, ConnectionStatus::Discovering);
    assert_eq!(rt.state.app.server_token, "");

    deliver(
        &mut rt,
        BackendEvent::LocalStartFailed {
            reason: "Timed out waiting for Pi Pocket server (Local) to start".into(),
        },
    );
    settle(&mut rt, 2);
    assert!(
        matches!(rt.state.app.connection, ConnectionStatus::Error { .. }),
        "{:?}",
        rt.state.app.connection
    );
    assert!(
        rt.state
            .app
            .notices
            .iter()
            .any(|n| n.message.contains("Timed out waiting")),
        "the error notice of the present behavior shows"
    );
}

// ── CONN-FIX-4 ───────────────────────────────────────────────────────────────────────────────
//
// SH-01: with no working connection, a Connect asks the new address once, too. A failure
// shows in the dialog; no event stream starts for the address, and a close of the dialog
// leaves the app as it was (offline, with the retry of the old address).
//
// X-170: an access switch with a working remote connection keeps it until the new local server
// answers (worker: `worker/spawn/mod.rs` `connfix4_tests`). An access error ends the wait of a
// local start in the dialog.
//
// SH-02: the Connect dialog gives focus back to the control that opens it.

const HOST_UNREACHABLE: &str = "127.0.0.2";

/// Fails when a text on screen names the bad address.
fn assert_no_bad_address(rt: &Runtime<DesktopState>, label: &str) {
    for t in texts(rt) {
        assert!(
            !t.contains(HOST_UNREACHABLE),
            "{label}: the screen names the bad address: {t:?}"
        );
    }
}

#[test]
fn connfix4_sh01_offline_failed_connect_starts_no_retry_loop() {
    let (st, mut rx) = on_server_a_offline();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    submit_in_dialog(&mut rt, UNREACHABLE);
    let cmds = drain(&mut rx);
    assert!(
        connects(&cmds).is_empty(),
        "SH-01: no direct Connect, so no event stream retries the address: {cmds:?}"
    );
    assert_eq!(tries(&cmds).len(), 1, "one try of the address");
    assert!(
        matches!(&rt.state.app.connection, ConnectionStatus::Reconnecting { url, .. } if url == SERVER_A),
        "SH-01: the status stays on A while the try waits: {:?}",
        rt.state.app.connection
    );
    assert_eq!(rt.state.app.server_url, SERVER_A);

    deliver(&mut rt, probe_failed(UNREACHABLE, RAW_CONNECT_ERROR));
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(has_text(&rt, "Cannot reach 127.0.0.2:9"), "{:?}", texts(&rt));

    // Escape closes the dialog: the try ends in the worker, and the app is as before.
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::NONE,
    });
    settle(&mut rt, 2);
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_modal, None, "Escape closes the dialog");
    let cmds = drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(c, BackendCommand::CancelConnect)),
        "SH-01: the worker is told to end the try: {cmds:?}"
    );
    assert!(connects(&cmds).is_empty() && tries(&cmds).is_empty(), "{cmds:?}");
    assert!(!rt.state.app.connect_keeps_current);
    assert_eq!(rt.state.app.connect_trial, None);

    // The retry of A goes on in the status line; nothing names the bad address.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 3,
            reason: "stream closed by server".into(),
        }),
    );
    settle(&mut rt, 3);
    assert!(
        matches!(&rt.state.app.connection, ConnectionStatus::Reconnecting { url, attempt: 3, .. } if url == SERVER_A),
        "SH-01: the old address retries, not the bad one: {:?}",
        rt.state.app.connection
    );
    assert_eq!(rt.state.app.server_url, SERVER_A);
    assert_eq!(rt.state.app.active_modal, None, "no dialog opens again");
    assert!(has_text(&rt, "Reconnecting"), "{:?}", texts(&rt));
    assert_no_bad_address(&rt, "SH-01 after close");
}

/// Opens the Connect dialog on server A and presses the access chip of `mode`.
fn press_access_chip(rt: &mut Runtime<DesktopState>, mode: &str) {
    if rt.state.app.active_modal != Some(ActiveModal::Connect) {
        rt.update(|s, _tx| s.run_named_action("connect"));
        settle(rt, 2);
    }
    rt.click(&format!("connect-access-mode-{mode}"));
    settle(rt, 3);
}

fn access_switches(cmds: &[BackendCommand]) -> Vec<String> {
    cmds.iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::SwitchAccessMode { mode } => Some(mode.clone()),
            _ => None,
        })
        .collect()
}

const LAN_FAILED: &str = "Failed to start Pi Pocket server in LAN mode. Timed out waiting for Pi \
    Pocket server (LAN) to start. The current server stays connected.";

/// The window half of X-170: while the worker starts the local server in the new mode, A stays;
/// a failure shows in the access panel and A stays; an answer switches.
#[test]
fn connfix4_x170_failed_access_switch_stays_on_remote_in_the_window() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (900.0, 700.0));
    drain(&mut rx);
    press_access_chip(&mut rt, "lan");
    assert_eq!(access_switches(&drain(&mut rx)), vec!["lan".to_string()]);
    assert_still_on_a(&rt, "X-170 while the server starts");
    assert!(has_text(&rt, "Switching…"), "{:?}", texts(&rt));

    deliver(
        &mut rt,
        BackendEvent::AccessModeError {
            mode: "lan".into(),
            message: LAN_FAILED.into(),
            external_command: None,
        },
    );
    settle(&mut rt, 3);
    assert_still_on_a(&rt, "X-170 after the failure");
    assert!(!rt.state.access_switching);
    assert!(has_text(&rt, "The current server stays connected"), "{:?}", texts(&rt));
    assert_no_raw_transport_text(&rt, "X-170 access error");
    assert_no_horizontal_overflow(&rt, "", "X-170 access error at 900x700");

    // A second press that works: the worker switches only when the server answers.
    press_access_chip(&mut rt, "lan");
    assert_eq!(access_switches(&drain(&mut rx)), vec!["lan".to_string()]);
    assert_still_on_a(&rt, "X-170 while the second start runs");
    deliver(&mut rt, started(LOCAL, "tok-local"));
    deliver(&mut rt, server(ServerEvent::Connected { url: LOCAL.into() }));
    deliver(&mut rt, hello("alice"));
    deliver(
        &mut rt,
        BackendEvent::AccessModeSwitched {
            mode: "lan".into(),
            url: Some(LOCAL.into()),
            message: "Server access switched to LAN".into(),
        },
    );
    settle(&mut rt, 3);
    let app = &rt.state.app;
    assert_eq!(app.connection, ConnectionStatus::Connected { url: LOCAL.into() });
    assert!(app.sessions.is_empty(), "the switch forgets A's sessions");
    assert!(!rt.state.access_switching);
    assert_eq!(rt.state.access_mode, "lan");
}

#[test]
fn connfix4_x170_access_error_clears_starting_text() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (900.0, 700.0));
    drain(&mut rx);
    start_local_in_dialog(&mut rt);
    assert!(rt.state.local_start_try);
    assert!(has_text(&rt, "Starting the local Pi Pocket server"));

    // An access chip while the local start waits: the worker ends that start and starts the
    // server in the new mode.
    press_access_chip(&mut rt, "lan");
    let cmds = drain(&mut rx);
    assert_eq!(access_switches(&cmds), vec!["lan".to_string()]);
    assert_still_on_a(&rt, "X-170 during the start");

    deliver(
        &mut rt,
        BackendEvent::AccessModeError {
            mode: "lan".into(),
            message: LAN_FAILED.into(),
            external_command: None,
        },
    );
    settle(&mut rt, 3);
    assert!(
        !has_text(&rt, "Starting the local Pi Pocket server"),
        "X-170: the dialog leaves the start text after the error: {:?}",
        texts(&rt)
    );
    assert!(!rt.state.local_start_try && !rt.state.app.connect_keeps_current);
    assert!(
        has_text(&rt, "Failed to start Pi Pocket server in LAN mode"),
        "the dialog shows the error: {:?}",
        texts(&rt)
    );
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert!(
        has_text(&rt, "Connected to http://127.0.0.1:4001"),
        "the dialog shows A again: {:?}",
        texts(&rt)
    );
    assert_still_on_a(&rt, "X-170 after the access error");
    assert_no_horizontal_overflow(&rt, "", "X-170 access error after a local start at 900x700");

    // A close of the dialog now ends no try: nothing waits.
    rt.update(|s, _tx| crate::ui::overlays::close_active_modal(s));
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(&mut rt, 2);
    let cmds = drain(&mut rx);
    assert!(
        !cmds.iter().any(|c| matches!(c, BackendCommand::CancelConnect)),
        "{cmds:?}"
    );
    assert_still_on_a(&rt, "X-170 after close");
}

#[test]
fn connfix4_sh02_connect_close_returns_focus_to_opener() {
    use rune::{Key, KeyEvent, Mods};

    let (st, _rx) = on_server_a_with_a_session();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    let mut clock = 1.0;
    let mut frames = |rt: &mut Runtime<DesktopState>, n: usize| {
        for _ in 0..n {
            clock += 0.1;
            rt.frame(clock);
        }
    };
    let escape = KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    };

    // Pointer: a click on the pill opens the dialog; Escape closes it.
    rt.click("status-connection-pill");
    frames(&mut rt, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    assert_ne!(rt.presented_focus_key(), Some("status-connection-pill"));
    rt.key(escape.clone());
    frames(&mut rt, 6);
    assert_eq!(rt.state.app.active_modal, None);
    assert_eq!(
        rt.presented_focus_key(),
        Some("status-connection-pill"),
        "SH-02: Escape gives focus back to the opener"
    );

    // Keyboard: Return on the focused pill opens the dialog again; Escape gives focus back.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    frames(&mut rt, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    rt.key(escape);
    frames(&mut rt, 6);
    assert_eq!(rt.state.app.active_modal, None);
    assert_eq!(
        rt.presented_focus_key(),
        Some("status-connection-pill"),
        "SH-02: focus goes back to the opener after a keyboard open too"
    );

    // Text typed now goes into no field (in SW-H it went into the sidebar search).
    rt.key(KeyEvent {
        key: Key::Text("abc".into()),
        mods: Mods::NONE,
    });
    frames(&mut rt, 1);
    assert!(
        !texts(&rt).iter().any(|t| t == "abc"),
        "SH-02: typed text lands in no field: {:?}",
        texts(&rt)
    );

    // A11Y-1: the Home "Connect server" link is now a focusable keyboard button, so Escape
    // returns focus directly to it.
    let (st, _rx) = on_server_a();
    let mut rt = view_runtime(st, (1280.0, 800.0));
    rt.click("home-empty-connect");
    settle(&mut rt, 4);
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    settle(&mut rt, 6);
    assert_eq!(rt.state.app.active_modal, None);
    assert_eq!(
        rt.presented_focus_key(),
        Some("home-empty-connect"),
        "SH-02 / AY-01: Escape returns focus to the focusable Home Connect opener"
    );

    // When Connect opens with no focused opener, `focus_return` still hands focus to the pill.
    connfix4_sh02_no_opener_falls_back_to_pill();
}

#[inline(never)]
fn connfix4_sh02_no_opener_falls_back_to_pill() {
    let (mut st, _rx) = on_server_a();
    st.app.active_modal = Some(ActiveModal::Connect);
    let mut rt = view_runtime(st, (1280.0, 800.0));
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::NONE,
    });
    settle(&mut rt, 6);
    assert_eq!(rt.state.app.active_modal, None);
    assert_eq!(
        rt.presented_focus_key(),
        Some("status-connection-pill"),
        "SH-02: focus_return gives the dialog a place to give focus back to"
    );
}

// ── CONN-FIX-5 ───────────────────────────────────────────────────────────────────────────────
//
// X-193: an access switch that restarts the managed local server keeps a working connection to
// another server until the new local server answers (worker: `worker/spawn/mod.rs`
// `connfix5_x193_*`). The window side is the X-170 flow above.
//
// X-194: another server choice that stops an access switch sends `AccessSwitchEnded`: the panel
// leaves "Switching…", says why, and the chips work again. A local start of the dialog goes on.

const SERVER_B: &str = "http://127.0.0.1:4002";

fn switch_ended(mode: &str) -> BackendEvent {
    BackendEvent::AccessSwitchEnded {
        mode: mode.into(),
        message: "The switch to LAN access stopped because another server was chosen.".into(),
    }
}

/// The worker connects to `url`, and the server says `connected` and `hello`.
fn connected_to(rt: &mut Runtime<DesktopState>, url: &str, token: &str) {
    deliver(rt, started(url, token));
    deliver(rt, server(ServerEvent::Connected { url: url.into() }));
    deliver(rt, hello("alice"));
    settle(rt, 3);
}

/// Fails unless "Switching…" ended: the access panel says why, and a chip sends a switch again.
fn assert_switch_ended(
    rt: &mut Runtime<DesktopState>,
    rx: &mut UnboundedReceiver<BackendCommand>,
    label: &str,
) {
    assert!(!rt.state.access_switching, "X-194 {label}: the switch ended");
    if rt.state.app.active_modal != Some(ActiveModal::Connect) {
        rt.update(|s, _tx| s.run_named_action("connect"));
        settle(rt, 2);
    }
    assert!(!has_text(rt, "Switching…"), "X-194 {label}: {:?}", texts(rt));
    assert!(
        has_text(rt, "another server was chosen"),
        "X-194 {label}: the panel says why: {:?}",
        texts(rt)
    );
    assert_no_horizontal_overflow(rt, "", &format!("X-194 {label} at 900x700"));
    drain(rx);
    press_access_chip(rt, "lan");
    assert_eq!(
        access_switches(&drain(rx)),
        vec!["lan".to_string()],
        "X-194 {label}: the chips work again"
    );
}

/// On A, the person presses the LAN chip; the panel shows "Switching…".
fn switching_on(st: DesktopState) -> Runtime<DesktopState> {
    let mut rt = view_runtime(st, (900.0, 700.0));
    press_access_chip(&mut rt, "lan");
    assert!(rt.state.access_switching);
    assert!(has_text(&rt, "Switching…"), "{:?}", texts(&rt));
    rt
}

#[inline(never)]
fn x194_connect_stops_the_switch() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = switching_on(st);
    rt.update(|s, _tx| {
        s.dispatch(pp_state::AppAction::Connect {
            url: SERVER_B.into(),
            token: "tok-b".into(),
        })
    });
    settle(&mut rt, 2);
    deliver(&mut rt, switch_ended("lan"));
    connected_to(&mut rt, SERVER_B, "tok-b");
    assert_switch_ended(&mut rt, &mut rx, "Connect");
}

#[inline(never)]
fn x194_connect_try_stops_the_switch() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = switching_on(st);
    rt.update(|s, _tx| {
        s.connect_url_edit.replace_text(SERVER_B);
        s.sync_connect_url_origin();
    });
    settle(&mut rt, 1);
    rt.click("connect-submit");
    settle(&mut rt, 2);
    assert_eq!(tries(&drain(&mut rx)).len(), 1);
    deliver(&mut rt, switch_ended("lan"));
    connected_to(&mut rt, SERVER_B, "tok-b");
    assert_switch_ended(&mut rt, &mut rx, "Connect try that answered");
}

#[inline(never)]
fn x194_kept_local_start_stops_the_switch() {
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = switching_on(st);
    rt.click("connect-start-local");
    settle(&mut rt, 3);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    assert!(rt.state.local_start_try);
    deliver(&mut rt, switch_ended("lan"));
    settle(&mut rt, 2);
    assert!(
        rt.state.local_start_try && has_text(&rt, "Starting the local Pi Pocket server"),
        "X-194: the local start of the dialog goes on: {:?}",
        texts(&rt)
    );
    assert_still_on_a(&rt, "X-194 while the local server starts");
    connected_to(&mut rt, LOCAL, "tok-local");
    assert_switch_ended(&mut rt, &mut rx, "local start that answered");
}

#[inline(never)]
fn x194_local_start_with_no_connection_stops_the_switch() {
    let (st, mut rx) = on_server_a_offline();
    let mut rt = switching_on(st);
    rt.click("connect-start-local");
    settle(&mut rt, 3);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    deliver(&mut rt, switch_ended("lan"));
    connected_to(&mut rt, LOCAL, "tok-local");
    assert_switch_ended(&mut rt, &mut rx, "local start with no working connection");
}

/// X-194, the window half: for each choice that stops an access switch, the worker's
/// `AccessSwitchEnded` ends "Switching…" (also while the window drops the old server's events
/// after a Connect), and the chips work again.
#[test]
fn connfix5_x194_cancelled_switch_clears_switching_in_the_window() {
    x194_connect_stops_the_switch();
    x194_connect_try_stops_the_switch();
    x194_kept_local_start_stops_the_switch();
    x194_local_start_with_no_connection_stops_the_switch();
}

// ── T-68 (X-162) ─────────────────────────────────────────────────────────────────────────────
//
// X-162: a worker command notice carries the origin of the server it ran on, so a notice that
// arrives while A reconnects during a Connect try is cleared on the switch to B, and a late
// notice of A arriving after the switch is dropped.

/// Runs a real worker command (`SetGoal`) against a loopback mock server A and returns
/// `(server_a_url, notice_event)` emitted by the worker.
fn x162_worker_notice_from_server_a() -> (String, BackendEvent) {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::PocketClient;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server A");
        let addr = listener.local_addr().expect("mock addr");
        let url_a = format!("http://{addr}");
        let server_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let body = "{}";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let client = PocketClient::new(&url_a, "tok-a").expect("client A");
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| {
                events.lock().unwrap().push(ev);
            })
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        crate::worker::dispatch::execute_command(
            client,
            Some("conn-a".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            BackendCommand::SetGoal {
                id: 7,
                command: "cargo test".into(),
                request_id: None,
            },
            &emit,
            &emit_srv,
        )
        .await;
        server_task.abort();

        let captured = events.lock().unwrap();
        let notice_ev = captured
            .iter()
            .find(|ev| matches!(ev, BackendEvent::Server(ServerEvent::Notice(_))))
            .expect("worker command must emit a Notice")
            .clone();
        (url_a, notice_ev)
    })
}

/// Scenario 1 (X-162): while A reconnects during a Connect try to B, an in-flight command notice
/// of A arrives. It is NOT promoted to a connection notice, so the switch to B clears it.
#[inline(never)]
fn x162_reconnecting_notice_of_a_is_cleared_on_switch_to_b(url_a: &str, notice_a: BackendEvent) {
    let (tx, mut rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.take_backend_event(server(ServerEvent::Connected { url: url_a.into() }));
    st.take_backend_event(hello("alice"));
    let mut rt = view_runtime(st, (1280.0, 800.0));

    // User tries to connect to server B while A works (SF-01: A stays until B answers).
    submit_in_dialog(&mut rt, SERVER_B);
    assert!(sent_try(&mut rx, SERVER_B));
    assert!(rt.state.app.connect_keeps_current);

    // Server A's stream drops while B's probe is in flight.
    deliver(
        &mut rt,
        server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: "stream closed by server".into(),
        }),
    );
    settle(&mut rt, 1);
    assert!(!rt.state.app.connection.is_connected());

    // In-flight command on A finishes and delivers its worker notice while A is Reconnecting.
    deliver(&mut rt, notice_a);
    settle(&mut rt, 2);
    assert!(
        rt.state
            .app
            .notices
            .iter()
            .any(|n| n.message.contains("cargo test") && !n.connection),
        "X-162: notice of A while A reconnects must stay server-scoped, not a connection notice: {:?}",
        rt.state.app.notices
    );

    // Server B answers: the window switches to B and drops A's notices.
    deliver(&mut rt, started(SERVER_B, "tok-b"));
    deliver(&mut rt, server(ServerEvent::Connected { url: SERVER_B.into() }));
    deliver(&mut rt, hello("bob"));
    settle(&mut rt, 3);

    let left: Vec<&str> = rt
        .state
        .app
        .notices
        .iter()
        .map(|n| n.message.as_str())
        .collect();
    assert!(
        left.is_empty(),
        "X-162: late notice of server A survived the switch to B: {left:?}"
    );
    assert!(
        !has_text(&rt, "cargo test"),
        "X-162: late notice of server A still rendered after switch to B: {:?}",
        texts(&rt)
    );
}

/// Scenario 2 (X-162): after the window switches to B (while B is Connecting and after B is
/// Connected), a late tagged notice of A is dropped immediately; an untagged connection notice
/// still survives the switch (SC-01).
#[inline(never)]
fn x162_late_notice_of_a_after_switch_to_b_is_dropped(url_a: &str, notice_a: BackendEvent) {
    let (tx, _rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.take_backend_event(server(ServerEvent::Connected { url: url_a.into() }));
    st.take_backend_event(hello("alice"));

    // Switch to B begins (`Connecting` to B).
    st.try_connect(SERVER_B.into(), "tok-b".into());
    st.take_backend_event(started(SERVER_B, "tok-b"));
    assert!(!st.app.connection.is_connected());

    // Late notice of A arrives while B is still Connecting: must be dropped, not saved as a
    // connection notice.
    st.take_backend_event(notice_a.clone());
    assert!(
        st.app.notices.is_empty(),
        "X-162: late notice of A while Connecting to B must be dropped: {:?}",
        st.app.notices
    );

    // A genuine connection notice (no server origin) while Connecting to B still survives.
    st.take_backend_event(notice(
        "Pi Pocket server did not start in time; retrying",
        None,
    ));
    st.take_backend_event(server(ServerEvent::Connected { url: SERVER_B.into() }));
    st.take_backend_event(hello("bob"));

    // Late notice of A arriving after B is Connected is also dropped.
    st.take_backend_event(notice_a);

    let left: Vec<&str> = st.app.notices.iter().map(|n| n.message.as_str()).collect();
    assert_eq!(
        left,
        vec!["Pi Pocket server did not start in time; retrying"],
        "X-162: only the connection notice should remain on B"
    );
}

#[test]
fn t68_x162_late_notice_of_old_server_is_dropped_after_switch() {
    let (url_a, notice_a) = x162_worker_notice_from_server_a();
    x162_reconnecting_notice_of_a_is_cleared_on_switch_to_b(&url_a, notice_a.clone());
    x162_late_notice_of_a_after_switch_to_b_is_dropped(&url_a, notice_a);
}

// ── CONN-FIX-6 (X-206, X-207) ────────────────────────────────────────────────────────────────
//
// X-206: the newest choice wins. A local start of the person stops an access switch that runs,
// kept or not, before it starts: only one task starts a server in the data folder, and the
// switch's ending event (X-194) ends "Switching…" at once. The worker half runs the worker's
// own `begin_local_start` (`worker/spawn/connfix6_probe.rs`).
//
// X-207: a server process that a stale start left (`set_aside`) keeps its address. A typed
// Connect to that address is a connection to the managed server, so an access switch takes the
// present restart, not the kept flow that stops the server under the connection first.

use crate::worker::connfix6_probe::local_start_during_switch;
#[cfg(unix)]
use crate::worker::connfix6_probe::switch_after_typed_connect;

/// X-206, the worker half: for each kind of switch and of local start, the switch stops at the
/// local start and says so once; only the local start starts a server.
#[test]
fn connfix6_x206_local_start_stops_running_switch() {
    for (switch_keeps, keep) in [(true, true), (true, false), (false, false), (false, true)] {
        let label = format!("switch keeps {switch_keeps}, local start keeps {keep}");
        let worker = local_start_during_switch(switch_keeps, keep);
        assert_eq!(worker.spawns, 1, "X-206 ({label}): only 1 server start runs to its end");
        assert!(!worker.switch_runs, "X-206 ({label}): the switch stopped");
        assert!(
            matches!(
                &worker.switch_ended,
                Some(BackendEvent::AccessSwitchEnded { mode, message })
                    if mode == "lan" && message.contains("another server was chosen")
            ),
            "X-206 ({label}): the window learns that the switch ended: {:?}",
            worker.switch_ended
        );
        assert_eq!(
            worker.leave_tasks, !keep,
            "X-161 ({label}): a working connection keeps its tasks until the local server answers"
        );
    }
}

/// X-206, the window half: on A, with a kept access switch, the person starts the local server.
/// The worker's ending event clears "Switching…" at once; the local start of the dialog goes on,
/// and A stays until the local server answers.
#[test]
fn connfix6_x206_switching_ends_when_local_start_wins() {
    let worker = local_start_during_switch(true, true);
    let ended = worker
        .switch_ended
        .expect("X-206: the local start stops the kept switch and sends its ending event");
    let (st, mut rx) = on_server_a_with_a_session();
    let mut rt = switching_on(st);
    rt.click("connect-start-local");
    settle(&mut rt, 3);
    assert_eq!(local_starts(&drain(&mut rx)), 1);
    deliver(&mut rt, ended);
    settle(&mut rt, 2);
    assert!(
        !rt.state.access_switching,
        "X-206: \"Switching…\" ends while the local server starts"
    );
    assert!(!has_text(&rt, "Switching…"), "X-206: {:?}", texts(&rt));
    assert!(
        rt.state.local_start_try && has_text(&rt, "Starting the local Pi Pocket server"),
        "X-206: the local start of the dialog goes on: {:?}",
        texts(&rt)
    );
    assert_still_on_a(&rt, "X-206 while the local server starts");
    connected_to(&mut rt, LOCAL, "tok-local");
    assert_switch_ended(&mut rt, &mut rx, "X-206 local start that won");
}

/// X-207: a typed Connect to the address of a set-aside server process is a connection to the
/// managed server: the access switch does not keep it while it stops that server first. A typed
/// Connect to another server keeps the X-193 rule.
#[cfg(unix)]
#[test]
fn connfix6_x207_typed_connect_to_set_aside_server_is_kept() {
    let to_it = switch_after_typed_connect(LOCAL, "http://127.0.0.1:8787/");
    assert!(to_it.kept_process, "TR-18: the stale server process is kept");
    assert!(
        !to_it.keeps_connection,
        "X-207: the connection is to the set-aside server; the switch must not stop it under a \
         kept connection"
    );
    let to_b = switch_after_typed_connect(LOCAL, SERVER_B);
    assert!(to_b.kept_process);
    assert!(
        to_b.keeps_connection,
        "X-193: a connection to another server stays while the set-aside server restarts"
    );
}

// ── CONN-FIX-7b ──────────────────────────────────────────────────────────────────────────────
//
// The quit asks the worker to stop every server process tree that this app started, and waits
// for its signal, bounded (`worker/spawn/connfix7b_tests.rs` tests the stop itself).

#[test]
fn connfix7b_quit_asks_the_worker_to_stop_its_servers() {
    let (mut st, mut rx) = on_server_a_with_a_session();
    drain(&mut rx);
    let done = st.stop_servers_for_quit();
    let cmds = drain(&mut rx);
    let asked: Vec<_> = cmds
        .iter()
        .filter(|c| format!("{c:?}").starts_with("StopServersForQuit"))
        .collect();
    assert_eq!(asked.len(), 1, "CONN-FIX-7b: the quit asks the worker once: {cmds:?}");
    assert!(done.is_some(), "the quit waits for the worker's signal");

    // A demo run has no worker: the quit asks nothing and waits for nothing.
    let (tx, mut demo_rx) = unbounded_channel();
    let mut demo = DesktopState::new_with_demo(Some(tx), None, true);
    assert!(demo.stop_servers_for_quit().is_none());
    assert!(drain(&mut demo_rx).is_empty());
}
