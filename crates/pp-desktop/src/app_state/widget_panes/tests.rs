//! The rules of running widgets. No test here makes a web view or a window.

mod feed;

use super::*;
use crate::worker::BackendCommand;
use pp_protocol::client::widgets::Detail;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

type Commands = UnboundedReceiver<BackendCommand>;

fn requests(rx: &mut Commands) -> Vec<(Uuid, Request)> {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|cmd| match cmd {
            BackendCommand::Widget { ticket, request, .. } => Some((ticket, *request)),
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

/// The session on the screen.
fn see(st: &mut DesktopState, id: u64) {
    st.app.rooms.entry(id).or_default().header.id = id;
    st.app.active_session = Some(id);
}

/// A widget that said `ready`, with the shared state at revision 4.
fn running() -> (DesktopState, Commands) {
    let (tx, mut rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.user.id = "alice".into();
    st.app.server_url = "http://localhost".into();
    st.confirm_widget_connection("first");
    see(&mut st, 7);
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
            live: None,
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
    see(&mut st, 8);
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
fn a_message_goes_only_to_a_session_that_the_person_sees() {
    let send = json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": "1"});
    let (mut st, mut rx) = running();
    st.workspace_board = Some(crate::app_state::WorkspaceBoard::Running);
    say(&mut st, send.clone());
    st.tick_panes(1.0, &mut Tx::default());
    st.answer_ask("thg_a", true);
    assert!(sends(&mut rx).is_empty() && pane(&st, "thg_a").ask.is_some(), "the session is behind the board");
    // The person opens a session: it is the target, and stays it.
    st.workspace_board = None;
    see(&mut st, 8);
    st.tick_panes(2.0, &mut Tx::default());
    see(&mut st, 7);
    st.tick_panes(3.0, &mut Tx::default());
    st.answer_ask("thg_a", true);
    assert_eq!(sends(&mut rx), [8]);
    // The home screen has none.
    let (mut st, _rx) = running();
    st.app.active_session = None;
    say(&mut st, send);
    assert_eq!(pane(&st, "thg_a").ask.as_ref().map(|a| a.session), Some(None));
}

fn sends(rx: &mut Commands) -> Vec<u64> {
    requests(rx).into_iter().filter_map(|(_, r)| if let Request::Send { session, .. } = r { Some(session) } else { None }).collect()
}

#[test]
fn selecting_a_session_only_changes_the_review_and_requires_another_click_to_send() {
    let (mut st, mut rx) = running();
    st.app.sessions = serde_json::from_value(json!([
        {"id": 10, "title": "Plans"}, {"id": 11, "archived": true}
    ])).unwrap();
    say(&mut st, json!({"channel": CHANNEL, "kind": "send", "id": "a", "json": "1"}));
    let ask = st.panes.list[0].ask.as_mut().unwrap();
    let key = ask.key;
    ask.choosing = true;
    st.answer_ask("thg_a", true);
    st.pick_send_session("thg_a", 11);
    st.pick_send_session("thg_a", 42);
    assert_eq!(st.panes.list[0].ask.as_ref().unwrap().session, Some(7));
    st.pick_send_session("thg_a", 10);
    assert_ne!(st.panes.list[0].ask.as_ref().unwrap().key, key);
    assert!(sends(&mut rx).is_empty());
    st.answer_ask("thg_a", true);
    assert_eq!(sends(&mut rx), [10]);
}

#[test]
fn the_question_names_the_session_as_the_list_does() {
    let (mut st, _rx) = running();
    st.app.sessions.clear();
    assert_eq!(st.send_target(7), ("New session".to_owned(), false));
    let room = st.app.rooms.get_mut(&7).expect("a room");
    room.header.title = "Old work".into();
    room.header.archived = true;
    assert_eq!(st.send_target(7), ("Old work".to_owned(), true), "an archived one is not in the list");
    let item = |title: &str| serde_json::from_value(json!({"id": 7, "title": title, "archived": false})).expect("a session");
    st.app.sessions = vec![item(" ")];
    assert_eq!(st.send_target(7), ("New session".to_owned(), false));
    st.app.sessions = vec![item("Plan")];
    assert_eq!(st.send_target(7).0, "Plan");
    assert_eq!(st.send_target(9).0, "Session 9");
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
    let short = read_short(&json!({"text": "a very long value of a page", "tone": "red"}), 0.0).expect("a value");
    assert_eq!((short.text.as_str(), short.tone, short.until), ("a very long valu", None, None));
    assert_eq!(read_short(&json!({"text": 4}), 0.0), None);
    say(&mut st, json!({"channel": CHANNEL, "kind": "needs", "on": true}));
    assert!(st.panes.list[0].needs);
}

// The places after a quit ----------------------------------------------------------------------

fn signed_in(kept: &[pp_state::ScopedPrefs]) -> (DesktopState, Commands) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.load_kept_prefs(&pp_state::LocalPrefs { scopes: kept.to_vec(), ..Default::default() });
    st.app.server_url = "http://127.0.0.1:4000".into();
    st.app.user.id = "person".into();
    st.confirm_widget_connection("first");
    st.restore_kept_scope();
    (st, rx)
}

fn pane<'a>(st: &'a DesktopState, id: &str) -> &'a Pane {
    st.panes.list.iter().find(|p| p.id == id).expect("a widget")
}

/// What a real quit writes and the next start reads.
fn after_a_quit(st: &DesktopState) -> (DesktopState, Commands) {
    let folder = std::env::temp_dir().join(format!("pp-panes-{}", Uuid::new_v4()));
    let path = folder.join("prefs.json");
    let prefs = pp_state::LocalPrefs { scopes: st.kept_scopes_for_prefs(), ..Default::default() };
    prefs.save_to(&path).expect("saves");
    let again = signed_in(&pp_state::LocalPrefs::load_from(&path).scopes);
    let _ = std::fs::remove_dir_all(folder);
    again
}

#[test]
fn each_widget_comes_back_in_its_place_after_a_quit() {
    let (mut st, _rx) = signed_in(&[]);
    let mut tx = Tx::default();
    let places = [("l", Place::Left), ("r", Place::Right), ("r2", Place::Right), ("b", Place::Bottom), ("s", Place::Sidebar), ("f", Place::Float), ("w", Place::Window)];
    for (id, place) in places {
        st.open_pane(id.into(), (id == "l").then_some(3));
        st.place_pane(id, place, &mut tx);
    }
    st.raise_pane("r");
    st.size_dock(Place::Right, 402.0);
    let at = Anchor { from_right: true, dx: 30.0, from_bottom: false, dy: 44.0, w: 300.0, h: 260.0 };
    st.pane_mut("f").expect("f").float = Some(at);
    st.pane_mut("b").expect("b").folded = true;
    let own = st.pane_mut("w").expect("w");
    (own.window_size, own.window_at, own.top, own.back) = ((512.0, 300.0), Some((-900.0, 60.0)), false, Place::Bottom);
    st.pane_message("s", &json!({"channel": CHANNEL, "kind": "memory", "json": "{\"bpm\":92}"}).to_string(), &mut tx);
    st.allow_alerts("f", true);

    let (st, mut rx) = after_a_quit(&st);
    let order: Vec<&str> = st.panes.list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(order.len(), 7);
    for (id, place) in places {
        assert_eq!(pane(&st, id).place, place, "{id}");
    }
    assert_eq!((pane(&st, "l").pinned, pane(&st, "b").folded, pane(&st, "r").folded), (Some(3), true, false));
    assert_eq!((st.active_pane(Place::Right), st.panes.sizes[1]), (Some("r"), Some(402.0)));
    assert_eq!(pane(&st, "f").float, Some(at));
    let own = pane(&st, "w");
    assert_eq!((own.window_size, own.window_at, own.top, own.back), ((512.0, 300.0), Some((-900.0, 60.0)), false, Place::Bottom));
    assert_eq!((&st.panes.memory.get("s", None), st.panes.alerts.get("f")), (&json!({"bpm": 92}), Some(&true)));
    assert_eq!(requests(&mut rx).iter().filter(|(_, r)| matches!(r, Request::Frame { .. })).count(), 7);
}

#[test]
fn a_quit_keeps_an_own_window_and_the_person_can_close_it() {
    let (mut st, _rx) = signed_in(&[]);
    st.open_pane("w".into(), None);
    st.place_pane("w", Place::Bottom, &mut Tx::default());
    st.place_pane("w", Place::Window, &mut Tx::default());
    st.panes.app_closes = true;
    st.window_closed("w");
    assert_eq!(pane(&after_a_quit(&st).0, "w").place, Place::Window);
    st.panes.app_closes = false;
    st.window_closed("w");
    assert_eq!(pane(&after_a_quit(&st).0, "w").place, Place::Bottom);
}

#[test]
fn sign_out_forgets_the_widgets_and_another_server_keeps_them() {
    let (mut st, _rx) = signed_in(&[]);
    st.open_pane("a".into(), None);
    st.allow_alerts("a", true);
    st.forget_server_scope();
    assert!(st.panes.list.is_empty());
    st.app.server_url = "http://127.0.0.1:4000".into();
    st.app.user.id = "person".into();
    st.restore_kept_scope();
    assert_eq!(st.panes.list.len(), 1, "back at the first server");
    st.complete_sign_out();
    let (st, _rx) = after_a_quit(&st);
    assert!(st.panes.list.is_empty() && st.panes.alerts.is_empty());
}

#[test]
fn a_change_of_a_place_is_saved_after_it_is_quiet() {
    let (mut st, _rx) = signed_in(&[]);
    let mark = |st: &DesktopState| st.panes.saved.mark;
    assert_eq!(st.follow_places(9.0), None, "with no widget, the app stays asleep");
    let first = mark(&st);
    st.open_pane("a".into(), None);
    assert_eq!(st.follow_places(20.0), Some(21.0));
    st.size_dock(Place::Right, 300.0);
    assert_eq!(st.follow_places(20.9), Some(21.9));
    assert_eq!((st.follow_places(21.5), mark(&st)), (Some(21.9), first));
    assert_eq!(st.follow_places(22.0), None);
    assert_ne!(mark(&st), first);
}

#[test]
fn an_own_window_fits_the_screens_there_are() {
    assert_eq!(kept::window_size((3000.0, 1400.0), &[(1440.0, 900.0), (1080.0, 1300.0)]), (1440.0, 1300.0));
    assert_eq!(kept::window_size((10.0, 10.0), &[]), FLOAT_MIN);
}

// Sleep ----------------------------------------------------------------------------------------

/// 12 widgets with a live page. Only the last one is in view, and `w0` was not in view for the longest time.
fn many() -> (DesktopState, Commands) {
    let (mut st, mut rx) = signed_in(&[]);
    for n in 0..12 {
        let id = format!("w{n}");
        st.open_pane(id.clone(), None);
        give_page(&mut st, &mut rx, 4, json!({"n": 4}));
        let pane = st.pane_mut(&id).expect("a widget");
        pane.last_seen = f64::from(n);
    }
    st.panes.list[11].seen.set(Some(Place::Right));
    (st, rx)
}

/// Answers each `Frame` request, and the page says `ready`.
fn give_page(st: &mut DesktopState, rx: &mut Commands, revision: u64, value: Value) {
    for (ticket, request) in requests(rx) {
        let Request::Frame { id, .. } = request else { continue };
        let path = ["", "widget", "frame", &id, "1?t=one"].join("/");
        let state = State { revision, value: value.clone() };
        st.pane_result(ticket, Ok(Box::new(Reply::Frame { detail: Box::new(detail()), version: 1, path, html: String::new(), csp: String::new(), live: None, state })));
        st.pane_event(&id, Event::Ready(json!({"ticket": "one", "thing": id, "version": 1}).to_string()), &mut Tx::default());
    }
}

fn hear(st: &mut DesktopState, id: &str, mut message: Value) {
    message["channel"] = json!(CHANNEL);
    st.pane_message(id, &message.to_string(), &mut Tx::default());
}

fn at(st: &mut DesktopState, now: f64) {
    st.now_secs = now;
    st.rest_panes(now);
}

fn heard(st: &DesktopState, id: &str) -> Vec<String> {
    pane(st, id).said.take().iter().map(|m| m["kind"].as_str().unwrap_or_default().to_owned()).collect()
}

fn leaves(words: &str, held: bool) -> Value {
    let drafts = if words.is_empty() { json!([]) } else { json!([{"way": "#note", "kind": "text", "value": words, "words": words, "base": 4}]) };
    json!({"kind": "left", "carry": {"drafts": drafts, "aside": [], "revision": 4, "scrolled": [], "tabs": [],
        "focus": null, "caret": null, "x": 0, "y": 12, "held": held, "lost": held}})
}

/// A text that nothing saved: the page wants to stay, and the text can go along.
fn unsaved(words: &str) -> Value {
    let mut left = leaves(words, false);
    left["carry"]["held"] = json!(true);
    left
}

/// The page tells the texts in its fields.
fn types(words: &str) -> Value {
    json!({"kind": "drafts", "value": leaves(words, false)["carry"]})
}

/// Texts that wait in the line.
fn waits(words: &[&str], here: bool) -> Value {
    let aside: Vec<Value> = words.iter().enumerate()
        .map(|(i, w)| json!({"way": format!("#f{i}"), "kind": "text", "value": w, "words": w, "base": 4, "here": here})).collect();
    json!({"kind": "drafts", "value": {"drafts": [], "aside": aside}})
}

fn sleeping(st: &DesktopState) -> Vec<&str> {
    st.panes.list.iter().filter(|p| p.asleep).map(|p| p.id.as_str()).collect()
}

#[test]
fn above_10_pages_the_oldest_hidden_one_sleeps() {
    let (mut st, _rx) = many();
    at(&mut st, 100.0);
    assert!(heard(&st, "w0").contains(&"leave".to_owned()));
    hear(&mut st, "w0", leaves("", false));
    at(&mut st, 100.1);
    assert!(sleeping(&st).is_empty(), "the page has a moment to say more");
    at(&mut st, 100.4);
    assert_eq!(sleeping(&st), ["w0"]);
    assert!(heard(&st, "w1").contains(&"leave".to_owned()));
    // No answer, as from a server without this message: the page stays, and the next one is asked.
    at(&mut st, 102.0);
    at(&mut st, 102.1);
    assert_eq!(sleeping(&st), ["w0"]);
    assert!(pane(&st, "w1").live && heard(&st, "w2").contains(&"leave".to_owned()));
    hear(&mut st, "w2", leaves("", false));
    at(&mut st, 103.0);
    at(&mut st, 104.0);
    assert_eq!(sleeping(&st), ["w0", "w2"]);
    assert!(st.panes.list.iter().all(|p| p.leaving.is_none()), "10 pages may run");
}

#[test]
fn a_wake_never_writes_and_shows_the_newest_value_before_the_old_text() {
    let (mut st, mut rx) = many();
    at(&mut st, 100.0);
    hear(&mut st, "w0", leaves("my text", false));
    at(&mut st, 101.0);
    assert_eq!(sleeping(&st), ["w0"]);
    heard(&st, "w0");
    // In the meantime, someone else wrote revision 9.
    pane(&st, "w0").seen.set(Some(Place::Right));
    at(&mut st, 200.0);
    give_page(&mut st, &mut rx, 9, json!({"n": 9}));
    let first = pane(&st, "w0").said.borrow().first().cloned().expect("the shared data");
    assert_eq!((&first["kind"], &first["revision"], &first["value"]), (&json!("state"), &json!(9), &json!({"n": 9})));
    assert!(!heard(&st, "w0").contains(&"arrive".to_owned()), "the page has not drawn yet");
    hear(&mut st, "w0", json!({"kind": "drawn"}));
    let said = pane(&st, "w0").said.take();
    assert_eq!((&said[0]["kind"], &said[0]["carry"]["drafts"][0]["value"], &said[0]["carry"]["y"]), (&json!("arrive"), &json!("my text"), &json!(12.0)));
    at(&mut st, 202.0);
    assert!(!heard(&st, "w0").contains(&"arrive".to_owned()), "only 1 time");
    let wrote = requests(&mut rx).iter().any(|(_, r)| matches!(r, Request::Change { .. } | Request::Send { .. }));
    assert!(!wrote, "the app wrote nothing");
    // The page shows the shared data only, and gives the text to the app. The person decides.
    let aside = json!({"way": "#note", "kind": "text", "value": "my text", "words": "my text", "base": 4, "here": true});
    hear(&mut st, "w0", json!({"kind": "drafts", "value": {"drafts": [], "aside": [aside]}}));
    assert_eq!(pane(&st, "w0").aside(), Some(("my text".into(), true)));
    st.answer_aside("w0", true);
    assert_eq!(heard(&st, "w0"), ["put-back"]);
}

#[test]
fn a_page_that_works_does_not_sleep() {
    let (mut st, mut rx) = many();
    // w0 plays a sound, w1 saves, w2 asks the person, w3 holds a recording.
    st.panes.list[0].sound_at = 90.0;
    hear(&mut st, "w1", json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["a"], 1]]}));
    st.panes.list[2].link = Some("https://example.com".into());
    at(&mut st, 100.0);
    hear(&mut st, "w3", leaves("", true));
    at(&mut st, 101.0);
    assert!(sleeping(&st).is_empty());
    // w4 writes after it said what it leaves.
    assert!(heard(&st, "w4").contains(&"leave".to_owned()));
    hear(&mut st, "w4", leaves("", false));
    hear(&mut st, "w4", json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["a"], 1]]}));
    at(&mut st, 102.0);
    assert!(sleeping(&st).is_empty() && pane(&st, "w4").live);
    assert_eq!(requests(&mut rx).iter().filter(|(_, r)| matches!(r, Request::Change { .. })).count(), 2);
    hear(&mut st, "w5", leaves("", false));
    at(&mut st, 103.0);
    assert_eq!(sleeping(&st), ["w5"]);
}

