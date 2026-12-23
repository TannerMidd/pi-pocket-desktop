//! Command launcher and named actions.

use pp_protocol::{NoticeEvent, ServerEvent};
use pp_state::{
    ActiveModal, AppAction, InspectorTab, LauncherItemKind, PeopleTab, ThemeLook, ThinkingMode,
    palette_by_id, query_launcher,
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

/// The active launcher scope: all results or one prefixed group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LauncherScope {
    #[default]
    All,
    Actions,
    Sessions,
    Themes,
}

impl LauncherScope {
    pub(crate) const ALL: &'static [Self] =
        &[Self::All, Self::Actions, Self::Sessions, Self::Themes];

    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Actions => ">",
            Self::Sessions => "@",
            Self::Themes => "#",
        }
    }

    pub(crate) fn token_label(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Actions => "> Actions",
            Self::Sessions => "@ Sessions",
            Self::Themes => "# Themes",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Actions => "Actions",
            Self::Sessions => "Sessions",
            Self::Themes => "Themes",
        }
    }

    pub(crate) fn placeholder(self) -> &'static str {
        match self {
            Self::All => "Jump to session, run action, or type >, @, #…",
            Self::Actions => "Filter actions…",
            Self::Sessions => "Filter sessions by title, folder, or model…",
            Self::Themes => "Filter looks and color palettes…",
        }
    }

    pub(crate) fn from_prefix(prefix: &str) -> Self {
        match prefix {
            ">" => Self::Actions,
            "@" => Self::Sessions,
            "#" => Self::Themes,
            _ => Self::All,
        }
    }
}

/// Launcher main results or the in-place git branch picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LauncherRoute {
    #[default]
    Main,
    Branches,
}

/// Transient launcher shell state (owned by `DesktopState`, boxed).
#[derive(Debug, Default)]
pub(crate) struct LauncherShellState {
    pub(crate) scope: LauncherScope,
    pub(crate) route: LauncherRoute,
    /// Saved `(scope, text, selected)` while the in-place Branches route is open.
    pub(crate) branches_return: Option<(LauncherScope, String, usize)>,
}

fn parse_launcher_query(query: &str) -> (LauncherScope, String) {
    if let Some(rest) = query.strip_prefix('>') {
        (LauncherScope::Actions, rest.to_string())
    } else if let Some(rest) = query.strip_prefix('@') {
        (LauncherScope::Sessions, rest.to_string())
    } else if let Some(rest) = query.strip_prefix('#') {
        (LauncherScope::Themes, rest.to_string())
    } else {
        (LauncherScope::All, query.to_string())
    }
}

fn leading_scope_prefix(text: &str) -> Option<(LauncherScope, String)> {
    let first = text.chars().next()?;
    let scope = match first {
        '>' => LauncherScope::Actions,
        '@' => LauncherScope::Sessions,
        '#' => LauncherScope::Themes,
        _ => return None,
    };
    Some((scope, text[first.len_utf8()..].trim_start().to_string()))
}

impl DesktopState {
    /// Opening the launcher promotes it to the one active surface: a standalone BranchPicker
    /// modal and its transient search/selection state are dismissed first.
    fn dismiss_standalone_branch_picker_for_launcher(&mut self) {
        if self.app.active_modal == Some(ActiveModal::BranchPicker) {
            self.app.active_modal = None;
            self.clear_branch_picker_transients();
        }
    }

    pub fn open_launcher(&mut self, prefix: &str) {
        self.dismiss_standalone_branch_picker_for_launcher();
        let (scope, text) = parse_launcher_query(prefix);
        self.app.launcher_open = true;
        self.app.launcher_query = prefix.to_string();
        self.app.launcher_selected = 0;
        self.app.preview_palette_id = None;
        self.launcher_edit.replace_text(&text);
        self.launcher_shell = Some(Box::new(LauncherShellState {
            scope,
            route: LauncherRoute::Main,
            branches_return: None,
        }));
    }

