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
    st.app.user.role = "owner".into();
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
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::ExportMarkdown { id: 42 }))
    );
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::ListUsers)));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadSubagentsBoard))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadRunningBoard))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadUpdatesStatus))
    );
}

#[test]
fn open_subagent_auto_unhides_and_dismisses_failure() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app
        .subagents_board
        .push(pp_protocol::SubagentBoardEntry {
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
    st_demo
        .app
        .rooms
        .insert(55, st.app.rooms.get(&55).unwrap().clone());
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
    assert!(has_extension_named(
        &["antigravity.ts".into()],
        "antigravity"
    ));
    assert!(has_extension_named(
        &["my-antigravity".into()],
        "antigravity"
    ));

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
        workspaces: None,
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
    st.agy_run_viewer = Some(Box::new(AgyRunViewerState {
        conv_id: 99,
        run_id: "000202".into(),
        steps: None,
        raw_mode: false,
        raw_output: None,
        steer_draft: String::new(),
    }));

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
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::StopAgyPolling))
    );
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

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadDesignArtifacts { conv_id: 88 }))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadDesignSystem { conv_id: 88, .. }))
    );
    assert!(cmds.iter().any(|c| matches!(
        c,
        BackendCommand::LoadDesignDetail { conv_id: 88, artifact_id } if artifact_id == "landing-hero"
    )));
    assert!(cmds.iter().any(|c| matches!(c, BackendCommand::LoadDesignSource { conv_id: 88, artifact_id, version: 2 } if artifact_id == "landing-hero")));
    st.swap_design_viewport();
    st.select_design_slide(2);
    st.open_design_compare(1, 2);
    st.swap_design_compare();
    st.close_design_compare();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::ExportDesign { .. }))
    );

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
    st.app.server_meta.extensions = vec!["pocket-antigravity".into(), "pocket-ask-someone".into()];
    // Catalogue contains only ordinary session 10.
    st.app.sessions.push(pp_protocol::SessionListItem {
        id: 10,
        title: Some("Main work".into()),
        ..Default::default()
    });
    // Subagent known from board (header not yet loaded).
    st.app
        .subagents_board
        .push(pp_protocol::SubagentBoardEntry {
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
    assert!(
        !room.entries.contains_key(&5000),
        "an id outside the order must not join"
    );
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

// ── B1-07a: send safety (P-121, P-128, P-129) ────────────────────────────────

/// A connected state with session `id` on screen, and the receiver of its commands.
fn b107a_connected(
    id: ConversationId,
) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.connection = pp_state::ConnectionStatus::Connected {
        url: "http://127.0.0.1:1".into(),
    };
    st.app.connection_id = Some("conn-1".into());
    st.select_session(id);
    (st, rx)
}

/// The sends in `rx`: `(session, text, attachment paths, request id)`. A send is the composer's
/// `SubmitWithAttachments` or a plain `Submit`.
fn b107a_sends(
    rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
) -> Vec<(ConversationId, String, Vec<String>, Option<String>)> {
    let mut sends = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            BackendCommand::App(AppAction::Submit { id, text, .. }) => {
                sends.push((id, text, Vec::new(), None));
            }
            BackendCommand::SubmitWithAttachments {
                id,
                text,
                attachments,
                request_id,
                ..
            } => sends.push((
                id,
                text,
                attachments.into_iter().map(|a| a.path).collect(),
                Some(request_id),
            )),
            _ => {}
        }
    }
    sends
}

fn b107a_upload_done(st: &mut DesktopState, conv_id: ConversationId, local_id: u64, path: &str) {
    st.apply_backend_event(BackendEvent::AttachmentUploaded {
        conv_id,
        local_id,
        result: Ok(pp_protocol::UploadedAttachment {
            path: path.into(),
            name: "a.txt".into(),
            mime: "text/plain".into(),
            size: 3,
        }),
        preview_bytes: None,
    });
}

/// P-121: a send that the server refuses gives the text back to the composer, with a notice.
#[test]
fn b107a_p121_failed_send_gives_text_back() {
    let (mut st, mut rx) = b107a_connected(1);
    st.composer_edit.replace_text("hello");
    st.submit_composer();
    assert_eq!(
        st.composer_edit.text, "",
        "the box clears at once, as on the web"
    );

    let sends = b107a_sends(&mut rx);
    assert_eq!(sends.len(), 1);
    let request_id = sends[0]
        .3
        .clone()
        .expect("the composer send has a request id");
    let notices_before = st.app.notices.len();

    st.apply_backend_event(BackendEvent::SubmitFailed {
        conv_id: 1,
        request_id: request_id.clone(),
        error: "HTTP 500: boom".into(),
    });

    assert_eq!(st.composer_edit.text, "hello");
    assert_eq!(st.app.active_draft(), "hello", "the draft keeps it too");
    assert_eq!(st.app.notices.len(), notices_before + 1);
    let notice = st.app.notices.last().unwrap();
    assert_eq!(notice.level, "error");
    assert!(
        notice.message.contains("Message not sent"),
        "{}",
        notice.message
    );
    assert!(notice.message.contains("boom"), "{}", notice.message);
    assert!(!st.is_sending(1));

    // The same message sent again keeps its request id: a first send that did go is not posted twice.
    st.submit_composer();
    let again = b107a_sends(&mut rx);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].3.as_deref(), Some(request_id.as_str()));
    st.apply_backend_event(BackendEvent::SubmitAccepted {
        conv_id: 1,
        request_id,
    });
    assert!(!st.is_sending(1));
    assert!(st.retry_requests.is_empty());
}

/// P-121: text typed while the send was on its way stays, below the text that comes back.
#[test]
fn b107a_p121_failed_send_keeps_text_typed_since() {
    let (mut st, mut rx) = b107a_connected(1);
    st.composer_edit.replace_text("hello");
    st.submit_composer();
    let request_id = b107a_sends(&mut rx)[0].3.clone().unwrap();

    st.composer_edit.replace_text("second thought");
    st.composer_edit.set_selection(6, 6);
    st.save_current_draft();
    st.apply_backend_event(BackendEvent::SubmitFailed {
        conv_id: 1,
        request_id,
        error: "offline".into(),
    });

    assert_eq!(st.composer_edit.text, "hello\n\nsecond thought");
    assert_eq!(
        (st.composer_edit.anchor, st.composer_edit.focus),
        (13, 13),
        "the caret stays in the new text"
    );
    assert_eq!(st.app.active_draft(), "hello\n\nsecond thought");
}

/// P-121: a failure for a session that is not on screen goes back to that session's draft,
/// with its quote and its attachments.
#[test]
fn b107a_p121_failed_send_of_other_session_goes_to_its_draft() {
    let (mut st, mut rx) = b107a_connected(1);
    st.enqueue_attachment_upload(1, std::path::PathBuf::from("/nonexistent/a.txt"));
    b107a_upload_done(&mut st, 1, 1, "uploads/1/a.txt");
    st.app.set_quoted_entry(1, Some((7, "quoted line".into())));
    st.composer_edit.replace_text("hello");
    st.submit_composer();
    let sends = b107a_sends(&mut rx);
    assert_eq!(sends[0].1, "> quoted line\n\nhello");
    assert_eq!(sends[0].2, vec!["uploads/1/a.txt".to_string()]);
    assert!(
        st.pending_attachments.is_empty(),
        "the sent file leaves the box"
    );
    let request_id = sends[0].3.clone().unwrap();

    st.select_session(2);
    st.apply_backend_event(BackendEvent::SubmitFailed {
        conv_id: 1,
        request_id,
        error: "HTTP 502".into(),
    });
    assert_eq!(st.composer_edit.text, "", "session 2's box is not touched");
    assert!(st.pending_attachments.is_empty());
    assert!(
        st.app.quoted_entry_of(2).is_none(),
        "session 2 must not receive session 1's quote"
    );
    assert_eq!(st.app.drafts.get(&1).map(String::as_str), Some("hello"));
    assert_eq!(
        st.app.quoted_entry_of(1),
        Some(&(7, "quoted line".to_string())),
        "session 1 gets its quote back"
    );

    st.select_session(1);
    assert_eq!(st.composer_edit.text, "hello");
    assert_eq!(
        st.app.active_quoted_entry(),
        Some(&(7, "quoted line".to_string()))
    );
    assert_eq!(
        st.pending_attachments.len(),
        1,
        "the file is back in session 1"
    );
    assert!(st.pending_attachments[0].uploaded.is_some());
}

/// P-128: an upload belongs to its session: session B shows none of A's files, and a send in
/// B takes none of them.
#[test]
fn b107a_p128_attachments_stay_with_their_session() {
    let (mut st, mut rx) = b107a_connected(1);
    st.enqueue_attachment_upload(1, std::path::PathBuf::from("/nonexistent/a.txt"));
    b107a_upload_done(&mut st, 1, 1, "uploads/1/a.txt");
    assert_eq!(st.pending_attachments.len(), 1);

    st.select_session(2);
    assert!(st.pending_attachments.is_empty(), "B's list is empty");
    st.composer_edit.replace_text("hi from B");
    st.submit_composer();
    let sends = b107a_sends(&mut rx);
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0, 2);
    assert!(
        sends[0].2.is_empty(),
        "no file of A goes with B: {:?}",
        sends[0].2
    );

    st.select_session(1);
    assert_eq!(st.pending_attachments.len(), 1, "A still has its file");
}

/// P-128: an upload that ends after a switch to another session still reaches its chip.
#[test]
fn b107a_p128_upload_result_after_switch_reaches_its_session() {
    let (mut st, _rx) = b107a_connected(1);
    st.enqueue_attachment_upload(1, std::path::PathBuf::from("/nonexistent/a.txt"));
    st.select_session(2);
    b107a_upload_done(&mut st, 1, 1, "uploads/1/a.txt");
    assert!(st.pending_attachments.is_empty());

    st.select_session(1);
    assert_eq!(st.pending_attachments.len(), 1);
    assert!(!st.pending_attachments[0].uploading);
    assert!(st.pending_attachments[0].uploaded.is_some());
}

/// P-121 (web `composer.js`): while offline, no send is queued and the text stays.
#[test]
fn b107a_p121_offline_send_is_refused_and_text_stays() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.connection = pp_state::ConnectionStatus::Reconnecting {
        url: "http://127.0.0.1:1".into(),
        attempt: 2,
        reason: "stream closed".into(),
    };
    st.app.set_quoted_entry(1, Some((7, "quoted line".into())));
    st.composer_edit.replace_text("hello");
    st.submit_composer();

    assert!(b107a_sends(&mut rx).is_empty(), "no Submit is queued");
    assert_eq!(st.composer_edit.text, "hello");
    assert!(st.app.quoted_entry_of(1).is_some(), "the quote stays");
    let notice = st.app.notices.last().expect("a notice");
    assert_eq!(notice.level, "error");
    assert!(notice.message.contains("offline"), "{}", notice.message);
}

/// X-38: `init_image_cache` (called by `main.rs` before any backend events arrive) wires the real
/// waker into `ImageCache`; decoding an image invokes that waker instead of a no-op fallback.
#[test]
fn b118c_x38_image_cache_uses_supplied_waker_on_decode() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60,
        0x60, 0x60, 0xf8, 0x0f, 0x00, 0x01, 0x04, 0x01, 0x00, 0x5f, 0xe5, 0xc3, 0x4b, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let mut st = DesktopState::new_with_demo(None, None, false);
    st.init_image_cache(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    }));

    st.cache_image_bytes("entry:1:1:0".into(), PNG_1X1.to_vec());
    let img = st
        .decoded_images
        .get("entry:1:1:0")
        .expect("cached image handle");
    assert_eq!(img.wait().expect("1x1 png decodes"), [1, 1]);
    assert!(
        wakes.load(Ordering::SeqCst) >= 1,
        "decoding through initialized ImageCache must invoke the supplied waker"
    );
}

#[test]
fn b118c_p068_request_image_dedupes_and_stops_after_failure() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);

    st.request_file_image(10, "/srv/a.png");
    st.request_file_image(10, "/srv/a.png");
    let first = rx.try_recv().expect("first request sent");
    assert!(matches!(
        first,
        BackendCommand::FetchFileImage { conv_id: 10, ref path } if path == "/srv/a.png"
    ));
    assert!(rx.try_recv().is_err(), "duplicate auto-request suppressed");

    st.mark_image_fetch_failed("file:10:/srv/a.png");
    assert!(st.image_fetch_failed.contains("file:10:/srv/a.png"));
    st.request_file_image(10, "/srv/a.png");
    assert!(
        rx.try_recv().is_err(),
        "failed image must not auto-request again"
    );

    // Explicit ensure_file_image clears the failure and sends a fresh fetch.
    st.ensure_file_image(10, "/srv/a.png");
    assert!(!st.image_fetch_failed.contains("file:10:/srv/a.png"));
    assert!(matches!(
        rx.try_recv(),
        Ok(BackendCommand::FetchFileImage { conv_id: 10, ref path }) if path == "/srv/a.png"
    ));
}

// ── T-18: Connect to another server (ST-14, TR-12) ────────────────────────────

fn t18_hello(user: &str) -> BackendEvent {
    BackendEvent::Server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: format!("conn-{user}"),
            user: pp_protocol::types::UserInfo {
                id: user.into(),
                name: user.into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server: pp_protocol::types::ServerMeta::default(),
            folder_favorites: Vec::new(),
            themes: Vec::new(),
            workspaces: None,
        },
    )))
}

fn t18_files(id: ConversationId) -> BackendEvent {
    BackendEvent::Server(ServerEvent::FilesLoaded {
        conversation_id: id,
        files: Vec::new(),
    })
}

/// A window connected to server A as `alice`, with session 7 open and its caches filled.
fn t18_on_server_a() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_hello("alice"));
    st.take_backend_event(t18_files(7));
    st.app.active_session = Some(7);
    st.app.seen_at.insert(7, 5);
    st.composer_edit.replace_text("half a thought");
    st.retry_requests.insert(7, ("f".into(), "r".into()));
    st.last_seen_sent.insert(7, 5);
    (st, rx)
}

#[test]
fn t18_st14_connect_to_another_server_forgets_its_sessions() {
    let (mut st, _rx) = t18_on_server_a();
    assert!(st.app.rooms.contains_key(&7));

    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });

    assert!(st.app.rooms.is_empty());
    assert_eq!(st.app.active_session, None);
    assert!(st.app.seen_at.is_empty());
    assert_eq!(st.app.connection_id, None);
    assert_eq!(st.app.seen_clock, Default::default());
    assert!(st.retry_requests.is_empty());
    assert!(st.last_seen_sent.is_empty());
    assert_eq!(st.composer_edit.text, "");
    assert_eq!(
        st.app.drafts.get(&7).map(String::as_str),
        Some("half a thought"),
        "the draft stays in the local prefs"
    );
    assert_eq!(st.app.server_url, "http://127.0.0.1:4002");
}

#[test]
fn t18_st14_late_events_of_the_old_server_are_dropped_until_the_new_one_connects() {
    let (mut st, _rx) = t18_on_server_a();
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });

    // Late answers and a late reconnect of server A, on their way before the worker switched.
    st.take_backend_event(t18_files(7));
    st.take_backend_event(BackendEvent::Server(ServerEvent::ActionError(
        "API error (HTTP 404)".into(),
    )));
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_files(8));
    assert!(st.app.rooms.is_empty(), "{:?}", st.app.rooms.keys());
    assert!(!st.app.notices.iter().any(|n| n.message.contains("404")));

    // Server B connects: its events count.
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002/".into(),
    }));
    assert_eq!(st.leaving_server, None);
    st.take_backend_event(t18_hello("alice"));
    st.take_backend_event(t18_files(9));
    assert!(st.app.rooms.contains_key(&9));
    assert_eq!(st.app.connection_id.as_deref(), Some("conn-alice"));
}

#[test]
fn t18_st14_connect_to_the_same_server_keeps_its_sessions() {
    let (mut st, _rx) = t18_on_server_a();
    st.dispatch(AppAction::Connect {
        url: "HTTP://127.0.0.1:4001/".into(),
        token: "tok-a2".into(),
    });
    assert!(st.app.rooms.contains_key(&7));
    assert_eq!(st.app.active_session, Some(7));
    assert_eq!(st.leaving_server, None);
    st.take_backend_event(t18_files(8));
    assert!(st.app.rooms.contains_key(&8), "no event is dropped");
}

#[test]
fn t18_st14_a_server_change_by_the_worker_forgets_the_desktop_caches_too() {
    let (mut st, _rx) = t18_on_server_a();
    // The worker started the local server (Start local server, access switch to another port).
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4003".into(),
    }));
    assert!(st.app.rooms.is_empty());
    assert_eq!(st.app.active_session, None);
    assert!(st.retry_requests.is_empty());
    assert!(st.last_seen_sent.is_empty());

    // Another person on the same server.
    let (mut st, _rx) = t18_on_server_a();
    st.take_backend_event(t18_hello("bob"));
    assert!(st.app.rooms.is_empty());
    assert!(st.retry_requests.is_empty());
    assert_eq!(st.app.user.id, "bob");
}

#[test]
fn t18_st14_start_local_server_ends_the_wait_for_a_server() {
    let (mut st, _rx) = t18_on_server_a();
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });
    assert!(st.leaving_server.is_some());
    st.dispatch(AppAction::SpawnLocalServer);
    assert_eq!(st.leaving_server, None);
}

