//! Headless layout tests: long server text must wrap or truncate inside its box.

use pp_protocol::types::{ApprovalRequest, ClientBlock, ClientEntry};
use pp_state::ThinkingMode;
use rune::{Env, Runtime};
use serde_json::json;

use crate::app_state::DesktopState;
use crate::text_flow::check::{assert_no_horizontal_overflow, horizontal_overflows};

/// A path with no space: it can break only inside the word.
const LONG_PATH: &str = "/home/user/Development/pi-pocket-desktop-polish/crates/pp-desktop/src/ui/\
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
    st.agy_run_viewer = Some(Box::new(AgyRunViewerState {
        conv_id: 101,
        run_id: "run-1".into(),
        steps: Some(
            serde_json::from_value(json!({ "steps": steps, "fresh": true }))
                .expect("valid steps fixture"),
        ),
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    }));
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
    for start in ["cargo build --release", "+new /home", "⎿ Error:"] {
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
    st.design.check = Some(crate::app_state::DesignCheck {
        target: st.design_check_target(101, "a1", 1),
        result: Some(Err(long_sentence("Check failed"))),
    });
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
        ActiveModal::Notifications,
        ActiveModal::Relay,
        ActiveModal::Sandbox,
        ActiveModal::Hush,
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

// ---------------------------------------------------------------------------
// T-05 (L-034, L-037 / L-020): parent bar above composer; wrapped sidebar tags
// ---------------------------------------------------------------------------

fn t05_subagent_state(
    parent_id: u64,
    parent_title: &str,
) -> (
    DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
) {
    use pp_protocol::types::ParentRef;

    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.header.kind = "subagent".into();
    room.header.title = "desktop-app-review".into();
    room.header.parent = Some(ParentRef {
        id: parent_id,
        title: parent_title.into(),
    });
    (st, cmd_rx)
}

#[test]
fn t05_l034_subagent_shows_parent_bar_and_press_switches_to_parent() {
    use crate::text_flow::check::rect_of;
    use crate::worker::BackendCommand;
    use pp_state::AppAction;

    // A normal session (no parent) must NOT render the parent bar.
    let mut normal = DesktopState::new_with_demo(None, None, true);
    normal.apply_scene("chat");
    normal
        .app
        .rooms
        .get_mut(&101)
        .expect("demo room 101")
        .header
        .parent = None;
    let normal_rt = run(normal, (1280.0, 800.0));
    assert!(
        !has_key(&normal_rt, "parent-bar"),
        "normal session must not render parent-bar"
    );

    // A subagent session shows parent-bar with the parent title and dispatches SwitchSession on press.
    let parent_title = "Pi Pocket Polish Audit & Layout Stress";
    let (st, mut cmd_rx) = t05_subagent_state(7, parent_title);
    let mut rt = run(st, (1280.0, 800.0));

    assert!(has_key(&rt, "parent-bar"), "subagent room must render parent-bar");
    let bar_rect = rect_of(&rt, "parent-bar");
    assert!(
        bar_rect[3] >= 24.0,
        "parent-bar must be at least 24 pt tall: {bar_rect:?}"
    );
    assert!(
        has_text(&rt, "Back to main session"),
        "parent-bar must show 'Back to main session'"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(parent_title)),
        "parent-bar must show the parent title"
    );
    let expected_label = format!("Back to main session: {parent_title}");
    let a11y_json = rt.a11y_json();
    assert!(
        a11y_json.contains(&expected_label),
        "parent-bar must expose accessible name `{expected_label}` in a11y tree"
    );

    rt.click("parent-bar");
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }

    assert_eq!(
        rt.state.app.active_session,
        Some(7),
        "pressing parent-bar must switch active_session to parent"
    );
    let mut saw_switch = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if matches!(cmd, BackendCommand::App(AppAction::SwitchSession(Some(7)))) {
            saw_switch = true;
        }
    }
    assert!(
        saw_switch,
        "pressing parent-bar must dispatch SwitchSession(Some(7))"
    );
}

#[test]
fn t05_l034_parent_bar_fully_visible_at_900x700() {
    use crate::text_flow::check::rect_of;

    let long_parent = "Pi Pocket Polish Audit & Layout Stress with a very long parent session title \
        that must truncate cleanly with an ellipsis at narrow widths";
    let (st, _cmd_rx) = t05_subagent_state(7, long_parent);
    let rt = run(st, (900.0, 700.0));

    assert!(has_key(&rt, "parent-bar"), "parent-bar must render at 900x700");
    let bar = rect_of(&rt, "parent-bar");
    let card = rect_of(&rt, "composer-card");
    let label_rect = descendant_text_rect(&rt, "parent-bar", "Back to main session");
    let title_rect = rect_of(&rt, "parent-bar-title");
    println!(
        "L-034 900x700: parent-bar={bar:?} label={label_rect:?} title={title_rect:?} composer-card={card:?}"
    );
    assert!(
        bar[0] >= 0.0
            && bar[1] >= 0.0
            && bar[0] + bar[2] <= 900.5
            && bar[1] + bar[3] <= 700.5
            && bar[2] >= 200.0
            && bar[3] >= 24.0,
        "parent-bar must be fully visible inside 900x700 viewport: {bar:?}"
    );
    assert!(
        bar[1] + bar[3] <= card[1] + 0.5,
        "parent-bar must sit above composer-card: bar={bar:?} card={card:?}"
    );
    assert!(
        title_rect[2] > 60.0 && title_rect[0] + title_rect[2] <= bar[0] + bar[2] + 0.5,
        "parent-bar-title must fit inside parent-bar: title={title_rect:?} bar={bar:?}"
    );
    assert_no_horizontal_overflow(&rt, "", "T-05 L-034 subagent at 900x700");

    let bar_a11y_issues: Vec<String> = rt
        .a11y_audit()
        .iter()
        .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("parent-bar")))
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        bar_a11y_issues.is_empty(),
        "parent-bar must have zero a11y audit issues: {bar_a11y_issues:#?}"
    );
}

fn t05_tagged_sidebar_state(
    sidebar_width: f32,
    extra_branch: Option<&str>,
    extra_long_tag: Option<&str>,
) -> DesktopState {
    use pp_protocol::types::{LinkRef, SessionListItem, SessionWorktree};
    use pp_state::SidebarTab;

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("home");
    st.app.session_details = true;
    st.app.sidebar_folded = false;
    st.app.sidebar_tab = SidebarTab::Priority;
    st.sidebar_pane.set_width(sidebar_width);

    let make_wt = || {
        extra_branch.map(|b| SessionWorktree {
            path: None,
            branch: b.to_string(),
            source: "/work/shop-web".into(),
        })
    };

    let now = 1_700_000_000_000u64;
    st.app.sessions = vec![
        // 201: tagged session WITH a linked child (matches real seeded row with family pill)
        SessionListItem {
            id: 201,
            title: Some("Pi Pocket Polish Audit & Layout Stress".into()),
            cwd: "/work/shop-web".into(),
            updated_at: now,
            ended_at: Some(now),
            worktree: make_wt(),
            ..Default::default()
        },
        SessionListItem {
            id: 202,
            title: Some("Linked: Security Header Audit".into()),
            cwd: "/work/shop-web".into(),
            updated_at: now - 1000,
            ended_at: Some(now - 1000),
            linked_from: Some(LinkRef { id: 201 }),
            ..Default::default()
        },
        // 203: standalone tagged session (no family pill)
        SessionListItem {
            id: 203,
            title: Some("Checkout Flow".into()),
            cwd: "/work/shop-web".into(),
            updated_at: now - 2000,
            ended_at: Some(now - 2000),
            worktree: make_wt(),
            ..Default::default()
        },
        // 204: tagless session (for height invariance check)
        SessionListItem {
            id: 204,
            title: Some("Plain Session".into()),
            cwd: "/work/shop-web".into(),
            updated_at: now - 3000,
            ended_at: Some(now - 3000),
            ..Default::default()
        },
    ];
    st.app.seen_at.clear();
    st.app.session_tags.clear();
    let tags = if let Some(long_tag) = extra_long_tag {
        vec![long_tag.to_string(), "polish".into(), "ui-bug".into()]
    } else {
        vec!["high-priority".into(), "polish".into(), "ui-bug".into()]
    };
    st.app.session_tags.insert(201, tags.clone());
    st.app.session_tags.insert(203, tags);
    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
    st
}

