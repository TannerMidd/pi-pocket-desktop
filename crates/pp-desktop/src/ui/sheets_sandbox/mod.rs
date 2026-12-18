//! Native desktop port of the `gondolin` extension sheet (B3-33a: P-231).
//!
//! Displays host readiness checks and setup progress, a form to create a new sandboxed session,
//! and the sandbox list with Open, Stop, Reset (confirm), and Delete (confirm). Diff review,
//! patch apply, and the session status pill are added by B3-33b.

mod list;

use std::collections::HashMap;

use pp_protocol::types::{
    ConversationId, GondolinSetupState, GondolinStatus,
};
use pp_state::ActiveModal;
use rune::{El, Icon, TextEdit};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::sidebar::{ToolTrailing, render_tool_row};
use crate::worker::BackendCommand;

pub use list::render_sandbox_modal;

/// Shield-check icon matching `pi-pocket/src/server/extensions/gondolin/index.js:5`.
pub(crate) static SANDBOX_ICON: Icon = Icon {
    name: "sandbox",
    view: 24.0,
    body: r#"<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z M9 12l2 2 4-4" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Maximum setup log lines retained in memory (`gondolin/index.js:62`).
const MAX_SETUP_LINES: usize = 40;

/// Confirmation kind for a destructive sandbox row action (`gondolin/index.js:711-757`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SandboxConfirmKind {
    Reset,
    Delete,
}

/// Active inline confirmation prompt on a sandbox row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SandboxConfirm {
    pub id: String,
    pub kind: SandboxConfirmKind,
}

/// In-flight row action kind (`gondolin/index.js:411, 493-514`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SandboxRowAction {
    Stop,
    Reset,
    Delete,
}

/// Workspace source mode for creating a sandbox (`gondolin/index.js:402, 571-594`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SandboxSourceKind {
    #[default]
    Empty,
    Repo,
    Git,
}

impl SandboxSourceKind {
    pub(crate) fn as_wire(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Repo => "repo",
            Self::Git => "git",
        }
    }
}

/// Network egress policy for creating a sandbox (`gondolin/index.js:408, 661-671`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SandboxNetworkMode {
    #[default]
    Allowlist,
    Off,
    Open,
}

impl SandboxNetworkMode {
    pub(crate) fn from_wire(raw: &str) -> Self {
        match raw {
            "off" => Self::Off,
            "open" => Self::Open,
            _ => Self::Allowlist,
        }
    }

    pub(crate) fn as_wire(self) -> &'static str {
        match self {
            Self::Allowlist => "allowlist",
            Self::Off => "off",
            Self::Open => "open",
        }
    }
}

/// UI and cached server state for the Sandbox sheet, stored behind `Box` on `DesktopState`.
#[derive(Debug, Default)]
pub(crate) struct SandboxSheetState {
    pub data: Option<GondolinStatus>,
    pub loading: bool,
    pub load_error: Option<String>,
    pub setting_up: bool,
    pub setup_error: Option<String>,
    /// Create-sandbox form state (`gondolin/index.js:401-413`).
    pub title_edit: TextEdit,
    pub source_kind: SandboxSourceKind,
    pub source_path_edit: TextEdit,
    pub include_uncommitted: bool,
    pub repo_url_edit: TextEdit,
    pub network_mode: SandboxNetworkMode,
    pub touched_source: bool,
    pub form_initialized: bool,
    pub creating: bool,
    pub create_error: Option<String>,
    /// Per-row confirmation, busy, and error state (`gondolin/index.js:411, 414-415`).
    pub confirming: Option<SandboxConfirm>,
    pub row_busy: HashMap<String, SandboxRowAction>,
    pub row_errors: HashMap<String, String>,
}

impl SandboxSheetState {
    /// Initializes create-form defaults once from loaded status (`gondolin/index.js:420-435`).
    pub(crate) fn init_form_defaults(&mut self, active_session: Option<ConversationId>) {
        if self.form_initialized || self.touched_source {
            return;
        }
        let Some(data) = self.data.as_ref() else {
            return;
        };
        self.form_initialized = true;
        if !data.settings.network_mode.is_empty() {
            self.network_mode = SandboxNetworkMode::from_wire(&data.settings.network_mode);
        }
        if let Some(cwd) = current_cwd_in(data, active_session) {
            self.source_kind = SandboxSourceKind::Repo;
            self.source_path_edit.replace_text(cwd);
        }
    }

    /// Merges a `POST /setup` response into cached status.
    pub(crate) fn apply_setup_started(&mut self, setup: GondolinSetupState) {
        self.setting_up = false;
        self.setup_error = None;
        if let Some(data) = self.data.as_mut() {
            data.setup.running = setup.running;
            if !setup.lines.is_empty() {
                data.setup.lines = setup.lines;
                trim_setup_lines(&mut data.setup.lines);
            }
            if setup.error.is_some() {
                data.setup.error = setup.error;
            }
        }
    }

