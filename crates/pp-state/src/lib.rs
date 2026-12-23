pub mod auth_flow;
pub mod changes_view;
pub mod commands;
pub mod demo;
pub mod family;
pub mod features;
pub mod paths;
pub mod prefs;
pub mod priority;
pub mod priority_rows;
pub mod reducer;
pub mod saved_connection;
pub mod state;
pub mod surfaces_expr;
pub mod themes;
pub mod view_cache;

pub use auth_flow::{AuthFlowDone, AuthFlowState};
pub use changes_view::*;
pub use commands::*;
pub use demo::*;
pub use family::*;
pub use pp_protocol::types;
pub use prefs::*;
pub use priority::{
    Need, Priority, RowStatus, SeenClock, SessionMark, Slot, Work, WorkCounts, failing_count,
    live_subagents, session_mark,
};
pub use priority_rows::{
    FAMILY_SHOWN, PriorityItem, PriorityRow, family_filter, family_items, first_items, priority_rows,
    row_count,
};
pub use reducer::*;
pub use saved_connection::{
    SAVED_CONNECTION_FILE, SavedConnection, SavedConnectionLoad, canonical_server_url,
    default_connection_path,
};
pub use state::*;
pub use surfaces_expr::*;
pub use themes::*;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        AgentConfigView, BranchStatus, ClientBlock, ClientEntry, ClientLiveUpdate,
        ConversationHeader, ConversationStats, InboxItem, LiveBlockItem, LiveGeneration,
        LiveMessagePayload, PinItem, ServerEvent, SessionApprovalBrief, SessionListItem,
        SubagentSummary, ViewPayload,
    };
    use serde_json::json;

    use crate::{
        ActivityItem, AppState, ConnectionStatus, InspectorTab, LauncherItemKind, PeopleTab,
        SendMode, ThemeLook, TranscriptSegment, apply_demo_scene, apply_live_message_delta,
        apply_server_event, build_transcript_segments, filter_sessions, filter_slash_commands,
        folder_color_hex, group_sessions_priority, palette_by_id, query_launcher, PALETTES,
    };

    #[test]
    fn palettes_and_folder_colors_are_complete_and_deterministic() {
        assert_eq!(PALETTES.len(), 25);
        assert_eq!(PALETTES[0].id, "pocket-dark");
        assert_eq!(PALETTES[0].bg, 0x14161b);
        assert_eq!(PALETTES[0].brand, 0xff7a5c);
        let (light_idx, light) = palette_by_id("pocket-light").unwrap();
        assert_eq!(light_idx, 18, "the first light palette, after the 18 dark ones");
        assert!(light.is_light);
        let (lantern_idx, lantern) = palette_by_id("lantern").unwrap();
        assert_eq!(lantern_idx, PALETTES.len() - 1);
        assert_eq!(lantern.look_hint, ThemeLook::Lantern);

        for id in [
            "pocket-dark",
            "pocket-light",
            "lantern",
            "tokyo-night",
            "catppuccin-mocha",
            "catppuccin-latte",
            "nord",
            "gruvbox",
            "kanagawa",
            "everforest",
            "rose-pine-light",
            "matte-black",
            "osaka-jade",
            "lumon",
            "ethereal",
            "flexoki-light",
            "hackerman",
            "last-horizon",
            "lupine",
            "miasma",
            "retro-82",
            "ristretto",
            "solitude",
            "vantablack",
            "white",
        ] {
            assert!(palette_by_id(id).is_some(), "missing palette {id}");
        }

        let c1 = folder_color_hex("/home/user/Development/pi-pocket-rune");
        let c2 = folder_color_hex("/home/user/Development/pi-pocket-rune/");
        assert_eq!(c1, c2);
        assert_eq!(SendMode::Steer.as_api_str(), "steer");
        assert_eq!(SendMode::FollowUp.as_api_str(), "followUp");
        assert_eq!(SendMode::Interrupt.as_api_str(), "interrupt");
    }

    #[test]
    fn live_delta_full_and_incremental() {
        let mut blocks = Vec::new();

        // Full replacement (keep: None)
        apply_live_message_delta(
            &mut blocks,
            &LiveMessagePayload {
                keep: None,
                blocks: vec![
                    LiveBlockItem::Thinking {
                        from: None,
                        text: "Checking".into(),
                        redacted: None,
                        partial: Some(true),
                    },
                    LiveBlockItem::Text {
                        from: None,
                        text: "Hello—".into(), // 6 UTF-16 units, 8 UTF-8 bytes
                    },
                ],
            },
        )
        .expect("the delta fits");
        assert_eq!(blocks.len(), 2);

        // Incremental delta on block 1 using UTF-16 offset 6
        apply_live_message_delta(
            &mut blocks,
            &LiveMessagePayload {
                keep: Some(1),
                blocks: vec![LiveBlockItem::Text {
                    from: Some(6),
                    text: "world!".into(),
                }],
            },
        )
        .expect("the delta fits");
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0],
            ClientBlock::Thinking {
                text: "Checking".into(),
                redacted: None,
                partial: Some(true),
            }
        );
        assert_eq!(
            blocks[1],
            ClientBlock::Text {
                text: "Hello—world!".into(),
            }
        );

        // Incremental update on Thinking block + appending a ToolCall
        apply_live_message_delta(
            &mut blocks,
            &LiveMessagePayload {
                keep: Some(0),
                blocks: vec![
                    LiveBlockItem::Thinking {
                        from: Some(8),
                        text: " done.".into(),
                        redacted: None,
                        partial: Some(false),
                    },
                    LiveBlockItem::ToolCall {
                        id: "c1".into(),
                        name: "bash".into(),
                        args: json!({"command": "cargo test"}),
                        clipped: None,
                        partial: Some(false),
                    },
                ],
            },
        )
        .expect("the delta fits");
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0],
            ClientBlock::Thinking {
                text: "Checking done.".into(),
                redacted: None,
                partial: Some(false),
            }
        );
        assert!(matches!(blocks[1], ClientBlock::ToolCall { ref id, .. } if id == "c1"));
    }

    #[test]
    fn incremental_view_preserves_slow_fields_and_merges_order_from() {
        let mut state = AppState::default();

        // Full view frame sets slow-changing fields and initial entries
        let full_view = ViewPayload {
            full: true,
            conversation: ConversationHeader {
                id: 42,
                title: "Initial Title".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            entries: vec![
                ClientEntry::User {
                    id: 1,
                    text: "Hi".into(),
                    images: 0,
                    from: None,
                    files: None,
                    at: None,
                    presentation: None,
                },
                ClientEntry::Assistant {
                    id: 2,
                    blocks: vec![ClientBlock::Text {
                        text: "Hello".into(),
                    }],
                    stop_reason: Some("endTurn".into()),
                    error: None,
                    model: None,
                    provider: None,
                    at: None,
                    partial: None,
                },
            ],
            order: Some(vec![1, 2]),
            order_from: None,
            live: ClientLiveUpdate::default(),
            agent: AgentConfigView::default(),
            stats: ConversationStats::default(),
            clients: 1,
            viewers: vec!["Jordan".into()],
            approvals: Vec::new(),
            inbox: Some(vec![InboxItem {
                id: 9,
                mode: "followUp".into(),
                by: None,
                name: None,
                text: Some("Queued msg".into()),
                label: None,
                summary: None,
            }]),
            held: Some(Vec::new()),
            subagents: Some(vec![SubagentSummary {
                conversation_id: 99,
                name: "helper".into(),
                status: "running".into(),
                model: None,
                waiting: None,
                task: None,
                busy: true,
                ..SubagentSummary::default()
            }]),
            subagents_held: Some(true),
            linked_reports_held: Some(true),
            artifacts: Some(vec![pp_protocol::types::SessionArtifact {
                id: "art-1".into(),
                title: "Spec".into(),
                r#type: "text/markdown".into(),
                kind: None,
                group: None,
                current: 2,
                versions: 2,
                size: 512,
                updated_at: 1000,
                ..pp_protocol::types::SessionArtifact::default()
            }]),
            trust: None,
            authors: None,
            reactions: None,
            pins: Some(vec![PinItem {
                entry_id: Some(2),
                chat_id: None,
                by: Some("Jordan".into()),
                at: None,
            }]),
            turns: None,
            plan: None,
            branch: Some(Some(BranchStatus::Branch {
                branch: "main".into(),
            })),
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

        apply_server_event(&mut state, ServerEvent::View(Box::new(full_view)));

        // Incremental view omits slow fields (None), appends entry 3 via order_from=2, and streams live text
        let inc_view = ViewPayload {
            full: false,
            conversation: ConversationHeader {
                id: 42,
                title: "Updated Title".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            entries: vec![ClientEntry::User {
                id: 3,
                text: "Next prompt".into(),
                images: 0,
                from: None,
                files: None,
                at: None,
                presentation: None,
            }],
            order: Some(vec![3]),
            order_from: Some(2),
            live: ClientLiveUpdate {
                busy: true,
                generation: Some(LiveGeneration {
                    attempt: 1,
                    message: Some(LiveMessagePayload {
                        keep: None,
                        blocks: vec![LiveBlockItem::Text {
                            from: None,
                            text: "Streaming...".into(),
                        }],
                    }),
                    retry: None,
                }),
                tools: Vec::new(),
                compactions: Vec::new(),
                limit: None,
            },
            agent: AgentConfigView::default(),
            stats: ConversationStats {
                cost: 0.05,
                ..ConversationStats::default()
            },
            clients: 2,
            viewers: vec!["Jordan".into(), "Elena".into()],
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

        apply_server_event(&mut state, ServerEvent::View(Box::new(inc_view)));

        let room = state.rooms.get(&42).expect("room 42 exists");
        assert_eq!(room.header.title, "Updated Title");
        assert_eq!(room.order, vec![1, 2, 3]);
        assert_eq!(room.entries.len(), 3);
        assert_eq!(room.inbox.len(), 1, "slow field inbox must be retained");
        assert_eq!(room.subagents.len(), 1, "slow field subagents must be retained");
        assert!(room.subagents_held, "slow field subagents_held must be retained");
        assert!(room.linked_reports_held, "slow field linked_reports_held must be retained");
        assert_eq!(room.artifacts.len(), 1, "slow field artifacts must be retained");
        assert_eq!(room.pins.len(), 1, "slow field pins must be retained");
        assert_eq!(
            room.branch.as_ref().map(BranchStatus::label),
            Some("main"),
            "slow field branch must be retained"
        );
        assert_eq!(
            room.live_blocks,
            vec![ClientBlock::Text {
                text: "Streaming...".into()
            }]
        );
    }

    #[test]
    fn priority_buckets_classification() {
        let mut state = AppState {
            sessions: vec![
                SessionListItem {
                    id: 1,
                    title: Some("Needs Approval".into()),
                    updated_at: 500,
                    busy: true,
                    approval: Some(SessionApprovalBrief {
                        id: "a1".into(),
                        conversation_id: 1,
                        tool: "bash".into(),
                        subject: "rm".into(),
                        reason: "destructive".into(),
                        requested_by: None,
                        form: None,
                        at: 500,
                        count: 1,
                    }),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 2,
                    title: Some("Working".into()),
                    updated_at: 400,
                    busy: true,
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 3,
                    title: Some("Unread Finish".into()),
                    updated_at: 300,
                    ended_at: Some(300),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 4,
                    title: Some("Quiet Seen".into()),
                    updated_at: 200,
                    ended_at: Some(200),
                    ..SessionListItem::default()
                },
                SessionListItem {
                    id: 5,
                    title: Some("Archived".into()),
                    updated_at: 999,
                    archived: Some(true),
                    ..SessionListItem::default()
                },
            ],
            ..AppState::default()
        };
        state.seen_at.insert(3, 100);
        state.seen_at.insert(4, 200);

        let buckets = group_sessions_priority(&state);
        assert_eq!(buckets.needs_you.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(buckets.working.iter().map(|s| s.id).collect::<Vec<_>>(), vec![2]);
        assert_eq!(buckets.ready_to_read.iter().map(|s| s.id).collect::<Vec<_>>(), vec![3]);
        assert_eq!(buckets.quiet.iter().map(|s| s.id).collect::<Vec<_>>(), vec![4]);
        assert_eq!(filter_sessions(&state).len(), 4);
    }

    #[test]
    fn transcript_segments_group_activity() {
        let mut state = AppState::default();
        apply_demo_scene(&mut state, "chat");
        let room = state.active_room().expect("chat demo has active room");
        let segments = build_transcript_segments(room);

        // Expected sequence in demo room 101:
        // [Entry(User 1), ActivityGroup(2 thinking + 3 tools paired w/ results 3,4,6), Entry(Assistant 7), Entry(User 8)]
        assert_eq!(segments.len(), 4);
        assert!(matches!(segments[0], TranscriptSegment::Entry(ClientEntry::User { id: 1, .. })));
        match &segments[1] {
            TranscriptSegment::ActivityGroup {
                items,
                total_tools,
                has_error,
                has_running,
                ..
            } => {
                assert_eq!(*total_tools, 3);
                assert!(!has_error);
                assert!(!has_running);
                let thinking_count = items
                    .iter()
                    .filter(|i| matches!(i, ActivityItem::Thinking { .. }))
                    .count();
                let paired_tools = items
                    .iter()
                    .filter(|i| matches!(i, ActivityItem::Tool { result: Some(_), .. }))
                    .count();
                assert_eq!(thinking_count, 2);
                assert_eq!(paired_tools, 3);
            }
            other => panic!("expected ActivityGroup at index 1, got {other:?}"),
        }
        assert!(matches!(
            segments[2],
            TranscriptSegment::Entry(ClientEntry::Assistant { id: 7, .. })
        ));
        assert!(matches!(segments[3], TranscriptSegment::Entry(ClientEntry::User { id: 8, .. })));
    }

    #[test]
    fn launcher_prefixes_and_slash_commands() {
        let mut state = AppState::default();
        apply_demo_scene(&mut state, "chat");

        let actions = query_launcher(&state, ">sidebar");
        assert!(!actions.is_empty());
        assert!(actions
            .iter()
            .all(|i| matches!(i.kind, LauncherItemKind::Action(_))));
        assert!(actions
            .iter()
            .any(|i| matches!(i.kind, LauncherItemKind::Action("toggle-sidebar"))));
        assert!(filter_slash_commands("/split").is_empty());

        let sessions = query_launcher(&state, "@lancet");
        assert!(!sessions.is_empty());
        assert!(sessions
            .iter()
            .all(|i| matches!(i.kind, LauncherItemKind::Session(_))));
        assert!(sessions
            .iter()
            .any(|i| matches!(i.kind, LauncherItemKind::Session(102))));

        let themes = query_launcher(&state, "#lantern");
        assert!(!themes.is_empty());
        assert!(themes.iter().any(|i| matches!(i.kind, LauncherItemKind::Look(ThemeLook::Lantern))));
        assert!(themes.iter().any(|i| matches!(i.kind, LauncherItemKind::Theme(_))));

        let unified = query_launcher(&state, "tokyo");
        assert!(unified.iter().any(|i| i.title == "Tokyo Night"));

        let slash = filter_slash_commands("/pl");
        assert_eq!(slash.first().map(|c| c.name), Some("plan"));
    }

    #[test]
    fn demo_scenes_populate_cleanly() {
        let mut state = AppState::default();

        apply_demo_scene(&mut state, "home");
        assert!(state.active_session.is_none());
        assert_eq!(state.sessions.len(), 7);
        assert_eq!(state.needs_you_count(), 1);
        assert_eq!(state.working_count(), 2);
        assert_eq!(state.ready_to_read_count(), 2);
        assert_eq!(group_sessions_priority(&state).quiet.len(), 2);

        apply_demo_scene(&mut state, "chat");
        assert_eq!(state.active_session, Some(101));
        let room = state.active_room().unwrap();
        assert_eq!(room.context_percent(), Some(42.0));
        assert_eq!(room.approvals.len(), 1);
        assert_eq!(room.inbox.len(), 1);

        apply_demo_scene(&mut state, "diff");
        assert_eq!(state.inspector, InspectorTab::Changes);
        assert_eq!(state.active_room().unwrap().changed_files_count(), 4);
        assert!(state.active_room().unwrap().selected_diff_patch.is_some());

        apply_demo_scene(&mut state, "people");
        assert_eq!(state.inspector, InspectorTab::People);
        assert_eq!(state.people_tab, PeopleTab::Chat);
        assert_eq!(state.active_room().unwrap().presence.len(), 3);
        assert_eq!(state.active_room().unwrap().chat.len(), 3);
        assert!(state.active_room().unwrap().notes.is_some());
        assert_eq!(state.active_room().unwrap().pins.len(), 2);

        apply_demo_scene(&mut state, "launcher");
        assert!(state.launcher_open);

        apply_demo_scene(&mut state, "lantern");
        assert_eq!(state.look, ThemeLook::Lantern);
        assert_eq!(state.active_palette().id, "lantern");

        apply_demo_scene(&mut state, "connect");
        assert_eq!(state.connection, ConnectionStatus::Disconnected);
        assert_eq!(state.active_modal, Some(crate::ActiveModal::Connect));
        assert!(state.active_session.is_none());
        assert!(state.sessions.is_empty());

        apply_demo_scene(&mut state, "appearance");
        assert_eq!(state.active_modal, Some(crate::ActiveModal::Appearance));
    }

    #[test]
    fn parity_view_surfaces_and_server_events() {
        use pp_protocol::types::{
            AuthEventPayload, BackgroundOutputResponse, BackgroundTaskItem, BrowserState,
            ExtSseEvent, ExtensionSettingsSchema, ExtensionsResponse, GuardStatus, MemoryView,
            PipStatus, ScheduleItem, SurfaceView,
        };

        let mut state = AppState::default();

        // Full view with 2 surfaces and 1 schedule
        let mut s_map = HashMap::new();
        s_map.insert(
            "surf-a".into(),
            SurfaceView {
                id: "surf-a".into(),
                title: "Card A".into(),
                status: "open".into(),
                ..SurfaceView::default()
            },
        );
        s_map.insert(
            "surf-b".into(),
            SurfaceView {
                id: "surf-b".into(),
                title: "Card B".into(),
                status: "open".into(),
                ..SurfaceView::default()
            },
        );

        let full_view = ViewPayload {
            full: true,
            conversation: ConversationHeader {
                id: 7,
                title: "Surfaces Room".into(),
                ..ConversationHeader::default()
            },
            entries: Vec::new(),
            order: Some(Vec::new()),
            order_from: None,
            live: ClientLiveUpdate::default(),
            agent: AgentConfigView::default(),
            stats: ConversationStats::default(),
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
            schedules: Some(vec![ScheduleItem {
                id: "sch-1".into(),
                text: "nightly check".into(),
                next: 1000,
                repeat: Some("daily".into()),
                every: None,
                zone: "UTC".into(),
                runs: 1,
                paused: None,
                compact_before: Some(true),
                version: None,
                by: None,
                paused_by: None,
                held: None,
                skipped: None,
                skipped_at: None,
                created_at: None,
            }]),
            surfaces: Some(s_map),
            surfaces_gone: None,
            decisions: None,
            linked_peers: None,
            artifacts_ended: None,
        };
        apply_server_event(&mut state, ServerEvent::View(Box::new(full_view)));

        // Incremental view updates surf-c and removes surf-a while preserving surf-b and schedules
        let mut inc_surfaces = HashMap::new();
        inc_surfaces.insert(
            "surf-c".into(),
            SurfaceView {
                id: "surf-c".into(),
                title: "Card C".into(),
                status: "open".into(),
                ..SurfaceView::default()
            },
        );
        let inc_view = ViewPayload {
            full: false,
            conversation: ConversationHeader {
                id: 7,
                title: "Surfaces Room".into(),
                ..ConversationHeader::default()
            },
            entries: Vec::new(),
            order: None,
            order_from: None,
            live: ClientLiveUpdate::default(),
            agent: AgentConfigView::default(),
            stats: ConversationStats::default(),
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
            surfaces: Some(inc_surfaces),
            surfaces_gone: Some(vec!["surf-a".into()]),
            decisions: None,
            linked_peers: None,
            artifacts_ended: None,
        };
        apply_server_event(&mut state, ServerEvent::View(Box::new(inc_view)));

        let room = state.rooms.get(&7).expect("room 7 exists");
        assert_eq!(room.schedules.len(), 1);
        assert!(!room.surfaces.contains_key("surf-a"));
        assert!(room.surfaces.contains_key("surf-b"));
        assert!(room.surfaces.contains_key("surf-c"));

        // ModelAutoCompactUpdated & SubagentModelsUpdated
        let mut compact_map = HashMap::new();
        compact_map.insert("anthropic/claude-sonnet-4-6".into(), 400_000);
        apply_server_event(&mut state, ServerEvent::ModelAutoCompactUpdated(compact_map));
        assert_eq!(
            state
                .server_meta
                .model_auto_compact_at
                .get("anthropic/claude-sonnet-4-6"),
            Some(&400_000)
        );
        apply_server_event(
            &mut state,
            ServerEvent::SubagentModelsUpdated(vec!["openai/gpt-5.4".into()]),
        );
        assert_eq!(state.server_meta.subagent_models, vec!["openai/gpt-5.4"]);

        // AuthEvent lifecycle
        apply_server_event(
            &mut state,
            ServerEvent::AuthEvent(AuthEventPayload {
                flow_id: "f1".into(),
                provider_id: "anthropic".into(),
                provider_name: "Anthropic".into(),
                step: "prompt".into(),
                prompt_id: Some("p1".into()),
                prompt: Some(json!({ "label": "API key" })),
                event: None,
                ok: None,
                login_type: None,
                error: None,
                details: None,
            }),
        );
        assert!(state.auth_flow.is_some());
        apply_server_event(
            &mut state,
            ServerEvent::AuthEvent(AuthEventPayload {
                flow_id: "f1".into(),
                provider_id: "anthropic".into(),
                provider_name: "Anthropic".into(),
                step: "done".into(),
                prompt_id: None,
                prompt: None,
                event: None,
                ok: Some(true),
                login_type: None,
                error: None,
                details: None,
            }),
        );
        assert!(state.auth_flow.is_none());

        // ExtEvent notice & settings update
        apply_server_event(
            &mut state,
            ServerEvent::ExtEvent(ExtSseEvent {
                module: "my-ext".into(),
                event: "notice".into(),
                data: json!({ "level": "info", "message": "Synced!" }),
            }),
        );
        assert!(
            state
                .notices
                .iter()
                .any(|n| n.message.contains("[my-ext] Synced!"))
        );

        // A `status` ext event is kept per module for screens that read it (P-151).
        apply_server_event(
            &mut state,
            ServerEvent::ExtEvent(ExtSseEvent {
                module: "hush".into(),
                event: "status".into(),
                data: json!({ "state": "missing", "tier": "lite" }),
            }),
        );
        assert_eq!(
            state
                .ext_statuses
                .get("hush")
                .and_then(|v| v.get("state"))
                .and_then(|v| v.as_str()),
            Some("missing")
        );

        // Room parity loaders: Memory, Background, Browser
        apply_server_event(
            &mut state,
            ServerEvent::MemoryLoaded {
                conversation_id: 7,
                view: MemoryView {
                    owner: true,
                    can_write: true,
                    ..MemoryView::default()
                },
            },
        );
        apply_server_event(
            &mut state,
            ServerEvent::BackgroundLoaded {
                conversation_id: 7,
                tasks: vec![BackgroundTaskItem {
                    id: "bg-1".into(),
                    task_id: 55,
                    command: "cargo test".into(),
                    cwd: "/tmp".into(),
                    status: "running".into(),
                    queued: false,
                    outcome: String::new(),
                    code: None,
                    started_at: 10,
                    ended_at: None,
                    notify: false,
                    source: None,
                }],
            },
        );
        apply_server_event(
            &mut state,
            ServerEvent::BackgroundOutputLoaded {
                conversation_id: 7,
                task_id: 55,
                output: BackgroundOutputResponse {
                    text: "ok\n".into(),
                    from: 0,
                    to: 3,
                    ..Default::default()
                },
            },
        );
        apply_server_event(
            &mut state,
            ServerEvent::BrowserStateLoaded {
                conversation_id: 7,
                state: BrowserState {
                    available: true,
                    open: true,
                    url: "http://localhost:3000".into(),
                    ..BrowserState::default()
                },
            },
        );
        let room = state.rooms.get(&7).unwrap();
        assert!(room.memory.as_ref().is_some_and(|m| m.owner));
        assert_eq!(room.background.len(), 1);
        assert_eq!(room.selected_bg_task, Some(55));
        assert_eq!(room.selected_bg_output.as_deref(), Some("ok\n"));
        assert_eq!(
            room.browser.as_ref().map(|b| b.url.as_str()),
            Some("http://localhost:3000")
        );

        // PiP & Extensions
        apply_server_event(
            &mut state,
            ServerEvent::PipUpdated(Some(PipStatus {
                id: 999,
                busy: true,
                ended_at: None,
            })),
        );
        assert_eq!(state.pip_status.as_ref().map(|p| p.id), Some(999));

        apply_server_event(
            &mut state,
            ServerEvent::ExtensionsLoaded(ExtensionsResponse {
                modules: Vec::new(),
                guard: GuardStatus {
                    available: true,
                    enabled: true,
                    ready: true,
                    ..GuardStatus::default()
                },
                drop_ins: None,
            }),
        );
        assert!(state.extensions.is_some());
        assert!(state.guard.ready);

        apply_server_event(
            &mut state,
            ServerEvent::ExtensionSettingsLoaded {
                slug: "my-ext".into(),
                schema: ExtensionSettingsSchema::default(),
            },
        );
        assert!(state.extension_settings.contains_key("my-ext"));

        // Parity launcher actions & slash commands
        let ext_actions = query_launcher(&state, ">extensions");
        assert!(
            ext_actions
                .iter()
                .any(|i| matches!(i.kind, LauncherItemKind::Action("extensions")))
        );
        let compact_actions = query_launcher(&state, ">auto-compact");
        assert!(
            compact_actions
                .iter()
                .any(|i| matches!(i.kind, LauncherItemKind::Action("settings")))
        );
        assert_eq!(
            filter_slash_commands("/ext").first().map(|c| c.name),
            Some("extensions")
        );
        assert_eq!(
            filter_slash_commands("/instr").first().map(|c| c.name),
            Some("instructions")
        );

        // Verify all web parity slash commands are registered
        for cmd in [
            "find",
            "export",
            "invite",
            "people",
            "subagents",
            "running",
            "tags",
            "cleanup",
            "updates",
            "trust",
        ] {
            assert!(
                filter_slash_commands(&format!("/{cmd}"))
                    .iter()
                    .any(|c| c.name == cmd),
                "missing slash command /{cmd}"
            );
        }
    }

    #[test]
    fn desktop_theme_palette_mapping_dark_and_light() {
        use crate::Palette;

        let mut dark = HashMap::new();
        dark.insert("background".into(), "#1a1b26".into());
        dark.insert("foreground".into(), "#c0caf5".into());
        dark.insert("accent".into(), "#7aa2f7".into());
        dark.insert("dark_background".into(), "#16161e".into());
        dark.insert("darker_background".into(), "#101017".into());
        dark.insert("lighter_background".into(), "#24283b".into());
        dark.insert("dark_foreground".into(), "#787c99".into());
        dark.insert("bright_foreground".into(), "#e0e8ff".into());
        dark.insert("selection".into(), "#2e3c64".into());
        dark.insert("red".into(), "#f7768e".into());
        dark.insert("yellow".into(), "#e0af68".into());
        dark.insert("orange".into(), "#ff9e64".into());
        dark.insert("green".into(), "#9ece6a".into());
        dark.insert("cyan".into(), "#7dcfff".into());
        dark.insert("blue".into(), "#7aa2f7".into());
        dark.insert("magenta".into(), "#bb9af7".into());
        dark.insert("mode".into(), "dark".into());

        let pal = Palette::from_desktop_theme("Tokyo Night", &dark);
        assert_eq!(pal.id, "desktop");
        assert_eq!(pal.name, "Tokyo Night");
        assert!(!pal.is_light);
        assert_eq!(pal.bg, 0x1a1b26);
        assert_eq!(pal.bg_dark, 0x16161e);
        assert_eq!(pal.bg_darker, 0x101017);
        assert_eq!(pal.bg_light, 0x24283b);
        assert_eq!(pal.fg, 0xc0caf5);
        assert_eq!(pal.fg_dim, 0x787c99);
        assert_eq!(pal.fg_bright, 0xe0e8ff);
        assert_eq!(pal.accent, 0x7aa2f7);
        assert_eq!(pal.brand, 0xff9e64);
        assert_eq!(pal.selection, 0x2e3c64);

        let mut light = HashMap::new();
        light.insert("background".into(), "#faf4ed".into());
        light.insert("foreground".into(), "#575279".into());
        light.insert("accent".into(), "#286983".into());
        light.insert("mode".into(), "light".into());
        let light_pal = Palette::from_desktop_theme("Rose Pine Dawn", &light);
        assert!(light_pal.is_light, "mode = light makes the palette light, as on the web (X-34)");
        assert_eq!(light_pal.bg, 0xfaf4ed);
        assert_eq!(light_pal.accent, 0x286983);
    }

    #[test]
    fn notices_match_web_ttl_cap_undo_preservation_and_front_order() {
        let mut st = AppState::new();

        st.push_notice("info", "Copied reply");
        assert_eq!(st.notices.len(), 1);
        assert_eq!(st.notices[0].life_secs, crate::NOTICE_INFO_TTL_SECS);
        assert_eq!(st.notices[0].remaining_secs, 4.5);

        st.push_action_notice("info", "Archived 1 session", "Undo");
        assert_eq!(st.notices.len(), 2);
        let undo_id = st.notices[1].id;
        assert_eq!(st.notices[1].life_secs, crate::NOTICE_ACTION_TTL_SECS);
        assert_eq!(st.notices[1].remaining_secs, 7.0);
        // Labeled action (Undo) takes front priority when nothing is hovered
        assert_eq!(st.front_notice(None).map(|n| n.id), Some(undo_id));
        // A currently hovered notice is NOT displaced by Undo
        let first_id = st.notices[0].id;
        assert_eq!(st.front_notice(Some(first_id)).map(|n| n.id), Some(first_id));

        // Burst of 5 errors and 6 infos: web `kept()` keeps at most 2 errors + (3 - 2) = 1 other,
        // while preserving the labeled Undo notice.
        for i in 1..=5 {
            st.push_notice("error", format!("Error {i}"));
        }
        for i in 1..=6 {
            st.push_notice("info", format!("Info {i}"));
        }

        let errors: Vec<&str> = st
            .notices
            .iter()
            .filter(|n| crate::is_error_notice_level(&n.level))
            .map(|n| n.message.as_str())
            .collect();
        let others: Vec<&str> = st
            .notices
            .iter()
            .filter(|n| n.label.is_none() && !crate::is_error_notice_level(&n.level))
            .map(|n| n.message.as_str())
            .collect();
        let undos: Vec<&str> = st
            .notices
            .iter()
            .filter(|n| n.label.is_some())
            .map(|n| n.message.as_str())
            .collect();

        assert_eq!(errors, vec!["Error 4", "Error 5"]);
        assert_eq!(others, vec!["Info 6"]);
        assert_eq!(undos, vec!["Archived 1 session"]);
        assert_eq!(
            st.notices
                .iter()
                .find(|n| n.message == "Error 5")
                .map(|n| n.life_secs),
            Some(crate::NOTICE_ERROR_TTL_SECS)
        );
    }

    /// TR-09 (+ST-15): `switched` is an answer to this tab's own switch; a late echo for an
    /// older click must not move the session on screen.
    #[test]
    fn t01_tr09_switched_echo_never_moves_active_session() {
        let mut state = AppState {
            active_session: Some(2),
            ..AppState::default()
        };
        for (seq, id) in [(1u64, 1u64), (2, 2)] {
            apply_server_event(
                &mut state,
                ServerEvent::Switched(pp_protocol::types::SwitchedEvent {
                    seq,
                    conversation_id: Some(id),
                }),
            );
            assert_eq!(state.active_session, Some(2), "after switched seq {seq}");
        }
        assert_eq!(state.switch_seq, 2);
    }

    #[test]
    fn t04_l036_action_notice_front_over_queued_pi_finished_and_clear_all() {
        let mut st = AppState::new();
        for (title, body, tag) in [
            (
                "Pi finished · Billing Webhook",
                "Reviewed retry backoff constants.",
                "done-10",
            ),
            (
                "Pi finished · Security Audit",
                "Checked all response headers.",
                "done-11",
            ),
        ] {
            apply_server_event(
                &mut st,
                ServerEvent::Notify(pp_protocol::types::EmbedderNotifyEvent {
                    title: title.into(),
                    body: body.into(),
                    url: String::new(),
                    tag: tag.into(),
                    urgency: "normal".into(),
                    approval: None,
                }),
            );
        }
        assert_eq!(st.notices.len(), 2);

        st.push_notice("info", "Copied reply");
        assert_eq!(st.notices.len(), 3);
        assert_eq!(
            st.front_notice(None).map(|n| n.message.as_str()),
            Some("Copied reply"),
            "local action feedback must jump ahead of queued background notices"
        );

        // Another info notice of the same kind ("Copied …") replaces the earlier copy toast.
        st.push_notice("info", "Copied export path");
        assert_eq!(
            st.notices
                .iter()
                .filter(|n| n.message.starts_with("Copied"))
                .count(),
            1,
            "same-kind copy info notices must replace each other"
        );
        assert_eq!(
            st.front_notice(None).map(|n| n.message.as_str()),
            Some("Copied export path")
        );

        st.clear_notices();
        assert!(st.notices.is_empty());
        assert!(st.front_notice(None).is_none());
    }

    /// X-149: a `seen` mark from another device bumps `sessions_rev` (the sidebar memo key);
    /// the same mark again does not.
    #[test]
    fn t57_x149_seen_from_another_device_bumps_sessions_rev() {
        let mut st = AppState::default();
        let before = st.sessions_rev;
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([("7".to_string(), 1_000_u64)])),
        );
        assert_eq!(st.seen_at.get(&7), Some(&1_000));
        assert_ne!(st.sessions_rev, before, "a new mark must redraw the sidebar");

        let after = st.sessions_rev;
        apply_server_event(
            &mut st,
            ServerEvent::Seen(HashMap::from([("7".to_string(), 1_000_u64)])),
        );
        assert_eq!(st.sessions_rev, after, "the same mark changes nothing");
    }

    /// X-101 / X-130: a background list, a running board and a peek bump their revisions.
    #[test]
    fn t57_x101_x130_background_and_peeks_bump_their_revisions() {
        let mut st = AppState::default();
        apply_server_event(
            &mut st,
            ServerEvent::BackgroundLoaded {
                conversation_id: 7,
                tasks: Vec::new(),
            },
        );
        assert_eq!(st.background_rev, 1);
        apply_server_event(&mut st, ServerEvent::RunningBoardLoaded(Default::default()));
        assert_eq!(st.background_rev, 2);
        apply_server_event(
            &mut st,
            ServerEvent::Peek(pp_protocol::types::PeekSummary {
                conversation_id: 7,
                lines: Vec::new(),
                agents: Vec::new(),
                approvals: Vec::new(),
            }),
        );
        assert_eq!(st.peeks_rev, 1);
    }
}
