//! The rules of running widgets. No test here makes a web view or a window.

use super::*;
use pp_protocol::client::widgets::Detail;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

type Commands = UnboundedReceiver<BackendCommand>;

fn requests(rx: &mut Commands) -> Vec<(Uuid, Request)> {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|cmd| match cmd {
            BackendCommand::Widget { ticket, request } => Some((ticket, *request)),
            _ => None,
        })
        .collect()
}

fn detail() -> Detail {
    serde_json::from_value(json!({
        "thing": {"id": "thg_a", "name": "List", "ownerId": "p", "ownerName": "Owner", "scope": "private",
            "newestVersion": 1, "revision": 1},
        "access": {"role": "admin", "capabilities": {"read": true, "write": true, "admin": true}},
        "versions": []
    }))
    .expect("a widget")
}

/// A widget that said `ready`, with the shared state at revision 4.
fn running() -> (DesktopState, Commands) {
    let (tx, mut rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(7);
    st.open_pane("thg_a".into(), None);
    let ticket = requests(&mut rx)[0].0;
    let left = st.pane_result(
        ticket,
        Ok(Box::new(Reply::Frame {
            detail: Box::new(detail()),
            version: 1,
            path: ["", "widget", "frame", "thg_a", "1?t=one"].join("/"),
            html: String::new(),
            csp: String::new(),
            state: State { revision: 4, value: json!({}) },
        })),
    );
    assert!(left.is_none());
    let mut tx = Tx::default();
    let ready = |ticket: &str| Event::Ready(json!({"ticket": ticket, "thing": "thg_a", "version": 1}).to_string());
    st.pane_event("thg_a", ready("other"), &mut tx);
    assert!(!st.panes.list[0].live, "a page with another ticket is refused");
    st.pane_event("thg_a", ready("one"), &mut tx);
    assert!(st.panes.list[0].live);
    st.panes.list[0].seen.set(Some(Place::Right));
    (st, rx)
}

fn failed(status: u16) -> Result<Box<Reply>, WidgetError> {
    Err(WidgetError { status: Some(status), message: "No.".into() })
}

fn say(st: &mut DesktopState, message: Value) {
    st.pane_message("thg_a", &message.to_string(), &mut Tx::default());
}

#[test]
fn a_session_change_keeps_the_widget_and_a_server_change_closes_it() {
    let (mut st, _rx) = running();
    st.app.active_session = Some(8);
    assert!(st.panes.list[0].live);
    st.forget_server_scope();
    assert!(st.panes.list.is_empty() && st.panes.calls.is_empty());
}

#[test]
fn nothing_is_sent_before_the_person_says_yes_and_the_session_stays_the_same() {
    let (mut st, mut rx) = running();
    let send = json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": "{\"n\":1}"});
    say(&mut st, send.clone());
    assert!(requests(&mut rx).is_empty());
    st.app.active_session = Some(8);
    say(&mut st, json!({"channel": CHANNEL, "kind": "send", "id": "b", "json": "{\"n\":2}"}));
    st.answer_ask("thg_a", true);
    st.answer_ask("thg_a", true);
    let sent = requests(&mut rx);
    assert_eq!(sent.len(), 1, "a second press sends nothing");
    assert!(matches!(&sent[0].1, Request::Send { session: 7, json, .. } if json == "{\"n\":1}"));
    st.pane_result(sent[0].0, failed(500));
    st.answer_ask("thg_a", false);
    assert!(st.panes.list[0].ask.is_none() && requests(&mut rx).is_empty());
}

#[test]
fn changes_go_in_order_and_a_conflict_drops_the_ones_after_it() {
    let (mut st, mut rx) = running();
    let change = |id: &str, revision: u64| json!({"channel": CHANNEL, "kind": "change", "id": id, "revision": revision, "ops": [["s", ["a"], 1]]});
    say(&mut st, change("old", 3));
    assert!(requests(&mut rx).is_empty(), "a change of an old state is refused");
    say(&mut st, change("a", 4));
    say(&mut st, change("b", 5));
    let first = requests(&mut rx);
    assert_eq!(first.len(), 1);
    assert!(matches!(first[0].1, Request::Change { expected: 4, .. }));
    st.pane_result(first[0].0, Ok(Box::new(Reply::Changed(State { revision: 5, value: json!({"a": 1}) }))));
    let second = requests(&mut rx);
    assert!(matches!(second[0].1, Request::Change { expected: 5, .. }));
    say(&mut st, change("c", 6));
    st.pane_result(second[0].0, failed(409));
    assert!(st.panes.list[0].queue.is_empty() && requests(&mut rx).is_empty());
    assert!(st.panes.list[0].notice.is_some());
}

#[test]
fn a_page_cannot_do_more_than_the_bridge() {
    let (mut st, mut rx) = running();
    for bad in [
        json!({"channel": "other", "kind": "send", "id": "a", "json": "1"}),
        json!({"channel": CHANNEL, "kind": "delete", "id": "a"}),
        json!({"channel": CHANNEL, "kind": "send", "id": "", "json": "1"}),
        json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": "not json"}),
        json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": format!("\"{}\"", "x".repeat(70_000))}),
        json!({"channel": CHANNEL, "kind": "change", "id": "a", "revision": 4, "ops": []}),
    ] {
        say(&mut st, bad);
    }
    st.pane_message("thg_a", "{", &mut Tx::default());
    let mut tx = Tx::default();
    st.pane_event("thg_a", Event::Link("javascript:alert(1)".into()), &mut tx);
    assert!(st.panes.list[0].link.is_none());
    st.pane_event("thg_a", Event::Link("https://example.com/a".into()), &mut tx);
    assert!(st.panes.list[0].link.is_some(), "a link waits for a yes");
    assert!(st.panes.list[0].ask.is_none() && requests(&mut rx).is_empty());
}

#[test]
fn a_crash_can_reload_and_lost_access_closes() {
    let (mut st, mut rx) = running();
    st.pane_event("thg_a", Event::Crashed, &mut Tx::default());
    assert!(!st.panes.list[0].live && st.panes.list[0].notice.is_some());
    st.reload_pane("thg_a");
    let again = requests(&mut rx);
    assert!(matches!(again[0].1, Request::Frame { .. }));
    st.pane_result(again[0].0, failed(403));
    assert!(st.panes.list.is_empty());
}

#[test]
fn a_folded_widget_cannot_ask_and_its_values_are_made_safe() {
    let (mut st, mut rx) = running();
    st.panes.list[0].seen.set(None);
    say(&mut st, json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": "1"}));
    assert!(st.panes.list[0].ask.is_none() && requests(&mut rx).is_empty());
    say(&mut st, json!({"channel": CHANNEL, "kind": "title", "text": format!("Two\nlines {}", "x".repeat(90))}));
    assert!(st.panes.list[0].title().starts_with("Two lines x") && st.panes.list[0].title().len() == 60);
    say(&mut st, json!({"channel": CHANNEL, "kind": "title", "text": ""}));
    assert_eq!(st.panes.list[0].title(), "List");
    let short = read_short(&json!({"text": "a very long value of a page", "tone": "red"})).expect("a value");
    assert_eq!((short.text.as_str(), short.tone, short.until), ("a very long valu", None, None));
    assert_eq!(read_short(&json!({"text": 4})), None);
    say(&mut st, json!({"channel": CHANNEL, "kind": "needs", "on": true}));
    assert!(st.panes.list[0].needs);
}
