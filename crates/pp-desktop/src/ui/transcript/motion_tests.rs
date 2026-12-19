//! Headless motion tests for transcript entrances, tool-body expansion, reduced motion,
//! pinned-scroll stability, wake cleanup, and zero per-frame view rebuilds.

use std::cell::Cell;

use pp_protocol::types::{
    ApprovalRequest, ClientBlock, ClientEntry, ClientToolSlot, ConversationHeader, ServerEvent,
    ViewPayload,
};
use pp_state::{MotionPref, ThinkingMode};
use rune::{Cx, El, Env, Runtime};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::check::rect_of;
use crate::worker::BackendEvent;

const START_MS: u64 = 1_700_000_000_000;
const DT_60HZ: f64 = 1.0 / 60.0;

fn user_entry(id: u64, words: &str) -> ClientEntry {
    ClientEntry::User {
        id,
        text: words.into(),
        images: 0,
        from: None,
        files: None,
        at: Some(START_MS + id * 1000),
        presentation: None,
    }
}

fn assistant_entry(id: u64, blocks: Vec<ClientBlock>, stop: &str) -> ClientEntry {
    ClientEntry::Assistant {
        id,
        blocks,
        stop_reason: Some(stop.into()),
        error: None,
        model: Some("claude-sonnet-4-6".into()),
        provider: Some("anthropic".into()),
        at: Some(START_MS + id * 1000),
        partial: None,
    }
}

fn text_block(words: &str) -> ClientBlock {
    ClientBlock::Text { text: words.into() }
}

fn tool_call_block(id: &str, name: &str, cmd: &str) -> ClientBlock {
    ClientBlock::ToolCall {
        id: id.into(),
        name: name.into(),
        args: json!({ "command": cmd }),
        clipped: None,
        partial: None,
    }
}

fn tool_result_entry(id: u64, call_id: &str, name: &str, out: &str) -> ClientEntry {
    ClientEntry::ToolResult {
        id,
        call_id: call_id.into(),
        name: name.into(),
        text: out.into(),
        is_error: false,
        at: Some(START_MS + id * 1000),
        details: None,
        clipped: None,
        images: None,
        partial: None,
    }
}

fn divider_entry(id: u64, summary: &str) -> ClientEntry {
    ClientEntry::Compaction {
        id,
        summary: summary.into(),
    }
}

fn clean_room_state(entries: Vec<ClientEntry>) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.motion = MotionPref::Auto;
    st.app.thinking_mode = ThinkingMode::Folded;
    st.app.fold_activity = false;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.entry_revs.clear();
    room.order.clear();
    room.history_entries.clear();
    room.approvals.clear();
    room.surfaces.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.generation = None;
    room.live.tools.clear();
    for entry in entries {
        let id = entry.id();
        room.entries.insert(id, entry);
        room.order.push(id);
    }
    room.entries_rev = room.entries_rev.wrapping_add(1);
    st
}

fn mount_settled(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(DT_60HZ);
    rt
}

/// Simulates a server-pushed incremental update arriving via `poll()` (`Commit::Unprompted` /
/// instant commit, where Rune snaps non-opted-in layout/exits while our `Sequence` entrances and
/// streaming tool-body height tracks still play smoothly).
fn append_entry(rt: &mut Runtime<DesktopState>, entry: ClientEntry) {
    rt.update(move |st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).expect("room 101");
        let id = entry.id();
        room.entries.insert(id, entry);
        room.entry_revs.insert(id, 1);
        room.order.push(id);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
}

fn moving_keys(rt: &Runtime<DesktopState>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| e.moving)
        .map(|e| {
            format!(
                "{:?}(op={:.2},loop={:?},exiting={})",
                e.key, e.opacity, e.loop_phase, e.exiting
            )
        })
        .collect()
}

fn elem_info(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element `{key}`"))
}

fn expected_screen_y(rt: &Runtime<DesktopState>, key: &str) -> f32 {
    let info = elem_info(rt, key);
    let scroll_y = rt
        .scroll_offset_f64("primary-scroll")
        .map_or(0.0, |(_, y)| y as f32);
    info.target[1] - scroll_y
}

fn presented_of(rt: &Runtime<DesktopState>, key: &str) -> ([f32; 4], f32) {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented pose for `{key}`"))
}

