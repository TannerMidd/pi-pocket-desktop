//! Headless layout tests: long server text must wrap or truncate inside its box.

use pp_protocol::types::{ApprovalRequest, ClientBlock, ClientEntry};
use pp_state::ThinkingMode;
use rune::{Env, Runtime};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::check::{assert_no_horizontal_overflow, horizontal_overflows};

/// A path with no space: it can break only inside the word.
const LONG_PATH: &str = "/mnt/games/Development/pi-pocket-desktop-polish/crates/pp-desktop/src/ui/\
    a-very-long-directory-name-that-has-no-spaces/and-another-one-that-keeps-going-for-a-while/\
    transcript_with_a_long_file_name_that_does_not_end.rs";

fn long_sentence(topic: &str) -> String {
    format!(
        "{topic}: I have confirmed that Rune is the GPU UI framework, not the scripting language. \
         The README mentions wgpu, but Rune appears to have its own renderer, so I will check the \
         lock file for the exact dependency list and read {LONG_PATH} before I change anything."
    )
}

fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn has_key(rt: &Runtime<DesktopState>, part: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.contains(part)))
}

fn has_text(rt: &Runtime<DesktopState>, start: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.starts_with(start)))
}

/// Chat scene whose active room holds one turn with long content in every kind of block.
fn long_content_state() -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.thinking_mode = ThinkingMode::Open;
    st.app.fold_activity = false;

    let command = format!("cargo test --workspace --locked -- --nocapture {LONG_PATH} {LONG_PATH}");
    let output =
        format!("error[E0425]: cannot find value in this scope {LONG_PATH}{LONG_PATH}\nshort line");
    let diff = format!(
        "@@ -1,2 +1,2 @@\n-let old = \"{LONG_PATH}\";\n+let new = \"{LONG_PATH}{LONG_PATH}\";"
    );

    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    let conv = room.header.id;
    room.entries.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.entries.insert(
        1,
        ClientEntry::Assistant {
            id: 1,
            blocks: vec![
                ClientBlock::Thinking {
                    text: long_sentence("Thought"),
                    redacted: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-bash".into(),
                    name: "bash".into(),
                    args: json!({ "command": command }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-bg".into(),
                    name: "background".into(),
                    args: json!({ "action": "start", "command": command.clone() }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-read".into(),
                    name: "read".into(),
                    args: json!({ "path": LONG_PATH, "offset": 1, "limit": 40 }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-edit".into(),
                    name: "edit".into(),
                    args: json!({ "path": LONG_PATH, "oldText": "a", "newText": "b" }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-sub".into(),
                    name: "subagent".into(),
                    args: json!({ "name": "helper", "message": long_sentence("Brief") }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::ToolCall {
                    id: "c-ask".into(),
                    name: "ask".into(),
                    args: json!({ "questions": [] }),
                    clipped: None,
                    partial: None,
                },
            ],
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: None,
            partial: None,
        },
    );
    let result = |id: u64, call: &str, name: &str, text: String, details: serde_json::Value| {
        ClientEntry::ToolResult {
            id,
            call_id: call.into(),
            name: name.into(),
            text,
            is_error: false,
            at: None,
            details: Some(details),
            clipped: None,
            images: None,
            partial: None,
        }
    };
    room.entries.insert(
        2,
        result(
            2,
            "c-bash",
            "bash",
            output.clone(),
            json!({ "exitCode": 1 }),
        ),
    );
    room.entries.insert(
        6,
        result(6, "c-bg", "background", "Started 000001.".into(), json!({})),
    );
    room.entries
        .insert(7, result(7, "c-read", "read", output.clone(), json!({})));
    room.entries.insert(
        3,
        result(
            3,
            "c-edit",
            "edit",
            "Successfully replaced text.".into(),
            json!({ "diff": diff }),
        ),
    );
    room.entries
        .insert(4, result(4, "c-sub", "subagent", "done".into(), json!({})));
    room.entries.insert(
        5,
        result(
            5,
            "c-ask",
            "ask",
            "answered".into(),
            json!({ "answers": [{
                "header": "A header that is much longer than twelve characters and keeps going on",
                "question": long_sentence("Question"),
                "answer": long_sentence("Answer"),
            }] }),
        ),
    );
    room.order = vec![1, 2, 6, 7, 3, 4, 5];
    room.entries_rev = room.entries_rev.wrapping_add(1);
    room.approvals = vec![ApprovalRequest {
        id: "appr-long".into(),
        conversation_id: Some(conv),
        tool: "bash".into(),
        subject: format!("rm -rf {LONG_PATH} && git push --force origin {LONG_PATH}"),
        reason: long_sentence("Reason"),
        command: Some(format!(
            "rm -rf {LONG_PATH} && git push --force origin {LONG_PATH}"
        )),
        ..ApprovalRequest::default()
    }];
    // `ask` with answers is open by default: a toggle would close it.
    for call in ["c-bash", "c-bg", "c-read", "c-edit", "c-sub"] {
        st.app.expanded_tools.insert(format!("{conv}:{call}"));
    }
    st
}

/// The transcript column of the main pane at a width where every long line must wrap.
fn long_content_runtime() -> Runtime<DesktopState> {
    run(long_content_state(), (1280.0, 3200.0))
}

#[test]
fn thought_body_wraps_inside_its_box() {
    let rt = long_content_runtime();
    assert!(has_key(&rt, "-body"), "the open thought body must render");
    assert_no_horizontal_overflow(&rt, "-body", "Q-03 thought body");
}

#[test]
fn tool_arguments_wrap_inside_their_well() {
    let rt = long_content_runtime();
    assert!(
        has_key(&rt, "-c-bg-args"),
        "the background args well must render"
    );
    assert!(
        has_key(&rt, "-c-read-args"),
        "the read args well must render"
    );
    assert_no_horizontal_overflow(&rt, "-args", "Q-04 tool arguments");
}

#[test]
fn tool_output_and_diff_lines_wrap_inside_their_wells() {
    let rt = long_content_runtime();
    assert!(
        has_key(&rt, "-c-read-out-txt"),
        "the output well must render"
    );
    assert!(has_key(&rt, "-c-edit-diff-l-"), "the diff well must render");
    assert_no_horizontal_overflow(&rt, "-out", "Q-05 tool output");
    assert_no_horizontal_overflow(&rt, "-diff", "Q-05 diff");
}

#[test]
fn approval_command_is_fully_visible() {
    let rt = long_content_runtime();
    assert!(
        has_key(&rt, "-appr-appr-long-code"),
        "the approval command must render"
    );
    assert_no_horizontal_overflow(&rt, "-appr-", "Q-06 approval card");
}

#[test]
fn subagent_brief_and_ask_answers_wrap() {
    let rt = long_content_runtime();
    assert!(has_key(&rt, "-submsg"), "the subagent brief must render");
    assert!(has_key(&rt, "-ask-ans-q-0"), "the ask question must render");
    assert_no_horizontal_overflow(&rt, "-submsg", "Q-07 subagent brief");
    assert_no_horizontal_overflow(&rt, "-ask-ans", "Q-07 ask answers");
}

#[test]
fn whole_window_has_no_overflow_with_long_content() {
    let rt = long_content_runtime();
    assert_no_horizontal_overflow(&rt, "", "long content chat");
}

#[test]
fn activity_rail_ends_at_the_group_edge() {
    let rt = long_content_runtime();
    let all = rt.elements();
    let rail = all
        .iter()
        .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with("-rail")))
        .expect("an open activity group has a rail");
    let group = all[rail.parent.expect("rail has a parent")].rect;
    let r = rail.rect;
    assert!(
        (r[0] + r[2] - (group[0] + group[2])).abs() <= 0.5,
        "Q-09: rail {r:?} must end at the group edge {group:?}"
    );
    assert!(
        (r[0] - group[0] - 10.0).abs() <= 0.5,
        "rail keeps its 10 pt indent: {r:?}"
    );
}

/// The Antigravity run viewer with one step of each kind that shows server text.
fn agy_viewer_state() -> DesktopState {
    use crate::app_state::{AgyRunViewerState, Overlay};
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    let msg = long_sentence("Message");
    let steps = vec![
        json!({ "kind": "user", "key": "u1", "seq": 1, "text": msg }),
        json!({ "kind": "notice", "key": "n1", "seq": 2, "text": long_sentence("Notice") }),
        json!({ "kind": "mystery", "key": "o1", "seq": 3, "text": long_sentence("Other") }),
        json!({ "kind": "tool", "key": "t1", "seq": 4, "name": "run_command", "state": "DONE",
                "args": { "CommandLine": format!("cargo build --release {LONG_PATH} {LONG_PATH}") } }),
        json!({ "kind": "tool", "key": "t2", "seq": 5, "name": "run_command", "state": "ERROR",
                "error": long_sentence("Error") }),
        json!({ "kind": "tool", "key": "t3", "seq": 6, "name": "edit_file", "state": "DONE",
                "path": LONG_PATH }),
        json!({ "kind": "plan", "key": "p1", "seq": 7, "plan": [
            { "status": "in_progress", "title": long_sentence("Plan item") },
        ] }),
    ];
    st.agy_run_viewer = Some(AgyRunViewerState {
        conv_id: 101,
        run_id: "run-1".into(),
        steps: Some(
            serde_json::from_value(json!({ "steps": steps, "fresh": true }))
                .expect("valid steps fixture"),
        ),
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    });
    st.open_overlay(Overlay::AgyRunView);
    st.agy_expanded_steps.insert("t1".into());
    st.agy_expanded_steps.insert("t3".into());
    st.agy_step_diffs.insert(
        LONG_PATH.into(),
        format!("@@ -1 +1 @@\n-old {LONG_PATH}\n+new {LONG_PATH}{LONG_PATH}"),
    );
    st
}

#[test]
fn antigravity_run_viewer_wraps_long_steps() {
    let rt = run(agy_viewer_state(), (1280.0, 3200.0));
    for part in [
        "agy-user-",
        "agy-notice-",
        "agy-other-",
        "agy-tool-hdr-",
        "agy-plan-hdr-",
    ] {
        assert!(has_key(&rt, part), "the viewer must render `{part}`");
    }
    for start in ["cargo build --release", "+new /mnt", "⎿ Error:"] {
        assert!(has_text(&rt, start), "the viewer must show `{start}`");
    }
    assert_no_horizontal_overflow(&rt, "", "Q-08 Antigravity run viewer");
}

#[test]
fn design_check_error_wraps_next_to_its_icon() {
    use crate::app_state::DesignTab;
    use pp_state::InspectorTab;
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.inspector = InspectorTab::Design;
    st.design.tab = DesignTab::Check;
    st.design.artifacts_by_room.insert(
        101,
        vec![
            serde_json::from_value(json!({ "id": "a1", "title": "Landing page", "kind": "html",
                "versions": [{ "version": 1 }] }))
            .expect("valid design fixture"),
        ],
    );
    st.design.check_error = Some(long_sentence("Check failed"));
    let rt = run(st, (1440.0, 1200.0));
    assert!(has_text(&rt, "Check failed"), "the check error must render");
    assert_no_horizontal_overflow(&rt, "", "Q-08 design check error");
}

/// Keys of JSON fields that hold free text from the server (titles, paths, names, messages).
const TEXT_KEYS: &[&str] = &[
    "title",
    "cwd",
    "path",
    "branch",
    "source",
    "name",
    "model",
    "modelName",
    "subject",
    "reason",
    "command",
    "text",
    "summary",
    "label",
    "message",
    "error",
    "by",
    "requestedBy",
    "header",
    "question",
    "file",
    "description",
    "subagentName",
    "createdBy",
    "brief",
    "outcome",
    "note",
    "preview",
    "detail",
    "url",
    "cmd",
    "goal",
    "objective",
];

const LONG_TAIL: &str = " and-a-long-tail-without-spaces-from-the-server/that-keeps-going-0123456789abcdef\
    0123456789abcdef0123456789abcdef plus more words that must wrap or end with an ellipsis";

fn longify_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                if let serde_json::Value::String(s) = val {
                    if TEXT_KEYS.contains(&key.as_str()) && !s.is_empty() {
                        s.push_str(LONG_TAIL);
                    }
                } else {
                    longify_value(val);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(longify_value),
        _ => {}
    }
}

/// Appends a long tail to every free-text field of a protocol value (see [`TEXT_KEYS`]).
macro_rules! longify {
    ($place:expr) => {{
        let mut v = serde_json::to_value(&$place).expect("serialize fixture");
        longify_value(&mut v);
        $place = serde_json::from_value(v).expect("deserialize fixture");
    }};
}

/// A demo scene where every title, path, name, and message from the server is long.
fn long_scene(scene: &str) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene(scene);
    longify!(st.app.sessions);
    let rooms: Vec<_> = st.app.rooms.keys().copied().collect();
    for id in rooms {
        let room = st.app.rooms.get_mut(&id).expect("room");
        longify!(room.header);
        longify!(room.agent);
        longify!(room.approvals);
        longify!(room.inbox);
        longify!(room.subagents);
        longify!(room.artifacts);
        longify!(room.agy_runs);
        longify!(room.ask_someone_questions);
        longify!(room.pins);
        longify!(room.chat);
        longify!(room.presence);
        longify!(room.live.tools);
        longify!(room.branch);
        longify!(room.goal);
        longify!(room.plan);
        longify!(room.schedules);
        longify!(room.background);
        longify!(room.prompts);
        longify!(room.changes);
        for f in &mut room.files {
            f.push_str("/a-very-long-folder-name-without-spaces/another-long-folder/file_name.rs");
        }
    }
    st
}

const SCENES: &[&str] = &[
    "home",
    "chat",
    "diff",
    "people",
    "launcher",
    "split",
    "lantern",
    "light",
    "tools",
    "connect",
    "appearance",
    "boards",
    "ask",
    "stress",
];

/// Every demo scene, inspector tab, modal, and overlay, with long server text, at a common
/// window size: no element may run past its parent.
#[test]
fn long_server_text_never_runs_past_its_box() {
    for scene in SCENES {
        let rt = run(long_scene(scene), (1440.0, 900.0));
        assert_no_horizontal_overflow(&rt, "", &format!("scene {scene}"));
    }
    for (label, st) in long_variants() {
        let rt = run(st, (1440.0, 900.0));
        assert_no_horizontal_overflow(&rt, "", &label);
    }
}

#[test]
#[ignore = "survey: prints every overflow in every demo scene with long server text"]
fn survey_long_scenes() {
    let vp: (f32, f32) = std::env::var("SURVEY_W")
        .ok()
        .and_then(|w| w.parse().ok())
        .map_or((1440.0, 900.0), |w| (w, 760.0));
    for scene in SCENES {
        let rt = run(long_scene(scene), vp);
        for o in horizontal_overflows(&rt) {
            eprintln!("[{scene}] {o}");
        }
    }
    for (label, st) in long_variants() {
        let rt = run(st, vp);
        for o in horizontal_overflows(&rt) {
            eprintln!("[{label}] {o}");
        }
    }
}

/// The long chat scene with each inspector tab, each modal, and each overlay open.
fn long_variants() -> Vec<(String, DesktopState)> {
    use crate::app_state::Overlay;
    use pp_state::{ActiveModal, InspectorTab};
    let mut out = Vec::new();
    for tab in [
        InspectorTab::Files,
        InspectorTab::Changes,
        InspectorTab::People,
        InspectorTab::Peeks,
        InspectorTab::Subagents,
        InspectorTab::Running,
        InspectorTab::Browser,
        InspectorTab::Pip,
        InspectorTab::Design,
    ] {
        let mut st = long_scene("chat");
        st.app.inspector = tab;
        out.push((format!("tab {tab:?}"), st));
    }
    for modal in [
        ActiveModal::ModelPicker,
        ActiveModal::NewSession,
        ActiveModal::Appearance,
        ActiveModal::Connect,
        ActiveModal::BranchPicker,
        ActiveModal::Shortcuts,
        ActiveModal::ContextInfo,
        ActiveModal::Settings,
        ActiveModal::Providers,
        ActiveModal::UsageSpend,
        ActiveModal::Extensions,
        ActiveModal::Memory,
        ActiveModal::Schedules,
        ActiveModal::Background,
        ActiveModal::Artifacts,
        ActiveModal::Hooks,
        ActiveModal::PiSessions,
        ActiveModal::SessionInstructions,
        ActiveModal::CompactCustom,
        ActiveModal::ResetHandoff,
        ActiveModal::SessionMenu,
    ] {
        let mut st = long_scene("chat");
        st.app.active_modal = Some(modal);
        out.push((format!("modal {modal:?}"), st));
    }
    for overlay in [
        Overlay::ModelPicker,
        Overlay::Shortcuts,
        Overlay::Find,
        Overlay::MessageActions { entry_id: 7 },
        Overlay::SessionActions { session_id: 101 },
        Overlay::Invite,
        Overlay::People,
        Overlay::EditTags,
        Overlay::FilterTags,
        Overlay::AgyRuns,
        Overlay::AskSomeone,
        Overlay::Updates,
        Overlay::SessionCleanup,
        Overlay::Worktree,
        Overlay::HistorySearch,
        Overlay::Trust,
    ] {
        let mut st = long_scene("chat");
        let label = format!("overlay {overlay:?}");
        st.open_overlay(overlay);
        out.push((label, st));
    }
    out
}

fn t07_user(id: u64, text: &str) -> ClientEntry {
    ClientEntry::User {
        id,
        text: text.to_string(),
        images: 0,
        from: None,
        files: None,
        at: None,
        presentation: None,
    }
}

/// Chat scene, live (not demo) so commands reach `rx`; active room 101 with `order` and `entries`.
fn t07_paging_state(
    order: Vec<u64>,
    entries: Vec<ClientEntry>,
) -> (
    DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.transcript_limit = 1000;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.entry_revs.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.approvals.clear();
    room.history_entries.clear();
    room.history_has_more = false;
    room.history_next_before = None;
    room.order = order;
    for entry in entries {
        room.entries.insert(entry.id(), entry);
    }
    room.entries_rev = room.entries_rev.wrapping_add(1);
    (st, rx)
}

fn t07_count_text(rt: &Runtime<DesktopState>, needle: &str) -> usize {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
        .count()
}

#[test]
fn t07_st02_show_earlier_asks_before_the_first_loaded_row() {
    let entries = (121..=200)
        .map(|id| t07_user(id, &format!("row {id}")))
        .collect();
    let (st, mut rx) = t07_paging_state((1..=200).collect(), entries);
    // A window tall enough for all 80 rows, so the button above them is on screen.
    let mut rt = run(st, (1280.0, 12000.0));
    assert!(
        has_text(&rt, "Show earlier"),
        "the Show earlier button must render"
    );
    while rx.try_recv().is_ok() {}

    if let Err(err) = rt.try_click("primary-show-earlier-btn") {
        panic!("{err}");
    }
    let mut sent = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let crate::worker::BackendCommand::LoadEarlierContext { id, before, rows } = cmd {
            sent.push((id, before, rows));
        }
    }
    assert_eq!(
        sent,
        vec![(101, 121, Some(pp_state::EARLIER_CONTEXT_ROWS))],
        "Show earlier must anchor at order[loaded_from], not order[0]"
    );
}