#[test]
fn a_text_that_cannot_go_along_keeps_the_page_awake() {
    let (mut st, _rx) = many();
    at(&mut st, 100.0);
    hear(&mut st, "w0", leaves(&"x".repeat(20_001), false));
    at(&mut st, 101.0);
    assert!(sleeping(&st).is_empty() && pane(&st, "w0").live);
    assert!(pane(&st, "w0").stay_until > 160.0);
}

/// The server says that version 2 is the newest one.
fn newer_version(st: &mut DesktopState) {
    let mut newer = detail();
    newer.thing.newest_version = 2;
    let ticket = Uuid::new_v4();
    st.panes.calls.insert(ticket, ("thg_a".into(), Call::Watch));
    let state = State { revision: 4, value: json!({}) };
    st.pane_result(ticket, Ok(Box::new(Reply::Watch { detail: Box::new(newer), state, people: json!([]) })));
}

fn frames(rx: &mut Commands) -> Vec<Option<u64>> {
    requests(rx).into_iter().filter_map(|(_, r)| if let Request::Frame { version, .. } = r { Some(version) } else { None }).collect()
}

const A: &str = "thg_a";

#[test]
fn a_new_version_comes_by_itself_only_to_a_page_with_nothing_in_it() {
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    newer_version(&mut st);
    hear(&mut st, A, leaves("", false));
    assert!(frames(&mut rx).is_empty() && pane(&st, A).live, "a key can be on its way");
    at(&mut st, 10.3);
    assert_eq!(frames(&mut rx), [None]);
    assert!(!pane(&st, A).offer && pane(&st, A).carry.as_ref().is_some_and(|c| c["y"] == 12.0));
}