#[test]
fn transcript_motion_initial_history_draws_final_state_with_no_wake() {
    let mut st = clean_room_state(vec![
        user_entry(1, "Run the checks."),
        assistant_entry(
            2,
            vec![tool_call_block("c1", "bash", "cargo test")],
            "toolUse",
        ),
        tool_result_entry(3, "c1", "bash", "ok"),
        assistant_entry(4, vec![text_block("All green.")], "stop"),
        divider_entry(5, "Summary compacted"),
    ]);
    st.app
        .rooms
        .get_mut(&101)
        .unwrap()
        .approvals
        .push(ApprovalRequest {
            id: "appr-init".into(),
            tool: "bash".into(),
            subject: "git status".into(),
            command: Some("git status".into()),
            reason: "Inspect worktree".into(),
            ..ApprovalRequest::default()
        });

    let mut rt = Runtime::new(
        st,
        crate::ui::render_root,
        (1200.0, 900.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    for key in [
        "primary-entry-1",
        "primary-entry-4",
        "primary-entry-5",
        "primary-appr-appr-init",
    ] {
        let info = elem_info(&rt, key);
        let (rect, opacity) = presented_of(&rt, key);
        assert!(
            (opacity - 1.0).abs() < 1e-3,
            "initial history `{key}` must draw at opacity 1.0, got {opacity}"
        );
        assert!(
            (rect[1] - info.target[1]).abs() < 0.5,
            "initial history `{key}` must have zero vertical offset: presented={} target={}",
            rect[1],
            info.target[1]
        );
        assert!(
            !info.moving,
            "initial history `{key}` must not be moving on frame 0"
        );
    }
    // One follow-up frame drains any initial offscreen text-shaping work (`TEXT_FILL`).
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "initial history must not animate on opening a session"
    );
    assert_eq!(rt.next_wake(), None, "initial history must arm no wake");
}

#[test]
fn transcript_motion_new_items_enter_smoothly_and_stop_waking_when_settled() {
    let st = clean_room_state(vec![
        user_entry(1, "Earlier prompt"),
        assistant_entry(2, vec![text_block("Earlier reply")], "stop"),
    ]);
    let mut rt = mount_settled(st, (1200.0, 900.0));
    assert!(
        !rt.animating(),
        "tool step should finish animating (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );
    assert_eq!(rt.next_wake(), None);

    // 1. New user message arrives while session is open.
    append_entry(&mut rt, user_entry(3, "Just sent this message"));
    rt.frame(0.0);

    let info0 = elem_info(&rt, "primary-entry-3");
    let (rect0, op0) = presented_of(&rt, "primary-entry-3");
    assert!(
        op0 < 0.1,
        "new user message must start near opacity 0, got {op0}"
    );
    assert!(
        rect0[1] > info0.target[1] + 5.0,
        "new user message must start offset downward: presented={} target={}",
        rect0[1],
        info0.target[1]
    );
    assert!(rt.animating(), "runtime must animate during item entrance");

    // 2. Mid-flight check (~50 ms): ease-out front-loads progress (> linear 0.25).
    rt.frame(0.05);
    let (rect_mid, op_mid) = presented_of(&rt, "primary-entry-3");
    assert!(
        op_mid > 0.35 && op_mid < 0.99,
        "mid-entrance opacity should ease out cleanly, got {op_mid}"
    );
    assert!(
        rect_mid[1] < rect0[1] && rect_mid[1] > info0.target[1],
        "mid-entrance y should move upward toward target: start={} mid={} target={}",
        rect0[1],
        rect_mid[1],
        info0.target[1]
    );

    // 3. Past entrance duration (200 ms): reaches final pose and arms no wake.
    rt.frame(0.20);
    rt.frame(DT_60HZ);
    let info_end = elem_info(&rt, "primary-entry-3");
    let (rect_end, op_end) = presented_of(&rt, "primary-entry-3");
    assert!(
        (op_end - 1.0).abs() < 1e-3,
        "settled user message must reach opacity 1.0, got {op_end}"
    );
    assert!(
        (rect_end[1] - info_end.target[1]).abs() < 0.5,
        "settled user message must land at target y: presented={} target={}",
        rect_end[1],
        info_end.target[1]
    );
    assert!(
        !rt.animating(),
        "runtime must stop animating after entrance ends (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );
    assert_eq!(
        rt.next_wake(),
        None,
        "no wake may remain armed after entrance completes"
    );

    // 4. New assistant reply, divider, and approval card also enter and settle cleanly.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        let reply = assistant_entry(4, vec![text_block("Fresh answer.")], "stop");
        let div = divider_entry(5, "Compacted context");
        room.entries.insert(4, reply);
        room.entries.insert(5, div);
        room.order.push(4);
        room.order.push(5);
        room.entries_rev = room.entries_rev.wrapping_add(1);
        room.approvals.push(ApprovalRequest {
            id: "appr-new".into(),
            tool: "bash".into(),
            subject: "cargo clippy".into(),
            command: Some("cargo clippy".into()),
            reason: "Check lints".into(),
            ..ApprovalRequest::default()
        });
    });
    rt.frame(0.0);

    for key in [
        "primary-entry-4",
        "primary-entry-5",
        "primary-appr-appr-new",
    ] {
        let (_, op) = presented_of(&rt, key);
        assert!(
            op < 0.1,
            "new item `{key}` should start at entrance opacity, got {op}"
        );
    }
    // Existing settled items stay at opacity 1.0.
    let (_, old_op) = presented_of(&rt, "primary-entry-3");
    assert!(
        (old_op - 1.0).abs() < 1e-3,
        "earlier settled item must not restart when new items arrive, got {old_op}"
    );

    // Advance past duration + max stagger (180 ms + 72 ms).
    rt.frame(0.30);
    rt.frame(DT_60HZ);
    for key in [
        "primary-entry-4",
        "primary-entry-5",
        "primary-appr-appr-new",
    ] {
        let (rect, op) = presented_of(&rt, key);
        let want_y = expected_screen_y(&rt, key);
        assert!(
            (op - 1.0).abs() < 1e-3,
            "`{key}` must reach opacity 1.0 after entrance, got {op}"
        );
        assert!(
            (rect[1] - want_y).abs() < 0.5,
            "`{key}` must settle at target y: presented={} want_y={want_y}",
            rect[1]
        );
    }
    assert!(
        !rt.animating(),
        "tool step should finish animating (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );
    assert_eq!(rt.next_wake(), None);
}

#[test]
fn transcript_motion_streaming_updates_and_handoff_never_restart_entrance() {
    let st = clean_room_state(vec![user_entry(1, "Explain the diff.")]);
    let mut rt = mount_settled(st, (1200.0, 900.0));

    // Streaming live text starts.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.busy = true;
        room.live_blocks = vec![text_block("First")];
    });
    rt.frame(0.0);
    let (_, op0) = presented_of(&rt, "primary-live-0-row");
    assert!(
        op0 < 0.1,
        "new streaming block must enter from opacity 0, got {op0}"
    );

    // Advance partway, then deliver several streaming text deltas.
    rt.frame(0.06);
    let (_, mut prev_op) = presented_of(&rt, "primary-live-0-row");
    assert!(
        prev_op > 0.4,
        "streaming block should progress smoothly, got {prev_op}"
    );

    for chunk in [
        "First sentence of the answer.",
        "First sentence of the answer. Second sentence streaming in.",
        "First sentence of the answer. Second sentence streaming in. Third sentence.",
    ] {
        rt.update(move |st, tx| {
            tx.instant();
            let room = st.app.rooms.get_mut(&101).unwrap();
            room.live_blocks = vec![text_block(chunk)];
        });
        rt.frame(0.04);
        let (_, cur_op) = presented_of(&rt, "primary-live-0-row");
        assert!(
            cur_op + 1e-3 >= prev_op,
            "streaming text delta must never restart entrance: prev={prev_op} cur={cur_op}"
        );
        prev_op = cur_op;
    }
    assert!(
        (prev_op - 1.0).abs() < 1e-3,
        "streaming block should finish its entrance cleanly, got {prev_op}"
    );

    // Hand-off from live_blocks to finalized Assistant entry must not blink back to opacity 0.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.busy = false;
        room.live_blocks.clear();
        let finalized = assistant_entry(
            2,
            vec![text_block(
                "First sentence of the answer. Second sentence streaming in. Third sentence.",
            )],
            "stop",
        );
        room.entries.insert(2, finalized);
        room.entry_revs.insert(2, 1);
        room.order.push(2);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt.frame(0.0);
    let (_, handoff_op) = presented_of(&rt, "primary-entry-2");
    assert!(
        (handoff_op - 1.0).abs() < 1e-3,
        "finalized assistant hand-off must stay opaque instead of blinking from 0, got {handoff_op}"
    );

    // Updating a settled tool step (running -> done) must never restart its entrance.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        let call_entry = assistant_entry(
            3,
            vec![tool_call_block("call-9", "bash", "echo hi")],
            "toolUse",
        );
        room.entries.insert(3, call_entry);
        room.order.push(3);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt.frame(0.0);
    rt.frame(0.25);
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "tool step should finish animating (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );

    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        let res = tool_result_entry(4, "call-9", "bash", "hi");
        room.entries.insert(4, res);
        room.order.push(4);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt.frame(0.0);
    let (_, tool_op) = presented_of(&rt, "primary-tc-3-0-call-9");
    assert!(
        (tool_op - 1.0).abs() < 1e-3,
        "tool status update (running -> done) must not restart step entrance, got {tool_op}"
    );
}

