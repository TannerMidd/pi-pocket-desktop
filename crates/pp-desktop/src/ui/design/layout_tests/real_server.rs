//! Opt-in: scripts/contract/design-live.mjs starts a disposable Pi Pocket and Chromium.
use super::*;
mod bridge;
use crate::app_state::{DesignSlot, DesignViewport};
use crate::worker::{BackendCommand, BackendEvent, DesignLiveUpdate, dispatch::execute_command};
use pp_protocol::{PocketClient, ProtocolError, ServerEvent};
use serde_json::{Value, json};
use std::{env::var, sync::Arc, time::Duration};
use tokio::{
    sync::mpsc::{self, UnboundedReceiver},
    time::timeout,
};

struct Stage {
    rt: Runtime<DesktopState>,
    client: PocketClient,
    room: u64,
    commands: UnboundedReceiver<BackendCommand>,
    events: UnboundedReceiver<BackendEvent>,
    emit: Arc<dyn Fn(BackendEvent) + Send + Sync>,
}

impl Stage {
    async fn open(role: &str, legacy: bool, id: &str) -> Self {
        let base = var(if legacy {
            "PPD_DESIGN_LEGACY"
        } else {
            "PI_POCKET_URL"
        })
        .unwrap();
        assert!(
            base.strip_prefix("http://127.0.0.1:")
                .unwrap()
                .parse::<u16>()
                .is_ok()
        );
        let token = var(if role == "owner" {
            "PI_POCKET_TOKEN"
        } else {
            "PPD_DESIGN_VIEWER"
        })
        .unwrap();
        let room = var("PPD_DESIGN_ROOM").unwrap().parse().unwrap();
        let client = PocketClient::new(base.clone(), token).unwrap();
        let (tx, commands) = mpsc::unbounded_channel();
        let (out, events) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.connection = pp_state::ConnectionStatus::Connected { url: base };
        st.app.user.role = role.into();
        st.app.active_session = Some(room);
        st.app.rooms.entry(room).or_default();
        st.app.inspector = InspectorTab::Design;
        let arts = client.get_design_artifacts(room).await.unwrap();
        st.design.selected_artifact = Some(id.into());
        st.design.selected_version =
            Some(arts.iter().find(|a| a.id == id).unwrap().latest_version());
        st.design.artifacts_by_room.insert(room, arts);
        let detail = client.get_design_detail(room, id).await.unwrap();
        st.design.detail_by_key.insert((room, id.into()), detail);
        let system = client.get_design_system(room).await.unwrap();
        st.design.system_by_room.insert(room, system);
        st.design.viewport = DesignViewport::Mobile;
        st.design.viewport_swapped = true;
        let rt = run_studio_at(st, 420., 2200.);
        Self {
            rt,
            client,
            room,
            commands,
            events,
            emit: Arc::new(move |e| {
                let _ = out.send(e);
            }),
        }
    }
    fn frame(&mut self) {
        self.rt.frame(0.1);
        self.rt.frame(0.1);
    }
    async fn dispatch(&mut self) {
        let cmd = self
            .commands
            .try_recv()
            .expect("native panel did not request a render or command");
        let server: Arc<dyn Fn(ServerEvent) + Send + Sync> =
            Arc::new(|_| panic!("unexpected server error"));
        execute_command(
            self.client.clone(),
            None,
            0,
            Default::default(),
            cmd,
            &self.emit,
            &server,
        )
        .await;
    }
    async fn receive(&mut self) -> BackendEvent {
        timeout(Duration::from_secs(12), self.events.recv())
            .await
            .expect("worker event timeout")
            .unwrap()
    }
    async fn apply(&mut self) {
        self.dispatch().await;
        let event = self.receive().await;
        match &event {
            BackendEvent::DesignRendered { result: Err(e), .. }
            | BackendEvent::DesignHitTested { result: Err(e), .. }
            | BackendEvent::DesignCheckFailed { error: e, .. } => panic!("{e}"),
            BackendEvent::DesignRendered {
                result: Ok((_, s)), ..
            } => {
                assert!(s.frame.data.is_empty() && s.frame.width > 0);
                eprintln!(
                    "PNG {}x{} {:?} {:?}",
                    s.frame.width,
                    s.frame.height,
                    s.artifact.as_ref().map(|a| (&a["id"], &a["version"])),
                    s.component.as_ref().map(|c| &c["state"])
                );
            }
            _ => {}
        }
        self.rt.update(|s, _| s.apply_backend_event(event));
        self.frame();
    }
    async fn live(&mut self, expected: &str) -> Value {
        for _ in 0..20 {
            let event = self.receive().await;
            let BackendEvent::DesignLive { update, .. } = &event else {
                panic!("unexpected non-live event")
            };
            let (name, result) = match update.as_ref() {
                DesignLiveUpdate::Frame { action, result, .. } => (action.as_str(), result.clone()),
                DesignLiveUpdate::StateSaved => ("saved", Value::Null),
                DesignLiveUpdate::FollowUp(text) => ("follow-up", json!(text)),
                DesignLiveUpdate::Closed(None) => ("closed", Value::Null),
                DesignLiveUpdate::Closed(Some(reason))
                | DesignLiveUpdate::Error(reason)
                | DesignLiveUpdate::Rejected { reason, .. } => {
                    panic!("{reason}")
                }
            };
            let done = name == expected;
            eprintln!("Live event: {name}");
            self.rt.update(|s, _| s.apply_backend_event(event));
            self.frame();
            if done {
                return result;
            }
        }
        panic!("missing {expected}")
    }
    fn pointer(&mut self, key: &str, px: f32, py: f32) {
        let [x, y, w, h] = rect_of(&self.rt, key);
        let scale = (w / 844.).min(h / 390.);
        let x = x + w / 2. + (px - 422.) * scale;
        let y = y + h / 2. + (py - 195.) * scale;
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.frame();
    }
    async fn run(&mut self) {
        self.rt.click("design-live-start");
        self.frame();
        self.dispatch().await;
        self.live("").await;
        assert!(self.rt.presented("design-live-page").is_some());
    }
}

