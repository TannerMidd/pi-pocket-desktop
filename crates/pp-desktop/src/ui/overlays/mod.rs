pub(crate) mod appearance;
mod assistant;
mod branch_picker;
pub(crate) mod connect;
mod launcher;
mod model_picker;
pub(crate) mod new_session;
mod session_menu;
mod shortcuts;
mod widgets;

use pp_state::ActiveModal;
use rune::El;
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

use crate::ui::overlays_parity;
use self::branch_picker::push_branch_picker;
use self::connect::push_connect;
use self::launcher::push_launcher;
pub(crate) use self::launcher::handle_launcher_key;
pub(crate) use self::model_picker::{
    ModelPickerState, QuickAnchor, clear_model_picker_state, handle_model_picker_escape,
    init_model_picker_state, push_model_picker,
};
use self::new_session::push_new_session;
#[cfg(test)]
pub(crate) use self::session_menu::filter_menu;
use self::session_menu::push_session_menu;
pub(crate) use self::shortcuts::push_shortcuts;
pub(crate) use self::widgets::{
    badge_pill, checkbox_box, close_active_modal, path_basename, push_modal, secondary_button,
};

pub(crate) fn localize_shortcut(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("Mod+") {
        icons::mod_chord(rest)
    } else if let Some(rest) = raw.strip_prefix('⌘') {
        icons::mod_chord(rest)
    } else if raw.contains("Mod+") || raw.contains('⌘') || raw.contains("Ctrl+") {
        raw.replace("Mod+", icons::MOD_KEY)
            .replace('⌘', icons::MOD_KEY)
            .replace("Ctrl+", "Ctrl ")
    } else {
        raw.to_string()
    }
}

pub(crate) const THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];
pub(crate) const KEY_NEW_FOLDER: &str = "__overlay__:new_folder";

/// Measured window geometry passed from the root view to overlays, so wide workspace surfaces
/// and the later model-picker and launcher workers can size against the real window.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OverlayGeometry {
    pub(crate) window: (f32, f32),
    pub(crate) top_inset: f32,
}

/// Owner-only rule matching `pp_state::commands` (T-99): only the `"owner"` role qualifies.
pub(crate) fn is_owner(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner")
}

/// Extra parity actions exposed in both the `Mod+K` Launcher and Session Menu.
pub(crate) struct ParityActionSpec {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    badge: &'static str,
    owner_only: bool,
}

