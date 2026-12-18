//! CONN-FIX-10 (SL-01): a close of the Connect dialog stops an access switch that the person
//! started in that dialog while a connection works. The worker gets `CancelConnect`, stops the
//! switch and its server (X-225, CONN-FIX-8), and the window shows why. The window never leaves
//! the working server afterwards.
//!
//! The worker answer in these tests comes from the worker's own stop code
//! ([`crate::worker::cancel_connect_during_switch`]), not from a copy of its text.

use pp_protocol::ServerEvent;
use pp_protocol::types::ACCESS_MODES;
use pp_state::{ActiveModal, ConnectionStatus};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::{DesktopState, Overlay};
use crate::worker::{BackendCommand, BackendEvent, cancel_connect_during_switch};

const SERVER_A: &str = "http://127.0.0.1:4001";
const LOCAL: &str = "http://127.0.0.1:8787";
const CONNECT_CLOSE: &str = "modal-close-Connect to Pi Pocket Server";

fn view_runtime(st: DesktopState) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, (900.0, 700.0), Env::new(true, 1.0));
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

fn has_notice(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.state.app.notices.iter().any(|n| n.message.contains(needle))
}

fn deliver(rt: &mut Runtime<DesktopState>, ev: BackendEvent) {
    rt.update(move |s, _tx| s.take_backend_event(ev));
}

/// One `poll` of the window: the place where it sees that the dialog closed.
fn poll(rt: &mut Runtime<DesktopState>) {
    rt.update(|s, _tx| {
        s.drain_events();
    });
    settle(rt, 2);
}

fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn cancels(cmds: &[BackendCommand]) -> usize {
    cmds.iter()
        .filter(|c| matches!(c, BackendCommand::CancelConnect))
        .count()
}

fn access_switches(cmds: &[BackendCommand]) -> Vec<String> {
    cmds.iter()
        .filter_map(|cmd| match cmd {
            BackendCommand::SwitchAccessMode { mode } => Some(mode.clone()),
            _ => None,
        })
        .collect()
}

fn hello(user: &str) -> BackendEvent {
    BackendEvent::Server(ServerEvent::Hello(Box::new(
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

/// A live window with a worker channel, connected to server A as `alice`, session 7 open.
fn on_server_a() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: SERVER_A.into(),
    }));
    st.take_backend_event(hello("alice"));
    st.take_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        pp_protocol::SessionListItem {
            id: 7,
            title: Some("Polish audit on server A".into()),
            updated_at: 1_765_970_000_000,
            ..Default::default()
        },
    ])));
    st.app.active_session = Some(7);
    (st, rx)
}

/// Server A after its stream dropped: no connection works.
fn on_server_a_offline() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (mut st, rx) = on_server_a();
    st.take_backend_event(BackendEvent::Server(ServerEvent::Reconnecting {
        attempt: 1,
        reason: "stream closed by server".into(),
    }));
    (st, rx)
}

/// A window that never connected (first start, no `PI_POCKET_URL`).
fn never_connected() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    (DesktopState::new_with_demo(Some(tx), None, false), rx)
}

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
    assert!(app.sessions.iter().any(|s| s.id == 7), "{label}: A's sessions stay");
    assert_eq!(app.active_session, Some(7), "{label}: the open session stays");
    assert_eq!(app.connection_id.as_deref(), Some("conn-alice"), "{label}");
}

fn open_connect(rt: &mut Runtime<DesktopState>) {
    if rt.state.app.active_modal != Some(ActiveModal::Connect) {
        rt.update(|s, _tx| s.run_named_action("connect"));
        settle(rt, 2);
    }
    assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
}

/// Opens the Connect dialog and presses the access chip of `mode`: the switch starts.
fn start_switch_in_connect(
    rt: &mut Runtime<DesktopState>,
    rx: &mut UnboundedReceiver<BackendCommand>,
    mode: &str,
) {
    open_connect(rt);
    drain(rx);
    rt.click(&format!("connect-access-mode-{mode}"));
    settle(rt, 3);
    assert_eq!(access_switches(&drain(rx)), vec![mode.to_string()], "{mode}");
    assert!(rt.state.access_switching, "{mode}: the switch runs");
    assert!(has_text(rt, "Switching…"), "{mode}: {:?}", texts(rt));
}

#[derive(Clone, Copy, Debug)]
enum Close {
    Function,
    Escape,
    CloseButton,
}

fn close_connect(rt: &mut Runtime<DesktopState>, how: Close) {
    match how {
        Close::Function => rt.update(|s, _tx| crate::ui::overlays::close_active_modal(s)),
        Close::Escape => {
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
        }
        Close::CloseButton => rt.click(CONNECT_CLOSE),
    }
    settle(rt, 2);
    assert_eq!(rt.state.app.active_modal, None, "{how:?}: the dialog closed");
}

