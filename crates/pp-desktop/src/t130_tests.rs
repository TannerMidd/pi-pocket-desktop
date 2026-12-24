//! T-130: poll hygiene (X-277) — repeated events with no visible change do not ask for a frame.

use std::sync::{Arc, mpsc};

use pp_protocol::ServerEvent;
use pp_protocol::types::{
    BackgroundOutputResponse, BackgroundTaskItem, EmbedderNotifyEvent, HelloPayload,
    PresenceEvent, PresencePerson, SessionListItem, UserInfo,
};
use pp_state::ActiveModal;
use rune::{Env, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::DesktopState;
use crate::notify::{FakeNotifier, NotifyCenter};
use crate::worker::{BackendCommand, BackendEvent};

const ACTIVE_CONV: u64 = 1;
const HIDDEN_CONV: u64 = 2;
const CONNECTED: u64 = 1_800_000_000_000;

struct Rig {
    st: DesktopState,
    events: mpsc::Sender<BackendEvent>,
    _rx: UnboundedReceiver<BackendCommand>,
}

#[inline(never)]
fn rig() -> Rig {
    let (cmd_tx, cmd_rx) = unbounded_channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let st = DesktopState::new_with_demo(Some(cmd_tx), Some(ev_rx), false);
    Rig {
        st,
        events: ev_tx,
        _rx: cmd_rx,
    }
}

fn task_item(status: &str, code: Option<i32>, ended_at: Option<u64>) -> BackgroundTaskItem {
    BackgroundTaskItem {
        id: "attempt-1".into(),
        task_id: 1,
        command: "sleep 60".into(),
        cwd: "/tmp".into(),
        status: status.into(),
        code,
        started_at: 1_000,
        ended_at,
        ..Default::default()
    }
}

fn output_poll(
    conv_id: u64,
    task_id: u64,
    requested_from: Option<u64>,
    text: &str,
    to: u64,
    item: Option<BackgroundTaskItem>,
) -> BackendEvent {
    BackendEvent::BackgroundOutputPolled {
        conv_id,
        task_id,
        attempt_id: "attempt-1".into(),
        requested_from,
        output: BackgroundOutputResponse {
            text: text.into(),
            from: requested_from.unwrap_or(0),
            to,
            skipped: 0,
            item,
        },
    }
}

fn person(id: &str, name: &str, typing: Option<&str>, away: Option<bool>) -> PresencePerson {
    PresencePerson {
        id: id.into(),
        name: name.into(),
        role: "owner".into(),
        tabs: 1,
        typing: typing.map(str::to_string),
        away,
    }
}

fn presence(conversation_id: u64, people: Vec<PresencePerson>) -> BackendEvent {
    BackendEvent::Server(ServerEvent::Presence(PresenceEvent {
        conversation_id,
        people,
    }))
}

fn session_path(cid: u64) -> String {
    ["", "s", &cid.to_string()].join("/")
}

fn session_item(id: u64, title: &str, ended_at: u64) -> SessionListItem {
    SessionListItem {
        id,
        title: Some(title.into()),
        cwd: "/work/app".into(),
        created_at: CONNECTED - 600_000,
        updated_at: ended_at,
        ended_at: Some(ended_at),
        ..SessionListItem::default()
    }
}

fn done_notify(cid: u64, title: &str) -> BackendEvent {
    BackendEvent::Server(ServerEvent::Notify(EmbedderNotifyEvent {
        title: format!("Pi finished · {title}"),
        body: "Reviewed the change.".into(),
        url: session_path(cid),
        tag: format!("done-{cid}"),
        urgency: "normal".into(),
        approval: None,
    }))
}

#[inline(never)]
fn connected_rig() -> Rig {
    let mut r = rig();
    r.st.app.notify_prefs.in_app_completions = true;
    let fake = Arc::new(FakeNotifier::new());
    r.st.notify = NotifyCenter::new(fake);
    r.st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    r.st.take_backend_event(BackendEvent::Server(ServerEvent::Hello(Box::new(
        HelloPayload {
            connection: "conn-1".into(),
            user: UserInfo {
                id: "alice".into(),
                name: "Alice".into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server: serde_json::from_value(json!({ "now": CONNECTED, "collab": 2 }))
                .expect("server meta"),
            folder_favorites: Vec::new(),
            themes: Vec::new(),
            workspaces: None,
        },
    ))));
    let mut archived = session_item(4, "Legacy", CONNECTED + 1_000);
    archived.archived = Some(true);
    r.st.take_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(ACTIVE_CONV, "Shown", CONNECTED + 500),
        session_item(3, "Old work", CONNECTED - 3_600_000),
        archived,
        session_item(5, "Deploy", CONNECTED + 2_000),
    ])));
    r.st.app.active_session = Some(ACTIVE_CONV);
    r.st.app.rooms.entry(ACTIVE_CONV).or_default().header.id = ACTIVE_CONV;
    r.st.set_window_focused(false);
    r
}