/// Finds the first live descendant element of `ancestor_key` whose text equals `needle`.
fn descendant_text_rect(
    rt: &Runtime<DesktopState>,
    ancestor_key: &str,
    needle: &str,
) -> [f32; 4] {
    let all = rt.elements();
    let anc_idx = all
        .iter()
        .position(|e| !e.exiting && e.key.as_deref() == Some(ancestor_key))
        .unwrap_or_else(|| panic!("no ancestor element with key `{ancestor_key}`"));

    for e in &all {
        if e.exiting || e.text.as_deref() != Some(needle) {
            continue;
        }
        let mut cur = e.parent;
        while let Some(i) = cur {
            if i == anc_idx {
                return e.rect;
            }
            cur = all[i].parent;
        }
    }
    panic!("no descendant text `{needle}` under `{ancestor_key}`");
}

#[test]
fn t05_l037_sidebar_row_folder_and_tags_drawn_whole_at_220_and_320() {
    use crate::text_flow::check::rect_of;

    // Measure unconstrained natural widths at wide sidebar (480 pt) on standalone row 203.
    let wide_rt = run(t05_tagged_sidebar_state(480.0, None, None), (1280.0, 800.0));
    let natural_folder_w = descendant_text_rect(&wide_rt, "sess-row-ready-203", "shop-web")[2];
    let natural_tag_ws: Vec<(&str, f32)> = ["high-priority", "polish", "ui-bug"]
        .into_iter()
        .map(|tag| {
            let w = descendant_text_rect(&wide_rt, "sess-row-ready-203", tag)[2];
            assert!(w > 20.0, "natural width for `{tag}` must be positive: {w}");
            (tag, w)
        })
        .collect();
    assert!(
        natural_folder_w > 30.0,
        "natural width for `shop-web` must be positive: {natural_folder_w}"
    );

    for sb_w in [220.0, 320.0] {
        let rt = run(t05_tagged_sidebar_state(sb_w, None, None), (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "", &format!("T-05 L-037 sidebar {sb_w}"));

        // Check both standalone row (203) and row with linked family pill (201).
        for sess_id in [203u64, 201u64] {
            let row_key = format!("sess-row-ready-{sess_id}");
            let row_rect = rect_of(&rt, &row_key);
            let folder_rect = descendant_text_rect(&rt, &row_key, "shop-web");
            println!(
                "L-037 sb={sb_w} sess={sess_id}: row={row_rect:?} folder={folder_rect:?} (natural={natural_folder_w:.1})"
            );
            assert!(
                folder_rect[2] >= natural_folder_w - 0.5,
                "sidebar {sb_w} sess {sess_id}: folder `shop-web` truncated: \
                 got {:.1} pt < natural {:.1} pt (rect {folder_rect:?})",
                folder_rect[2],
                natural_folder_w
            );

            for (t_idx, &(tag, nat_w)) in natural_tag_ws.iter().enumerate() {
                let pill_key = format!("sess-tag-ready-{sess_id}-{t_idx}");
                let pill_rect = rect_of(&rt, &pill_key);
                let txt_rect = descendant_text_rect(&rt, &pill_key, tag);
                println!(
                    "  tag[{t_idx}] `{tag}`: pill={pill_rect:?} text={txt_rect:?} (natural={nat_w:.1})"
                );
                assert!(
                    txt_rect[2] >= nat_w - 0.5,
                    "sidebar {sb_w} sess {sess_id}: tag `{tag}` truncated: \
                     got {:.1} pt < natural {:.1} pt (text {txt_rect:?}, pill {pill_rect:?})",
                    txt_rect[2],
                    nat_w
                );
                assert!(
                    pill_rect[1] >= folder_rect[1] + folder_rect[3] - 0.5,
                    "sidebar {sb_w} sess {sess_id}: tag `{tag}` must sit on a row below \
                     the folder line (pill {pill_rect:?}, folder {folder_rect:?})"
                );
            }
        }

        // Row without tags (204) must have no tag chips and stay shorter than tagged row (203).
        assert!(
            !has_key(&rt, "sess-tag-ready-204-"),
            "tagless row must render no tag chips"
        );
        let plain_h = rect_of(&rt, "sess-row-ready-204")[3];
        let tagged_h = rect_of(&rt, "sess-row-ready-203")[3];
        println!("L-037 sb={sb_w}: plain_row_h={plain_h:.1} tagged_row_h={tagged_h:.1}");
        assert!(
            plain_h < tagged_h - 4.0,
            "sidebar {sb_w}: tagless row ({plain_h:.1}) must stay compact compared to tagged row ({tagged_h:.1})"
        );
    }
}

#[test]
fn t05_l037_long_tag_and_worktree_branch_never_overflow() {
    use crate::text_flow::check::rect_of;

    let wide_rt = run(t05_tagged_sidebar_state(480.0, None, None), (1280.0, 800.0));
    let natural_folder_w = descendant_text_rect(&wide_rt, "sess-row-ready-203", "shop-web")[2];

    let long_branch = "feature/very-long-worktree-branch-name-without-breaks";
    let long_tag = "extremely-long-server-tag-name-that-must-truncate-cleanly-with-ellipsis";
    for sb_w in [220.0, 320.0] {
        let rt = run(
            t05_tagged_sidebar_state(sb_w, Some(long_branch), Some(long_tag)),
            (1280.0, 800.0),
        );
        assert_no_horizontal_overflow(
            &rt,
            "",
            &format!("T-05 L-037 long tag/branch at sidebar {sb_w}"),
        );

        let folder_rect = descendant_text_rect(&rt, "sess-row-ready-203", "shop-web");
        assert!(
            folder_rect[2] >= natural_folder_w - 0.5,
            "sidebar {sb_w}: folder `shop-web` must not shrink beneath long branch: \
             got {:.1} < natural {:.1}",
            folder_rect[2],
            natural_folder_w
        );

        let row_rect = rect_of(&rt, "sess-row-ready-203");
        let long_pill = rect_of(&rt, "sess-tag-ready-203-0");
        assert!(
            long_pill[0] + long_pill[2] <= row_rect[0] + row_rect[2] + 0.5,
            "sidebar {sb_w}: long tag pill must stay inside row: pill {long_pill:?} row {row_rect:?}"
        );
    }
}

/// Chat scene whose active room holds one folded activity group with a published `inline: true`
/// artifact call.
fn b117a_inline_artifact_state(
    title: &str,
    version: u32,
    artifacts: Vec<pp_protocol::types::SessionArtifact>,
    ended: Option<(&str, u64)>,
) -> (
    DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
) {
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
    st.apply_scene("chat");
    st.app.fold_activity = true;
    st.app.expanded_groups.clear();

    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.approvals.clear();
    room.artifacts = artifacts;
    room.artifacts_ended.clear();
    if let Some((art_id, end_ver)) = ended {
        room.artifacts_ended.insert(art_id.to_string(), end_ver);
    }

    room.entries.insert(
        1,
        ClientEntry::Assistant {
            id: 1,
            blocks: vec![ClientBlock::ToolCall {
                id: "c-art-1".into(),
                name: "artifact".into(),
                args: json!({
                    "id": "layout-metrics",
                    "title": title,
                    "type": "html",
                    "inline": true,
                    "content": "<h1>Metrics</h1>",
                }),
                clipped: None,
                partial: None,
            }],
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: None,
            partial: None,
        },
    );
    room.entries.insert(
        2,
        ClientEntry::ToolResult {
            id: 2,
            call_id: "c-art-1".into(),
            name: "artifact".into(),
            text: format!("Published \"{title}\" as artifact layout-metrics, version {version}."),
            is_error: false,
            at: None,
            details: Some(json!({
                "id": "layout-metrics",
                "title": title,
                "version": version,
                "inline": true,
            })),
            clipped: None,
            images: None,
            partial: None,
        },
    );
    room.order = vec![1, 2];
    room.entries_rev = room.entries_rev.wrapping_add(1);
    (st, cmd_rx)
}

#[test]
fn b117a_p100_inline_artifact_renders_in_folded_group_at_1280_and_390() {
    use crate::text_flow::check::rect_of;
    use pp_protocol::types::SessionArtifact;

    let long_title = format!(
        "Layout Metrics Dashboard {} {}",
        "a".repeat(140),
        "Performance Overview ".repeat(7)
    );
    assert!(
        long_title.len() >= 300,
        "test title must be at least 300 chars: {}",
        long_title.len()
    );

    for (w, h, fold_sidebar) in [(1280.0, 800.0, false), (390.0, 844.0, true)] {
        let (mut st, _rx) = b117a_inline_artifact_state(
            &long_title,
            2,
            vec![SessionArtifact {
                id: "layout-metrics".into(),
                title: long_title.clone(),
                r#type: "html".into(),
                current: 2,
                versions: 2,
                ..SessionArtifact::default()
            }],
            None,
        );
        st.app.sidebar_folded = fold_sidebar;
        let rt = run(st, (w, h));

        let card_key = "primary-iart-c-art-1";
        assert!(
            has_key(&rt, card_key),
            "at {w}x{h}: folded activity group must render inline artifact card `{card_key}`"
        );
        let col_rect = rect_of(&rt, "primary-col");
        let card_rect = rect_of(&rt, card_key);
        let open_rect = rect_of(&rt, "primary-iart-c-art-1-open");
        let browser_rect = rect_of(&rt, "primary-iart-c-art-1-browser");
        println!(
            "B1-17a {w}x{h}: col={col_rect:?} card={card_rect:?} open={open_rect:?} browser={browser_rect:?}"
        );
        assert!(
            card_rect[0] >= col_rect[0] - 0.5
                && card_rect[0] + card_rect[2] <= col_rect[0] + col_rect[2] + 0.5
                && card_rect[2] > 0.0
                && card_rect[3] > 0.0,
            "at {w}x{h}: card {card_rect:?} must sit inside transcript column {col_rect:?}"
        );
        assert!(
            has_text(&rt, "Layout Metrics Dashboard"),
            "at {w}x{h}: card must display the artifact title"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("HTML")),
            "at {w}x{h}: card must display the artifact kind label"
        );
        assert!(
            open_rect[3] >= 24.0 && browser_rect[3] >= 24.0,
            "at {w}x{h}: buttons must be at least 24 pt tall: open={open_rect:?} browser={browser_rect:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            card_key,
            &format!("B1-17a P-100 inline artifact card at {w}x{h}"),
        );
        if !fold_sidebar {
            assert_no_horizontal_overflow(
                &rt,
                "",
                &format!("B1-17a P-100 full window at {w}x{h}"),
            );
        }

        let a11y_issues: Vec<String> = rt
            .a11y_audit()
            .iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with(card_key)))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "at {w}x{h}: inline artifact card must have zero a11y issues: {a11y_issues:#?}"
        );
    }
}

