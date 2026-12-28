use super::*;
use crate::worker::{BackendCommand, BackendEvent, WidgetError};
use pp_protocol::{
    ClientEntry,
    client::widgets::{Detail, Reply},
};
use pp_state::{ActiveModal, ConnectionStatus};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{self, UnboundedReceiver};

#[cfg(target_os = "linux")]
mod live;

struct Native {
    rt: Runtime<DesktopState>,
    commands: UnboundedReceiver<BackendCommand>,
    events: std::sync::mpsc::Sender<BackendEvent>,
}

const ID: &str = "thg_1";
fn detail_for(admin: bool) -> Box<Detail> {
    serde_json::from_value(json!({
        "thing":{"id":ID,"name":"Checklist","ownerId":"u1","ownerName":"Alice","scope":"private","revision":5,"newestVersion":2},
        "versions":[{"version":1,"by":"Alice","size":15},{"version":2,"by":"Alice","size":21}],
        "access":{"role":if admin {"admin"} else {"viewer"},"capabilities":{"read":true,"write":admin,"admin":admin}}
    })).unwrap()
}

impl Native {
    fn new() -> Self {
        let (tx, commands) = mpsc::unbounded_channel();
        let (events, rx) = std::sync::mpsc::channel();
        let mut st = DesktopState::new_with_demo(Some(tx), Some(rx), true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.user.id = "u1".into();
        st.app.server_url = "https://pocket.example".into();
        st.confirm_widget_connection("first");
        let rt = Runtime::new(st, crate::ui::render_root, (900., 700.), Env::new(true, 1.));
        Self {
            rt,
            commands,
            events,
        }
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.rt.frame(0.25);
        }
    }
    fn has(&self, key: &str) -> bool {
        self.rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }
    fn click(&mut self, key: &str) {
        self.rt.update(|_, tx| tx.scroll_into_view(key.to_owned()));
        self.settle();
        let e = self
            .rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key} {:?}", self.rt.state.widgets.error));
        assert!(
            e.focusable && e.target[2] >= 24. && e.target[3] >= 24.,
            "{key} {:?}",
            e.target
        );
        self.rt.click(key);
        self.settle();
    }
    fn take(&mut self) -> (uuid::Uuid, Request) {
        while let Ok(cmd) = self.commands.try_recv() {
            if let BackendCommand::Widget { ticket, request, .. } = cmd {
                return (ticket, *request);
            }
        }
        panic!(
            "missing widget command, error {:?}",
            self.rt.state.widgets.error
        )
    }
    fn tick(&mut self, now: f64) {
        self.rt.update(move |s, tx| {
            crate::poll(s, now, tx);
        });
        self.settle();
    }
    fn deliver(&mut self, event: BackendEvent) {
        self.events.send(event).unwrap();
        self.tick(self.rt.state.now_secs);
    }
    fn reply(&mut self, result: Result<Reply, WidgetError>) -> Request {
        let (ticket, req) = self.take();
        self.deliver(BackendEvent::Widget {
            ticket,
            result: result.map(Box::new),
        });
        req
    }
    fn opened(&mut self, version: u64, admin: bool) {
        assert!(matches!(
            self.reply(Ok(Reply::Open {
                detail: detail_for(admin),
                version,
                html: "<b>Hi</b>".into()
            })),
            Request::Open { .. }
        ));
        assert!(matches!(
            self.reply(Ok(Reply::Poll {
                detail: detail_for(admin),
                state: serde_json::from_value(json!({"value":{"count":3},"revision":8})).unwrap(),
                people: vec![serde_json::from_value(json!({"name":"Ada"})).unwrap()]
            })),
            Request::Poll { .. }
        ));
        assert!(self.has("widget-run"));
        assert!(self.rt.elements().iter().any(|e| {
            e.text
                .as_deref()
                .is_some_and(|v| v.contains("Live viewers: Ada"))
        }));
    }
}

fn access(revision: u64) -> Reply {
    let mut detail = detail_for(true);
    detail.thing.revision = revision;
    Reply::Access {
        detail,
        grants: serde_json::from_value(json!([
            {"personId":"p1","name":"Ada","role":"viewer","owner":false},
            {"personId":"p2","name":"Ada","role":"viewer","owner":false}
        ]))
        .unwrap(),
        shares: serde_json::from_value(json!([
            {"token":"a".repeat(32),"version":2,"expiresAt":1700000000000u64},
            {"token":"b".repeat(32)}
        ]))
        .unwrap(),
    }
}

