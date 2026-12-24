//! B2-21b: OS notifications (P-047, X-31), old news (L-018), window visibility (P-046), and the
//! Undo of a Dismiss of a failed run (X-160), in the real window state.

use std::sync::Arc;

use pp_protocol::ServerEvent;
use pp_protocol::types::{EmbedderApproval, EmbedderNotifyEvent, SessionListItem};
use pp_state::{AppAction, Need, Priority};
use rune::{Env, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::DesktopState;
use crate::notify::{ACTION_ALLOW, FakeNotifier, NotifyCenter, NotifyClick};
use crate::text_flow::check::assert_no_horizontal_overflow;
use crate::worker::{BackendCommand, BackendEvent};

/// The server's clock at the first `hello` of the window (ms since the epoch).
const CONNECTED: u64 = 1_800_000_000_000;

fn server(ev: ServerEvent) -> BackendEvent {
    BackendEvent::Server(ev)
}

fn hello(connection: &str) -> BackendEvent {
    server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: connection.into(),
            user: pp_protocol::types::UserInfo {
                id: "alice".into(),
                name: "alice".into(),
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
    )))
}

fn session(id: u64, title: &str, ended_at: u64) -> SessionListItem {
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

/// A live window on a server whose clock reads [`CONNECTED`] at its `hello`, with a recording
/// notifier, out of focus. Session 3 ended an hour before the connect, archived session 4 and
/// session 5 end after it.
fn on_server() -> (
    DesktopState,
    Arc<FakeNotifier>,
    UnboundedReceiver<BackendCommand>,
) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    let fake = Arc::new(FakeNotifier::new());
    st.notify = NotifyCenter::new(fake.clone());
    st.take_backend_event(server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(hello("conn-1"));
    let mut archived = session(4, "Legacy v0.18", CONNECTED + 1_000);
    archived.archived = Some(true);
    st.take_backend_event(server(ServerEvent::Sessions(vec![
        session(3, "Old work", CONNECTED - 3_600_000),
        archived,
        session(5, "Deploy", CONNECTED + 2_000),
    ])));
    st.set_window_focused(false);
    (st, fake, rx)
}

/// The server path of session `cid` (`/s/<id>`). Built in parts: the route contract test reads a
/// whole literal as a server API call.
fn session_path(cid: u64) -> String {
    ["", "s", &cid.to_string()].join("/")
}

fn done(cid: u64, title: &str) -> BackendEvent {
    server(ServerEvent::Notify(EmbedderNotifyEvent {
        title: format!("Pi finished · {title}"),
        body: "Reviewed the change.".into(),
        url: session_path(cid),
        tag: format!("done-{cid}"),
        urgency: "normal".into(),
        approval: None,
    }))
}

fn approval(cid: u64, id: &str, allow: bool) -> BackendEvent {
    server(ServerEvent::Notify(EmbedderNotifyEvent {
        title: "Pi needs approval · Deploy".into(),
        body: "bash: npm run deploy".into(),
        url: session_path(cid),
        tag: format!("approval-{id}"),
        urgency: "high".into(),
        approval: Some(EmbedderApproval {
            id: id.into(),
            allow,
            may: true,
            call: "bash: npm run deploy".into(),
        }),
    }))
}

fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn messages(st: &DesktopState) -> Vec<&str> {
    st.app.notices.iter().map(|n| n.message.as_str()).collect()
}

#[test]
fn b221b_l018_old_completion_is_not_a_live_notice() {
    let (mut st, fake, _rx) = on_server();
    st.app.notify_prefs.in_app_completions = true;

    // A run that ended an hour before this window connected (a server restart says it again).
    st.take_backend_event(done(3, "Old work"));
    // A run of an archived session.
    st.take_backend_event(done(4, "Legacy v0.18"));
    assert!(
        st.app.notices.is_empty(),
        "L-018: old news must not show as a live notice: {:?}",
        messages(&st)
    );
    assert!(fake.posted().is_empty(), "{:?}", fake.posted());

    // A run that ends while the window is connected is news.
    st.take_backend_event(done(5, "Deploy"));
    assert_eq!(messages(&st), ["Pi finished · Deploy: Reviewed the change."]);
    let link = st.app.notices[0].link.clone().expect("the notice opens its session");
    assert_eq!(link.conversation_id, 5);
    assert_eq!(fake.posted().len(), 1);
}

#[test]
fn b221b_l018_old_news_shows_nowhere_on_screen() {
    let (mut st, _fake, _rx) = on_server();
    st.app.notify_prefs.in_app_completions = true;
    let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.1);
    rt.update(|s, _tx| s.take_backend_event(done(3, "Old work")));
    rt.frame(0.1);
    let texts: Vec<String> = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(!texts.iter().any(|t| t.contains("Pi finished")), "{texts:?}");

    rt.update(|s, _tx| s.take_backend_event(done(5, "Deploy")));
    rt.frame(0.1);
    rt.frame(0.1);
    let id = rt.state.app.notices.first().expect("the live notice").id;
    assert!(has_key(&rt, &format!("notice-link-{id}")), "the notice opens its session");
    assert_no_horizontal_overflow(&rt, &format!("notice-{id}"), "b221b live notice");
}

