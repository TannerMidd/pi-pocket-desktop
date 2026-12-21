use super::*;
mod live_tests;
use crate::app_state::{DesignPick, DesignSlot, DesignViewport};
use crate::worker::{BackendCommand, BackendEvent};
use pp_protocol::types::{DesignHit, DesignPoint, DesignRenderRequest, DesignSnapshot};
use pp_state::ConnectionStatus;
use serde_json::json;

type Rx = tokio::sync::mpsc::UnboundedReceiver<BackendCommand>;

fn connected(role: &str) -> (DesktopState, u64, Rx) {
    let mut s = seeded_design_state(false);
    let id = s.app.active_session.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    s.cmd_tx = Some(tx);
    s.app.demo_mode = false;
    s.app.connection = ConnectionStatus::Connected {
        url: s.app.server_url.clone(),
    };
    s.app.user.role = role.into();
    s.app.user.sessions = None;
    (s, id, rx)
}

#[track_caller]
fn request(rx: &mut Rx) -> (u64, Box<DesignRenderRequest>, Option<DesignPoint>) {
    let BackendCommand::RenderDesign {
        serial,
        request,
        point,
        ..
    } = rx.try_recv().expect("preview command")
    else {
        panic!("expected a read-only render")
    };
    (serial, request, point)
}

fn snapshot() -> DesignSnapshot {
    serde_json::from_value(json!({
        "renderKey":"rnd:canvas", "revision":"art:source", "artifact":{"id":"landing","version":3},
        "coordinateSpace":"page", "scroll":{"x":0,"y":10},
        "frame":{"cssWidth":1920,"cssHeight":1080,"width":1920,"height":1080,"mime":"image/png","encoding":"base64","data":"","bytes":0,"scale":1},
        "geometryTruncated":false,"textBlocksTruncated":false,"errors":[],"failedRequests":[],
        "geometry":[{"selector":"h1","pid":"hero","rect":{"x":160,"y":110,"width":240,"height":100}}],
        "textBlocks":[{"selector":"h1","pid":"hero","text":"Title"}]
    })).unwrap()
}

fn provide(s: &mut DesktopState, id: u64, serial: u64, snapshot: DesignSnapshot) {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let image = cache.rgba(160, 90, vec![255; 160 * 90 * 4]);
    s.apply_backend_event(BackendEvent::DesignRendered {
        conv_id: id,
        serial,
        result: Ok((image, Box::new(snapshot))),
    });
}

fn hit(point: DesignPoint) -> Box<DesignHit> {
    let mut shot = snapshot();
    Box::new(DesignHit {
        render_key: shot.render_key,
        revision: shot.revision,
        point,
        scroll: shot.scroll,
        target: shot.geometry.pop(),
        text_block: shot.text_blocks.pop(),
    })
}