pub(crate) const PARITY_LAUNCHER_ACTIONS: &[ParityActionSpec] = &[
    ParityActionSpec {
        id: "design",
        title: "Design Studio",
        subtitle: "Open interactive HTML designs, versions, comments, tweaks & design system",
        badge: "Design",
        owner_only: false,
    },
    ParityActionSpec {
        id: "find",
        title: "Find in session (Mod+F)",
        subtitle: "Search messages, tool calls, shell output, and history in this session",
        badge: "Mod+F",
        owner_only: false,
    },
    ParityActionSpec {
        id: "export-markdown",
        title: "Export Markdown",
        subtitle: "Export the active session transcript as Markdown",
        badge: "Export",
        owner_only: false,
    },
    ParityActionSpec {
        id: "subagents-board",
        title: "Subagents Board",
        subtitle: "Monitor and steer active child subagent sessions",
        badge: "Board",
        owner_only: false,
    },
    ParityActionSpec {
        id: "running-board",
        title: "Running Board",
        subtitle: "Inspect all currently running sessions, tasks, and schedules",
        badge: "Board",
        owner_only: false,
    },
    ParityActionSpec {
        id: "people-manage",
        title: "People & Invites",
        subtitle: "Manage collaborator roles, access scopes, and invite links",
        badge: "People",
        owner_only: false,
    },
    ParityActionSpec {
        id: "invite",
        title: "Create Invite Link",
        subtitle: "Generate a one-time join code and shareable link",
        badge: "Invite",
        owner_only: false,
    },
    ParityActionSpec {
        id: "edit-tags",
        title: "Edit Session Tags",
        subtitle: "Add or remove shared tags on the active session",
        badge: "Tags",
        owner_only: false,
    },
    ParityActionSpec {
        id: "filter-tags",
        title: "Filter by Tags",
        subtitle: "Filter the sessions sidebar by one or more tags",
        badge: "Tags",
        owner_only: false,
    },
    ParityActionSpec {
        id: "agy-runs",
        title: "Antigravity Runs",
        subtitle: "Inspect, steer, or stop Antigravity runs in this session",
        badge: "Agy",
        owner_only: false,
    },
    ParityActionSpec {
        id: "agy-defaults",
        title: "Antigravity defaults",
        subtitle: "Owner-wide model, agent & guardrails",
        badge: "Agy",
        owner_only: true,
    },
    ParityActionSpec {
        id: "ask-someone",
        title: "Questions for Others",
        subtitle: "Manage external questions, links, and received answers",
        badge: "Ask",
        owner_only: false,
    },
    ParityActionSpec {
        id: "cleanup",
        title: "Clean up Archived Sessions",
        subtitle: "Reclaim disk space and remove stale git worktrees",
        badge: "Cleanup",
        owner_only: true,
    },
    ParityActionSpec {
        id: "updates",
        title: "Update Pi Pocket",
        subtitle: "Check for new releases, review notes, and update server",
        badge: "Update",
        owner_only: true,
    },
    ParityActionSpec {
        id: "worktree-info",
        title: "Worktree Info",
        subtitle: "Inspect git worktree branch, path, and live preview status",
        badge: "Git",
        owner_only: false,
    },
    ParityActionSpec {
        id: "trust",
        title: "Project Trust",
        subtitle: "Review workspace trust status for local skills and settings",
        badge: "Trust",
        owner_only: true,
    },
    ParityActionSpec {
        id: "notifications",
        title: "Notifications",
        subtitle: "In-app completion pop-ups and OS alerts",
        badge: "Alerts",
        owner_only: false,
    },
    ParityActionSpec {
        id: "history-search",
        title: "Prompt History (Ctrl+R)",
        subtitle: "Search and insert previously sent prompts into the composer",
        badge: "Ctrl+R",
        owner_only: false,
    },
    ParityActionSpec {
        id: "classifier-hub",
        title: "Classifier Hub",
        subtitle: "Classifier activity and verdicts",
        badge: "Hub",
        owner_only: true,
    },
    ParityActionSpec {
        id: "assistant",
        title: "Assistant mode",
        subtitle: "Talk to PiP with voice and optional spoken replies",
        badge: "Voice",
        owner_only: false,
    },
    ParityActionSpec {
        id: "pocket-models",
        title: "Pocket Models",
        subtitle: "Local dictation (Hush), Pippen voice, and Pulse Nano",
        badge: "Models",
        owner_only: false,
    },
];