/// A `hello` of connection `connection`, with the extension screens `ui`.
fn t19_hello(connection: &str, ui: Vec<pp_protocol::types::ExtensionUiModuleInfo>) -> BackendEvent {
    BackendEvent::Server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: connection.into(),
            user: pp_protocol::types::UserInfo::default(),
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server: pp_protocol::types::ServerMeta {
                ui,
                peeks: true,
                ..Default::default()
            },
            folder_favorites: Vec::new(),
            themes: Vec::new(),
            workspaces: None,
        },
    )))
}

fn t19_drain(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut cmds = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        cmds.push(cmd);
    }
    cmds
}

/// A connected desktop state (first `hello` applied, commands drained) with two other sessions.
fn t19_connected() -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    for id in [10, 11, 12] {
        st.app.sessions.push(pp_protocol::SessionListItem {
            id,
            ..Default::default()
        });
    }
    st.app.active_session = Some(10);
    st.apply_backend_event(t19_hello("conn-1", Vec::new()));
    t19_drain(&mut rx);
    (st, rx)
}

fn settle_peeks(st: &mut DesktopState, changes: &[(super::PeekTarget, bool)]) {
    let mut tx = rune::Tx::default();
    crate::ui::inspector::peeks::peek_candidate_ids(st);
    for &(target, shown) in changes {
        st.update_peek_visibility(target, shown, &mut tx);
    }
    st.tick_peeks(0.26, &mut tx);
}

#[test]
fn peeks_preference_roundtrips_without_displacing_an_inspector() {
    let (mut st, _) = t19_connected();
    assert!(!st.peeks_enabled);
    st.open_inspector(InspectorTab::People);
    st.toggle_peeks();
    assert_eq!(st.app.inspector, InspectorTab::People);
    let prefs = st.to_local_prefs();
    assert!(prefs.peeks);
    let (mut restored, _) = t19_connected();
    restored.hydrate_from_prefs(prefs);
    assert!(restored.peeks_enabled);
    assert_ne!(restored.app.inspector, InspectorTab::Peeks);
    restored.toggle_peeks();
    assert!(!restored.to_local_prefs().peeks);
}

#[test]
fn peeks_cap_prioritizes_visible_tiles_and_clears_on_scope_change() {
    use super::PeekTarget::{Team, Tile};
    let (mut st, mut rx) = t19_connected();
    st.toggle_peeks();
    let mut changes = vec![(Team(10, 77), true), (Team(10, 20), true)];
    for id in 20..=41 {
        st.app.sessions.push(pp_protocol::SessionListItem {
            id,
            busy: true,
            ..Default::default()
        });
        changes.push((Tile(id), true));
    }
    settle_peeks(&mut st, &changes);
    assert_eq!(
        cg01_peek_cmds(&mut rx),
        vec![(20u64..40).collect::<Vec<_>>()]
    );
    settle_peeks(
        &mut st,
        &[(Tile(20), false), (Tile(21), false), (Tile(22), false)],
    );
    assert_eq!(
        cg01_peek_cmds(&mut rx),
        vec![(23u64..=41).chain([77]).collect::<Vec<_>>()]
    );
    st.forget_server_scope();
    assert!(st.wanted_peek_ids().is_empty());
    assert!(st.peek_slots.borrow().is_empty());
    assert!(
        st.peeks_enabled,
        "the preference is local, not part of the server scope"
    );
}

/// P-032: `server.peeks` gates the Peeks tab and every peek subscription, and a server hello
/// without it closes an open Peeks tab.
#[test]
fn p032_peeks_gate_follows_server_fact() {
    let meta: pp_protocol::types::ServerMeta =
        serde_json::from_value(serde_json::json!({ "peeks": true })).expect("server meta");
    assert!(meta.peeks, "hello JSON `peeks: true` parses into ServerMeta");

    let (mut st, mut rx) = t19_connected();
    let mut room = pp_state::RoomState::default();
    room.header.id = 10;
    room.subagents.push(pp_protocol::types::SubagentSummary {
        conversation_id: 77,
        busy: true,
        ..Default::default()
    });
    st.app.rooms.insert(10, room);
    st.app.sessions[1].busy = true;
    st.app.server_meta.peeks = false;
    st.open_inspector(InspectorTab::Peeks);
    assert_eq!(
        st.app.inspector,
        InspectorTab::None,
        "no Peeks tab when server.peeks is false"
    );
    assert!(st.wanted_peek_ids().is_empty(), "no peeks subscribed without server.peeks");
    assert!(
        !t19_drain(&mut rx).iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::SubscribePeeks(_))
        )),
        "opening an unsupported Peeks tab sends no subscription"
    );

    st.app.server_meta.peeks = true;
    st.open_inspector(InspectorTab::Peeks);
    assert_eq!(st.app.inspector, InspectorTab::Peeks);
    assert!(cg01_peek_cmds(&mut rx).is_empty(), "no tile is visible yet");
    settle_peeks(&mut st, &[(super::PeekTarget::Tile(11), true)]);
    let cmds = t19_drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::SubscribePeeks(ids)) if ids == &vec![11]
        )),
        "server.peeks true subscribes the selected tile sessions: {cmds:?}"
    );

    let hello = t19_hello("conn-2", Vec::new());
    let BackendEvent::Server(ServerEvent::Hello(mut payload)) = hello else {
        unreachable!()
    };
    payload.server.peeks = false;
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Hello(payload)));
    assert_eq!(
        st.app.inspector,
        InspectorTab::None,
        "a hello without peeks closes the Peeks tab"
    );
    assert!(st.wanted_peek_ids().is_empty());
    let cmds = t19_drain(&mut rx);
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::SubscribePeeks(ids)) if !ids.is_empty()
        )),
        "losing server.peeks sends no new subscriptions: {cmds:?}"
    );
}

/// TR-04: with the PiP tab open, a new connection turns the PiP view on again.
#[test]
fn t19_tr04_new_hello_turns_pip_on_again() {
    let (mut st, mut rx) = t19_connected();
    st.open_inspector(InspectorTab::Pip);
    assert!(
        t19_drain(&mut rx)
            .iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true))))
    );

    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    let cmds = t19_drain(&mut rx);
    assert_eq!(
        cmds.iter()
            .filter(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true))))
            .count(),
        1,
        "one TogglePip(true) for the new connection: {cmds:?}"
    );
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubscribeSubagents { .. }
                | BackendCommand::App(AppAction::SubscribePeeks(_))
        )),
        "only the open panel subscribes: {cmds:?}"
    );
}

/// TR-04 (+ST-09): the Subagents tab and the Subagents board subscribe again on a new connection.
#[test]
fn t19_tr04_new_hello_subscribes_subagents_again() {
    let (mut st, mut rx) = t19_connected();
    st.open_inspector(InspectorTab::Subagents);
    t19_drain(&mut rx);
    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    let cmds = t19_drain(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::SubscribeSubagents { on: true })),
        "Subagents tab: {cmds:?}"
    );

    let (mut st, mut rx) = t19_connected();
    st.open_workspace_board(WorkspaceBoard::Subagents);
    t19_drain(&mut rx);
    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    let cmds = t19_drain(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::SubscribeSubagents { on: true })),
        "Subagents board: {cmds:?}"
    );
}

/// TR-04: the Peeks tab names its sessions again on a new connection.
#[test]
fn t19_tr04_new_hello_subscribes_peeks_again() {
    let (mut st, mut rx) = t19_connected();
    for sess in &mut st.app.sessions {
        if sess.id == 11 || sess.id == 12 {
            sess.busy = true;
        }
    }
    st.open_inspector(InspectorTab::Peeks);
    settle_peeks(&mut st, &[(super::PeekTarget::Tile(11), true)]);
    assert_eq!(cg01_peek_cmds(&mut rx), vec![vec![11]]);
    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    let cmds = t19_drain(&mut rx);
    let peeks: Vec<&Vec<pp_protocol::ConversationId>> = cmds
        .iter()
        .filter_map(|c| match c {
            BackendCommand::App(AppAction::SubscribePeeks(ids)) => Some(ids),
            _ => None,
        })
        .collect();
    assert_eq!(peeks, vec![&vec![11]], "{cmds:?}");
}

/// TR-04: with no subscription panel open, a new connection subscribes nothing.
#[test]
fn t19_tr04_new_hello_with_no_panel_subscribes_nothing() {
    let (mut st, mut rx) = t19_connected();
    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    let cmds = t19_drain(&mut rx);
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubscribeSubagents { .. }
                | BackendCommand::App(AppAction::SubscribePeeks(_) | AppAction::TogglePip(_))
        )),
        "{cmds:?}"
    );
}

/// TR-14: closing the Peeks tab ends the peeks with an empty list.
#[test]
fn t19_tr14_closing_peeks_sends_an_empty_list() {
    let (mut st, mut rx) = t19_connected();
    st.app.sessions[1].busy = true;
    st.open_inspector(InspectorTab::Peeks);
    settle_peeks(&mut st, &[(super::PeekTarget::Tile(11), true)]);
    assert_eq!(cg01_peek_cmds(&mut rx), vec![vec![11]]);
    st.open_inspector(InspectorTab::Peeks);
    assert_eq!(st.app.inspector, InspectorTab::None);
    let cmds = t19_drain(&mut rx);
    assert!(
        matches!(
            cmds.last(),
            Some(BackendCommand::App(AppAction::SubscribePeeks(ids))) if ids.is_empty()
        ),
        "{cmds:?}"
    );

    // Another tab leaves the preference on and lets the strip report its own bounds.
    st.open_inspector(InspectorTab::Peeks);
    t19_drain(&mut rx);
    st.open_inspector(InspectorTab::Files);
    assert!(st.peeks_enabled);
    assert!(cg01_peek_cmds(&mut rx).is_empty());
}

/// X-80: a module with no native port shows one notice per launch, with "Open in web app".
#[test]
fn t19_x80_unsupported_extension_ui_notice_once_per_launch() {
    let ui = vec![pp_protocol::types::ExtensionUiModuleInfo {
        module: "t19-no-port".into(),
        title: "Fancy Board".into(),
        url: String::new(),
        tools: Vec::new(),
    }];
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.apply_backend_event(t19_hello("conn-1", ui.clone()));
    let labeled: Vec<_> = st
        .app
        .notices
        .iter()
        .filter(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL))
        .collect();
    assert_eq!(labeled.len(), 1, "{:?}", st.app.notices);
    assert!(labeled[0].message.contains("Fancy Board"));

    st.apply_backend_event(t19_hello("conn-2", ui));
    assert_eq!(
        st.app
            .notices
            .iter()
            .filter(|n| n.label.as_deref() == Some(crate::ext_ui::OPEN_IN_WEB_LABEL))
            .count(),
        1,
        "no second notice in the same launch"
    );
}

/// TR-04 (+ST-09): the Subagents tab and board share one subscription; it ends only when
/// neither shows.
#[test]
fn t19_tr04_subagents_tab_and_board_share_one_subscription() {
    let off = |cmds: &[BackendCommand]| {
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::SubscribeSubagents { on: false }))
    };
    let (mut st, mut rx) = t19_connected();
    st.open_workspace_board(WorkspaceBoard::Subagents);
    st.open_inspector(InspectorTab::Subagents);
    t19_drain(&mut rx);
    st.open_inspector(InspectorTab::Subagents);
    assert!(!off(&t19_drain(&mut rx)), "the board still shows");
    st.close_workspace_board();
    assert!(off(&t19_drain(&mut rx)), "nothing shows");

    st.open_workspace_board(WorkspaceBoard::Subagents);
    st.open_inspector(InspectorTab::Subagents);
    t19_drain(&mut rx);
    st.close_workspace_board();
    assert!(!off(&t19_drain(&mut rx)), "the tab still shows");
    st.open_inspector(InspectorTab::Files);
    assert!(off(&t19_drain(&mut rx)), "nothing shows");
}

/// X-72: `/goal` and `/watch` with no extension and an offline connection are refused with a
/// notice and leave the text in the composer box.
#[test]
fn t39_x72_goal_and_watch_offline_refused_and_text_stays() {
    for raw in ["/goal npm test", "/watch 42"] {
        let (mut st, mut rx) = b107a_connected(1);
        st.app.server_meta.extension_commands.clear();
        st.app.connection = pp_state::ConnectionStatus::Reconnecting {
            url: "http://127.0.0.1:1".into(),
            attempt: 1,
            reason: "offline".into(),
        };
        st.composer_edit.replace_text(raw);
        st.submit_composer();

        assert!(
            b107a_sends(&mut rx).is_empty(),
            "{raw}: must not dispatch Submit or SubmitWithAttachments while offline"
        );
        assert_eq!(
            st.composer_edit.text, raw,
            "{raw}: text must stay in the composer box when refused offline"
        );
        let notice = st.app.notices.last().expect("offline notice");
        assert_eq!(notice.level, "error");
        assert!(notice.message.contains("offline"), "{}", notice.message);
    }
}

/// X-72 (updated for B2-23a): `/goal` and `/watch` go through `SetGoal` / `WatchPr` with a
/// sending record (never a chat message), so a failure restores the text into the box.
#[test]
fn t39_x72_goal_and_watch_online_use_submit_with_attachments_and_restore_on_failure() {
    for (raw, expect_goal) in [("/goal npm test", true), ("/watch 42", false)] {
        let (mut st, mut rx) = b107a_connected(1);
        st.app.server_meta.extension_commands.clear();
        st.composer_edit.replace_text(raw);
        st.submit_composer();

        assert!(st.is_sending(1), "{raw}: must create a sending record");
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SubmitWithAttachments { .. }
                    | BackendCommand::App(AppAction::Submit { .. })
            )),
            "{raw}: must not send a chat message, got {cmds:?}"
        );
        let request_id = if expect_goal {
            cmds.iter()
                .find_map(|c| match c {
                    BackendCommand::SetGoal {
                        id: 1,
                        command,
                        request_id,
                    } if command == "npm test" => request_id.clone(),
                    _ => None,
                })
                .expect("must send SetGoal with a request_id")
        } else {
            cmds.iter()
                .find_map(|c| match c {
                    BackendCommand::WatchPr {
                        id: 1,
                        pr,
                        request_id,
                    } if pr.as_deref() == Some("42") => request_id.clone(),
                    _ => None,
                })
                .expect("must send WatchPr with a request_id")
        };

        st.apply_backend_event(BackendEvent::SlashCommandFailed {
            conv_id: 1,
            request_id,
            error: "HTTP 503".into(),
        });
        assert_eq!(
            st.composer_edit.text, raw,
            "{raw}: failed command must restore text into the composer box"
        );
        assert!(!st.is_sending(1));
    }
}

/// X-73: `AttachmentUploaded` targets only its `conv_id` via `of_mut(conv_id)`; session 1 on
/// screen is never touched by an upload event for session 2.
#[test]
fn t39_x73_attachment_uploaded_for_session_2_leaves_session_1_unchanged() {
    let (mut st, _rx) = b107a_connected(1);
    st.pending_attachments
        .of_mut(1)
        .push(crate::app_state::PendingAttachment {
            local_id: 7,
            filename: "one.txt".into(),
            mime: "text/plain".into(),
            size: 10,
            uploading: true,
            error: None,
            uploaded: None,
            preview_key: None,
        });
    st.pending_attachments
        .of_mut(2)
        .push(crate::app_state::PendingAttachment {
            local_id: 8,
            filename: "two.txt".into(),
            mime: "text/plain".into(),
            size: 20,
            uploading: true,
            error: None,
            uploaded: None,
            preview_key: None,
        });
    st.pending_attachments.show(Some(1));

    // A mismatched conv_id (2) with session 1's local_id (7) must NOT touch session 1.
    b107a_upload_done(&mut st, 2, 7, "uploads/2/wrong.txt");
    assert!(
        st.pending_attachments.of(1)[0].uploading,
        "session 1 chip must remain uploading when conv_id is 2"
    );
    assert!(st.pending_attachments.of(1)[0].uploaded.is_none());

    // A matching upload for session 2 updates session 2 while session 1 stays unchanged.
    b107a_upload_done(&mut st, 2, 8, "uploads/2/two.txt");
    assert!(!st.pending_attachments.of(2)[0].uploading);
    assert_eq!(
        st.pending_attachments.of(2)[0]
            .uploaded
            .as_ref()
            .map(|u| u.path.as_str()),
        Some("uploads/2/two.txt")
    );
    assert!(
        st.pending_attachments.of(1)[0].uploading,
        "session 1 chip must remain unchanged"
    );
    assert!(st.pending_attachments.of(1)[0].uploaded.is_none());
}

