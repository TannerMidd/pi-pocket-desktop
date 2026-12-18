use std::sync::Arc;

use pp_protocol::types::{AgyStepsResponse, ServerEvent};
use pp_state::InspectorTab;
use tokio::sync::mpsc as tokio_mpsc;

use super::*;

#[test]
fn full_entry_markdown_extracts_full_text_blocks() {
    let long_text = "x".repeat(5000);
    let entry = ClientEntry::Assistant {
        id: 1,
        blocks: vec![
            ClientBlock::Thinking {
                text: "secret thought".into(),
                redacted: None,
                partial: None,
            },
            ClientBlock::Text {
                text: long_text.clone(),
            },
            ClientBlock::Text {
                text: "second paragraph".into(),
            },
        ],
        stop_reason: None,
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: None,
    };
    assert_eq!(
        full_entry_markdown(&entry),
        format!("{long_text}\n\nsecond paragraph")
    );
}

#[test]
fn slash_commands_open_expected_overlays_and_boards() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(42);
    st.app.rooms.insert(42, RoomState::default());

    assert!(st.execute_slash_command("/find needle"));
    assert_eq!(st.overlay, Some(Overlay::Find));
    assert_eq!(st.find_query, "needle");

    assert!(st.execute_slash_command("/invite editor"));
    assert_eq!(st.overlay, Some(Overlay::Invite));
    assert_eq!(st.invite_role, "editor");

    assert!(st.execute_slash_command("/people"));
    assert_eq!(st.overlay, Some(Overlay::People));

    assert!(st.execute_slash_command("/subagents"));
    assert_eq!(st.workspace_board, Some(WorkspaceBoard::Subagents));

    assert!(st.execute_slash_command("/running"));
    assert_eq!(st.workspace_board, Some(WorkspaceBoard::Running));

    assert!(st.execute_slash_command("/updates"));
    assert_eq!(st.overlay, Some(Overlay::Updates));

    assert!(st.execute_slash_command("/cleanup"));
    assert_eq!(st.overlay, Some(Overlay::SessionCleanup));

    assert!(st.execute_slash_command("/trust"));
    assert_eq!(st.overlay, Some(Overlay::Trust));

    assert!(st.execute_slash_command("/tags backend"));
    assert_eq!(st.app.tag_filter, vec!["backend"]);
    assert!(st.execute_slash_command("/tags backend"));
    assert!(st.app.tag_filter.is_empty());

    assert!(st.execute_slash_command("/export"));
    assert!(st.execute_slash_command("/approve"));
    assert!(st.execute_slash_command("/think high"));
    assert!(st.execute_slash_command("/shell ls"));
    assert!(st.execute_slash_command("/turns take"));
    assert!(st.execute_slash_command("/abort"));
    assert!(st.execute_slash_command("/archive"));
    assert!(st.execute_slash_command("/goal cargo test"));
    assert!(st.execute_slash_command("/watch 123"));

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::ExportMarkdown { id: 42 })));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::ListUsers)));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadSubagentsBoard)));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadRunningBoard)));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadUpdatesStatus)));
}

#[test]
fn open_subagent_auto_unhides_and_dismisses_failure() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.subagents_board.push(pp_protocol::SubagentBoardEntry {
        id: 77,
        conversation_id: 77,
        name: "worker".into(),
        failed: Some(true),
        dealt: false,
        hidden: true,
        answered_at: Some(9999),
        ..Default::default()
    });

    st.open_subagent(77);
    assert_eq!(st.app.active_session, Some(77));

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::SetSubagentHidden {
            conv_id: 77,
            hidden: false,
            at: None
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::DismissSubagent {
            conv_id: 77,
            at: 9999
        }
    )));
}

#[test]
fn mark_seen_dedupes_and_browser_frame_caches_image() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.init_image_cache(Arc::new(|| {}));
    st.app.sessions.push(pp_protocol::SessionListItem {
        id: 10,
        updated_at: 5000,
        ..Default::default()
    });
    st.maybe_mark_seen(10);
    st.maybe_mark_seen(10);

    let mut seen_count = 0;
    while let Ok(c) = rx.try_recv() {
        if matches!(c, BackendCommand::MarkSeen { .. }) {
            seen_count += 1;
        }
    }
    assert_eq!(seen_count, 1);

    st.apply_backend_event(BackendEvent::BrowserFrame {
        conv_id: 10,
        seq: 3,
        width: 1280,
        height: 720,
        jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
    });
    assert_eq!(st.browser_frame_meta.get(&10), Some(&(3, 1280, 720)));
    assert!(st.decoded_images.contains_key("browser:10"));
    assert_eq!(st.browser_frame_rev, 1);
}