/// The window half and the worker half of a stop by a close, for a kept switch to `mode`:
/// one `CancelConnect`, the worker's notice, "Switching…" ends, A stays, and nothing of the
/// switch acts later.
fn assert_close_stops_kept_switch(
    rt: &mut Runtime<DesktopState>,
    rx: &mut UnboundedReceiver<BackendCommand>,
    mode: &str,
    label: &str,
) {
    poll(rt);
    let cmds = drain(rx);
    assert_eq!(
        cancels(&cmds),
        1,
        "SL-01 {label}: a close of the dialog tells the worker to stop the switch: {cmds:?}"
    );
    assert!(access_switches(&cmds).is_empty(), "{label}: {cmds:?}");

    let (answer, late_acts) = cancel_connect_during_switch(mode, true);
    let answer = answer.expect("the worker stops a kept switch and says so");
    assert!(!late_acts, "{label}: a late outcome of the stopped switch never acts (X-225)");
    deliver(rt, answer);
    settle(rt, 2);
    let label_text = pp_protocol::access_mode_label(mode);
    let stopped =
        format!("The switch to {label_text} access stopped. The current server stays connected.");
    assert!(
        has_notice(rt, &stopped),
        "{label}: the notice says the switch stopped: {:?}",
        rt.state.app.notices.iter().map(|n| &n.message).collect::<Vec<_>>()
    );
    assert!(!rt.state.access_switching, "{label}: \"Switching…\" ends");
    assert_still_on_a(rt, label);

    // Later polls send nothing more, and the server of A reconnecting changes nothing.
    poll(rt);
    deliver(rt, BackendEvent::Server(ServerEvent::Connected { url: SERVER_A.into() }));
    settle(rt, 2);
    poll(rt);
    assert!(drain(rx).is_empty(), "{label}: one stop only");
    assert_still_on_a(rt, &format!("{label}, later"));

    open_connect(rt);
    assert!(!has_text(rt, "Switching…"), "{label}: {:?}", texts(rt));
}

#[inline(never)]
fn close_stops_kept_switch(mode: &str, how: Close) {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    if mode == "local" {
        // The chip of the mode that runs does nothing: start from another mode.
        rt.update(|s, _tx| s.access_mode = "lan".into());
        settle(&mut rt, 1);
    }
    start_switch_in_connect(&mut rt, &mut rx, mode);
    close_connect(&mut rt, how);
    assert_close_stops_kept_switch(&mut rt, &mut rx, mode, &format!("{mode} by {how:?}"));
}

/// SL-01: on server A, the person presses LAN in the Connect dialog and closes the dialog at
/// once. The switch stops in the worker, the notice shows, "Switching…" ends, and the window
/// stays on A: a late outcome of the switch never acts.
#[test]
fn connfix10_sl01_close_during_access_switch_stops_it() {
    close_stops_kept_switch("lan", Close::Function);
}

/// SL-01: the Escape key and the × button of the dialog both stop the switch.
#[test]
fn connfix10_sl01_escape_and_close_button_both_stop_it() {
    close_stops_kept_switch("lan", Close::Escape);
    close_stops_kept_switch("lan", Close::CloseButton);
}

/// A2: every access mode of the chips stops the same way.
#[test]
fn connfix10_sl01_every_access_mode_stops_on_close() {
    for &(mode, _, _) in ACCESS_MODES {
        close_stops_kept_switch(mode, Close::CloseButton);
    }
}

// ── A5: every end of a switch ends "Switching…" and the close watch ────────────────────────────

fn switched(mode: &str) -> BackendEvent {
    BackendEvent::AccessModeSwitched {
        mode: mode.into(),
        url: Some(LOCAL.into()),
        message: "Server access switched to LAN".into(),
    }
}

fn failed(mode: &str) -> BackendEvent {
    BackendEvent::AccessModeError {
        mode: mode.into(),
        message: "Failed to start Pi Pocket server in LAN mode. The current server stays connected."
            .into(),
        external_command: None,
    }
}

fn ended(mode: &str) -> BackendEvent {
    BackendEvent::AccessSwitchEnded {
        mode: mode.into(),
        message: "The switch to LAN access stopped because another server was chosen.".into(),
    }
}

/// The switch ends with `end` while the dialog is open. "Switching…" ends; a close later stops
/// nothing (no `CancelConnect` that could end a later try or local start).
#[inline(never)]
fn end_then_close(end: BackendEvent, label: &str) {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    deliver(&mut rt, end);
    settle(&mut rt, 2);
    assert!(!rt.state.access_switching, "A5 {label}: the switch ended");
    assert!(!has_text(&rt, "Switching…"), "A5 {label}: {:?}", texts(&rt));
    close_connect(&mut rt, Close::CloseButton);
    poll(&mut rt);
    assert_eq!(
        cancels(&drain(&mut rx)),
        0,
        "A5 {label}: a switch that ended is not stopped again"
    );
}

/// A5: the end of the close itself: "Switching…" ends with the worker's answer, and a later
/// switch in the dialog works again.
#[inline(never)]
fn close_then_switch_again() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    close_connect(&mut rt, Close::Escape);
    assert_close_stops_kept_switch(&mut rt, &mut rx, "lan", "A5 close");
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    deliver(&mut rt, switched("lan"));
    settle(&mut rt, 2);
    assert!(!rt.state.access_switching);
    close_connect(&mut rt, Close::CloseButton);
    poll(&mut rt);
    assert_eq!(cancels(&drain(&mut rx)), 0, "A5: the ended second switch is not stopped");
}