/// B1-07d follow-up (1): `SendMode::Interrupt` resets back to `SendMode::Steer` after a submit
/// so later messages do not keep interrupting.
#[test]
fn t39_b107d_send_mode_interrupt_resets_after_submit() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.rooms.entry(1).or_default().live.busy = true;
    st.app.send_mode = pp_state::SendMode::Interrupt;

    st.composer_edit.replace_text("stop and switch");
    st.submit_composer();

    let mut modes = Vec::new();
    let mut request_id = None;
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::SubmitWithAttachments {
            mode,
            request_id: rid,
            ..
        } = cmd
        {
            modes.push(mode);
            request_id = Some(rid);
        }
    }
    assert_eq!(modes, vec![pp_state::SendMode::Interrupt]);
    assert_eq!(
        st.app.send_mode,
        pp_state::SendMode::Steer,
        "SendMode::Interrupt must reset to Steer after a submit"
    );

    if let Some(rid) = request_id {
        st.apply_backend_event(BackendEvent::SubmitAccepted {
            conv_id: 1,
            request_id: rid,
        });
    }
    st.composer_edit.replace_text("normal follow-up");
    st.submit_composer();
    let mut next_modes = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::SubmitWithAttachments { mode, .. } = cmd {
            next_modes.push(mode);
        }
    }
    assert_eq!(
        next_modes,
        vec![pp_state::SendMode::Steer],
        "later messages must not inherit Interrupt"
    );
}

/// X-73: shared `mentions_files` recognizes both file pills and `@path/with.ext` mentions.
#[test]
fn t39_x73_shared_mentions_files_detects_pills_and_paths() {
    use rune::TextEdit;

    let mut plain = TextEdit::default();
    plain.replace_text("hello @alice without a path");
    assert!(!crate::app_state::mentions_files(&plain));

    let mut path_edit = TextEdit::default();
    path_edit.replace_text("check (@src/main.rs), please");
    assert!(crate::app_state::mentions_files(&path_edit));

    let mut pill_edit = TextEdit::default();
    pill_edit.replace_text("@x");
    pill_edit.replace_with_pill(0..2, "file:README.md", "@README.md");
    assert!(crate::app_state::mentions_files(&pill_edit));
}

// ── T-13: live deltas that do not fit (ST-08) ─────────────────────────────────

fn t13_live_view(message: serde_json::Value) -> BackendEvent {
    let payload: pp_protocol::types::ViewPayload = serde_json::from_value(serde_json::json!({
        "full": false,
        "conversation": {"id": 5, "title": "T", "cwd": "/w"},
        "live": {"busy": true, "generation": {"attempt": 1, "message": message}},
    }))
    .expect("view payload");
    BackendEvent::Server(ServerEvent::View(Box::new(payload)))
}

fn t13_resyncs(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> usize {
    let mut count = 0;
    while let Ok(cmd) = rx.try_recv() {
        if matches!(cmd, BackendCommand::Resync) {
            count += 1;
        }
    }
    count
}

/// ST-08: a live delta that does not fit sends one `Resync`; more misfits of the old stream send
/// no second one; after the new connection's `hello`, a misfit asks again.
#[test]
fn t13_st08_misfit_sends_one_resync_per_connection() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    let misfit = || {
        t13_live_view(serde_json::json!({
            "keep": 0, "blocks": [{"type": "text", "from": 40, "text": "!"}],
        }))
    };

    st.apply_backend_event(t13_live_view(serde_json::json!({
        "blocks": [{"type": "text", "text": "Hello"}],
    })));
    st.apply_backend_event(t13_live_view(serde_json::json!({
        "keep": 0, "blocks": [{"type": "text", "from": 5, "text": " there"}],
    })));
    assert_eq!(t13_resyncs(&mut rx), 0, "a delta that fits needs no resync");

    st.apply_backend_event(misfit());
    st.apply_backend_event(misfit());
    assert_eq!(t13_resyncs(&mut rx), 1, "one resync for the old stream");
    assert!(!st.app.resync_needed);
    assert_eq!(
        st.app.rooms[&5].live_blocks,
        vec![ClientBlock::Text {
            text: "Hello there".into()
        }],
        "the blocks stay as they were"
    );

    st.apply_backend_event(t19_hello("conn-2", Vec::new()));
    t13_resyncs(&mut rx);
    st.apply_backend_event(misfit());
    assert_eq!(t13_resyncs(&mut rx), 1, "a new connection can ask again");
}

// ── T-17: prefs off UI thread, debounced; private modes; .bak; X-68 ──────────

#[test]
fn t17_x68_to_local_prefs_never_writes_access_mode() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.access_mode = "cloudflare".into();

    let prefs = st.to_local_prefs();
    assert_eq!(
        prefs.access_mode, None,
        "X-68: access_mode must not be written to LocalPrefs"
    );

    // An old prefs.json that still carries accessMode must continue to deserialize cleanly.
    let parsed: pp_state::LocalPrefs =
        serde_json::from_str(r#"{"themeId":"lantern","accessMode":"cloudflare"}"#)
            .expect("legacy prefs with accessMode must still parse");
    assert_eq!(parsed.theme_id, "lantern");
    assert_eq!(parsed.access_mode.as_deref(), Some("cloudflare"));
}

#[test]
fn t17_x68_access_mode_switched_does_not_trigger_prefs_save() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let saves = Arc::new(AtomicUsize::new(0));
    let saves_clone = Arc::clone(&saves);

    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.set_prefs_saver_for_test(
        Duration::from_millis(20),
        Arc::new(move |_| {
            saves_clone.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
    );

    st.apply_backend_event(BackendEvent::AccessModeSwitched {
        mode: "cloudflare".into(),
        url: Some("https://example.trycloudflare.com".into()),
        message: "Switched to Cloudflare".into(),
    });
    assert_eq!(st.access_mode, "cloudflare");

    // Dropping flushes any pending dirty save immediately; none must have been queued.
    drop(st);
    assert_eq!(
        saves.load(Ordering::SeqCst),
        0,
        "AccessModeSwitched must not trigger save_prefs"
    );
}

#[test]
fn t17_st13_fifty_draft_changes_coalesce_to_one_background_save() {
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    let ui_thread = std::thread::current().id();
    let (done_tx, done_rx) = mpsc::channel::<(std::thread::ThreadId, pp_state::LocalPrefs)>();
    let saves = Arc::new(Mutex::new(Vec::<pp_state::LocalPrefs>::new()));
    let saves_clone = Arc::clone(&saves);
    let done_tx = Mutex::new(done_tx);

    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(42);
    st.set_prefs_saver_for_test(
        prefs_saver::PREFS_SAVE_DEBOUNCE,
        Arc::new(move |prefs| {
            saves_clone.lock().unwrap().push(prefs.clone());
            let _ = done_tx
                .lock()
                .unwrap()
                .send((std::thread::current().id(), prefs.clone()));
            Ok(())
        }),
    );

    for i in 0..50 {
        st.composer_edit.replace_text(format!("draft {i}"));
        st.save_current_draft();
    }

    assert!(
        saves.lock().unwrap().is_empty(),
        "50 draft changes inside the 500 ms debounce window must not write synchronously"
    );

    let (writer_thread, snapshot) = done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("debounced background save must fire after 500 ms");
    assert_ne!(
        writer_thread, ui_thread,
        "prefs save must run off the UI thread"
    );
    assert_eq!(
        snapshot.drafts.get(&42).map(String::as_str),
        Some("draft 49")
    );

    drop(st);
    let recorded = saves.lock().unwrap();
    assert_eq!(
        recorded.len(),
        1,
        "50 draft changes inside the debounce window must produce at most one save"
    );
}

#[test]
fn t17_st13_pending_prefs_flush_on_exit() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let ui_thread = std::thread::current().id();
    let saves = Arc::new(Mutex::new(Vec::<(
        std::thread::ThreadId,
        pp_state::LocalPrefs,
    )>::new()));
    let saves_clone = Arc::clone(&saves);

    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(77);
    // Very long debounce so only shutdown/Drop can trigger the flush.
    st.set_prefs_saver_for_test(
        Duration::from_secs(60),
        Arc::new(move |prefs| {
            saves_clone
                .lock()
                .unwrap()
                .push((std::thread::current().id(), prefs.clone()));
            Ok(())
        }),
    );

    st.composer_edit.replace_text("unsaved before quit");
    st.save_current_draft();
    assert!(saves.lock().unwrap().is_empty());

    // Existing shutdown path drops DesktopState, which must flush dirty prefs before returning.
    drop(st);
    let recorded = saves.lock().unwrap();
    assert_eq!(recorded.len(), 1, "Drop must flush dirty prefs on exit");
    assert_ne!(recorded[0].0, ui_thread);
    assert_eq!(
        recorded[0].1.drafts.get(&77).map(String::as_str),
        Some("unsaved before quit")
    );
}

// ── T-16: Design tab reloads artifacts only when room.artifacts changes (ST-12) ─

fn t16_design_view(conv_id: u64, full: bool, artifacts: Option<serde_json::Value>) -> BackendEvent {
    let mut obj = serde_json::json!({
        "full": full,
        "conversation": {"id": conv_id, "title": "Design room", "cwd": "/w"},
    });
    if let Some(list) = artifacts {
        obj["artifacts"] = list;
    }
    let payload: pp_protocol::types::ViewPayload =
        serde_json::from_value(obj).expect("view payload");
    BackendEvent::Server(ServerEvent::View(Box::new(payload)))
}

fn t16_count_load_design_artifacts(
    rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
    conv_id: u64,
) -> usize {
    let mut count = 0;
    while let Ok(cmd) = rx.try_recv() {
        if matches!(cmd, BackendCommand::LoadDesignArtifacts { conv_id: cid } if cid == conv_id) {
            count += 1;
        }
    }
    count
}

#[test]
fn t16_st12_design_tab_reloads_artifacts_only_when_signature_changes() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(88);
    st.app.inspector = InspectorTab::Design;

    let hero_v1 = serde_json::json!([{
        "id": "landing-hero",
        "title": "Landing Hero",
        "type": "html",
        "versions": [{"version": 1, "size": 1024, "createdAt": 1000}],
    }]);

    // First full view plus 9 streamed views with unchanged artifacts (both omitted and repeated).
    st.apply_backend_event(t16_design_view(88, true, Some(hero_v1.clone())));
    for i in 0..9 {
        let arts = if i % 2 == 0 {
            None
        } else {
            Some(hero_v1.clone())
        };
        st.apply_backend_event(t16_design_view(88, false, arts));
    }

    let initial_loads = t16_count_load_design_artifacts(&mut rx, 88);
    assert!(
        initial_loads <= 1,
        "10 views with the same artifacts must send at most one LoadDesignArtifacts, got {initial_loads}"
    );
    assert_eq!(
        initial_loads, 1,
        "first view with artifacts should trigger one initial LoadDesignArtifacts"
    );

    // New version of the same artifact triggers exactly one more LoadDesignArtifacts.
    let hero_v2 = serde_json::json!([{
        "id": "landing-hero",
        "title": "Landing Hero",
        "type": "html",
        "versions": [
            {"version": 1, "size": 1024, "createdAt": 1000},
            {"version": 2, "size": 2048, "createdAt": 2000}
        ],
    }]);
    st.apply_backend_event(t16_design_view(88, false, Some(hero_v2.clone())));
    assert_eq!(
        t16_count_load_design_artifacts(&mut rx, 88),
        1,
        "view with a new artifact version must send one more LoadDesignArtifacts"
    );

    // More streamed views at v2 send nothing.
    for _ in 0..3 {
        st.apply_backend_event(t16_design_view(88, false, None));
        st.apply_backend_event(t16_design_view(88, false, Some(hero_v2.clone())));
    }
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 0);

    // Adding a second artifact triggers one reload; removing it triggers one reload.
    let hero_and_card = serde_json::json!([
        {
            "id": "landing-hero",
            "title": "Landing Hero",
            "type": "html",
            "versions": [
                {"version": 1, "size": 1024, "createdAt": 1000},
                {"version": 2, "size": 2048, "createdAt": 2000}
            ],
        },
        {
            "id": "pricing-card",
            "title": "Pricing Card",
            "type": "html",
            "versions": [{"version": 1, "size": 512, "createdAt": 3000}],
        }
    ]);
    st.apply_backend_event(t16_design_view(88, false, Some(hero_and_card)));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);

    st.apply_backend_event(t16_design_view(88, false, Some(hero_v2)));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);
}

#[test]
fn t16_st12_open_design_studio_and_ext_event_still_reload_artifacts() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.init_image_cache(Arc::new(|| {}));
    st.app.active_session = Some(88);

    let hero_v1 = serde_json::json!([{
        "id": "landing-hero",
        "title": "Landing Hero",
        "type": "html",
        "versions": [{"version": 1, "size": 1024, "createdAt": 1000}],
    }]);
    // Seed room artifacts before opening Design tab.
    st.apply_backend_event(t16_design_view(88, true, Some(hero_v1.clone())));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 0);

    // Opening the Design tab must send LoadDesignArtifacts (design.rs:247).
    st.open_design_studio(None);
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);

    // 10 streamed views with the same artifacts after tab open send 0 extra reloads.
    for _ in 0..10 {
        st.apply_backend_event(t16_design_view(88, false, Some(hero_v1.clone())));
    }
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 0);

    // Design `ext` event (`comments`) must still reload artifacts (design.rs:378).
    st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtEvent(
        pp_protocol::types::ExtSseEvent {
            module: "design".into(),
            event: "comments".into(),
            data: serde_json::json!({ "conversation": 88, "artifact": "landing-hero" }),
        },
    )));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);

    // Reopening the Design tab must still reload artifacts.
    st.open_design_studio(None);
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);
}

#[test]
fn t16_st12_design_artifact_signatures_are_per_conversation() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.inspector = InspectorTab::Design;

    let hero_v1 = serde_json::json!([{
        "id": "hero",
        "title": "Hero",
        "type": "html",
        "versions": [{"version": 1, "size": 100, "createdAt": 1000}],
    }]);
    let hero_v2 = serde_json::json!([{
        "id": "hero",
        "title": "Hero",
        "type": "html",
        "versions": [
            {"version": 1, "size": 100, "createdAt": 1000},
            {"version": 2, "size": 200, "createdAt": 2000}
        ],
    }]);

    st.app.active_session = Some(88);
    st.apply_backend_event(t16_design_view(88, true, Some(hero_v1.clone())));
    st.apply_backend_event(t16_design_view(88, false, Some(hero_v1.clone())));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);

    // Conversation 89 tracks its own signature independently.
    st.app.active_session = Some(89);
    st.apply_backend_event(t16_design_view(89, true, Some(hero_v1.clone())));
    st.apply_backend_event(t16_design_view(89, false, Some(hero_v1.clone())));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 89), 1);

    // Returning to 88 keeps 88's cached signature until artifacts actually change.
    st.app.active_session = Some(88);
    st.apply_backend_event(t16_design_view(88, false, Some(hero_v1)));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 0);

    st.apply_backend_event(t16_design_view(88, false, Some(hero_v2)));
    assert_eq!(t16_count_load_design_artifacts(&mut rx, 88), 1);
}

#[test]
fn t22_sec05_tokens_per_origin_in_memory_only_and_stored_on_success() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);

    // Before Connected confirms A, token is not yet stored in server_tokens.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "ta".into(),
    });
    assert!(
        !st.app.server_tokens.contains_key("http://127.0.0.1:4001"),
        "token must not be stored until Connected confirms success"
    );

    // Failed connect to A (Disconnected instead of Connected) does not persist token.
    st.take_backend_event(BackendEvent::Server(ServerEvent::Disconnected {
        reason: "HTTP 401".into(),
    }));
    st.run_named_action("connect");
    assert_eq!(st.connect_token_edit.text, "");

    // Successful connect to A stores token under normalized origin A.
    st.dispatch(AppAction::Connect {
        url: "HTTP://127.0.0.1:4001/sub".into(),
        token: "tok-alpha-99".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001/sub".into(),
    }));
    assert_eq!(
        st.app
            .server_tokens
            .get("http://127.0.0.1:4001")
            .map(String::as_str),
        Some("tok-alpha-99")
    );

    // Tokens are kept only in memory and never serialized into LocalPrefs.
    let prefs_json = serde_json::to_string(&st.to_local_prefs()).expect("serialize prefs");
    assert!(
        !prefs_json.contains("tok-alpha-99") && !prefs_json.contains("server_tokens"),
        "tokens must never be written to prefs: {prefs_json}"
    );

    // Connect to B with "tb" and confirm.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-beta-88".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002".into(),
    }));
    assert_eq!(
        st.app
            .server_tokens
            .get("http://127.0.0.1:4001")
            .map(String::as_str),
        Some("tok-alpha-99")
    );
    assert_eq!(
        st.app
            .server_tokens
            .get("http://127.0.0.1:4002")
            .map(String::as_str),
        Some("tok-beta-88")
    );

    // Open Connect on B -> fills "tok-beta-88"; change to C -> clears & shows hint; change to A -> fills "tok-alpha-99".
    st.run_named_action("connect");
    assert_eq!(st.connect_token_edit.text, "tok-beta-88");
    assert!(!st.connect_token_hint);

    st.connect_url_edit.replace_text("http://127.0.0.1:4003");
    st.sync_connect_url_origin();
    assert_eq!(st.connect_token_edit.text, "");
    assert!(st.connect_token_hint);

    st.connect_url_edit
        .replace_text("http://127.0.0.1:4001/other");
    st.sync_connect_url_origin();
    assert_eq!(st.connect_token_edit.text, "tok-alpha-99");
    assert!(!st.connect_token_hint);
}

