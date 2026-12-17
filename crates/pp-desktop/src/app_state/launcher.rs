//! Command launcher and named actions.

use pp_state::{
    ActiveModal, AppAction, InspectorTab, LauncherItemKind, ThinkingMode, palette_at,
    query_launcher,
};

use crate::worker::BackendCommand;

use super::{DesktopState, Overlay, WorkspaceBoard};

impl DesktopState {
    pub fn open_launcher(&mut self, prefix: &str) {
        self.app.launcher_open = true;
        self.app.launcher_query = prefix.to_string();
        self.app.launcher_selected = 0;
        self.app.preview_palette_index = None;
        self.launcher_edit.replace_text(prefix);
    }

    pub fn close_launcher(&mut self, keep_preview: bool) {
        if keep_preview {
            if let Some(idx) = self.app.preview_palette_index.take() {
                self.app.palette_index = idx;
            }
        } else {
            self.app.preview_palette_index = None;
        }
        self.app.launcher_open = false;
    }

    pub fn execute_launcher_item(&mut self, idx: usize) {
        let items = query_launcher(&self.app, &self.app.launcher_query);
        let Some(item) = items.get(idx).cloned() else {
            self.close_launcher(false);
            return;
        };
        match item.kind {
            LauncherItemKind::Session(id) => {
                self.close_launcher(false);
                self.select_session(id);
            }
            LauncherItemKind::Theme(palette_idx) => {
                let id = palette_at(palette_idx).id.to_string();
                self.select_theme_id(id);
                self.app.launcher_open = false;
            }
            LauncherItemKind::Look(look) => {
                self.app.look = look;
                self.close_launcher(false);
                self.save_prefs();
            }
            LauncherItemKind::Action(action_id) => {
                self.close_launcher(false);
                self.run_named_action(action_id);
            }
        }
    }

