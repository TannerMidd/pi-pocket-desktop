use super::*;
use pp_protocol::types::SurfaceView;
use pp_state::DiffLayout;

fn streaming(history: u64) -> DesktopState {
    let mut entries = Vec::new();
    for id in 1..=history {
        entries.push(user(id * 2, "Check the build."));
        entries.push(assistant(
            id * 2 + 1,
            vec![words("The build passed.")],
            "stop",
        ));
    }
    let id = history * 2 + 2;
    entries.push(assistant(id, vec![call("card", "ui")], "toolUse"));
    entries.push(result(id + 1, "card", "ui"));
    entries.push(assistant(id + 2, vec![call("build", "bash")], "toolUse"));
    let mut st = room_state(entries);
    let room = st.app.rooms.get_mut(&101).unwrap();
    room.live.busy = true;
    room.live.tools = vec![ClientToolSlot {
        call_id: "build".into(),
        task_id: None,
        name: "bash".into(),
        status: "running".into(),
        output: None,
        details: None,
    }];
    room.live_blocks = vec![words("Streaming")];
    room.surfaces.insert(
        "test".into(),
        SurfaceView {
            id: "test".into(),
            title: "Build settings".into(),
            status: "open".into(),
            call_id: "card".into(),
            rev: 1,
            root: "status".into(),
            components: [(
                "status".into(),
                json!({"type":"Text", "text":{"@path":"/status"}}),
            )]
            .into(),
            data: json!({"status":"waiting"}),
            ..Default::default()
        },
    );
    st.live_clock_anchor
        .set(Some((START_MS + 1000 * (id + 2), 0.0)));
    st.now_secs = 3.0;
    st
}