#[inline(never)]
fn check_same_output_poll_drain() {
    let mut r = rig();
    r.st.app.active_session = Some(ACTIVE_CONV);
    let room = r.st.app.rooms.entry(ACTIVE_CONV).or_default();
    room.header.id = ACTIVE_CONV;
    room.background = vec![task_item("running", None, None)];
    room.selected_bg_task = Some(1);
    r.st.background_ui.conv_id = Some(ACTIVE_CONV);
    r.st.background_ui.tail_task_id = Some(1);
    r.st.background_ui.tail_loading = true;
    r.st.background_ui.tail_inflight = true;

    r.events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            None,
            "line 1\n",
            7,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(r.st.drain_events(), "initial output load is a visible change");
    assert!(!r.st.background_ui.tail_loading);
    assert!(!r.st.background_ui.tail_inflight);
    assert_eq!(
        r.st.app.rooms[&ACTIVE_CONV].selected_bg_output.as_deref(),
        Some("line 1\n")
    );

    // 1 s quiet poll: job printed nothing new and status did not change.
    r.st.background_ui.tail_inflight = true;
    r.events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            Some(7),
            "",
            7,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "empty 1 s output poll with unchanged task must not count as a poll change"
    );
    assert!(
        !r.st.background_ui.tail_inflight,
        "quiet poll still clears tail_inflight so polling can continue"
    );

    // New output arrives: must report a change and append text.
    r.st.background_ui.tail_inflight = true;
    r.events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            Some(7),
            "line 2\n",
            14,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(r.st.drain_events(), "new output text is a visible change");
    assert_eq!(
        r.st.app.rooms[&ACTIVE_CONV].selected_bg_output.as_deref(),
        Some("line 1\nline 2\n")
    );

    // Another quiet poll: no change.
    r.st.background_ui.tail_inflight = true;
    r.events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            Some(14),
            "",
            14,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "second quiet poll after output must not count as a poll change"
    );

    // Task finishes with no extra text: status change IS a visible change.
    r.st.background_ui.tail_inflight = true;
    r.events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            Some(14),
            "",
            14,
            Some(task_item("exited", Some(0), Some(2_000))),
        ))
        .unwrap();
    assert!(
        r.st.drain_events(),
        "task status transition (running -> exited) is a visible change"
    );
    assert!(r.st.background_ui.tail_ended);
    assert_eq!(r.st.app.rooms[&ACTIVE_CONV].background[0].status, "exited");

    // Stale output for another task is ignored and reports no change.
    r.events
        .send(output_poll(ACTIVE_CONV, 99, Some(0), "late\n", 5, None))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "output for an unselected task must not count as a poll change"
    );
}

#[inline(never)]
fn check_same_output_poll_runtime() {
    let mut r = rig();
    r.st.app.active_session = Some(ACTIVE_CONV);
    r.st.app.active_modal = Some(ActiveModal::Background);
    let room = r.st.app.rooms.entry(ACTIVE_CONV).or_default();
    room.header.id = ACTIVE_CONV;
    room.background = vec![task_item("running", None, None)];
    room.selected_bg_task = Some(1);
    let events = r.events.clone();
    let mut rt = Runtime::new(
        r.st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    let poll = |rt: &mut Runtime<DesktopState>, now: f64| {
        let mut changed = false;
        rt.update(|s, tx| changed = crate::poll(s, now, tx));
        rt.frame(now);
        changed
    };
    for step in 0..4 {
        poll(&mut rt, f64::from(step) * 0.25);
    }

    events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            None,
            "boot\n",
            5,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(poll(&mut rt, 1.0), "first output poll changes visible output");

    // Next 1 s tick fires PollBackgroundOutput, worker answers with no new bytes.
    assert!(!poll(&mut rt, 2.0), "scheduling the 1 s poll is not a frame change");
    events
        .send(output_poll(
            ACTIVE_CONV,
            1,
            Some(5),
            "",
            5,
            Some(task_item("running", None, None)),
        ))
        .unwrap();
    assert!(
        !poll(&mut rt, 2.1),
        "quiet 1 s BackgroundOutputPolled must not ask Rune for a frame"
    );
}

#[test]
fn t130_x277_same_output_poll_is_no_change() {
    check_same_output_poll_drain();
    check_same_output_poll_runtime();
}

#[inline(never)]
fn check_presence_drain() {
    let mut r = rig();
    r.st.app.active_session = Some(ACTIVE_CONV);
    r.st.app.rooms.entry(ACTIVE_CONV).or_default().header.id = ACTIVE_CONV;

    // Presence for a session that is not shown still updates state, but does not request a frame.
    r.events
        .send(presence(
            HIDDEN_CONV,
            vec![person("bob", "Bob", None, Some(false))],
        ))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "presence for a hidden session must not count as a poll change"
    );
    assert_eq!(
        r.st.app.rooms[&HIDDEN_CONV].presence.len(),
        1,
        "hidden session presence is still stored for when the user switches to it"
    );

    // Presence for the shown session with new people IS a visible change.
    r.events
        .send(presence(
            ACTIVE_CONV,
            vec![person("alice", "Alice", None, Some(false))],
        ))
        .unwrap();
    assert!(
        r.st.drain_events(),
        "presence change on the shown session must count as a poll change"
    );
    assert_eq!(r.st.app.rooms[&ACTIVE_CONV].presence.len(), 1);

    // Same presence again on the shown session is no visible change.
    r.events
        .send(presence(
            ACTIVE_CONV,
            vec![person("alice", "Alice", None, Some(false))],
        ))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "identical presence again on the shown session must not count as a poll change"
    );

    // Typing / away change on the shown session IS a visible change.
    r.events
        .send(presence(
            ACTIVE_CONV,
            vec![person("alice", "Alice", Some("chat"), Some(false))],
        ))
        .unwrap();
    assert!(
        r.st.drain_events(),
        "typing status change on the shown session must count as a poll change"
    );
}