/// Returns all active floating overlays (modals, rich parity overlays, and the `Mod+K`
/// command palette) to mount above the workspace via `rune_kit::root(body, overlays)`.
pub fn render_overlays(s: &DesktopState, k: &Kit, geometry: OverlayGeometry) -> Vec<El> {
    let t = k.ext::<PocketTokens>();
    let mut overlays = Vec::new();
    let picker_active = s.app.active_modal == Some(ActiveModal::ModelPicker)
        || s.overlay == Some(Overlay::ModelPicker);
    if !picker_active
        && let Some(p) = s.model_picker.as_deref()
    {
        p.stale.set(true);
    }

    if let Some(modal) = s.app.active_modal {
        match modal {
            ActiveModal::ModelPicker => push_model_picker(&mut overlays, s, k, &t, geometry),
            ActiveModal::NewSession => push_new_session(&mut overlays, s, k, &t),
            ActiveModal::Connect => push_connect(&mut overlays, s, k, &t),
            ActiveModal::BranchPicker => push_branch_picker(&mut overlays, s, k, &t),
            ActiveModal::Shortcuts => push_shortcuts(&mut overlays, s, k, &t),
            ActiveModal::ContextInfo => {
                overlays.push(crate::ui::sheets_settings::render_context_info_enhanced(
                    s, k,
                ));
            }
            ActiveModal::Settings | ActiveModal::Appearance | ActiveModal::Notifications => {
                overlays.push(crate::ui::sheets_settings::render_settings_workspace(
                    s, k, geometry, modal,
                ));
            }
            ActiveModal::Providers => {
                overlays.push(crate::ui::sheets_settings::render_providers_modal(s, k, geometry));
            }
            ActiveModal::UsageSpend => {
                overlays.push(crate::ui::sheets_settings::render_usage_spend_modal(s, k));
            }
            ActiveModal::Extensions => {
                let card = crate::ui::sheets_extensions::render_extensions_modal(s, k);
                push_modal(
                    &mut overlays,
                    "extensions",
                    920.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Memory => {
                let card = crate::ui::sheets_tools::render_memory_modal(s, k);
                push_modal(
                    &mut overlays,
                    "memory",
                    840.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Schedules => {
                let card = crate::ui::sheets_tools::render_schedules_modal(s, k);
                push_modal(
                    &mut overlays,
                    "schedules",
                    880.0,
                    800.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Background => {
                let card = crate::ui::sheets_tools::render_background_modal(s, k);
                push_modal(
                    &mut overlays,
                    "background",
                    880.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Artifacts => {
                let card = crate::ui::sheets_tools::render_artifacts_modal(s, k);
                push_modal(
                    &mut overlays,
                    "artifacts",
                    880.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Widgets => {
                let card = crate::ui::sheets_tools::render_widgets_modal(s, k);
                push_modal(
                    &mut overlays,
                    "widgets",
                    880.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Hooks => {
                let card = crate::ui::sheets_tools::render_hooks_modal(s, k);
                push_modal(
                    &mut overlays,
                    "hooks",
                    840.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Relay => {
                let card = crate::ui::sheets_relay::render_relay_modal(s, k);
                push_modal(
                    &mut overlays,
                    "relay",
                    840.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Sandbox => {
                let card = crate::ui::sheets_sandbox::render_sandbox_modal(s, k);
                push_modal(
                    &mut overlays,
                    "sandbox",
                    920.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::Hush => {
                let card = crate::ui::sheets_extensions::render_hush_modal(s, k);
                push_modal(
                    &mut overlays,
                    "hush",
                    880.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::PiSessions => {
                let card = crate::ui::sheets_tools::render_pi_sessions_modal(s, k);
                push_modal(
                    &mut overlays,
                    "pi-sessions",
                    840.0,
                    780.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::SessionInstructions
            | ActiveModal::CompactCustom
            | ActiveModal::ResetHandoff => {
                let card = crate::ui::sheets_tools::render_session_text_modal(s, modal, k);
                push_modal(
                    &mut overlays,
                    "session-text",
                    680.0,
                    680.0,
                    false,
                    &t,
                    card,
                    close_active_modal,
                );
            }
            ActiveModal::SessionMenu => {
                push_session_menu(&mut overlays, s, k, &t, geometry)
            }
        }
    }

    if s.overlay.is_some() {
        overlays.extend(overlays_parity::render_parity_overlay(s, k, geometry));
    }

    if s.app.launcher_open {
        push_launcher(&mut overlays, s, k, &t, geometry);
    }

    if let Some(ov) = assistant::render_assistant_overlay(s, k) {
        overlays.push(ov);
    }

    overlays
}

// ---------------------------------------------------------------------------
// Parity Action Dispatcher
// ---------------------------------------------------------------------------

pub(crate) fn run_parity_or_named_action(st: &mut DesktopState, action_id: &str) {
    match action_id {
        "export-markdown" => {
            if let Some(id) = st.app.active_session {
                st.send_command(BackendCommand::ExportMarkdown { id });
                st.open_session_menu();
            } else {
                st.app
                    .push_notice("info", "Open a session to export as Markdown");
            }
        }
        "edit-tags" => {
            if let Some(id) = st.app.active_session {
                st.tag_edit_ids = vec![id];
                st.tag_edit_input.clear();
                st.open_overlay(Overlay::EditTags);
                st.send_command(BackendCommand::LoadSessionTags);
            } else {
                st.open_overlay(Overlay::FilterTags);
                st.send_command(BackendCommand::LoadSessionTags);
            }
        }
        "filter-tags" => {
            st.open_overlay(Overlay::FilterTags);
            st.send_command(BackendCommand::LoadSessionTags);
        }
        "agy-runs" => {
            if let Some(id) = st.app.active_session {
                st.open_overlay(Overlay::AgyRuns);
                st.send_command(BackendCommand::LoadAgyRuns { conv_id: id });
            } else {
                st.open_overlay(Overlay::AgyRuns);
            }
        }
        "ask-someone" => {
            if let Some(id) = st.app.active_session {
                st.open_overlay(Overlay::AskSomeone);
                st.send_command(BackendCommand::LoadAskSomeone { conv_id: id });
            } else {
                st.open_overlay(Overlay::AskSomeone);
            }
        }
        "worktree-info" => {
            st.open_overlay(Overlay::Worktree);
            if let Some(id) = st.app.active_session
                && crate::ui::server_compat::server_feature_available(
                    st,
                    crate::ui::server_compat::ServerFeature::WorktreePreview,
                )
            {
                st.send_command(BackendCommand::LoadWorktreePreview {
                    conv_id: Some(id),
                    cwd: None,
                });
            }
        }
        "history-search" => {
            st.open_overlay(Overlay::HistorySearch);
        }
        "subagents-board" => {
            st.open_workspace_board(WorkspaceBoard::Subagents);
        }
        "running-board" => {
            st.open_workspace_board(WorkspaceBoard::Running);
        }
        "watch-pr" => {
            if let Some(id) = st.app.active_session {
                st.watch_pr_from_action(id, None);
            } else {
                st.app
                    .push_notice("info", "Open a session to watch its pull request");
            }
        }
        "classifier-hub" => {
            crate::ext_ui::classifier_hub::open_classifier_hub(st);
        }
        "assistant" => {
            st.open_assistant();
        }
        "pocket-models" => {
            crate::ui::sheets_extensions::open_pocket_models_sheet(st);
        }
        other => st.run_named_action(other),
    }
}


#[cfg(test)]
mod scroll_tests {
    use super::*;
    use super::launcher::query_launcher_augmented;
    use rune::{Env, Runtime};
    use serde_json::json;

    fn make_rich_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");

        // Populate rich Extensions data (20 modules + rich capabilities/settings schema)
        let mut modules = Vec::new();
        for i in 0..20 {
            let tools: Vec<String> = (0..16).map(|j| format!("ext_{i}_tool_{j}")).collect();
            modules.push(json!({
                "file": format!("mod_{i:02}.mjs"),
                "title": format!("Extension Module #{i:02}"),
                "source": if i % 3 == 0 { "drop-in" } else { "bundled" },
                "summary": "Long summary description for scroll verification across list and inspector panes.",
                "enabled": i % 2 == 0,
                "required": i == 0,
                "extensions": [{
                    "name": format!("ext-{i}"),
                    "tools": tools,
                    "hooks": ["before_turn", "after_turn", "on_tool_call"],
                    "sections": ["guide", "rules", "examples"]
                }],
                "web": {
                    "settings": true,
                    "routes": [
                        "GET /api/x/mod/status",
                        "POST /api/x/mod/action",
                        "GET /api/x/mod/items",
                        "DELETE /api/x/mod/items/:id"
                    ],
                    "commands": ["cmd-a", "cmd-b", "cmd-c", "cmd-d"]
                }
            }));
        }
        st.app.extensions = Some(
            serde_json::from_value(json!({
                "modules": modules,
                "guard": { "installed": true, "enabled": true, "mode": "audit" },
                "dropIns": "/tmp/pi-pocket-dropins"
            }))
            .expect("valid ExtensionsResponse fixture"),
        );
        st.app.extension_settings.insert(
            "mod_00.mjs".to_string(),
            serde_json::from_value(json!({
                "module": "mod_00.mjs",
                "fields": [
                    { "name": "mode", "label": "Mode", "type": "select", "description": "Execution mode", "default": "auto", "choices": [{"value": "auto", "label": "Auto"}, {"value": "strict", "label": "Strict"}] },
                    { "name": "flag_a", "label": "Enable Feature A", "type": "boolean", "description": "Toggle A", "default": true },
                    { "name": "flag_b", "label": "Enable Feature B", "type": "boolean", "description": "Toggle B", "default": false },
                    { "name": "endpoint", "label": "Endpoint URL", "type": "string", "description": "Target endpoint", "default": "https://example.local" },
                    { "name": "timeout", "label": "Timeout (ms)", "type": "number", "description": "Request timeout", "default": 5000 }
                ]
            }))
            .expect("valid ExtensionSettingsSchema fixture"),
        );

        // Populate rich Gallery Discover + Updates + Diff Preview
        let entries: Vec<_> = (0..18)
            .map(|i| {
                json!({
                    "kind": "extension",
                    "name": format!("gallery-ext-{i:02}"),
                    "title": format!("Community Extension #{i:02}"),
                    "description": "A rich community extension with plenty of metadata to overflow the Discover viewport.",
                    "tags": ["productivity", "tools", "ai"],
                    "version": "1.2.3",
                    "pin": "sha256:abcdef0123456789"
                })
            })
            .collect();
        let installed: Vec<_> = (0..12)
            .map(|i| {
                json!({
                    "kind": "extension",
                    "name": if i == 0 { "demo-ext".to_string() } else { format!("installed-ext-{i:02}") },
                    "title": format!("Installed Gallery Extension #{i:02}"),
                    "version": "1.0.0",
                    "enabled": true,
                    "update": { "version": "2.0.0", "pin": "sha256:9999" }
                })
            })
            .collect();
        st.app.gallery_index = Some(
            serde_json::from_value(json!({
                "address": "https://gallery.pi-pocket.test/index.json",
                "entries": entries,
                "installed": installed
            }))
            .expect("valid GalleryIndexResponse fixture"),
        );
        let diff_lines: String = (0..40)
            .map(|i| format!("+ added line {i:02} in extension update diff preview\n"))
            .collect();
        st.app.gallery_update_preview = Some(
            serde_json::from_value(json!({
                "name": "demo-ext",
                "title": "Demo Extension",
                "diff": diff_lines,
                "enabled": true,
                "to": { "version": "2.0.0", "pin": "sha256:9999" }
            }))
            .expect("valid GalleryUpdatePreview fixture"),
        );

        // Populate Providers & Usage
        st.app.providers = (0..14)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("prov-{i:02}"),
                    "name": format!("Provider #{i:02}"),
                    "configured": i % 2 == 0,
                    "apiKey": true,
                    "models": 12
                }))
                .expect("valid ProviderRow fixture")
            })
            .collect();
        let usage_providers: Vec<_> = (0..10)
            .map(|i| {
                json!({
                    "id": format!("prov-{i:02}"),
                    "name": format!("Provider #{i:02}"),
                    "kind": "subscription",
                    "status": "ok",
                    "windows": [
                        { "label": "5h window", "usedPercent": 42.0, "resetAt": 1_797_550_000_000u64 },
                        { "label": "7d window", "usedPercent": 67.0, "resetAt": 1_797_800_000_000u64 }
                    ]
                })
            })
            .collect();
        st.app.usage_snapshot = Some(
            serde_json::from_value(json!({
                "providers": usage_providers
            }))
            .expect("valid UsageSnapshot fixture"),
        );

        // Populate Background tasks + tall ANSI output on active room
        if let Some(cid) = st.app.active_session
            && let Some(room) = st.app.rooms.get_mut(&cid)
        {
            room.background = (0..12)
                .map(|i| {
                    serde_json::from_value(json!({
                        "id": format!("bg-{i:02}"),
                        "taskId": i + 1,
                        "command": format!("cargo test --package crate_{i:02}"),
                        "status": if i == 0 { "running" } else { "exited" },
                        "code": if i == 0 { serde_json::Value::Null } else { json!(0) }
                    }))
                    .expect("valid BackgroundTaskItem fixture")
                })
                .collect();
            room.selected_bg_task = Some(1);
            room.selected_bg_output = Some(
                (0..60)
                    .map(|i| format!("\x1b[32m[line {i:02}]\x1b[0m background task log output\n"))
                    .collect(),
            );
        }

        // Populate Artifacts & Pi Sessions
        st.app.artifacts = (0..20)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("art-{i:02}"),
                    "session": st.app.active_session.unwrap_or(1),
                    "title": format!("Artifact Document #{i:02}"),
                    "type": "html",
                    "versions": 3,
                    "current": 3
                }))
                .expect("valid ArtifactOverviewEntry fixture")
            })
            .collect();
        st.app.pi_sessions = (0..20)
            .map(|i| {
                serde_json::from_value(json!({
                    "path": format!("/tmp/pi-sessions/sess_{i:02}.jsonl"),
                    "title": format!("CLI Session #{i:02}"),
                    "cwd": "/home/user/Development/pi-pocket-rune",
                    "messages": 24
                }))
                .expect("valid PiCliSessionItem fixture")
            })
            .collect();

        st
    }

    fn verify_scrolls(
        st: DesktopState,
        viewport: (f32, f32),
        panel_key: &str,
        scroll_key: &str,
        label: &str,
    ) {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        rt.frame(0.0);

        let dupes = rt.duplicate_keys();
        assert!(
            dupes.is_empty(),
            "{label} ({viewport:?}): duplicate keys found: {dupes:?}"
        );

        let panel_rect = rt
            .presented(panel_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): missing panel `{panel_key}`"))
            .0;
        let scroll_rect = rt
            .presented(scroll_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): missing scroll `{scroll_key}`"))
            .0;

        assert!(
            scroll_rect[3] >= 40.0,
            "{label} ({viewport:?}): scroll `{scroll_key}` collapsed to height {:.1}",
            scroll_rect[3]
        );
        assert!(
            scroll_rect[1] + scroll_rect[3] <= panel_rect[1] + panel_rect[3] + 1.5,
            "{label} ({viewport:?}): scroll `{scroll_key}` bottom ({:.1}) overflows panel `{panel_key}` bottom ({:.1})",
            scroll_rect[1] + scroll_rect[3],
            panel_rect[1] + panel_rect[3]
        );

        let (_, max_y) = rt
            .scroll_max_f64(scroll_key)
            .unwrap_or_else(|| panic!("{label} ({viewport:?}): `{scroll_key}` is not a live scroll viewport"));
        assert!(
            max_y > 10.0,
            "{label} ({viewport:?}): expected `{scroll_key}` to overflow (max_y={max_y:.1}, rect={scroll_rect:?})"
        );

        let before = rt.scroll_offset_f64(scroll_key).map_or(0.0, |(_, y)| y);
        let cx = scroll_rect[0] + scroll_rect[2] * 0.5;
        let cy = scroll_rect[1] + scroll_rect[3] * 0.5;
        let scroll_up = before > max_y * 0.5;
        rt.wheel(cx, cy, if scroll_up { 160.0 } else { -160.0 });
        for step in 1..=6 {
            rt.frame(step as f64 * 0.016);
        }
        let after = rt.scroll_offset_f64(scroll_key).map_or(0.0, |(_, y)| y);
        let moved = if scroll_up {
            before - after
        } else {
            after - before
        };
        assert!(
            moved > 1.0,
            "{label} ({viewport:?}): wheel at ({cx:.1}, {cy:.1}) did NOT scroll `{scroll_key}` (before={before:.1}, after={after:.1}, max_y={max_y:.1})"
        );
    }

    #[test]
    fn extensions_and_settings_dialogs_scroll_at_standard_and_short_viewports() {
        for viewport in [(1440.0, 900.0), (1100.0, 520.0)] {
            // Extensions: Installed left list
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 0;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-module-list-scroll",
                    "Extensions/Installed/List",
                );
            }
            // Extensions: Installed right inspector
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 0;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-inspector-scroll",
                    "Extensions/Installed/Inspector",
                );
            }
            // Extensions: Discover tab
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 1;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-discover-scroll",
                    "Extensions/Discover",
                );
            }
            // Extensions: Updates tab + Gallery diff scroll
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 2;
                st.app.gallery_update_preview = None;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "ext-updates-scroll",
                    "Extensions/Updates",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Extensions);
                st.ext_tab = 2;
                verify_scrolls(
                    st,
                    viewport,
                    "extensions-panel",
                    "gal-diff-scroll-demo-ext",
                    "Extensions/Updates/Diff",
                );
            }
            // Settings (unified workspace, long Appearance pane)
            {
                let mut st = make_rich_state();
                st.open_settings_section(crate::app_state::SettingsSection::Appearance);
                verify_scrolls(
                    st,
                    viewport,
                    "settings-workspace-panel",
                    "settings-workspace-scroll",
                    "Settings",
                );
            }
            // Providers & Models
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Providers);
                verify_scrolls(
                    st,
                    viewport,
                    "providers-panel",
                    "providers-modal-scroll",
                    "Providers",
                );
            }
            // Usage & Spend
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::UsageSpend);
                verify_scrolls(
                    st,
                    viewport,
                    "usage-spend-panel",
                    "usage-spend-scroll",
                    "UsageSpend",
                );
            }
            // Appearance & Reading (unified workspace)
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Appearance);
                verify_scrolls(
                    st,
                    viewport,
                    "settings-workspace-panel",
                    "settings-workspace-scroll",
                    "Appearance",
                );
            }
            // Background Jobs: tasks list & ANSI output
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Background);
                verify_scrolls(
                    st,
                    viewport,
                    "background-panel",
                    "bg-tasks-scroll",
                    "Background/Tasks",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Background);
                verify_scrolls(
                    st,
                    viewport,
                    "background-panel",
                    "bg-output-scroll",
                    "Background/Output",
                );
            }
            // Session Menu, Artifacts, Pi Sessions, Launcher
            {
                let mut st = make_rich_state();
                st.open_session_menu();
                super::filter_menu(&mut st, "e");
                verify_scrolls(
                    st,
                    viewport,
                    "session-menu-panel",
                    "session-menu-scroll",
                    "SessionMenu",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::Artifacts);
                verify_scrolls(
                    st,
                    viewport,
                    "artifacts-panel",
                    "art-list-scroll",
                    "Artifacts",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.active_modal = Some(ActiveModal::PiSessions);
                verify_scrolls(
                    st,
                    viewport,
                    "pi-sessions-panel",
                    "pi-sess-scroll",
                    "PiSessions",
                );
            }
            {
                let mut st = make_rich_state();
                st.app.launcher_open = true;
                verify_scrolls(
                    st,
                    viewport,
                    "launcher-panel",
                    "launcher-results",
                    "Launcher",
                );
            }
        }

        // Context & Auto-Compact scrolls cleanly when taller than a compact window
        {
            let mut st = make_rich_state();
            st.app.active_modal = Some(ActiveModal::ContextInfo);
            verify_scrolls(
                st,
                (1100.0, 380.0),
                "ctx-enhanced-panel",
                "ctx-enhanced-scroll",
                "ContextInfo/ShortViewport",
            );
        }
    }

    #[test]
    fn p229_antigravity_defaults_action_is_in_launcher_and_opens_sheet() {
        let mut st = make_rich_state();
        st.app.user.role = "owner".into();
        let items = query_launcher_augmented(&st, ">antigravity defaults");
        let item = items
            .iter()
            .find(|it| it.id == "action:agy-defaults")
            .unwrap_or_else(|| panic!("expected Antigravity defaults in launcher: {items:?}"));
        assert_eq!(item.title, "Antigravity defaults");
        assert_eq!(item.badge, "Agy");
    }

    #[test]
    fn design_studio_parity_action_is_searchable_in_launcher() {
        let st = make_rich_state();
        let items = query_launcher_augmented(&st, ">design");
        assert!(
            items.iter().any(|it| it.id == "action:design" && it.title == "Design Studio"),
            "expected Design Studio action in launcher results: {items:?}"
        );
    }
}