#[test]
fn transcript_motion_respects_reduced_auto_and_full_preferences() {
    // 1. MotionPref::Reduced (even when OS reduced motion is false): final state immediately, no wake.
    let mut st_red = clean_room_state(vec![user_entry(1, "History")]);
    st_red.app.motion = MotionPref::Reduced;
    let mut rt_red = mount_settled(st_red, (1200.0, 900.0));
    rt_red.set_system_reduced_motion(false);
    append_entry(&mut rt_red, user_entry(2, "Instant under Reduced"));
    rt_red.frame(0.0);
    let info_red = elem_info(&rt_red, "primary-entry-2");
    let (rect_red, op_red) = presented_of(&rt_red, "primary-entry-2");
    assert!(
        (op_red - 1.0).abs() < 1e-3,
        "Reduced must draw final opacity immediately: {op_red}"
    );
    assert!(
        (rect_red[1] - info_red.target[1]).abs() < 0.5,
        "Reduced must draw final y immediately"
    );
    assert!(!rt_red.animating(), "Reduced must not animate");
    assert_eq!(rt_red.next_wake(), None, "Reduced must arm no wake");

    // 2. MotionPref::Auto + OS reduced motion ON: final state immediately, no wake.
    let mut st_auto = clean_room_state(vec![user_entry(1, "History")]);
    st_auto.app.motion = MotionPref::Auto;
    let mut rt_auto = Runtime::new(
        st_auto,
        crate::ui::render_root,
        (1200.0, 900.0),
        Env::new(true, 1.0),
    );
    rt_auto.set_system_reduced_motion(true);
    rt_auto.frame(0.0);
    append_entry(
        &mut rt_auto,
        user_entry(2, "Instant under Auto + OS Reduced"),
    );
    rt_auto.frame(0.0);
    let (_, op_auto) = presented_of(&rt_auto, "primary-entry-2");
    assert!(
        (op_auto - 1.0).abs() < 1e-3,
        "Auto + OS Reduced must draw final opacity: {op_auto}"
    );
    assert!(!rt_auto.animating());
    assert_eq!(rt_auto.next_wake(), None);

    // 3. MotionPref::Full + OS reduced motion ON: still animates smoothly and settles cleanly.
    let mut st_full = clean_room_state(vec![user_entry(1, "History")]);
    st_full.app.motion = MotionPref::Full;
    let mut rt_full = Runtime::new(
        st_full,
        crate::ui::render_root,
        (1200.0, 900.0),
        Env::new(true, 1.0),
    );
    rt_full.set_system_reduced_motion(true);
    rt_full.frame(0.0);
    append_entry(&mut rt_full, user_entry(2, "Animated under Full"));
    rt_full.frame(0.0);
    let (_, op_full0) = presented_of(&rt_full, "primary-entry-2");
    assert!(
        op_full0 < 0.1,
        "Full must animate even under OS reduced motion, got {op_full0}"
    );
    assert!(rt_full.animating());
    rt_full.frame(0.25);
    let (_, op_full1) = presented_of(&rt_full, "primary-entry-2");
    assert!((op_full1 - 1.0).abs() < 1e-3);
    assert!(!rt_full.animating());
    assert_eq!(rt_full.next_wake(), None);
}

