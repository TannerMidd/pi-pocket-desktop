// T-51: transcript leftovers after T-43 and B2-17b (X-118, X-120, X-99, X-127, X-128, X-129, X-53).

use pp_protocol::types::{
    ApprovalRequest, ClientBlock, ClientEntry, ClientToolSlot, SubagentSummary, ToolDecision,
};
use pp_state::ThinkingMode;
use rune::{Env, Runtime};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::check::rect_of;

#[path = "perf_tests.rs"]
mod perf_tests;

const START_MS: u64 = 1_700_000_000_000;

fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn advance(rt: &mut Runtime<DesktopState>, start: f64, frames: usize) {
    for step in 0..frames {
        rt.frame(start + step as f64 * 0.25);
    }
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
}

fn text_of(rt: &Runtime<DesktopState>, key: &str) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .and_then(|e| e.text.clone())
}

fn click_key(rt: &mut Runtime<DesktopState>, key: &str, now: f64) {
    let r = rect_of(rt, key);
    let x = r[0] + r[2] / 2.0;
    let y = r[1] + r[3] / 2.0;
    rt.pointer_move(x, y);
    rt.frame(now);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, now + 0.1, 6);
}

fn room_state(entries: Vec<ClientEntry>) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.thinking_mode = ThinkingMode::Folded;
    st.app.fold_activity = false;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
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

fn user(id: u64, words: &str) -> ClientEntry {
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

fn assistant(id: u64, blocks: Vec<ClientBlock>, stop: &str) -> ClientEntry {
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

fn words(text: &str) -> ClientBlock {
    ClientBlock::Text { text: text.into() }
}

fn call(id: &str, name: &str) -> ClientBlock {
    ClientBlock::ToolCall {
        id: id.into(),
        name: name.into(),
        args: json!({ "command": "echo hi", "path": "src/lib.rs" }),
        clipped: None,
        partial: None,
    }
}

fn thought(text: &str) -> ClientBlock {
    ClientBlock::Thinking {
        text: text.into(),
        redacted: None,
        partial: None,
    }
}

fn result(id: u64, call_id: &str, name: &str) -> ClientEntry {
    ClientEntry::ToolResult {
        id,
        call_id: call_id.into(),
        name: name.into(),
        text: "ok".into(),
        is_error: false,
        at: Some(START_MS + id * 1000),
        details: None,
        clipped: None,
        images: None,
        partial: None,
    }
}

// ── X-118: answer actions only under a final answer ─────────────────────────────────────────

#[test]
fn t51_x118_no_answer_actions_under_a_step_between_tool_calls() {
    let st = room_state(vec![
        user(1, "Check the build please."),
        assistant(
            2,
            vec![words("STEP_WORDS before the call"), call("c-1", "bash")],
            "toolUse",
        ),
        result(3, "c-1", "bash"),
        assistant(4, vec![words("FINAL_WORDS of the answer")], "stop"),
    ]);
    let rt = run(st, (1280.0, 1400.0));
    assert!(has_text(&rt, "STEP_WORDS") && has_text(&rt, "FINAL_WORDS"));
    assert!(
        !has_key(&rt, "primary-act-2"),
        "X-118: a step between tool calls (stopReason toolUse) must have no answer actions"
    );
    assert!(
        has_key(&rt, "primary-act-4"),
        "X-118: the final answer keeps its answer actions"
    );
}

// ── X-120: the web order below the rows ─────────────────────────────────────────────────────

#[test]
fn t51_x120_live_line_is_last_below_pending_shells_and_approvals() {
    let mut st = room_state(vec![user(1, "Run the tests.")]);
    let room = st.app.rooms.get_mut(&101).expect("room 101");
    room.live.busy = true;
    room.live_blocks = vec![words("LIVE_STREAM_WORDS being written")];
    room.live.tools = vec![ClientToolSlot {
        call_id: "sh-slot-9".into(),
        name: "pocket.shell".into(),
        status: "running".into(),
        output: None,
        details: Some(json!({ "command": "cargo check" })),
        task_id: Some(9),
    }];
    room.approvals = vec![ApprovalRequest {
        id: "appr-t51".into(),
        conversation_id: Some(101),
        tool: "bash".into(),
        subject: "cargo test".into(),
        reason: "Run tests".into(),
        command: Some("cargo test".into()),
        ..ApprovalRequest::default()
    }];
    room.entries_rev = room.entries_rev.wrapping_add(1);

    let rt = run(st, (1280.0, 2400.0));
    let y = |key: &str| rect_of(&rt, key)[1];
    let stream = rt
        .elements()
        .iter()
        .find(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|t| t.contains("LIVE_STREAM_WORDS"))
        })
        .map(|e| e.rect[1])
        .expect("the live words must show");
    let shells = y("primary-sh-pending");
    let approvals = y("primary-approvals");
    let line = y("primary-liveline");
    assert!(
        stream < shells && shells < approvals && approvals < line,
        "X-120: the order must be live words, pending shells, approvals, live line: \
         words={stream} shells={shells} approvals={approvals} line={line}"
    );
    assert!(
        !has_key(&rt, "primary-lt-sh-slot-9"),
        "X-120: a `!` shell slot shows once, as its pending row"
    );
}