/// The old page stays, and only a click changes it. `after`: what the page does.
fn stays(why: &str, after: impl Fn(&mut DesktopState)) -> (DesktopState, Commands) {
    let (mut st, mut rx) = running();
    st.now_secs = 100.0;
    after(&mut st);
    for now in [100.5, 101.6, 103.0] {
        at(&mut st, now);
        newer_version(&mut st);
    }
    assert!(pane(&st, A).live && pane(&st, A).offer && frames(&mut rx).is_empty(), "{why}");
    (st, rx)
}

#[test]
fn a_new_version_waits_for_a_click_when_something_can_be_lost() {
    stays("no answer", newer_version);
    stays("a recording", |st| {
        newer_version(st);
        hear(st, A, leaves("", true));
    });
    // The page says `held` for a text that nothing saved.
    stays("a text", |st| {
        newer_version(st);
        hear(st, A, unsaved("my text"));
    });
    stays("a part that cannot go along", |st| {
        newer_version(st);
        let mut left = leaves("", false);
        left["carry"]["lost"] = json!(true);
        hear(st, A, left);
    });
    stays("a sound", |st| {
        st.panes.list[0].sound_at = 70.0;
        newer_version(st);
    });
    stays("a save", |st| {
        hear(st, A, json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["a"], 1]]}));
        newer_version(st);
    });
    let (mut st, mut rx) = stays("a text that comes with the answer", |st| {
        newer_version(st);
        hear(st, A, types("late"));
        hear(st, A, leaves("late", false));
    });
    // The click changes the page, and the newest text goes along.
    st.reload_pane(A);
    hear(&mut st, A, unsaved("late"));
    hear(&mut st, A, types("later"));
    at(&mut st, 104.0);
    assert_eq!(frames(&mut rx), [None]);
    assert_eq!(pane(&st, A).carry.as_ref().map(|c| c["drafts"][0]["value"].clone()), Some(json!("later")));
    // What the page says after its answer.
    stays("a text after the answer", |st| {
        newer_version(st);
        hear(st, A, leaves("", false));
        hear(st, A, types("late"));
    });
    stays("a save after the answer", |st| {
        newer_version(st);
        hear(st, A, leaves("", false));
        hear(st, A, json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["a"], 1]]}));
    });
    stays("a key after the answer", |st| {
        newer_version(st);
        hear(st, A, leaves("", false));
        st.pane_event(A, Event::Typed, &mut Tx::default());
    });
}