#[test]
fn prefetch_visible_entry_images_caps_window_and_indices_and_skips_demo() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    let mut room = RoomState::default();
    room.header.id = 55;
    // 15 entries total; entry 1 is outside the latest 12 window, entry 14 has 6 images (capped to 4),
    // entry 15 is a ToolResult with 2 images.
    for id in 1..=13u64 {
        room.entries.insert(
            id,
            ClientEntry::User {
                id,
                text: format!("msg {id}"),
                images: if id == 1 { 2 } else { 0 },
                from: None,
                files: None,
                at: None,
                presentation: None,
            },
        );
        room.order.push(id);
    }
    room.entries.insert(
        14,
        ClientEntry::User {
            id: 14,
            text: "with 6 images".into(),
            images: 6,
            from: None,
            files: None,
            at: None,
            presentation: None,
        },
    );
    room.order.push(14);
    room.entries.insert(
        15,
        ClientEntry::ToolResult {
            id: 15,
            call_id: "c1".into(),
            name: "screenshot".into(),
            text: "ok".into(),
            is_error: false,
            at: None,
            details: None,
            clipped: None,
            images: Some(2),
            partial: None,
        },
    );
    room.order.push(15);
    st.app.rooms.insert(55, room);

    st.prefetch_visible_entry_images(55);
    // Calling twice should not duplicate requests
    st.prefetch_visible_entry_images(55);

    let mut fetched: Vec<(u64, usize)> = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::FetchEntryImage {
            conv_id: 55,
            entry_id,
            index,
        } = cmd
        {
            fetched.push((entry_id, index));
        }
    }
    fetched.sort_unstable();
    assert_eq!(
        fetched,
        vec![(14, 0), (14, 1), (14, 2), (14, 3), (15, 0), (15, 1)]
    );

    // Demo mode must never trigger fetches
    let (tx_demo, mut rx_demo) = tokio_mpsc::unbounded_channel();
    let mut st_demo = DesktopState::new_with_demo(Some(tx_demo), None, true);
    st_demo.app.rooms.insert(55, st.app.rooms.get(&55).unwrap().clone());
    st_demo.prefetch_visible_entry_images(55);
    assert!(rx_demo.try_recv().is_err());
}

#[test]
fn extension_matching_handles_pocket_prefixed_names_and_triggers_on_hello() {
    let exts = vec![
        "pocket-antigravity".to_string(),
        "pocket-ask-someone".to_string(),
    ];
    assert!(has_extension_named(&exts, "antigravity"));
    assert!(has_extension_named(&exts, "ask-someone"));
    assert!(!has_extension_named(&exts, "other"));
    assert!(has_extension_named(&["antigravity.ts".into()], "antigravity"));
    assert!(has_extension_named(&["my-antigravity".into()], "antigravity"));

    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(1624775);

    let hello = pp_protocol::types::HelloPayload {
        connection: "conn-1".into(),
        user: pp_protocol::types::UserInfo::default(),
        users: Vec::new(),
        models: Vec::new(),
        guard: pp_protocol::types::GuardStatus::default(),
        server: pp_protocol::types::ServerMeta {
            extensions: exts,
            ..Default::default()
        },
        folder_favorites: Vec::new(),
        themes: Vec::new(),
    };
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Hello(Box::new(hello))));

    let mut cmds = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        cmds.push(cmd);
    }
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadAgyRuns { conv_id: 1624775 }))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadAskSomeone { conv_id: 1624775 }))
    );
}