    /// The active launcher scope, parsing `launcher_query` when transient state was not set
    /// through [`Self::open_launcher`] (direct test and demo callers).
    pub(crate) fn launcher_scope(&self) -> LauncherScope {
        if let Some(shell) = self.launcher_shell.as_ref() {
            shell.scope
        } else {
            parse_launcher_query(&self.app.launcher_query).0
        }
    }

    pub(crate) fn launcher_route(&self) -> LauncherRoute {
        self.launcher_shell
            .as_ref()
            .map_or(LauncherRoute::Main, |shell| shell.route)
    }

    /// Free text in the launcher input (without the scope prefix).
    pub(crate) fn launcher_text(&self) -> String {
        if self.launcher_shell.is_some() {
            self.launcher_edit.text.clone()
        } else {
            parse_launcher_query(&self.app.launcher_query).1
        }
    }

    /// Full query sent to `query_launcher`: scope prefix plus free text.
    pub(crate) fn launcher_effective_query(&self) -> String {
        format!(
            "{}{}",
            self.launcher_scope().prefix(),
            self.launcher_text()
        )
    }

    /// Ensures transient launcher state exists (for direct `launcher_open = true` callers).
    pub(crate) fn ensure_launcher_shell(&mut self) -> &mut LauncherShellState {
        if self.launcher_shell.is_none() {
            let (scope, text) = parse_launcher_query(&self.app.launcher_query);
            if self.launcher_edit.text != text {
                self.launcher_edit.replace_text(&text);
            }
            self.launcher_shell = Some(Box::new(LauncherShellState {
                scope,
                route: LauncherRoute::Main,
                branches_return: None,
            }));
        }
        self.launcher_shell.as_mut().expect("launcher shell")
    }

    /// Applies a query input change: leading `>`, `@`, `#` switch scope and strip the prefix;
    /// selection resets, palette preview clears, and `launcher_query` follows scope + text.
    pub(crate) fn on_launcher_edit_changed(&mut self) {
        if !self.app.launcher_open {
            return;
        }
        let mut text = self.launcher_edit.text.clone();
        if let Some((scope, rest)) = leading_scope_prefix(&text) {
            let shell = self.ensure_launcher_shell();
            shell.scope = scope;
            self.launcher_edit.replace_text(&rest);
            text = rest;
        }
        let scope = self.launcher_scope();
        self.app.launcher_query = format!("{}{}", scope.prefix(), text);
        self.app.launcher_selected = 0;
        self.app.preview_palette_id = None;
    }

    pub(crate) fn set_launcher_scope(&mut self, scope: LauncherScope) {
        if !self.app.launcher_open {
            return;
        }
        self.ensure_launcher_shell().scope = scope;
        let text = self.launcher_edit.text.clone();
        self.app.launcher_query = format!("{}{}", scope.prefix(), text);
        self.app.launcher_selected = 0;
        self.app.preview_palette_id = None;
    }

    pub(crate) fn cycle_launcher_scope(&mut self, delta: isize) {
        let all = LauncherScope::ALL;
        let cur = all
            .iter()
            .position(|&scope| scope == self.launcher_scope())
            .unwrap_or(0) as isize;
        let len = all.len() as isize;
        let next = all[((cur + delta) % len + len) as usize % all.len()];
        self.set_launcher_scope(next);
    }

    pub(crate) fn clear_launcher_text(&mut self) {
        if !self.app.launcher_open {
            return;
        }
        self.ensure_launcher_shell();
        self.launcher_edit.clear();
        let scope = self.launcher_scope();
        self.app.launcher_query = scope.prefix().to_string();
        self.app.launcher_selected = 0;
        self.app.preview_palette_id = None;
    }

    /// Enters the in-place Branches route, dispatching one real `LoadBranches` request.
    pub(crate) fn enter_launcher_branches(&mut self) {
        if !self.app.launcher_open || self.launcher_route() == LauncherRoute::Branches {
            return;
        }
        self.dismiss_standalone_branch_picker_for_launcher();
        let scope = self.launcher_scope();
        let text = self.launcher_text();
        let selected = self.app.launcher_selected;
        let shell = self.ensure_launcher_shell();
        shell.branches_return = Some((scope, text, selected));
        shell.route = LauncherRoute::Branches;
        self.app.preview_palette_id = None;
        self.clear_branch_picker_transients();
        if let Some(id) = self.app.active_session {
            self.dispatch(AppAction::LoadBranches(id));
        }
    }