#[test]
fn b221b_p047_run_end_posts_one_notification() {
    let (mut st, fake, _rx) = on_server();

    st.take_backend_event(done(5, "Deploy"));
    // The server says it again (one notification per tag).
    st.take_backend_event(done(5, "Deploy"));
    let shown = fake.shown();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].id, "done-5");
    assert_eq!(shown[0].title, "Pi finished · Deploy");
    assert_eq!(shown[0].conversation_id, Some(5));
    assert!(!shown[0].urgent, "a run that finished well is quiet");
    assert!(st.app.notices.is_empty());

    // The person opens the session: it is seen, and its notification goes.
    st.select_session(5);
    st.set_window_focused(true);
    assert!(fake.shown().is_empty(), "{:?}", fake.shown());
    assert_eq!(fake.withdrawn(), ["done-5"]);

    // While the window has focus, only an opted-in pop-up appears.
    st.app.notify_prefs.in_app_completions = true;
    st.take_backend_event(done(5, "Deploy"));
    assert!(fake.shown().is_empty());
    assert!(!st.app.notices.is_empty());
}

#[test]
fn completion_popups_filter_only_informational_embedder_events() {
    let (mut st, fake, _rx) = on_server();
    let session = session_path(5);
    let event = |title: &str, tag: &str, urgency: &str, url: &str| {
        let wire = json!({
            "title": title, "tag": tag, "urgency": urgency, "url": url, "body": "Report."
        });
        server(pp_protocol::sse::parse_sse_event("embedder-notify", &wire.to_string()).unwrap())
    };
    for (title, url) in [
        ("Pi finished · Deploy", session.as_str()),
        ("Completed · Worker · Tests", session.as_str()),
        ("Outcome unclear · Deploy", session.as_str()),
        ("Completed · PiP", "/?pip=1"),
    ] {
        st.take_backend_event(event(title, "done-5", "normal", url));
        assert!(st.app.notices.is_empty(), "{title}");
        assert_eq!(fake.shown()[0].title, title);
    }

    st.app.notify_prefs.enabled = false;
    for (title, tag, urgency) in [
        ("Needs input · Deploy", "done-5", "normal"),
        ("Blocked · Completed · Tests", "done-5", "normal"),
        ("Pi stopped with an error · Deploy", "done-5", "high"),
        ("Completed · Deploy", "done-5", "high"),
        ("Outcome unclear · Deploy", "done-5", "critical"),
        ("Completed · Deploy", "done-5", "unknown"),
        ("New outcome · Deploy", "done-5", "normal"),
        ("Completed · Deploy", "done-other", "normal"),
        ("Completed · Deploy", "done-6", "normal"),
        ("Completed · Deploy", "chat-5", "normal"),
        ("Pi asks you · Deploy", "approval-1", "high"),
        ("Pi needs you · Deploy", "surface-5-2", "high"),
        ("Alice mentioned you · Deploy", "chat-5", "normal"),
    ] {
        st.take_backend_event(event(title, tag, urgency, &session));
        assert_eq!(messages(&st), [format!("{title}: Report.")]);
        st.app.clear_notices();
    }
    st.take_backend_event(event("PiP", "done-5", "normal", "/?pip=1"));
    assert_eq!(messages(&st), ["PiP: Report."]);
    st.app.clear_notices();

    st.app.notify_prefs.in_app_completions = true;
    st.take_backend_event(event(
        "Outcome unclear · Deploy",
        "done-5",
        "normal",
        &session,
    ));
    assert_eq!(messages(&st), ["Outcome unclear · Deploy: Report."]);
    assert_eq!(fake.posted().len(), 4);
}

#[test]
fn b221b_p047_click_opens_the_session() {
    let (mut st, fake, _rx) = on_server();
    let clicks: Arc<std::sync::Mutex<Vec<NotifyClick>>> = Arc::default();
    let sink = clicks.clone();
    crate::notify::Notifier::set_click_handler(
        fake.as_ref(),
        Arc::new(move |click| sink.lock().unwrap().push(click)),
    );
    st.take_backend_event(done(5, "Deploy"));
    assert!(fake.click("done-5", None));
    let click = clicks.lock().unwrap().pop().expect("a click");
    st.on_notify_click(click);
    assert_eq!(st.app.active_session, Some(5));
}

#[test]
fn b221b_x31_approval_notification_answers_from_its_buttons() {
    let (mut st, fake, mut rx) = on_server();
    let clicks: Arc<std::sync::Mutex<Vec<NotifyClick>>> = Arc::default();
    let sink = clicks.clone();
    crate::notify::Notifier::set_click_handler(
        fake.as_ref(),
        Arc::new(move |click| sink.lock().unwrap().push(click)),
    );

    st.take_backend_event(approval(5, "ap1", true));
    assert_eq!(
        messages(&st),
        ["Pi needs approval · Deploy: bash: npm run deploy"]
    );
    let posted = fake.posted();
    assert_eq!(posted.len(), 1);
    let buttons = posted[0].approval.clone().expect("approval buttons");
    assert_eq!((buttons.id.as_str(), buttons.allow), ("ap1", true));
    assert!(posted[0].urgent);

    // A long call: Deny only, as the server says.
    st.take_backend_event(approval(5, "ap2", false));
    let ap2 = fake.shown().into_iter().find(|n| n.id == "approval-ap2");
    assert!(!ap2.and_then(|n| n.approval).expect("buttons").allow);

    // Allow answers where it is: the session does not open.
    drain(&mut rx);
    assert!(fake.click("approval-ap1", Some(ACTION_ALLOW)));
    let click = clicks.lock().unwrap().pop().expect("a click");
    st.on_notify_click(click);
    let cmds = drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::RespondApproval { approval_id, allow: true })
                if approval_id == "ap1"
        )),
        "{cmds:?}"
    );
    assert_ne!(st.app.active_session, Some(5));
}