#[test]
fn t51_x120_run_failure_and_stopped_line_sit_above_the_live_line() {
    // Compaction keeps the live line up while the room is idle: the failure box shows too.
    let mut st = room_state(vec![user(1, "Compact please.")]);
    if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
        sess.failed = Some(true);
        sess.failure = Some("RUN_FAILURE_TEXT from the gateway".into());
    }
    let room = st.app.rooms.get_mut(&101).expect("room 101");
    room.live.compactions = vec![
        serde_json::from_value(json!({
            "reason": "manual",
        }))
        .expect("compaction"),
    ];
    room.entries_rev = room.entries_rev.wrapping_add(1);

    let rt = run(st, (1280.0, 1400.0));
    assert!(
        has_key(&rt, "primary-run-failure"),
        "setup: the failure box shows"
    );
    assert!(
        has_key(&rt, "primary-liveline"),
        "setup: the live line shows"
    );
    let failure = rect_of(&rt, "primary-run-failure")[1];
    let line = rect_of(&rt, "primary-liveline")[1];
    assert!(
        failure < line,
        "X-120: the run failure box must sit above the live line: failure={failure} line={line}"
    );
    let footers = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("primary-stopped-early"))
        .count();
    assert!(
        footers <= 1,
        "X-120: the post-turn footer draws at most once"
    );
}

// ── X-99: scroll state of a pane belongs to its window state ────────────────────────────────

fn long_state() -> DesktopState {
    let mut entries = Vec::new();
    for idx in 1..=24u64 {
        entries.push(user(
            idx * 2 - 1,
            &format!("Turn {idx}: please explain paragraph {idx} in enough detail to fill lines."),
        ));
        entries.push(assistant(
            idx * 2,
            vec![words(&format!(
                "Answer {idx}.\n\n- First detail {idx}\n- Second detail {idx}\n- Third detail {idx}"
            ))],
            "stop",
        ));
    }
    room_state(entries)
}

#[test]
fn t51_x99_scroll_state_does_not_leak_into_another_window_state() {
    let first = long_state();
    let tab = first.app.tab_id.clone();
    let mut rt = run(first, (1280.0, 800.0));
    rt.update(|_, tx| {
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
    });
    advance(&mut rt, 3.0, 6);
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).expect("room 101");
        room.entries
            .insert(500, user(500, "A new message while reading."));
        room.order.push(500);
        room.entries_rev = room.entries_rev.wrapping_add(1);
    });
    advance(&mut rt, 5.0, 4);
    assert!(
        has_key(&rt, "primary-jump-dot"),
        "setup: the first window reads higher up and has new rows"
    );
    {
        let panes = rt.state.pane_scroll.borrow();
        let primary = panes
            .get("primary")
            .expect("X-99: the window state keeps the scroll state of its pane");
        assert!(
            primary.far_from_bottom && primary.new_while_away,
            "X-99: the window state knows its pane reads higher up with new rows: {primary:?}"
        );
    }

    // A second window state on the same thread with the same tab (a restored tab) opens at its
    // bottom: it must not take the first window's "far from bottom" and "new while away".
    let mut second = long_state();
    second.app.tab_id = tab;
    let mut rt2 = Runtime::new(
        second,
        crate::ui::render_root,
        (1280.0, 800.0),
        Env::new(true, 1.0),
    );
    rt2.frame(0.0);
    assert!(
        !has_key(&rt2, "primary-jump-pill"),
        "X-99: a window at its bottom must not show the Jump pill of another window"
    );
    assert!(
        !has_key(&rt2, "primary-jump-dot"),
        "X-99: a window must not show the New messages dot of another window"
    );
    drop(rt2);

    // Jump to bottom clears the state the window keeps.
    click_key(&mut rt, "primary-jump-pill", 7.0);
    advance(&mut rt, 9.0, 8);
    assert!(!has_key(&rt, "primary-jump-pill"));
    let panes = rt.state.pane_scroll.borrow();
    let primary = panes.get("primary").expect("primary pane state");
    assert!(
        !primary.far_from_bottom && !primary.new_while_away,
        "X-99: after Jump to bottom the pane is at its bottom: {primary:?}"
    );
}