#[test]
fn transcript_motion_skips_reconnect_reload_session_switch_and_earlier_history() {
    // 1. Empty stub -> initial full View snapshot must not animate.
    let st = clean_room_state(vec![]);
    let mut rt = mount_settled(st, (1200.0, 900.0));
    rt.update(|st, tx| {
        tx.instant();
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 101,
                    title: "Session".into(),
                    ..ConversationHeader::default()
                },
                full: true,
                order: Some(vec![10, 11]),
                order_from: None,
                entries: vec![
                    user_entry(10, "Loaded history prompt"),
                    assistant_entry(11, vec![text_block("Loaded history reply")], "stop"),
                ],
                ..ViewPayload::default()
            },
        ))));
    });
    rt.frame(0.0);
    assert!((presented_of(&rt, "primary-entry-10").1 - 1.0).abs() < 1e-3);
    assert!((presented_of(&rt, "primary-entry-11").1 - 1.0).abs() < 1e-3);
    assert!(elem_info(&rt, "primary-entry-10").loop_phase.is_none());
    assert!(elem_info(&rt, "primary-entry-11").loop_phase.is_none());
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "initial full snapshot must not animate (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );

    // 2. Reconnect / full reload with additional offline messages must not animate.
    rt.update(|st, tx| {
        tx.instant();
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 101,
                    title: "Session".into(),
                    ..ConversationHeader::default()
                },
                full: true,
                order: Some(vec![10, 11, 12]),
                order_from: None,
                entries: vec![user_entry(12, "Arrived while disconnected")],
                ..ViewPayload::default()
            },
        ))));
    });
    rt.frame(0.0);
    assert!((presented_of(&rt, "primary-entry-12").1 - 1.0).abs() < 1e-3);
    assert!(elem_info(&rt, "primary-entry-12").loop_phase.is_none());
    rt.frame(DT_60HZ);
    assert!(!rt.animating(), "full view reconnect must not animate");

    // 3. Prepending earlier history entries (id < baseline_max_entry_id) must not animate.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        let older = user_entry(5, "Earlier context row");
        room.entries.insert(5, older);
        room.order.insert(0, 5);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt.frame(0.0);
    assert!((presented_of(&rt, "primary-entry-5").1 - 1.0).abs() < 1e-3);
    assert!(elem_info(&rt, "primary-entry-5").loop_phase.is_none());
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "prepended earlier history must not animate"
    );

    // 4. Switching sessions and returning must not animate history.
    rt.update(|st, tx| {
        tx.instant();
        st.app.active_session = Some(102);
    });
    rt.frame(0.0);
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "switching to another session must not animate history"
    );
    rt.update(|st, tx| {
        tx.instant();
        st.app.active_session = Some(101);
    });
    rt.frame(0.0);
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "returning to an earlier session must not replay entrances"
    );
}

#[test]
fn transcript_motion_pinned_scroll_stays_pinned_during_entrances_and_tool_growth() {
    // Seed enough entries to overflow a 480 pt viewport.
    let mut entries = Vec::new();
    for i in 1..=14u64 {
        entries.push(user_entry(
            i * 2 - 1,
            &format!("Prompt turn {i} with enough text to wrap cleanly."),
        ));
        entries.push(assistant_entry(
            i * 2,
            vec![text_block(&format!(
                "Response turn {i} explaining details line by line so the transcript scrolls past the viewport."
            ))],
            "stop",
        ));
    }
    let st = clean_room_state(entries);
    let mut rt = mount_settled(st, (1000.0, 480.0));
    rt.update(|_, tx| tx.scroll_to_bottom_instant("primary-scroll"));
    rt.frame(DT_60HZ);

    let (_, initial_y) = rt
        .scroll_offset_f64("primary-scroll")
        .expect("primary-scroll offset");
    assert!(
        initial_y > 100.0,
        "transcript should overflow viewport, y={initial_y}"
    );
    assert!(
        !rt.state
            .pane_scroll
            .borrow()
            .get("primary")
            .is_some_and(|p| p.far_from_bottom),
        "scroll must start pinned at bottom"
    );

    // Append a new message + live tool slot, then expand tool output while stepping at 60 Hz.
    append_entry(&mut rt, user_entry(30, "Now run the test suite."));
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.busy = true;
        room.live.tools.push(ClientToolSlot {
            call_id: "slot-pin".into(),
            task_id: None,
            name: "bash".into(),
            status: "running".into(),
            output: None,
            details: None,
        });
    });
    rt.frame(0.0);

    let mut prev_scroll_y = rt.scroll_offset_f64("primary-scroll").unwrap().1;
    for step in 0..16 {
        if step == 4 {
            rt.update(|st, _| {
                let room = st.app.rooms.get_mut(&101).unwrap();
                room.live.tools[0].output = Some(
                    "running 12 tests\ntest alpha ... ok\ntest beta ... ok\ntest gamma ... ok\n\
                     test delta ... ok\ntest result: ok. 12 passed"
                        .into(),
                );
            });
        }
        rt.frame(DT_60HZ);
        let (_, cur_y) = rt.scroll_offset_f64("primary-scroll").unwrap();
        assert!(
            cur_y + 1.0 >= prev_scroll_y,
            "pinned scroll must not bounce upward while items enter/expand (step {step}: prev={prev_scroll_y} cur={cur_y})"
        );
        assert!(
            !rt.state
                .pane_scroll
                .borrow()
                .get("primary")
                .is_some_and(|p| p.far_from_bottom),
            "pinned scroll must stay pinned (step {step})"
        );
        prev_scroll_y = cur_y;
    }

    assert!(
        prev_scroll_y > initial_y,
        "pinned scroll should advance with newly arrived content: initial={initial_y} final={prev_scroll_y}"
    );
}