#[test]
fn t22_sec05_spawn_local_server_never_inherits_remote_token() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);

    st.dispatch(AppAction::Connect {
        url: "https://remote.example.com".into(),
        token: "remote-secret".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "https://remote.example.com".into(),
    }));

    st.dispatch(AppAction::SpawnLocalServer);
    assert_eq!(st.app.server_token, "");
    assert_eq!(st.app.pending_connect_token, None);

    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:8787".into(),
    }));
    assert!(!st.app.server_tokens.contains_key("http://127.0.0.1:8787"));
    st.run_named_action("connect");
    assert_eq!(st.connect_url_edit.text, "http://127.0.0.1:8787");
    assert_eq!(st.connect_token_edit.text, "");
}

#[test]
fn b108e_x107_peeks_resubscribes_only_when_tile_ids_change() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    let session_item = |id: pp_protocol::ConversationId| pp_protocol::SessionListItem {
        id,
        busy: true,
        ..Default::default()
    };
    st.app.sessions = vec![session_item(10), session_item(1), session_item(2)];
    st.app.active_session = Some(10);
    st.apply_backend_event(t19_hello("conn-1", Vec::new()));
    t19_drain(&mut rx);

    let peek_cmds = |rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>| {
        t19_drain(rx)
            .into_iter()
            .filter_map(|c| match c {
                BackendCommand::App(AppAction::SubscribePeeks(ids)) => Some(ids),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    use super::PeekTarget::Tile;
    st.open_inspector(InspectorTab::Peeks);
    assert!(peek_cmds(&mut rx).is_empty());
    settle_peeks(&mut st, &[(Tile(1), true), (Tile(2), true)]);
    assert_eq!(peek_cmds(&mut rx), vec![vec![1, 2]]);

    // Same tile ids again -> nothing sent.
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(10),
        session_item(1),
        session_item(2),
    ])));
    assert!(
        peek_cmds(&mut rx).is_empty(),
        "unchanged tile ids [1, 2] must not resend SubscribePeeks"
    );

    // Same tile set in a different order -> nothing sent.
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(10),
        session_item(2),
        session_item(1),
    ])));
    assert!(
        peek_cmds(&mut rx).is_empty(),
        "reordered same tile set [2, 1] must not resend SubscribePeeks"
    );

    // Tile ids change from [1, 2] to [1, 2, 3] -> one SubscribePeeks([1, 2, 3]).
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(10),
        session_item(1),
        session_item(2),
        session_item(3),
    ])));
    assert!(
        peek_cmds(&mut rx).is_empty(),
        "new candidates must wait for layout"
    );
    settle_peeks(&mut st, &[(Tile(3), true)]);
    assert_eq!(
        peek_cmds(&mut rx),
        vec![vec![1, 2, 3]],
        "changing tiles from [1, 2] to [1, 2, 3] must send one SubscribePeeks([1, 2, 3])"
    );

    // Same tile ids [1, 2, 3] again -> nothing sent.
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(10),
        session_item(1),
        session_item(2),
        session_item(3),
    ])));
    assert!(
        peek_cmds(&mut rx).is_empty(),
        "repeating [1, 2, 3] must not send another SubscribePeeks"
    );

    // Switching active session from 10 to 1 changes tiles from [1, 2, 3] to [10, 2, 3].
    st.select_session(1);
    assert!(peek_cmds(&mut rx).is_empty());
    settle_peeks(&mut st, &[(Tile(1), false), (Tile(10), true)]);
    assert_eq!(
        peek_cmds(&mut rx),
        vec![vec![10, 2, 3]],
        "switching active session while Peeks is open must resubscribe the new tile ids"
    );

    // Closing Peeks ends the subscription, and subsequent session updates send nothing.
    st.open_inspector(InspectorTab::Peeks);
    assert_eq!(
        peek_cmds(&mut rx),
        vec![Vec::<pp_protocol::ConversationId>::new()]
    );

    st.apply_backend_event(BackendEvent::Server(ServerEvent::Sessions(vec![
        session_item(1),
        session_item(2),
        session_item(3),
        session_item(4),
    ])));
    assert!(
        peek_cmds(&mut rx).is_empty(),
        "closed Peeks tab must not send SubscribePeeks on session changes"
    );
}

#[test]
fn b111b_p025_slash_cwd_dispatches_configure_with_cwd() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.active_session = Some(42);
    let mut room = RoomState::default();
    room.header.id = 42;
    room.header.cwd = "/workspace/repo".into();
    room.agent.cwd = "/workspace/repo".into();
    st.app.rooms.insert(42, room);

    assert!(st.execute_slash_command("/cwd /tmp/x"));
    let cmd = rx.try_recv().expect("expected Configure command");
    assert!(
        matches!(
            cmd,
            BackendCommand::App(AppAction::Configure {
                id: 42,
                model: None,
                thinking_level: None,
                cwd: Some(ref path),
            }) if path == "/tmp/x"
        ),
        "expected Configure {{ cwd: Some(\"/tmp/x\") }}, got {cmd:?}"
    );

    // Relative path resolves against the session's current working directory.
    assert!(st.execute_slash_command("/cwd packages/app"));
    let rel_cmd = rx.try_recv().expect("expected relative Configure command");
    assert!(
        matches!(
            rel_cmd,
            BackendCommand::App(AppAction::Configure {
                id: 42,
                cwd: Some(ref path),
                ..
            }) if path == "/workspace/repo/packages/app"
        ),
        "expected resolved relative cwd, got {rel_cmd:?}"
    );

    // Bare `/cwd` opens the folder picker in change mode and browses the current folder.
    assert!(st.execute_slash_command("/cwd"));
    assert_eq!(st.overlay, Some(Overlay::Worktree));
    assert_eq!(st.change_folder_session, Some(42));
    let browse_cmd = rx.try_recv().expect("expected BrowseFs command");
    assert!(
        matches!(
            browse_cmd,
            BackendCommand::App(AppAction::BrowseFs {
                path: Some(ref p),
                hidden: false,
            }) if p == "/workspace/repo"
        ),
        "expected BrowseFs for current folder, got {browse_cmd:?}"
    );
}

#[test]
fn b111b_p026_worktree_remove_events_update_state_and_show_web_notice() {
    let mut st = DesktopState::new_with_demo(None, None, false);
    st.app.active_session = Some(7);
    let mut room = RoomState::default();
    room.header.id = 7;
    room.header.worktree = Some(pp_protocol::types::SessionWorktree {
        path: Some("/wt/feat-demo".into()),
        branch: "feat/demo".into(),
        source: "/repo".into(),
    });
    st.app.rooms.insert(7, room);
    st.open_overlay(Overlay::Worktree);
    st.worktree_remove_busy = Some((7, "feat/demo".into()));

    // 409 uncommitted changes enters dirty ("Remove anyway") state and clears busy.
    st.apply_backend_event(BackendEvent::WorktreeRemoveDirty { conv_id: 7 });
    assert_eq!(st.worktree_remove_busy, None);
    assert_eq!(st.worktree_remove_dirty, Some(7));
    assert_eq!(st.overlay, Some(Overlay::Worktree));

    // Another failure clears busy without altering dirty state.
    st.worktree_remove_busy = Some((7, "feat/demo".into()));
    st.apply_backend_event(BackendEvent::WorktreeRemoveFailed { conv_id: 7 });
    assert_eq!(st.worktree_remove_busy, None);

    // Success closes the sheet and shows the web notice even if SSE already cleared worktree.
    st.worktree_remove_busy = Some((7, "feat/demo".into()));
    st.app.rooms.get_mut(&7).unwrap().header.worktree = None;
    st.apply_backend_event(BackendEvent::WorktreeRemoved { conv_id: 7 });
    assert_eq!(st.worktree_remove_busy, None);
    assert_eq!(st.worktree_remove_dirty, None);
    assert_eq!(st.overlay, None);
    let notice = st.app.notices.last().expect("expected removal notice");
    assert_eq!(notice.level, "info");
    assert_eq!(
        notice.message,
        "Removed the worktree. The branch feat/demo stays."
    );
}

#[test]
fn b111a_p050_slash_trust_opens_sheet_and_auto_loads_per_cwd() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.user.role = "owner".into();
    st.app.active_session = Some(42);
    let mut room = RoomState::default();
    room.header.id = 42;
    room.header.cwd = "/home/owner/proj-a".into();
    room.agent.cwd = "/home/owner/proj-a".into();
    st.app.rooms.insert(42, room);
    // Even if an extension registered a "trust" command, /trust is a client sheet command.
    st.app
        .server_meta
        .extension_commands
        .push(pp_protocol::types::ExtensionCommandInfo {
            id: "ext:trust".into(),
            name: "trust".into(),
            description: String::new(),
            scope: String::new(),
            args: None,
        });

    assert!(st.execute_slash_command("/trust"));
    assert_eq!(st.overlay, Some(Overlay::Trust));
    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::LoadTrust { id: 42 })),
        "/trust must open the sheet and request LoadTrust: {cmds:?}"
    );
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::RunExtensionCommand { .. })
        )),
        "/trust must never dispatch RunExtensionCommand: {cmds:?}"
    );

    // `/trust trust` also opens the sheet instead of invoking an extension command.
    st.overlay = None;
    assert!(st.execute_slash_command("/trust trust"));
    assert_eq!(st.overlay, Some(Overlay::Trust));
    cmds.clear();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::RunExtensionCommand { .. })
        )),
        "/trust with args must never dispatch RunExtensionCommand: {cmds:?}"
    );

    // Same cwd does not re-request LoadTrust on repeated non-forced checks, while a new cwd does.
    st.maybe_load_trust(42, false);
    assert!(
        rx.try_recv().is_err(),
        "same cwd must not refetch LoadTrust"
    );

    st.app.rooms.get_mut(&42).unwrap().agent.cwd = "/home/owner/proj-b".into();
    st.maybe_load_trust(42, false);
    assert!(
        matches!(rx.try_recv(), Ok(BackendCommand::LoadTrust { id: 42 })),
        "changing cwd must refetch LoadTrust"
    );

    // Viewer does not request LoadTrust.
    st.app.user.role = "viewer".into();
    st.app.rooms.get_mut(&42).unwrap().agent.cwd = "/home/owner/proj-c".into();
    st.maybe_load_trust(42, true);
    assert!(rx.try_recv().is_err(), "viewer must not request LoadTrust");

    // ServerEvent::View for owner auto-loads trust, preserves project_trust across full views
    // for the same cwd, and refetches when cwd changes (e.g. after /cwd).
    st.app.user.role = "owner".into();
    let make_view = |cwd: &str| pp_protocol::types::ViewPayload {
        conversation: pp_protocol::types::ConversationHeader {
            id: 42,
            title: "Trust test".into(),
            cwd: cwd.into(),
            kind: "session".into(),
            ..Default::default()
        },
        full: true,
        entries: Vec::new(),
        order: Some(Vec::new()),
        order_from: None,
        live: Default::default(),
        agent: pp_protocol::types::AgentConfigView {
            cwd: cwd.into(),
            ..Default::default()
        },
        stats: Default::default(),
        clients: 1,
        viewers: Vec::new(),
        approvals: Vec::new(),
        inbox: None,
        held: None,
        subagents: None,
        subagents_held: None,
        linked_reports_held: None,
        artifacts: None,
        trust: None,
        authors: None,
        reactions: None,
        pins: None,
        turns: None,
        plan: None,
        branch: None,
        workspace_unavailable: None,
        goal: None,
        watch: None,
        schedules: None,
        surfaces: None,
        surfaces_gone: None,
        decisions: None,
        linked_peers: None,
        artifacts_ended: None,
    };
    st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
        make_view("/home/owner/proj-d"),
    ))));
    let mut view_cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        view_cmds.push(c);
    }
    assert!(
        view_cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::LoadTrust { id: 42 })),
        "View with new cwd must dispatch LoadTrust: {view_cmds:?}"
    );
    st.apply_backend_event(BackendEvent::TrustLoaded {
        conv_id: 42,
        trust: pp_protocol::types::ProjectTrust {
            folder: "/home/owner/proj-d".into(),
            ask: true,
            settings: true,
            ..Default::default()
        },
    });
    assert!(current_trust(&st.app.rooms[&42]).is_some());
    // Another full View for the same cwd keeps project_trust and does not refetch.
    st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
        make_view("/home/owner/proj-d"),
    ))));
    assert!(
        current_trust(&st.app.rooms[&42]).is_some(),
        "full View with unchanged cwd must preserve room.project_trust"
    );
    let mut same_cwd_cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        same_cwd_cmds.push(c);
    }
    assert!(
        !same_cwd_cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::LoadTrust { .. })),
        "same-cwd View must not refetch LoadTrust: {same_cwd_cmds:?}"
    );
    // View with a changed cwd hides stale trust immediately and refetches LoadTrust.
    st.apply_backend_event(BackendEvent::Server(ServerEvent::View(Box::new(
        make_view("/home/owner/proj-e"),
    ))));
    assert!(
        current_trust(&st.app.rooms[&42]).is_none(),
        "changed cwd must invalidate stale project_trust until reloaded"
    );
    let mut changed_cwd_cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        changed_cwd_cmds.push(c);
    }
    assert!(
        changed_cwd_cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::LoadTrust { id: 42 })),
        "changed-cwd View must dispatch LoadTrust: {changed_cwd_cmds:?}"
    );
}

#[test]
fn b324c_p140_two_servers_same_conversation_id_keep_separate_drafts() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);

    // Connect to Server A as Alice and write a draft for conversation 7.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "tok-a".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));
    st.select_session(7);
    st.composer_edit.replace_text("draft on server A");
    st.save_current_draft();

    // Connect to Server B as Alice and open conversation 7: must NOT show Server A's draft.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));
    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "",
        "P-140: server B conversation 7 must not inherit server A's draft"
    );

    // Write a separate draft on Server B for conversation 7.
    st.composer_edit.replace_text("draft on server B");
    st.save_current_draft();

    // Return to Server A as Alice: conversation 7 still has Server A's draft.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "tok-a".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));
    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "draft on server A",
        "P-140: server A conversation 7 must keep its own draft"
    );

    // Same server A, different person Bob: must NOT see Alice's draft.
    st.take_backend_event(t18_hello("u-bob"));
    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "",
        "P-140: another person on server A must not see Alice's draft"
    );
    st.composer_edit.replace_text("bob draft on server A");
    st.save_current_draft();

    // Back to Server B as Alice: Server B's draft is still intact.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));
    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "draft on server B",
        "P-140: server B conversation 7 must keep its own draft"
    );
}

#[test]
fn b324c_p140_legacy_drafts_migrate_once_to_current_server_only() {
    let (tx, _rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);

    let mut legacy = pp_state::LocalPrefs::default();
    legacy.drafts.insert(7, "migrated legacy draft".into());
    st.hydrate_from_prefs(legacy);

    // Before Hello arrives, to_local_prefs still preserves unmigrated legacy drafts.
    assert_eq!(
        st.to_local_prefs().drafts.get(&7).map(String::as_str),
        Some("migrated legacy draft")
    );

    // First server (Server A as Alice) connects and sends Hello: claims legacy drafts once.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "tok-a".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));

    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "migrated legacy draft",
        "P-140: current server must receive one-time migrated legacy draft"
    );

    // Second server (Server B as Alice): legacy migration must NOT repeat.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4002".into(),
        token: "tok-b".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4002".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));

    st.select_session(7);
    assert_eq!(
        st.composer_edit.text, "",
        "P-140: second server must not receive migrated legacy drafts"
    );
    assert!(
        st.to_local_prefs().drafts.is_empty(),
        "P-140: server B prefs snapshot must not export server A's drafts"
    );

    // Back to Server A as Alice: migrated draft is still there.
    st.dispatch(AppAction::Connect {
        url: "http://127.0.0.1:4001".into(),
        token: "tok-a".into(),
    });
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: "http://127.0.0.1:4001".into(),
    }));
    st.take_backend_event(t18_hello("u-alice"));

    st.select_session(7);
    assert_eq!(st.composer_edit.text, "migrated legacy draft");
}

#[test]
fn b223a_p130_goal_no_arg_shows_current_goal() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.rooms.entry(1).or_default().goal = Some(pp_protocol::types::GoalState {
        command: "cargo test".into(),
        by: Some("Owner".into()),
        status: "working".into(),
        tries: 2,
        max: 5,
    });
    st.composer_edit.replace_text("/goal");
    st.submit_composer();

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SetGoal { .. }
                | BackendCommand::SubmitWithAttachments { .. }
                | BackendCommand::App(AppAction::Submit { .. })
        )),
        "/goal with no arg must not send SetGoal or a chat message, got {cmds:?}"
    );
    let notice = st.app.notices.last().expect("current goal notice");
    assert!(
        notice.message.contains("cargo test"),
        "expected current goal command in notice, got: {}",
        notice.message
    );
    assert!(
        notice.message.contains("2 of 5"),
        "expected check count in notice, got: {}",
        notice.message
    );
    assert_eq!(st.composer_edit.text, "");

    // With no goal set, `/goal` explains how to set one.
    st.app.rooms.get_mut(&1).unwrap().goal = None;
    st.composer_edit.replace_text("/goal");
    st.submit_composer();
    let empty_notice = st.app.notices.last().expect("no-goal notice");
    assert!(
        empty_notice.message.contains("No goal"),
        "expected no-goal notice, got: {}",
        empty_notice.message
    );
}