// ── X-127: the live group time ticks on idle frames ─────────────────────────────────────────

fn live_group_state() -> DesktopState {
    let mut st = room_state(vec![ClientEntry::Assistant {
        id: 1,
        blocks: vec![call("c-1", "bash")],
        stop_reason: Some("toolUse".into()),
        error: None,
        model: Some("claude-sonnet-4-6".into()),
        provider: Some("anthropic".into()),
        at: Some(START_MS),
        partial: None,
    }]);
    let room = st.app.rooms.get_mut(&101).expect("room 101");
    room.live.busy = true;
    room.live.tools = vec![ClientToolSlot {
        call_id: "c-1".into(),
        task_id: None,
        name: "bash".into(),
        status: "running".into(),
        output: None,
        details: None,
    }];
    room.entries_rev = room.entries_rev.wrapping_add(1);
    st.live_clock_anchor.set(Some((START_MS, 0.0)));
    st.now_secs = 3.0;
    st
}

#[test]
fn t51_x127_live_group_time_ticks_when_only_the_clock_moves() {
    let mut rt = run(live_group_state(), (1280.0, 800.0));
    assert_eq!(
        text_of(&rt, "primary-ag-0-group-1-time").as_deref(),
        Some("3s"),
        "setup: the live group shows its time"
    );
    let builds = rt.state.transcript_inputs.columns.get();
    // Only the frame clock moves, as on the idle 1 s redraws of `poll`.
    rt.update(|st, _| st.now_secs = 7.0);
    advance(&mut rt, 7.0, 3);
    assert_eq!(
        text_of(&rt, "primary-ag-0-group-1-time").as_deref(),
        Some("7s"),
        "X-127: the live group time must tick each second"
    );
    assert_eq!(builds, rt.state.transcript_inputs.columns.get());
}

#[test]
fn tool_decision_updates_without_entries_rev() {
    let mut st = room_state(vec![
        assistant(1, vec![call("first", "bash")], "toolUse"),
        result(2, "first", "bash"),
        assistant(
            3,
            vec![words("Next step"), call("second", "bash")],
            "toolUse",
        ),
        result(4, "second", "bash"),
    ]);
    let room = st.app.rooms.get_mut(&101).unwrap();
    room.decisions.insert(
        "first".into(),
        ToolDecision {
            allow: true,
            by: "Alex".into(),
            ..Default::default()
        },
    );
    let rev = room.entries_rev;
    let mut rt = run(st, (1280.0, 1000.0));
    assert!(has_text(&rt, "Allowed by Alex"));
    let rows = rt.state.transcript_inputs.rows.get();
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.decisions.get_mut("first").unwrap().by = "Sam".into();
    });
    rt.frame(2.0);
    assert!(has_text(&rt, "Allowed by Sam"));
    assert_eq!(rt.state.transcript_inputs.rows.get(), rows + 1);
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.decisions.get_mut("first").unwrap().allow = false;
    });
    rt.frame(2.5);
    assert!(has_text(&rt, "Denied by Sam"));
    assert_eq!(rt.state.app.rooms[&101].entries_rev, rev);
}

#[test]
fn tool_approval_updates_without_entries_rev() {
    let mut rt = run(live_group_state(), (1280.0, 1000.0));
    let rev = rt.state.app.rooms[&101].entries_rev;
    rt.update(|st, _| {
        let room = st.app.rooms.get_mut(&101).unwrap();
        room.approvals.push(ApprovalRequest {
            id: "pending".into(),
            call_id: Some("c-1".into()),
            tool: "bash".into(),
            ..Default::default()
        });
    });
    rt.frame(2.0);
    assert!(has_text(&rt, "needs approval"));
    rt.update(|st, _| {
        st.app.rooms.get_mut(&101).unwrap().approvals[0].form = Some(json!({"fields": []}));
    });
    rt.frame(2.5);
    assert!(has_text(&rt, "needs an answer"));
    assert_eq!(rt.state.app.rooms[&101].entries_rev, rev);
}