#[test]
fn a_text_that_waits_in_the_app_is_heard_before_the_page_goes() {
    let say = |st: &DesktopState, mut message: Value| {
        message["channel"] = json!(CHANNEL);
        pane(st, A).inbox.borrow_mut().push(Event::Message(message.to_string()));
    };
    let tick = |st: &mut DesktopState, now: f64| {
        st.now_secs = now;
        st.tick_panes(now, &mut Tx::default());
    };
    let kept = |st: &DesktopState, rx: &mut Commands| {
        let now = pane(st, A);
        assert!(now.live && now.offer && now.drafts["drafts"][0]["value"] == "late" && frames(rx).is_empty());
    };
    // Together with the answer.
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    newer_version(&mut st);
    say(&st, leaves("", false));
    say(&st, types("late"));
    tick(&mut st, 10.1);
    tick(&mut st, 11.0);
    kept(&st, &mut rx);
    // At the moment of the change.
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    newer_version(&mut st);
    say(&st, leaves("", false));
    tick(&mut st, 10.1);
    say(&st, types("late"));
    tick(&mut st, 10.9);
    tick(&mut st, 11.5);
    kept(&st, &mut rx);
}

#[test]
fn a_new_start_waits_for_a_page_that_saves() {
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    hear(&mut st, A, json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["a"], 1]]}));
    let (saves, _) = requests(&mut rx).remove(0);
    st.reload_pane(A);
    hear(&mut st, A, leaves("", false));
    at(&mut st, 10.4);
    assert!(frames(&mut rx).is_empty() && pane(&st, A).live);
    st.pane_result(saves, Ok(Box::new(Reply::Changed(State { revision: 5, value: json!({"a": 1}) }))));
    hear(&mut st, A, leaves("", false));
    at(&mut st, 10.5);
    assert_eq!(frames(&mut rx), [None]);
}