#[test]
fn b223a_p130_until_does_not_send_chat_message() {
    let (mut st, mut rx) = b107a_connected(1);
    st.composer_edit.replace_text("/until npm test");
    st.submit_composer();

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubmitWithAttachments { .. }
                | BackendCommand::App(AppAction::Submit { .. })
        )),
        "/until npm test must never send a chat message, got {cmds:?}"
    );
    let req_id = cmds
        .iter()
        .find_map(|c| match c {
            BackendCommand::SetGoal {
                id: 1,
                command,
                request_id,
            } if command == "npm test" => request_id.clone(),
            _ => None,
        })
        .expect("expected SetGoal { id: 1, command: \"npm test\" }");
    assert!(st.is_sending(1));
    assert_eq!(st.composer_edit.text, "");

    st.apply_backend_event(BackendEvent::SlashCommandAccepted {
        conv_id: 1,
        request_id: req_id,
    });
    assert!(!st.is_sending(1));

    // `/until` with no command is refused and keeps text in the box.
    st.composer_edit.replace_text("/until");
    st.submit_composer();
    assert_eq!(st.composer_edit.text, "/until");
    assert!(rx.try_recv().is_err(), "/until without args must not send");
    let notice = st.app.notices.last().expect("missing-arg notice");
    assert_eq!(notice.level, "error");
    assert!(notice.message.contains("/until npm test"));
}

#[test]
fn b223a_p132_watch_does_not_send_chat_message() {
    let (mut st, mut rx) = b107a_connected(1);
    st.composer_edit.replace_text("/watch 12");
    st.submit_composer();

    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubmitWithAttachments { .. }
                | BackendCommand::App(AppAction::Submit { .. })
        )),
        "/watch 12 must never send a chat message, got {cmds:?}"
    );
    let req_id = cmds
        .iter()
        .find_map(|c| match c {
            BackendCommand::WatchPr {
                id: 1,
                pr,
                request_id,
            } if pr.as_deref() == Some("12") => request_id.clone(),
            _ => None,
        })
        .expect("expected WatchPr { id: 1, pr: Some(\"12\") }");
    st.apply_backend_event(BackendEvent::SlashCommandAccepted {
        conv_id: 1,
        request_id: req_id,
    });

    // `/watch` with no argument watches the branch's PR (`pr: None`).
    st.composer_edit.replace_text("/watch");
    st.submit_composer();
    let mut cmds2 = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds2.push(c);
    }
    let req_id2 = cmds2
        .iter()
        .find_map(|c| match c {
            BackendCommand::WatchPr {
                id: 1,
                pr: None,
                request_id,
            } => request_id.clone(),
            _ => None,
        })
        .expect("expected WatchPr { id: 1, pr: None }");
    st.apply_backend_event(BackendEvent::SlashCommandAccepted {
        conv_id: 1,
        request_id: req_id2,
    });

    // Clear and Stop helpers dispatch ClearGoal and UnwatchPr.
    st.clear_goal(1);
    st.unwatch_pr(1);
    let mut cmds3 = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds3.push(c);
    }
    assert!(
        cmds3
            .iter()
            .any(|c| matches!(c, BackendCommand::ClearGoal { id: 1 })),
        "clear_goal must dispatch ClearGoal, got {cmds3:?}"
    );
    assert!(
        cmds3
            .iter()
            .any(|c| matches!(c, BackendCommand::UnwatchPr { id: 1 })),
        "unwatch_pr must dispatch UnwatchPr, got {cmds3:?}"
    );
}

#[test]
fn b223a_p130_p132_offline_refuses_and_keeps_text_and_failure_restores_text() {
    for raw in ["/until npm test", "/goal npm test", "/watch 12", "/watch"] {
        let (mut st, mut rx) = b107a_connected(1);
        st.app.connection = pp_state::ConnectionStatus::Reconnecting {
            url: "http://127.0.0.1:1".into(),
            attempt: 1,
            reason: "offline".into(),
        };
        st.composer_edit.replace_text(raw);
        st.submit_composer();

        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            !cmds.iter().any(|c| matches!(
                c,
                BackendCommand::SetGoal { .. }
                    | BackendCommand::WatchPr { .. }
                    | BackendCommand::SubmitWithAttachments { .. }
                    | BackendCommand::App(AppAction::Submit { .. })
            )),
            "{raw}: offline must refuse without sending any goal/watch/chat command, got {cmds:?}"
        );
        assert_eq!(
            st.composer_edit.text, raw,
            "{raw}: text must stay in the box when offline"
        );
        let notice = st.app.notices.last().expect("offline notice");
        assert_eq!(notice.level, "error");
        assert!(notice.message.contains("offline"), "{}", notice.message);
    }

    // Online failure restores `/until npm test` into the composer box (T-39 send path rule).
    let (mut st, mut rx) = b107a_connected(1);
    st.composer_edit.replace_text("/until npm test");
    st.submit_composer();
    assert!(st.is_sending(1));
    assert_eq!(st.composer_edit.text, "");
    let mut cmds = Vec::new();
    while let Ok(c) = rx.try_recv() {
        cmds.push(c);
    }
    let request_id = cmds
        .iter()
        .find_map(|c| match c {
            BackendCommand::SetGoal { request_id, .. } => request_id.clone(),
            _ => None,
        })
        .expect("SetGoal request_id");
    st.apply_backend_event(BackendEvent::SlashCommandFailed {
        conv_id: 1,
        request_id,
        error: "Goals are turned off in Extensions.".into(),
    });
    assert!(!st.is_sending(1));
    assert_eq!(st.composer_edit.text, "/until npm test");
    let err_notice = st.app.notices.last().expect("failure notice");
    assert_eq!(err_notice.level, "error");
    assert!(err_notice.message.contains("Goals are turned off"));
}

/// X-106: Design Studio replaces the inspector but not the Peeks preference.
#[test]
fn t57_x106_design_studio_from_peeks_preserves_strip_preference() {
    let (mut st, mut rx) = t19_connected();
    st.app.sessions[1].busy = true;
    st.open_inspector(InspectorTab::Peeks);
    settle_peeks(&mut st, &[(super::PeekTarget::Tile(11), true)]);
    assert_eq!(cg01_peek_cmds(&mut rx), vec![vec![11]]);
    st.open_design_studio(None);
    assert_eq!(st.app.inspector, InspectorTab::Design);
    assert!(st.peeks_enabled);
    assert!(cg01_peek_cmds(&mut rx).is_empty());
}

/// X-106: Design Studio opened from the Subagents tab keeps the subscription while the
/// Subagents board still shows, and ends it when no board shows.
#[test]
fn t57_x106_design_studio_keeps_subagents_while_the_board_shows() {
    let (mut st, mut rx) = t19_connected();
    st.open_inspector(InspectorTab::Subagents);
    st.workspace_board = Some(WorkspaceBoard::Subagents);
    t19_drain(&mut rx);
    st.open_design_studio(None);
    let cmds = t19_drain(&mut rx);
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::SubscribeSubagents { on: false })),
        "the board still shows: {cmds:?}"
    );

    st.workspace_board = None;
    st.open_inspector(InspectorTab::Subagents);
    t19_drain(&mut rx);
    st.open_design_studio(None);
    let cmds = t19_drain(&mut rx);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, BackendCommand::SubscribeSubagents { on: false })),
        "no board: {cmds:?}"
    );
}

// ── T-45: prefs keep the Mark unread list, since, history, drafts, attachments, viewed diffs ──

const T45_A: &str = "http://127.0.0.1:4001";
const T45_B: &str = "http://127.0.0.1:4002";

fn t45_hello(user: &str, now: u64) -> BackendEvent {
    let server: pp_protocol::types::ServerMeta =
        serde_json::from_value(serde_json::json!({ "now": now })).expect("server meta");
    BackendEvent::Server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: format!("conn-{user}-{now}"),
            user: pp_protocol::types::UserInfo {
                id: user.into(),
                name: user.into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server,
            folder_favorites: Vec::new(),
            themes: Vec::new(),
            workspaces: None,
        },
    )))
}

/// A fresh window (no prefs) that connects to `url` as `user`.
fn t45_window() -> DesktopState {
    DesktopState::new_with_demo(None, None, false)
}

fn t45_connect(st: &mut DesktopState, url: &str, user: &str, now: u64) {
    if !st.app.server_url.is_empty()
        && pp_state::normalize_server_url(&st.app.server_url) != pp_state::normalize_server_url(url)
    {
        st.forget_server_scope();
    }
    st.app.server_url = url.into();
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: url.into(),
    }));
    st.take_backend_event(t45_hello(user, now));
}

/// Quits `st` (its prefs go through a real file) and starts a new window from that file.
fn t45_restart(st: DesktopState) -> DesktopState {
    let prefs = st.to_local_prefs();
    drop(st);
    let dir = std::env::temp_dir().join(format!("pp-t45-{}", uuid::Uuid::new_v4()));
    let path = dir.join("prefs.json");
    prefs.save_to(&path).expect("save prefs");
    let loaded = pp_state::LocalPrefs::load_from(&path);
    let _ = std::fs::remove_dir_all(&dir);
    let mut next = t45_window();
    next.app.server_url = String::new();
    next.hydrate_from_prefs(loaded);
    next
}

#[test]
fn t45_x142_unread_survives_restart() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    assert!(st.app.seen_clock.set_unread(5, true));

    let mut st = t45_restart(st);
    assert!(!st.app.seen_clock.is_unread(5), "no scope before a hello");
    t45_connect(&mut st, T45_A, "alice", 2_000);
    assert!(st.app.seen_clock.is_unread(5), "X-142: Mark unread is kept");

    // Another server keeps its own list; a switch back puts A's list back.
    t45_connect(&mut st, T45_B, "alice", 2_100);
    assert!(!st.app.seen_clock.is_unread(5), "server B has no mark");
    st.app.seen_clock.set_unread(9, true);
    t45_connect(&mut st, T45_A, "alice", 2_200);
    assert!(st.app.seen_clock.is_unread(5));
    assert!(!st.app.seen_clock.is_unread(9));

    // Opening clears the mark, and the restart keeps the clear.
    st.app.seen_clock.opened(5);
    let mut st = t45_restart(st);
    t45_connect(&mut st, T45_A, "alice", 3_000);
    assert!(!st.app.seen_clock.is_unread(5));
    t45_connect(&mut st, T45_B, "alice", 3_100);
    assert!(st.app.seen_clock.is_unread(9), "B's mark survives too");
}

#[test]
fn t45_x82_since_survives_restart() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    assert_eq!(st.app.seen_clock.since, Some(1_000));

    let mut st = t45_restart(st);
    t45_connect(&mut st, T45_A, "alice", 9_000);
    assert_eq!(
        st.app.seen_clock.since,
        Some(1_000),
        "X-82: since is kept, not the new hello's clock"
    );
    // A run that ended while the app was closed (at 5 000) still counts as unseen.
    let ended_while_closed = pp_protocol::types::SessionListItem {
        id: 4,
        ended_at: Some(5_000),
        ..Default::default()
    };
    assert!(pp_state::priority::finished_unseen(
        &ended_while_closed,
        0,
        st.app.seen_clock.since,
        Some(9_000)
    ));

    // Another server and person start their own clock.
    t45_connect(&mut st, T45_B, "bob", 9_500);
    assert_eq!(st.app.seen_clock.since, Some(9_500));
}

#[test]
fn t45_inline_quote_ranges_follow_scoped_drafts_but_not_typed_markdown() {
    let mut st = t45_window();
    st.app.server_url = T45_A.into();
    st.app.user.id = "alice".into();
    st.app.active_session = Some(7);
    st.composer_edit.replace_text("> typed\nα");
    st.append_inline_quote("same");
    st.composer_edit.set_caret(0);
    st.insert_composer_text("é ");
    let mut st = t45_restart(st);
    st.app.server_url = T45_A.into();
    st.app.active_session = Some(7);
    st.app.user.id = "bob".into();
    st.load_current_draft();
    assert!(st.composer_edit.text.is_empty());
    st.app.user.id = "alice".into();
    st.load_current_draft();
    assert_eq!(st.composer_edit.text, "é > typed\nα\n> same\n");
    let mut quotes = super::inline_quotes(&st.composer_edit);
    assert_eq!(quotes.next(), Some(14..20));
    assert_eq!(quotes.next(), None);
}

#[test]
fn t45_x154_history_and_drafts_are_scoped_and_survive_restart() {
    let mut st = t45_window();
    let combos = [
        (T45_A, "alice"),
        (T45_A, "bob"),
        (T45_B, "alice"),
        (T45_B, "bob"),
    ];
    for (url, user) in combos {
        st.app.server_url = url.into();
        st.app.user.id = user.into();
        st.remember_sent_prompt(7, &format!("prompt of {user} on {url}"));
        st.set_draft_for(7, format!("draft of {user} on {url}"));
    }

    let mut st = t45_restart(st);
    for (url, user) in combos {
        st.app.server_url = url.into();
        st.app.user.id = user.into();
        assert_eq!(
            st.session_prompt_history(7),
            vec![format!("prompt of {user} on {url}")],
            "X-154: history of {user} on {url}"
        );
        assert_eq!(
            st.draft_for(7),
            format!("draft of {user} on {url}"),
            "X-154: draft of {user} on {url}"
        );
        assert!(st.session_prompt_history(8).is_empty());
    }

    // The history stays capped as the web's (`HISTORY_MAX` per person).
    st.app.server_url = T45_A.into();
    st.app.user.id = "alice".into();
    for n in 0..(history::HISTORY_MAX + 20) {
        st.remember_sent_prompt(1, &format!("p{n}"));
    }
    let prefs = st.to_local_prefs();
    let kept = prefs.scope("http://127.0.0.1:4001", "alice").unwrap();
    assert_eq!(kept.history.len(), history::HISTORY_MAX);
    assert!(
        prefs.sent_history.is_empty(),
        "the flat list is no longer written"
    );
}

#[test]
fn t45_x93_diff_layout_survives_restart() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    st.app.diff_layout = pp_state::DiffLayout::Split;
    st.app
        .mark_diff_viewed(3, "src/a.rs", Some("@@ -1 +1 @@\n-a\n+b\n"), true);
    assert!(st.app.is_diff_viewed(3, "src/a.rs"));

    let mut st = t45_restart(st);
    assert_eq!(
        st.app.diff_layout,
        pp_state::DiffLayout::Split,
        "X-93: layout"
    );
    t45_connect(&mut st, T45_A, "alice", 2_000);
    assert!(
        st.app.viewed_diffs.contains("3:src/a.rs"),
        "X-93: viewed mark"
    );
    let hash = pp_state::diff_patch_hash("@@ -1 +1 @@\n-a\n+b\n");
    let key = pp_state::diff_viewed_key(3, "src/a.rs", &hash);
    assert!(
        st.app.viewed_diff_keys.contains(&key),
        "X-93: patch-keyed mark"
    );
    // A changed patch still turns the kept mark stale.
    st.app
        .record_diff_patch_loaded(3, "src/a.rs", "@@ -1 +1 @@\n-a\n+c\n");
    assert!(!st.app.is_diff_viewed(3, "src/a.rs"));

    // Another server does not see A's marks.
    st.app.mark_diff_viewed(3, "src/b.rs", None, true);
    t45_connect(&mut st, T45_B, "alice", 2_100);
    assert!(st.app.viewed_diffs.is_empty());
}

#[test]
fn t45_x62_uploaded_attachments_survive_restart() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    let file = |local_id: u64, uploading: bool| PendingAttachment {
        local_id,
        filename: format!("f{local_id}.png"),
        mime: "image/png".into(),
        size: 10,
        uploading,
        error: None,
        uploaded: (!uploading).then(|| pp_protocol::types::UploadedAttachment {
            path: format!("/uploads/f{local_id}.png"),
            name: format!("f{local_id}.png"),
            mime: "image/png".into(),
            size: 10,
        }),
        preview_key: None,
    };
    st.pending_attachments.of_mut(7).push(file(1, false));
    st.pending_attachments.of_mut(7).push(file(2, true));

    let mut st = t45_restart(st);
    t45_connect(&mut st, T45_A, "alice", 2_000);
    let kept = st.pending_attachments.of(7);
    assert_eq!(kept.len(), 1, "X-62: only the uploaded file is kept");
    assert_eq!(
        kept[0].uploaded.as_ref().map(|u| u.path.as_str()),
        Some("/uploads/f1.png")
    );
    assert_eq!(kept[0].filename, "f1.png");

    // Another person on that server does not get alice's files.
    t45_connect(&mut st, T45_B, "bob", 2_100);
    assert!(st.pending_attachments.of(7).is_empty());
}

#[test]
fn t45_old_prefs_drafts_migrate_once_to_the_current_server() {
    let old: pp_state::LocalPrefs = serde_json::from_str(
        r#"{"themeId":"gruvbox","drafts":{"7":"old draft"},"sentHistory":["old"],
            "viewedDiffFiles":{"3:src/a.rs":true}}"#,
    )
    .expect("old prefs");
    let mut st = t45_window();
    st.app.server_url = T45_A.into();
    st.hydrate_from_prefs(old);
    // Before a hello the old drafts stay in the flat field, so a quit loses nothing.
    assert_eq!(
        st.to_local_prefs().drafts.get(&7).map(String::as_str),
        Some("old draft")
    );
    assert!(
        st.to_local_prefs()
            .viewed_diff_files
            .contains_key("3:src/a.rs")
    );

    t45_connect(&mut st, T45_A, "alice", 1_000);
    assert_eq!(st.draft_for(7), "old draft");
    let prefs = st.to_local_prefs();
    assert!(
        prefs.drafts.is_empty(),
        "migrated once: the flat field is empty"
    );
    assert!(prefs.viewed_diff_files.is_empty());
    let kept = prefs.scope("http://127.0.0.1:4001", "alice").unwrap();
    assert_eq!(kept.drafts.get(&7).map(String::as_str), Some("old draft"));
    assert_eq!(kept.viewed_diffs, vec!["3:src/a.rs".to_string()]);

    // After a restart the draft stays with alice on A only.
    let mut st = t45_restart(st);
    t45_connect(&mut st, T45_B, "alice", 2_000);
    assert_eq!(st.draft_for(7), "", "the old draft belongs to server A");
    t45_connect(&mut st, T45_A, "alice", 2_100);
    assert_eq!(st.draft_for(7), "old draft");
}