#[test]
fn b117a_p100_press_open_sets_artifact_viewer_at_same_id_and_version() {
    use crate::app_state::Overlay;
    use crate::worker::BackendCommand;
    use pp_protocol::types::SessionArtifact;

    let (mut st, mut cmd_rx) = b117a_inline_artifact_state(
        "Layout Metrics Dashboard",
        2,
        vec![SessionArtifact {
            id: "layout-metrics".into(),
            title: "Layout Metrics Dashboard".into(),
            r#type: "html".into(),
            current: 4,
            versions: 4,
            ..SessionArtifact::default()
        }],
        None,
    );
    st.app.demo_mode = false;
    let mut rt = run(st, (1280.0, 800.0));

    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Layout Metrics Dashboard · v2")),
        "inline artifact card must render `title · vN` heading"
    );

    assert!(
        has_key(&rt, "primary-iart-c-art-1-open"),
        "Open button must render on inline artifact card"
    );
    rt.click("primary-iart-c-art-1-open");
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }

    let viewer = rt
        .state
        .artifact_viewer
        .as_ref()
        .expect("pressing Open must populate artifact_viewer");
    assert_eq!(viewer.conv_id, 101);
    assert_eq!(viewer.artifact_id, "layout-metrics");
    assert_eq!(viewer.title, "Layout Metrics Dashboard");
    assert_eq!(viewer.artifact_type, "html");
    assert_eq!(viewer.version, 2);
    assert_eq!(viewer.versions, 4);
    assert_eq!(rt.state.overlay, Some(Overlay::ArtifactViewer));

    let mut saw_load = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::LoadArtifactContent {
            conv_id,
            artifact_id,
            version,
        } = cmd
            && conv_id == 101
            && artifact_id == "layout-metrics"
            && version == "2"
        {
            saw_load = true;
        }
    }
    assert!(
        saw_load,
        "pressing Open must request LoadArtifactContent for version 2"
    );
}

#[test]
fn b117a_p100_deleted_inline_artifact_shows_notice_and_no_buttons() {
    let (st, _rx) = b117a_inline_artifact_state(
        "Layout Metrics Dashboard",
        2,
        vec![],
        Some(("layout-metrics", 3)),
    );
    let rt = run(st, (1280.0, 800.0));

    assert!(
        has_key(&rt, "primary-iart-c-art-1"),
        "deleted inline artifact must still render its card"
    );
    assert!(
        has_text(&rt, "This artifact was deleted."),
        "deleted inline artifact must show the deleted notice"
    );
    assert!(
        !has_key(&rt, "primary-iart-c-art-1-open"),
        "deleted inline artifact must not render Open button"
    );
    assert!(
        !has_key(&rt, "primary-iart-c-art-1-browser"),
        "deleted inline artifact must not render Open in browser button"
    );
    assert_no_horizontal_overflow(&rt, "", "B1-17a P-100 deleted inline artifact");
}

/// Minimal valid 1x1 RGBA PNG for headless image-decode tests.
const B118C_PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x60, 0x60, 0xf8,
    0x0f, 0x00, 0x01, 0x04, 0x01, 0x00, 0x5f, 0xe5, 0xc3, 0x4b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn b118c_user_attachment_state(
    body: &str,
    images: u32,
    files: Option<Vec<serde_json::Value>>,
) -> (
    DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
) {
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.inspector = pp_state::InspectorTab::None;
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.order.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.approvals.clear();
    room.entries.insert(
        77,
        ClientEntry::User {
            id: 77,
            text: body.to_string(),
            images,
            from: None,
            files,
            at: None,
            presentation: None,
        },
    );
    room.order.push(77);
    room.entries_rev = room.entries_rev.wrapping_add(1);
    (st, cmd_rx)
}