#[test]
fn run_opens_the_chosen_version_of_an_open_widget() {
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    st.fold_pane(A, true, &mut Tx::default());
    st.open_pane(A.into(), Some(1));
    assert!(!pane(&st, A).folded && pane(&st, A).pinned == Some(1) && pane(&st, A).leaving.is_none(), "it runs already");
    st.open_pane(A.into(), Some(3));
    hear(&mut st, A, leaves("", false));
    at(&mut st, 10.3);
    assert_eq!(frames(&mut rx), [Some(3)]);
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    hear(&mut st, A, json!({"kind": "drafts", "value": leaves("my text", false)["carry"]}));
    st.open_pane(A.into(), Some(3));
    assert!(pane(&st, A).offer && pane(&st, A).live && frames(&mut rx).is_empty());
}

#[test]
fn a_new_start_asks_1_time_before_it_loses_a_text_that_is_too_long() {
    let both = || {
        let mut left = leaves("my text", false);
        let mut long = left["carry"]["drafts"][0].clone();
        long["value"] = json!("x".repeat(20_001));
        left["carry"]["drafts"].as_array_mut().expect("a list").push(long);
        left["carry"]["lost"] = json!(true);
        left
    };
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    hear(&mut st, A, json!({"kind": "drafts", "value": both()["carry"]}));
    newer_version(&mut st);
    assert!(pane(&st, A).offer);
    st.reload_pane(A);
    hear(&mut st, A, both());
    at(&mut st, 10.1);
    assert!(pane(&st, A).asks_loss.is_some() && pane(&st, A).live && frames(&mut rx).is_empty());
    st.answer_loss(A, false);
    assert!(pane(&st, A).asks_loss.is_none() && pane(&st, A).offer && pane(&st, A).live && frames(&mut rx).is_empty());
    st.reload_pane(A);
    hear(&mut st, A, both());
    at(&mut st, 10.1);
    st.answer_loss(A, true);
    hear(&mut st, A, both());
    at(&mut st, 10.1);
    assert_eq!(frames(&mut rx), [None], "no second question");
    let kept = pane(&st, A).carry.as_ref().map(|c| c["drafts"].clone());
    assert_eq!(kept.map(|d| (d.as_array().map(Vec::len), d[0]["value"].clone())), Some((Some(1), json!("my text"))));
    // The page is too full to answer: the app still knows of the text.
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    hear(&mut st, A, json!({"kind": "drafts", "value": {"long": 3_000_000}}));
    st.reload_pane(A);
    at(&mut st, 11.1);
    assert!(pane(&st, A).asks_loss.is_some() && pane(&st, A).live && frames(&mut rx).is_empty());
    st.answer_loss(A, true);
    at(&mut st, 12.3);
    assert_eq!(frames(&mut rx), [None]);
    assert!(pane(&st, A).asks_loss.is_none() && pane(&st, A).long.is_none());
}