    /// Returns from the in-place Branches route to the launcher, restoring scope, text and
    /// selection.
    pub(crate) fn leave_launcher_branches(&mut self) {
        if !self.app.launcher_open {
            return;
        }
        let Some(shell) = self.launcher_shell.as_ref() else {
            return;
        };
        if shell.route != LauncherRoute::Branches {
            return;
        }
        let saved = shell
            .branches_return
            .clone()
            .unwrap_or_else(|| (shell.scope, String::new(), 0));
        if let Some(shell) = self.launcher_shell.as_mut() {
            shell.route = LauncherRoute::Main;
            shell.scope = saved.0;
            shell.branches_return = None;
        }
        self.app.launcher_query = format!("{}{}", saved.0.prefix(), saved.1);
        self.launcher_edit.replace_text(&saved.1);
        self.app.launcher_selected = saved.2;
        self.app.preview_palette_id = None;
        if self.app.active_modal != Some(ActiveModal::BranchPicker) {
            self.clear_branch_picker_transients();
        }
    }

    pub fn close_launcher(&mut self, keep_preview: bool) {
        let owns_inline_branches = self.launcher_shell.as_ref().is_some_and(|shell| {
            shell.route == LauncherRoute::Branches || shell.branches_return.is_some()
        });
        if keep_preview {
            if let Some(id) = self.app.preview_palette_id.take()
                && let Some((idx, _)) = palette_by_id(&id)
            {
                self.app.palette_index = idx;
            }
        } else {
            self.app.preview_palette_id = None;
        }
        self.app.launcher_open = false;
        self.launcher_shell = None;
        if owns_inline_branches && self.app.active_modal != Some(ActiveModal::BranchPicker) {
            self.clear_branch_picker_transients();
        }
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
            LauncherItemKind::Theme(_)
            | LauncherItemKind::DynamicPalette(_)
            | LauncherItemKind::Look(_)
            | LauncherItemKind::ServerLook(_) => {
                self.commit_launcher_theme(&item.kind);
            }
            LauncherItemKind::Action(action_id) => {
                self.close_launcher(false);
                crate::ui::overlays::run_parity_or_named_action(self, action_id);
            }
            LauncherItemKind::NewSessionInFolder(cwd) => {
                self.close_launcher(false);
                self.dispatch(AppAction::CreateSession {
                    cwd,
                    title: None,
                    worktree: false,
                });
            }
        }
    }

    pub(crate) fn commit_launcher_theme(&mut self, kind: &LauncherItemKind) {
        self.close_launcher(false);
        if let Some(id) = kind.palette_id() {
            self.select_theme_id(id);
        } else if let Some(id) = kind.look_id() {
            self.choose_server_look(id);
        }
    }

    /// Switches to `look`, also applying that theme folder's own colors when it has any
    /// (web `chooseLook`, `web/theme.js:555-573`). Choosing the look already in use is a no-op
    /// so a palette chosen under that look stays.
    pub fn choose_look(&mut self, look: ThemeLook) {
        if self.app.look == look && self.theme_ui.server_look.is_none() {
            return;
        }
        self.theme_ui.server_look = None;
        self.app.look = look;
        let id = look.id();
        let has_colors = match self.app.server_themes.as_deref() {
            Some(themes) => match themes.iter().find(|theme| theme.id == id) {
                Some(theme) => theme.has_palette(),
                None => palette_by_id(id).is_some(),
            },
            None => palette_by_id(id).is_some(),
        };
        if has_colors {
            self.select_theme_id(id);
        } else {
            self.save_prefs();
        }
    }

    /// Working directory of the open session (`agent.cwd`, else `header.cwd`, else session list).
    pub(crate) fn active_session_cwd(&self) -> Option<String> {
        let id = self.app.active_session?;
        self.app
            .rooms
            .get(&id)
            .map(|r| r.agent.cwd.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.app
                    .rooms
                    .get(&id)
                    .map(|r| r.header.cwd.as_str())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                self.app
                    .session_by_id(id)
                    .map(|s| s.cwd.as_str())
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)
    }

    /// Shareable web URL for the open session (`<server_url>/s/<id>`).
    pub(crate) fn active_session_link(&self) -> Option<String> {
        let id = self.app.active_session?;
        let base = self.app.server_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return None;
        }
        Some(format!("{base}/s/{id}"))
    }

    pub fn run_named_action(&mut self, action_id: &str) {
        let was_workspace = self
            .app
            .active_modal
            .is_some_and(super::is_workspace_modal);
        match action_id {
            "new-session" => {
                // The folder is on the server, which can be another machine: only the
                // server knows a good default. With none, the field stays empty and the
                // browse asks the server for its own default folder.
                let server_default = self
                    .app
                    .server_meta
                    .default_cwd
                    .clone()
                    .filter(|p| !p.trim().is_empty());
                let folder = if self.always_default_folder {
                    server_default.clone()
                } else {
                    self.active_session_cwd()
                        .filter(|p| !p.trim().is_empty())
                        .or(server_default.clone())
                }
                .or_else(|| {
                    self.app
                        .server_meta
                        .home
                        .clone()
                        .filter(|p| !p.trim().is_empty())
                });
                let cwd_text = folder.clone().unwrap_or_default();
                self.app.new_session_cwd = cwd_text.clone();
                self.new_session_cwd_edit.replace_text(&cwd_text);
                self.new_session_title_edit.clear();
                self.app.active_modal = Some(ActiveModal::NewSession);
                let hidden = self.show_hidden_folders;
                self.dispatch(AppAction::BrowseFs {
                    path: folder,
                    hidden,
                });
            }
            "new-session-here" => {
                if let Some(cwd) = self.active_session_cwd() {
                    self.dispatch(AppAction::CreateSession {
                        cwd,
                        title: None,
                        worktree: false,
                    });
                }
            }
            "agy-defaults" => self.open_overlay(Overlay::AgyDefaults),
            "appearance" => {
                self.settings_ws.reset();
                self.app.active_modal = Some(ActiveModal::Appearance);
            }
            "connect" => {
                self.open_connect_modal();
            }
            "model-picker" | "switch-model" => {
                self.model_picker = None;
                self.open_overlay(Overlay::ModelPicker);
            }
            "default-model" => {
                self.sync_auto_compact_edit();
                self.open_settings_default_model();
                self.dispatch(AppAction::LoadProviders);
            }
            "shortcuts" => self.app.active_modal = Some(ActiveModal::Shortcuts),
            "assistant" => self.open_assistant(),
            "context-info" => self.app.active_modal = Some(ActiveModal::ContextInfo),
            "toggle-sidebar" => {
                self.app.sidebar_folded = !self.app.sidebar_folded;
                self.save_prefs();
            }
            "toggle-tabs" => self.app.show_session_tabs = !self.app.show_session_tabs,
            "toggle-files" | "open-files" => self.open_inspector(InspectorTab::Files),
            "toggle-changes" | "open-changes" => self.open_inspector(InspectorTab::Changes),
            "toggle-people" | "open-people" => self.open_inspector(InspectorTab::People),
            "chat-people" => {
                self.app.people_tab = PeopleTab::Chat;
                if self.app.inspector != InspectorTab::People {
                    self.open_inspector(InspectorTab::People);
                }
            }
            "toggle-peeks" => self.toggle_peeks(),
            "toggle-subagents" => self.open_inspector(InspectorTab::Subagents),
            "toggle-running" => self.open_inspector(InspectorTab::Running),
            "toggle-thinking" => {
                self.app.thinking_mode = match self.app.thinking_mode {
                    ThinkingMode::Off => ThinkingMode::Folded,
                    ThinkingMode::Folded => ThinkingMode::Open,
                    ThinkingMode::Open => ThinkingMode::Off,
                };
                let label = match self.app.thinking_mode {
                    ThinkingMode::Off => "off",
                    ThinkingMode::Folded => "folded",
                    ThinkingMode::Open => "open",
                };
                self.app
                    .push_notice("info", format!("Show thinking: {label}."));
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
            "toggle-turns" => {
                if let Some(id) = self.app.active_session {
                    let currently_on = self.app.active_room().is_some_and(|r| r.turns.on);
                    self.dispatch(AppAction::TurnsAction {
                        id,
                        action: if currently_on { "off" } else { "on" }.to_string(),
                    });
                }
            }
            "rename-session" => {
                if let Some(id) = self.app.active_session {
                    self.open_overlay(Overlay::SessionActions { session_id: id });
                }
            }
            "toggle-pin" => {
                if let Some(id) = self.app.active_session {
                    self.app.toggle_pin_session(id);
                    self.save_prefs();
                }
            }
            "mark-read" => {
                if let Some(id) = self.app.active_session {
                    self.maybe_mark_seen(id);
                    if self.app.seen_clock.set_unread(id, false) {
                        self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
                    }
                }
            }
            "mark-unread" => {
                if let Some(id) = self.app.active_session {
                    if self.app.seen_clock.set_unread(id, true) {
                        self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
                    }
                    self.close_workspace_board();
                    self.dispatch(AppAction::SwitchSession(None));
                }
            }
            "toggle-archive" => {
                if let Some(id) = self.app.active_session {
                    let archived = self
                        .app
                        .active_room()
                        .is_some_and(|r| r.header.archived)
                        || self
                            .app
                            .session_by_id(id)
                            .is_some_and(pp_protocol::types::SessionListItem::is_archived);
                    if !archived {
                        self.record_undo_archive(vec![id]);
                    }
                    self.dispatch(AppAction::UpdateSession {
                        id,
                        title: None,
                        archived: Some(!archived),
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
            "worktree-info" => {
                self.change_folder_session = None;
                self.open_overlay(Overlay::Worktree);
                if let Some(id) = self.app.active_session {
                    self.send_command(BackendCommand::LoadWorktreePreview {
                        conv_id: Some(id),
                        cwd: None,
                    });
                }
            }
            "change-cwd" => {
                if let Some(id) = self.app.active_session {
                    crate::ui::overlays::new_session::folder_picker::open_change_folder(self, id);
                    self.open_overlay(Overlay::Worktree);
                }
            }
            "watch-pr" => {
                if let Some(id) = self.app.active_session {
                    self.watch_pr_from_action(id, None);
                } else {
                    self.app
                        .push_notice("info", "Open a session to watch its pull request");
                }
            }
            "export-markdown" => {
                if let Some(id) = self.app.active_session {
                    self.send_command(BackendCommand::ExportMarkdown { id });
                    self.app.active_modal = Some(ActiveModal::SessionMenu);
                } else {
                    self.app
                        .push_notice("info", "Open a session to export as Markdown");
                }
            }
            "settings" => {
                self.sync_auto_compact_edit();
                self.open_settings_section(super::SettingsSection::Notifications);
                self.dispatch(AppAction::LoadProviders);
            }
            "worktree-settings" => {
                self.sync_auto_compact_edit();
                self.open_settings_worktree();
                self.dispatch(AppAction::LoadProviders);
            }
            "refresh-models" => {
                self.dispatch(AppAction::RefreshModels);
            }
            "extensions" => {
                self.ext_tab = 0;
                self.app.active_modal = Some(ActiveModal::Extensions);
                self.ext_confirm_toggle = None;
                self.dispatch(AppAction::LoadExtensions);
                self.dispatch(AppAction::LoadGallery { refresh: false });
            }
            "find-extensions" => {
                self.ext_tab = 1;
                self.app.active_modal = Some(ActiveModal::Extensions);
                self.ext_confirm_toggle = None;
                self.dispatch(AppAction::LoadExtensions);
                self.dispatch(AppAction::LoadGallery { refresh: false });
            }
            "providers" => {
                self.provider_page = Default::default();
                self.app.active_modal = Some(ActiveModal::Providers);
                self.dispatch(AppAction::LoadProviders);
            }
            "usage-spend" => {
                self.open_usage_spend_modal();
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
            "widgets" => self.open_widgets(),
            "artifacts" | "session-artifacts" => {
                self.app.active_modal = Some(ActiveModal::Artifacts);
                self.dispatch(AppAction::LoadArtifacts);
            }
            "hooks" => {
                self.app.active_modal = Some(ActiveModal::Hooks);
                self.dispatch(AppAction::LoadHooks);
            }
            "notifications" => {
                self.settings_ws.reset();
                self.app.active_modal = Some(ActiveModal::Notifications);
            }
            "relay" => {
                crate::ui::sheets_relay::open_relay_sheet(self);
            }
            "sandbox" | "gondolin" => {
                crate::ui::sheets_sandbox::open_sandbox_sheet(self);
            }
            "pi-sessions" => {
                self.app.active_modal = Some(ActiveModal::PiSessions);
                self.dispatch(AppAction::LoadPiSessions(None));
            }
            "toggle-browser" => {
                self.open_inspector(InspectorTab::Browser);
            }
            "toggle-pip" => {
                self.toggle_pip();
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
            "launcher" => self.open_launcher(""),
            "session-menu" => {
                self.app.active_modal = Some(ActiveModal::SessionMenu);
            }
            "set-up-features" => self.open_setup(),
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
                if self.workspace_board == Some(WorkspaceBoard::Subagents) {
                    self.close_workspace_board();
                } else {
                    self.open_workspace_board(WorkspaceBoard::Subagents);
                }
            }
            "running-board" => {
                if self.workspace_board == Some(WorkspaceBoard::Running) {
                    self.close_workspace_board();
                } else {
                    self.open_workspace_board(WorkspaceBoard::Running);
                }
            }
            "updates" => {
                self.open_overlay(Overlay::Updates);
                // CU-02: only the owner manages the server; every person updates this app.
                if self.app.user.role.eq_ignore_ascii_case("owner") {
                    self.send_command(BackendCommand::LoadUpdatesStatus);
                }
            }
            "cleanup" => {
                self.cleanup_plan = None;
                self.cleanup_ui.plan_error = None;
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
            "restart-server" => {
                self.dispatch(AppAction::RestartServer);
                self.app.push_connection_notice(
                    "info",
                    "Restarting. Running work continues after the restart.",
                );
            }
            _ => {}
        }
        if was_workspace
            && !self
                .app
                .active_modal
                .is_some_and(super::is_workspace_modal)
        {
            self.reset_settings_workspace_after_close();
        }
    }

    /// Opens the Connect modal, filling the token field only with a token remembered for the
    /// URL field's normalized origin (SEC-05). A token that the app found itself never shows
    /// (SF-02): an empty key field uses it. When startup fell back from a saved remote server,
    /// prefills that saved address so the user does not have to hunt for it again.
    pub fn open_connect_modal(&mut self) {
        let prefill_url = self
            .fallback_saved_url
            .as_deref()
            .unwrap_or(&self.app.server_url);
        self.connect_url_edit.replace_text(prefill_url);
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
        self.connect_token_hint =
            self.fallback_saved_url.is_some() && !self.fallback_saved_kept && token.is_empty();
        self.reset_settings_workspace_if_open();
        self.app.active_modal = Some(ActiveModal::Connect);
    }

    /// Updates UI tracking of the remembered server in `connection.json`.
    pub(crate) fn on_saved_server_changed(&mut self, url: Option<String>) {
        self.saved_server_url = url.clone();
        if url.is_some() {
            self.fallback_saved_url = None;
            self.fallback_saved_kept = false;
        } else {
            self.fallback_saved_kept = false;
        }
    }

    /// Applies a startup fallback from a saved server: surfaces a non-fatal connection notice and
    /// remembers the address so opening the Connect dialog prefills it.
    pub(crate) fn on_saved_server_fallback(&mut self, url: String, message: String, kept: bool) {
        self.saved_server_url = kept.then(|| url.clone());
        self.fallback_saved_url = Some(url);
        self.fallback_saved_kept = kept;
        self.app.push_connection_notice("warning", message);
    }

    /// Forgets the saved server (`connection.json`) so the next launch uses local discovery/spawn.
    pub fn forget_saved_server(&mut self) {
        self.saved_server_url = None;
        self.fallback_saved_url = None;
        self.fallback_saved_kept = false;
        if !self.app.demo_mode && self.cmd_tx.is_some() {
            self.send_command(BackendCommand::ForgetSavedServer);
        }
        self.app.push_connection_notice(
            "info",
            "Forgot saved server. Next start will use this computer's server.",
        );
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
        let has_saved_disk_key = new_origin.is_some()
            && self
                .saved_server_url
                .as_deref()
                .and_then(pp_state::normalize_origin)
                == new_origin;
        if let Some(saved) = saved.as_deref().filter(|_| !found) {
            self.connect_token_edit.replace_text(saved);
            self.connect_token_origin = new_origin;
            self.connect_token_hint = false;
        } else if saved.is_some() || has_saved_disk_key {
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
        self.reset_settings_workspace_if_open();
        self.app.active_modal = Some(ActiveModal::Connect);
        let token = crate::worker::HiddenToken(token);
        self.send_command(BackendCommand::TryConnect { url, token });
    }

    /// The worker starts a connection (`BackendEvent::ConnectionStarted`). Its key waits for the
    /// first `connected` to be kept for its origin; a key that the person did not submit is one
    /// that the app found (SF-02). The switch of a Connect try happens here, and only here: the
    /// window forgets the old server now, and the dialog stays open until the new server says
    /// `connected` (SF-01).
    pub(crate) fn on_connection_started(&mut self, url: String, token: String) {
        // The old worker can no longer deliver reads, even on the same server.
        for room in self.app.rooms.values_mut() {
            if room.file_view_request.take().is_some() && room.selected_file_view.is_none() {
                room.file_view_error = Some("Connection changed while opening this file.".into());
            }
        }
        self.bump_file_viewer_ui();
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
            self.reset_settings_workspace_if_open();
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
    /// (SF-01): the try ends, in the worker too, and the working connection stays. An access
    /// switch that started in the dialog stops too (SL-01): the worker stops a switch that keeps
    /// the working connection and says so (X-225); "Switching…" ends with that event. Returns
    /// `true` when a try or a switch ended.
    pub(crate) fn end_connect_try_if_closed(&mut self) -> bool {
        if self.app.active_modal == Some(ActiveModal::Connect) {
            return false;
        }
        let end_try = self.app.connect_keeps_current;
        let end_switch = std::mem::take(&mut self.access_switch_from_connect);
        if !end_try && !end_switch {
            return false;
        }
        if end_try {
            self.app.connect_keeps_current = false;
            self.local_start_try = false;
            self.app.connect_trial = None;
            self.app.connect_error = None;
            self.app.pending_connect_token = None;
            self.app.pending_token_found = false;
        }
        self.send_command(BackendCommand::CancelConnect);
        true
    }

    /// The app quits (CONN-FIX-7b): the worker stops every server process tree that this app
    /// started. Returns the signal that the worker sets when they ended, or `None` when no
    /// worker runs (demo, tests): then the quit waits for nothing.
    pub(crate) fn stop_servers_for_quit(&mut self) -> Option<crate::worker::QuitSignal> {
        if self.app.demo_mode {
            return None;
        }
        let done = crate::worker::QuitSignal::default();
        let tx = self.cmd_tx.as_ref()?;
        tx.send(BackendCommand::StopServersForQuit { done: done.clone() }).ok()?;
        Some(done)
    }

    /// Cancel of a local start that keeps the working connection (X-161): the window stops
    /// waiting and stays on the working server, and the dialog stays open. The worker ends the
    /// start, and the server that it spawned stops with its process tree (X-171).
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
            server_origin: None,
        })));
        self.apply_backend_event(BackendEvent::Server(ServerEvent::Disconnected { reason }));
    }
}