    /// Appends a live setup progress line from the `gondolin` `"setup"` SSE event (`gondolin/index.js:60-67`).
    pub(crate) fn append_setup_line(&mut self, line: String) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        data.setup.running = true;
        data.setup.lines.push(line);
        trim_setup_lines(&mut data.setup.lines);
    }

    /// Drops a sandbox by `id` from cached status and clears its transient row state.
    pub(crate) fn drop_sandbox(&mut self, id: &str) {
        if let Some(data) = self.data.as_mut() {
            data.sandboxes.retain(|sb| sb.id != id);
            data.conversation_by_sandbox.remove(id);
            data.sandbox_by_conversation.retain(|_, sb_id| sb_id != id);
        }
        if self.confirming.as_ref().is_some_and(|c| c.id == id) {
            self.confirming = None;
        }
        self.row_busy.remove(id);
        self.row_errors.remove(id);
    }

    /// Marks a sandbox as stopped in cached status and clears its transient row state.
    pub(crate) fn mark_stopped(&mut self, id: &str) {
        if let Some(data) = self.data.as_mut()
            && let Some(sb) = data.sandboxes.iter_mut().find(|sb| sb.id == id)
        {
            sb.state = "stopped".to_string();
        }
        self.row_busy.remove(id);
        self.row_errors.remove(id);
    }

    /// Clears transient row state after a reset succeeds.
    pub(crate) fn mark_reset(&mut self, id: &str) {
        if self.confirming.as_ref().is_some_and(|c| c.id == id) {
            self.confirming = None;
        }
        self.row_busy.remove(id);
        self.row_errors.remove(id);
    }

    /// Drops `confirming` if the referenced sandbox no longer exists after a reload.
    pub(crate) fn prune_confirm(&mut self) {
        let Some(id) = self.confirming.as_ref().map(|c| c.id.as_str()) else {
            return;
        };
        let still_exists = self
            .data
            .as_ref()
            .is_some_and(|d| d.sandboxes.iter().any(|sb| sb.id == id));
        if !still_exists {
            self.confirming = None;
        }
    }

    /// Summary badge for the sidebar Tools row, if sandboxes are loaded.
    pub(crate) fn tools_badge(&self) -> Option<String> {
        let data = self.data.as_ref()?;
        if data.setup.running || self.setting_up {
            return Some("Setting up".to_string());
        }
        let running = data
            .sandboxes
            .iter()
            .filter(|sb| sb.state == "running" || sb.state == "starting")
            .count();
        if running > 0 {
            return Some(format!("{running} running"));
        }
        if !data.sandboxes.is_empty() {
            return Some(format!("{}", data.sandboxes.len()));
        }
        None
    }
}

fn trim_setup_lines(lines: &mut Vec<String>) {
    if lines.len() > MAX_SETUP_LINES {
        let excess = lines.len() - MAX_SETUP_LINES;
        lines.drain(..excess);
    }
}

pub(crate) fn current_cwd_in(
    data: &GondolinStatus,
    active_session: Option<ConversationId>,
) -> Option<&str> {
    let cid = active_session?;
    data.cwd_by_conversation
        .get(&cid.to_string())
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
}

/// Returns whether the Sandbox (Gondolin) entry point is available for the current user and server.
///
/// Matches `gondolin.ts:198`: `web.client("gondolin", { access: "owner" })`.
pub(crate) fn sandbox_available(s: &DesktopState) -> bool {
    if !s.app.user.role.eq_ignore_ascii_case("owner") {
        return false;
    }
    s.app
        .server_meta
        .ui
        .iter()
        .any(|m| m.module == "gondolin")
        || crate::app_state::has_extension_named(&s.app.server_meta.extensions, "gondolin")
        || s.sandbox_ui.data.is_some()
}

/// Opens the Sandbox modal sheet and requests fresh status (`gondolin/index.js:39-55, 70-77`).
pub(crate) fn open_sandbox_sheet(st: &mut DesktopState) {
    st.app.active_modal = Some(ActiveModal::Sandbox);
    st.sandbox_ui.confirming = None;
    st.sandbox_ui.load_error = None;
    st.sandbox_ui.setup_error = None;
    st.sandbox_ui.create_error = None;
    if st.sandbox_ui.data.is_none() {
        st.sandbox_ui.loading = true;
    } else {
        st.sandbox_ui.init_form_defaults(st.app.active_session);
    }
    st.send_command(BackendCommand::LoadSandboxStatus);
}

/// Handles `ext` SSE events emitted by `gondolin` (`changed` and `setup`, `gondolin/index.js:58-68`).
pub(crate) fn handle_sandbox_ext_event(st: &mut DesktopState, event: &str, data: &Value) {
    match event {
        "changed" => {
            st.send_command(BackendCommand::LoadSandboxStatus);
        }
        "setup" => {
            if let Some(line) = data
                .get("line")
                .and_then(Value::as_str)
                .filter(|line| !line.is_empty())
            {
                st.sandbox_ui.append_setup_line(line.to_string());
            }
        }
        _ => {}
    }
}

/// Compact memo key for the Tools sidebar row so status and availability updates repaint it.
pub(crate) fn sandbox_sidebar_memo_key(s: &DesktopState) -> (bool, Option<String>) {
    (sandbox_available(s), s.sandbox_ui.tools_badge())
}

/// Renders the Sandbox row in the sidebar Tools page.
pub(crate) fn render_sandbox_tool_row(s: &DesktopState, t: &PocketTokens) -> Option<El> {
    if !sandbox_available(s) {
        return None;
    }
    let trailing = match s.sandbox_ui.tools_badge() {
        Some(badge) => ToolTrailing::Mode(badge),
        None => ToolTrailing::None,
    };
    Some(render_tool_row(
        "tool-sandbox",
        &SANDBOX_ICON,
        "Sandbox (Gondolin)",
        "Isolated micro-VM sandboxes",
        trailing,
        t,
        |st: &mut DesktopState| st.run_named_action("sandbox"),
    ))
}
