use super::*;
use crate::worker::{BackendCommand, BackendEvent};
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
    clock: f64,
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
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.user.id = "u1".into();
        st.app.server_url = "https://pocket.example".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        let rt = Runtime::new(st, crate::ui::render_root, (900., 700.), Env::new(true, 1.));
        Self {
            rt,
            commands,
            clock: 0.,
        }
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.clock += 0.25;
            self.rt.frame(self.clock);
        }
    }
    fn has(&self, key: &str) -> bool {
        self.rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }
    fn click(&mut self, key: &str) {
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
            if let BackendCommand::Widget { ticket, request } = cmd {
                return (ticket, *request);
            }
        }
        panic!(
            "missing widget command, error {:?}",
            self.rt.state.widgets.error
        )
    }
    fn reply(&mut self, result: Result<Reply, String>) -> Request {
        let (ticket, req) = self.take();
        self.rt.update(move |s, _| {
            s.take_backend_event(BackendEvent::Widget {
                ticket,
                result: result.map(Box::new),
            })
        });
        self.settle();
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
        matches!(n.reply(Ok(Reply::AccessUpdated)), Request::Update{scope,revision:5,..} if scope=="shared")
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
    n.rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::NONE,
    });
    n.settle();
    n.rt.paste("<b>Hi</b>");
    n.settle();
    assert_eq!(n.rt.state.widgets.html.text, "<b>Hi</b>");
    n.click("widget-save");
    assert!(
        matches!(n.reply(Ok(Reply::Saved(ID.into()))),Request::Create{name,..} if name=="Checklist")
    );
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
}
