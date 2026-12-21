use super::*;
use crate::worker::DesignLiveUpdate;
use serde_json::Value;
use tokio::sync::mpsc;

fn update(
    seq: u64,
    input: Option<mpsc::Sender<crate::worker::LiveCommand>>,
    action: &str,
    result: Value,
) -> DesignLiveUpdate {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = cache.rgba(160, 90, vec![255; 160 * 90 * 4]);
    let mut snap = snapshot();
    snap.revision = format!("art:source:r{seq}");
    DesignLiveUpdate::Frame {
        image,
        seq,
        request_id: 0,
        input,
        action: action.into(),
        result,
        snapshot: Box::new(snap),
    }
}

#[test]
fn live_run_picks_text_previews_reverts_and_stops_without_artifact_writes() {
    let (s, id, mut rx) = connected("owner");
    let mut rt = run_studio_at(s, 420.0, 1900.0);
    let (serial, _, _) = request(&mut rx);
    rt.update(|st, _| provide(st, id, serial, snapshot()));
    rt.frame(2.0);
    rt.click("design-live-start");
    rt.frame(2.5);
    let BackendCommand::StartDesignLive {
        serial,
        request,
        present: false,
        conv_id,
        ..
    } = rx.try_recv().unwrap()
    else {
        panic!("missing Run")
    };
    assert_eq!((conv_id, request.version), (id, Some(3)));
    let (tx, mut input) = mpsc::channel(32);
    rt.update(|st, _| st.finish_design_live(id, serial, update(0, Some(tx), "", Value::Null)));
    rt.frame(3.0);
    rt.frame(3.1);
    assert_fits_pane(&rt, PANE_KEY, "live");
    let [x, y, w, h] = rect_of(&rt, "design-live-page");
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(3.2);
    let mut command = || loop {
        let (id, message) = input.try_recv().expect("live command");
        if message["event"]["kind"] != "move" && message.get("hoverPoint").is_none() {
            break (id, message);
        }
    };
    assert_eq!(command().1["event"]["kind"], "down");
    assert_eq!(command().1["event"]["kind"], "up");
    rt.click("design-live-mode-Pick text");
    rt.frame(3.3);
    assert_eq!(command().1, json!({"type":"inspect","enabled":true}));
    assert_eq!(command().1, json!({"type":"edit-text","enabled":true}));
    rt.update(|st, _| st.design_live_pick(serial, DesignPoint { x: 200.0, y: 120.0 }));
    let (pick_id, pick) = command();
    assert_eq!(pick["type"], "pick");
    rt.update(|st, _| {
        let mut frame = update(
            2,
            None,
            "pick",
            json!({"textBlock":{"selector":"h1","pid":"hero","text":"Title"}}),
        );
        if let DesignLiveUpdate::Frame { request_id, .. } = &mut frame {
            *request_id = pick_id;
        }
        st.finish_design_live(id, serial, frame)
    });
    rt.frame(3.4);
    let key = (id, "landing".to_owned(), 3);
    assert_eq!(rt.state.design.review_drafts[&key].before.text, "Title");
    rt.update(|st, _| {
        st.design.review_drafts.get_mut(&key).unwrap().after = rune::TextEdit::new("A & <B>");
        st.finish_design_live(id, serial, update(1, None, "input", Value::Null));
    });
    assert_eq!(
        rt.state
            .design
            .render
            .live
            .as_ref()
            .unwrap()
            .frame
            .as_ref()
            .unwrap()
            .snapshot
            .revision,
        "art:source:r2"
    );
    rt.frame(3.5);
    rt.click("design-live-preview-text");
    assert_eq!(
        command().1,
        json!({"type":"edit-text","selector":"h1","pid":"hero","text":"A & <B>"})
    );
    rt.click("design-live-revert-text");
    assert_eq!(command().1, json!({"type":"edit-text","revert":true}));
    rt.update(|st, _| {
        st.finish_design_live(
            id,
            serial,
            DesignLiveUpdate::FollowUp("A page prompt".into()),
        );
        st.finish_design_live(id, serial, DesignLiveUpdate::StateSaved);
    });
    rt.frame(3.6);
    assert!(
        rt.presented("design-live-saved").is_some() && rt.presented("design-live-insert").is_some()
    );
    assert!(rx.try_recv().is_err());
    rt.click("design-live-stop");
    rt.frame(3.7);
    assert!(input.is_closed());
    assert!(rt.state.design.render.live.is_none());
    assert!(rt.presented("design-live-start").is_some());
    assert!(rx.try_recv().is_err());
}

#[test]
fn older_pick_cannot_fill_or_clear_the_new_mode_request() {
    let (mut s, id, mut rx) = connected("owner");
    s.start_design_live();
    let BackendCommand::StartDesignLive { serial, .. } = rx.try_recv().unwrap() else {
        panic!()
    };
    let (tx, mut input) = mpsc::channel(32);
    s.finish_design_live(id, serial, update(0, Some(tx), "", Value::Null));
    let mut pick = |mode, x| {
        s.design_live_mode(serial, Some(mode));
        s.design_live_pick(serial, DesignPoint { x, y: 30. });
        loop {
            let (rid, cmd) = input.try_recv().unwrap();
            if cmd["type"] == "pick" {
                break rid;
            }
        }
    };
    let old = pick(DesignPick::Comment, 1.);
    let current = pick(DesignPick::Text, 2.);
    assert_ne!(old, current);
    let result = |seq, rid, text: &str| {
        let mut event = update(
            seq,
            None,
            "pick",
            json!({"textBlock":{"selector":"h1","text":text}}),
        );
        if let DesignLiveUpdate::Frame { request_id, .. } = &mut event {
            *request_id = rid;
        }
        event
    };
    s.finish_design_live(id, serial, result(1, old, "Wrong"));
    assert!(s.design.render.selected.is_none());
    s.finish_design_live(
        id,
        serial,
        DesignLiveUpdate::Rejected {
            request_id: old,
            reason: "old".into(),
        },
    );
    s.finish_design_live(id, serial, result(2, current, "Right"));
    assert_eq!(
        s.design.review_drafts[&(id, "landing".into(), 3)]
            .before
            .text,
        "Right"
    );
}