#[test]
fn t45_prefs_never_hold_a_token() {
    let mut st = t45_window();
    st.app.server_url = "http://u:pw-SECRET@127.0.0.1:4001/?token=tok-SECRET".into();
    st.app.server_token = "tok-SECRET".into();
    st.app.user.id = "alice".into();
    st.remember_sent_prompt(7, "hello");
    st.set_draft_for(7, "draft".into());
    let json = serde_json::to_string(&st.to_local_prefs()).unwrap();
    assert!(
        !json.contains("SECRET"),
        "a token reached the prefs: {json}"
    );
    assert!(
        json.contains("\"origin\":\"http://127.0.0.1:4001\""),
        "{json}"
    );
}

#[test]
fn t45_x116_state_saves_go_to_the_one_writer() {
    use std::sync::Mutex;

    let writes: Arc<Mutex<Vec<(String, pp_state::LocalPrefs)>>> = Arc::default();
    let sink = Arc::clone(&writes);
    let mut st = t45_window();
    st.set_prefs_saver_for_test(
        std::time::Duration::from_secs(3600),
        Arc::new(move |prefs| {
            let thread = std::thread::current().name().unwrap_or("").to_string();
            sink.lock().unwrap().push((thread, prefs.clone()));
            Ok(())
        }),
    );
    t45_connect(&mut st, T45_A, "alice", 1_000);
    for _ in 0..30 {
        st.save_prefs();
    }
    st.drain_events();
    // A Mark unread has no save call of its own: the frame's check queues one.
    st.app.seen_clock.set_unread(4, true);
    st.drain_events();
    assert!(
        writes.lock().unwrap().is_empty(),
        "the debounce holds every write"
    );
    drop(st);
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 1, "one write at quit");
    assert_eq!(
        writes[0].0,
        crate::prefs_writer::WRITER_THREAD,
        "X-116: the write runs on the one writer thread"
    );
    let kept = writes[0].1.scope("http://127.0.0.1:4001", "alice").unwrap();
    assert_eq!(kept.unread, vec![4], "the newest snapshot has the mark");
}

fn t15_partial_assistant(id: u64) -> ClientEntry {
    ClientEntry::Assistant {
        id,
        blocks: vec![ClientBlock::Thinking {
            text: String::new(),
            redacted: None,
            partial: Some(true),
        }],
        stop_reason: None,
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: Some(true),
    }
}

fn t15_whole_assistant(id: u64) -> ClientEntry {
    ClientEntry::Assistant {
        id,
        blocks: vec![ClientBlock::Text {
            text: "whole".into(),
        }],
        stop_reason: None,
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: None,
    }
}

/// ST-16 (web `actions.js` `loadEarlier`): an earlier page that lands after the person left the
/// session changes nothing in its room, and still ends the Find load.
#[test]
fn t15_st16_context_page_for_a_left_room_is_dropped() {
    let (mut st, _rx) = t07_paged_state();
    st.app.active_session = Some(43);
    st.find_loading_history = true;
    let rev = st.app.rooms[&42].entries_rev;
    st.apply_backend_event(BackendEvent::ContextPageLoaded {
        conv_id: 42,
        before: 121,
        entries: (61..=120).map(t07_user).collect(),
    });
    let room = st.app.rooms.get(&42).expect("room 42");
    assert_eq!(room.entries.len(), 80);
    assert_eq!(room.entries_rev, rev);
    assert_eq!(pp_state::loaded_from(room), 120);
    assert!(!st.find_loading_history);
}

/// ST-16 (web `actions.js` `loadEarlier`): a whole entry of an earlier page replaces a light
/// (`partial`) one that the room holds; a whole one that the room holds wins.
#[test]
fn t15_st16_context_page_replaces_a_partial_entry() {
    let (mut st, _rx) = t07_paged_state();
    let room = st.app.rooms.get_mut(&42).expect("room 42");
    room.entries.insert(100, t15_partial_assistant(100));
    room.entries.insert(101, t07_user(101));
    let entries: Vec<ClientEntry> = (61..=120)
        .map(|id| match id {
            100 | 101 => t15_whole_assistant(id),
            _ => t07_user(id),
        })
        .collect();
    st.apply_backend_event(BackendEvent::ContextPageLoaded {
        conv_id: 42,
        before: 121,
        entries,
    });
    let room = st.app.rooms.get(&42).expect("room 42");
    assert!(!pp_protocol::sse::is_entry_partial(&room.entries[&100]));
    assert!(
        matches!(room.entries[&101], ClientEntry::User { .. }),
        "a whole entry that the room holds wins"
    );
    assert_eq!(pp_state::loaded_from(room), 60);
}

// ── T-38: demo CreateSession draft swap (X-65) ───────────────────────────────

#[test]
fn t38_x65_demo_create_session_swaps_draft() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    let old_id = st
        .app
        .active_session
        .expect("demo chat scene must have an active session");
    st.composer_edit.replace_text("draft for old demo session");

    st.dispatch(AppAction::CreateSession {
        cwd: "/tmp".into(),
        title: Some("Fresh demo".into()),
        worktree: false,
    });

    let new_id = st
        .app
        .active_session
        .expect("demo CreateSession must activate the new session");
    assert_ne!(new_id, old_id);
    assert_eq!(
        st.composer_edit.text, "",
        "X-65: new demo session must start with an empty composer draft"
    );
    assert_eq!(
        st.app.drafts.get(&old_id).map(String::as_str),
        Some("draft for old demo session"),
        "X-65: old demo session draft must be saved on CreateSession"
    );

    st.select_session(old_id);
    assert_eq!(
        st.composer_edit.text, "draft for old demo session",
        "X-65: switching back to old demo session must restore its draft"
    );
}

// ── B2-23b: /remember, /schedule, /name /cwd /copy /session /resume /login /peek, /model, /theme ──

#[inline(never)]
fn b223b_drain(rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        out.push(cmd);
    }
    out
}

#[inline(never)]
fn b223b_assert_no_chat_send(cmds: &[BackendCommand], label: &str) {
    assert!(
        !cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SubmitWithAttachments { .. }
                | BackendCommand::App(AppAction::Submit { .. })
        )),
        "{label}: slash command must never reach Pi as a chat message, got {cmds:?}"
    );
}

#[inline(never)]
fn b223b_sample_model(provider: &str, id: &str, name: &str) -> pp_protocol::types::ModelSummary {
    pp_protocol::types::ModelSummary {
        provider: provider.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        reasoning: true,
        context_window: 200_000,
        images: true,
        levels: Vec::new(),
        scoped: Some(true),
        sign_in: None,
    }
}

#[inline(never)]
fn b223b_remember_owner_case() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.user.role = "owner".into();
    let _ = b223b_drain(&mut rx);

    st.composer_edit
        .replace_text("/remember Always run cargo check before tests");
    st.submit_composer();

    let cmds = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds, "/remember <lesson>");
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::AddMemory { id: 1, text, scope })
                if text == "Always run cargo check before tests" && scope == "project"
        )),
        "P-134: /remember must dispatch AddMemory with scope=project, got {cmds:?}"
    );
    assert_eq!(st.composer_edit.text, "");
    let notice = st.app.notices.last().expect("P-134 notice");
    assert_eq!(notice.level, "info");
    assert!(
        notice.message.contains("Remembered"),
        "expected Remembered notice, got {:?}",
        notice.message
    );

    // `/remember` without args opens Memory sheet rather than sending to Pi.
    st.composer_edit.replace_text("/remember");
    st.submit_composer();
    let cmds2 = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds2, "/remember (no args)");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Memory));
}

#[inline(never)]
fn b223b_remember_viewer_case() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.user.role = "viewer".into();
    let _ = b223b_drain(&mut rx);

    st.composer_edit.replace_text("/remember secret");
    st.submit_composer();

    let cmds = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds, "/remember as viewer");
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::AddMemory { .. }))),
        "viewer must not dispatch AddMemory, got {cmds:?}"
    );
    assert!(
        st.app.notices.last().is_some(),
        "viewer /remember should show a notice"
    );
}

#[test]
fn b223b_p134_remember_saves_lesson_not_message() {
    b223b_remember_owner_case();
    b223b_remember_viewer_case();
}

#[test]
fn b223b_p135_schedule_with_args_adds_schedule() {
    let (mut st, mut rx) = b107a_connected(1);
    let _ = b223b_drain(&mut rx);

    st.composer_edit
        .replace_text("/schedule in 2h check the deploy");
    st.submit_composer();

    let cmds = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds, "/schedule <when> <text>");
    assert_ne!(
        st.app.active_modal,
        Some(ActiveModal::Schedules),
        "P-135: /schedule with args must add the schedule instead of opening the sheet"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::AddSchedule {
                conv_id: 1,
                schedule,
            } if schedule.when.as_deref() == Some("in 2h check the deploy")
        )),
        "P-135: expected BackendCommand::AddSchedule with when='in 2h check the deploy', got {cmds:?}"
    );
    assert_eq!(st.composer_edit.text, "");

    // `/schedule` with no args opens the Schedules sheet.
    st.composer_edit.replace_text("/schedule");
    st.submit_composer();
    let cmds2 = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds2, "/schedule (no args)");
    assert_eq!(st.app.active_modal, Some(ActiveModal::Schedules));
}

#[inline(never)]
fn b223b_p136_case(raw: &str) {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.server_meta.home = Some("/home/owner".into());
    st.app.server_meta.peeks = true;
    st.app.sidebar_folded = true;
    {
        let room = st.app.rooms.entry(1).or_default();
        room.agent.model = Some(pp_protocol::types::ModelRef {
            provider: "anthropic".into(),
            model_id: "claude-sonnet-4-20260101".into(),
        });
        room.agent.model_name = Some("Claude Sonnet 4".into());
        room.agent.reasoning = Some(true);
        room.agent.thinking_level = "high".into();
        room.agent.context_window = Some(200_000);
        room.agent.cwd = "/home/owner/work/app".into();
        room.stats.context_tokens = Some(50_000);
        room.stats.cost = 1.25;
        room.order.push(10);
        room.entries.insert(
            10,
            ClientEntry::Assistant {
                id: 10,
                blocks: vec![pp_protocol::types::ClientBlock::Text {
                    text: "Hello from Pi.".into(),
                }],
                stop_reason: None,
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
    }
    let _ = b223b_drain(&mut rx);

    st.composer_edit.replace_text(raw);
    st.submit_composer();

    let cmds = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds, raw);

    match raw {
        "/name New title" => {
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::App(AppAction::UpdateSession {
                        id: 1,
                        title: Some(t),
                        archived: None,
                    }) if t == "New title"
                )),
                "P-136: /name <title> must dispatch UpdateSession, got {cmds:?}"
            );
        }
        "/name" | "/rename" => {
            assert_eq!(
                st.overlay,
                Some(Overlay::SessionActions { session_id: 1 }),
                "P-136: {raw} without arg must open rename overlay"
            );
        }
        "/cwd /tmp/proj" => {
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::App(AppAction::Configure {
                        id: 1,
                        cwd: Some(dir),
                        ..
                    }) if dir == "/tmp/proj"
                )),
                "P-136: /cwd /tmp/proj must configure cwd, got {cmds:?}"
            );
        }
        "/cwd" => {
            assert_eq!(st.overlay, Some(Overlay::Worktree));
            assert_eq!(st.change_folder_session, Some(1));
        }
        "/copy" => {
            assert_eq!(
                st.pending_clipboard.as_deref(),
                Some("Hello from Pi."),
                "P-136: /copy must queue Pi's last reply for clipboard"
            );
            let notice = st.app.notices.last().expect("/copy notice");
            assert_eq!(notice.level, "info");
            assert!(
                notice.message.contains("Copied"),
                "P-136: /copy must report copied reply, got {:?}",
                notice.message
            );
        }
        "/session" => {
            let notice = st.app.notices.last().expect("/session notice");
            assert_eq!(notice.level, "info");
            assert!(
                notice.message.contains("Claude Sonnet 4 (high)")
                    && notice.message.contains("context 25% of 200k")
                    && notice.message.contains("$1.25")
                    && notice.message.contains("~/work/app"),
                "P-136: /session notice must include model, context, cost, cwd; got {:?}",
                notice.message
            );
        }
        "/resume" => {
            assert!(
                st.app.launcher_open && st.app.launcher_query == "@",
                "P-136: /resume must open session resume launcher, open={} query={:?}",
                st.app.launcher_open,
                st.app.launcher_query
            );
            assert!(
                !st.app.sidebar_folded,
                "P-136: /resume should unfold a folded sidebar"
            );
        }
        "/login" => {
            assert_eq!(st.app.active_modal, Some(ActiveModal::Providers));
            assert!(
                cmds.iter()
                    .any(|c| matches!(c, BackendCommand::App(AppAction::LoadProviders))),
                "P-136: /login must load providers, got {cmds:?}"
            );
        }
        "/peek" => {
            assert!(st.peeks_enabled, "P-136: /peek must turn Peeks on");
        }
        other => panic!("unexpected case {other}"),
    }
}

#[test]
fn b223b_p136_unknown_desktop_command_never_reaches_pi() {
    for raw in [
        "/name New title",
        "/name",
        "/rename",
        "/cwd /tmp/proj",
        "/cwd",
        "/copy",
        "/session",
        "/resume",
        "/login",
        "/peek",
    ] {
        b223b_p136_case(raw);
    }
}

#[inline(never)]
fn b223b_model_unique_and_ambiguous_case() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.models = vec![
        b223b_sample_model("anthropic", "claude-sonnet-4", "Claude Sonnet 4"),
        b223b_sample_model("anthropic", "claude-opus-4", "Claude Opus 4"),
        b223b_sample_model("openai", "gpt-5", "GPT-5"),
    ];
    let _ = b223b_drain(&mut rx);

    // Unique part match switches immediately without opening ModelPicker.
    st.composer_edit.replace_text("/model sonnet");
    st.submit_composer();
    let cmds = b223b_drain(&mut rx);
    b223b_assert_no_chat_send(&cmds, "/model sonnet");
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::Configure {
                id: 1,
                model: Some(m),
                ..
            }) if m.provider == "anthropic" && m.model_id == "claude-sonnet-4"
        )),
        "X-05: /model sonnet must select anthropic/claude-sonnet-4, got {cmds:?}"
    );
    assert_ne!(st.app.active_modal, Some(ActiveModal::ModelPicker));

    // Multiple matches open the filtered model picker list.
    st.composer_edit.replace_text("/model claude");
    st.submit_composer();
    let cmds2 = b223b_drain(&mut rx);
    assert!(
        !cmds2
            .iter()
            .any(|c| matches!(c, BackendCommand::App(AppAction::Configure { .. }))),
        "X-05: ambiguous /model claude must not auto-configure, got {cmds2:?}"
    );
    assert_eq!(st.app.active_modal, Some(ActiveModal::ModelPicker));
    assert_eq!(st.model_filter_edit.text, "claude");

    // No match notifies and opens the unfiltered model picker.
    st.app.active_modal = None;
    st.composer_edit.replace_text("/model zzz-nonexistent");
    st.submit_composer();
    assert_eq!(st.app.active_modal, Some(ActiveModal::ModelPicker));
    assert_eq!(st.model_filter_edit.text, "");
    let notice = st.app.notices.last().expect("no-match notice");
    assert!(
        notice.message.contains("No model matches"),
        "expected 'No model matches' notice, got {:?}",
        notice.message
    );
}

#[inline(never)]
fn b223b_model_same_id_keeps_provider_case() {
    let (mut st, mut rx) = b107a_connected(1);
    st.app.models = vec![
        b223b_sample_model("anthropic", "claude-sonnet-4", "Claude Sonnet 4"),
        b223b_sample_model("openrouter", "claude-sonnet-4", "Claude Sonnet 4"),
    ];
    st.app.rooms.entry(1).or_default().agent.model = Some(pp_protocol::types::ModelRef {
        provider: "openrouter".into(),
        model_id: "claude-opus-4".into(),
    });
    let _ = b223b_drain(&mut rx);

    st.composer_edit.replace_text("/model claude-sonnet-4");
    st.submit_composer();
    let cmds = b223b_drain(&mut rx);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::Configure {
                id: 1,
                model: Some(m),
                ..
            }) if m.provider == "openrouter" && m.model_id == "claude-sonnet-4"
        )),
        "X-05: same model id across providers must keep current provider, got {cmds:?}"
    );
}

#[test]
fn b223b_x05_model_part_match() {
    b223b_model_unique_and_ambiguous_case();
    b223b_model_same_id_keeps_provider_case();
}