#[test]
fn with_an_older_server_a_load_asks_only_after_the_person_typed() {
    // The page of such a server never answers.
    let load = |typed: bool| {
        let (mut st, mut rx) = running();
        st.now_secs = 10.0;
        if typed {
            st.pane_event(A, Event::Typed, &mut Tx::default());
            assert_eq!(st.ask_quit(rune::QuitReason::User, &mut Tx::default()), rune::QuitResponse::Quit, "a quit does not ask");
        }
        st.reload_pane(A);
        at(&mut st, 11.1);
        assert_eq!((pane(&st, A).asks_loss.is_some(), frames(&mut rx).len()), (typed, usize::from(!typed)));
        (st, rx)
    };
    load(false);
    let (mut st, mut rx) = load(true);
    st.answer_loss(A, true);
    at(&mut st, 12.3);
    assert_eq!(frames(&mut rx), [None], "1 question");
    assert!(!pane(&st, A).may_lose(), "the next page starts with nothing typed");
    // A page that tells its texts gets no question for a saved one.
    let (mut st, mut rx) = running();
    st.now_secs = 10.0;
    st.pane_event(A, Event::Typed, &mut Tx::default());
    st.reload_pane(A);
    hear(&mut st, A, leaves("", false));
    at(&mut st, 10.1);
    assert_eq!(frames(&mut rx), [None]);
}

#[test]
fn a_timeout_that_shows_something_draws_it_at_once() {
    // The page never answers. `changed` of the tick is what makes the app draw.
    let tick = |st: &mut DesktopState, now: f64| {
        st.now_secs = now;
        st.tick_panes(now, &mut Tx::default())
    };
    let ready = || {
        let (mut st, rx) = running();
        tick(&mut st, 10.0);
        assert!(!tick(&mut st, 10.1), "a quiet widget draws nothing");
        (st, rx)
    };
    let (mut st, _rx) = ready();
    st.pane_event(A, Event::Typed, &mut Tx::default());
    st.reload_pane(A);
    assert!(!tick(&mut st, 10.5));
    assert!(tick(&mut st, 11.2) && pane(&st, A).asks_loss.is_some(), "the question");
    assert!(!tick(&mut st, 11.3));
    let (mut st, _rx) = ready();
    newer_version(&mut st);
    assert!(!tick(&mut st, 10.5));
    assert!(tick(&mut st, 11.2) && pane(&st, A).offer, "the version line");
    let (mut st, _rx) = ready();
    st.reload_pane(A);
    assert!(tick(&mut st, 11.2) && !pane(&st, A).live, "the new start");
    let (mut st, _rx) = ready();
    st.pane_mut(A).expect("a widget").over = Some(true);
    assert!(tick(&mut st, 10.2) && pane(&st, A).over.is_none(), "room in its dock");
}

#[test]
fn a_save_of_an_old_page_does_not_answer_for_the_new_one() {
    for late in [Ok(Box::new(Reply::Changed(State { revision: 5, value: json!({"a": 1}) }))), failed(500)] {
        let (mut st, mut rx) = running();
        let change = |id: &str| json!({"kind": "change", "id": id, "revision": 4, "ops": [["s", ["a"], 1]]});
        hear(&mut st, A, change("old"));
        let (old, _) = requests(&mut rx).remove(0);
        let pane_now = st.pane_mut(A).expect("a widget");
        pane_now.drop_page();
        pane_now.live = true;
        pane_now.shown = Some(4);
        hear(&mut st, A, change("new"));
        pane(&st, A).said.take();
        st.pane_result(old, late);
        assert_eq!(pane(&st, A).queue.len(), 1, "the new change still waits for its own answer");
        assert!(!heard(&st, A).contains(&"changed".to_owned()));
    }
}

#[test]
fn an_own_window_that_closes_keeps_the_page_and_its_text() {
    let (mut st, mut rx) = running();
    st.place_pane(A, Place::Window, &mut Tx::default());
    hear(&mut st, A, json!({"kind": "drafts", "value": leaves("last words", false)["carry"]}));
    st.window_closed(A);
    let now = pane(&st, A);
    assert!(now.place == Place::Right && now.live && now.drafts["drafts"][0]["value"] == "last words");
    assert!(frames(&mut rx).is_empty(), "no new page");
}

#[test]
fn a_quit_asks_for_each_text_that_the_page_reports() {
    use rune::{QuitReason, QuitResponse};
    let quit = |st: &mut DesktopState| {
        let answer = st.ask_quit(QuitReason::User, &mut Tx::default());
        st.stay_open();
        answer
    };
    let (mut st, mut rx) = running();
    hear(&mut st, A, types("my text"));
    assert_eq!(quit(&mut st), QuitResponse::Defer);
    // The save of another field is no save of this one: only the page knows which text it wrote.
    hear(&mut st, A, json!({"kind": "change", "id": "c", "revision": 4, "ops": [["s", ["b"], "other"]]}));
    let (ticket, _) = requests(&mut rx).remove(0);
    st.pane_result(ticket, Ok(Box::new(Reply::Changed(State { revision: 5, value: json!({"b": "other"}) }))));
    assert_eq!(quit(&mut st), QuitResponse::Defer);
    hear(&mut st, A, types(""));
    assert_eq!(quit(&mut st), QuitResponse::Quit, "the page reports no text");
    // The line.
    hear(&mut st, A, waits(&["one", "two"], true));
    assert_eq!(pane(&st, A).aside(), Some(("one\n\ntwo".to_owned(), true)));
    assert_eq!(quit(&mut st), QuitResponse::Defer);
    hear(&mut st, A, waits(&["one"], false));
    assert_eq!(pane(&st, A).aside(), Some(("one".to_owned(), false)), "only to copy");
    // After a new start, all texts of a long form can wait.
    hear(&mut st, A, waits(&vec!["x"; 110], true));
    assert!(pane(&st, A).long.is_none());
}