#[test]
fn transcript_motion_tool_body_expands_smoothly_and_settles() {
    let st = clean_room_state(vec![
        user_entry(1, "Inspect file"),
        assistant_entry(
            2,
            vec![tool_call_block("call-exp", "bash", "ls -la")],
            "toolUse",
        ),
        tool_result_entry(
            3,
            "call-exp",
            "bash",
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8",
        ),
    ]);
    let mut rt = mount_settled(st, (1200.0, 900.0));
    let card_key = "primary-tc-2-0-call-exp";
    let hdr_key = "primary-tc-2-0-call-exp-hdr";
    let collapsed_h = presented_of(&rt, card_key).0[3];

    // Click the tool header to expand the body.
    let r = rect_of(&rt, hdr_key);
    let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    rt.pointer_move(cx, cy);
    rt.frame(DT_60HZ);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(DT_60HZ);

    let mid_h = presented_of(&rt, card_key).0[3];
    // Step past the critically damped spring's full settling tail (~0.75 s for a 180 ms spring).
    for _ in 0..45 {
        rt.frame(DT_60HZ);
    }
    let expanded_h = presented_of(&rt, card_key).0[3];

    assert!(
        expanded_h > collapsed_h + 40.0,
        "tool card must expand when toggled: collapsed={collapsed_h} expanded={expanded_h}"
    );
    assert!(
        mid_h > collapsed_h && mid_h < expanded_h,
        "tool card height should glide smoothly rather than snapping in one frame: collapsed={collapsed_h} mid={mid_h} expanded={expanded_h}"
    );
    assert!(
        !rt.animating(),
        "tool card expansion must settle with no ongoing animation"
    );
    assert_eq!(rt.next_wake(), None, "settled tool card must arm no wake");
}

#[test]
fn transcript_motion_zero_view_rebuilds_during_animation_and_hidden_window_sleeps() {
    thread_local! {
        static VIEW_BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn counting_view(s: &DesktopState, cx: &mut Cx<DesktopState>) -> El {
        VIEW_BUILDS.with(|c| c.set(c.get() + 1));
        crate::ui::render_root(s, cx)
    }
    VIEW_BUILDS.with(|c| c.set(0));

    let st = clean_room_state(vec![
        user_entry(1, "Baseline turn"),
        assistant_entry(2, vec![text_block("Baseline reply")], "stop"),
    ]);
    let mut rt = Runtime::new(st, counting_view, (1200.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(DT_60HZ);

    // Append one new item and commit it (1 view rebuild for the state change).
    append_entry(&mut rt, user_entry(3, "Animate without view rebuilds"));
    rt.frame(0.0);
    assert!(rt.animating());
    let builds_after_commit = VIEW_BUILDS.with(Cell::get);

    // Advance through the entire entrance at 60 Hz: opacity progresses 0 -> 1 with 0 view rebuilds.
    let mut saw_mid = false;
    for _ in 0..16 {
        rt.frame(DT_60HZ);
        let (_, op) = presented_of(&rt, "primary-entry-3");
        if op > 0.1 && op < 0.99 {
            saw_mid = true;
        }
    }
    assert!(
        saw_mid,
        "item must progress through intermediate opacity frames"
    );
    assert_eq!(
        VIEW_BUILDS.with(Cell::get),
        builds_after_commit,
        "entrance animation frames must trigger 0 view rebuilds"
    );
    assert!(
        !rt.animating(),
        "tool step should finish animating (wake={:?}, moving={:?})",
        rt.next_wake(),
        moving_keys(&rt)
    );
    assert_eq!(rt.next_wake(), None);

    // Hidden window mid-animation must arm no wake.
    append_entry(&mut rt, user_entry(4, "Hidden window check"));
    rt.frame(0.0);
    assert!(rt.animating());
    rt.set_live_visible(false);
    assert_eq!(
        rt.next_wake(),
        None,
        "a hidden window must arm no wake for transcript motion"
    );
}

#[test]
fn transcript_motion_ask_card_inline_artifact_and_live_tool_output_growth() {
    let st = clean_room_state(vec![user_entry(1, "Create an inline preview and ask me.")]);
    let mut rt = mount_settled(st, (1200.0, 900.0));

    // 1. Live tool slot arrives, then its output body arrives on an unprompted update and expands.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.busy = true;
        room.live.tools.push(ClientToolSlot {
            call_id: "live-grow".into(),
            task_id: None,
            name: "bash".into(),
            status: "running".into(),
            output: None,
            details: None,
        });
    });
    rt.frame(0.0);
    let slot_key = "primary-lt-live-grow";
    let (_, slot_op0) = presented_of(&rt, slot_key);
    assert!(
        slot_op0 < 0.1,
        "new live tool slot must start at entrance opacity, got {slot_op0}"
    );
    rt.frame(0.25);
    rt.frame(DT_60HZ);
    let collapsed_h = presented_of(&rt, slot_key).0[3];

    // Output arrives on an unprompted commit: height grows smoothly rather than snapping in 1 frame.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.tools[0].output = Some(
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10"
                .into(),
        );
    });
    rt.frame(0.0);
    rt.frame(DT_60HZ);
    let mid_h = presented_of(&rt, slot_key).0[3];
    for _ in 0..45 {
        rt.frame(DT_60HZ);
    }
    let expanded_h = presented_of(&rt, slot_key).0[3];
    assert!(
        expanded_h > collapsed_h + 40.0,
        "live tool slot must expand when output arrives: collapsed={collapsed_h} expanded={expanded_h}"
    );
    assert!(
        mid_h > collapsed_h && mid_h < expanded_h,
        "live tool slot height should grow smoothly: collapsed={collapsed_h} mid={mid_h} expanded={expanded_h}"
    );

    // 2. AskCard (approval with parsed form) and inline artifact card both enter smoothly.
    // First mount the running artifact tool call so the activity group is already settled,
    // then deliver the completed inline artifact result + AskCard to test their own entrances.
    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.live.busy = false;
        room.live.tools.clear();
        let art_call = assistant_entry(
            2,
            vec![ClientBlock::ToolCall {
                id: "art-call-1".into(),
                name: "artifact".into(),
                args: json!({ "id": "demo-card", "inline": true }),
                clipped: None,
                partial: None,
            }],
            "toolUse",
        );
        room.entries.insert(2, art_call);
        room.order.push(2);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt.frame(0.0);
    rt.frame(0.30);
    rt.frame(DT_60HZ);

    rt.update(|st, tx| {
        tx.instant();
        let room = st.app.rooms.get_mut(&101).unwrap();
        let art_res = ClientEntry::ToolResult {
            id: 3,
            call_id: "art-call-1".into(),
            name: "artifact".into(),
            text: "Published".into(),
            is_error: false,
            at: Some(START_MS + 3000),
            details: Some(json!({
                "inline": true,
                "id": "demo-card",
                "title": "Demo Card",
                "version": 1
            })),
            clipped: None,
            images: None,
            partial: None,
        };
        room.entries.insert(3, art_res);
        room.order.push(3);
        room.entries_rev = room.entries_rev.wrapping_add(1);
        room.approvals.push(ApprovalRequest {
            id: "ask-1".into(),
            tool: "ask".into(),
            subject: "Pick a target".into(),
            form: Some(json!({
                "title": "Choose target",
                "fields": [{
                    "name": "env",
                    "label": "Environment"
                }]
            })),
            ..ApprovalRequest::default()
        });
    });
    rt.frame(0.0);

    let (_, ask_op0) = presented_of(&rt, "primary-ask-ask-1");
    assert!(
        ask_op0 < 0.1,
        "new AskCard must enter from opacity 0, got {ask_op0}"
    );
    let (_, iart_op0) = presented_of(&rt, "primary-iart-art-call-1");
    assert!(
        iart_op0 < 0.1,
        "new inline artifact must enter from opacity 0, got {iart_op0}"
    );

    rt.frame(0.30);
    rt.frame(DT_60HZ);
    assert!((presented_of(&rt, "primary-ask-ask-1").1 - 1.0).abs() < 1e-3);
    assert!((presented_of(&rt, "primary-iart-art-call-1").1 - 1.0).abs() < 1e-3);
    assert!(!rt.animating());
    assert_eq!(rt.next_wake(), None);
}