#[test]
fn connfix10_a5_every_end_of_a_switch_clears_switching() {
    end_then_close(switched("lan"), "switched");
    end_then_close(failed("lan"), "failed");
    end_then_close(ended("lan"), "another server chosen");
    close_then_switch_again();
}

// ── A4: no working connection; the People sheet; the managed server itself ──────────────────

/// With no working connection, the worker keeps no connection for the switch: a close changes
/// nothing, the switch goes on and ends with its own event.
#[inline(never)]
fn no_working_connection_close(st: DesktopState, mut rx: UnboundedReceiver<BackendCommand>, label: &str) {
    let mut rt = view_runtime(st);
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    close_connect(&mut rt, Close::CloseButton);
    poll(&mut rt);
    assert_eq!(cancels(&drain(&mut rx)), 0, "A4 {label}: the close stops nothing");
    assert!(rt.state.access_switching, "A4 {label}: the switch goes on");
    assert!(!has_notice(&rt, "stopped"), "A4 {label}");
    deliver(&mut rt, switched("lan"));
    settle(&mut rt, 2);
    assert!(!rt.state.access_switching, "A4 {label}: the switch ends with its own event");
}

#[test]
fn connfix10_a4_first_connect_close_keeps_old_behaviour() {
    let (st, rx) = never_connected();
    no_working_connection_close(st, rx, "never connected");
    let (st, rx) = on_server_a_offline();
    no_working_connection_close(st, rx, "A dropped");
}

/// Planner decision: a close of the Invite sheet does not stop a switch that the person started
/// there. The switch ends with its own notice.
#[test]
fn connfix10_a2_invite_sheet_close_does_not_stop_the_switch() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    rt.update(|s, _tx| s.open_overlay(Overlay::Invite));
    settle(&mut rt, 3);
    drain(&mut rx);
    rt.click("invite-access-mode-lan");
    settle(&mut rt, 3);
    assert_eq!(access_switches(&drain(&mut rx)), vec!["lan".to_string()]);
    assert!(rt.state.access_switching);
    rt.update(|s, _tx| s.overlay = None);
    settle(&mut rt, 2);
    poll(&mut rt);
    assert_eq!(cancels(&drain(&mut rx)), 0, "the Invite sheet close stops nothing");
    assert!(rt.state.access_switching, "the switch goes on");
    deliver(&mut rt, switched("lan"));
    settle(&mut rt, 2);
    assert!(!rt.state.access_switching);
    assert!(has_notice(&rt, "Server access switched to LAN"));
}

/// The "Invite / Phone QR" button of the Connect dialog opens the Invite sheet, which shows
/// the same switch: the switch goes on there, and a close of the sheet does not stop it.
#[test]
fn connfix10_a2_connect_to_invite_sheet_keeps_the_switch() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    rt.click("connect-open-invite-qr");
    settle(&mut rt, 3);
    assert_eq!(rt.state.overlay, Some(Overlay::Invite));
    assert_eq!(rt.state.app.active_modal, None);
    poll(&mut rt);
    assert_eq!(cancels(&drain(&mut rx)), 0, "the switch moves to the Invite sheet");
    assert!(rt.state.access_switching);
    assert!(has_text(&rt, "Switching…"), "{:?}", texts(&rt));
    rt.update(|s, _tx| s.overlay = None);
    settle(&mut rt, 2);
    poll(&mut rt);
    assert_eq!(cancels(&drain(&mut rx)), 0);
    assert!(rt.state.access_switching);
}

/// Point 3 of the brief: a switch that restarts the managed local server that the window is
/// connected to keeps no connection, so the worker cannot stop it. The window says nothing of
/// a stop: "Switching…" stays until the switch ends with its own event.
#[test]
fn connfix10_managed_server_switch_cannot_stop_and_says_nothing_of_a_stop() {
    let (st, mut rx) = on_server_a();
    let mut rt = view_runtime(st);
    start_switch_in_connect(&mut rt, &mut rx, "lan");
    close_connect(&mut rt, Close::CloseButton);
    poll(&mut rt);
    drain(&mut rx);
    let (answer, late_acts) = cancel_connect_during_switch("lan", false);
    assert!(answer.is_none(), "the worker sends nothing for a switch that it cannot stop");
    assert!(late_acts, "that switch goes on and acts");
    assert!(rt.state.access_switching, "\"Switching…\" stays while the switch runs");
    assert!(!has_notice(&rt, "stopped"), "no stop notice");
    open_connect(&mut rt);
    assert!(has_text(&rt, "Switching…"), "{:?}", texts(&rt));
    assert!(!has_text(&rt, "stopped"), "{:?}", texts(&rt));
    deliver(&mut rt, switched("lan"));
    settle(&mut rt, 2);
    assert!(!rt.state.access_switching);
    assert!(has_notice(&rt, "Server access switched to LAN"));
}