fn sharing_widget() -> Native {
    let mut n = Native::new();
    n.rt.update(|s, _| s.open_widget(ID.into(), None));
    n.opened(2, true);
    n.click("widget-share");
    assert!(matches!(n.reply(Ok(access(5))), Request::Access { .. }));
    n
}

#[test]
fn widget_share_access_labels_expiry_and_https_only_actions() {
    let mut n = sharing_widget();
    let elements = n.rt.elements();
    for expected in [
        "Link 1 · v2 · Expires 2023-11-14 22:13 UTC",
        "Link 2 · Latest · Until revoked",
    ] {
        assert!(
            elements.iter().any(|e| e.text.as_deref() == Some(expected)),
            "{expected}"
        );
    }
    for (key, expected) in [
        ("widget-copy-link-0", "Copy link 1"),
        ("widget-copy-link-1", "Copy link 2"),
        ("widget-revoke-0", "Revoke link 1"),
        ("widget-revoke-1", "Revoke link 2"),
        ("widget-grant-p1-none", "Remove grant for Ada (p1)"),
        ("widget-grant-p2-none", "Remove grant for Ada (p2)"),
        ("widget-grant-p1-admin", "Set admin access for Ada (p1)"),
    ] {
        let e = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap();
        assert_eq!(e.accessible_name.as_deref(), Some(expected), "{key}");
    }
    n.rt.update(|s, _| {
        s.app.server_url = "http://pocket.example".into();
        s.confirm_widget_connection("second");
    });
    n.settle();
    assert!(!n.has("widget-copy-link-0") && n.has("widget-revoke-0"));
    n.click("widget-back");
    n.reply(Ok(Reply::Open {
        detail: detail_for(true),
        version: 2,
        html: "HTML".into(),
    }));
    // Only the browser needs HTTPS for a widget.
    assert!(n.has("widget-history") && n.has("widget-run") == crate::webview::AVAILABLE);
}

#[test]
fn widget_share_defaults_to_one_day_and_opt_in_can_follow_future_versions() {
    let mut n = sharing_widget();
    n.click("widget-link");
    assert!(matches!(
        n.reply(Ok(Reply::AccessUpdated)),
        Request::Share { version: Some(2), hours: Some(24), .. }
    ));
    n.reply(Ok(access(5)));
    for (name, hours) in [("Week", Some(168)), ("Month", Some(720)), ("Never", None)] {
        n.click(&format!("widget-expiry-{name}"));
        assert_eq!(n.rt.state.widgets.expiry.hours(), hours);
    }
    n.click("widget-public-follow-true");
    n.click("widget-link");
    assert!(matches!(n.take().1, Request::Share { version: None, hours: None, .. }));
}

#[test]
fn widget_share_preserves_edits_and_revision_until_explicit_discard() {
    let mut n = sharing_widget();
    let session = n.rt.state.app.active_session.unwrap();
    n.rt.update(|s, _| s.widgets.title.replace_text("Draft"));
    n.click("widget-scope-session");
    let check_draft = |n: &Native| {
        let w = &n.rt.state.widgets;
        assert_eq!(w.page, Page::Share);
        assert_eq!(w.title.text, "Draft");
        assert_eq!(w.scope, "session");
        assert_eq!(w.scope_session, Some(session));
        assert_eq!(w.share_revision, Some(5));
    };
    n.click("widget-apply");
    assert!(matches!(
        n.reply(Err("Timed out".into())),
        Request::Update { revision: 5, .. }
    ));
    check_draft(&n);
    assert_eq!(n.rt.state.widgets.error.as_deref(), Some("Timed out"));
    n.click("widget-link");
    assert!(matches!(
        n.reply(Ok(Reply::AccessUpdated)),
        Request::Share { .. }
    ));
    n.reply(Err("Lost refresh".into()));
    check_draft(&n);
    n.click("widget-access-retry");
    n.reply(Ok(access(5)));
    check_draft(&n);
    n.click("widget-apply");
    assert!(matches!(
        n.reply(Err(WidgetError {
            status: Some(409),
            message: "Conflict".into()
        })),
        Request::Update { revision: 5, .. }
    ));
    assert!(matches!(n.reply(Ok(access(6))), Request::Access { .. }));
    check_draft(&n);
    assert!(!n.has("widget-apply"));
    n.click("widget-grant-p1-editor");
    assert!(matches!(
        n.reply(Ok(Reply::AccessUpdated)),
        Request::Grant { .. }
    ));
    n.reply(Ok(access(7)));
    check_draft(&n);
    n.click("widget-discard");
    assert_eq!(n.rt.state.widgets.title.text, "Checklist");
    assert_eq!(n.rt.state.widgets.scope, "private");
    assert!(n.has("widget-apply"));
    n.click("widget-link");
    n.reply(Err(WidgetError {
        status: Some(403),
        message: "Revoked".into(),
    }));
    assert!(n.rt.state.widgets.detail.is_none() && n.rt.state.widgets.shares.is_empty());
}

