use super::*;
use crate::worker::BackendCommand;
use pp_state::{LauncherItemKind, query_launcher_with_widgets};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{self, UnboundedReceiver};

fn state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut s = DesktopState::new_with_demo(Some(tx), None, true);
    s.apply_scene("chat");
    s.app.demo_mode = false;
    s.app.user.role = "owner".into();
    s.app.user.id = "alice".into();
    s.app.server_url = "https://pocket.example".into();
    s.confirm_widget_connection("first");
    s.app.active_room_mut().unwrap().live.busy = false;
    (s, rx)
}

fn list() -> Reply {
    let names = [
        "Shared Counter",
        "Counter 2",
        "Counter 3",
        "My Count[er]\\ @a.rs",
        "Discount",
    ];
    Reply::List(
        names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                serde_json::from_value(json!({
                    "id": format!("thg_{i}"), "name": name, "ownerId":"alice", "ownerName":"Alice",
                    "scope":"private", "revision":1, "newestVersion":1
                }))
                .unwrap()
            })
            .collect(),
    )
}

fn widget_cmd(rx: &mut UnboundedReceiver<BackendCommand>) -> (Uuid, Request) {
    std::iter::from_fn(|| rx.try_recv().ok())
        .find_map(|cmd| match cmd {
            BackendCommand::Widget { ticket, request, .. } => Some((ticket, *request)),
            _ => None,
        })
        .expect("widget request")
}

fn runtime(s: DesktopState) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(s, crate::ui::render_root, (1280., 800.), Env::new(true, 1.));
    rt.frame(0.);
    rt.frame(0.3);
    rt
}

fn has(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

#[test]
fn widget_commands_wait_for_the_new_accounts_hello_and_use_its_generation() {
    use crate::worker::{BackendEvent, HiddenToken, WidgetScope};
    use pp_protocol::ServerEvent;
    use std::sync::Arc;

    let (mut s, mut rx) = state();
    let url = s.app.server_url.clone();
    let ticket = s.load_widget_index(true).unwrap();
    widget_cmd(&mut rx);
    s.take_backend_event(BackendEvent::ConnectionStarted {
        url: url.clone(),
        token: HiddenToken("test-b".into()),
    });
    s.take_backend_event(BackendEvent::Server(ServerEvent::Connected { url: url.clone() }));
    assert!(!s.widgets_online());
    s.send_widget_command(Uuid::new_v4(), Request::RevokeLive { id: "thg_a".into() });
    assert!(!std::iter::from_fn(|| rx.try_recv().ok())
        .any(|cmd| matches!(cmd, BackendCommand::Widget { .. })));

    let scope = Arc::new(WidgetScope {
        server: url,
        person: "bob".into(),
        connection: "first".into(),
    });
    s.take_backend_event(BackendEvent::SessionHello {
        hello: serde_json::from_value(json!({
            "connection":"first", "user":{"id":"bob","name":"Bob","role":"owner"}
        })).unwrap(),
        scope: scope.clone(),
    });
    s.take_backend_event(BackendEvent::Widget { ticket, result: Ok(Box::new(list())) });
    assert!(s.widget_index.entries.is_empty());
    assert!(s.widgets_online());
    s.load_widget_index(true).unwrap();
    assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|cmd| matches!(cmd,
        BackendCommand::Widget { scope: sent, .. } if Arc::ptr_eq(&sent, &scope))));
}

#[test]
fn lookup_is_shared_throttled_scoped_and_ignores_late_replies() {
    let (mut s, mut rx) = state();
    s.restore_kept_scope();
    s.open_launcher("");
    let (ticket, request) = widget_cmd(&mut rx);
    assert!(matches!(request, Request::List));
    s.close_launcher(false);
    s.open_widgets();
    assert_eq!(s.widgets.pending, Some(ticket));
    s.widget_result(ticket, Ok(Box::new(list())));
    assert_eq!(s.widgets.items.len(), 5);
    s.note_widget_open("thg_2");
    s.note_widget_open("thg_4");
    s.toggle_widget_favorite("thg_2", "Counter 3");
    assert_eq!(
        s.widget_shortcuts()
            .map(|(it, _)| it.id.as_str())
            .collect::<Vec<_>>(),
        ["thg_2", "thg_4", "thg_0", "thg_1", "thg_3"]
    );
    assert!(s.load_widget_index(false).is_none());
    s.now_secs += 5.;
    let pending = s.load_widget_index(false).unwrap();
    s.forget_server_scope();
    s.app.user.id = "bob".into();
    s.restore_kept_scope();
    s.widget_result(pending, Ok(Box::new(list())));
    assert!(s.widget_index.entries.is_empty() && s.widget_index.bookmarks.is_empty());
    s.app.user.id = "alice".into();
    s.restore_kept_scope();
    assert!(s.widget_index.favorite("thg_2"));
    let json = serde_json::to_string(&s.to_local_prefs()).unwrap();
    let (mut restored, _rx) = state();
    restored.hydrate_from_prefs(serde_json::from_str(&json).unwrap());
    restored.restore_kept_scope();
    assert_eq!(restored.widget_index.bookmarks, s.widget_index.bookmarks);
    restored.forget_widget_shortcut("thg_2");
    assert!(!restored.widget_index.favorite("thg_2"));
    for i in 0..55 {
        restored.toggle_widget_favorite(&format!("w{i}"), "Counter");
        restored.note_widget_open(&format!("w{i}"));
    }
    assert_eq!(restored.rail_widgets().len(), 6);
    assert_eq!(restored.rail_widgets()[0].id, "w0");
    assert_eq!(restored.widget_index.bookmarks.recent.len(), 50);
    let ticket = restored.load_widget_index(true).unwrap();
    restored.widget_result(ticket, Ok(Box::new(list())));
    assert!(
        restored.rail_widgets().is_empty(),
        "deleted widgets leave the rail"
    );
    restored.toggle_widget_favorite("thg_0", "Shared Counter");
    restored.forget_widgets();
    assert!(restored.widget_index.bookmarks.is_empty());
}

