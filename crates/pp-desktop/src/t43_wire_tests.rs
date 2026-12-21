//! T-43: each feature that an earlier package built must be live in the real window. Each test
//! drives the whole `render_root` (and `poll`, where the wire is in `poll`) and fails when its
//! wire is missing.

use pp_protocol::types::{
    ClientBlock, ClientEntry, NoticeEvent, RunningBoard, SessionListItem, SessionStopped,
};
use pp_protocol::ServerEvent;
use pp_state::{AppAction, InspectorTab, SidebarTab, TranscriptPart, build_transcript_parts};
use rune::{Env, Runtime};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::app_state::{DesktopState, WorkspaceBoard};
use crate::worker::{BackendCommand, BackendEvent, LaunchConfig};

const NOW: u64 = 1_760_000_100_000;

fn cfg() -> LaunchConfig {
    LaunchConfig {
        url: None,
        token: None,
        data_dir: None,
        repo_dir: None,
        auto_spawn: false,
        access_mode: None,
        demo_scene: Some("chat".into()),
    }
}

/// The real app (with `poll`) in the chat scene, at 1280x900 of content: on macOS the
/// window is that much taller, since the titlebar band sits above the content there.
fn app_runtime() -> Runtime<DesktopState> {
    let height = 900.0 + if cfg!(target_os = "macos") {
        crate::ui::MAC_TITLEBAR_HEIGHT
    } else {
        0.0
    };
    let mut rt = crate::build_app(cfg()).headless_runtime((1280.0, height), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

/// `render_root` alone (no `poll`): enough for wires inside the view.
fn view_runtime(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
    let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
    for step in 0..4 {
        rt.frame(step as f64 * 0.5);
    }
    rt
}

fn settle(rt: &mut Runtime<DesktopState>, frames: usize) {
    for _ in 0..frames {
        rt.frame(0.1);
    }
}

fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn text_of(rt: &Runtime<DesktopState>, key: &str) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .and_then(|e| e.text.clone())
}

fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
}

fn has_text_exact(rt: &Runtime<DesktopState>, exact: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(exact))
}

fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

fn user(id: u64, text: &str, at: Option<u64>) -> ClientEntry {
    ClientEntry::User {
        id,
        text: text.to_string(),
        images: 0,
        from: None,
        files: None,
        at,
        presentation: None,
    }
}

/// Empties demo room 101 and makes it hold `entries` in that order.
fn set_room(st: &mut DesktopState, entries: Vec<ClientEntry>) {
    let room = st.app.rooms.get_mut(&101).expect("demo room 101");
    room.entries.clear();
    room.order.clear();
    room.approvals.clear();
    room.surfaces.clear();
    room.live_blocks.clear();
    room.live.busy = false;
    room.live.generation = None;
    room.live.limit = None;
    room.live.compactions.clear();
    room.live.tools.clear();
    for entry in entries {
        let id = entry.id();
        room.order.push(id);
        room.entries.insert(id, entry);
    }
    room.entries_rev = room.entries_rev.wrapping_add(1);
    if let Some(sess) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
        sess.stopped = None;
        sess.failed = None;
        sess.failure = None;
    }
}

fn chat_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.inspector = InspectorTab::None;
    (st, rx)
}

// ── 1. B2-19b: `poll` ticks the live line (P-085, P-086, P-087) ─────────────────────────────

#[test]
fn t43_p085_poll_redraws_live_elapsed_time_each_second() {
    let mut rt = app_runtime();
    rt.update(|st, _| {
        set_room(st, vec![user(1, "run the tests", Some(NOW - 5_000))]);
        st.live_clock_anchor.set(Some((NOW, st.now_secs)));
        st.app.rooms.get_mut(&101).unwrap().live.busy = true;
    });
    settle(&mut rt, 2);
    let first = text_of(&rt, "primary-liveline-elapsed").expect("busy room shows elapsed time");
    assert!(
        rt.next_wake().is_some_and(|d| d.as_secs_f64() <= 1.0),
        "P-085: poll must ask for a wake within 1 s while the elapsed time shows"
    );
    for _ in 0..3 {
        rt.frame(1.0);
    }
    let later = text_of(&rt, "primary-liveline-elapsed").expect("elapsed time still shows");
    assert_ne!(
        first, later,
        "P-085: the elapsed time must move while nothing else changes"
    );
}