#[test]
fn t07_st02_stray_entry_above_a_gap_does_not_draw() {
    let mut entries: Vec<ClientEntry> = (6..=10)
        .map(|id| t07_user(id, &format!("T07 tail row {id}")))
        .collect();
    entries.push(t07_user(2, "T07 stray row above the gap"));
    let (st, _rx) = t07_paging_state((1..=10).collect(), entries);
    let rt = run(st, (1280.0, 900.0));
    assert_eq!(t07_count_text(&rt, "T07 tail row 6"), 1);
    assert_eq!(t07_count_text(&rt, "T07 stray row above the gap"), 0);
}

#[test]
fn t07_st10_history_row_the_context_has_draws_once() {
    let entries = vec![
        t07_user(10, "T07 kept row in both"),
        t07_user(11, "T07 context row"),
    ];
    let (mut st, _rx) = t07_paging_state(vec![10, 11], entries);
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.history_entries = vec![
        t07_user(8, "T07 history only row"),
        t07_user(10, "T07 kept row in both"),
    ];
    let rt = run(st, (1280.0, 900.0));
    assert_eq!(t07_count_text(&rt, "T07 kept row in both"), 1);
    assert_eq!(t07_count_text(&rt, "T07 history only row"), 1);
    assert_eq!(t07_count_text(&rt, "T07 context row"), 1);
    assert_no_horizontal_overflow(&rt, "primary-entry-8", "T-07 history row");
}
