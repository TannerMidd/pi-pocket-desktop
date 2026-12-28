use super::*;
use pp_protocol::client::widgets::WidgetEvent;

fn connected() -> (DesktopState, Commands) {
    running()
}

fn watch(st: &mut DesktopState) -> u64 {
    st.panes.list[0].live_hash = Some("1:hash".into());
    say(
        st,
        json!({"channel": CHANNEL, "kind":"live", "topics":["agents","events","usage"], "version":42}),
    );
    st.follow_widgets(0.0);
    st.panes.list[0].subscription.as_ref().unwrap().page()
}

fn event(st: &mut DesktopState, event: &str, data: Value) {
    st.widget_event(WidgetEvent {
        thing: "thg_a".into(),
        event: event.into(),
        data,
    });
}

fn status(st: &DesktopState) -> Value {
    pane(st, A)
        .said
        .borrow()
        .iter()
        .rev()
        .find(|m| m["kind"] == "live")
        .map(|m| m["now"]["status"].clone())
        .unwrap_or_default()
}

#[test]
fn permission_denial_grant_and_revoke_follow_the_server_not_the_page() {
    let (mut st, mut rx) = connected();
    let page = watch(&mut st);
    let calls = requests(&mut rx);
    assert!(
        matches!(&calls[0].1, Request::Follow { connection, live, .. } if connection == "first" && live[A].version == 1 && live[A].page == page)
    );
    event(&mut st, "live", json!({"page":page, "status":"permission"}));
    assert!(pane(&st, A).wants());
    say(&mut st, json!({"kind":"allow", "channel": CHANNEL, "page":page}));
    st.answer_live(A, page + 1, true);
    pane(&st, A).seen.set(None);
    st.answer_live(A, page, true);
    pane(&st, A).seen.set(Some(Place::Right));
    st.answer_live(A, page, false);
    assert_eq!(status(&st), "denied");
    assert!(requests(&mut rx).is_empty());
    st.live_menu(A, page, false);
    st.answer_live(A, page, true);
    let grant = requests(&mut rx);
    assert!(matches!(&grant[0].1, Request::AllowLive { id, version:1, topics } if id == A && topics == &["agents","usage","events"]));
    st.pane_result(grant[0].0, Ok(Box::new(Reply::Acknowledged)));
    assert_ne!(status(&st), "online", "HTTP success cannot grant data");
    let snapshot = json!({"page":page,"status":"online","epoch":"a","full":true,"seq":1,"set":{"agents":[{"id":1}],"usage":[]},"drop":{},"events":[]});
    event(&mut st, "live", snapshot.clone());
    assert_eq!(pane(&st, A).said.borrow().last().unwrap()["now"], snapshot);
    st.live_menu(A, page, true);
    let revoke = requests(&mut rx);
    assert!(matches!(&revoke[0].1,Request::RevokeLive { id } if id == A));
    event(&mut st, "live", snapshot.clone());
    assert_eq!(status(&st), "denied");
    st.pane_result(revoke[0].0, Ok(Box::new(Reply::Acknowledged)));
    event(&mut st, "live", snapshot);
    assert_eq!(status(&st), "denied", "late snapshot after DELETE");
    st.follow_widgets(1.0);
    let current = pane(&st, A).subscription.as_ref().unwrap().page();
    assert_ne!(page, current);
    event(&mut st, "live", json!({"page":current,"status":"permission"}));
    assert!(!pane(&st, A).subscription.as_ref().unwrap().asking);
    event(&mut st, "live", json!({"page":current,"status":"online"}));
    assert_eq!(status(&st), "online", "grant in another tab");
    event(&mut st, "live", json!({"page":current,"status":"denied"}));
    assert_eq!(status(&st), "denied", "revocation in another tab");
}

#[test]
fn replacing_or_ending_a_subscription_fences_responses_from_its_predecessor() {
    let (mut st, mut rx) = connected();
    let old = watch(&mut st);
    requests(&mut rx);
    event(&mut st, "live", json!({"page":old,"status":"online"}));
    st.widget_stream_changed();
    st.confirm_widget_connection("new");
    st.follow_widgets(1.0);
    let calls = requests(&mut rx);
    let Request::Follow {
        live, connection, fresh, ..
    } = &calls[0].1
    else {
        panic!("follow")
    };
    let new = live[A].page;
    assert!(old != new && connection == "new" && fresh == &[A]);
    event(&mut st, "live", json!({"page":old,"status":"online"}));
    assert_eq!(status(&st), "offline");
    event(&mut st, "live", json!({"page":new,"status":"permission"}));
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":["jobs"]}));
    st.answer_live(A, new, true);
    assert!(requests(&mut rx).is_empty(), "a button for old topics cannot approve new ones");
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":[]}));
    st.follow_widgets(2.0);
    assert!(matches!(&requests(&mut rx)[0].1,Request::Follow { live, ids, .. } if live.is_empty() && ids == &[A]));
    st.close_pane(A);
    st.follow_widgets(3.0);
    assert!(matches!(&requests(&mut rx)[0].1,Request::Follow { ids, .. } if ids.is_empty()));
}