// ── 2. B2-19b: post-turn footer on an idle room (P-082, P-083) ──────────────────────────────

#[test]
fn t43_p082_idle_room_shows_stopped_line_with_continue() {
    let (mut st, mut rx) = chat_state();
    set_room(&mut st, vec![user(1, "check status", Some(NOW - 4_000))]);
    st.app
        .sessions
        .iter_mut()
        .find(|s| s.id == 101)
        .expect("session 101")
        .stopped = Some(SessionStopped {
        by: "user".into(),
        who: None,
        note: None,
        at: NOW - 1_000,
    });
    let mut rt = view_runtime(st, (1280.0, 900.0));
    assert!(has_text_exact(&rt, "Stopped."), "P-082: quiet Stopped. line");
    assert!(has_key(&rt, "primary-stopped-early-continue"), "P-082: Continue");
    drain(&mut rx);
    rt.click("primary-stopped-early-continue");
    settle(&mut rt, 2);
    assert!(
        drain(&mut rx).iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::Submit { id: 101, text, .. }) if text == "Continue"
        )),
        "P-082: Continue sends `Continue`"
    );
}

#[test]
fn t43_p083_turn_exit_dot_shows_then_ends_by_its_own_wake() {
    let mut rt = app_runtime();
    rt.update(|st, _| {
        set_room(st, vec![user(1, "do it", Some(NOW - 4_000))]);
        st.app.rooms.get_mut(&101).unwrap().live.busy = true;
    });
    settle(&mut rt, 2);
    assert!(!has_key(&rt, "primary-turn-exit-dot"), "no dot while busy");

    rt.update(|st, _| st.app.rooms.get_mut(&101).unwrap().live.busy = false);
    rt.frame(0.05);
    assert!(
        has_key(&rt, "primary-turn-exit-dot"),
        "P-083: the hand-off dot shows when busy drops before an answer"
    );
    for _ in 0..4 {
        rt.frame(0.2);
    }
    assert!(
        !has_key(&rt, "primary-turn-exit-dot"),
        "P-083: the dot must end after 450 ms with no other change"
    );
}

// ── 3. B1-08a: `poll` disarms the Running board "Delete?" (X-10) ────────────────────────────

#[test]
fn t43_x10_running_schedule_delete_disarms_after_4s() {
    let mut rt = app_runtime();
    rt.update(|st, _| {
        st.workspace_board = Some(WorkspaceBoard::Running);
        st.app.running_board = Some(RunningBoard {
            now: NOW,
            sessions: vec![],
            schedules: vec![json!({
                "id": "sched-1",
                "session": 101,
                "sessionTitle": "Nightly",
                "text": "Check build status",
                "next": NOW + 600_000
            })],
        });
    });
    settle(&mut rt, 3);
    let key = "running-sched-cancel-101-sched-1";
    rt.click(key);
    settle(&mut rt, 2);
    assert!(has_text_exact(&rt, "Delete?"), "first press arms Delete?");
    for _ in 0..5 {
        rt.frame(1.0);
    }
    assert!(
        !has_text_exact(&rt, "Delete?"),
        "X-10: an armed Delete? must end after 4 s with no other change"
    );
}

// ── 4. B2-19d: shell and command entries draw their full card (P-108, P-109) ────────────────

#[test]
fn t43_p108_shell_entry_shows_who_and_not_shown_to_pi() {
    let (mut st, _rx) = chat_state();
    set_room(
        &mut st,
        vec![ClientEntry::Shell {
            id: 61,
            command: "make check".into(),
            output: "error: failed".into(),
            status: "done".into(),
            code: Some(2),
            by: Some("u-alice".into()),
            name: Some("Alice".into()),
            context: Some(false),
            task_id: Some(5),
            truncated: Some(false),
        }],
    );
    let rt = view_runtime(st, (1280.0, 900.0));
    let meta = text_of(&rt, "primary-sh-61-meta").expect("shell meta line");
    assert!(
        meta.contains("Alice") && meta.contains("not shown to Pi"),
        "P-108: the shell meta must name who ran it and say not shown to Pi: {meta:?}"
    );
}