#[inline(never)]
fn b223b_theme_looks_and_palettes_case() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.select_theme_id("gruvbox");
    assert_eq!(st.app.look, pp_state::ThemeLook::Pocket);

    // `/theme lantern` chooses the Lantern look AND its palette (not palette only).
    assert!(st.execute_slash_command("/theme lantern"));
    assert_eq!(
        st.app.look,
        pp_state::ThemeLook::Lantern,
        "X-196: /theme lantern must choose ThemeLook::Lantern"
    );
    assert_eq!(st.theme_id, "lantern");
    assert!(!st.app.launcher_open);

    // `/theme pocket` chooses the Pocket look (must NOT open launcher).
    assert!(st.execute_slash_command("/theme pocket"));
    assert_eq!(
        st.app.look,
        pp_state::ThemeLook::Pocket,
        "X-196: /theme pocket must choose ThemeLook::Pocket"
    );
    assert!(
        !st.app.launcher_open,
        "X-196: /theme pocket must not open the launcher"
    );

    // Prefix palette match sets colors without changing look.
    assert!(st.execute_slash_command("/theme gruv"));
    assert_eq!(st.theme_id, "gruvbox");
    assert_eq!(st.app.look, pp_state::ThemeLook::Pocket);

    // `/theme` with no args opens Appearance.
    assert!(st.execute_slash_command("/theme"));
    assert_eq!(st.app.active_modal, Some(ActiveModal::Appearance));

    // Unknown theme name keeps composer text and pushes an error notice.
    st.app.active_modal = None;
    st.app.active_session = Some(1);
    st.app.rooms.entry(1).or_default();
    st.composer_edit.replace_text("/theme no-such-theme");
    st.submit_composer();
    assert_eq!(
        st.composer_edit.text, "/theme no-such-theme",
        "X-196: unknown /theme argument must keep text in composer"
    );
    let err = st.app.notices.last().expect("unknown theme error notice");
    assert_eq!(err.level, "error");
    assert!(err.message.contains("No theme or colors called"));
}

#[inline(never)]
fn b223b_theme_server_themes_case() {
    const THEMES_JSON: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"], "usable": true},
      {"id": "studio", "name": "Studio", "css": ["/themes/studio/s1/theme.css"],
       "colors": {"background": "#101418", "foreground": "#e6edf3"}, "usable": true},
      {"id": "paper", "name": "Paper", "css": [],
       "colors": {"mode": "light", "background": "#f8f6f2", "foreground": "#222222"}, "usable": true}
    ]"##;
    let mut st = DesktopState::new_with_demo(None, None, true);
    let themes: Vec<pp_state::ServerTheme> =
        serde_json::from_str(THEMES_JSON).expect("server themes json");
    st.app.server_themes = Some(themes);

    // Stylesheet server theme is chosen as a server look + brings its colors.
    assert!(st.execute_slash_command("/theme studio"));
    assert_eq!(
        st.theme_ui.server_look.as_deref(),
        Some("studio"),
        "X-196: /theme studio must choose server look 'studio'"
    );
    assert_eq!(st.theme_id, "studio");

    // Colors-only server theme changes palette and keeps current look.
    assert!(st.execute_slash_command("/theme paper"));
    assert_eq!(st.theme_id, "paper");
    assert_eq!(st.theme_ui.server_look.as_deref(), Some("studio"));

    // `/theme pocket` clears the server look and returns to Pocket.
    assert!(st.execute_slash_command("/theme pocket"));
    assert_eq!(st.theme_ui.server_look, None);
    assert_eq!(st.app.look, pp_state::ThemeLook::Pocket);
}

#[test]
fn b223b_x196_theme_pocket_chooses_look() {
    b223b_theme_looks_and_palettes_case();
    b223b_theme_server_themes_case();
}

#[test]
fn b223b_p136_copy_writes_last_reply_to_clipboard() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.app.active_session = Some(1);
    st.app.rooms.entry(1).or_default();

    // No assistant reply yet -> notice and nothing copied.
    let mut rt = rune::Runtime::new(
        st,
        |_s, _cx| rune::el(),
        (800.0, 600.0),
        rune::Env::default(),
    );
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.update(|s, tx| {
        s.composer_edit.replace_text("/copy");
        s.submit_composer();
        s.flush_pending_clipboard(tx);
    });
    assert_eq!(board.text().as_deref().map(String::as_str), None);
    assert_eq!(
        rt.state.app.notices.last().map(|n| n.message.as_str()),
        Some("Pi has not replied yet.")
    );

    // With an assistant reply -> writes full reply text to Rune's clipboard.
    rt.update(|s, tx| {
        let room = s.app.rooms.entry(1).or_default();
        room.order.push(7);
        room.entries.insert(
            7,
            ClientEntry::Assistant {
                id: 7,
                blocks: vec![
                    ClientBlock::Text {
                        text: "First paragraph.".into(),
                    },
                    ClientBlock::Text {
                        text: "Second paragraph.".into(),
                    },
                ],
                stop_reason: None,
                error: None,
                model: None,
                provider: None,
                at: None,
                partial: None,
            },
        );
        s.composer_edit.replace_text("/copy");
        s.submit_composer();
        s.flush_pending_clipboard(tx);
    });
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("First paragraph.\nSecond paragraph.")
    );
    assert_eq!(
        rt.state.app.notices.last().map(|n| n.message.as_str()),
        Some("Copied Pi’s last reply.")
    );
}

// ── T-104: server looks survive restart per server and person (X-229) ────────

const T104_THEMES_WITH_GALLERY: &str = r##"[
  {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
   "fonts": [], "rev": "r1", "usable": true},
  {"id": "lantern", "name": "Lantern", "builtIn": true, "css": ["/themes/lantern/r1/theme.css"],
   "colors": {"mode": "dark", "background": "#211e1b", "foreground": "#ddd3c4", "accent": "#d0a463"},
   "fonts": [], "rev": "r1", "usable": true},
  {"id": "gallery-look", "name": "Gallery Look",
   "description": "Stylesheet-only server look",
   "builtIn": false, "css": ["/themes/gallery-look/g1/theme.css"],
   "fonts": [], "rev": "g1", "usable": true}
]"##;

const T104_THEMES_WITHOUT_GALLERY: &str = r##"[
  {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
   "fonts": [], "rev": "r1", "usable": true}
]"##;

fn t104_hello_with_themes(user: &str, now: u64, themes_json: &str) -> BackendEvent {
    let server: pp_protocol::types::ServerMeta =
        serde_json::from_value(serde_json::json!({ "now": now })).expect("server meta");
    let themes: Vec<pp_protocol::types::ThemeInfo> =
        serde_json::from_str(themes_json).expect("themes parse");
    BackendEvent::Server(ServerEvent::Hello(Box::new(
        pp_protocol::types::HelloPayload {
            connection: format!("conn-{user}-{now}"),
            user: pp_protocol::types::UserInfo {
                id: user.into(),
                name: user.into(),
                role: "owner".into(),
                sessions: None,
            },
            users: Vec::new(),
            models: Vec::new(),
            guard: pp_protocol::types::GuardStatus::default(),
            server,
            folder_favorites: Vec::new(),
            themes,
            workspaces: None,
        },
    )))
}

#[inline(never)]
fn t104_connect_with_themes(
    st: &mut DesktopState,
    url: &str,
    user: &str,
    now: u64,
    themes_json: &str,
) {
    if !st.app.server_url.is_empty()
        && pp_state::normalize_server_url(&st.app.server_url) != pp_state::normalize_server_url(url)
    {
        st.forget_server_scope();
    }
    st.app.server_url = url.into();
    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: url.into(),
    }));
    st.take_backend_event(t104_hello_with_themes(user, now, themes_json));
}

#[inline(never)]
fn t104_save_to_file(st: &DesktopState, path: &std::path::Path) -> String {
    let prefs = st.to_local_prefs();
    prefs.save_to(path).expect("save prefs");
    std::fs::read_to_string(path).expect("read saved prefs")
}

#[inline(never)]
fn t104_start_from_file(path: &std::path::Path) -> DesktopState {
    let loaded = pp_state::LocalPrefs::load_from(path);
    let mut next = t45_window();
    next.app.server_url = String::new();
    next.hydrate_from_prefs(loaded);
    next
}

#[inline(never)]
fn t104_x229_choose_and_save_server_look(path: &std::path::Path) {
    let mut st = t45_window();
    t104_connect_with_themes(&mut st, T45_A, "alice", 1_000, T104_THEMES_WITH_GALLERY);
    st.select_theme_id("gruvbox");
    st.choose_server_look("gallery-look");
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        Some("gallery-look")
    );
    let raw = t104_save_to_file(&st, path);
    assert!(
        raw.contains("gallery-look"),
        "X-229: prefs file must keep the chosen server look id: {raw}"
    );
}

#[inline(never)]
fn t104_x229_verify_restored_and_scoped(path: &std::path::Path) {
    let mut st = t104_start_from_file(path);
    assert_eq!(st.theme_id, "gruvbox");

    // Reconnecting to Server A as alice restores the stylesheet-only server look.
    t104_connect_with_themes(&mut st, T45_A, "alice", 2_000, T104_THEMES_WITH_GALLERY);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        Some("gallery-look"),
        "X-229: chosen server look must survive restart"
    );
    assert_eq!(st.active_look_label(), "Gallery Look");
    assert_eq!(
        st.theme_id, "gruvbox",
        "X-229: restoring stylesheet-only server look keeps chosen palette"
    );

    // Scoped per server and person (T-45): Server B (even with a theme of the same id) and
    // another person on Server A do not inherit alice's Server A server look.
    t104_connect_with_themes(&mut st, T45_B, "alice", 2_100, T104_THEMES_WITH_GALLERY);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        None,
        "X-229: server look is scoped per server"
    );
    t104_connect_with_themes(&mut st, T45_A, "bob", 2_200, T104_THEMES_WITH_GALLERY);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        None,
        "X-229: server look is scoped per person"
    );
    t104_connect_with_themes(&mut st, T45_A, "alice", 2_300, T104_THEMES_WITH_GALLERY);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        Some("gallery-look"),
        "X-229: switching back to Server A as alice restores her server look"
    );

    // Switching back to built-in Lantern clears the scope's server look and keeps Lantern.
    st.choose_look(ThemeLook::Lantern);
    t104_save_to_file(&st, path);
}

#[inline(never)]
fn t104_x229_verify_lantern_replaces_server_look(path: &std::path::Path) {
    let mut st = t104_start_from_file(path);
    t104_connect_with_themes(&mut st, T45_A, "alice", 3_000, T104_THEMES_WITH_GALLERY);
    assert_eq!(st.active_server_look().map(|t| t.id.as_str()), None);
    assert_eq!(st.app.look, ThemeLook::Lantern);
    assert_eq!(st.active_look_label(), "Lantern");
}

#[test]
fn t104_x229_server_look_kept_after_restart() {
    let dir = std::env::temp_dir().join(format!("pp-t104-keep-{}", uuid::Uuid::new_v4()));
    let path = dir.join("prefs.json");

    t104_x229_choose_and_save_server_look(&path);
    t104_x229_verify_restored_and_scoped(&path);
    t104_x229_verify_lantern_replaces_server_look(&path);

    let _ = std::fs::remove_dir_all(&dir);
}

#[inline(never)]
fn t104_x229_restart_without_theme_falls_back(path: &std::path::Path) {
    let mut st = t104_start_from_file(path);
    t104_connect_with_themes(&mut st, T45_A, "alice", 2_000, T104_THEMES_WITHOUT_GALLERY);
    assert_eq!(st.app.look, ThemeLook::Pocket);
    assert_eq!(st.active_server_look().map(|t| t.id.as_str()), None);
    assert_eq!(st.active_look_label(), "Pocket");
    assert_eq!(st.theme_id, "gruvbox");

    let raw = t104_save_to_file(&st, path);
    assert!(
        !raw.contains("gallery-look"),
        "X-229: a missing server look must not stay kept in prefs: {raw}"
    );
}

#[inline(never)]
fn t104_x229_verify_nothing_kept_when_theme_returns(path: &std::path::Path) {
    let mut st = t104_start_from_file(path);
    t104_connect_with_themes(&mut st, T45_A, "alice", 3_000, T104_THEMES_WITH_GALLERY);
    assert_eq!(st.app.look, ThemeLook::Pocket);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        None,
        "X-229: once dropped at hello, nothing is kept even if the theme returns later"
    );
}

#[test]
fn t104_x229_missing_server_look_falls_back_to_pocket() {
    let dir = std::env::temp_dir().join(format!("pp-t104-missing-{}", uuid::Uuid::new_v4()));
    let path = dir.join("prefs.json");

    t104_x229_choose_and_save_server_look(&path);
    t104_x229_restart_without_theme_falls_back(&path);
    t104_x229_verify_nothing_kept_when_theme_returns(&path);

    let _ = std::fs::remove_dir_all(&dir);
}

#[inline(never)]
fn t104_x229_load_old_builtin_look(dir: &std::path::Path, json: &str, want: ThemeLook) {
    let path = dir.join("prefs.json");
    let bak = dir.join("prefs.json.bak");
    std::fs::write(&path, json).expect("write old prefs");
    let mut st = t104_start_from_file(&path);
    assert!(
        !bak.exists(),
        "X-229: old prefs file must not be marked corrupt"
    );
    assert_eq!(st.app.look, want);
    assert_eq!(st.theme_id, "gruvbox");
    t104_connect_with_themes(&mut st, T45_A, "alice", 1_000, T104_THEMES_WITH_GALLERY);
    assert_eq!(st.app.look, want);
    assert_eq!(st.active_server_look().map(|t| t.id.as_str()), None);
}