fn delta(rt: &mut Runtime<DesktopState>, i: usize) {
    let time = 3.0 + i as f64 / 60.0;
    rt.update(|st, _| {
        st.now_secs = time;
        if let ClientBlock::Text { text } = &mut st.app.rooms.get_mut(&101).unwrap().live_blocks[0]
        {
            text.push_str(" one");
        }
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn streaming_does_not_rebuild_the_inline_card_but_server_and_local_edits_do() {
    let mut rt = run(streaming(3), (1280.0, 800.0));
    assert!(has_key(&rt, "primary-surf-test"));
    let before = rt.state.transcript_inputs.columns.get();
    for i in [1, 2, 60, 61, 120] {
        delta(&mut rt, i);
    }
    assert!(has_text(&rt, "Streaming one one"));
    assert_eq!(rt.state.transcript_inputs.columns.get(), before);
    rt.update(|st, _| {
        let card = st
            .app
            .rooms
            .get_mut(&101)
            .unwrap()
            .surfaces
            .get_mut("test")
            .unwrap();
        card.rev += 1;
        card.title = "Build approved".into();
        card.data = json!({"status":"changed"});
    });
    rt.frame(5.1);
    assert!(has_text(&rt, "Build approved"));
    assert!(has_text(&rt, "changed"));
    rt.update(|st, _| {
        st.surface_pending
            .entry("test".into())
            .or_default()
            .insert("/status".into(), json!("pending"));
    });
    rt.frame(5.2);
    assert!(has_text(&rt, "pending"));
    rt.update(|st, _| {
        st.surface_error.insert("test".into(), "Try again".into());
        st.surface_pending.clear();
    });
    rt.frame(5.3);
    assert!(has_text(&rt, "Try again"));
    rt.update(|st, _| {
        st.app.rooms.get_mut(&101).unwrap().surfaces.clear();
    });
    rt.frame(5.4);
    assert!(!has_key(&rt, "primary-surf-test"));
}

#[test]
fn only_the_target_code_row_rebuilds_and_unused_preferences_do_not_invalidate() {
    let mut rt = run(
        room_state(vec![
            user(1, "An example?"),
            assistant(2, vec![words("```rust\nfn demo() {}\n```")], "stop"),
            user(3, "Thanks"),
        ]),
        (1280.0, 800.0),
    );
    let chrome = rt.state.window_ui.builds.chrome.get();
    let column = rt.state.transcript_inputs.columns.get();
    let rows = rt.state.transcript_inputs.rows.get();
    assert!(chrome >= 4 && column > 0 && rows >= 3);
    rt.update(|st, _| {
        st.app.thinking_mode = ThinkingMode::Open;
        st.app.diff_layout = DiffLayout::Split;
    });
    rt.frame(2.0);
    assert_eq!(rt.state.transcript_inputs.columns.get(), column);
    rt.update(|st, _| st.code_copied = Some(("primary-md-2-0#code-0".into(), 10.0)));
    rt.frame(2.1);
    assert_eq!(rt.state.transcript_inputs.rows.get(), rows + 1);
    assert_eq!(rt.state.window_ui.builds.chrome.get(), chrome);
    rt.update(|st, _| st.now_secs = 11.0);
    rt.frame(2.2);
    assert_eq!(rt.state.transcript_inputs.rows.get(), rows + 2);
    assert_eq!(rt.state.window_ui.builds.chrome.get(), chrome);
}

#[test]
fn thinking_and_diff_layout_rebuild_only_their_readers() {
    let mut rt = run(
        room_state(vec![
            user(1, "Update"),
            assistant(
                2,
                vec![thought("Details"), words("Unrelated prose")],
                "stop",
            ),
            assistant(
                3,
                vec![words("```diff\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n```")],
                "stop",
            ),
        ]),
        (1280.0, 800.0),
    );
    let before = rt.state.transcript_inputs.rows.get();
    let chrome = rt.state.window_ui.builds.chrome.get();
    rt.update(|st, _| st.app.thinking_mode = ThinkingMode::Open);
    rt.frame(2.0);
    assert!(has_text(&rt, "Details"));
    assert_eq!(rt.state.transcript_inputs.rows.get(), before + 1);
    rt.update(|st, _| st.app.diff_layout = DiffLayout::Split);
    rt.frame(2.1);
    assert_eq!(rt.state.transcript_inputs.rows.get(), before + 2);
    assert_eq!(rt.state.window_ui.builds.chrome.get(), chrome);
}

use crate::worker::BackendEvent;
use pp_protocol::types::{
    LiveBlockItem, LiveGeneration, LiveMessagePayload, ServerEvent, ViewPayload,
};
use std::sync::mpsc;

#[path = "picker_stream_tests.rs"]
mod picker_stream_tests;

const FRAME_SECS: f64 = 1.0 / 60.0;

fn stream_runtime(
    history: u64,
) -> (
    Runtime<DesktopState>,
    mpsc::Sender<BackendEvent>,
    ViewPayload,
) {
    let (tx, rx) = mpsc::channel();
    let size = (1440.0, 900.0);
    let app = rune::App::new(rune::AppSpec {
        fonts: crate::app_fonts(),
        families: pp_design::DEFAULT_FAMILIES,
        poll: Some(crate::poll),
        on_key: Some(crate::on_key),
        ..rune::AppSpec::without_init("stream benchmark", size, crate::ui::render_root)
    })
    .init(move || {
        let mut st = streaming(history);
        st.app.demo_mode = false;
        st.event_rx = Some(rx);
        st
    });
    let mut rt = app.headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    let room = &rt.state.app.rooms[&101];
    let payload = ViewPayload {
        conversation: room.header.clone(),
        live: room.live.clone(),
        agent: room.agent.clone(),
        stats: room.stats.clone(),
        ..Default::default()
    };
    (rt, tx, payload)
}

fn view_delta(base: &ViewPayload, i: usize) -> BackendEvent {
    let mut payload = base.clone();
    payload.live.generation = Some(LiveGeneration {
        attempt: 1,
        retry: None,
        message: Some(LiveMessagePayload {
            keep: Some(0),
            blocks: vec![LiveBlockItem::Text {
                from: Some("Streaming".len() + " one".len() * i),
                text: " one".to_string(),
            }],
        }),
    });
    BackendEvent::Server(ServerEvent::View(Box::new(payload)))
}

#[test]
fn worker_stream_updates_live_text_without_rebuilding_committed_rows() {
    let (mut rt, tx, base) = stream_runtime(100);
    for i in 0..4 {
        tx.send(view_delta(&base, i)).unwrap();
        rt.frame(FRAME_SECS);
    }
    let rows = rt.state.transcript_inputs.rows.get();
    let columns = rt.state.transcript_inputs.columns.get();
    for i in 4..84 {
        tx.send(view_delta(&base, i)).unwrap();
    }
    rt.frame(FRAME_SECS);
    assert!(rt.state.event_drain.has_pending());
    for _ in 0..80 {
        if !rt.state.event_drain.has_pending() {
            break;
        }
        rt.frame(FRAME_SECS);
    }
    let room = &rt.state.app.rooms[&101];
    assert!(!rt.state.app.resync_needed);
    assert_eq!(
        room.live_blocks,
        vec![words(&format!("Streaming{}", " one".repeat(84)))]
    );
    assert!(has_key(&rt, "primary-surf-test"));
    assert_eq!(rt.state.transcript_inputs.rows.get(), rows);
    assert_eq!(rt.state.transcript_inputs.columns.get(), columns);
}

/// Run with cargo test -p pp-desktop perf_baseline -- --ignored --nocapture.
/// Measures headless update + Rune frame work, not GPU completion or display latency.
#[test]
#[ignore = "local benchmark; timings depend on the machine and build profile"]
fn perf_baseline() {
    for (history, picker) in [(10, ""), (1000, ""), (1000, "quick"), (1000, "compare")] {
        let (mut rt, tx, base) = if !picker.is_empty() {
            let (mut rt, tx, base) =
                picker_stream_tests::catalog(history, false, pp_state::MotionPref::Full);
            rt.click("composer-model-chip");
            if picker == "compare" {
                rt.click("quick-model-compare");
            }
            (rt, tx, base)
        } else {
            stream_runtime(history)
        };
        for i in 0..20 {
            tx.send(view_delta(&base, i)).unwrap();
            rt.frame(FRAME_SECS);
        }
        let columns = rt.state.transcript_inputs.columns.get();
        let rows = rt.state.transcript_inputs.rows.get();
        let views = rt.state.window_ui.builds.root.get();
        let mut samples = Vec::with_capacity(300);
        assert_eq!(has_key(&rt, "quick-model-picker"), picker == "quick");
        assert_eq!(has_key(&rt, "model-picker-use"), picker == "compare");
        let start_clock = rt.clock();
        for i in 20..320 {
            let event = view_delta(&base, i);
            let start = std::time::Instant::now();
            tx.send(event).unwrap();
            rt.frame(FRAME_SECS);
            samples.push(start.elapsed().as_micros() as u64);
        }
        assert!((rt.clock() - start_clock - 5.0).abs() < 1e-6);
        assert!(!rt.state.app.resync_needed);
        assert_eq!(
            rt.state.app.rooms[&101].live_blocks,
            vec![words(&format!("Streaming{}", " one".repeat(320)))]
        );
        samples.sort_unstable();
        let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
        eprintln!(
            "{}",
            json!({
                "scenario":match picker {
                    "quick" => "worker_stream_picker_200",
                    "compare" => "worker_stream_compare_200",
                    _ => "worker_stream_inline_card",
                },
                "turns":history, "frames":samples.len(),
                "p50_us":percentile(50), "p95_us":percentile(95), "p99_us":percentile(99),
                "max_us":samples.last(), "views":rt.state.window_ui.builds.root.get()-views,
                "column_builds":rt.state.transcript_inputs.columns.get()-columns,
                "row_builds":rt.state.transcript_inputs.rows.get()-rows
            })
        );
        assert_eq!(rt.state.transcript_inputs.columns.get(), columns);
        assert_eq!(rt.state.transcript_inputs.rows.get(), rows);
        if std::env::var("PP_DESKTOP_PERF_GATE").as_deref() == Ok("1") {
            let p99 = percentile(99);
            assert!(
                p99 < 12_000,
                "{history} turns, picker {picker:?}: stream p99 {p99} us, expected < 12000"
            );
        }
    }
}