#[test]
fn agy_steps_incremental_merge_and_polling_lifecycle() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.agy_run_viewer = Some(AgyRunViewerState {
        conv_id: 99,
        run_id: "000202".into(),
        steps: None,
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    });

    st.open_overlay(Overlay::AgyRunView);
    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::StartAgyPolling { conv_id: 99, run_id } if run_id == "000202"
    )));

    // Fresh initial payload
    st.apply_backend_event(BackendEvent::AgyStepsLoaded {
        conv_id: 99,
        run_id: "000202".into(),
        steps: AgyStepsResponse {
            r#gen: "g1".into(),
            rev: 2,
            fresh: true,
            brief: Some("Build feature".into()),
            steps: vec![
                serde_json::json!({"key": "t1", "seq": 1, "kind": "tool", "name": "run_command", "state": "ACTIVE"}),
            ],
            ..Default::default()
        },
    });
    // Incremental update modifies t1 and appends t2
    st.apply_backend_event(BackendEvent::AgyStepsLoaded {
        conv_id: 99,
        run_id: "000202".into(),
        steps: AgyStepsResponse {
            r#gen: "g1".into(),
            rev: 4,
            fresh: false,
            steps: vec![
                serde_json::json!({"key": "t1", "seq": 1, "kind": "tool", "name": "run_command", "state": "DONE", "exit": 0}),
                serde_json::json!({"key": "txt2", "seq": 2, "kind": "text", "text": "All good!"}),
            ],
            ..Default::default()
        },
    });
    let viewer = st.agy_run_viewer.as_ref().unwrap();
    let steps_resp = viewer.steps.as_ref().unwrap();
    assert_eq!(steps_resp.rev, 4);
    assert_eq!(steps_resp.brief.as_deref(), Some("Build feature"));
    assert_eq!(steps_resp.steps.len(), 2);
    assert_eq!(steps_resp.steps[0]["state"], "DONE");
    assert_eq!(steps_resp.steps[1]["text"], "All good!");

    // Switching away stops polling
    st.open_overlay(Overlay::AgyRuns);
    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::StopAgyPolling)));
}

#[test]
fn open_design_studio_widens_inspector_loads_data_and_handles_slash_and_sse() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.init_image_cache(Arc::new(|| {}));
    let mut room = RoomState::default();
    room.header.id = 88;
    room.artifacts.push(pp_protocol::types::SessionArtifact {
        id: "landing-hero".into(),
        title: "Landing Hero".into(),
        r#type: "html".into(),
        versions: 2,
        size: 4096,
        updated_at: 2_000,
        ..Default::default()
    });
    st.app.active_session = Some(88);
    st.app.rooms.insert(88, room);

    // Slash command `/design-open landing-hero`
    assert!(st.execute_slash_command("/design-open landing-hero"));
    assert_eq!(st.app.inspector, InspectorTab::Design);
    assert!(st.inspector_pane.width() >= 620.0);
    assert_eq!(st.design.selected_artifact.as_deref(), Some("landing-hero"));
    assert_eq!(st.design.selected_version, Some(2));
    assert!(st.design.preview_loading);

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadDesignArtifacts { conv_id: 88 })));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadDesignSystem { conv_id: 88 })));
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::LoadDesignDetail { conv_id: 88, artifact_id } if artifact_id == "landing-hero"
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::RenderDesignPreview { conv_id: 88, artifact_id, version: Some(2), viewport }
            if artifact_id == "landing-hero" && viewport == "desktop"
    )));

    // Preview ready caches image and clears loading
    st.apply_backend_event(BackendEvent::DesignPreviewReady {
        conv_id: 88,
        artifact_id: "landing-hero".into(),
        version: 2,
        viewport: "desktop".into(),
        key: "design:88:landing-hero:2:desktop".into(),
        bytes: vec![0x89, 0x50, 0x4E, 0x47],
    });
    assert!(!st.design.preview_loading);
    assert_eq!(
        st.design.preview_key.as_deref(),
        Some("design:88:landing-hero:2:desktop")
    );
    assert!(st.decoded_images.contains_key("design:88:landing-hero:2:desktop"));

    // SSE ext event `comments` auto-refreshes detail when Design Studio is open
    st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtEvent(
        pp_protocol::types::ExtSseEvent {
            module: "design".into(),
            event: "comments".into(),
            data: serde_json::json!({ "conversation": 88, "artifact": "landing-hero" }),
        },
    )));
    let mut sse_cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        sse_cmds.push(c);
    }
    assert!(sse_cmds.iter().any(|c| matches!(
        c,
        BackendCommand::LoadDesignDetail { conv_id: 88, artifact_id } if artifact_id == "landing-hero"
    )));

    // `/design-open system` switches directly to the System tab
    assert!(st.execute_slash_command("/design-open system"));
    assert_eq!(st.design.tab, DesignTab::System);

    // `run_named_action("design")` toggles Design Studio closed when already open
    st.run_named_action("design");
    assert_eq!(st.app.inspector, InspectorTab::None);
}