#[test]
fn widget_stale_revoke_refreshes_links_without_rebasing_share_edits() {
    let mut n = sharing_widget();
    let session = n.rt.state.app.active_session.unwrap();
    n.rt.update(|s, _| s.widgets.title.replace_text("Draft"));
    n.click("widget-scope-session");
    n.click("widget-revoke-0");
    assert!(matches!(
        n.reply(Err(WidgetError {
            status: Some(404),
            message: "No such share".into(),
        })),
        Request::Revoke { token, .. } if token == "a".repeat(32)
    ));
    let mut refreshed = access(6);
    if let Reply::Access { shares, .. } = &mut refreshed {
        shares.remove(0);
    }
    assert!(matches!(n.reply(Ok(refreshed)), Request::Access { id } if id == ID));
    let w = &n.rt.state.widgets;
    assert_eq!(w.page, Page::Share);
    assert_eq!(w.shares.len(), 1);
    assert_eq!(w.shares[0].token, "b".repeat(32));
    assert_eq!(w.title.text, "Draft");
    assert_eq!(w.scope, "session");
    assert_eq!(w.scope_session, Some(session));
    assert_eq!(w.share_revision, Some(5));
    assert!(n.has("widget-share-conflict") && !n.has("widget-apply"));
}

#[test]
fn widget_share_clears_draft_when_access_refresh_confirms_missing_widget() {
    let mut n = sharing_widget();
    n.rt.update(|s, _| s.widgets.title.replace_text("Draft"));
    n.click("widget-revoke-0");
    let missing = || {
        Err(WidgetError {
            status: Some(404),
            message: "No such thing".into(),
        })
    };
    assert!(matches!(n.reply(missing()), Request::Revoke { .. }));
    assert!(matches!(n.reply(missing()), Request::Access { .. }));
    let w = &n.rt.state.widgets;
    assert_eq!(w.page, Page::Library);
    assert!(w.detail.is_none() && w.shares.is_empty() && w.grants.is_empty());
    assert!(w.title.text.is_empty() && w.share_revision.is_none());
    assert_eq!(w.error.as_deref(), Some("No such thing"));
}

#[test]
fn widget_public_link_limit_remains_visible_after_refresh_without_edits() {
    let mut n = sharing_widget();
    let message = "One widget keeps 100 shares at most.";
    n.click("widget-link");
    assert!(matches!(
        n.reply(Err(WidgetError {
            status: Some(409),
            message: message.into(),
        })),
        Request::Share { .. }
    ));
    assert!(matches!(n.reply(Ok(access(6))), Request::Access { .. }));
    assert_eq!(n.rt.state.widgets.share_revision, Some(6));
    assert!(
        n.rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(message))
    );
    n.click("widget-revoke-0");
    assert!(n.rt.state.widgets.error.is_none());
}

#[test]
fn widget_poll_timer_is_relative_to_reply_and_stops_on_revocation() {
    let mut n = Native::new();
    n.rt.update(|s, _| s.open_widget(ID.into(), None));
    n.tick(10.);
    n.opened(2, true);
    let quiet = |n: &mut Native| {
        while let Ok(cmd) = n.commands.try_recv() {
            assert!(!matches!(cmd, BackendCommand::Widget { .. }));
        }
    };
    n.tick(15.99);
    quiet(&mut n);
    n.tick(16.);
    let (ticket, request) = n.take();
    assert!(matches!(request, Request::Poll { id } if id == ID));
    n.tick(27.);
    quiet(&mut n);
    n.deliver(BackendEvent::Widget {
        ticket,
        result: Ok(Box::new(Reply::Poll {
            detail: detail_for(false),
            state: serde_json::from_value(json!({"value":{"count":4},"revision":9})).unwrap(),
            people: vec![],
        })),
    });
    assert!(!n.has("widget-share") && n.rt.state.widgets.people.is_empty());
    assert_eq!(n.rt.state.widgets.state.as_ref().unwrap().revision, 9);
    n.tick(32.99);
    quiet(&mut n);
    n.tick(33.);
    assert!(matches!(
        n.reply(Err(WidgetError {
            status: Some(404),
            message: "Revoked".into()
        })),
        Request::Poll { .. }
    ));
    let w = &n.rt.state.widgets;
    assert!(w.detail.is_none() && w.html.text.is_empty() && w.state.is_none());
    assert!(!n.has("widget-run"));
    n.tick(50.);
    quiet(&mut n);
}

