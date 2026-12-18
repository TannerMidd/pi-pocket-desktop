//! Command launcher and named actions.

use pp_protocol::{NoticeEvent, ServerEvent};
use pp_state::{
    ActiveModal, AppAction, InspectorTab, LauncherItemKind, ThinkingMode, palette_at,
    query_launcher,
};

use crate::worker::{BackendCommand, BackendEvent};

use super::{DesktopState, Overlay, WorkspaceBoard};

/// The reason of a failed local start for the Connect dialog (X-161). The worker writes its own
/// sentences ("Timed out waiting for Pi Pocket server (Local) to start"); they stay. Raw transport
/// text (a failed download names its address) becomes the readable connection error.
fn local_start_reason(reason: &str) -> String {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("error sending request") || lower.contains("for url")
    {
        pp_state::readable_connection_error(reason)
    } else {
        reason.trim().to_string()
    }
}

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
                self.open_connect_modal();
            }
            "model-picker" | "switch-model" => self.app.active_modal = Some(ActiveModal::ModelPicker),
            "shortcuts" => self.app.active_modal = Some(ActiveModal::Shortcuts),
            "context-info" => self.app.active_modal = Some(ActiveModal::ContextInfo),
            "toggle-sidebar" => self.app.sidebar_folded = !self.app.sidebar_folded,
            "toggle-tabs" => self.app.show_session_tabs = !self.app.show_session_tabs,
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

    /// Opens the Connect modal, filling the token field only with a token remembered for the
    /// URL field's normalized origin (SEC-05). A token that the app found itself never shows
    /// (SF-02): an empty key field uses it.
    pub fn open_connect_modal(&mut self) {
        self.connect_url_edit.replace_text(&self.app.server_url);
        let origin = pp_state::normalize_origin(&self.connect_url_edit.text);
        let token = origin
            .as_deref()
            .filter(|o| !self.app.found_token_origins.contains(*o))
            .and_then(|o| self.app.server_tokens.get(o))
            .map(String::as_str)
            .unwrap_or("");
        self.connect_token_edit.replace_text(token);
        self.connect_url_origin = origin.clone();
        self.connect_token_origin = if token.is_empty() { None } else { origin };
        self.connect_token_hint = false;
        self.app.active_modal = Some(ActiveModal::Connect);
    }

    /// Keeps the Connect modal's token field bound to the URL field's normalized origin.
    ///
    /// When the URL's origin changes, clears any previous origin's token (or restores the
    /// in-memory token already confirmed for the new origin) and shows the key hint when none is
    /// remembered (SEC-05).
    pub fn sync_connect_url_origin(&mut self) {
        let new_origin = pp_state::normalize_origin(&self.connect_url_edit.text);
        if new_origin == self.connect_url_origin {
            return;
        }
        self.connect_url_origin = new_origin.clone();
        let saved = new_origin
            .as_deref()
            .and_then(|o| self.app.server_tokens.get(o))
            .filter(|t| !t.is_empty())
            .cloned();
        let found = new_origin
            .as_deref()
            .is_some_and(|o| self.app.found_token_origins.contains(o));
        if let Some(saved) = saved.as_deref().filter(|_| !found) {
            self.connect_token_edit.replace_text(saved);
            self.connect_token_origin = new_origin;
            self.connect_token_hint = false;
        } else if saved.is_some() {
            // SF-02: the app knows a key for this server, but it never shows it.
            self.connect_token_edit.clear();
            self.connect_token_origin = None;
            self.connect_token_hint = false;
        } else {
            self.connect_token_edit.clear();
            self.connect_token_origin = None;
            self.connect_token_hint = true;
        }
    }

    /// Binds a manually edited Connect token to the current URL field's normalized origin (SEC-05).
    pub fn on_connect_token_changed(&mut self) {
        self.connect_token_origin = pp_state::normalize_origin(&self.connect_url_edit.text);
        if !self.connect_token_edit.text.trim().is_empty() {
            self.connect_token_hint = false;
        }
    }

    /// The token of a Connect that the person submits waits for its first connection
    /// (`pending_connect_token`, SEC-05). It counts as found by the app (SF-02) when it is the
    /// key that the app found itself for that origin.
    pub(crate) fn set_pending_connect_token(&mut self, url: &str, token: &str) {
        let origin = pp_state::normalize_origin(url);
        self.app.pending_token_found = !token.is_empty()
            && origin.as_deref().is_some_and(|o| {
                self.app.found_token_origins.contains(o)
                    && self.app.server_tokens.get(o).map(String::as_str) == Some(token)
            });
        self.app.pending_connect_token = origin.map(|o| (o, token.to_string()));
    }

    /// Submits a Connect while a connection works (SF-01). Nothing of the working connection
    /// changes: the worker asks the new address first (`TryConnect`), and switches only when it
    /// answers (`ConnectionStarted`). The dialog stays open and shows the try.
    pub(crate) fn try_connect(&mut self, url: String, token: String) {
        self.set_pending_connect_token(&url, &token);
        self.local_start_try = false;
        self.app.connect_error = None;
        self.app.connect_trial = Some(url.clone());
        self.app.connect_keeps_current = true;
        self.app.active_modal = Some(ActiveModal::Connect);
        self.send_command(BackendCommand::TryConnect { url, token });
    }

    /// The worker starts a connection (`BackendEvent::ConnectionStarted`). Its key waits for the
    /// first `connected` to be kept for its origin; a key that the person did not submit is one
    /// that the app found (SF-02). The switch of a Connect try happens here, and only here: the
    /// window forgets the old server now, and the dialog stays open until the new server says
    /// `connected` (SF-01).
    pub(crate) fn on_connection_started(&mut self, url: String, token: String) {
        self.awaiting_switch = false;
        // X-161: the server of a local start names its address only when it answers.
        let is_try = self.local_start_try
            || self.app.connect_trial.as_deref().is_some_and(|t| {
                pp_state::normalize_server_url(t) == pp_state::normalize_server_url(&url)
            });
        if self.app.connect_keeps_current && !is_try {
            // The worker connects the working server again while the try waits.
            return;
        }
        let origin = pp_state::normalize_origin(&url);
        let submitted = self
            .app
            .pending_connect_token
            .as_ref()
            .is_some_and(|(o, t)| Some(o) == origin.as_ref() && *t == token);
        if !submitted {
            self.app.pending_connect_token = origin.map(|o| (o, token.clone()));
            self.app.pending_token_found = true;
        }
        if self.app.connect_keeps_current {
            self.app.connect_keeps_current = false;
            if std::mem::take(&mut self.local_start_try) {
                // The dialog closes when the local server says `connected` (SB-04).
                self.app.connect_trial = Some(url.clone());
                self.app.connect_error = None;
            }
            if pp_state::starts_other_server(&self.app, &url) {
                self.forget_server_scope();
            }
            self.app.server_url = url.clone();
            self.app.server_token = token;
            self.app.connection = pp_state::ConnectionStatus::Connecting { url };
            self.app.active_modal = Some(ActiveModal::Connect);
        }
    }

    /// The new address of a Connect try did not answer (SF-01): the dialog shows why, and the
    /// working connection stays as it is. Nothing tries the address again.
    pub(crate) fn on_connect_probe_failed(&mut self, url: &str, reason: &str) {
        let is_try = self
            .app
            .connect_trial
            .as_deref()
            .is_some_and(|t| pp_state::normalize_server_url(t) == pp_state::normalize_server_url(url));
        if !self.app.connect_keeps_current || !is_try {
            return;
        }
        self.app.connect_error = Some(pp_state::readable_connection_error(reason));
        self.app.pending_connect_token = None;
        self.app.pending_token_found = false;
    }

    /// The person closed the Connect dialog during a try that keeps the working connection
    /// (SF-01): the try ends, in the worker too, and the working connection stays. Returns `true`
    /// when a try ended.
    pub(crate) fn end_connect_try_if_closed(&mut self) -> bool {
        if !self.app.connect_keeps_current || self.app.active_modal == Some(ActiveModal::Connect) {
            return false;
        }
        self.app.connect_keeps_current = false;
        self.local_start_try = false;
        self.app.connect_trial = None;
        self.app.connect_error = None;
        self.app.pending_connect_token = None;
        self.app.pending_token_found = false;
        self.send_command(BackendCommand::CancelConnect);
        true
    }

    /// Cancel of a local start that keeps the working connection (X-161): the window stops
    /// waiting and stays on the working server, and the dialog stays open. A server that
    /// started already keeps running; a later local start finds it.
    pub(crate) fn cancel_local_start(&mut self) {
        if !self.local_start_try {
            return;
        }
        self.local_start_try = false;
        self.app.connect_keeps_current = false;
        self.app.connect_error = None;
        self.send_command(BackendCommand::CancelConnect);
    }

    /// The local start of the person failed (`BackendEvent::LocalStartFailed`). While a
    /// connection works, the dialog shows why and nothing else changes (X-161). With no
    /// working connection, the error shows as before: a notice and the connection status.
    pub(crate) fn on_local_start_failed(&mut self, reason: String) {
        if self.local_start_try {
            self.app.connect_error = Some(local_start_reason(&reason));
            return;
        }
        if self.app.connection.is_connected() && self.app.connection_id.is_some() {
            // The person cancelled the start: the working connection stays as it is.
            return;
        }
        self.apply_backend_event(BackendEvent::Server(ServerEvent::Notice(NoticeEvent {
            level: "error".into(),
            link: None,
            message: reason.clone(),
        })));
        self.apply_backend_event(BackendEvent::Server(ServerEvent::Disconnected { reason }));
    }
}