#[tokio::test]
#[ignore = "run only with scripts/contract/design-live.mjs"]
async fn disposable_design_server() {
    let mut stage = Stage::open("owner", false, "interactive").await;
    let room = stage.room;
    stage.apply().await;
    stage.rt.click("design-pick-Comment");
    stage.frame();
    stage.pointer("design-frame-Canvas", 90., 30.);
    stage.apply().await;
    let key = (room, "interactive".to_owned(), 1);
    assert_eq!(stage.rt.state.design.tab, DesignTab::Comments);
    stage.rt.update(|s, _| {
        s.design.review_drafts.get_mut(&key).unwrap().comment =
            rune::TextEdit::new("Keep this title")
    });
    stage.frame();
    stage.rt.click("design-add-comment-submit");
    stage.apply().await;
    let detail = stage
        .client
        .get_design_detail(room, "interactive")
        .await
        .unwrap();
    assert_eq!(detail.comments[0].target.pid.as_deref(), Some("headline"));
    stage.rt.update(|s, _| s.design.tab = DesignTab::Canvas);
    stage.frame();
    assert!(stage.rt.presented("design-comment-pin-0").is_some());
    eprintln!("Comment saved and pinned to the picked heading");
    stage.run().await;
    stage.rt.click("design-live-pins");
    assert_eq!(stage.live("highlight").await["count"], 1);
    stage.rt.click("design-live-pins");
    assert_eq!(stage.live("highlight").await["count"], 0);
    stage.rt.click("design-live-mode-Pick text");
    stage.frame();
    stage.live("edit-text").await;
    stage.pointer("design-live-page", 90., 30.);
    let pick = stage.live("pick").await;
    assert_eq!(pick["textBlock"]["text"], "Counter");
    stage.rt.update(|s, _| {
        s.design.review_drafts.get_mut(&key).unwrap().after = rune::TextEdit::new("New title")
    });
    stage.frame();
    stage.rt.click("design-live-preview-text");
    assert_eq!(stage.live("edit-text").await["after"], "New title");
    stage.rt.click("design-live-revert-text");
    assert_eq!(stage.live("edit-text").await["reverted"], 1);
    stage.rt.update(|s, _| {
        s.set_design_tweak_value(
            room,
            "interactive".into(),
            "--accent".into(),
            json!("#aa5500"),
        )
    });
    stage.frame();
    stage.live("tweak-set").await;
    stage.rt.click("design-live-mode-Interact");
    stage.frame();
    stage.live("edit-text").await;
    stage.pointer("design-live-page", 100., 90.);
    stage.live("saved").await;
    stage.pointer("design-live-page", 70., 252.);
    stage.rt.key(rune::KeyEvent {
        key: rune::Key::Text("z".into()),
        mods: rune::Mods::NONE,
    });
    stage.frame();
    stage.pointer("design-live-page", 100., 150.);
    assert_eq!(stage.live("follow-up").await, "Explain count 1 z");
    assert!(stage.rt.state.composer_edit.text.is_empty());
    stage.rt.click("design-live-insert");
    assert_eq!(stage.rt.state.composer_edit.text, "Explain count 1 z");
    stage.rt.click("design-live-stop");
    stage.live("closed").await;
    let art = stage.rt.state.design.artifacts_by_room[&room]
        .iter()
        .find(|a| a.id == "interactive")
        .unwrap();
    let spec = stage
        .rt
        .state
        .design_artifact_spec(room, art, 1, DesignSlot::Canvas);
    let client = &stage.client;
    let first = client
        .create_design_session(room, &spec.request, false)
        .await
        .unwrap();
    assert!(
        first
            .snapshot
            .text_blocks
            .iter()
            .any(|b| b.text == "Count 1")
    );
    let stale = client
        .command_design_session(
            room,
            &first.session_id,
            &json!({"type":"edit-text","selector":"h1","text":"Stale"}),
            "art:stale",
        )
        .await;
    assert!(matches!(stale, Err(ProtocolError::Api { status: 409, .. })));
    client
        .stop_design_session(room, &first.session_id)
        .await
        .unwrap();
    eprintln!("Run → Stop → Run restored state; stale edit returned 409");
    bridge::check(client, room).await;
    viewer_and_fallback(&spec.request).await;
    variants_and_present().await;
}