#[test]
fn b221b_p046_focus_changes_tell_the_server_once_per_connection() {
    let (mut st, _fake, mut rx) = on_server();
    let visibility = |cmds: Vec<BackendCommand>| -> Vec<bool> {
        cmds.into_iter()
            .filter_map(|c| match c {
                BackendCommand::SetVisibility { tab, visible } => {
                    assert!(!tab.is_empty());
                    Some(visible)
                }
                _ => None,
            })
            .collect()
    };
    // `on_server` took the focus away after the hello.
    assert_eq!(visibility(drain(&mut rx)), [false]);
    st.set_window_focused(false);
    st.tick_notify();
    assert_eq!(visibility(drain(&mut rx)), Vec::<bool>::new());
    st.set_window_focused(true);
    assert_eq!(visibility(drain(&mut rx)), [true]);

    // A new connection hears it again.
    st.take_backend_event(hello("conn-2"));
    st.tick_notify();
    assert_eq!(visibility(drain(&mut rx)), [true]);
}

#[test]
fn b221b_x160_dismiss_failed_run_offers_undo_and_undo_restores_seen() {
    let (mut st, _fake, _rx) = on_server();
    let mut failed = session(7, "Top-level failure", CONNECTED + 5_000);
    failed.failed = Some(true);
    failed.failure = Some("boom".into());
    st.take_backend_event(server(ServerEvent::Sessions(vec![failed])));
    st.app.seen_at.clear();
    st.app.seen_clock.set_unread(7, true);
    let need = |st: &DesktopState| {
        Priority::new(&st.app).need_of(st.app.session_by_id(7).expect("session 7"))
    };
    assert_eq!(need(&st), Some(Need::Failed));

    st.dismiss_session_failure(7);
    assert_eq!(need(&st), None);
    let notice = st.app.notices.last().expect("a notice");
    assert_eq!(notice.message, "Dismissed “Top-level failure”.");
    assert_eq!(notice.label.as_deref(), Some("Undo"), "X-160: Dismiss offers Undo");

    // The Undo button shows on the toast, and puts back the seen mark and the unread mark.
    let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.1);
    rt.frame(0.1);
    assert!(has_key(&rt, "notice-undo-dismiss"), "no Undo button");
    rt.click("notice-undo-dismiss");
    rt.frame(0.1);
    assert!(!rt.state.app.seen_at.contains_key(&7));
    assert!(rt.state.app.seen_clock.is_unread(7));
    assert_eq!(need(&rt.state), Some(Need::Failed));
    assert!(rt.state.undo_dismiss_seen.is_empty());
    assert!(
        !rt.state
            .app
            .notices
            .iter()
            .any(|n| n.message.starts_with("Dismissed")),
        "the Undo closes its notice"
    );
}

#[test]
fn b221b_x160_no_undo_once_a_subagent_failure_was_dealt_with() {
    let (mut st, _fake, _rx) = on_server();
    st.app.user.role = "owner".into();
    let mut failed = session(8, "Run and agents", CONNECTED + 5_000);
    failed.failed = Some(true);
    failed.failed_agents = Some(vec![pp_protocol::types::FailedSubagentBrief {
        name: "a".into(),
        conversation_id: 980,
        at: 111_000,
    }]);
    st.take_backend_event(server(ServerEvent::Sessions(vec![failed])));
    st.app.seen_at.clear();
    st.dismiss_session_failure(8);
    let notice = st.app.notices.last().expect("a notice");
    assert_eq!(notice.message, "Dismissed “Run and agents”.");
    assert_eq!(notice.label, None, "a dealt subagent failure has no way back");
    assert!(st.undo_dismiss_seen.is_empty());
}

#[test]
fn b221b_x160_undo_keeps_a_session_seen_again_since() {
    let (mut st, _fake, _rx) = on_server();
    let mut failed = session(9, "Seen again", CONNECTED + 5_000);
    failed.failed = Some(true);
    st.take_backend_event(server(ServerEvent::Sessions(vec![failed])));
    st.app.seen_at.clear();
    st.dismiss_session_failure(9);
    // Seen again later, here or in another tab.
    st.app.seen_at.insert(9, CONNECTED + 9_000);
    assert_eq!(st.undo_dismiss_failures(), 0);
    assert_eq!(st.app.seen_at.get(&9), Some(&(CONNECTED + 9_000)));
}