#[test]
fn b118c_p068_user_entry_attachments_hide_paths_autoload_images_and_show_chips() {
    use crate::worker::{BackendCommand, BackendEvent};

    let server_dir = "/srv/secret-uploads/session-101";
    let png_path = format!("{server_dir}/mockup.png");
    let pdf_path = format!("{server_dir}/architecture-spec.pdf");
    let body = format!(
        "Please review these files\n\nAttached files (saved on the server):\n\
         - {png_path} (mockup.png, image/png, 4096 bytes)\n\
         - {pdf_path} (architecture-spec.pdf, application/pdf, 98765 bytes)"
    );

    let (st, mut cmd_rx) = b118c_user_attachment_state(&body, 1, None);
    let mut rt = run(st, (1280.0, 800.0));

    // No visible element may expose the server heading, server paths, manual Load button, or redundant 1 image badge.
    for el in rt.elements().iter().filter(|e| !e.exiting) {
        if let Some(txt) = el.text.as_deref() {
            assert!(
                !txt.contains("saved on the server"),
                "attachment heading leaked into visible text: {txt:?}"
            );
            assert!(
                !txt.contains(server_dir),
                "raw server path leaked into visible text: {txt:?}"
            );
            assert!(
                !txt.contains("Load image") && !txt.starts_with("Load "),
                "manual Load button must not appear: {txt:?}"
            );
            assert!(
                txt != "1 image",
                "redundant '1 image' badge must not appear"
            );
        }
    }

    assert!(
        has_text(&rt, "Please review these files"),
        "written user message must still render"
    );
    assert!(
        has_key(&rt, "primary-eimg-ph-77-0"),
        "image attachment must render a quiet loading placeholder before bytes arrive"
    );
    assert!(
        has_key(&rt, "primary-eatt-77-0"),
        "non-image PDF attachment must render as a chip"
    );
    assert!(
        has_text(&rt, "architecture-spec.pdf"),
        "PDF attachment chip must show the file name"
    );
    assert!(
        has_text(&rt, "96.5 KB"),
        "PDF attachment chip must show the formatted file size"
    );
    assert_no_horizontal_overflow(&rt, "", "B1-18c user attachments loading");

    // Building the row must automatically start fetching the image (deduplicated across frames).
    let mut fetched = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::FetchFileImage { conv_id: 101, path } = cmd {
            fetched.push(path);
        }
    }
    assert_eq!(
        fetched,
        vec![png_path.clone()],
        "row build must auto-fetch mockup.png exactly once"
    );

    // Fetch failure must replace the placeholder with a short error line without re-fetching.
    let img_key = format!("file:101:{png_path}");
    rt.state
        .apply_backend_event(BackendEvent::ImageFetchFailed {
            key: img_key.clone(),
        });
    rt.invalidate();
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }
    assert!(
        has_key(&rt, "primary-eimg-err-77-0"),
        "failed image fetch must show a short error line"
    );
    assert!(
        !has_key(&rt, "primary-eimg-ph-77-0"),
        "failed image fetch must clear the loading placeholder"
    );
    assert!(
        cmd_rx.try_recv().is_err(),
        "failed image must not re-fetch in a loop"
    );
    assert_no_horizontal_overflow(&rt, "", "B1-18c user attachments error");

    // Delivering decoded bytes must display the image thumbnail cleanly.
    rt.state
        .apply_backend_event(BackendEvent::ImageBytesReady {
            key: img_key,
            bytes: B118C_PNG_1X1.to_vec(),
        });
    rt.invalidate();
    for step in 8..12 {
        rt.frame(step as f64 * 0.5);
    }
    assert!(
        has_key(&rt, "primary-eimg-77-0"),
        "loaded image must render the thumbnail element"
    );
    assert_no_horizontal_overflow(&rt, "", "B1-18c user attachments loaded");
}

#[test]
fn b118c_p069_entry_files_chip_opens_file_viewer() {
    let (st, _cmd_rx) = b118c_user_attachment_state(
        "Check this file",
        0,
        Some(vec![json!("src/app.ts")]),
    );
    let mut rt = run(st, (1280.0, 800.0));

    assert!(
        has_key(&rt, "primary-user-77-file-0"),
        "entry.files chip must render"
    );
    assert!(
        has_text(&rt, "app.ts"),
        "entry.files chip must display the file basename"
    );
    assert_eq!(rt.state.app.inspector, pp_state::InspectorTab::None);

    rt.click("primary-user-77-file-0");
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }

    assert_eq!(
        rt.state.app.inspector,
        pp_state::InspectorTab::Files,
        "pressing an entry.files chip must open the Files inspector"
    );
    assert_eq!(
        rt.state.app.rooms[&101].selected_file_path.as_deref(),
        Some("src/app.ts"),
        "pressing an entry.files chip must select its full path in the viewer"
    );
}

#[test]
fn b118c_p068_long_attachment_names_never_overflow() {
    let long_png = format!(
        "very-long-screenshot-filename-without-any-spaces-{}.png",
        "a".repeat(80)
    );
    let long_pdf = format!(
        "very-long-architecture-report-filename-without-spaces-{}.pdf",
        "b".repeat(80)
    );
    let body = format!(
        "Attached files (saved on the server):\n\
         - /srv/uploads/{long_png} ({long_png}, image/png, 2048 bytes)\n\
         - /srv/uploads/{long_pdf} ({long_pdf}, application/pdf, 1048576 bytes)"
    );
    let (st, _cmd_rx) = b118c_user_attachment_state(
        &body,
        0,
        Some(vec![json!(format!("crates/deep/{long_pdf}"))]),
    );
    let rt = run(st, (900.0, 700.0));
    assert_no_horizontal_overflow(
        &rt,
        "primary-user-77",
        "B1-18c long attachment names at 900x700",
    );
}

// ---------------------------------------------------------------------------
// B2-19d (P-088, P-108, P-109): `!` shell entries in the transcript
// ---------------------------------------------------------------------------

fn b219d_shell_state(
    entry: ClientEntry,
) -> (
    DesktopState,
    tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.sidebar_folded = true;
    st.app.inspector = pp_state::InspectorTab::None;
    let eid = entry.id();
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.approvals.clear();
    room.entries.insert(eid, entry);
    room.order = vec![eid];
    room.entries_rev = room.entries_rev.wrapping_add(1);
    (st, rx)
}

#[test]
fn b219d_p108_shell_40_lines_folds_to_12_and_expands_on_press() {
    let output = (1..=40)
        .map(|n| format!("shell-line-{n:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let entry = ClientEntry::Shell {
        id: 9001,
        command: "seq 1 40".into(),
        output: output.clone(),
        status: "done".into(),
        code: Some(0),
        by: Some("u-alice".into()),
        name: Some("Alice".into()),
        context: Some(false),
        task_id: Some(501),
        truncated: Some(false),
    };
    let (st, _rx) = b219d_shell_state(entry);
    let mut rt = run(st, (1280.0, 1400.0));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);

    assert!(
        has_text(&rt, "Show all 40 lines"),
        "P-108: 40-line shell output must offer `Show all 40 lines`"
    );
    let shown_before = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("primary-sh-9001-output"))
        .and_then(|e| e.text)
        .expect("shell output element must render");
    assert!(
        !shown_before.contains("shell-line-01"),
        "P-108: folded output must hide early lines: {shown_before}"
    );
    assert!(
        shown_before.contains("shell-line-29") && shown_before.contains("shell-line-40"),
        "P-108: folded output must show the last 12 lines: {shown_before}"
    );

    rt.click("primary-sh-9001-toggle");
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }

    assert!(
        has_text(&rt, "Show less"),
        "P-108: expanded shell output must flip button to `Show less`"
    );
    let shown_after = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("primary-sh-9001-output"))
        .and_then(|e| e.text)
        .expect("expanded shell output element must render");
    assert!(
        shown_after.contains("shell-line-01") && shown_after.contains("shell-line-40"),
        "P-108: expanded output must contain all 40 lines: {shown_after}"
    );

    rt.click("primary-sh-9001-copy");
    for step in 8..10 {
        rt.frame(step as f64 * 0.5);
    }
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some(output.as_str()),
        "P-108: Copy output puts the full output on the clipboard"
    );

    // Round-trip collapse back to 12 lines so legacy mirror is left clean.
    rt.click("primary-sh-9001-toggle");
    for step in 10..14 {
        rt.frame(step as f64 * 0.5);
    }
    assert!(
        has_text(&rt, "Show all 40 lines"),
        "P-108: pressing Show less folds back to 12 lines"
    );
}

#[test]
fn b219d_p108_shell_500_char_line_no_overflow_at_390x844() {
    let long_line = "x".repeat(500);
    let entry = ClientEntry::Shell {
        id: 9002,
        command: format!("echo {}", "a".repeat(500)),
        output: format!("{long_line}\nshort-tail"),
        status: "done".into(),
        code: Some(1),
        by: Some("u-alice".into()),
        name: Some("Alice".into()),
        context: Some(false),
        task_id: Some(502),
        truncated: Some(true),
    };
    let (st, mut rx) = b219d_shell_state(entry);
    let mut rt = run(st, (390.0, 844.0));

    assert!(
        has_key(&rt, "primary-sh-9002"),
        "shell card must render at 390x844"
    );
    assert!(
        has_text(&rt, "Load everything"),
        "P-108: truncated shell entry must offer `Load everything`"
    );
    assert_no_horizontal_overflow(&rt, "primary-sh-9002", "B2-19d P-108 500-char shell at 390x844");

    while rx.try_recv().is_ok() {}
    rt.click("primary-sh-9002-load");
    let mut loaded = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let crate::worker::BackendCommand::LoadFullEntry { id, entry_id } = cmd {
            loaded.push((id, entry_id));
        }
    }
    assert_eq!(
        loaded,
        vec![(101, 9002)],
        "P-108: Load everything must dispatch LoadFullEntry"
    );
}