#[test]
fn widget_reconnect_reopens_pinned_view_and_does_not_replay_changes() {
    let mut n = Native::new();
    n.rt.update(|s, _| s.open_widget(ID.into(), Some(1)));
    n.opened(1, true);
    n.tick(6.);
    let (ticket, poll) = n.take();
    assert!(matches!(poll, Request::Poll { .. }));
    n.rt.state.app.connection = ConnectionStatus::Disconnected;
    n.tick(7.);
    assert!(n.rt.state.widgets.people.is_empty());
    n.deliver(BackendEvent::Widget {
        ticket,
        result: Err("late".into()),
    });
    assert!(n.rt.state.widgets.error.is_none());
    n.rt.state.app.connection = ConnectionStatus::Connected {
        url: n.rt.state.app.server_url.clone(),
    };
    n.tick(8.);
    assert!(matches!(
        n.reply(Ok(Reply::Open {
            detail: detail_for(true),
            version: 1,
            html: "first".into()
        })),
        Request::Open {
            version: Some(1),
            ..
        }
    ));
    assert!(matches!(n.take().1, Request::Poll { .. }));
    n.click("widget-share");
    n.reply(Ok(access(5)));
    n.rt.update(|s, _| s.widgets.title.replace_text("Unsent"));
    n.tick(25.);
    n.click("widget-apply");
    assert!(matches!(n.take().1, Request::Update { .. }));
    n.rt.state.app.connection = ConnectionStatus::Disconnected;
    n.tick(26.);
    n.rt.state.app.connection = ConnectionStatus::Connected {
        url: n.rt.state.app.server_url.clone(),
    };
    n.tick(27.);
    assert!(matches!(n.reply(Ok(access(5))), Request::Access { .. }));
    assert_eq!(n.rt.state.widgets.title.text, "Unsent");
    assert!(n.has("widget-apply"));
}

#[test]
fn widget_library_native_navigation_and_permissions() {
    let mut n = Native::new();
    n.rt.update(|s, _| s.run_named_action("widgets"));
    n.settle();
    assert!(matches!(
        n.reply(Ok(Reply::List(vec![detail_for(true).thing]))),
        Request::List
    ));
    n.click("widget-row-thg_1");
    n.opened(2, true);
    n.click("widget-history");
    n.click("widget-version-1");
    n.opened(1, true);
    assert_eq!(n.rt.state.widgets.pinned, Some(1));
    assert!(!n.has("widget-edit"));
    n.click("widget-latest");
    n.opened(2, true);
    n.click("widget-edit");
    n.rt.update(|s, _| s.widgets.html.replace_text("<h1>change</h1>"));
    n.settle();
    n.click("widget-save");
    assert!(matches!(
        n.reply(Err("Conflict".into())),
        Request::Write { expected: 2, .. }
    ));
    assert_eq!(n.rt.state.widgets.html.text, "<h1>change</h1>");
    n.click("widget-cancel");
    n.opened(2, true);
    n.click("widget-share");
    assert!(matches!(
        n.reply(Ok(Reply::Access {
            detail: detail_for(true),
            grants: vec![],
            shares: vec![]
        })),
        Request::Access { .. }
    ));
    n.click("widget-scope-shared");
    n.click("widget-apply");
    assert!(
        matches!(n.reply(Ok(Reply::SettingsUpdated)), Request::Update{scope,revision:5,..} if scope=="shared")
    );
    n.reply(Ok(Reply::Access {
        detail: detail_for(true),
        grants: vec![],
        shares: vec![],
    }));
    n.click("widget-back");
    n.opened(2, true);
    n.click("widget-delete");
    assert!(n.has("widget-delete-confirm"));
    n.click("widget-keep");
    n.opened(2, false);
    assert!(!n.has("widget-delete") && !n.has("widget-share") && !n.has("widget-edit"));
    n.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    n.settle();
    assert_ne!(n.rt.state.app.active_modal, Some(ActiveModal::Widgets));
}