async fn viewer_and_fallback(spec: &pp_protocol::DesignRenderRequest) {
    let mut view = Stage::open("viewer", false, "interactive").await;
    view.apply().await;
    assert!(view.rt.presented("design-live-start").is_none());
    assert!(matches!(
        view.client
            .create_design_session(view.room, spec, false)
            .await,
        Err(ProtocolError::Api { status: 404, .. })
    ));
    view.rt.update(|s, _| s.design.tab = DesignTab::Check);
    view.frame();
    view.apply().await;
    assert!(view.rt.presented("design-frame-Check").is_some());
    assert!((0..30).any(|i| {
        view.rt
            .presented(&format!("design-finding-pin-{i}"))
            .is_some()
    }));
    assert!(view.rt.presented("design-run-check").is_none());
    eprintln!("Viewer: read-only 844×390 Check with finding pins, Run denied");
    let mut old = Stage::open("owner", true, "interactive").await;
    old.dispatch().await;
    let event = old.receive().await;
    assert!(matches!(
        &event,
        BackendEvent::DesignRendered { result: Err(_), .. }
    ));
    old.rt.update(|s, _| {
        s.apply_backend_event(event);
        s.design.tab = DesignTab::Check;
    });
    old.frame();
    old.dispatch().await;
    let event = old.receive().await;
    old.rt.update(|s, _| s.apply_backend_event(event));
    old.frame();
    assert!(old.rt.presented("design-retry-Check").is_some());
    old.rt.click("design-run-check");
    old.dispatch().await;
    assert!(matches!(
        old.receive().await,
        BackendEvent::DesignCheckLoaded { .. }
    ));
    eprintln!("Legacy render 404 triggered the preset Check route");
}

async fn variants_and_present() {
    let mut view = Stage::open("viewer", false, "landing").await;
    view.apply().await;
    view.rt.update(|s, _| s.open_design_compare(1, 3));
    view.frame();
    view.apply().await;
    view.apply().await;
    let landing = view.rt.state.design.artifacts_by_room[&view.room]
        .iter()
        .find(|a| a.id == "landing")
        .unwrap();
    for (slot, v) in [(DesignSlot::Before, 1), (DesignSlot::After, 3)] {
        let spec = view
            .rt
            .state
            .design_artifact_spec(view.room, landing, v, slot);
        let frame = view.rt.state.design.render.frame(&spec).unwrap();
        assert_eq!(frame.snapshot.artifact.as_ref().unwrap()["version"], v);
    }
    let mut group = Stage::open("owner", false, "hero-a").await;
    group.apply().await;
    group.rt.click("design-var-preview-hero-b");
    group.frame();
    group.apply().await;
    assert!(group.rt.presented("design-frame-Variation").is_some());
    for state in [None, Some("hover")] {
        let spec = group
            .rt
            .state
            .design_component_spec(group.room, "button", state, Some("dark"));
        group.rt.state.request_design_render(spec.clone());
        group.apply().await;
        assert!(group.rt.state.design.render.frame(&spec).is_some());
    }
    eprintln!("Compare, variation, component grid and hover rendered");
    let mut reader = Stage::open("viewer", false, "pitch").await;
    reader.apply().await;
    reader.rt.click("design-deck-present-native");
    reader.frame();
    assert!(reader.rt.state.design.render.live.is_none());
    reader.rt.click("design-present-next");
    reader.frame();
    reader.apply().await;
    assert_eq!(reader.rt.state.design.deck_slide, 2);
    let pitch = reader.rt.state.design.artifacts_by_room[&reader.room]
        .iter()
        .find(|a| a.id == "pitch")
        .unwrap();
    let spec = reader
        .rt
        .state
        .design_artifact_spec(reader.room, pitch, 1, DesignSlot::Canvas);
    assert_eq!(
        reader
            .rt
            .state
            .design
            .render
            .frame(&spec)
            .unwrap()
            .snapshot
            .deck
            .as_ref()
            .unwrap()["slide"],
        2
    );
    let mut deck = Stage::open("owner", false, "pitch").await;
    deck.apply().await;
    // Exercise both directions with no wait for the old stage's Closed event.
    deck.run().await;
    for pass in 0..2 {
        deck.rt.click("design-deck-present-native");
        deck.frame();
        deck.dispatch().await;
        deck.live("").await;
        assert!(deck.rt.state.design.render.live.as_ref().unwrap().present);
        if pass == 0 {
            deck.rt.click("design-present-exit");
            deck.frame();
            deck.run().await;
        }
    }
    eprintln!("Run → Present → Run → Present without waiting for Closed");
    deck.rt.click("design-present-next");
    deck.frame();
    deck.live("slide").await;
    let live = deck.rt.state.design.render.live.as_ref().unwrap();
    assert_eq!(
        live.frame.as_ref().unwrap().snapshot.deck.as_ref().unwrap()["slide"],
        2
    );
    deck.rt.click("design-present-exit");
    deck.live("closed").await;
    eprintln!("Present advanced to slide 2 and closed");
}