// ---------------------------------------------------------------------------
// B2-16a (L-027, P-090, P-091): tool step outcome text + "Allowed by" decision
// ---------------------------------------------------------------------------

fn b216a_room_state(
    blocks: Vec<ClientBlock>,
    results: Vec<ClientEntry>,
    decisions: Vec<(&str, pp_protocol::types::ToolDecision)>,
    subagents: Vec<pp_protocol::types::SubagentSummary>,
) -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.fold_activity = false;

    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.entry_revs.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.tools.clear();
    room.surfaces.clear();
    room.approvals.clear();
    room.decisions.clear();
    room.subagents = subagents;

    let mut order = vec![1u64];
    room.entries.insert(
        1,
        ClientEntry::Assistant {
            id: 1,
            blocks,
            stop_reason: Some("toolUse".into()),
            error: None,
            model: Some("faux-1".into()),
            provider: Some("faux".into()),
            at: None,
            partial: None,
        },
    );
    for res in results {
        order.push(res.id());
        room.entries.insert(res.id(), res);
    }
    for (call_id, dec) in decisions {
        room.decisions.insert(call_id.to_string(), dec);
    }
    room.order = order;
    room.entries_rev = room.entries_rev.wrapping_add(1);
    st
}

#[test]
fn b216a_l027_p090_tool_steps_show_outcome_text_and_duration() {
    use crate::text_flow::check::rect_of;
    use pp_protocol::types::SubagentSummary;

    let session_ts_26_lines = (1..=26)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let diff = "--- a/src/session.ts\n+++ b/src/session.ts\n@@ -16,7 +16,8 @@\n         httpOnly: true,\n-        sameSite: \"strict\",\n+        sameSite: \"lax\",\n+        secure: true,\n         path: \"/\",";
    let test_out = "✔ cookie is httpOnly (1.2ms)\n✔ redirectTarget blocks protocol-relative URLs (0.3ms)\nℹ tests 2\nℹ suites 0\nℹ pass 2\nℹ fail 0\nℹ duration_ms 95.4\n";

    let call = |id: &str, name: &str, args: serde_json::Value| ClientBlock::ToolCall {
        id: id.into(),
        name: name.into(),
        args,
        clipped: None,
        partial: None,
    };
    let res = |id: u64, call_id: &str, name: &str, text: &str, is_error: bool, details: Option<serde_json::Value>| {
        ClientEntry::ToolResult {
            id,
            call_id: call_id.into(),
            name: name.into(),
            text: text.into(),
            is_error,
            at: None,
            details,
            clipped: None,
            images: None,
            partial: None,
        }
    };

    let st = b216a_room_state(
        vec![
            call("c-read", "read", json!({ "path": "src/session.ts" })),
            call("c-edit", "edit", json!({ "path": "src/session.ts" })),
            call(
                "c-test",
                "bash",
                json!({
                    "command": "node --test test/session.test.ts && echo 'ALL_SESSION_TESTS_PASSED_VERIFIED_WITH_LONG_DIAGNOSTIC_LINE_FOR_WRAP_TESTING'"
                }),
            ),
            call(
                "c-fail",
                "bash",
                json!({ "command": "echo 'lint error' >&2; exit 1" }),
            ),
            call(
                "c-art",
                "artifact",
                json!({ "id": "layout-metrics", "title": "Layout Metrics" }),
            ),
            call(
                "c-sub",
                "subagent",
                json!({ "action": "spawn", "name": "desktop-app-review", "message": "Audit layout" }),
            ),
            call(
                "c-bg",
                "background",
                json!({ "action": "start", "command": "echo hi" }),
            ),
        ],
        vec![
            res(
                2,
                "c-read",
                "read",
                &session_ts_26_lines,
                false,
                Some(json!({ "durationMs": 120 })),
            ),
            res(
                3,
                "c-edit",
                "edit",
                "Successfully replaced text.",
                false,
                Some(json!({ "diff": diff })),
            ),
            res(4, "c-test", "bash", test_out, false, None),
            res(
                5,
                "c-fail",
                "bash",
                "Error: simulated lint violation\n\nCommand exited with code 1",
                true,
                None,
            ),
            res(
                6,
                "c-art",
                "artifact",
                "Published",
                false,
                Some(json!({ "id": "layout-metrics", "version": 1 })),
            ),
            res(7, "c-sub", "subagent", "Spawned", false, None),
            res(8, "c-bg", "background", "Started 000001.", false, None),
        ],
        vec![],
        vec![SubagentSummary {
            conversation_id: 202,
            name: "desktop-app-review".into(),
            busy: false,
            asked_at: Some(1_700_000_000_000),
            answered_at: Some(1_700_000_014_000),
            ..SubagentSummary::default()
        }],
    );

    let rt = run(st, (1280.0, 1800.0));
    for expected in [
        "26 lines",
        "120ms",
        "+2",
        "−1",
        "2 passed · 0.1s",
        "exit 1",
        "v1",
        "done 14s",
        "done",
    ] {
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(expected)),
            "B2-16a: expected step line text `{expected}` to render"
        );
    }

    // Long bash subject must NOT squish the outcome pill ("2 passed · 0.1s").
    let test_pill = rect_of(&rt, "primary-tc-1-2-c-test-st");
    assert!(
        test_pill[2] >= 80.0,
        "B2-16a: test outcome pill should keep its full width: {test_pill:?}"
    );
    assert_no_horizontal_overflow(&rt, "", "B2-16a tool step outcomes at 1280x1800");
}

#[test]
fn b216a_p091_tool_step_decision_renders_allowed_and_denied_by_name() {
    use pp_protocol::types::ToolDecision;

    let call = |id: &str, name: &str, cmd: &str| ClientBlock::ToolCall {
        id: id.into(),
        name: name.into(),
        args: json!({ "command": cmd }),
        clipped: None,
        partial: None,
    };
    let res = |id: u64, call_id: &str, text: &str, is_error: bool| ClientEntry::ToolResult {
        id,
        call_id: call_id.into(),
        name: "bash".into(),
        text: text.into(),
        is_error,
        at: None,
        details: None,
        clipped: None,
        images: None,
        partial: None,
    };

    let make_state = || {
        b216a_room_state(
            vec![
                call("call-allow", "bash", "npm test"),
                call("call-deny", "bash", "rm -rf /tmp/foo"),
                call("call-long", "bash", &format!("echo {LONG_PATH}")),
            ],
            vec![
                res(2, "call-allow", "ok\n", false),
                res(3, "call-deny", "Denied by user", true),
                res(
                    4,
                    "call-long",
                    "fatal: a very long server error message that exceeds forty eight characters cleanly",
                    true,
                ),
            ],
            vec![
                (
                    "call-allow",
                    ToolDecision {
                        allow: true,
                        by: "Jordan".into(),
                        user_id: "u-owner".into(),
                        at: 1_700_000_000_000,
                        ask: false,
                    },
                ),
                (
                    "call-deny",
                    ToolDecision {
                        allow: false,
                        by: "Alex".into(),
                        user_id: "u-guest".into(),
                        at: 1_700_000_001_000,
                        ask: false,
                    },
                ),
                (
                    "call-long",
                    ToolDecision {
                        allow: true,
                        by: format!("Jordan {LONG_PATH}"),
                        user_id: "u-owner".into(),
                        at: 1_700_000_002_000,
                        ask: false,
                    },
                ),
            ],
            vec![],
        )
    };

    let rt = run(make_state(), (1280.0, 1400.0));
    assert!(
        has_key(&rt, "primary-tc-1-0-call-allow-decision"),
        "P-091: allowed step must render its decision row"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Allowed by Jordan")),
        "P-091: step with decision allow by Jordan must render `Allowed by Jordan`"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Denied by Alex")),
        "P-091: step with decision deny by Alex must render `Denied by Alex`"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("denied")),
        "P-091: denied step status meta must show `denied`"
    );
    assert_no_horizontal_overflow(&rt, "", "B2-16a P-091 decisions at 1280x1400");

    // Narrow viewport with long `by` and long error outcome must wrap/truncate without overflow.
    let narrow = run(make_state(), (390.0, 1400.0));
    assert_no_horizontal_overflow(&narrow, "primary-tc-", "B2-16a P-091 narrow 390x1400");
}