#[test]
fn an_ordinary_page_cannot_request_live_and_a_live_page_cannot_publish() {
    let (mut st, mut rx) = connected();
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":["agents"]}));
    assert!(pane(&st, A).subscription.is_none());
    watch(&mut st);
    let follow = requests(&mut rx)[0].0;
    st.pane_result(follow, failed(404));
    assert_eq!(status(&st), "unsupported");
    assert!(pane(&st, A).live);
    for mut msg in [
        json!({"kind":"presence-set","json":"42"}),
        json!({"kind":"change","id":"1","revision":4,"ops":[["s",["a"],1]]}),
        json!({"kind":"error","source":"console","text":"private"}),
        json!({"kind":"drafts","value":{"drafts":[{"words":"private"}]}}),
        json!({"kind":"memory","json":"42"}),
    ] {
        msg["channel"] = json!(CHANNEL);
        say(&mut st, msg);
    }
    st.tick_panes(1.0, &mut Tx::default());
    assert!(requests(&mut rx).is_empty());
    assert!(st.panes.memory.get(A, Some("1:hash")).is_null(), "no writes without permission");
    assert!(st.panes.memory.get(A, None).is_null());
    let p = st.pane_mut(A).unwrap();
    p.carry = Some(json!({"drafts":["private"]}));
    p.drop_page();
    assert!(p.subscription.is_none() && p.carry.is_none() && p.drafts.is_null());
}

#[test]
fn revocation_survives_topic_changes_reconnect_closure_and_another_account() {
    let (mut st, mut rx) = connected();
    let page = watch(&mut st);
    requests(&mut rx);
    event(&mut st, "live", json!({"page":page,"status":"online"}));
    say(&mut st, json!({"channel":CHANNEL,"kind":"memory","json":"42"}));
    assert_eq!(st.panes.memory.get(A, Some("1:hash")), 42);
    st.live_menu(A, page, true);
    let delete = requests(&mut rx)[0].0;
    assert_eq!(st.revoke_failed(A), Some(false));
    assert!(st.panes.memory.get(A, Some("1:hash")).is_null());
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":["usage"]}));
    st.follow_widgets(1.0);
    assert!(matches!(&requests(&mut rx)[0].1, Request::Follow { live, .. } if live.is_empty()));
    st.widget_stream_changed();
    st.confirm_widget_connection("second");
    st.follow_widgets(2.0);
    assert!(matches!(&requests(&mut rx)[0].1, Request::Follow { live, .. } if live.is_empty()));
    let changed = pane(&st, A).subscription.as_ref().unwrap().page();
    event(&mut st, "live", json!({"page":changed,"status":"online"}));
    assert_ne!(status(&st), "online");
    st.close_pane(A);
    assert!(st.pane_result(delete, failed(503)).is_none());
    assert_eq!(st.revoke_failed(A), Some(true));
    let saved = st.kept_widgets();
    assert_eq!(saved.revoking, [A]);
    let (mut restarted, _rx) = connected();
    restarted.close_all_panes();
    restarted.restore_widgets(saved);
    assert_eq!(restarted.revoke_failed(A), Some(true));
    st.close_all_panes();
    st.app.user.id = "bob".into();
    assert_eq!(st.revoke_failed(A), None);
    st.app.user.id = "alice".into();
    assert_eq!(st.revoke_failed(A), Some(true));
    st.retry_revoke(A);
    st.retry_revoke(A);
    let retry = requests(&mut rx);
    assert_eq!(retry.len(), 1);
    assert!(matches!(&retry[0].1, Request::RevokeLive { id } if id == A));
    st.pane_result(retry[0].0, Ok(Box::new(Reply::Acknowledged)));
    assert_eq!(st.revoke_failed(A), None);
    assert!(st.kept_widgets().revoking.is_empty());
}

#[test]
fn failed_revoke_blocks_changed_topics_until_a_fresh_follow_after_retry() {
    let (mut st, mut rx) = connected();
    let page = watch(&mut st);
    requests(&mut rx);
    event(&mut st, "live", json!({"page":page,"status":"online"}));
    st.live_menu(A, page, true);
    let ticket = requests(&mut rx)[0].0;
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":["jobs"]}));
    st.pane_result(ticket, failed(500));
    let old = pane(&st, A).subscription.as_ref().unwrap().page();
    event(&mut st, "live", json!({"page":old,"status":"online"}));
    assert_eq!(status(&st), "denied");
    st.live_menu(A, old, false);
    st.answer_live(A, old, true);
    assert!(requests(&mut rx).is_empty());
    st.retry_revoke(A);
    let retry = requests(&mut rx)[0].0;
    st.pane_result(retry, Ok(Box::new(Reply::Acknowledged)));
    st.follow_widgets(3.0);
    let calls = requests(&mut rx);
    assert!(matches!(&calls[0].1, Request::Follow { live, .. } if live[A].topics == ["jobs"] && live[A].page != old));
    event(&mut st, "live", json!({"page":old,"status":"online"}));
    assert_eq!(status(&st), "denied");
}