    pub fn run_named_action(&mut self, action_id: &str) {
        match action_id {
            "new-session" => {
                let default_cwd = self
                    .app
                    .server_meta
                    .default_cwd
                    .clone()
                    .or_else(|| self.app.server_meta.home.clone())
                    .unwrap_or_else(|| "/home/tanner".into());
                self.app.new_session_cwd = default_cwd.clone();
                self.new_session_cwd_edit.replace_text(&default_cwd);
                self.new_session_title_edit.clear();
                self.app.active_modal = Some(ActiveModal::NewSession);
                self.dispatch(AppAction::BrowseFs {
                    path: Some(default_cwd),
                    hidden: false,
                });
            }
            "appearance" => self.app.active_modal = Some(ActiveModal::Appearance),
            "connect" => {
                self.connect_url_edit.replace_text(&self.app.server_url);
                self.connect_token_edit.replace_text(&self.app.server_token);
                self.app.active_modal = Some(ActiveModal::Connect);
            }
            "model-picker" | "switch-model" => self.app.active_modal = Some(ActiveModal::ModelPicker),
            "shortcuts" => self.app.active_modal = Some(ActiveModal::Shortcuts),
            "context-info" => self.app.active_modal = Some(ActiveModal::ContextInfo),
            "toggle-sidebar" => self.app.sidebar_folded = !self.app.sidebar_folded,
            "toggle-tabs" => self.app.show_session_tabs = !self.app.show_session_tabs,
            "toggle-split" => self.toggle_split_pane(),
            "toggle-files" | "open-files" => self.open_inspector(InspectorTab::Files),
            "toggle-changes" | "open-changes" => self.open_inspector(InspectorTab::Changes),
            "toggle-people" | "open-people" => self.open_inspector(InspectorTab::People),
            "toggle-peeks" => self.open_inspector(InspectorTab::Peeks),
            "toggle-subagents" => self.open_inspector(InspectorTab::Subagents),
            "toggle-running" => self.open_inspector(InspectorTab::Running),
            "toggle-thinking" => {
                self.app.thinking_mode = match self.app.thinking_mode {
                    ThinkingMode::Off => ThinkingMode::Folded,
                    ThinkingMode::Folded => ThinkingMode::Open,
                    ThinkingMode::Open => ThinkingMode::Off,
                };
                self.save_prefs();
            }
            "toggle-plan" => {
                if let Some(id) = self.app.active_session {
                    let currently_on = self
                        .app
                        .active_room()
                        .and_then(|r| r.plan.as_ref())
                        .is_some_and(|p| p.on);
                    self.dispatch(AppAction::SetPlan {
                        id,
                        on: !currently_on,
                    });
                }
            }
            "compact" | "compact-session" => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::Compact(id));
                }
            }
            "reset" => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::Reset(id));
                }
            }
            "fork" | "fork-session" => {
                if let Some(id) = self.app.active_session {
                    self.send_command(BackendCommand::ForkSession {
                        id,
                        entry_id: None,
                        worktree: false,
                    });
                }
            }
            "stop" => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::Abort(id));
                }
            }
            "branch-picker" => {
                if let Some(id) = self.app.active_session {
                    self.app.active_modal = Some(ActiveModal::BranchPicker);
                    self.dispatch(AppAction::LoadBranches(id));
                }
            }
            "settings" => {
                self.sync_auto_compact_edit();
                self.app.active_modal = Some(ActiveModal::Settings);
                self.dispatch(AppAction::LoadProviders);
            }
            "extensions" => {
                self.app.active_modal = Some(ActiveModal::Extensions);
                self.ext_confirm_toggle = None;
                self.dispatch(AppAction::LoadExtensions);
                self.dispatch(AppAction::LoadGallery { refresh: false });
            }
            "providers" => {
                self.app.active_modal = Some(ActiveModal::Providers);
                self.dispatch(AppAction::LoadProviders);
            }
            "usage-spend" => {
                self.app.active_modal = Some(ActiveModal::UsageSpend);
                self.dispatch(AppAction::LoadUsage);
                self.dispatch(AppAction::LoadSpend);
            }
            "memory" => {
                if let Some(id) = self.app.active_session {
                    self.app.active_modal = Some(ActiveModal::Memory);
                    self.dispatch(AppAction::LoadMemory {
                        id,
                        pending_all: false,
                    });
                }
            }
            "schedules" => {
                if self.app.active_session.is_some() {
                    self.app.active_modal = Some(ActiveModal::Schedules);
                }
            }
            "background" => {
                if let Some(id) = self.app.active_session {
                    self.app.active_modal = Some(ActiveModal::Background);
                    self.dispatch(AppAction::LoadBackground(id));
                }
            }
            "artifacts" => {
                self.app.active_modal = Some(ActiveModal::Artifacts);
                self.dispatch(AppAction::LoadArtifacts);
            }
            "hooks" => {
                self.app.active_modal = Some(ActiveModal::Hooks);
                self.dispatch(AppAction::LoadHooks);
            }
            "pi-sessions" => {
                self.app.active_modal = Some(ActiveModal::PiSessions);
                self.dispatch(AppAction::LoadPiSessions(None));
            }
            "toggle-browser" => {
                self.open_inspector(InspectorTab::Browser);
            }
            "toggle-pip" => {
                self.open_inspector(InspectorTab::Pip);
            }
            "design" | "toggle-design" | "open-design" => {
                if self.app.inspector == InspectorTab::Design {
                    self.open_inspector(InspectorTab::Design);
                } else {
                    self.open_design_studio(None);
                }
            }
            "session-instructions" => {
                if let Some(room) = self.app.active_room() {
                    let cur = room.agent.instructions.clone().unwrap_or_default();
                    self.instructions_edit.replace_text(&cur);
                    self.app.active_modal = Some(ActiveModal::SessionInstructions);
                }
            }
            "compact-custom" => {
                if self.app.active_session.is_some() {
                    self.compact_instructions_edit.clear();
                    self.app.active_modal = Some(ActiveModal::CompactCustom);
                }
            }
            "reset-handoff" => {
                if self.app.active_session.is_some() {
                    self.reset_handoff_edit.clear();
                    self.app.active_modal = Some(ActiveModal::ResetHandoff);
                }
            }
            "session-menu" => {
                self.app.active_modal = Some(ActiveModal::SessionMenu);
            }
            "home" | "go-home" => {
                self.close_workspace_board();
                self.dispatch(AppAction::SwitchSession(None));
            }
            "find" => {
                self.open_find("");
            }
            "invite" => {
                self.open_overlay(Overlay::Invite);
            }
            "people-manage" => {
                self.open_overlay(Overlay::People);
                self.send_command(BackendCommand::ListUsers);
            }
            "subagents-board" => {
                self.open_workspace_board(WorkspaceBoard::Subagents);
            }
            "running-board" => {
                self.open_workspace_board(WorkspaceBoard::Running);
            }
            "updates" => {
                self.open_overlay(Overlay::Updates);
                self.send_command(BackendCommand::LoadUpdatesStatus);
            }
            "cleanup" => {
                self.open_overlay(Overlay::SessionCleanup);
                let days = self.cleanup_age_days;
                self.send_command(BackendCommand::CleanupPlan {
                    ids: None,
                    older_than_days: Some(days),
                });
                self.send_command(BackendCommand::CleanupJob);
            }
            "trust" => {
                self.open_overlay(Overlay::Trust);
            }
            _ => {}
        }
    }
}