#[test]
fn the_line_shows_exactly_what_put_back_restores() {
    let (mut st, _rx) = running();
    let mut line = |texts: &[(&str, &str, bool)]| {
        let aside: Vec<Value> = texts.iter()
            .map(|(way, words, here)| json!({"way": way, "kind": "text", "value": words, "words": words, "base": 4, "here": here})).collect();
        hear(&mut st, A, json!({"kind": "drafts", "value": {"drafts": [], "aside": aside}}));
        pane(&st, A).aside()
    };
    let shows = |words: &str, here: bool| Some((words.to_owned(), here));
    // In order of time: the newest text of each field.
    assert_eq!(line(&[("#a", "old", true), ("#b", "other", true), ("#a", "new", true)]), shows("other\n\nnew", true));
    assert_eq!(line(&[("#a", "old", true)]), shows("old", true), "the older one comes after it");
    // First those that can go back, then the others.
    assert_eq!(line(&[("#gone", "lost", false), ("#a", "new", true)]), shows("new", true));
    assert_eq!(line(&[("#gone", "lost", false)]), shows("lost", false));
    assert_eq!(line(&[]), None);
}

#[test]
fn a_close_asks_1_time_before_it_loses_a_text_that_cannot_be_kept() {
    let close = |st: &mut DesktopState| st.ask_close(A, &mut Tx::default());
    let (mut st, _rx) = running();
    hear(&mut st, A, types("my text"));
    close(&mut st);
    assert!(st.panes.list.is_empty() && st.panes.closed.len() == 1, "this one can be kept");
    let long = || {
        let (mut st, _rx) = running();
        let mut value = types("my text")["value"].clone();
        let mut long = value["drafts"][0].clone();
        long["value"] = json!("x".repeat(20_001));
        value["drafts"].as_array_mut().expect("a list").push(long);
        hear(&mut st, A, json!({"kind": "drafts", "value": value}));
        st
    };
    let old_server = || {
        let (mut st, _rx) = running();
        st.pane_event(A, Event::Typed, &mut Tx::default());
        st
    };
    for (mut st, kept) in [(long(), 1), (old_server(), 0)] {
        st.fold_pane(A, true, &mut Tx::default());
        close(&mut st);
        assert_eq!(pane(&st, A).asks_loss, Some(Loss::Close));
        assert!(!pane(&st, A).folded, "the question is in view");
        st.answer_loss(A, false);
        assert!(pane(&st, A).live && pane(&st, A).asks_loss.is_none());
        close(&mut st);
        st.answer_loss(A, true);
        assert!(st.panes.list.is_empty());
        assert_eq!(st.panes.closed.len(), kept, "what can be kept stays");
    }
}

#[test]
fn a_closed_widget_offers_its_text_when_it_opens_again() {
    use rune::{QuitReason, QuitResponse};
    let close = || {
        let (mut st, rx) = running();
        hear(&mut st, A, types("my text"));
        st.close_pane(A);
        (st, rx)
    };
    let (mut st, _rx) = close();
    let mut tx = Tx::default();
    assert_eq!(st.ask_quit(QuitReason::User, &mut tx), QuitResponse::Defer, "a quit would lose it");
    st.stay_open();
    let kept = serde_json::to_string(&st.kept_scopes_for_prefs()).expect("JSON");
    assert!(!kept.contains("my text"), "it is not stored");
    st.open_pane(A.into(), None);
    assert_eq!(pane(&st, A).carry.as_ref().map(|c| c["drafts"][0]["value"].clone()), Some(json!("my text")));
    assert!(st.panes.closed.is_empty());
    // Sign-out, and a widget that the person may not see now: the text goes.
    let (mut st, _rx) = close();
    st.forget_server_scope();
    assert!(st.panes.closed.is_empty());
    let (mut st, _rx) = running();
    hear(&mut st, A, types("my text"));
    let ticket = Uuid::new_v4();
    st.panes.calls.insert(ticket, (A.into(), Call::Watch));
    st.pane_result(ticket, failed(403));
    assert!(st.panes.list.is_empty() && st.panes.closed.is_empty());
}

// The quit -------------------------------------------------------------------------------------