#[test]
fn subagent_completion_updates_without_entries_rev_or_count_change() {
    let spawn = ClientBlock::ToolCall {
        id: "spawn".into(),
        name: "subagent".into(),
        args: json!({"action": "spawn", "name": "builder"}),
        clipped: None,
        partial: None,
    };
    let mut st = room_state(vec![
        assistant(1, vec![spawn], "toolUse"),
        result(2, "spawn", "subagent"),
    ]);
    let room = st.app.rooms.get_mut(&101).unwrap();
    room.subagents = vec![SubagentSummary {
        conversation_id: 202,
        name: "builder".into(),
        busy: true,
        asked_at: Some(START_MS),
        answered_at: Some(START_MS + 14_000),
        ..Default::default()
    }];
    let rev = room.entries_rev;
    let mut rt = run(st, (1280.0, 800.0));
    assert!(has_text(&rt, "working"));
    rt.update(|st, _| {
        st.app.rooms.get_mut(&101).unwrap().subagents[0].busy = false;
    });
    rt.frame(2.0);
    assert!(has_text(&rt, "done 14s"));
    rt.update(|st, _| {
        st.app.rooms.get_mut(&101).unwrap().subagents[0].answered_at = Some(START_MS + 18_000);
    });
    rt.frame(2.5);
    assert!(has_text(&rt, "done 18s"));
    assert_eq!(rt.state.app.rooms[&101].entries_rev, rev);
}

// ── X-128: a Thought in a history entry toggles ─────────────────────────────────────────────

#[test]
fn t51_x128_thought_in_a_history_entry_opens_on_click() {
    let mut st = room_state(vec![
        ClientEntry::Compaction {
            id: 20,
            summary: "Earlier work was compacted.".into(),
        },
        user(21, "Go on."),
        assistant(22, vec![words("Current answer.")], "stop"),
    ]);
    let room = st.app.rooms.get_mut(&101).expect("room 101");
    room.history_entries = vec![
        user(5, "An old question."),
        assistant(
            6,
            vec![thought("HISTORY_THOUGHT words"), words("An old answer.")],
            "stop",
        ),
    ];
    room.history_has_more = false;
    room.entries_rev = room.entries_rev.wrapping_add(1);

    let mut rt = run(st, (1280.0, 1600.0));
    let hdr = "primary-asst-thought-6-0-hdr";
    let body = "primary-asst-thought-6-0-body";
    assert!(has_key(&rt, hdr), "setup: the history Thought row shows");
    assert!(
        !has_key(&rt, body),
        "setup: the history Thought starts folded"
    );
    rt.update(|_, tx| {
        tx.release_stick_bottom("primary-scroll");
        tx.scroll_to_instant("primary-scroll", 0.0, 0.0);
    });
    advance(&mut rt, 2.0, 4);
    click_key(&mut rt, hdr, 3.0);
    assert!(
        has_key(&rt, body),
        "X-128: a click on a Thought in a pre-compaction entry must open it"
    );
}

// ── X-129: a lone Thought is one line ───────────────────────────────────────────────────────

#[test]
fn t51_x129_lone_thought_is_one_line_that_opens_on_one_click() {
    let mut st = room_state(vec![
        user(1, "Think about it."),
        assistant(
            2,
            vec![thought("LONE_THOUGHT words"), words("The answer.")],
            "stop",
        ),
    ]);
    st.app.fold_activity = true;
    let mut rt = run(st, (1280.0, 800.0));
    let pills: Vec<String> = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key.clone())
        .filter(|k| k.starts_with("primary-ag-") && k.ends_with("-hdr"))
        .collect();
    assert!(
        pills.is_empty(),
        "X-129: a lone Thought has no group header pill: {pills:?}"
    );
    assert!(
        has_key(&rt, "primary-thought-2-0-hdr"),
        "X-129: the lone Thought draws as its own line"
    );
    click_key(&mut rt, "primary-thought-2-0-hdr", 3.0);
    assert!(
        has_key(&rt, "primary-thought-2-0-body"),
        "X-129: one click opens the lone Thought's words"
    );
}

// ── X-53: no Edit / Fork chip on a person's message ─────────────────────────────────────────