#[test]
fn widget_create_send_and_retry_in_native_runtime() {
    let mut n = Native::new();
    n.rt.update(|s, _| s.open_widgets());
    n.settle();
    n.reply(Ok(Reply::List(vec![])));
    n.click("widget-new");
    n.rt.paste("Checklist");
    n.settle();
    assert_eq!(n.rt.state.widgets.title.text, "Checklist");
    let tab = |n: &mut Native| {
        n.rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::NONE,
        });
        n.settle();
    };
    tab(&mut n);
    assert_eq!(n.rt.presented_focus_key(), Some("widget-counter"));
    tab(&mut n);
    assert!(n.rt.state.widgets.html.focused);
    n.rt.paste("<b>Hi</b>");
    n.settle();
    assert_eq!(n.rt.state.widgets.html.text, "<b>Hi</b>");
    assert!(!n.has("widget-counter"));
    n.click("widget-save");
    assert!(matches!(
        n.reply(Ok(Reply::Saved(ID.into()))),
        Request::Create { name, html } if name == "Checklist" && html == "<b>Hi</b>"
    ));
    n.opened(2, true);
    n.click("widget-send");
    n.rt.paste("{\"count\":7}");
    n.settle();
    n.click("widget-send-confirm");
    let Request::Send {
        key,
        version: 2,
        session,
        ..
    } = n.reply(Err("Lost reply".into()))
    else {
        panic!()
    };
    assert_eq!(Some(session), n.rt.state.app.active_session);
    n.click("widget-send-confirm");
    assert!(matches!(n.reply(Ok(Reply::Sent)),Request::Send{key:retry,..} if retry==key));
    assert!(n.rt.state.app.active_modal.is_none());
}

#[test]
fn widget_late_results_and_offline_library() {
    let mut n = Native::new();
    n.rt.update(|s, _| s.open_widgets());
    let (ticket, _) = n.take();
    n.rt.update(move |s, _| {
        s.open_widget(ID.into(), None);
        s.take_backend_event(BackendEvent::Widget {
            ticket,
            result: Err("late".into()),
        });
    });
    n.settle();
    assert!(n.rt.state.widgets.error.is_none());
    n.opened(2, true);
    n.rt.update(|s, _| s.app.demo_mode = true);
    n.settle();
    assert!(!n.has("widget-run") && !n.has("widget-edit"));
    n.click("widget-all");
    assert!(!n.has("widget-new"));
    assert!(
        n.rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Offline")))
    );
}

#[test]
fn widget_transcript_send_and_tool_action_reopen_when_folded() {
    let mut n = Native::new();
    n.rt.update(|s,_|{
        s.app.fold_activity=true;
        let room=s.app.rooms.get_mut(&s.app.active_session.unwrap()).unwrap();
        let header = room.header.clone();
        *room = pp_state::RoomState { header, ..Default::default() };
        for data in [
            json!({"kind":"assistant","id":1,"blocks":[{"type":"toolCall","id":"w1","name":"widget","args":{"action":"make","name":"Checklist"}}]}),
            json!({"kind":"toolResult","id":2,"callId":"w1","name":"widget","details":{"thing":ID,"version":1,"name":"Checklist"}}),
            json!({"kind":"widgetSend","id":3,"thing":ID,"name":"Checklist","version":2,"by":"u1","byName":"Ada","json":"{\"count\":7}"})
        ] {
            let entry:ClientEntry=serde_json::from_value(data).unwrap();
            room.order.push(entry.id());room.entries.insert(entry.id(),entry);
        }
    });
    n.settle();
    let keys =
        n.rt.elements()
            .into_iter()
            .filter_map(|e| e.key)
            .collect::<Vec<_>>();
    let tool = keys
        .iter()
        .find(|k| k.ends_with("widget-open-2"))
        .expect("tool opens even when folded");
    let sent = keys
        .iter()
        .find(|k| k.ends_with("widget-send-3-open"))
        .expect("send card");
    n.click(tool);
    n.opened(1, false);
    n.click("modal-close-All Widgets");
    n.click(sent);
    n.opened(2, false);
    n.click("modal-close-All Widgets");
    n.click(&format!("{tool}-run"));
    assert_ne!(n.rt.state.app.active_modal, Some(ActiveModal::Widgets));
    if crate::webview::AVAILABLE {
        assert!(matches!(n.take().1, Request::Frame { version: Some(1), id } if id == ID));
    } else {
        assert!(std::iter::from_fn(|| n.commands.try_recv().ok()).any(|command| {
            matches!(command, BackendCommand::OpenInWebApp { target, .. } if target.starts_with("/?widget=thg_1&version=1"))
        }));
    }
}