#[test]
fn b219b_p087_rate_limit_300_char_reason_fits_390x844() {
    use crate::text_flow::check::rect_of;
    use crate::worker::BackendCommand;
    use pp_protocol::types::LiveLimit;
    use pp_state::{ActiveModal, AppAction};

    const NOW_MS: u64 = 1_760_000_100_000;
    let reason_300 = format!(
        "Rate limit exceeded for anthropic/claude-sonnet-4-6: {}",
        "a".repeat(250)
    );
    assert!(reason_300.len() >= 300);

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.sidebar_folded = true;
    st.live_clock_anchor.set(Some((NOW_MS, 0.0)));

    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.approvals.clear();
    room.surfaces.clear();
    room.live.busy = true;
    room.live.limit = Some(LiveLimit {
        provider: "anthropic".into(),
        model_id: Some("claude-sonnet-4-6".into()),
        kind: "rate".into(),
        until: NOW_MS + 75_000,
        reset_at: None,
        reason: reason_300.clone(),
        tries: 2,
        probing: false,
    });
    room.order = vec![9100];
    room.entries.clear();
    room.entries.insert(
        9100,
        ClientEntry::User {
            id: 9100,
            text: "continue".into(),
            images: 0,
            from: None,
            files: None,
            at: Some(NOW_MS - 18_000),
            presentation: None,
        },
    );

    let mut rt = run(st, (390.0, 844.0));

    assert!(has_key(&rt, "primary-liveline"), "live line must render");
    assert!(has_text(&rt, "Waiting to retry"), "rate-limit state text");
    assert!(has_text(&rt, "next try in "), "next-try countdown");
    assert!(has_text(&rt, "run time "), "elapsed run time");
    assert!(has_key(&rt, "primary-liveline-retry-now"), "Retry now button");
    assert!(
        has_key(&rt, "primary-liveline-switch-model"),
        "Switch model button"
    );
    assert!(has_key(&rt, "primary-liveline-stop"), "Stop button");

    let card = rect_of(&rt, "primary-liveline");
    let card_left = card[0];
    let card_right = card[0] + card[2];
    for btn_key in [
        "primary-liveline-retry-now",
        "primary-liveline-switch-model",
        "primary-liveline-stop",
    ] {
        let r = rect_of(&rt, btn_key);
        assert!(
            r[0] >= card_left - 1.0 && r[0] + r[2] <= card_right + 1.0,
            "button `{btn_key}` ({r:?}) must stay inside live line column ({card:?})"
        );
    }

    assert_no_horizontal_overflow(
        &rt,
        "primary-liveline",
        "B2-19b P-087 rate-limit 300-char reason collapsed at 390x844",
    );

    // Expand the 300-char reason and re-check horizontal overflow!
    rt.click("primary-liveline-why");
    for step in 4..7 {
        rt.frame(step as f64 * 0.5);
    }
    assert_no_horizontal_overflow(
        &rt,
        "primary-liveline",
        "B2-19b P-087 rate-limit 300-char reason expanded at 390x844",
    );

    // Click Retry now → dispatches RetryLimit { conv_id: 101 }
    while cmd_rx.try_recv().is_ok() {}
    rt.click("primary-liveline-retry-now");
    let mut retried = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::RetryLimit { conv_id } = cmd {
            retried.push(conv_id);
        }
    }
    assert_eq!(retried, vec![101], "Retry now must send RetryLimit");

    // Click Stop → dispatches AppAction::Abort(101)
    rt.click("primary-liveline-stop");
    let mut aborted = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::App(AppAction::Abort(cid)) = cmd {
            aborted.push(cid);
        }
    }
    assert_eq!(aborted, vec![101], "Stop must send Abort");

    // Click Switch model → opens ModelPicker modal
    rt.click("primary-liveline-switch-model");
    rt.frame(4.0);
    assert!(
        matches!(rt.state.app.active_modal, Some(ActiveModal::ModelPicker)),
        "Switch model must open ModelPicker, got {:?}",
        rt.state.app.active_modal
    );
}

#[test]
fn t22_sec05_connect_clears_token_on_origin_change_and_submits_empty() {
    use pp_protocol::types::ServerEvent;
    use pp_state::AppAction;
    use rune::{Key, KeyEvent, Mods};

    use crate::worker::{BackendCommand, BackendEvent};

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, false);

    // Connect to server A with token "ta" and receive Connected confirmation.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    while cmd_rx.try_recv().is_ok() {}
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));

    // Open Connect modal: token for origin A is pre-filled.
    st.run_named_action("connect");
    assert_eq!(st.connect_url_edit.text, "http://127.0.0.1:4001");
    assert_eq!(st.connect_token_edit.text, "ta");

    let mut rt = run(st, (900.0, 720.0));
    assert!(
        !has_text(&rt, "Enter the access key for this server"),
        "hint must not show before the URL origin changes"
    );

    // Replace the URL in the Connect modal with server B (different port -> different origin).
    rt.click_by_role_in("connect-scroll", "textbox", "http://127.0.0.1:8787");
    rt.frame(2.5);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods::CMD,
    });
    rt.key(KeyEvent {
        key: Key::Text("http://127.0.0.1:4002".into()),
        mods: Mods::NONE,
    });
    rt.frame(3.0);

    assert_eq!(rt.state.connect_url_edit.text, "http://127.0.0.1:4002");
    assert_eq!(
        rt.state.connect_token_edit.text, "",
        "changing the Connect URL to another origin must clear the previous origin's token"
    );
    assert!(
        has_text(&rt, "Enter the access key for this server"),
        "changing the Connect URL to an origin with no saved token must show the key hint"
    );
    assert!(
        rt.duplicate_keys().is_empty(),
        "Connect modal must have no duplicate keys: {:?}",
        rt.duplicate_keys()
    );
    assert_no_horizontal_overflow(
        &rt,
        "connect",
        "T-22 SEC-05 Connect modal with origin-change hint at 900x720",
    );

    // Submit via Enter and verify the dispatched Connect action carries an empty token.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(3.5);

    let mut dispatched = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::TryConnect { url, token } = cmd {
            dispatched.push((url, token.0));
        }
    }
    assert_eq!(
        dispatched,
        vec![("http://127.0.0.1:4002".to_string(), String::new())],
        "host B must never receive host A's token"
    );
}

#[test]
fn t22_sec05_connect_keeps_token_for_same_origin_other_path() {
    use pp_protocol::types::ServerEvent;
    use pp_state::AppAction;
    use rune::{Key, KeyEvent, Mods};

    use crate::worker::{BackendCommand, BackendEvent};

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, false);

    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    while cmd_rx.try_recv().is_ok() {}
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));

    st.run_named_action("connect");
    let mut rt = run(st, (900.0, 720.0));

    // Change only the path (and case) while staying on the same normalized origin.
    rt.click_by_role_in("connect-scroll", "textbox", "http://127.0.0.1:8787");
    rt.frame(2.5);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods::CMD,
    });
    rt.key(KeyEvent {
        key: Key::Text("HTTP://127.0.0.1:4001/sub/path".into()),
        mods: Mods::NONE,
    });
    rt.frame(3.0);

    assert_eq!(
        rt.state.connect_url_edit.text,
        "HTTP://127.0.0.1:4001/sub/path"
    );
    assert_eq!(
        rt.state.connect_token_edit.text, "ta",
        "changing only the path on the same origin must keep the token"
    );
    assert!(
        !has_text(&rt, "Enter the access key for this server"),
        "hint must not show when the origin did not change"
    );

    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(3.5);

    let mut dispatched = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::TryConnect { url, token } = cmd {
            dispatched.push((url, token.0));
        }
    }
    assert_eq!(
        dispatched,
        vec![("HTTP://127.0.0.1:4001/sub/path".to_string(), "ta".to_string())],
        "same origin with another path must submit the origin's token"
    );
}