#[test]
fn a_quit_asks_only_when_a_text_is_not_saved_and_1_time() {
    use rune::{QuitReason, QuitResponse};
    let (mut st, _rx) = running();
    let mut tx = Tx::default();
    let types = |st: &mut DesktopState, words: &str| hear(st, A, types(words));
    types(&mut st, "my text");
    assert_eq!(st.ask_quit(QuitReason::SessionEnd, &mut tx), QuitResponse::Quit);
    for reason in [QuitReason::User, QuitReason::Update] {
        assert_eq!(st.ask_quit(reason, &mut tx), QuitResponse::Defer);
        assert_eq!(st.panes.quit_ask.as_ref().map(|a| a.names.clone()), Some(vec!["List".to_owned()]));
        st.stay_open();
        assert!(st.panes.quit_ask.is_none());
    }
    st.ask_quit(QuitReason::Update, &mut tx);
    st.quit_anyway(&mut tx);
    assert_eq!(st.ask_quit(QuitReason::Update, &mut tx), QuitResponse::Quit, "the yes counts for the install and the quit");
    types(&mut st, "more text");
    assert_eq!(st.ask_quit(QuitReason::Update, &mut tx), QuitResponse::Defer, "but not for another text");
    // A text that is too long to keep counts too, and each one is a new question.
    for size in [20_001, 20_002] {
        let mut long = leaves("x", false)["carry"].clone();
        long["drafts"][0]["value"] = json!("x".repeat(size));
        long["drafts"][0]["words"] = json!("x".repeat(size));
        hear(&mut st, A, json!({"kind": "drafts", "value": long}));
        assert_eq!(st.ask_quit(QuitReason::User, &mut tx), QuitResponse::Defer);
        st.quit_anyway(&mut tx);
        assert_eq!(st.ask_quit(QuitReason::User, &mut tx), QuitResponse::Quit);
    }
    types(&mut st, "more text");
    assert_eq!(st.ask_quit(QuitReason::User, &mut tx), QuitResponse::Defer);
    // A widget that sleeps still has its text.
    st.stay_open();
    st.pane_mut(A).expect("a widget").drop_page();
    assert_eq!(st.ask_quit(QuitReason::User, &mut tx), QuitResponse::Defer);
    let kept = serde_json::to_string(&st.kept_scopes_for_prefs()).expect("JSON");
    assert!(!kept.contains("more text"), "the text is not stored");
}

#[test]
fn above_10_widgets_the_hidden_ones_come_back_asleep() {
    let (mut st, _rx) = many();
    for n in 0..8 {
        st.pane_mut(&format!("w{n}")).expect("a widget").folded = true;
    }
    let (st, mut rx) = after_a_quit(&st);
    assert_eq!(sleeping(&st), ["w0", "w1"]);
    assert_eq!(requests(&mut rx).len(), 10);
}

// Alerts ---------------------------------------------------------------------------------------

#[test]
fn an_alert_makes_a_sound_only_after_a_yes_and_1_time_in_10_seconds() {
    let posted = std::sync::Arc::new(crate::notify::FakeNotifier::new());
    let (mut st, _rx) = running();
    st.notify = crate::notify::NotifyCenter::new(posted.clone());
    st.window_focused = false;
    let alert = json!({"channel": CHANNEL, "kind": "alert", "text": format!("Time\nfor a break {}", "x".repeat(200))});
    say(&mut st, json!({"channel": CHANNEL, "kind": "alert", "text": " "}));
    assert!(!pane(&st, "thg_a").wants());
    say(&mut st, alert.clone());
    let asked = pane(&st, "thg_a");
    assert!(asked.asks_alert && asked.wants() && asked.rang_at == 0.0 && posted.posted().is_empty());
    st.allow_alerts("thg_a", false);
    say(&mut st, alert.clone());
    assert!(!pane(&st, "thg_a").asks_alert && posted.posted().is_empty());
    st.allow_alerts("thg_a", true);
    say(&mut st, alert.clone());
    say(&mut st, alert.clone());
    let notices = posted.posted();
    assert_eq!(notices.len(), 1, "a page in a loop is 1 alert");
    assert_eq!(notices[0].body.chars().count(), 120);
    assert!(notices[0].body.starts_with("Time for a break") && !notices[0].urgent, "the app plays its own sound");
    // The mark stays until the person is here.
    assert!(!st.see_alert("thg_a"));
    st.window_focused = true;
    assert!(st.see_alert("thg_a") && !pane(&st, "thg_a").wants());
    assert_eq!(posted.withdrawn(), ["widget-thg_a"]);
    // With the app in front, there is no notification.
    st.pane_mut("thg_a").expect("a widget").rang_at = 0.0;
    say(&mut st, alert);
    assert!(pane(&st, "thg_a").rang_at > 0.0 && posted.posted().is_empty());
}

#[test]
fn the_app_rings_at_the_time_of_a_widget_that_sleeps() {
    let (mut st, _rx) = running();
    st.allow_alerts("thg_a", true);
    let short = |until: f64| json!({"channel": CHANNEL, "kind": "short", "value": {"until": until, "alert": "Tea"}});
    say(&mut st, short(now_ms() + 30.0));
    let widget = st.pane_mut("thg_a").expect("a widget");
    widget.drop_page();
    widget.asleep = true;
    widget.seen.set(None);
    st.tick_panes(50.0, &mut Tx::default());
    assert!(!pane(&st, "thg_a").wants());
    std::thread::sleep(std::time::Duration::from_millis(40));
    st.tick_panes(51.0, &mut Tx::default());
    let widget = pane(&st, "thg_a");
    assert!(widget.wants() && widget.rang_at > 0.0 && widget.short.is_none() && widget.asleep);
    assert!(read_short(&json!({"until": 2.0 * alerts::LONGEST_MS}), 0.0).is_some_and(|s| !s.rings));
}

#[test]
fn a_click_on_the_notification_opens_the_widget() {
    let (mut st, _rx) = running();
    st.pane_mut("thg_a").expect("a widget").folded = true;
    let session = st.app.active_session;
    st.on_notify_click(crate::notify::NotifyClick { id: "widget-thg_a".into(), ..Default::default() });
    assert!(!pane(&st, "thg_a").folded && st.app.active_session == session);
}