#[test]
fn t43_p109_command_entry_shows_slash_and_extension_name() {
    let (mut st, _rx) = chat_state();
    set_room(
        &mut st,
        vec![ClientEntry::Command {
            id: 62,
            command: "deploy prod".into(),
            output: "Deployed".into(),
            status: "done".into(),
            by: Some("u-alice".into()),
            name: Some("Deployer".into()),
            task_id: Some(6),
            truncated: Some(false),
        }],
    );
    let rt = view_runtime(st, (1280.0, 900.0));
    assert_eq!(
        text_of(&rt, "primary-sh-62-cmd").as_deref(),
        Some("/deploy prod"),
        "P-109: an extension command shows as /cmd"
    );
    assert_eq!(
        text_of(&rt, "primary-sh-62-meta").as_deref(),
        Some("Deployer · not shown to Pi"),
        "P-109: an extension command names its extension"
    );
}

// ── 5. T-11: answer actions only on the last run; jump search counts parts ──────────────────

fn words_call_words(id: u64, result_id: u64) -> [ClientEntry; 2] {
    [
        ClientEntry::Assistant {
            id,
            blocks: vec![
                ClientBlock::Text {
                    text: format!("FIRST_WORDS_{id}"),
                },
                ClientBlock::ToolCall {
                    id: format!("call-{id}"),
                    name: "bash".into(),
                    args: json!({ "command": "echo hi" }),
                    clipped: None,
                    partial: None,
                },
                ClientBlock::Text {
                    text: format!("LAST_WORDS_{id}"),
                },
            ],
            stop_reason: Some("stop".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
            at: Some(NOW),
            partial: None,
        },
        ClientEntry::ToolResult {
            id: result_id,
            call_id: format!("call-{id}"),
            name: "bash".into(),
            text: "hi".into(),
            is_error: false,
            at: None,
            details: None,
            clipped: None,
            images: None,
            partial: None,
        },
    ]
}

#[test]
fn t43_t11_answer_actions_only_under_the_last_reply_run() {
    let (mut st, _rx) = chat_state();
    set_room(&mut st, words_call_words(1, 2).into());
    let rt = view_runtime(st, (1280.0, 1400.0));
    assert!(has_text(&rt, "FIRST_WORDS_1") && has_text(&rt, "LAST_WORDS_1"));
    assert!(
        has_key(&rt, "primary-r2-act-1"),
        "the last run of the answer keeps its actions"
    );
    assert!(
        !has_key(&rt, "primary-act-1"),
        "T-11: a run that is not the last run of its answer has no answer actions"
    );
}

#[test]
fn t43_t11_jump_search_counts_transcript_parts() {
    let mut rt = app_runtime();
    rt.update(|st, _| {
        let mut entries = Vec::new();
        for n in 0..40u64 {
            entries.extend(words_call_words(n * 2 + 1, n * 2 + 2));
        }
        set_room(st, entries);
        st.transcript_limit = 1;
    });
    settle(&mut rt, 2);
    let from_end = {
        let room = rt.state.app.rooms.get(&101).unwrap();
        let parts = build_transcript_parts(room);
        let idx = parts
            .iter()
            .position(|p| match p {
                TranscriptPart::Reply { entry, .. } => entry.id() == 1,
                TranscriptPart::Segment(pp_state::TranscriptSegment::Entry(e)) => e.id() == 1,
                _ => false,
            })
            .expect("entry 1 is a part");
        parts.len() - idx
    };
    rt.state.scroll_to_entry_id = Some(1);
    settle(&mut rt, 4);
    assert!(
        rt.state.transcript_limit >= from_end,
        "T-11: the jump must open {from_end} parts, it opened {}",
        rt.state.transcript_limit
    );
    assert!(
        has_key(&rt, "primary-entry-1"),
        "T-11: the jump target must be drawn"
    );
}

// ── 6. Transcript memo keys (X-87) ──────────────────────────────────────────────────────────

const LINKED_TEXT: &str = "[via linked session session-abc] Linked session session-abc finished its run. Below is its final answer.\n<linked-session-message>\nAll tests pass.\n</linked-session-message>";

fn linked_state() -> DesktopState {
    let (mut st, _rx) = chat_state();
    let mut entry = user(42, LINKED_TEXT, None);
    if let ClientEntry::User { from, .. } = &mut entry {
        *from = Some("Owner".into());
    }
    set_room(&mut st, vec![entry]);
    st.app.sessions.retain(|s| s.id != 7);
    st
}

#[test]
fn t43_x87_linked_card_redraws_when_linked_peers_change() {
    let mut rt = view_runtime(linked_state(), (1280.0, 900.0));
    assert!(has_text_exact(&rt, "Linked session"));
    rt.update(|st, _| {
        st.app.sessions.push(SessionListItem {
            id: 7,
            title: Some("Fix tests".into()),
            cwd: "/w".into(),
            ..SessionListItem::default()
        });
    });
    settle(&mut rt, 2);
    rt.update(|st, _| {
        st.app
            .rooms
            .get_mut(&101)
            .unwrap()
            .linked_peers
            .insert("session-abc".into(), 7);
    });
    settle(&mut rt, 2);
    assert!(
        has_text_exact(&rt, "Fix tests"),
        "X-87: a new linked peer must redraw the card with its session title"
    );
    assert!(has_key(&rt, "primary-agent-42-0-open"));
}

#[test]
fn t43_x87_linked_card_redraws_when_session_title_or_visibility_changes() {
    let mut st = linked_state();
    st.app
        .rooms
        .get_mut(&101)
        .unwrap()
        .linked_peers
        .insert("session-abc".into(), 7);
    st.app.sessions.push(SessionListItem {
        id: 7,
        title: Some("Old title".into()),
        cwd: "/w".into(),
        ..SessionListItem::default()
    });
    let mut rt = view_runtime(st, (1280.0, 900.0));
    assert!(has_text_exact(&rt, "Old title"));
    rt.update(|st, _| {
        let sess = st.app.sessions.iter_mut().find(|s| s.id == 7).unwrap();
        sess.title = Some("New title".into());
    });
    settle(&mut rt, 2);
    assert!(
        has_text_exact(&rt, "New title"),
        "X-87: a renamed linked session must redraw the card title"
    );
    rt.update(|st, _| st.app.sessions.retain(|s| s.id != 7));
    settle(&mut rt, 2);
    assert!(
        has_text_exact(&rt, "Linked session") && !has_key(&rt, "primary-agent-42-0-open"),
        "X-87: a linked session that is no longer visible must lose its title and Open"
    );
}

#[test]
fn t43_x87_failed_entry_image_redraws_without_a_revision_bump() {
    let (mut st, _rx) = chat_state();
    let mut entry = user(77, "look at this", None);
    if let ClientEntry::User { images, .. } = &mut entry {
        *images = 1;
    }
    set_room(&mut st, vec![entry]);
    let mut rt = view_runtime(st, (1280.0, 900.0));
    assert!(has_key(&rt, "primary-eimg-ph-77-0"), "placeholder first");
    rt.update(|st, _| {
        st.image_fetch_failed.insert("entry:101:77:0".into());
    });
    settle(&mut rt, 2);
    assert!(
        has_key(&rt, "primary-eimg-err-77-0"),
        "X-87: a failed image fetch must redraw the row (image_fetch_failed in the memo key)"
    );
}

#[test]
fn t43_x87_file_image_key_counts_when_the_entry_also_has_images() {
    let (mut st, _rx) = chat_state();
    let body = "See the shot\n\nAttached files (saved on the server):\n\
         - /srv/up/shot.png (shot.png, image/png, 4096 bytes)";
    let mut entry = user(78, body, None);
    if let ClientEntry::User { images, .. } = &mut entry {
        *images = 1;
    }
    set_room(&mut st, vec![entry]);
    let mut rt = view_runtime(st, (1280.0, 900.0));
    assert!(has_key(&rt, "primary-eimg-ph-78-0"), "placeholder first");
    rt.update(|st, _| {
        st.image_fetch_failed.insert("file:101:/srv/up/shot.png".into());
    });
    settle(&mut rt, 2);
    assert!(
        has_key(&rt, "primary-eimg-err-78-0"),
        "X-87: a `file:` image key must be in the memo key also when `images > 0`"
    );
}

// ── 7. B2-26c: "Marked N read." shows a working Undo (P-005) ───────────────────────────────

fn mark_read_state() -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.sidebar_tab = SidebarTab::Priority;
    st.app.server_meta.extra.insert("collab".into(), json!(2));
    st.app.user.id = "me".into();
    st.app.notices.clear();
    let s105 = st.app.sessions.iter_mut().find(|s| s.id == 105).expect("105");
    s105.chat_at = Some(s105.updated_at + 10_000);
    s105.chat_by = Some("other".into());
    st
}