#[test]
fn select_session_skips_room_extensions_for_subagents_and_pip_and_loads_ordinary() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.server_meta.extensions = vec![
        "pocket-antigravity".into(),
        "pocket-ask-someone".into(),
    ];
    // Catalogue contains only ordinary session 10.
    st.app.sessions.push(pp_protocol::SessionListItem {
        id: 10,
        title: Some("Main work".into()),
        ..Default::default()
    });
    // Subagent known from board (header not yet loaded).
    st.app.subagents_board.push(pp_protocol::SubagentBoardEntry {
        id: 99,
        conversation_id: 99,
        name: "review-agent".into(),
        ..Default::default()
    });
    // Subagent with loaded header.
    let mut sub_room = RoomState::default();
    sub_room.header.id = 98;
    sub_room.header.kind = "subagent".into();
    sub_room.header.parent = Some(pp_protocol::types::ParentRef {
        id: 10,
        title: "Main work".into(),
    });
    st.app.rooms.insert(98, sub_room);
    // PiP board room.
    let mut pip_room = RoomState::default();
    pip_room.header.id = 97;
    pip_room.header.kind = "session".into();
    pip_room.header.pip = Some(true);
    st.app.rooms.insert(97, pip_room);

    for non_session in [99u64, 98, 97, 96] {
        st.select_session(non_session);
        let mut cmds = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::LoadAgyRuns { .. } | BackendCommand::LoadAskSomeone { .. }
            )),
            "non-ordinary conversation {non_session} must not trigger LoadAgyRuns/LoadAskSomeone"
        );
    }

    // Ordinary session 10 must load both room extensions.
    st.select_session(10);
    let mut cmds = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        cmds.push(cmd);
    }
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadAgyRuns { conv_id: 10 }))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadAskSomeone { conv_id: 10 }))
    );
}

#[test]
fn quiet_failure_events_update_feature_state_without_pushing_notices() {
    let mut st = DesktopState::new_with_demo(None, None, false);
    st.image_requests_inflight.insert("entry:42:1:0".into());
    st.find_loading_history = true;

    st.apply_backend_event(BackendEvent::BrowserLoadFailed {
        conv_id: 42,
        error: "The browser is off.".into(),
    });
    st.apply_backend_event(BackendEvent::AskSomeoneFailed {
        conv_id: 42,
        error: "No such source conversation.".into(),
    });
    st.apply_backend_event(BackendEvent::AgyRunsStatus {
        conv_id: 42,
        eligible: false,
        runs: Vec::new(),
        error: None,
    });
    st.apply_backend_event(BackendEvent::ImageFetchFailed {
        key: "entry:42:1:0".into(),
    });
    st.apply_backend_event(BackendEvent::ContextPageFailed { conv_id: 42 });

    assert!(
        st.app.notices.is_empty(),
        "quiet per-feature failure events must never push global notices"
    );
    let room = st.app.rooms.get(&42).expect("room 42 created");
    assert_eq!(room.browser_error.as_deref(), Some("The browser is off."));
    assert_eq!(
        room.ask_someone_error.as_deref(),
        Some("No such source conversation.")
    );
    assert_eq!(room.agy_eligible, Some(false));
    assert!(!st.image_requests_inflight.contains("entry:42:1:0"));
    assert!(!st.find_loading_history);

    // Subsequent successful browser load clears inline browser_error
    st.apply_backend_event(BackendEvent::Server(ServerEvent::BrowserStateLoaded {
        conversation_id: 42,
        state: pp_protocol::types::BrowserState {
            available: true,
            open: true,
            ..Default::default()
        },
    }));
    assert_eq!(st.app.rooms.get(&42).unwrap().browser_error, None);
}

/// ST-17: clicking the session that is already open does not switch again.
#[test]
fn t01_st17_select_open_session_twice_switches_once() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.connection_id = Some("conn-1".into());
    st.app.active_session = Some(1);
    st.open_workspace_board(WorkspaceBoard::Running);

    st.select_session(2);
    st.open_workspace_board(WorkspaceBoard::Running);
    st.select_session(2);

    let mut switches = 0;
    while let Ok(cmd) = rx.try_recv() {
        if matches!(cmd, BackendCommand::App(AppAction::SwitchSession(_))) {
            switches += 1;
        }
    }
    assert_eq!(
        switches, 1,
        "one SwitchSession for two clicks on the same session"
    );
    assert_eq!(st.app.active_session, Some(2));
    assert_eq!(st.workspace_board, None, "the click still closes the board");
}