fn start_memory_check(st: &mut DesktopState, rx: &mut Commands, hash: &str) -> u64 {
    st.pane_mut(A).unwrap().drop_page();
    st.start_pane(A);
    let ticket = requests(rx).into_iter().find(|(_, r)| matches!(r, Request::Frame { .. })).unwrap().0;
    st.pane_result(ticket, Ok(Box::new(Reply::Frame {
        detail: Box::new(detail()), version: 1,
        path: String::new(), html: String::new(), csp: String::new(), live: Some(hash.into()),
        state: State { revision: 9, value: json!({}) },
    })));
    st.follow_widgets(2.0);
    let calls = requests(rx);
    let Request::Follow { live, .. } = &calls[0].1 else { panic!("follow for the cache") };
    assert_eq!(live[A].topics, ["agents", "usage", "events", "jobs"]);
    live[A].page
}

#[test]
fn cached_live_data_requires_the_full_topic_union_and_a_fresh_online_answer() {
    let (mut st, mut rx) = connected();
    let first = watch(&mut st);
    event(&mut st, "live", json!({"page":first,"status":"online"}));
    say(&mut st, json!({"channel":CHANNEL,"kind":"live","topics":["jobs"]}));
    st.follow_widgets(1.0);
    let jobs = pane(&st, A).subscription.as_ref().unwrap().page();
    event(&mut st, "live", json!({"page":jobs,"status":"online"}));
    say(&mut st, json!({"channel":CHANNEL,"kind":"memory","json":"42"}));
    let old = start_memory_check(&mut st, &mut rx, "hash");
    assert!(st.panes.list[0].checking_memory());
    assert!(st.panes.list[0].take_memory(&st.panes.memory).is_null());
    let ticket = st.panes.feed.ticket.unwrap();
    st.pane_result(ticket, failed(503));
    assert_eq!(st.panes.memory.get(A, Some("1:hash")), 42);
    st.widget_stream_changed();
    st.confirm_widget_connection("second");
    st.follow_widgets(6.0);
    let calls = requests(&mut rx);
    let Request::Follow { live, .. } = &calls[0].1 else { panic!("retry") };
    event(&mut st, "live", json!({"page":old,"status":"online"}));
    assert!(st.panes.list[0].checking_memory());
    event(&mut st, "live", json!({"page":live[A].page,"status":"online"}));
    assert_eq!(st.panes.list[0].take_memory(&st.panes.memory), 42);
    let page = start_memory_check(&mut st, &mut rx, "hash");
    event(&mut st, "live", json!({"page":page,"status":"permission"}));
    assert!(!st.panes.list[0].checking_memory());
    assert!(st.panes.list[0].take_memory(&st.panes.memory).is_null());
    assert!(st.panes.memory.get(A, Some("1:hash")).is_null());
}

#[test]
fn ready_presence_and_state_are_for_this_person_and_do_not_regress() {
    let (mut st, mut rx) = connected();
    st.follow_widgets(1.0);
    requests(&mut rx);
    event(
        &mut st,
        "ready",
        json!({"presence":[{"personId":"alice","name":"Alice","value":1},{"personId":"bob","name":"Bob"}],"state":{"revision":9,"value":{"a":2}}}),
    );
    assert_eq!(pane(&st, A).people[0]["person"], "alice");
    assert_eq!(pane(&st, A).people[0]["me"], true);
    assert_eq!(pane(&st, A).people[1]["me"], false);
    event(&mut st, "state", json!({"revision":8,"value":{}}));
    assert_eq!(pane(&st, A).shown, Some(9));
    for value in ["1", "2"] {
        say(&mut st, json!({"channel":CHANNEL,"kind":"presence-set","json":value}));
        say(&mut st, json!({"channel":CHANNEL,"kind":"error","source":"console","text":"error"}));
    }
    st.tick_panes(2.0, &mut Tx::default());
    let published = requests(&mut rx);
    assert!(matches!(&published[0].1,Request::Presence { value, .. } if value == 2));
    assert!(matches!(&published[1].1,Request::Errors { errors, .. } if errors.len() == 1));
    event(&mut st, "closed", json!({}));
    assert!(st.panes.list.is_empty());
}