#[test]
fn t22_sec05_connect_click_submit_and_narrow_hint_layout() {
    use pp_protocol::types::ServerEvent;
    use pp_state::AppAction;

    use crate::worker::{BackendCommand, BackendEvent};

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, false);

    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    while cmd_rx.try_recv().is_ok() {}
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));

    st.run_named_action("connect");
    let mut rt = run(st, (390.0, 844.0));

    // Even if URL is changed without firing on_change, clicking Connect must never leak token A.
    rt.state.connect_url_edit.replace_text("http://127.0.0.1:4002");
    rt.frame(2.5);
    rt.click("connect-submit");
    rt.frame(3.0);

    let mut dispatched = Vec::new();
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let BackendCommand::TryConnect { url, token } = cmd {
            dispatched.push((url, token.0));
        }
    }
    assert_eq!(
        dispatched,
        vec![("http://127.0.0.1:4002".to_string(), String::new())],
        "clicking Connect after a URL origin change must submit an empty token"
    );

    // Re-open Connect at narrow 390x844 and type a new origin to verify hint visibility + layout.
    let (cmd_tx2, _cmd_rx2) = tokio::sync::mpsc::unbounded_channel();
    let mut st2 = DesktopState::new_with_demo(Some(cmd_tx2), None, false);
    st2.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    st2.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st2.run_named_action("connect");
    let mut rt2 = run(st2, (390.0, 844.0));
    rt2.click_by_role_in("connect-scroll", "textbox", "http://127.0.0.1:8787");
    rt2.frame(2.5);
    rt2.key(rune::KeyEvent {
        key: rune::Key::Command('a'),
        mods: rune::Mods::CMD,
    });
    rt2.key(rune::KeyEvent {
        key: rune::Key::Text("http://127.0.0.1:4003".into()),
        mods: rune::Mods::NONE,
    });
    rt2.frame(3.0);
    assert!(
        has_text(&rt2, "Enter the access key for this server"),
        "origin change at 390x844 must render the key hint"
    );
    assert!(
        rt2.duplicate_keys().is_empty(),
        "narrow Connect modal must have no duplicate keys: {:?}",
        rt2.duplicate_keys()
    );
    assert_no_horizontal_overflow(
        &rt2,
        "connect",
        "T-22 SEC-05 Connect modal with origin-change hint at 390x844",
    );
}

#[test]
fn t28_x23_artifacts_overview_groups_by_session_in_first_seen_order() {
    use pp_protocol::types::{ArtifactOverviewEntry, SessionListItem};
    use pp_state::ActiveModal;

    use crate::text_flow::check::rect_of;

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.server_meta.home = Some("/home/owner".into());
    st.app.sessions = vec![
        SessionListItem {
            id: 10,
            title: None,
            cwd: "/home/owner/projects/beta-app".into(),
            ..SessionListItem::default()
        },
        SessionListItem {
            id: 20,
            title: Some("Alpha Analytics".into()),
            cwd: "/home/owner/projects/alpha-analytics".into(),
            ..SessionListItem::default()
        },
    ];
    // Session 20 appears first, then session 10, then another entry for session 20.
    // Expected first-seen group order: [20 (count 2), 10 (count 1)].
    st.app.artifacts = vec![
        ArtifactOverviewEntry {
            session: 20,
            session_title: "Alpha Analytics".into(),
            id: "revenue-chart".into(),
            title: "Revenue Chart".into(),
            kind_type: "html".into(),
            current: 3,
            versions: 3,
            size: 4096,
            updated_at: 3_000,
        },
        ArtifactOverviewEntry {
            session: 10,
            session_title: String::new(),
            id: "diagram".into(),
            title: "System Diagram".into(),
            kind_type: "svg".into(),
            current: 1,
            versions: 1,
            size: 1024,
            updated_at: 2_000,
        },
        ArtifactOverviewEntry {
            session: 20,
            session_title: "Alpha Analytics".into(),
            id: "notes".into(),
            title: "Architecture Notes".into(),
            kind_type: "markdown".into(),
            current: 2,
            versions: 2,
            size: 2048,
            updated_at: 1_000,
        },
    ];
    st.app.active_modal = Some(ActiveModal::Artifacts);

    let rt = run(st, (1280.0, 800.0));

    assert!(
        has_key(&rt, "art-group-head-20"),
        "X-23: overview must render a group header for first-seen session 20"
    );
    assert!(
        has_key(&rt, "art-group-head-10"),
        "X-23: overview must render a group header for second-seen session 10"
    );

    let head_20 = rect_of(&rt, "art-group-head-20");
    let head_10 = rect_of(&rt, "art-group-head-10");
    assert!(
        head_20[1] < head_10[1],
        "X-23: group 20 ({head_20:?}) must render above group 10 ({head_10:?}) in first-seen order"
    );

    // Check titles, muted folders, and group counts.
    let elems = rt.elements();
    let texts_within = |parent_key: &str| -> Vec<String> {
        let Some(p_idx) = elems
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key))
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (idx, e) in elems.iter().enumerate() {
            if e.exiting {
                continue;
            }
            let mut cur = Some(idx);
            let mut inside = false;
            while let Some(i) = cur {
                if i == p_idx {
                    inside = true;
                    break;
                }
                cur = elems[i].parent;
            }
            if inside && let Some(t) = e.text.as_deref() {
                out.push(t.to_string());
            }
        }
        out
    };

    let g20_texts = texts_within("art-group-head-20");
    assert!(
        g20_texts.iter().any(|t| t == "Alpha Analytics"),
        "X-23: group 20 header must show session title: {g20_texts:?}"
    );
    assert!(
        g20_texts.iter().any(|t| t.contains("~/projects/alpha-analytics")),
        "X-23: group 20 header must show folder path: {g20_texts:?}"
    );
    assert!(
        g20_texts.iter().any(|t| t == "2"),
        "X-23: group 20 header must show count 2: {g20_texts:?}"
    );

    let g10_texts = texts_within("art-group-head-10");
    assert!(
        g10_texts.iter().any(|t| t == "Session 10"),
        "X-23: untitled session 10 header must fall back to `Session 10`: {g10_texts:?}"
    );
    assert!(
        g10_texts.iter().any(|t| t.contains("~/projects/beta-app")),
        "X-23: group 10 header must show folder path: {g10_texts:?}"
    );
    assert!(
        g10_texts.iter().any(|t| t == "1"),
        "X-23: group 10 header must show count 1: {g10_texts:?}"
    );

    assert!(
        rt.duplicate_keys().is_empty(),
        "X-23: overview must have no duplicate keys: {:?}",
        rt.duplicate_keys()
    );
    assert_no_horizontal_overflow(&rt, "artifacts-modal-card", "T-28 X-23 artifacts overview");

    // Also verify long session title + long folder path never overflow at narrow 800x600.
    let mut st_long = DesktopState::new_with_demo(None, None, true);
    st_long.apply_scene("chat");
    st_long.app.sessions = vec![SessionListItem {
        id: 99,
        title: Some(long_sentence("LongSessionTitle")),
        cwd: LONG_PATH.into(),
        ..SessionListItem::default()
    }];
    st_long.app.artifacts = vec![ArtifactOverviewEntry {
        session: 99,
        session_title: long_sentence("LongSessionTitle"),
        id: "very-long-artifact-id-for-overflow-check".into(),
        title: long_sentence("LongArtifactTitle"),
        kind_type: "markdown".into(),
        current: 5,
        versions: 5,
        size: 16_384,
        updated_at: 5_000,
    }];
    st_long.app.active_modal = Some(ActiveModal::Artifacts);
    let rt_long = run(st_long, (800.0, 600.0));
    assert_no_horizontal_overflow(
        &rt_long,
        "artifacts-modal-card",
        "T-28 X-23 artifacts overview with long text at 800x600",
    );
}