#[test]
fn favorites_and_launcher_open_details_without_running_html() {
    let (mut s, mut rx) = state();
    s.open_widgets();
    let (ticket, _) = widget_cmd(&mut rx);
    s.widget_result(ticket, Ok(Box::new(list())));
    let mut rt = runtime(s);
    rt.click("widget-favorite-thg_2");
    rt.frame(0.6);
    assert!(rt.state.widget_index.favorite("thg_2"));
    rt.update(|s, _| {
        s.app.active_modal = None;
    });
    rt.frame(0.9);
    assert!(has(&rt, "rail-widget-thg_2"));
    let widget_ids = |q| {
        query_launcher_with_widgets(&rt.state.app, q, rt.state.widget_shortcuts())
            .into_iter()
            .filter_map(|it| match it.kind {
                LauncherItemKind::Widget(id) => Some(id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(widget_ids(""), ["thg_2"]);
    for query in ["@Counter", "#Counter", ">Counter"] {
        assert!(widget_ids(query).is_empty());
    }
    assert_eq!(widget_ids("Shdcntr"), ["thg_0"]);
    rt.update(|s, _| s.open_launcher("Shared Counter"));
    rt.frame(1.2);
    rt.frame(1.5);
    assert!(has(&rt, "launcher-row-0-widget:thg_0"));
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(1.8);
    assert!(!rt.state.app.launcher_open);
    assert!(matches!(widget_cmd(&mut rx).1, Request::Open { id, version: None } if id == "thg_0"));
    rt.update(|s, _| s.app.active_modal = None);
    rt.frame(2.1);
    rt.frame(2.4);
    rt.click("rail-widget-thg_2");
    assert!(matches!(widget_cmd(&mut rx).1, Request::Open { id, version: None } if id == "thg_2"));
}

#[test]
fn mentions_are_word_prefixes_capped_at_three_before_files_and_insert_safe_links() {
    let (mut s, mut rx) = state();
    s.app.active_room_mut().unwrap().files = vec!["counter.rs".into()];
    s.toggle_widget_favorite("thg_3", "My Count[er]\\ @a.rs");
    let mut rt = runtime(s);
    rt.update(|s, tx| {
        s.composer_edit.clear();
        tx.focus("composer-card-inner", false);
    });
    rt.frame(0.4);
    assert!(rt.state.composer_edit.focused);
    rt.key(KeyEvent {
        key: Key::Text("@".into()),
        mods: Mods::NONE,
    });
    rt.frame(0.6);
    let (ticket, request) = widget_cmd(&mut rx);
    assert!(matches!(request, Request::List));
    rt.update(move |s, _| s.widget_result(ticket, Ok(Box::new(list()))));
    rt.frame(0.8);
    assert!(has(&rt, "ac-file-0") && !has(&rt, "ac-file-1"));
    rt.key(KeyEvent {
        key: Key::Text("CoUn".into()),
        mods: Mods::NONE,
    });
    rt.frame(1.0);
    assert!(has(&rt, "ac-file-3") && !has(&rt, "ac-file-4"));
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::NONE,
    });
    rt.frame(1.2);
    assert_eq!(
        rt.state.composer_edit.text,
        "[My Counter &#64;a.rs](/?widget=thg_3) "
    );
    assert!(!crate::app_state::mentions_files(&rt.state.composer_edit));
    rt.update(|s, _| {
        s.composer_edit.replace_text("See @sha please");
        s.composer_edit.set_caret(8);
    });
    rt.frame(1.4);
    rt.click("ac-file-0");
    rt.frame(1.6);
    assert_eq!(
        rt.state.composer_edit.text,
        "See [Shared Counter](/?widget=thg_0) please"
    );
    assert_eq!(
        rt.state.composer_edit.focus,
        rt.state.composer_edit.text.len() - 6
    );
    rt.update(|s, _| {
        s.app.active_room_mut().unwrap().files.clear();
        s.composer_edit.replace_text("@isc");
    });
    rt.frame(1.8);
    assert!(!has(&rt, "ac-file-0"));
}

#[test]
fn counter_starter_only_fills_a_blank_create_draft() {
    let (mut s, mut rx) = state();
    s.open_widgets();
    let (ticket, _) = widget_cmd(&mut rx);
    s.widget_result(ticket, Ok(Box::new(list())));
    let mut rt = runtime(s);
    rt.click("widget-new");
    rt.frame(0.6);
    rt.click("widget-counter");
    rt.frame(0.9);
    assert_eq!(rt.state.widgets.title.text, "Shared counter");
    assert!(rt.state.widgets.html.text.contains("pi.state.change"));
    assert!(!has(&rt, "widget-counter"));
    assert!(rt.state.widgets.pending.is_none());
}