#[test]
fn t43_p005_mark_all_read_notice_has_working_undo() {
    let mut rt = view_runtime(mark_read_state(), (1280.0, 800.0));
    let before = rt.state.app.ready_to_read_count();
    assert!(before > 0);
    rt.click("sec-ready-mark-all-read");
    settle(&mut rt, 3);
    assert_eq!(rt.state.app.ready_to_read_count(), 0);
    assert!(has_text(&rt, "Marked "), "the Marked N read. toast shows");
    assert!(
        has_key(&rt, "notice-undo-mark-read"),
        "P-005: the Marked N read. toast must show Undo"
    );
    rt.click("notice-undo-mark-read");
    settle(&mut rt, 3);
    assert_eq!(
        rt.state.app.ready_to_read_count(),
        before,
        "P-005: Undo puts the read marks back"
    );
    assert!(!crate::ui::sidebar::has_undo_mark_read(&rt.state));
    assert!(!has_text(&rt, "Marked "), "Undo closes the toast");
}

#[test]
fn t43_p005_dismissing_mark_read_notice_drops_its_undo() {
    let mut rt = view_runtime(mark_read_state(), (1280.0, 800.0));
    rt.click("sec-ready-mark-all-read");
    settle(&mut rt, 3);
    assert!(crate::ui::sidebar::has_undo_mark_read(&rt.state));
    let id = rt
        .state
        .app
        .notices
        .iter()
        .find(|n| n.message.starts_with("Marked "))
        .expect("Marked N read. notice")
        .id;
    rt.click(&format!("notice-dismiss-{id}"));
    settle(&mut rt, 2);
    assert!(
        !crate::ui::sidebar::has_undo_mark_read(&rt.state),
        "P-005: a dismissed notice must drop its Undo snapshot"
    );
}