/// TR-09 (+ST-15): a `switched` answer for another session keeps the session on screen and its
/// draft in the composer.
#[test]
fn t01_tr09_switched_echo_keeps_session_and_draft() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.connection_id = Some("conn-1".into());
    st.select_session(1);
    st.composer_edit.replace_text("draft A");

    st.apply_backend_event(BackendEvent::Server(ServerEvent::Switched(
        pp_protocol::types::SwitchedEvent {
            seq: 5,
            conversation_id: Some(9),
        },
    )));

    assert_eq!(st.app.active_session, Some(1));
    assert_eq!(st.composer_edit.text, "draft A");
    assert_eq!(st.app.switch_seq, 5);
}

fn t07_user(id: u64) -> ClientEntry {
    ClientEntry::User {
        id,
        text: format!("row {id}"),
        images: 0,
        from: None,
        files: None,
        at: None,
        presentation: None,
    }
}

/// Active room 42: the whole order `1..=200`, entries of the newest 80 rows (`121..=200`).
fn t07_paged_state() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    let mut room = RoomState::default();
    room.header.id = 42;
    room.order = (1..=200).collect();
    for id in 121..=200 {
        room.entries.insert(id, t07_user(id));
    }
    st.app.rooms.insert(42, room);
    st.app.active_session = Some(42);
    (st, rx)
}

fn t07_context_requests(
    rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
) -> Vec<(u64, u64, Option<u32>)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::LoadEarlierContext { id, before, rows } = cmd {
            out.push((id, before, rows));
        }
    }
    out
}

#[test]
fn t07_st02_open_find_anchors_at_first_loaded_row() {
    let (mut st, mut rx) = t07_paged_state();
    st.open_find("");
    assert_eq!(t07_context_requests(&mut rx), vec![(42, 121, Some(200))]);
    assert!(st.find_loading_history);

    // With every row loaded there is nothing earlier to ask for.
    let (mut st, mut rx) = t07_paged_state();
    let room = st.app.rooms.get_mut(&42).expect("room 42");
    for id in 1..=120 {
        room.entries.insert(id, t07_user(id));
    }
    st.open_find("");
    assert!(t07_context_requests(&mut rx).is_empty());
    assert!(!st.find_loading_history);
}

#[test]
fn t07_st02_context_page_joins_without_changing_the_order() {
    let (mut st, _rx) = t07_paged_state();
    let mut entries: Vec<ClientEntry> = (61..=120).map(t07_user).collect();
    entries.push(t07_user(5000));
    st.apply_backend_event(BackendEvent::ContextPageLoaded {
        conv_id: 42,
        before: 121,
        entries,
    });
    let room = st.app.rooms.get(&42).expect("room 42");
    assert_eq!(room.order, (1..=200).collect::<Vec<_>>());
    assert!(!room.entries.contains_key(&5000), "an id outside the order must not join");
    assert_eq!(pp_state::loaded_from(room), 60);
    assert_eq!(pp_state::earlier_anchor(room), Some(61));
}

#[test]
fn t07_st02_context_page_with_old_anchor_changes_nothing() {
    let (mut st, _rx) = t07_paged_state();
    st.find_loading_history = true;
    let before_rev = st.app.rooms[&42].entries_rev;
    st.apply_backend_event(BackendEvent::ContextPageLoaded {
        conv_id: 42,
        before: 150,
        entries: (100..=149).map(t07_user).collect(),
    });
    let room = st.app.rooms.get(&42).expect("room 42");
    assert_eq!(room.entries.len(), 80);
    assert_eq!(room.order, (1..=200).collect::<Vec<_>>());
    assert_eq!(room.entries_rev, before_rev);
    assert_eq!(pp_state::loaded_from(room), 120);
    assert!(
        !st.find_loading_history,
        "a stale page still ends the Find load"
    );
}

#[test]
fn t03_sec01_saved_access_mode_is_not_restored_or_saved() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    assert_eq!(st.access_mode, "local");
    st.hydrate_from_prefs(pp_state::LocalPrefs {
        access_mode: Some("lan".into()),
        ..Default::default()
    });
    assert_eq!(
        st.access_mode, "local",
        "an earlier remote choice must not come back at launch"
    );

    st.request_access_mode_switch("cloudflare", false);
    assert_eq!(
        st.access_mode, "cloudflare",
        "the panel still switches the running server"
    );
    assert!(st.access_switching);
}