#[test]
fn read_only_check_draws_scrolled_finding_bounds_without_write_actions() {
    let (mut s, id, mut rx) = connected("viewer");
    s.design.tab = DesignTab::Check;
    s.design
        .system_by_room
        .insert(id, DesignSystemResponse::default());
    let mut rt = run_studio_at(s, 420.0, 1500.0);
    let (serial, spec, _) = request(&mut rx);
    assert!(spec.check);
    let mut shot = snapshot();
    shot.check = Some(
        serde_json::from_value(json!({
            "findings":[{
                "rule":"tap-target", "id":"target", "level":"warning", "selector":"button",
                "message":"Too small", "rect":{"x":100,"y":10,"width":80,"height":40},
                "elements":[{"rect":{"x":250,"y":30,"width":90,"height":30}}]
            }]
        }))
        .unwrap(),
    );
    rt.update(|st, _| provide(st, id, serial, shot));
    rt.frame(2.0);
    rt.frame(2.5);
    assert_fits_pane(&rt, PANE_KEY, "viewer check");
    let [x, y, w, h] = rect_of(&rt, "design-frame-Check");
    let [px, py, _, _] = rect_of(&rt, "design-finding-pin-0");
    let scale = (w / 1920.0).min(h / 1080.0);
    assert!((px - x - w / 2.0 + 860.0 * scale).abs() < 1.0);
    assert!((py - y - h / 2.0 + 540.0 * scale).abs() < 1.0);
    for key in [
        "design-finding-label-0",
        "design-finding-bound-0-1",
        "design-finding-warn-0",
    ] {
        assert!(rt.presented(key).is_some(), "{key}");
    }
    for key in [
        "design-finding-acc-warn-0",
        "design-run-check",
        "design-check-autofix",
    ] {
        assert!(rt.presented(key).is_none(), "{key}");
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn check_exact_size_uses_one_report_and_falls_back_when_preview_is_unavailable() {
    let (mut s, id, mut rx) = connected("owner");
    s.design.tab = DesignTab::Check;
    s.design.viewport = DesignViewport::Mobile;
    s.design.viewport_swapped = true;
    s.design
        .system_by_room
        .insert(id, DesignSystemResponse::default());
    let mut rt = run_studio_at(s, 420.0, 1600.0);
    let (serial, spec, _) = request(&mut rx);
    assert_eq!(spec.viewport, "844x390");
    assert!(spec.check && rx.try_recv().is_err());
    let mut shot = snapshot();
    shot.frame.css_width = 844;
    shot.frame.css_height = 390;
    shot.check = Some(
        serde_json::from_value(json!({
            "findings":[{"level":"warning", "message":"Spacing", "fixable":true}],
            "viewport":{"width":844,"height":390}
        }))
        .unwrap(),
    );
    rt.update(|st, _| provide(st, id, serial, shot));
    rt.frame(2.0);
    assert!(rt.presented("design-send-findings-pi").is_some());
    assert!(rt.presented("design-check-autofix").is_none());
    rt.click("design-run-check");
    rt.frame(2.5);
    let (retry, retry_spec, _) = request(&mut rx);
    assert_eq!(spec, retry_spec);
    rt.update(|st, _| st.finish_design_render(id, retry, Err("not supported".into())));
    rt.frame(3.0);
    assert!(rt.presented("design-retry-Check").is_some());
    assert!(rt.presented("design-send-findings-pi").is_none());
    rt.click("design-run-check");
    let BackendCommand::RunDesignCheck { target, .. } = rx.try_recv().unwrap() else {
        panic!("expected preset fallback")
    };
    assert_eq!(target.viewport, "tablet");
    assert!(rx.try_recv().is_err());
}

#[test]
fn compare_uses_distinct_read_only_requests_and_components_have_no_artifact_fields() {
    let (mut s, id, mut rx) = connected("viewer");
    s.open_design_compare(1, 3);
    let mut rt = run_studio_at(s, 420.0, 1500.0);
    let mut versions = Vec::new();
    for _ in 0..2 {
        let (_, spec, point) = request(&mut rx);
        assert!(point.is_none());
        versions.push(spec.version.unwrap());
    }
    versions.sort_unstable();
    assert_eq!(versions, vec![1, 3]);
    assert!(rx.try_recv().is_err());
    let component = rt
        .state
        .design_component_spec(id, "action", Some("Hover"), Some("dark"));
    rt.state.request_design_render(component.clone());
    let (serial, spec, _) = request(&mut rx);
    assert!(
        spec.id.is_none()
            && spec.version.is_none()
            && spec.slide.is_none()
            && spec.tweaks.is_none()
    );
    assert_eq!(
        spec.component,
        Some(json!({"slug":"action","state":"Hover"}))
    );
    assert_eq!(spec.mode.as_deref(), Some("dark"));
    let mut shot = snapshot();
    shot.revision = "cmp:source".into();
    shot.artifact = None;
    shot.component = Some(json!({"slug":"action","state":"Hover"}));
    provide(&mut rt.state, id, serial, shot);
    assert!(rt.state.design.render.frame(&component).is_some());
    let grid = rt
        .state
        .design_component_spec(id, "action", None, Some("dark"));
    assert!(rt.state.design.render.frame(&grid).is_none());
    assert_eq!(grid.request.component, Some(json!({"slug":"action"})));
}

#[test]
fn offline_preview_with_open_worker_waits_for_connection_without_becoming_busy() {
    let (mut s, id, mut rx) = connected("owner");
    let art = s.design_artifacts_for(id).remove(0);
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    let online = s.app.connection.clone();
    for status in [
        ConnectionStatus::Disconnected,
        ConnectionStatus::Reconnecting {
            url: s.app.server_url.clone(),
            attempt: 1,
            reason: "offline".into(),
        },
    ] {
        s.app.connection = status;
        assert!(!s.design_render_available());
        s.request_design_render(spec.clone());
        s.start_design_live();
        assert!(!s.design.render.busy(DesignSlot::Canvas));
        assert!(s.design.render.live.is_none());
        assert!(rx.try_recv().is_err());
    }
    s.app.connection = online;
    s.request_design_render(spec.clone());
    let (serial, _, _) = request(&mut rx);
    provide(&mut s, id, serial, snapshot());
    assert!(s.design.render.frame(&spec).is_some());
}

#[test]
fn refresh_retries_a_pending_preview_without_waiting_for_the_lost_reply() {
    let (mut s, id, mut rx) = connected("viewer");
    let art = s.design_artifacts_for(id).remove(0);
    let old = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(old.clone());
    let (lost, _, _) = request(&mut rx);
    s.design.render.refresh();
    assert!(!s.design.render.busy(DesignSlot::Canvas));
    s.request_design_render(old);
    assert!(rx.try_recv().is_err());
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(spec.clone());
    let (retry, _, _) = request(&mut rx);
    assert_ne!(lost, retry);
    provide(&mut s, id, lost, snapshot());
    assert!(s.design.render.busy(DesignSlot::Canvas));
    provide(&mut s, id, retry, snapshot());
    assert_eq!(s.design.render.frame(&spec).unwrap().serial, retry);
}

#[test]
fn refresh_accepts_only_the_matching_version_and_latest_frame() {
    let (mut s, id, mut rx) = connected("viewer");
    let art = s.design_artifacts_for(id).remove(0);
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(spec.clone());
    let (serial, _, _) = request(&mut rx);
    provide(&mut s, id + 1, serial, snapshot());
    assert!(s.design.render.busy(DesignSlot::Canvas));
    let mut wrong = snapshot();
    wrong.artifact = Some(json!({"id":"landing","version":2}));
    provide(&mut s, id, serial, wrong);
    assert!(s.design.render.error(&spec).is_some());
    s.design.render.refresh();
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(spec.clone());
    let (current, _, _) = request(&mut rx);
    provide(&mut s, id, serial, snapshot());
    assert!(s.design.render.frame(&spec).is_none());
    provide(&mut s, id, current, snapshot());
    let point = DesignPoint { x: 100.0, y: 180.0 };
    s.pick_design_point(current, point);
    let (clicked, _, _) = request(&mut rx);
    let mut response = hit(point);
    response.revision = "art:old".into();
    s.finish_design_hit(id, clicked, Ok(response));
    assert!(s.design.render.frame(&spec).is_none());
    assert!(s.design.render.selected.is_none());
}

#[test]
fn viewer_preview_maps_pointer_to_css_and_rejects_stale_hits() {
    let (s, id, mut rx) = connected("viewer");
    let mut rt = run_studio_at(s, 420.0, 1600.0);
    let (frame, spec, point) = request(&mut rx);
    assert!(point.is_none() && !spec.check && !spec.full_page);
    assert_eq!(spec.id.as_deref(), Some("landing"));
    assert_eq!(spec.version, Some(3));
    rt.update(|s, _| provide(s, id, frame, snapshot()));
    rt.frame(2.0);
    rt.frame(2.5);
    assert_fits_pane(&rt, PANE_KEY, "viewer preview");
    assert!(rt.presented("design-pick-Comment").is_none());
    assert!(rt.presented("design-pick-Text").is_none());
    let [x, y, w, h] = rect_of(&rt, "design-frame-Canvas");
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_down(cx, y + 4.0);
    rt.pointer_up(cx, y + 4.0);
    assert!(rx.try_recv().is_err(), "letterbox is not page content");
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(2.75);
    assert!(
        rt.state.design.render.picking(frame),
        "stage {x},{y} {w}x{h}, measured {:?}, focus {:?}",
        rt.state.design.render.size,
        rt.presented_focus_key()
    );
    let (serial, clicked, point) = request(&mut rx);
    assert_eq!(clicked, spec);
    let point = point.unwrap();
    assert!((point.x - 960.0).abs() < 1.0 && (point.y - 540.0).abs() < 1.0);
    rt.update(|st, _| st.finish_design_hit(id, serial, Ok(hit(point))));
    rt.frame(3.0);
    assert!(rt.presented("design-selected-element").is_some());
    let [ox, oy, ow, oh] = rect_of(&rt, "design-picked-bounds");
    let [x, y, w, h] = rect_of(&rt, "design-frame-Canvas");
    let cy = y + h / 2.0;
    let scale = w / 1920.0;
    assert!(
        (ox - x - 160.0 * scale).abs() < 1.0 && (oy - cy + 440.0 * scale).abs() < 1.0,
        "{x},{y} {w}x{h}, box {ox},{oy} {ow}x{oh}"
    );
    assert!((ow - 240.0 * scale).abs() < 1.0 && (oh - 100.0 * scale).abs() < 1.0);
    rt.update(|st, _| st.pick_design_point(frame, point));
    let (serial, _, _) = request(&mut rx);
    let mut stale = hit(point);
    stale.render_key = "rnd:old".into();
    rt.update(|st, _| st.finish_design_hit(id, serial, Ok(stale)));
    rt.frame(3.5);
    assert!(rt.state.design.render.selected.is_none());
    assert!(rt.state.design.review_drafts.is_empty());
    let (fresh, _, _) = request(&mut rx);
    assert_ne!(fresh, frame);
    assert!(rx.try_recv().is_err());
}

#[test]
fn render_context_guards_refresh_replacements_and_scoped_review() {
    let (mut s, id, mut rx) = connected("owner");
    let art = s.design_artifacts_for(id).remove(0);
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(spec.clone());
    s.request_design_render(spec.clone());
    let (serial, _, _) = request(&mut rx);
    assert!(rx.try_recv().is_err());
    s.design.render.refresh();
    provide(&mut s, id, serial, snapshot());
    assert!(s.design.render.frame(&spec).is_none());
    let spec = s.design_artifact_spec(id, &art, 3, DesignSlot::Canvas);
    s.request_design_render(spec.clone());
    let (frame, _, _) = request(&mut rx);
    provide(&mut s, id, frame, snapshot());
    let point = DesignPoint { x: 200.0, y: 140.0 };
    s.design.render.action = DesignPick::Comment;
    s.pick_design_point(frame, point);
    let (stale, _, _) = request(&mut rx);
    s.design.viewport = DesignViewport::Mobile;
    s.finish_design_hit(id, stale, Ok(hit(point)));
    assert!(s.design.review_drafts.is_empty());
    s.design.viewport = DesignViewport::Desktop;
    s.pick_design_point(frame, point);
    let (serial, _, _) = request(&mut rx);
    s.finish_design_hit(id, serial, Ok(hit(point)));
    assert_eq!(s.design.tab, DesignTab::Comments);
    let key = (id, "landing".into(), 3);
    let draft = s.design.review_drafts.get_mut(&key).unwrap();
    assert_eq!(draft.comment_selector.text, "h1");
    draft.comment = rune::TextEdit::new("Keep heading");
    let mut rt = run_studio_at(s, 420.0, 1500.0);
    rt.click("design-add-comment-submit");
    let BackendCommand::AddDesignComment {
        picked: Some(picked),
        ..
    } = rx.try_recv().unwrap()
    else {
        panic!("expected the picked target")
    };
    assert_eq!(picked.pid.as_deref(), Some("hero"));
    assert!(picked.rect.is_some());
    rt.update(|st, _| {
        st.design.tab = DesignTab::Canvas;
        st.design.render.action = DesignPick::Text;
        st.pick_design_point(frame, point);
    });
    let (serial, _, _) = request(&mut rx);
    rt.update(|st, _| st.finish_design_hit(id, serial, Ok(hit(point))));
    assert_eq!(rt.state.design.review_drafts[&key].before.text, "Title");
    assert!(rx.try_recv().is_err());
}