#[test]
fn t51_x53_user_row_has_no_edit_fork_chip() {
    let st = room_state(vec![
        user(1, "Please rename the module."),
        assistant(2, vec![words("Done.")], "stop"),
    ]);
    let rt = run(st, (1280.0, 800.0));
    assert!(
        !has_key(&rt, "primary-user-1-editfork") && !has_text(&rt, "Edit / Fork"),
        "X-53: a person's message has no Edit / Fork chip"
    );
    let more = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("primary-user-1-more"))
        .expect("the message actions button stays");
    assert_eq!(
        more.accessible_name.as_deref(),
        Some("Edit, send again, or copy"),
        "X-53: the message button says what the sheet does, as the web title"
    );
}

#[test]
fn t51_x127_memo_second_moves_only_while_a_turn_runs() {
    let mut st = live_group_state();
    // 2 frames with no change in the same second give the same memo second.
    st.now_secs = 5.2;
    let a = super::live_memo_second(&st, &st.app.rooms[&101]);
    st.now_secs = 5.7;
    let b = super::live_memo_second(&st, &st.app.rooms[&101]);
    assert_eq!(a, Some(5));
    assert_eq!(a, b, "X-127: 2 frames in the same second keep the memo key");
    st.now_secs = 6.1;
    assert_eq!(
        super::live_memo_second(&st, &st.app.rooms[&101]),
        Some(6),
        "X-127: the next second of a turn changes the memo key"
    );

    // An idle room never changes its memo key with the clock.
    let room = st.app.rooms.get_mut(&101).expect("room 101");
    room.live.busy = false;
    room.live.tools.clear();
    for now in [6.1, 7.4, 120.0] {
        st.now_secs = now;
        assert_eq!(
            super::live_memo_second(&st, &st.app.rooms[&101]),
            None,
            "X-127: an idle room keeps its memo key at {now}"
        );
    }

    // A finished group is not live, so its memo key ignores the clock in a busy room too.
    let items = [pp_state::ActivityItem::Thinking {
        entry_id: 1,
        block_index: 0,
        text: "Done.",
        redacted: false,
        partial: false,
    }];
    assert!(!super::activity_group_is_live(&items, false));
    assert!(super::activity_group_is_live(&items, true));
}

#[test]
fn t51_x129_lone_thought_keeps_its_live_time_and_web_open_rule() {
    // Show thinking Open and activity not folded: the lone Thought starts open.
    let mut st = room_state(vec![
        user(1, "Think about it."),
        assistant(
            2,
            vec![thought("OPEN_THOUGHT words"), words("The answer.")],
            "stop",
        ),
    ]);
    st.app.thinking_mode = ThinkingMode::Open;
    let rt = run(st, (1280.0, 800.0));
    assert!(
        has_key(&rt, "primary-thought-2-0-body"),
        "Open shows the lone Thought's words"
    );

    // Keep activity folded holds it shut until a click.
    let mut st = room_state(vec![
        user(1, "Think about it."),
        assistant(
            2,
            vec![thought("FOLDED_THOUGHT words"), words("The answer.")],
            "stop",
        ),
    ]);
    st.app.thinking_mode = ThinkingMode::Open;
    st.app.fold_activity = true;
    let rt = run(st, (1280.0, 800.0));
    assert!(has_key(&rt, "primary-thought-2-0-hdr"));
    assert!(
        !has_key(&rt, "primary-thought-2-0-body"),
        "Keep activity folded holds it shut"
    );

    // A thought still being written shows its live group time on its line.
    let mut st = room_state(vec![ClientEntry::Assistant {
        id: 1,
        blocks: vec![ClientBlock::Thinking {
            text: "Still working.".into(),
            redacted: None,
            partial: Some(true),
        }],
        stop_reason: None,
        error: None,
        model: Some("claude-sonnet-4-6".into()),
        provider: Some("anthropic".into()),
        at: Some(START_MS),
        partial: None,
    }]);
    st.app.rooms.get_mut(&101).expect("room 101").live.busy = true;
    st.live_clock_anchor.set(Some((START_MS, 0.0)));
    st.now_secs = 4.0;
    let mut rt = run(st, (1280.0, 800.0));
    assert_eq!(
        text_of(&rt, "primary-ag-0-group-1-time").as_deref(),
        Some("4s")
    );
    rt.update(|st, _| st.now_secs = 9.0);
    advance(&mut rt, 9.0, 3);
    assert_eq!(
        text_of(&rt, "primary-ag-0-group-1-time").as_deref(),
        Some("9s"),
        "the lone Thought's live time ticks"
    );
    crate::text_flow::check::assert_no_horizontal_overflow(
        &rt,
        "primary-thought-1-0-hdr",
        "T-51 lone thought line",
    );
}