/// Finds the drawn isolating-layer opacity in `rt.instances()` wrapping `rect` (within 20 pt).
fn drawn_layer_opacity_near(rt: &Runtime<DesktopState>, rect: [f32; 4]) -> Option<f32> {
    rt.instances().iter().find_map(|inst| {
        (inst.kind().is_some_and(|k| format!("{k:?}") == "Layer")
            && (inst.rect[1] - rect[1]).abs() < 20.0
            && (inst.rect[3] - rect[3]).abs() < 20.0)
            .then_some(inst.fill[3])
    })
}

/// Regression test for the real transcript column wrapper path (`render_root` ->
/// `render_transcript_pane` -> `primary-col`) driven by `App::headless_runtime` (which enables
/// `motion_needs_cause` and runs `crate::poll`), verifying:
/// 1. `primary-col` uses `mount_whole()` rather than `instant_entrances()` so later entrances in
///    its subtree are never suppressed.
/// 2. Incoming entries and live tool slots delivered via `ServerEvent::View { full: false }` draw
///    strictly between start and final pose (both `presented` and the actual `Layer` instance in
///    `rt.instances()`) at ~60–90 ms, reach final pose by ~180–200 ms, and arm zero wakes once
///    settled.
/// 3. An opened empty session animates its very first incoming message (previously skipped on
///    `ed6c8ea` because `segments_seeded` stayed `false`).
/// 4. Interactive commits (`Commit::Animate`) do not double with Rune's implicit 300 ms
///    `Transition::opacity()`, and `MotionPref::Reduced` lands immediately with zero wakes.
#[test]
fn transcript_motion_drawn_entrance_via_real_transcript_column_and_poll() {
    use std::sync::mpsc;

    // 1. Active session with initial history delivered through `poll()` + `ServerEvent::View`.
    let (ev_tx, ev_rx) = mpsc::channel();
    let spec = rune::AppSpec {
        poll: Some(crate::poll),
        ..rune::AppSpec::new(
            "motion-reg-active",
            (1200.0, 900.0),
            || unreachable!(),
            crate::ui::render_root,
        )
    };
    let app = rune::App::new(spec).init(move || {
        let mut st = DesktopState::new_with_demo(None, Some(ev_rx), false);
        st.app.motion = MotionPref::Auto;
        st.app.active_session = Some(101);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 101,
                    title: "Session".into(),
                    ..ConversationHeader::default()
                },
                full: true,
                order: Some(vec![1, 2]),
                order_from: None,
                entries: vec![
                    user_entry(1, "Earlier prompt"),
                    assistant_entry(2, vec![text_block("Earlier reply")], "stop"),
                ],
                ..ViewPayload::default()
            },
        ))));
        st
    });
    let mut rt = app.headless_runtime((1200.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(DT_60HZ);
    rt.frame(5.0); // idle gap before new traffic arrives
    assert!(!rt.animating());
    assert_eq!(rt.next_wake(), None);

    // Ensure neither `primary-col` nor any ancestor of transcript items carries `instant_entrances`.
    let primary_col_instant = rt
        .core()
        .tree
        .nodes
        .iter()
        .find(|n| n.key.as_deref() == Some("primary-col"))
        .expect("primary-col node")
        .instant_entrances();
    assert!(
        !primary_col_instant,
        "primary-col must not set instant_entrances() (use mount_whole() instead)"
    );

    // Deliver a new user message through the real BackendEvent -> poll() path.
    ev_tx
        .send(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 101,
                    title: "Session".into(),
                    ..ConversationHeader::default()
                },
                full: false,
                order: Some(vec![3]),
                order_from: Some(2),
                entries: vec![user_entry(3, "Brand new incoming message")],
                ..ViewPayload::default()
            },
        ))))
        .unwrap();

    // Frame 0: starts invisible and offset downward.
    rt.frame(0.0);
    let info0 = elem_info(&rt, "primary-entry-3");
    let (rect0, op0) = presented_of(&rt, "primary-entry-3");
    assert!(op0 < 0.05, "entry must start near opacity 0, got {op0}");
    assert!(
        rect0[1] - info0.target[1] > 8.0,
        "entry must start offset downward: rect_y={} target_y={}",
        rect0[1],
        info0.target[1]
    );
    assert!(rt.animating());

    // Advance 75 ms (within 60–90 ms): both `presented` AND the drawn isolating `Layer` in
    // `rt.instances()` must be strictly between start and final pose.
    for _ in 0..5 {
        rt.frame(0.015);
    }
    let info_mid = elem_info(&rt, "primary-entry-3");
    let (rect_mid, op_mid) = presented_of(&rt, "primary-entry-3");
    let dy_mid = rect_mid[1] - info_mid.target[1];
    let layer_alpha_mid = drawn_layer_opacity_near(&rt, rect_mid)
        .expect("mid-entrance item must emit an isolating Layer instance in paint");
    assert!(
        op_mid > 0.35 && op_mid < 0.90,
        "at 75 ms effective opacity must be clearly mid-flight, got {op_mid}"
    );
    assert!(
        (layer_alpha_mid - op_mid).abs() < 0.02,
        "drawn Layer fill[3] ({layer_alpha_mid}) must match presented opacity ({op_mid})"
    );
    assert!(
        dy_mid > 1.5 && dy_mid < 9.0,
        "at 75 ms drawn vertical offset must be strictly mid-flight, got dy={dy_mid}"
    );

    // Advance to 200 ms: reaches final pose (opacity 1.0, offset 0, no isolating layer).
    rt.frame(0.125);
    let info_end = elem_info(&rt, "primary-entry-3");
    let (rect_end, op_end) = presented_of(&rt, "primary-entry-3");
    assert!(
        (op_end - 1.0).abs() < 1e-3,
        "entry must reach opacity 1.0 by 200 ms, got {op_end}"
    );
    assert!(
        (rect_end[1] - info_end.target[1]).abs() < 0.5,
        "entry must settle at target y by 200 ms: rect_y={} target_y={}",
        rect_end[1],
        info_end.target[1]
    );
    assert!(
        drawn_layer_opacity_near(&rt, rect_end).is_none(),
        "settled item must not keep an isolating opacity layer"
    );
    // Drain Rune's 1–2 frame sub-pixel landing glide (`pixel_snap`): then zero wakes remain.
    rt.frame(DT_60HZ);
    rt.frame(DT_60HZ);
    assert!(
        !rt.animating(),
        "must stop animating after settle (sources={:#x}, wake={:?}, moving={:?})",
        rt.core().motion.anim_sources(),
        rt.next_wake(),
        moving_keys(&rt)
    );
    assert_eq!(rt.next_wake(), None);

    // 2. Live tool slot via normal View update: visibly mid-flight at 75 ms, settled by 180–200 ms.
    ev_tx
        .send(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 101,
                    title: "Session".into(),
                    ..ConversationHeader::default()
                },
                full: false,
                live: pp_protocol::types::ClientLiveUpdate {
                    busy: true,
                    tools: vec![ClientToolSlot {
                        call_id: "tc-reg".into(),
                        task_id: None,
                        name: "bash".into(),
                        status: "running".into(),
                        output: None,
                        details: None,
                    }],
                    ..pp_protocol::types::ClientLiveUpdate::default()
                },
                ..ViewPayload::default()
            },
        ))))
        .unwrap();
    rt.frame(0.0);
    for _ in 0..5 {
        rt.frame(0.015);
    }
    let (tc_rect_mid, tc_op_mid) = presented_of(&rt, "primary-lt-tc-reg");
    let tc_dy_mid = tc_rect_mid[1] - expected_screen_y(&rt, "primary-lt-tc-reg");
    let tc_layer_mid = drawn_layer_opacity_near(&rt, tc_rect_mid)
        .expect("mid-entrance live tool slot must emit an isolating Layer instance");
    assert!(
        tc_op_mid > 0.35 && tc_op_mid < 0.90,
        "live tool slot at 75 ms must be mid-flight, got op={tc_op_mid}"
    );
    assert!(
        (tc_layer_mid - tc_op_mid).abs() < 0.02,
        "live tool drawn layer alpha ({tc_layer_mid}) must match presented ({tc_op_mid})"
    );
    assert!(
        tc_dy_mid > 1.0 && tc_dy_mid < 7.0,
        "live tool slot at 75 ms must have visible upward travel remaining, got dy={tc_dy_mid}"
    );
    rt.frame(0.115);
    rt.frame(DT_60HZ);
    let (tc_rect_end, tc_op_end) = presented_of(&rt, "primary-lt-tc-reg");
    assert!((tc_op_end - 1.0).abs() < 1e-3);
    assert!((tc_rect_end[1] - expected_screen_y(&rt, "primary-lt-tc-reg")).abs() < 0.5);

    // 3. Empty session opened via `View { full: true, order: [] }` -> first incoming message via
    // `View { full: false }` must animate (this failed on `ed6c8ea` where op was 1.0 on frame 0).
    let (ev_tx_empty, ev_rx_empty) = mpsc::channel();
    let spec_empty = rune::AppSpec {
        poll: Some(crate::poll),
        ..rune::AppSpec::new(
            "motion-reg-empty",
            (1200.0, 900.0),
            || unreachable!(),
            crate::ui::render_root,
        )
    };
    let app_empty = rune::App::new(spec_empty).init(move || {
        let mut st = DesktopState::new_with_demo(None, Some(ev_rx_empty), false);
        st.app.motion = MotionPref::Auto;
        st.app.active_session = Some(202);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 202,
                    title: "Empty".into(),
                    ..ConversationHeader::default()
                },
                full: true,
                order: Some(vec![]),
                order_from: None,
                entries: vec![],
                ..ViewPayload::default()
            },
        ))));
        st
    });
    let mut rt_empty = app_empty.headless_runtime((1200.0, 900.0), Env::new(true, 1.0));
    rt_empty.frame(0.0);
    rt_empty.frame(DT_60HZ);
    ev_tx_empty
        .send(BackendEvent::Server(ServerEvent::View(Box::new(
            ViewPayload {
                conversation: ConversationHeader {
                    id: 202,
                    title: "Empty".into(),
                    ..ConversationHeader::default()
                },
                full: false,
                order: Some(vec![1]),
                order_from: Some(0),
                entries: vec![user_entry(1, "First message in brand-new session")],
                ..ViewPayload::default()
            },
        ))))
        .unwrap();
    rt_empty.frame(0.0);
    let (_, empty_op0) = presented_of(&rt_empty, "primary-entry-1");
    assert!(
        empty_op0 < 0.05,
        "first message in empty session must start near opacity 0, got {empty_op0}"
    );
    for _ in 0..5 {
        rt_empty.frame(0.015);
    }
    let (empty_r_mid, empty_op_mid) = presented_of(&rt_empty, "primary-entry-1");
    assert!(
        empty_op_mid > 0.35 && empty_op_mid < 0.90,
        "first message at 75 ms must be mid-flight, got {empty_op_mid}"
    );
    assert!(
        drawn_layer_opacity_near(&rt_empty, empty_r_mid).is_some(),
        "first message at 75 ms must draw through an isolating opacity layer"
    );
    rt_empty.frame(0.130);
    assert!((presented_of(&rt_empty, "primary-entry-1").1 - 1.0).abs() < 1e-3);
    rt_empty.frame(DT_60HZ);
    rt_empty.frame(DT_60HZ);
    assert!(!rt_empty.animating());
    assert_eq!(rt_empty.next_wake(), None);

    // 4. Interactive commit (`Commit::Animate`, no `tx.instant()`): no 300 ms `Transition::opacity`
    // doubling on the item or its children — reaches full opacity 1.0 by 205 ms.
    let mut rt_anim = mount_settled(
        clean_room_state(vec![user_entry(1, "Baseline")]),
        (1200.0, 900.0),
    );
    rt_anim.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        let entry = user_entry(2, "Interactive arrival");
        room.entries.insert(2, entry);
        room.entry_revs.insert(2, 1);
        room.order.push(2);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt_anim.frame(0.0);
    rt_anim.frame(0.075);
    let (_, anim_op_mid) = presented_of(&rt_anim, "primary-entry-2");
    let (_, child_op_mid) = presented_of(&rt_anim, "primary-user-2-card");
    assert!(
        anim_op_mid > 0.35 && anim_op_mid < 0.90,
        "interactive arrival at 75 ms must be mid-flight without doubled fade, got {anim_op_mid}"
    );
    assert!(
        (child_op_mid - anim_op_mid).abs() < 1e-3,
        "child card must not stack a second 300 ms opacity fade on top of Sequence: parent={anim_op_mid} child={child_op_mid}"
    );
    rt_anim.frame(0.130);
    let (_, anim_op_end) = presented_of(&rt_anim, "primary-entry-2");
    let (_, child_op_end) = presented_of(&rt_anim, "primary-user-2-card");
    assert!(
        (anim_op_end - 1.0).abs() < 1e-3 && (child_op_end - 1.0).abs() < 1e-3,
        "interactive arrival and child must reach opacity 1.0 by ~205 ms (no 300 ms implicit fade tail): parent={anim_op_end} child={child_op_end}"
    );

    // 5. Reduced motion on an interactive commit (`Commit::Animate`): lands at final pose on
    // frame 0 with no isolating layer, no `REDUCED_FADE`, and zero wakes.
    let mut st_red = clean_room_state(vec![user_entry(1, "Baseline")]);
    st_red.app.motion = MotionPref::Reduced;
    let mut rt_red = mount_settled(st_red, (1200.0, 900.0));
    rt_red.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        let entry = user_entry(2, "Reduced interactive arrival");
        room.entries.insert(2, entry);
        room.entry_revs.insert(2, 1);
        room.order.push(2);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    rt_red.frame(0.0);
    let info_red = elem_info(&rt_red, "primary-entry-2");
    let (rect_red, op_red) = presented_of(&rt_red, "primary-entry-2");
    assert!(
        (op_red - 1.0).abs() < 1e-3,
        "Reduced motion must draw opacity 1.0 on frame 0 even on Commit::Animate, got {op_red}"
    );
    assert!((rect_red[1] - info_red.target[1]).abs() < 0.5);
    assert!(drawn_layer_opacity_near(&rt_red, rect_red).is_none());
    assert!(
        !rt_red.animating(),
        "Reduced motion must not animate on Commit::Animate (moving={:?})",
        moving_keys(&rt_red)
    );
    assert_eq!(rt_red.next_wake(), None);
}