#[test]
fn t28_x22_artifact_viewer_has_download_button_with_button_role() {
    use crate::app_state::{ArtifactViewerState, Overlay};

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.artifact_viewer = Some(ArtifactViewerState {
        conv_id: 101,
        artifact_id: "layout-metrics".into(),
        title: "Layout Metrics Dashboard — Very Long Title To Verify Narrow Header Truncation"
            .into(),
        artifact_type: "html".into(),
        version: 2,
        versions: 4,
        content: Some("<h1>Dashboard</h1>".into()),
        loading: false,
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st.open_overlay(Overlay::ArtifactViewer);

    let mut rt = run(st, (1280.0, 800.0));
    let a11y_tree = rt.accessibility_json().to_string();
    let parsed: serde_json::Value = serde_json::from_str(&a11y_tree).expect("accessibility json");

    fn has_download_button(node: &serde_json::Value) -> bool {
        let role = node.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let name = node.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let key = node.get("key").and_then(|v| v.as_str()).unwrap_or("");
        if role == "button" && key == "artifact-download-btn" && name.contains("Download") {
            return true;
        }
        if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
            return children.iter().any(has_download_button);
        }
        false
    }

    assert!(
        has_download_button(&parsed),
        "X-22: ArtifactViewer must expose `artifact-download-btn` with role=\"button\" and name containing `Download` in accessibility tree: {a11y_tree}"
    );

    let dl_a11y_issues: Vec<String> = rt
        .a11y_audit()
        .iter()
        .filter(|i| {
            i.key
                .as_deref()
                .is_some_and(|k| k.contains("artifact-download"))
        })
        .map(|i| format!("{i:?}"))
        .collect();
    assert!(
        dl_a11y_issues.is_empty(),
        "X-22: Download button must have zero a11y audit issues: {dl_a11y_issues:#?}"
    );

    assert_no_horizontal_overflow(&rt, "artifact-viewer", "T-28 X-22 artifact viewer at 1280x800");

    // Clicking Download via its button role must dispatch DownloadArtifact for the selected version.
    rt.click_by_role_in("artifact-viewer-panel", "button", "Download");
    rt.frame(2.5);
    let mut saw_download = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if let crate::worker::BackendCommand::DownloadArtifact {
            conv_id,
            artifact_id,
            artifact_type,
            version,
            dest_dir,
        } = cmd
        {
            assert_eq!(conv_id, 101);
            assert_eq!(artifact_id, "layout-metrics");
            assert_eq!(artifact_type, "html");
            assert_eq!(version, Some(2));
            assert!(dest_dir.is_none());
            saw_download = true;
        }
    }
    assert!(
        saw_download,
        "X-22: pressing Download must dispatch BackendCommand::DownloadArtifact for version 2"
    );

    // Narrow 800x600 layout must also keep the viewer header and body inside bounds.
    let mut st_narrow = DesktopState::new_with_demo(None, None, true);
    st_narrow.apply_scene("chat");
    st_narrow.artifact_viewer = Some(ArtifactViewerState {
        conv_id: 101,
        artifact_id: "layout-metrics".into(),
        title: long_sentence("ArtifactTitle"),
        artifact_type: "html".into(),
        version: 2,
        versions: 4,
        content: Some("<h1>Dashboard</h1>".into()),
        loading: false,
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st_narrow.open_overlay(Overlay::ArtifactViewer);
    let rt_narrow = run(st_narrow, (800.0, 600.0));
    assert_no_horizontal_overflow(
        &rt_narrow,
        "artifact-viewer",
        "T-28 X-22 artifact viewer at 800x600",
    );
}

#[test]
fn t28_sb06_artifact_viewer_content_children_are_keyed_across_load() {
    use crate::app_state::{ArtifactViewerState, Overlay};

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.artifact_viewer = Some(ArtifactViewerState {
        conv_id: 101,
        artifact_id: "layout-metrics".into(),
        title: "Layout Metrics Dashboard".into(),
        artifact_type: "html".into(),
        version: 1,
        versions: 1,
        content: None,
        loading: true,
        share_open: false,
        share_hours: Some(24),
        share_follow_newest: true,
    });
    st.open_overlay(Overlay::ArtifactViewer);

    let mut rt = run(st, (1280.0, 800.0));

    let assert_scroll_children_keyed = |rt: &Runtime<DesktopState>, stage: &str| {
        let elems = rt.elements();
        let scroll_idx = elems
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("artifact-content-scroll"))
            .unwrap_or_else(|| panic!("SB-06 ({stage}): missing artifact-content-scroll"));
        let scroll_children: Vec<_> = elems
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.exiting && e.parent == Some(scroll_idx))
            .collect();
        assert!(
            !scroll_children.is_empty(),
            "SB-06 ({stage}): artifact-content-scroll has no children"
        );
        for (child_idx, child) in &scroll_children {
            // Skip scrollbar overlay if any; check the content container itself.
            if child.key.as_deref().is_some_and(|k| k.contains("scroll-bar") || k.contains("scrollbar")) {
                continue;
            }
            assert!(
                child.key.is_some(),
                "SB-06 ({stage}): direct child of artifact-content-scroll must have an explicit .key(..) (got path {})",
                child.path
            );
            // Every direct child of the inner content container must also be keyed so 1 -> 2 transitions never emit unkeyed sibling shift.
            let inner_children: Vec<_> = elems
                .iter()
                .filter(|e| !e.exiting && e.parent == Some(*child_idx))
                .collect();
            assert!(
                !inner_children.is_empty(),
                "SB-06 ({stage}): inner content container has no children"
            );
            for inner_child in inner_children {
                assert!(
                    inner_child.key.is_some(),
                    "SB-06 ({stage}): child of `{:?}` must have an explicit .key(..) (got path {})",
                    child.key,
                    inner_child.path
                );
            }
        }
    };

    // Frame 1: loading (1 child)
    assert_scroll_children_keyed(&rt, "loading");

    // Transition to loaded HTML (2 children: open bar + source markdown)
    if let Some(v) = rt.state.artifact_viewer.as_mut() {
        v.loading = false;
        v.content = Some("<h1>Hello</h1>".into());
    }
    for step in 4..8 {
        rt.frame(step as f64 * 0.5);
    }
    assert_scroll_children_keyed(&rt, "loaded-html");

    // Transition to Markdown (1 child)
    if let Some(v) = rt.state.artifact_viewer.as_mut() {
        v.artifact_type = "markdown".into();
        v.content = Some("# Heading\n\nBody text.".into());
    }
    for step in 8..12 {
        rt.frame(step as f64 * 0.5);
    }
    assert_scroll_children_keyed(&rt, "loaded-markdown");

    assert!(
        rt.duplicate_keys().is_empty(),
        "SB-06: artifact viewer must have no duplicate keys: {:?}",
        rt.duplicate_keys()
    );
}

/// SEC-FIX-1 (finding 3): the Connect dialog warns about `http://` to a host that is not on this
/// computer, in softer words for a private network, and the warning wraps at a narrow width.
#[test]
fn sec3_connect_warns_about_plain_http_and_wraps() {
    use crate::ui::overlays::connect::plain_http_warning;

    for local in [
        "http://127.0.0.1:8787",
        "http://localhost:8787",
        "http://[::1]:8787",
        "http://127.5.6.7",
        "https://pocket.example.com",
        "https://192.168.1.5",
        "",
        "not a url",
    ] {
        assert_eq!(plain_http_warning(local), None, "{local:?}");
    }
    let lan = plain_http_warning("http://192.168.1.5:8787").expect("LAN warns");
    for private in [
        "http://10.0.0.2",
        "http://172.16.4.4",
        "http://100.101.102.103:8787",
        "http://[fd00::1]:8787",
        "http://mybox.local:8787",
        "http://mybox:8787",
    ] {
        assert_eq!(plain_http_warning(private), Some(lan), "{private:?}");
    }
    let internet = plain_http_warning("http://pocket.example.com").expect("internet warns");
    assert_ne!(lan, internet);
    assert_eq!(plain_http_warning("HTTP://8.8.8.8:80/x"), Some(internet));

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.run_named_action("connect");
    *st.connect_url_edit = rune::TextEdit::new("http://pocket.example.com:8787");
    let rt = run(st, (420.0, 720.0));
    assert!(has_key(&rt, "connect-plain-http-warning"));
    assert!(has_text(&rt, "Not encrypted (http)"));
    assert_no_horizontal_overflow(&rt, "connect-plain-http-warning", "plain http warning");
    assert_no_horizontal_overflow(&rt, "connect-scroll", "connect dialog with the warning");

    let mut st = DesktopState::new_with_demo(None, None, true);
    st.run_named_action("connect");
    *st.connect_url_edit = rune::TextEdit::new("http://127.0.0.1:8787");
    let rt = run(st, (420.0, 720.0));
    assert!(!has_key(&rt, "connect-plain-http-warning"));
}
