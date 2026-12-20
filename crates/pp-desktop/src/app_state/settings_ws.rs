//! Unified Settings workspace state: active category, filter, inline default-model disclosure,
//! and pending deep-link focus. One workspace renderer serves `Settings`, `Appearance`, and
//! `Notifications`, while the three `ActiveModal` variants stay compatible.

use pp_state::ActiveModal;
use rune::TextEdit;

use super::DesktopState;

/// The five real settings categories in the unified workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Notifications,
    Appearance,
    Assistant,
    Models,
    Runtime,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 5] = [
        SettingsSection::Notifications,
        SettingsSection::Appearance,
        SettingsSection::Assistant,
        SettingsSection::Models,
        SettingsSection::Runtime,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            SettingsSection::Notifications => "notifications",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Assistant => "assistant",
            SettingsSection::Models => "models",
            SettingsSection::Runtime => "runtime",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            SettingsSection::Notifications => "Notifications",
            SettingsSection::Appearance => "Appearance & Reading",
            SettingsSection::Assistant => "Assistant & Voice",
            SettingsSection::Models => "Auto-Compact & Models",
            SettingsSection::Runtime => "Guard & Runtime",
        }
    }

    pub const fn subtitle(self) -> &'static str {
        match self {
            SettingsSection::Notifications => "In-app pop-ups and OS alerts on this device.",
            SettingsSection::Appearance => {
                "Look, layout scale, motion and conversation reading behavior."
            }
            SettingsSection::Assistant => {
                "Hold-to-talk shortcut, Assistant mode, and spoken replies via Pippen."
            }
            SettingsSection::Models => {
                "Context thresholds, default model for new sessions, classifier and subagents."
            }
            SettingsSection::Runtime => {
                "Approval sign-off rules, rate-limit wait window and git worktrees."
            }
        }
    }

    pub const fn scope(self) -> &'static str {
        match self {
            SettingsSection::Notifications
            | SettingsSection::Appearance
            | SettingsSection::Assistant => "This device",
            SettingsSection::Models | SettingsSection::Runtime => "Server",
        }
    }

    pub const fn footer_note(self) -> &'static str {
        match self {
            SettingsSection::Notifications
            | SettingsSection::Appearance
            | SettingsSection::Assistant => "Saved on this device immediately.",
            SettingsSection::Models | SettingsSection::Runtime => {
                "Server changes save and apply immediately."
            }
        }
    }

    /// The key of this category's rail tab.
    pub fn nav_key(self) -> String {
        format!("settings-nav-{}", self.id())
    }
}

/// Workspace-owned transient UI state (boxed inside `DesktopState`).
#[derive(Default)]
pub struct SettingsWorkspaceState {
    /// Selected category for `ActiveModal::Settings`.
    pub section: SettingsSection,
    /// Live cross-category filter in the left rail.
    pub search_edit: TextEdit,
    /// Inline Default Model disclosure (Models pane).
    pub default_model_open: bool,
    /// Inline Default Model picker filter, separate from the main Model Picker's filter.
    pub default_model_filter: TextEdit,
    /// Optional control key to focus once the workspace opens (deep links).
    pub pending_focus: Option<String>,
    /// True while recording a custom hold-to-talk shortcut in the Assistant pane.
    pub recording_assistant_shortcut: bool,
    /// Status or refusal message shown below the shortcut recorder: `(message, is_error)`.
    pub shortcut_status: Option<(String, bool)>,
}

impl SettingsWorkspaceState {
    pub fn reset(&mut self) {
        self.section = SettingsSection::Notifications;
        self.search_edit.clear();
        self.default_model_open = false;
        self.default_model_filter.clear();
        self.pending_focus = None;
        self.recording_assistant_shortcut = false;
        self.shortcut_status = None;
    }

    pub fn search_query(&self) -> &str {
        self.search_edit.text.trim()
    }
}

impl DesktopState {
    /// Opens the unified Settings workspace on a category, resetting transient state.
    pub fn open_settings_section(&mut self, section: SettingsSection) {
        self.settings_ws.reset();
        self.settings_ws.section = section;
        self.app.active_modal = Some(ActiveModal::Settings);
        self.app.preview_palette_id = None;
    }

    /// Deep link `default-model`: Models pane with the inline picker open and focused.
    pub fn open_settings_default_model(&mut self) {
        self.settings_ws.reset();
        self.settings_ws.section = SettingsSection::Models;
        self.settings_ws.default_model_open = true;
        self.settings_ws.pending_focus = Some("settings-default-model-filter".into());
        self.app.active_modal = Some(ActiveModal::Settings);
        self.app.preview_palette_id = None;
    }

    /// Deep link `worktree-settings`: Runtime pane focused on Git worktrees.
    pub fn open_settings_worktree(&mut self) {
        self.settings_ws.reset();
        self.settings_ws.section = SettingsSection::Runtime;
        self.settings_ws.pending_focus = Some("settings-wt-enabled".into());
        self.app.active_modal = Some(ActiveModal::Settings);
        self.app.preview_palette_id = None;
    }

    /// Clears workspace transients after the workspace closes by any route.
    pub fn reset_settings_workspace_after_close(&mut self) {
        self.settings_ws.reset();
        self.app.preview_palette_id = None;
    }

    /// Clears workspace transients when another overlay, modal, or event replaces the workspace.
    pub fn reset_settings_workspace_if_open(&mut self) {
        if self.app.active_modal.is_some_and(is_workspace_modal) {
            self.reset_settings_workspace_after_close();
        }
    }
}

/// The effective category for an active settings workspace variant.
pub fn section_for_modal(s: &DesktopState, modal: ActiveModal) -> SettingsSection {
    match modal {
        ActiveModal::Notifications => SettingsSection::Notifications,
        ActiveModal::Appearance => SettingsSection::Appearance,
        ActiveModal::Settings => s.settings_ws.section,
        _ => SettingsSection::Notifications,
    }
}

/// Whether `modal` is one of the three entries of the unified workspace.
pub fn is_workspace_modal(modal: ActiveModal) -> bool {
    matches!(
        modal,
        ActiveModal::Settings | ActiveModal::Appearance | ActiveModal::Notifications
    )
}