// ── 8. T-04: a server notice with a link shows its button (ST-22) ──────────────────────────

#[test]
fn t43_st22_server_notice_link_shows_open_chat() {
    let (mut st, _rx) = chat_state();
    st.app.notices.clear();
    let target = st
        .app
        .sessions
        .iter()
        .map(|s| s.id)
        .find(|id| *id != 101)
        .expect("another demo session");
    let notice: NoticeEvent = serde_json::from_value(json!({
        "level": "info",
        "message": "Ada mentioned you in “Release”: ship it",
        "link": { "conversationId": target, "sheet": "chat" }
    }))
    .expect("notice decodes");
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Notice(notice)));
    let mut rt = view_runtime(st, (1280.0, 800.0));
    let id = rt
        .state
        .app
        .notices
        .iter()
        .find(|n| n.message.starts_with("Ada mentioned you"))
        .expect("server notice")
        .id;
    let key = format!("notice-link-{id}");
    assert!(has_key(&rt, &key), "ST-22: the notice must show Open chat");
    assert!(has_text_exact(&rt, "Open chat"));
    rt.click(&key);
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.active_session, Some(target));
    assert_eq!(rt.state.app.inspector, InspectorTab::People);
}

// ── 9. B1-18a: a message a person typed is never a card (X-91) ─────────────────────────────

#[test]
fn t43_x91_authored_via_text_is_a_person_message() {
    let (mut st, _rx) = chat_state();
    set_room(&mut st, vec![user(43, "[via PiP] hello from me", None)]);
    let mut rt = view_runtime(st, (1280.0, 900.0));
    assert!(has_key(&rt, "primary-agent-43"), "no author: an agent card");
    rt.update(|st, _| {
        st.app
            .rooms
            .get_mut(&101)
            .unwrap()
            .authors
            .insert("43".into(), "u-jordan".into());
    });
    settle(&mut rt, 2);
    assert!(
        !has_key(&rt, "primary-agent-43"),
        "X-91: a message the room's authors list as typed by a person is not a card"
    );
    assert!(
        has_key(&rt, "primary-user-43"),
        "X-91: the message draws as a person's message"
    );
}

// ── 10. T-19: the inspector X closes through the common close path ─────────────────────────

#[test]
fn t43_t19_inspector_close_button_ends_pip_subscription() {
    let (mut st, mut rx) = chat_state();
    st.app.inspector = InspectorTab::Pip;
    let mut rt = view_runtime(st, (1440.0, 900.0));
    drain(&mut rx);
    rt.click("insp-close");
    settle(&mut rt, 2);
    assert_eq!(rt.state.app.inspector, InspectorTab::None);
    assert!(
        drain(&mut rx)
            .iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(false)))),
        "T-19: closing with X must end the PiP subscription"
    );
}