#[inline(never)]
fn t104_x229_load_unscoped_server_look(dir: &std::path::Path) {
    let path = dir.join("prefs.json");
    let bak = dir.join("prefs.json.bak");
    std::fs::write(&path, r#"{"look":"gallery-look","themeId":"gruvbox"}"#)
        .expect("write unscoped server look prefs");
    let mut st = t104_start_from_file(&path);
    assert!(
        !bak.exists(),
        "X-229: prefs with a server look id in `look` must load without loss"
    );
    assert_eq!(st.theme_id, "gruvbox");
    t104_connect_with_themes(&mut st, T45_A, "alice", 1_000, T104_THEMES_WITH_GALLERY);
    assert_eq!(
        st.active_server_look().map(|t| t.id.as_str()),
        Some("gallery-look"),
        "X-229: unscoped server look id in `look` must apply at hello when present"
    );
}

#[test]
fn t104_x229_old_prefs_look_still_loads() {
    let dir = std::env::temp_dir().join(format!("pp-t104-old-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");

    t104_x229_load_old_builtin_look(
        &dir,
        r#"{"look":"lantern","themeId":"gruvbox"}"#,
        ThemeLook::Lantern,
    );
    t104_x229_load_old_builtin_look(
        &dir,
        r#"{"look":"pocket","themeId":"gruvbox"}"#,
        ThemeLook::Pocket,
    );
    t104_x229_load_old_builtin_look(&dir, r#"{"themeId":"gruvbox"}"#, ThemeLook::Pocket);
    t104_x229_load_unscoped_server_look(&dir);

    let _ = std::fs::remove_dir_all(&dir);
}

// ── T-134: PiP quote and draft clear on scope change (X-296) ────────────────

#[inline(never)]
fn t134_x296_person_change_clears_pip() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    st.ask_pip_about("alice quoted passage", Some(42));
    st.pip_edit.replace_text("alice draft for PiP");
    assert!(st.pip_quote.is_some());
    assert_eq!(st.pip_edit.text, "alice draft for PiP");

    st.take_backend_event(t45_hello("bob", 2_000));
    assert!(
        st.pip_quote.is_none(),
        "X-296: switching person must drop PiP's quote"
    );
    assert!(
        st.pip_edit.text.is_empty(),
        "X-296: switching person must clear PiP's draft, got: {:?}",
        st.pip_edit.text
    );
}

#[inline(never)]
fn t134_x296_server_change_clears_pip() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    st.ask_pip_about("server A passage", Some(7));
    st.pip_edit.replace_text("server A draft");
    assert!(st.pip_quote.is_some());
    assert_eq!(st.pip_edit.text, "server A draft");

    st.take_backend_event(BackendEvent::Server(ServerEvent::Connected {
        url: T45_B.into(),
    }));
    assert!(
        st.pip_quote.is_none(),
        "X-296: switching server must drop PiP's quote"
    );
    assert!(
        st.pip_edit.text.is_empty(),
        "X-296: switching server must clear PiP's draft, got: {:?}",
        st.pip_edit.text
    );
}

#[test]
fn t134_x296_scope_change_drops_pip_quote_and_draft() {
    t134_x296_person_change_clears_pip();
    t134_x296_server_change_clears_pip();
}

// ── A11Y-26: Sidebar fold state kept across restart (X-329) ─────────────────

#[inline(never)]
fn a11y26_x329_check_restart_roundtrip() {
    use std::sync::Mutex;

    let writes: Arc<Mutex<Vec<pp_state::LocalPrefs>>> = Arc::default();
    let sink = Arc::clone(&writes);
    let mut st = t45_window();
    st.set_prefs_saver_for_test(
        std::time::Duration::from_secs(3600),
        Arc::new(move |prefs| {
            sink.lock().unwrap().push(prefs.clone());
            Ok(())
        }),
    );
    t45_connect(&mut st, T45_A, "alice", 1_000);
    st.drain_events();

    // Fold a date bucket, a folder group, a Priority group, open Quiet, and add a
    // transcript activity key (which is NOT a sidebar group and must not be persisted).
    st.app.expanded_groups.insert("sb-bucket:today".into());
    st.app
        .expanded_groups
        .insert("sb-folder:/work/alpha".into());
    st.app.expanded_groups.insert("sb-group:ready".into());
    st.app.expanded_groups.insert("42:ag-1".into());
    st.quiet_expanded = true;

    // A fold change triggers a debounced prefs save on drain_events, just like unread.
    st.drain_events();

    let mut st = t45_restart(st);
    // The debounced writer flushes on drop of the previous window.
    let saved_count = writes.lock().unwrap().len();
    assert_eq!(
        saved_count, 1,
        "X-329: fold state change must queue a prefs save via save_prefs_if_kept_changed"
    );

    t45_connect(&mut st, T45_A, "alice", 2_000);
    assert!(
        st.app.expanded_groups.contains("sb-bucket:today"),
        "X-329: folded date bucket must survive restart"
    );
    assert!(
        st.app.expanded_groups.contains("sb-folder:/work/alpha"),
        "X-329: folded folder group must survive restart"
    );
    assert!(
        st.app.expanded_groups.contains("sb-group:ready"),
        "X-329: folded Priority group must survive restart"
    );
    assert!(
        st.quiet_expanded,
        "X-329: opened Quiet group must survive restart"
    );
    assert!(
        !st.app.expanded_groups.contains("42:ag-1"),
        "X-329: transcript activity fold key must not leak into sidebar closed_groups"
    );
}

#[test]
fn a11y26_x329_fold_state_survives_restart() {
    a11y26_x329_check_restart_roundtrip();
}

#[inline(never)]
fn a11y26_x329_check_old_prefs() {
    let dir = std::env::temp_dir().join(format!("pp-a11y26-old-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("prefs.json");
    // Shape of prefs.json at 7f3c2ca: scopes without `closedGroups`.
    std::fs::write(
        &path,
        br#"{
            "look": "pocket",
            "themeId": "gruvbox",
            "scopes": [
                {
                    "origin": "http://127.0.0.1:4001",
                    "person": "alice",
                    "seenSince": 1000,
                    "unread": [5],
                    "pinnedSessions": [7]
                }
            ]
        }"#,
    )
    .unwrap();

    let loaded = pp_state::LocalPrefs::load_from(&path);
    assert!(
        !dir.join("prefs.json.bak").exists(),
        "X-329: old prefs.json without closedGroups must load cleanly without backup"
    );
    let _ = std::fs::remove_dir_all(&dir);

    let mut st = t45_window();
    st.hydrate_from_prefs(loaded);
    t45_connect(&mut st, T45_A, "alice", 2_000);
    assert!(
        st.app.expanded_groups.is_empty(),
        "X-329: old prefs without closedGroups must leave all default-open groups open"
    );
    assert!(
        !st.quiet_expanded,
        "X-329: old prefs without closedGroups must leave Quiet folded by default"
    );
    assert_eq!(
        st.app.pinned_sessions,
        vec![7],
        "X-329: existing scoped fields must still load alongside missing closedGroups"
    );
}

#[test]
fn a11y26_x329_old_prefs_file_loads() {
    a11y26_x329_check_old_prefs();
}

#[inline(never)]
fn a11y26_x329_check_per_server() {
    let mut st = t45_window();
    t45_connect(&mut st, T45_A, "alice", 1_000);
    st.app.expanded_groups.insert("sb-bucket:today".into());
    st.app
        .expanded_groups
        .insert("sb-folder:/work/alpha".into());
    st.quiet_expanded = true;

    // Switching to server B clears A's folds and starts B with defaults.
    t45_connect(&mut st, T45_B, "alice", 1_100);
    assert!(
        st.app.expanded_groups.is_empty(),
        "X-329: switching to server B must clear server A's folded groups"
    );
    assert!(
        !st.quiet_expanded,
        "X-329: switching to server B must reset Quiet to its default folded state"
    );

    // Fold a different set on server B.
    st.app.expanded_groups.insert("sb-bucket:earlier".into());
    st.app.expanded_groups.insert("sb-folder:/work/beta".into());

    // Switching back to server A restores A's set (not B's).
    t45_connect(&mut st, T45_A, "alice", 1_200);
    assert!(st.app.expanded_groups.contains("sb-bucket:today"));
    assert!(st.app.expanded_groups.contains("sb-folder:/work/alpha"));
    assert!(!st.app.expanded_groups.contains("sb-bucket:earlier"));
    assert!(!st.app.expanded_groups.contains("sb-folder:/work/beta"));
    assert!(st.quiet_expanded);

    // After a restart, both servers keep their own sets.
    let mut st = t45_restart(st);
    t45_connect(&mut st, T45_B, "alice", 2_000);
    assert!(
        st.app.expanded_groups.contains("sb-bucket:earlier")
            && st.app.expanded_groups.contains("sb-folder:/work/beta")
            && !st.app.expanded_groups.contains("sb-bucket:today")
            && !st.quiet_expanded,
        "X-329: server B must keep its own fold set across restart"
    );

    t45_connect(&mut st, T45_A, "alice", 2_100);
    assert!(
        st.app.expanded_groups.contains("sb-bucket:today")
            && st.app.expanded_groups.contains("sb-folder:/work/alpha")
            && !st.app.expanded_groups.contains("sb-bucket:earlier")
            && st.quiet_expanded,
        "X-329: server A must keep its own fold set across restart"
    );

    // Another person on server A has their own empty set.
    st.take_backend_event(t45_hello("bob", 2_200));
    assert!(
        st.app.expanded_groups.is_empty() && !st.quiet_expanded,
        "X-329: another person on the same server must not inherit alice's fold state"
    );
}

#[test]
fn a11y26_x329_fold_state_is_per_server() {
    a11y26_x329_check_per_server();
}

#[test]
fn pubfix1_new_session_without_server_folder_has_no_hard_coded_home() {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, false);
    st.app.server_meta.default_cwd = None;
    st.app.server_meta.home = None;
    st.run_named_action("new-session");
    assert_eq!(st.app.active_modal, Some(ActiveModal::NewSession));
    assert_eq!(
        st.app.new_session_cwd, "",
        "no server folder: the field stays empty"
    );
    assert_eq!(st.new_session_cwd_edit.text, "");
    let mut browse = None;
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::App(AppAction::BrowseFs { path, .. }) = cmd {
            browse = Some(path);
        }
    }
    assert_eq!(
        browse,
        Some(None),
        "the browse asks the server for its own default folder"
    );

    st.app.server_meta.home = Some("/home/user".into());
    st.run_named_action("new-session");
    assert_eq!(
        st.app.new_session_cwd, "/home/user",
        "the server home is the fallback"
    );
    let mut browse = None;
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::App(AppAction::BrowseFs { path, .. }) = cmd {
            browse = Some(path);
        }
    }
    assert_eq!(browse, Some(Some("/home/user".to_string())));
}

fn cg01_peek_cmds(
    rx: &mut tokio_mpsc::UnboundedReceiver<BackendCommand>,
) -> Vec<Vec<ConversationId>> {
    t19_drain(rx)
        .into_iter()
        .filter_map(|c| match c {
            BackendCommand::App(AppAction::SubscribePeeks(ids)) => Some(ids),
            _ => None,
        })
        .collect()
}

fn cg01_sessions(worker_busy: bool) -> BackendEvent {
    let lead = pp_protocol::SessionListItem {
        id: 10,
        ..Default::default()
    };
    let worker = pp_protocol::SessionListItem {
        id: 11,
        busy: worker_busy,
        linked_from: Some(pp_protocol::types::LinkRef { id: 10 }),
        ..Default::default()
    };
    let other = pp_protocol::SessionListItem {
        id: 12,
        busy: true,
        ..Default::default()
    };
    BackendEvent::Server(ServerEvent::Sessions(vec![lead, worker, other]))
}

/// CG-01: with Peeks closed, the open session's working linked session gets its peeks (the team
/// bar says what it does now), and they end when the team stops. An idle app holds none.
#[test]
fn cg01_team_bar_subscribes_peeks_with_peeks_closed() {
    let (mut st, mut rx) = t19_connected();
    assert_eq!(st.app.inspector, InspectorTab::None);

    st.apply_backend_event(cg01_sessions(false));
    assert!(
        cg01_peek_cmds(&mut rx).is_empty(),
        "no working team: no subscription"
    );
    assert_eq!(st.wanted_peek_ids(), Vec::<ConversationId>::new());

    st.apply_backend_event(cg01_sessions(true));
    assert!(cg01_peek_cmds(&mut rx).is_empty());
    settle_peeks(&mut st, &[(super::PeekTarget::Team(10, 11), true)]);
    assert_eq!(
        cg01_peek_cmds(&mut rx),
        vec![vec![11]],
        "a working linked session of the open session: its peeks, not the busy stranger 12"
    );

    st.apply_backend_event(cg01_sessions(true));
    assert!(cg01_peek_cmds(&mut rx).is_empty(), "same team: no resend");

    st.apply_backend_event(cg01_sessions(false));
    settle_peeks(&mut st, &[(super::PeekTarget::Team(10, 11), false)]);
    assert_eq!(
        cg01_peek_cmds(&mut rx),
        vec![Vec::<ConversationId>::new()],
        "the team stopped: an empty list ends the peeks"
    );
    st.drain_events();
    assert!(
        cg01_peek_cmds(&mut rx).is_empty(),
        "idle: nothing more is sent"
    );
}

/// CG-01: a working subagent of the open room counts too, and the Peeks tab's tiles come first.
#[test]
fn cg01_subagent_and_peeks_tab_share_one_list() {
    let (mut st, mut rx) = t19_connected();
    let mut room = pp_state::RoomState::default();
    room.header.id = 10;
    room.subagents.push(pp_protocol::types::SubagentSummary {
        conversation_id: 77,
        busy: true,
        ..Default::default()
    });
    st.app.rooms.insert(10, room);
    settle_peeks(&mut st, &[(super::PeekTarget::Team(10, 77), true)]);
    assert_eq!(cg01_peek_cmds(&mut rx), vec![vec![77]]);

    for sess in &mut st.app.sessions {
        if sess.id == 11 || sess.id == 12 {
            sess.busy = true;
        }
    }
    st.open_inspector(InspectorTab::Peeks);
    use super::PeekTarget::Tile;
    settle_peeks(&mut st, &[(Tile(11), true), (Tile(12), true)]);
    let sent = cg01_peek_cmds(&mut rx);
    assert_eq!(sent.last(), Some(&vec![11, 12, 77]), "{sent:?}");
}

// ── P-061: view cache (instant redraw from device after restart) ──────────────

fn p061_temp_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pp-desktop-view-cache-{label}-{}",
        uuid::Uuid::new_v4()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn p061_entry(id: u64, text: &str) -> pp_protocol::types::ClientEntry {
    serde_json::from_value(serde_json::json!({"kind": "user", "id": id, "text": text}))
        .expect("client entry")
}

fn p061_room_with(entries: &[(u64, &str)]) -> pp_state::RoomState {
    let mut room = pp_state::RoomState::default();
    room.header.id = 7;
    for (id, text) in entries {
        room.order.push(*id);
        room.entries.insert(*id, p061_entry(*id, text));
    }
    room
}

fn p061_state(server: &str, person: &str, dir: &std::path::Path) -> DesktopState {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new(Some(tx), None);
    st.app.user.id = person.into();
    st.app.user.name = "Owner".into();
    st.app.user.role = "owner".into();
    st.app.server_url = server.into();
    st.view_cache.dir = Some(dir.to_path_buf());
    st.app.sessions.push(pp_protocol::types::SessionListItem {
        id: 7,
        title: Some("Cached session".into()),
        cwd: "/w".into(),
        ..Default::default()
    });
    st.app.sessions.push(pp_protocol::types::SessionListItem {
        id: 8,
        title: Some("Other session".into()),
        cwd: "/other".into(),
        ..Default::default()
    });
    st
}

#[test]
fn p061_cached_transcript_redraws_before_server_view() {
    let dir = p061_temp_dir("redraw");
    let seed = p061_room_with(&[(1, "cached one"), (2, "cached two")]);
    let snapshot =
        pp_state::view_cache::snapshot_for_room("https://pocket.example:443", "u1", 7, &seed, 1)
            .expect("snapshot");
    pp_state::view_cache::save_snapshot(&dir, &snapshot).expect("save snapshot");

    let mut st = p061_state("https://pocket.example", "u1", &dir);
    st.dispatch(AppAction::SwitchSession(Some(7)));

    let room = st.app.rooms.get(&7).expect("cached room drawn at once");
    assert_eq!(room.order, vec![1, 2]);
    assert_eq!(
        room.entries.get(&1).map(|e| e.id()),
        Some(1),
        "cached entries are drawn before any server View"
    );
    assert!(st.view_cache.stale.contains(&7));

    let mut rt = rune::Runtime::new(
        st,
        crate::ui::render_root,
        (1280.0, 900.0),
        rune::Env::new(true, 1.0),
    );
    for step in 0..3 {
        rt.frame(step as f64 * 0.016);
    }
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("view-cache-banner")),
        "P-061: stale cached transcript must show the loading banner"
    );

    let payload: pp_protocol::types::ViewPayload = serde_json::from_value(serde_json::json!({
        "full": true,
        "conversation": {"id": 7, "title": "Cached session", "cwd": "/w"},
        "order": [2, 3],
        "entries": [
            {"kind": "user", "id": 2, "text": "server two"},
            {"kind": "user", "id": 3, "text": "server three"}
        ]
    }))
    .expect("view payload");
    rt.update(|s, _| {
        s.apply_backend_event(crate::worker::BackendEvent::Server(
            pp_protocol::types::ServerEvent::View(Box::new(payload)),
        ));
    });

    assert!(
        !rt.state.view_cache.stale.contains(&7),
        "P-061: server View clears the stale marker"
    );
    let room = rt.state.app.rooms.get(&7).expect("room after view");
    assert_eq!(room.order, vec![2, 3], "P-061: server window wins");
    let text_of = |id: u64| match room.entries.get(&id) {
        Some(pp_protocol::types::ClientEntry::User { text, .. }) => text.clone(),
        _ => String::new(),
    };
    assert_eq!(text_of(2), "server two");
    assert_eq!(text_of(3), "server three");
    let updated = pp_state::view_cache::load_snapshot(&dir, "https://pocket.example:443", "u1", 7)
        .expect("fresh view saved");
    assert_eq!(
        updated.entries.last().map(|e| e.id()),
        Some(3),
        "P-061: server view updates the device snapshot"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p061_cache_is_scoped_by_server_person_and_room() {
    let dir = p061_temp_dir("scope");
    let seed = p061_room_with(&[(1, "cached one")]);
    let snapshot =
        pp_state::view_cache::snapshot_for_room("https://pocket.example:443", "u1", 7, &seed, 1)
            .expect("snapshot");
    pp_state::view_cache::save_snapshot(&dir, &snapshot).expect("save snapshot");

    let mut other_server = p061_state("https://other.example", "u1", &dir);
    other_server.dispatch(AppAction::SwitchSession(Some(7)));
    assert!(
        other_server
            .app
            .rooms
            .get(&7)
            .is_none_or(|r| r.order.is_empty()),
        "P-061: snapshot from another server must not show"
    );
    assert!(other_server.view_cache.stale.is_empty());

    let mut other_room = p061_state("https://pocket.example", "u1", &dir);
    other_room.app.sessions.push(pp_protocol::types::SessionListItem {
        id: 9,
        title: Some("Room nine".into()),
        cwd: "/w".into(),
        ..Default::default()
    });
    other_room.dispatch(AppAction::SwitchSession(Some(9)));
    assert!(
        other_room
            .app
            .rooms
            .get(&9)
            .is_none_or(|r| r.order.is_empty()),
        "P-061: snapshot for room 7 must not show in room 9"
    );

    let mut other_person = p061_state("https://pocket.example", "u2", &dir);
    other_person.dispatch(AppAction::SwitchSession(Some(7)));
    assert!(
        other_person
            .app
            .rooms
            .get(&7)
            .is_none_or(|r| r.order.is_empty()),
        "P-061: another person's snapshot must not show"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p061_switching_away_saves_the_server_synced_room() {
    let dir = p061_temp_dir("switch");
    let mut st = p061_state("https://pocket.example", "u1", &dir);
    let room = st.app.rooms.entry(7).or_default();
    room.header.id = 7;
    room.order = vec![10, 11];
    room.entries.insert(10, p061_entry(10, "synced ten"));
    room.entries.insert(11, p061_entry(11, "synced eleven"));
    st.app.active_session = Some(7);

    st.dispatch(AppAction::SwitchSession(Some(8)));

    let saved = pp_state::view_cache::load_snapshot(&dir, "https://pocket.example:443", "u1", 7)
        .expect("leaving room saved to device");
    assert_eq!(saved.entries.len(), 2);
    assert_eq!(saved.entries[0].id(), 10);
    assert_eq!(saved.entries[1].id(), 11);
    let _ = std::fs::remove_dir_all(&dir);
}