#[test]
fn rejected_tweaks_restore_the_last_ack_but_keep_a_newer_edit() {
    let (mut s, id, mut rx) = connected("owner");
    s.set_design_tweak_value(id, "landing".into(), "spacing".into(), json!(1));
    s.start_design_live();
    let BackendCommand::StartDesignLive { serial, .. } = rx.try_recv().unwrap() else {
        panic!()
    };
    let (tx, mut input) = mpsc::channel(32);
    s.finish_design_live(id, serial, update(0, Some(tx), "", Value::Null));
    let edit = |st: &mut DesktopState, value| {
        st.set_design_tweak_value(id, "landing".into(), "spacing".into(), json!(value));
        st.sync_design_live(serial);
    };
    let reject = |st: &mut DesktopState, request_id| {
        st.finish_design_live(
            id,
            serial,
            DesignLiveUpdate::Rejected {
                request_id,
                reason: "invalid".into(),
            },
        );
    };
    edit(&mut s, 2);
    let (first, _) = input.try_recv().unwrap();
    edit(&mut s, 3);
    assert!(input.try_recv().is_err());
    reject(&mut s, first);
    let (next, command) = input.try_recv().unwrap();
    assert_eq!(command["values"]["spacing"], 3);
    let mut ack = update(1, None, "tweak-set", Value::Null);
    if let DesignLiveUpdate::Frame { request_id, .. } = &mut ack {
        *request_id = next;
    }
    s.finish_design_live(id, serial, ack);
    edit(&mut s, 4);
    reject(&mut s, input.try_recv().unwrap().0);
    assert_eq!(
        s.design.active_tweaks_value(id, "landing").unwrap()["spacing"],
        3
    );
    assert!(input.try_recv().is_err());
    edit(&mut s, 4);
    assert_eq!(input.try_recv().unwrap().1["values"]["spacing"], 4);
}

#[test]
fn live_sync_uses_the_current_session_and_releases_input_on_unmount() {
    let (mut s, id, mut rx) = connected("owner");
    s.start_design_live();
    let BackendCommand::StartDesignLive { serial, .. } = rx.try_recv().unwrap() else {
        panic!()
    };
    let (tx, mut input) = mpsc::channel(32);
    s.finish_design_live(id, serial, update(0, Some(tx), "", Value::Null));
    let mut rt = run_studio_at(s, 420.0, 1700.0);
    rt.update(|st, _| st.set_design_tweak_value(id, "landing".into(), "spacing".into(), json!(7)));
    rt.frame(2.0);
    assert_eq!(
        input.try_recv().unwrap().1,
        json!({"type":"tweak-set","values":{"spacing":7}})
    );
    rt.update(|st, _| st.design.tab = DesignTab::Versions);
    rt.frame(2.5);
    rt.frame(3.0);
    assert!(input.is_closed());
    assert!(rt.state.design.render.live.is_none());
    rt.update(|st, _| st.finish_design_live(id, serial, DesignLiveUpdate::FollowUp("old".into())));
    assert!(rt.state.design.render.live.is_none());
}

#[test]
fn live_present_sends_slide_only_and_viewers_never_create_sessions() {
    let (mut s, id, mut rx) = connected("viewer");
    s.design.selected_artifact = Some("pitch".into());
    s.design.selected_version = Some(1);
    s.open_design_present();
    s.start_design_live();
    assert!(rx.try_recv().is_err() && s.design.render.live.is_none());
    s.app.user.role = "owner".into();
    s.start_design_live();
    let BackendCommand::StartDesignLive {
        serial,
        present: true,
        request,
        ..
    } = rx.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(request.slide, Some(1));
    let (tx, mut input) = mpsc::channel(32);
    let mut initial = update(0, Some(tx), "", Value::Null);
    if let DesignLiveUpdate::Frame { snapshot, .. } = &mut initial {
        snapshot.artifact = Some(json!({"id":"pitch","version":1,"kind":"deck"}));
        snapshot.deck = Some(json!({"slide":1,"count":5}));
    }
    s.finish_design_live(id, serial, initial);
    let mut rt = run_studio_at(s, 420.0, 1000.0);
    rt.update(|st, _| {
        st.design_live_mode(serial, Some(DesignPick::Text));
        st.finish_design_live(id, serial, DesignLiveUpdate::FollowUp("forbidden".into()));
    });
    assert!(
        rt.state
            .design
            .render
            .live
            .as_ref()
            .unwrap()
            .follow_up
            .is_none()
    );
    rt.click("design-present-next");
    rt.frame(2.0);
    let (request_id, command) = input.try_recv().unwrap();
    assert_eq!(command, json!({"type":"slide","index":2}));
    rt.update(|st, _| {
        st.finish_design_live(
            id,
            serial,
            DesignLiveUpdate::Rejected {
                request_id,
                reason: "invalid slide".into(),
            },
        )
    });
    rt.frame(2.1);
    assert_eq!(rt.state.design.deck_slide, 1);
    assert!(input.try_recv().is_err());
    rt.click("design-present-next");
    rt.frame(2.2);
    assert_eq!(input.try_recv().unwrap().1, command);
    rt.click("design-present-exit");
    rt.frame(2.5);
    assert!(input.is_closed() && input.try_recv().is_err());
}