#[inline(never)]
fn check_presence_runtime() {
    let mut r = rig();
    r.st.app.active_session = Some(ACTIVE_CONV);
    r.st.app.rooms.entry(ACTIVE_CONV).or_default().header.id = ACTIVE_CONV;
    let events = r.events.clone();
    let mut rt = Runtime::new(
        r.st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    let poll = |rt: &mut Runtime<DesktopState>, now: f64| {
        let mut changed = false;
        rt.update(|s, tx| changed = crate::poll(s, now, tx));
        rt.frame(now);
        changed
    };
    for step in 0..4 {
        poll(&mut rt, f64::from(step) * 0.5);
    }

    events
        .send(presence(
            HIDDEN_CONV,
            vec![person("bob", "Bob", None, Some(false))],
        ))
        .unwrap();
    assert!(
        !poll(&mut rt, 3.0),
        "presence for a hidden session must not make poll return true"
    );
}

#[test]
fn t130_x277_presence_of_hidden_session_is_no_change() {
    check_presence_drain();
    check_presence_runtime();
}

#[inline(never)]
fn check_notify_drain() {
    let mut r = connected_rig();

    // Stale notification for a hidden session (ended before connect): dropped, no frame change.
    r.events.send(done_notify(3, "Old work")).unwrap();
    assert!(
        !r.st.drain_events(),
        "stale notify for a hidden session must not count as a poll change"
    );
    assert!(r.st.app.notices.is_empty());

    // Archived hidden session notification: dropped, no frame change.
    r.events.send(done_notify(4, "Legacy")).unwrap();
    assert!(
        !r.st.drain_events(),
        "archived hidden session notify must not count as a poll change"
    );
    assert!(r.st.app.notices.is_empty());

    // Empty non-postable notification (blank title and body): adds no notice, no frame change.
    r.events
        .send(BackendEvent::Server(ServerEvent::Notify(EmbedderNotifyEvent {
            title: "   ".into(),
            body: "".into(),
            url: session_path(HIDDEN_CONV),
            tag: format!("chat-{HIDDEN_CONV}"),
            urgency: "normal".into(),
            approval: None,
        })))
        .unwrap();
    assert!(
        !r.st.drain_events(),
        "empty notify that pushes no notice must not count as a poll change"
    );
    assert!(r.st.app.notices.is_empty());

    // Live notification for a hidden session: pushes a visible toast notice, MUST return true.
    r.events.send(done_notify(5, "Deploy")).unwrap();
    assert!(
        r.st.drain_events(),
        "live notify that adds a toast notice must count as a poll change"
    );
    assert_eq!(r.st.app.notices.len(), 1);
}

#[inline(never)]
fn check_notify_runtime() {
    let r = connected_rig();
    let events = r.events.clone();
    let mut rt = Runtime::new(
        r.st,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    let poll = |rt: &mut Runtime<DesktopState>, now: f64| {
        let mut changed = false;
        rt.update(|s, tx| changed = crate::poll(s, now, tx));
        rt.frame(now);
        changed
    };
    for step in 0..4 {
        poll(&mut rt, f64::from(step) * 0.5);
    }

    events.send(done_notify(3, "Old work")).unwrap();
    assert!(
        !poll(&mut rt, 3.0),
        "stale notify for a hidden session must not make poll return true"
    );
    events.send(done_notify(4, "Legacy")).unwrap();
    assert!(
        !poll(&mut rt, 3.5),
        "archived notify for a hidden session must not make poll return true"
    );
    events.send(done_notify(5, "Deploy")).unwrap();
    assert!(
        poll(&mut rt, 4.0),
        "live notify for a hidden session pushes a visible toast and makes poll return true"
    );
}

#[test]
fn t130_x277_notify_without_visible_change_is_no_change() {
    check_notify_drain();
    check_notify_runtime();
}
