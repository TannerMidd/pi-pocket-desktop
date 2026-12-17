#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use pp_protocol::types::{
    AgyStepsResponse, Attachment, CleanupPlanResponse, ClientBlock, ClientEntry, ConversationId,
    DesignArtifactSummary, DesignCheckResponse, DesignDetailResponse, DesignExportResponse,
    DesignSystemResponse, DesignVersionMeta, ModelRef, ServerEvent, UploadedAttachment,
};
use pp_state::{
    ActiveModal, AppAction, AppState, ConnectionStatus, InspectorTab, LauncherItemKind,
    LocalPrefs, PaletteDef, RoomState, SendMode, ThemeLook, ThinkingMode, apply_demo_scene,
    apply_server_event, palette_at, palette_by_id, query_launcher,
};
use rune::{Image, ImageCache, Pixels, TextEdit, Tx, WakeKey, Waker};
use rune_kit::diff::{DiffMode, DiffState, parse as parse_unified_diff};
use rune_kit::shell::PaneState;

use crate::theme_kit::{PocketPaletteSpec, PocketTheme, palette_spec_from_def};
use crate::worker::{BackendCommand, BackendEvent, infer_mime_from_path};

/// Matches a server extension name against `base` (e.g. `"antigravity"` matches
/// `"antigravity"`, `"pocket-antigravity"`, `"antigravity.ts"`, or `"*-antigravity"`).
pub fn has_extension_named(extensions: &[String], base: &str) -> bool {
    let base_lower = base.to_ascii_lowercase();
    let pocket_prefixed = format!("pocket-{base_lower}");
    let dash_suffix = format!("-{base_lower}");
    extensions.iter().any(|raw| {
        let name = raw
            .strip_suffix(".ts")
            .unwrap_or(raw)
            .to_ascii_lowercase();
        name == base_lower || name == pocket_prefixed || name.ends_with(&dash_suffix)
    })
}

/// Converts a `pp_state::PaletteDef` + `ThemeLook` into `theme_kit::PocketPaletteSpec`.
pub fn palette_to_spec(p: &PaletteDef, look: ThemeLook) -> PocketPaletteSpec {
    palette_spec_from_def(p, look)
}

/// Extracts the full (untruncated) markdown/text content from a [`ClientEntry`].
pub fn full_entry_markdown(entry: &ClientEntry) -> String {
    match entry {
        ClientEntry::User { text, .. } => text.clone(),
        ClientEntry::Assistant { blocks, error, .. } => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|b| match b {
                    ClientBlock::Text { text } if !text.is_empty() => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            if !parts.is_empty() {
                parts.join("\n\n")
            } else {
                error.clone().unwrap_or_default()
            }
        }
        ClientEntry::ToolResult { text, .. } => text.clone(),
        ClientEntry::Compaction { summary, .. } => summary.clone(),
        ClientEntry::Reset { text, .. } => text.clone().unwrap_or_default(),
        ClientEntry::Shell {
            command, output, ..
        } => {
            if output.is_empty() {
                format!("$ {command}")
            } else {
                format!("$ {command}\n{output}")
            }
        }
        ClientEntry::Command {
            command, output, ..
        } => {
            if output.is_empty() {
                format!("/{command}")
            } else {
                format!("/{command}\n{output}")
            }
        }
        ClientEntry::Note { text, .. } | ClientEntry::TurnNote { text, .. } => text.clone(),
        ClientEntry::FromPi { title, file, .. } => {
            if title.is_empty() {
                file.clone()
            } else if file.is_empty() {
                title.clone()
            } else {
                format!("{title} ({file})")
            }
        }
        ClientEntry::Other { .. } => String::new(),
    }
}

/// Full-pane workspace board displayed in place of the session transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceBoard {
    Subagents,
    Running,
    Family {
        root_id: ConversationId,
        filter: String,
        page: usize,
    },
}

/// Client-side state for an attachment currently uploading or queued on the composer.
#[derive(Debug, Clone)]
pub struct PendingAttachment {
    pub local_id: u64,
    pub filename: String,
    pub mime: String,
    pub size: u64,
    pub uploading: bool,
    pub error: Option<String>,
    pub uploaded: Option<UploadedAttachment>,
    pub preview_key: Option<String>,
}

/// Viewer state for inspecting and sharing a session artifact.
#[derive(Debug, Clone)]
pub struct ArtifactViewerState {
    pub conv_id: ConversationId,
    pub artifact_id: String,
    pub title: String,
    pub artifact_type: String,
    pub version: u32,
    pub versions: u32,
    pub content: Option<String>,
    pub loading: bool,
    pub share_open: bool,
    pub share_hours: Option<u32>,
    pub share_follow_newest: bool,
}

/// Viewer state for inspecting and steering an Antigravity (`agy`) run.
#[derive(Debug, Clone)]
pub struct AgyRunViewerState {
    pub conv_id: ConversationId,
    pub run_id: String,
    pub steps: Option<AgyStepsResponse>,
    pub raw_mode: bool,
    pub raw_output: Option<String>,
    pub steer_draft: String,
}

/// Active mode tab inside the native Design Studio inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignTab {
    #[default]
    Canvas,
    Versions,
    Comments,
    System,
    Check,
}

/// Device viewport preset for Design Studio previews, exports, and checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignViewport {
    #[default]
    Desktop,
    Tablet,
    Mobile,
}

impl DesignViewport {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Tablet => "tablet",
            Self::Mobile => "mobile",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tablet => "Tablet",
            Self::Mobile => "Mobile",
        }
    }

    pub fn dimensions_label(self) -> &'static str {
        match self {
            Self::Desktop => "1920×1080",
            Self::Tablet => "820×1180",
            Self::Mobile => "390×844",
        }
    }
}

/// Canvas backdrop preference inside Design Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignBackdrop {
    #[default]
    Auto,
    Light,
    Dark,
}

impl DesignBackdrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn color_scheme_arg(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Light => Some("light"),
            Self::Dark => Some("dark"),
        }
    }
}

/// State for the native Design Studio (`InspectorTab::Design`).
pub struct DesignStudioState {
    pub tab: DesignTab,
    pub selected_artifact: Option<String>,
    pub selected_version: Option<u32>,
    pub viewport: DesignViewport,
    pub backdrop: DesignBackdrop,
    pub artifacts_by_room: HashMap<ConversationId, Vec<DesignArtifactSummary>>,
    pub artifacts_loading: bool,
    pub artifacts_error: Option<String>,
    pub detail_by_key: HashMap<(ConversationId, String), DesignDetailResponse>,
    pub system_by_room: HashMap<ConversationId, DesignSystemResponse>,
    pub system_loading: bool,
    pub system_error: Option<String>,
    pub system_selected_mode: Option<String>,
    pub check_by_key: HashMap<(ConversationId, String), DesignCheckResponse>,
    pub check_loading: bool,
    pub check_error: Option<String>,
    pub preview_key: Option<String>,
    pub preview_loading: bool,
    pub preview_error: Option<String>,
    pub last_export: Option<DesignExportResponse>,
    pub comment_text_edit: TextEdit,
    pub comment_selector_edit: TextEdit,
}

impl Default for DesignStudioState {
    fn default() -> Self {
        Self {
            tab: DesignTab::Canvas,
            selected_artifact: None,
            selected_version: None,
            viewport: DesignViewport::Desktop,
            backdrop: DesignBackdrop::Auto,
            artifacts_by_room: HashMap::new(),
            artifacts_loading: false,
            artifacts_error: None,
            detail_by_key: HashMap::new(),
            system_by_room: HashMap::new(),
            system_loading: false,
            system_error: None,
            system_selected_mode: None,
            check_by_key: HashMap::new(),
            check_loading: false,
            check_error: None,
            preview_key: None,
            preview_loading: false,
            preview_error: None,
            last_export: None,
            comment_text_edit: TextEdit::default(),
            comment_selector_edit: TextEdit::default(),
        }
    }
}

/// Desktop overlays extending `pp_state::ActiveModal` for full web parity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    ModelPicker,
    Shortcuts,
    Find,
    MessageActions { entry_id: u64 },
    SessionActions { session_id: ConversationId },
    ImageLightbox,
    ArtifactViewer,
    Invite,
    People,
    EditTags,
    FilterTags,
    AgyRuns,
    AgyRunView,
    AskSomeone,
    Updates,
    SessionCleanup,
    Worktree,
    HistorySearch,
    Trust,
}

/// Complete UI-thread state for the Rune desktop application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeKind {
    Sidebar,
    Inspector,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveResizeGuide {
    pub kind: ResizeKind,
    pub start_width: f32,
    pub target_width: f32,
    pub min_width: f32,
    pub max_width: f32,
}

pub struct DesktopState {
    pub app: AppState,

    // Active theme identifier (including `"desktop"` for Omarchy live theme sync)
    pub theme_id: String,
    pub presentation_mode: HashMap<String, String>,
    last_synced_palette_index: usize,

    // Rich parity overlays
    pub overlay: Option<Overlay>,

    // Off-thread image decoding & live browser frame state
    pub image_cache: Option<ImageCache>,
    pub decoded_images: HashMap<String, Image>,
    pub image_requests_inflight: HashSet<String>,
    pub browser_frame_meta: HashMap<ConversationId, (u64, u32, u32)>,
    pub browser_frame_rev: u64,

    // Workspace boards, team bar, and subagent/running board state
    pub workspace_board: Option<WorkspaceBoard>,
    pub team_bar_open: HashMap<ConversationId, bool>,
    pub team_bar_show_finished: HashMap<ConversationId, bool>,
    pub team_bar_stop_confirm: Option<ConversationId>,
    pub team_bar_stop_jobs: bool,
    pub subagents_board_filter: String,
    pub subagents_board_search: String,
    pub subagents_board_selected: Option<ConversationId>,
    pub running_board_window_hours: u32,
    pub recent_filter_pinned: bool,

    // AskCard form drafts & composer attachments
    pub ask_drafts: HashMap<String, HashMap<String, String>>,
    pub ask_other_drafts: HashMap<String, HashMap<String, String>>,
    pub pending_attachments: Vec<PendingAttachment>,
    pub next_attachment_id: u64,
    pub composer_inline_files: bool,

    // History search, in-transcript Find, and Message Actions sheet
    pub history_search_query: String,
    pub find_query: String,
    pub find_selected_idx: usize,
    pub find_loading_history: bool,
    pub highlighted_entry_id: Option<u64>,
    pub scroll_to_entry_id: Option<u64>,
    pub message_sheet_edit_mode: bool,
    pub message_sheet_edit_text: String,
    pub message_sheet_worktree: bool,
    pub message_sheet_model_picker: bool,
    pub message_sheet_model_query: String,

    // Lightbox, Artifact Viewer, Antigravity Run Viewer, Cleanup, Invites, Tags, Diff, Export
    pub lightbox_image_key: Option<String>,
    pub lightbox_title: String,
    pub artifact_viewer: Option<ArtifactViewerState>,
    pub artifact_contents: HashMap<String, String>,
    pub agy_run_viewer: Option<AgyRunViewerState>,
    pub agy_expanded_steps: HashSet<String>,
    pub agy_step_diffs: HashMap<String, String>,
    pub agy_stop_armed: bool,
    pub agy_expand_all: bool,
    agy_runs_requested: HashSet<ConversationId>,
    ask_someone_requested: HashSet<ConversationId>,
    pub cleanup_plan: Option<CleanupPlanResponse>,
    pub cleanup_age_days: u32,
    pub cleanup_job: Option<serde_json::Value>,
    pub invite_role: String,
    pub invite_scope_session: bool,
    pub invite_minutes: u32,
    pub invite_as_owner: bool,
    pub invite_qr_pixels: Option<(String, Pixels)>,
    pub access_mode: String,
    pub access_switching: bool,
    pub access_switch_error: Option<(String, Option<String>)>,
    pub regenerate_invite_on_hello: bool,
    pub tag_edit_ids: Vec<ConversationId>,
    pub tag_edit_input: String,
    pub diff_selected_idx: usize,
    pub diff_wrap: bool,
    pub undo_archive_ids: Vec<ConversationId>,
    pub notice_hovered_id: Option<u64>,
    pub notice_active_id: Option<u64>,
    pub notice_active_deadline: Option<f64>,
    pub exported_markdown_preview: Option<String>,
    pub last_seen_sent: HashMap<ConversationId, u64>,

    // Interactive Rune text editors
    pub composer_edit: TextEdit,
    pub sidebar_search_edit: TextEdit,
    pub launcher_edit: TextEdit,
    pub chat_edit: TextEdit,
    pub notes_edit: TextEdit,
    pub connect_url_edit: TextEdit,
    pub connect_token_edit: TextEdit,
    pub new_session_title_edit: TextEdit,
    pub new_session_cwd_edit: TextEdit,
    pub model_filter_edit: TextEdit,
    pub file_filter_edit: TextEdit,

    // Full Feature Parity editors & sheet state
    pub auto_compact_edit: TextEdit,
    pub instructions_edit: TextEdit,
    pub compact_instructions_edit: TextEdit,
    pub reset_handoff_edit: TextEdit,
    pub auth_prompt_edit: TextEdit,
    pub custom_prov_name_edit: TextEdit,
    pub custom_prov_url_edit: TextEdit,
    pub custom_prov_key_edit: TextEdit,
    pub budget_edit: TextEdit,
    pub ext_search_edit: TextEdit,
    pub ext_tab: u8,
    pub ext_state_filter: u8,
    pub ext_setting_edits: HashMap<String, TextEdit>,
    pub ext_setting_drafts: HashMap<String, HashMap<String, serde_json::Value>>,
    pub ext_confirm_toggle: Option<(String, bool, String)>,
    pub memory_new_edit: TextEdit,
    pub memory_scope: String,
    pub schedule_when_edit: TextEdit,
    pub schedule_compact_before: bool,
    pub hook_name_edit: TextEdit,
    pub hook_instructions_edit: TextEdit,
    pub pi_sessions_search_edit: TextEdit,
    pub browser_url_edit: TextEdit,
    pub pip_edit: TextEdit,
    pub surface_pending: HashMap<String, HashMap<String, serde_json::Value>>,
    pub surface_text_edits: HashMap<String, TextEdit>,
    pub surface_confirm: Option<(String, String, u64, String)>,

    // Native Design Studio state (`InspectorTab::Design`)
    pub design: DesignStudioState,

    // Resizable shell panes
    pub sidebar_pane: PaneState,
    pub inspector_pane: PaneState,
    pub active_resize: Option<ActiveResizeGuide>,

    // Cached diff viewer state (kept in sync with active room's selected_diff_patch)
    pub diff_state: DiffState,
    pub diff_cache_key: Option<(ConversationId, String, usize, bool)>,

    // Composer autocomplete popup selection
    pub autocomplete_idx: usize,

    // Performance windowing & progressive disclosure for large workspaces (200+ sessions)
    pub quiet_expanded: bool,
    pub sidebar_limit: usize,
    pub transcript_limit: usize,

    // Async bridge to background Tokio network worker
    pub cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<BackendCommand>>,
    pub event_rx: Option<mpsc::Receiver<BackendEvent>>,

    // Monotonic app clock in seconds (updated in poll)
    pub now_secs: f64,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self::new_with_demo(None, None, true)
    }
}

impl DesktopState {
    pub fn new(
        cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<BackendCommand>>,
        event_rx: Option<mpsc::Receiver<BackendEvent>>,
    ) -> Self {
        Self::new_with_demo(cmd_tx, event_rx, false)
    }

    pub fn new_with_demo(
        cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<BackendCommand>>,
        event_rx: Option<mpsc::Receiver<BackendEvent>>,
        demo_mode: bool,
    ) -> Self {
        let mut app = AppState::new();
        app.server_url = "http://127.0.0.1:8787".to_string();
        app.demo_mode = demo_mode;

        let mut st = Self {
            theme_id: palette_at(app.palette_index).id.to_string(),
            presentation_mode: HashMap::new(),
            last_synced_palette_index: app.palette_index,
            overlay: None,
            image_cache: None,
            decoded_images: HashMap::new(),
            image_requests_inflight: HashSet::new(),
            browser_frame_meta: HashMap::new(),
            browser_frame_rev: 0,
            workspace_board: None,
            team_bar_open: HashMap::new(),
            team_bar_show_finished: HashMap::new(),
            team_bar_stop_confirm: None,
            team_bar_stop_jobs: false,
            subagents_board_filter: String::new(),
            subagents_board_search: String::new(),
            subagents_board_selected: None,
            running_board_window_hours: 24,
            recent_filter_pinned: false,
            ask_drafts: HashMap::new(),
            ask_other_drafts: HashMap::new(),
            pending_attachments: Vec::new(),
            next_attachment_id: 1,
            composer_inline_files: false,
            history_search_query: String::new(),
            find_query: String::new(),
            find_selected_idx: 0,
            find_loading_history: false,
            highlighted_entry_id: None,
            scroll_to_entry_id: None,
            message_sheet_edit_mode: false,
            message_sheet_edit_text: String::new(),
            message_sheet_worktree: false,
            message_sheet_model_picker: false,
            message_sheet_model_query: String::new(),
            lightbox_image_key: None,
            lightbox_title: String::new(),
            artifact_viewer: None,
            artifact_contents: HashMap::new(),
            agy_run_viewer: None,
            agy_expanded_steps: HashSet::new(),
            agy_step_diffs: HashMap::new(),
            agy_stop_armed: false,
            agy_expand_all: false,
            agy_runs_requested: HashSet::new(),
            ask_someone_requested: HashSet::new(),
            cleanup_plan: None,
            cleanup_age_days: 30,
            cleanup_job: None,
            invite_role: "guest".to_string(),
            invite_scope_session: false,
            invite_minutes: 60,
            invite_as_owner: false,
            invite_qr_pixels: None,
            access_mode: "local".to_string(),
            access_switching: false,
            access_switch_error: None,
            regenerate_invite_on_hello: false,
            tag_edit_ids: Vec::new(),
            tag_edit_input: String::new(),
            diff_selected_idx: 0,
            diff_wrap: false,
            undo_archive_ids: Vec::new(),
            notice_hovered_id: None,
            notice_active_id: None,
            notice_active_deadline: None,
            exported_markdown_preview: None,
            last_seen_sent: HashMap::new(),
            connect_url_edit: TextEdit::new(&app.server_url),
            connect_token_edit: TextEdit::default(),
            new_session_title_edit: TextEdit::default(),
            new_session_cwd_edit: TextEdit::default(),
            composer_edit: TextEdit::default(),
            sidebar_search_edit: TextEdit::default(),
            launcher_edit: TextEdit::default(),
            chat_edit: TextEdit::default(),
            notes_edit: TextEdit::default(),
            model_filter_edit: TextEdit::default(),
            file_filter_edit: TextEdit::default(),
            auto_compact_edit: TextEdit::default(),
            instructions_edit: TextEdit::default(),
            compact_instructions_edit: TextEdit::default(),
            reset_handoff_edit: TextEdit::default(),
            auth_prompt_edit: TextEdit::default(),
            custom_prov_name_edit: TextEdit::default(),
            custom_prov_url_edit: TextEdit::default(),
            custom_prov_key_edit: TextEdit::default(),
            budget_edit: TextEdit::default(),
            ext_search_edit: TextEdit::default(),
            ext_tab: 0,
            ext_state_filter: 0,
            ext_setting_edits: HashMap::new(),
            ext_setting_drafts: HashMap::new(),
            ext_confirm_toggle: None,
            memory_new_edit: TextEdit::default(),
            memory_scope: "project".to_string(),
            schedule_when_edit: TextEdit::default(),
            schedule_compact_before: false,
            hook_name_edit: TextEdit::default(),
            hook_instructions_edit: TextEdit::default(),
            pi_sessions_search_edit: TextEdit::default(),
            browser_url_edit: TextEdit::default(),
            pip_edit: TextEdit::default(),
            surface_pending: HashMap::new(),
            surface_text_edits: HashMap::new(),
            surface_confirm: None,
            design: DesignStudioState::default(),
            sidebar_pane: PaneState::new(300.0).range(220.0, 480.0),
            inspector_pane: PaneState::new(460.0).range(280.0, 960.0),
            active_resize: None,
            diff_state: DiffState::new(Vec::new()),
            diff_cache_key: None,
            autocomplete_idx: 0,
            quiet_expanded: false,
            sidebar_limit: 24,
            transcript_limit: 36,
            cmd_tx,
            event_rx,
            now_secs: 0.0,
            app,
        };

        if !demo_mode && !cfg!(test) {
            st.hydrate_from_prefs(LocalPrefs::load());
        }
        st
    }

    /// Hydrates desktop state from a loaded [`LocalPrefs`] snapshot.
    pub fn hydrate_from_prefs(&mut self, prefs: LocalPrefs) {
        self.app.look = prefs.look;
        self.theme_id = prefs.theme_id;
        if self.theme_id != "desktop"
            && let Some((idx, _)) = palette_by_id(&self.theme_id)
        {
            self.app.palette_index = idx;
        }
        self.last_synced_palette_index = self.app.palette_index;
        self.app.density = prefs.density;
        self.app.column_width = prefs.column_width;
        self.app.thinking_mode = prefs.thinking_mode;
        if prefs.font_size.is_finite() && prefs.font_size > 0.0 {
            self.app.font_size = prefs.font_size.clamp(10.0, 28.0);
        }
        self.app.pinned_sessions = prefs.pinned_sessions.into_iter().collect();
        self.app.favorite_models = prefs.favorite_models.into_iter().collect();
        self.app.viewed_diffs = prefs
            .viewed_diff_files
            .into_iter()
            .filter_map(|(k, viewed)| viewed.then_some(k))
            .collect();
        self.app.work_cleared_at = prefs.work_cleared_at;
        self.app.drafts = prefs.drafts;
        self.app.sent_history = prefs.sent_history;
        self.app.tag_filter = prefs.tag_filter;
        if let Some(w) = prefs.sidebar_width
            && w.is_finite()
        {
            self.sidebar_pane.set_width(w.clamp(220.0, 480.0));
        }
        if let Some(w) = prefs.inspector_width
            && w.is_finite()
        {
            self.inspector_pane.set_width(w.clamp(280.0, 960.0));
        }
        self.presentation_mode = prefs.presentation_mode;
        if let Some(mode) = prefs
            .access_mode
            .filter(|m| pp_protocol::types::is_valid_access_mode(m))
        {
            self.access_mode = mode;
        }
    }

    /// Snapshots current desktop state into a [`LocalPrefs`] value.
    pub fn to_local_prefs(&self) -> LocalPrefs {
        let mut pinned_sessions: Vec<ConversationId> =
            self.app.pinned_sessions.iter().copied().collect();
        pinned_sessions.sort_unstable();
        let mut favorite_models: Vec<String> = self.app.favorite_models.iter().cloned().collect();
        favorite_models.sort();
        let viewed_diff_files: HashMap<String, bool> = self
            .app
            .viewed_diffs
            .iter()
            .map(|p| (p.clone(), true))
            .collect();
        LocalPrefs {
            look: self.app.look,
            theme_id: self.theme_id.clone(),
            density: self.app.density,
            column_width: self.app.column_width,
            thinking_mode: self.app.thinking_mode,
            font_size: self.app.font_size,
            pinned_sessions,
            favorite_models,
            viewed_diff_files,
            work_cleared_at: self.app.work_cleared_at.clone(),
            drafts: self.app.drafts.clone(),
            sent_history: self.app.sent_history.clone(),
            tag_filter: self.app.tag_filter.clone(),
            sidebar_width: Some(self.sidebar_pane.width()),
            inspector_width: Some(self.inspector_pane.width()),
            presentation_mode: self.presentation_mode.clone(),
            access_mode: Some(self.access_mode.clone()),
        }
    }

    /// Persists current local preferences to disk (no-op in demo/headless scene mode).
    pub fn save_prefs(&self) {
        if self.app.demo_mode || cfg!(test) {
            return;
        }
        if let Err(err) = self.to_local_prefs().save() {
            tracing::warn!("Failed to save local preferences: {err}");
        }
    }

    /// Selects a theme by ID (including `"desktop"` for Omarchy live theme sync),
    /// updates desktop theme polling, and persists preferences.
    pub fn select_theme_id(&mut self, theme_id: impl Into<String>) {
        let id = theme_id.into();
        let is_desktop = id == "desktop";
        if !is_desktop
            && let Some((idx, def)) = palette_by_id(&id)
        {
            self.app.palette_index = idx;
            self.app.look = def.look_hint;
        }
        self.theme_id = id;
        self.app.preview_palette_index = None;
        self.last_synced_palette_index = self.app.palette_index;
        self.send_command(BackendCommand::SetDesktopThemePolling {
            enabled: is_desktop,
        });
        if is_desktop {
            self.send_command(BackendCommand::LoadDesktopTheme);
        }
        self.save_prefs();
    }

    /// Initializes the Rune off-thread [`ImageCache`] with the window waker callback.
    pub fn init_image_cache(&mut self, waker: Waker) {
        self.image_cache = Some(ImageCache::new(waker));
    }

    /// Returns the effective server access mode (`"local"`, `"lan"`, `"cloudflare"`,
    /// `"tailscale"`, or `"tailscale-serve"`), preferring server-reported access metadata.
    pub fn effective_access_mode(&self) -> &str {
        if let Some(mode) = self
            .app
            .active_invite
            .as_ref()
            .and_then(|inv| inv.access.as_ref())
            .map(|a| a.mode.as_str())
            .filter(|m| !m.is_empty())
        {
            return mode;
        }
        if let Some(mode) = self
            .app
            .server_meta
            .access
            .as_ref()
            .map(|a| a.mode.as_str())
            .filter(|m| !m.is_empty())
        {
            return mode;
        }
        self.access_mode.as_str()
    }

    /// Returns the active public/tunnel/tailnet URL reported by the server, if any.
    pub fn effective_access_url(&self) -> Option<&str> {
        self.app
            .active_invite
            .as_ref()
            .and_then(|inv| inv.access.as_ref())
            .and_then(|a| a.url.as_deref())
            .filter(|u| !u.is_empty())
            .or_else(|| {
                self.app
                    .server_meta
                    .access
                    .as_ref()
                    .and_then(|a| a.url.as_deref())
                    .filter(|u| !u.is_empty())
            })
    }

    /// Rasterizes and caches the QR code [`Pixels`] for `self.app.active_invite`.
    pub fn sync_invite_qr(&mut self) {
        let Some(inv) = self.app.active_invite.as_ref() else {
            self.invite_qr_pixels = None;
            return;
        };
        if self
            .invite_qr_pixels
            .as_ref()
            .is_some_and(|(code, _)| code == &inv.code)
        {
            return;
        }
        self.invite_qr_pixels = inv
            .svg
            .as_deref()
            .and_then(crate::qr::qr_svg_to_pixels)
            .map(|px| (inv.code.clone(), px));
    }

    /// Sends a `CreateInvite` request matching the current Invite dialog settings.
    pub fn create_current_invite(&mut self) {
        let role = if self.invite_as_owner {
            Some("owner".to_string())
        } else {
            Some(self.invite_role.clone())
        };
        let session = if !self.invite_as_owner && self.invite_scope_session {
            self.app.active_session
        } else {
            None
        };
        let mins = Some(self.invite_minutes);
        self.send_command(BackendCommand::CreateInvite {
            role,
            session,
            minutes: mins,
        });
    }

    /// Persists the preferred server access mode and asks the worker to restart the managed
    /// local server with `--access <mode>`.
    pub fn request_access_mode_switch(
        &mut self,
        mode: impl Into<String>,
        regenerate_invite: bool,
    ) {
        let mode = mode.into();
        if !pp_protocol::types::is_valid_access_mode(&mode) {
            self.app
                .push_notice("error", format!("Unsupported access mode: {mode}"));
            return;
        }
        self.access_mode = mode.clone();
        self.access_switching = true;
        self.access_switch_error = None;
        self.regenerate_invite_on_hello = regenerate_invite;
        self.save_prefs();
        self.send_command(BackendCommand::SwitchAccessMode { mode });
    }

    /// Submits raw encoded image bytes (PNG/JPEG/WebP/GIF/SVG) to [`ImageCache`] for off-thread decoding.
    pub fn cache_image_bytes(&mut self, key: String, bytes: Vec<u8>) {
        let cache = self
            .image_cache
            .get_or_insert_with(|| ImageCache::new(Arc::new(|| {})));
        let img = cache.load(bytes);
        self.decoded_images.insert(key.clone(), img);
        self.image_requests_inflight.remove(&key);
    }

    /// Ensures an entry attachment image is fetched and decoded off-thread (deduplicated).
    pub fn ensure_entry_image(&mut self, conv_id: ConversationId, entry_id: u64, index: usize) {
        let key = format!("entry:{conv_id}:{entry_id}:{index}");
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
            return;
        }
        self.send_command(BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        });
    }

    /// Scans the latest 12 entries in `room.entries` and prefetches up to 4 attachment images per
    /// entry so visible transcript images decode smoothly without requiring manual clicks.
    pub fn prefetch_visible_entry_images(&mut self, conv_id: ConversationId) {
        if self.app.demo_mode {
            return;
        }
        let to_fetch: Vec<(u64, usize)> = {
            let Some(room) = self.app.rooms.get(&conv_id) else {
                return;
            };
            let mut items = Vec::new();
            if !room.order.is_empty() {
                for entry_id in room.order.iter().rev().take(12) {
                    if let Some(entry) = room.entries.get(entry_id) {
                        let count = match entry {
                            ClientEntry::User { images, .. } => *images,
                            ClientEntry::ToolResult { images, .. } => images.unwrap_or(0),
                            _ => 0,
                        };
                        if count > 0 {
                            items.push((entry.id(), (count as usize).min(4)));
                        }
                    }
                }
            } else {
                let mut ids: Vec<u64> = room.entries.keys().copied().collect();
                ids.sort_unstable();
                for entry_id in ids.into_iter().rev().take(12) {
                    if let Some(entry) = room.entries.get(&entry_id) {
                        let count = match entry {
                            ClientEntry::User { images, .. } => *images,
                            ClientEntry::ToolResult { images, .. } => images.unwrap_or(0),
                            _ => 0,
                        };
                        if count > 0 {
                            items.push((entry.id(), (count as usize).min(4)));
                        }
                    }
                }
            }
            items
        };

        for (entry_id, count) in to_fetch {
            for idx in 0..count {
                self.ensure_entry_image(conv_id, entry_id, idx);
            }
        }
    }

    /// Ensures a workspace image file is fetched and decoded off-thread (deduplicated).
    pub fn ensure_file_image(&mut self, conv_id: ConversationId, path: &str) {
        let key = format!("file:{conv_id}:{path}");
        if self.decoded_images.contains_key(&key) || !self.image_requests_inflight.insert(key) {
            return;
        }
        self.send_command(BackendCommand::FetchFileImage {
            conv_id,
            path: path.to_string(),
        });
    }

    /// Queues a local file upload as a pending composer attachment.
    pub fn enqueue_attachment_upload(&mut self, conv_id: ConversationId, path: PathBuf) {
        let local_id = self.next_attachment_id;
        self.next_attachment_id = self.next_attachment_id.saturating_add(1);
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("attachment")
            .to_string();
        let mime = infer_mime_from_path(&path).to_string();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.pending_attachments.push(PendingAttachment {
            local_id,
            filename,
            mime,
            size,
            uploading: true,
            error: None,
            uploaded: None,
            preview_key: None,
        });
        self.send_command(BackendCommand::UploadAttachment {
            conv_id,
            local_id,
            path,
        });
    }

    pub fn palette_spec(&self) -> PocketPaletteSpec {
        PocketTheme::from_state(self).spec
    }

    /// Compact hashable version tuple covering all visual/theme/reading settings for `rune::memo`.
    pub fn theme_memo_key(&self) -> (PocketPaletteSpec, u32, u8, u8, u8, bool, u64) {
        let theme = PocketTheme::from_state(self);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        theme.stamp.hash(&mut hasher);
        let stamp_hash = hasher.finish();
        let density = match self.app.density {
            pp_state::Density::Comfortable => 0,
            pp_state::Density::Compact => 1,
            pp_state::Density::Tight => 2,
        };
        let width = match self.app.column_width {
            pp_state::ColumnWidth::Comfortable => 0,
            pp_state::ColumnWidth::Wide => 1,
            pp_state::ColumnWidth::Full => 2,
        };
        let thinking = match self.app.thinking_mode {
            ThinkingMode::Off => 0,
            ThinkingMode::Folded => 1,
            ThinkingMode::Open => 2,
        };
        (
            theme.spec,
            self.app.font_size.to_bits(),
            density,
            width,
            thinking,
            self.app.fold_activity,
            stamp_hash,
        )
    }

    /// Sends a [`BackendCommand`] to the background worker (no-op in demo/offline mode except local fallbacks).
    pub fn send_command(&mut self, cmd: BackendCommand) {
        if let BackendCommand::App(action) = cmd {
            self.dispatch(action);
            return;
        }
        if self.app.demo_mode || self.cmd_tx.is_none() {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    /// Drains all pending [`BackendEvent`]s from the background Tokio worker in one frame.
    pub fn drain_events(&mut self) -> bool {
        let mut changed = false;

        // Keep `theme_id` & persisted prefs in sync if legacy UI directly mutated `app.palette_index`.
        if self.app.palette_index != self.last_synced_palette_index {
            let was_desktop = self.theme_id == "desktop";
            self.last_synced_palette_index = self.app.palette_index;
            self.theme_id = palette_at(self.app.palette_index).id.to_string();
            if was_desktop {
                self.send_command(BackendCommand::SetDesktopThemePolling { enabled: false });
            }
            self.save_prefs();
            changed = true;
        }

        let mut drained = Vec::new();
        if let Some(rx) = &self.event_rx {
            while let Ok(ev) = rx.try_recv() {
                drained.push(ev);
            }
        }
        for ev in drained {
            self.apply_backend_event(ev);
            changed = true;
        }
        changed
    }

    /// Applies a single [`BackendEvent`] from the background worker onto [`DesktopState`].
    pub fn apply_backend_event(&mut self, ev: BackendEvent) {
        match ev {
            BackendEvent::Server(sev) => {
                let is_hello = matches!(sev, ServerEvent::Hello(_));
                let is_invite_created = matches!(sev, ServerEvent::InviteCreated(_));
                let view_conv_id = match &sev {
                    ServerEvent::View(v) => Some(v.conversation.id),
                    _ => None,
                };
                let sync_notes = matches!(sev, ServerEvent::Notes(_));
                let sync_diff = matches!(
                    sev,
                    ServerEvent::DiffLoaded { .. }
                        | ServerEvent::ChangesLoaded { .. }
                        | ServerEvent::View(_)
                );
                let sync_ext_settings = match &sev {
                    ServerEvent::ExtensionSettingsLoaded { slug, .. } => Some(slug.clone()),
                    _ => None,
                };
                let ext_settings_invalidated = match &sev {
                    ServerEvent::ExtEvent(e) if e.event == "pocket:settings" => {
                        Some(e.module.clone())
                    }
                    _ => None,
                };
                let design_ext_event = match &sev {
                    ServerEvent::ExtEvent(e)
                        if e.module.eq_ignore_ascii_case("design")
                            || e.module.eq_ignore_ascii_case("pocket-design") =>
                    {
                        Some((e.event.clone(), e.data.clone()))
                    }
                    _ => None,
                };
                let prev_detected_access = if is_hello {
                    self.app.server_meta.access.clone()
                } else {
                    None
                };
                let clear_surface_pending = matches!(sev, ServerEvent::View(_));
                apply_server_event(&mut self.app, sev);
                if is_hello {
                    if self.app.server_meta.access.is_none() && prev_detected_access.is_some() {
                        self.app.server_meta.access = prev_detected_access;
                    }
                    self.agy_runs_requested.clear();
                    self.ask_someone_requested.clear();
                    if !self.access_switching
                        && let Some(mode) = self
                            .app
                            .server_meta
                            .access
                            .as_ref()
                            .map(|a| a.mode.as_str())
                            .filter(|m| pp_protocol::types::is_valid_access_mode(m))
                    {
                        self.access_mode = mode.to_string();
                    }
                    if self.regenerate_invite_on_hello {
                        self.regenerate_invite_on_hello = false;
                        if self.overlay == Some(Overlay::Invite) {
                            self.create_current_invite();
                        }
                    }
                    if self.theme_id == "desktop" {
                        self.send_command(BackendCommand::SetDesktopThemePolling { enabled: true });
                    }
                    if let Some(cid) = self.app.active_session {
                        self.maybe_load_room_extensions(cid, true);
                    }
                }
                if is_invite_created {
                    self.sync_invite_qr();
                    if !self.access_switching
                        && let Some(mode) = self
                            .app
                            .active_invite
                            .as_ref()
                            .and_then(|inv| inv.access.as_ref())
                            .map(|a| a.mode.as_str())
                            .filter(|m| pp_protocol::types::is_valid_access_mode(m))
                    {
                        self.access_mode = mode.to_string();
                    }
                }
                if let Some(cid) = view_conv_id
                    && self.app.active_session == Some(cid)
                {
                    self.maybe_mark_seen(cid);
                    if !self.app.demo_mode {
                        self.prefetch_visible_entry_images(cid);
                        self.maybe_load_room_extensions(cid, false);
                        if self.app.inspector == InspectorTab::Design {
                            self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: cid });
                        }
                    }
                }
                if sync_notes {
                    self.sync_notes_editor();
                }
                if sync_diff {
                    self.sync_diff_state();
                }
                if let Some(slug) = sync_ext_settings {
                    self.sync_extension_setting_edits(&slug);
                }
                if let Some(slug) = ext_settings_invalidated
                    && self.app.active_modal == Some(ActiveModal::Extensions)
                {
                    self.dispatch(AppAction::LoadExtensionSettings(slug));
                }
                if let Some((ev_name, data)) = design_ext_event {
                    self.handle_design_ext_event(&ev_name, &data);
                }
                if clear_surface_pending {
                    self.surface_pending.clear();
                }
            }
            BackendEvent::ContextPageLoaded { conv_id, entries } => {
                self.find_loading_history = false;
                if !entries.is_empty() {
                    let room = self.app.rooms.entry(conv_id).or_default();
                    let existing: HashSet<u64> = room.order.iter().copied().collect();
                    let mut prepend_ids = Vec::new();
                    for entry in entries {
                        let eid = entry.id();
                        if !existing.contains(&eid) {
                            prepend_ids.push(eid);
                        }
                        let rev = room.entry_revs.entry(eid).or_insert(0);
                        *rev = rev.wrapping_add(1);
                        room.entries.insert(eid, entry);
                    }
                    if !prepend_ids.is_empty() {
                        prepend_ids.sort_unstable();
                        prepend_ids.dedup();
                        prepend_ids.extend(room.order.iter().copied());
                        room.order = prepend_ids;
                    }
                    room.entries_rev = room.entries_rev.wrapping_add(1);
                }
            }
            BackendEvent::ContextPageFailed { conv_id: _ } => {
                self.find_loading_history = false;
            }
            BackendEvent::FullEntryLoaded { conv_id, entry } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                let eid = entry.id();
                let rev = room.entry_revs.entry(eid).or_insert(0);
                *rev = rev.wrapping_add(1);
                room.entries.insert(eid, entry);
                room.entries_rev = room.entries_rev.wrapping_add(1);
            }
            BackendEvent::ExportedMarkdown {
                conv_id: _,
                markdown,
            } => {
                self.exported_markdown_preview = Some(markdown);
                self.app
                    .push_notice("info", "Exported transcript as Markdown");
            }
            BackendEvent::AttachmentUploaded {
                conv_id: _,
                local_id,
                result,
                preview_bytes,
            } => {
                let mut preview_to_decode: Option<(String, Vec<u8>)> = None;
                let mut err_notice: Option<String> = None;
                if let Some(att) = self
                    .pending_attachments
                    .iter_mut()
                    .find(|a| a.local_id == local_id)
                {
                    att.uploading = false;
                    match result {
                        Ok(uploaded) => {
                            att.size = uploaded.size;
                            if !uploaded.mime.is_empty() {
                                att.mime = uploaded.mime.clone();
                            }
                            att.uploaded = Some(uploaded);
                            att.error = None;
                            if let Some(bytes) = preview_bytes {
                                let key = format!("upload:{local_id}");
                                att.preview_key = Some(key.clone());
                                preview_to_decode = Some((key, bytes));
                            }
                        }
                        Err(err) => {
                            att.error = Some(err.clone());
                            err_notice = Some(err);
                        }
                    }
                }
                if let Some((key, bytes)) = preview_to_decode {
                    self.cache_image_bytes(key, bytes);
                }
                if let Some(err) = err_notice {
                    self.app
                        .push_notice("error", format!("Attachment upload failed: {err}"));
                }
            }
            BackendEvent::ImageBytesReady { key, bytes } => {
                self.cache_image_bytes(key, bytes);
            }
            BackendEvent::ImageFetchFailed { key } => {
                self.image_requests_inflight.remove(&key);
            }
            BackendEvent::BrowserFrame {
                conv_id,
                seq,
                width,
                height,
                jpeg,
            } => {
                let key = format!("browser:{conv_id}");
                self.cache_image_bytes(key, jpeg);
                self.browser_frame_meta.insert(conv_id, (seq, width, height));
                self.browser_frame_rev = self.browser_frame_rev.wrapping_add(1);
            }
            BackendEvent::BrowserLoadFailed { conv_id, error } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.browser = None;
                room.browser_error = Some(error);
            }
            BackendEvent::ArtifactContentLoaded { key, content } => {
                self.artifact_contents.insert(key.clone(), content.clone());
                if let Some(viewer) = &mut self.artifact_viewer {
                    let expected_ver = format!(
                        "{}:{}:{}",
                        viewer.conv_id, viewer.artifact_id, viewer.version
                    );
                    let expected_latest =
                        format!("{}:{}:latest", viewer.conv_id, viewer.artifact_id);
                    if key == expected_ver || key == expected_latest {
                        viewer.content = Some(content);
                        viewer.loading = false;
                    }
                }
            }
            BackendEvent::ArtifactContentFailed { key } => {
                if let Some(viewer) = &mut self.artifact_viewer {
                    let expected_ver = format!(
                        "{}:{}:{}",
                        viewer.conv_id, viewer.artifact_id, viewer.version
                    );
                    let expected_latest =
                        format!("{}:{}:latest", viewer.conv_id, viewer.artifact_id);
                    if key == expected_ver || key == expected_latest {
                        viewer.loading = false;
                    }
                }
            }
            BackendEvent::AgyRunsStatus {
                conv_id,
                eligible,
                runs,
                error,
            } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.agy_eligible = Some(eligible);
                room.agy_error = error;
                if eligible {
                    if room.agy_error.is_none() {
                        room.agy_runs = runs;
                    }
                } else {
                    room.agy_runs.clear();
                }
            }
            BackendEvent::AskSomeoneFailed { conv_id, error } => {
                let room = self.app.rooms.entry(conv_id).or_default();
                room.ask_someone_error = Some(error);
            }
            BackendEvent::AgyStepsLoaded {
                conv_id,
                run_id,
                steps,
            } => {
                if let Some(viewer) = &mut self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    merge_agy_steps_response(&mut viewer.steps, steps);
                }
            }
            BackendEvent::AgyDiffLoaded {
                conv_id,
                run_id,
                path,
                diff,
            } => {
                if let Some(viewer) = &self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    let formatted = format_agy_diff_value(&diff);
                    self.agy_step_diffs.insert(path, formatted);
                }
            }
            BackendEvent::AgyRawOutputLoaded {
                conv_id,
                run_id,
                output,
            } => {
                if let Some(viewer) = &mut self.agy_run_viewer
                    && viewer.conv_id == conv_id
                    && viewer.run_id == run_id
                {
                    viewer.raw_output = Some(output);
                }
            }
            BackendEvent::CleanupPlanLoaded(plan) => {
                self.cleanup_job = plan.job.clone();
                self.cleanup_plan = Some(plan);
            }
            BackendEvent::CleanupJobLoaded(job) => {
                self.cleanup_job = job.job;
            }
            BackendEvent::SwitchedToNewSession(new_id) => {
                self.select_session(new_id);
            }
            BackendEvent::DetectedServerAccess { mode, url } => {
                if pp_protocol::types::is_valid_access_mode(&mode) {
                    if !self.access_switching {
                        self.access_mode = mode.clone();
                    }
                    if self.app.server_meta.access.is_none() {
                        self.app.server_meta.access = Some(pp_protocol::types::ServerAccessInfo {
                            mode,
                            url,
                        });
                    }
                }
            }
            BackendEvent::AccessModeSwitched {
                mode,
                url: _,
                message,
            } => {
                self.access_switching = false;
                self.access_switch_error = None;
                self.access_mode = mode;
                self.save_prefs();
                self.app.push_notice("info", message);
            }
            BackendEvent::AccessModeError {
                mode: _,
                message,
                external_command,
            } => {
                self.access_switching = false;
                self.regenerate_invite_on_hello = false;
                self.access_switch_error = Some((message.clone(), external_command));
                self.app.push_notice("warning", message);
            }
            BackendEvent::DesignArtifactsLoaded { conv_id, artifacts } => {
                self.design.artifacts_loading = false;
                self.design.artifacts_error = None;
                self.design.artifacts_by_room.insert(conv_id, artifacts.clone());
                if self.app.active_session == Some(conv_id) {
                    let selected_valid = self
                        .design
                        .selected_artifact
                        .as_deref()
                        .is_some_and(|sel| artifacts.iter().any(|a| a.id == sel));
                    if !selected_valid {
                        if let Some(first) = artifacts.first() {
                            let art_id = first.id.clone();
                            let latest = first.latest_version();
                            self.design.selected_artifact = Some(art_id.clone());
                            self.design.selected_version = Some(latest);
                            self.send_command(BackendCommand::LoadDesignDetail {
                                conv_id,
                                artifact_id: art_id,
                            });
                            if self.app.inspector == InspectorTab::Design {
                                self.render_active_design_preview();
                            }
                        } else {
                            self.design.selected_artifact = None;
                            self.design.selected_version = None;
                            self.design.preview_key = None;
                            self.design.preview_loading = false;
                        }
                    } else if let Some(sel) = self.design.selected_artifact.clone() {
                        if let Some(art) = artifacts.iter().find(|a| a.id == sel) {
                            let ver_ok = self.design.selected_version.is_some_and(|v| {
                                art.versions.iter().any(|m| m.version == v)
                            });
                            if !ver_ok {
                                self.design.selected_version = Some(art.latest_version());
                            }
                        }
                        if self.design.preview_key.is_none()
                            && !self.design.preview_loading
                            && self.app.inspector == InspectorTab::Design
                        {
                            self.render_active_design_preview();
                        }
                    }
                }
            }
            BackendEvent::DesignArtifactsFailed { conv_id, error } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.artifacts_loading = false;
                    self.design.artifacts_error = Some(error);
                }
            }
            BackendEvent::DesignDetailLoaded {
                conv_id,
                artifact_id,
                detail,
            } => {
                self.design
                    .detail_by_key
                    .insert((conv_id, artifact_id), detail);
            }
            BackendEvent::DesignDetailFailed {
                conv_id: _,
                artifact_id: _,
                error: _,
            } => {}
            BackendEvent::DesignPreviewReady {
                conv_id,
                artifact_id,
                version,
                viewport,
                key,
                bytes,
            } => {
                self.cache_image_bytes(key.clone(), bytes);
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_deref() == Some(artifact_id.as_str())
                    && self.design.viewport.as_api_str() == viewport
                {
                    if version > 0 {
                        self.design.selected_version = Some(version);
                    }
                    self.design.preview_key = Some(key);
                    self.design.preview_loading = false;
                    self.design.preview_error = None;
                }
            }
            BackendEvent::DesignPreviewFailed {
                conv_id,
                artifact_id,
                viewport,
                error,
            } => {
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_deref() == Some(artifact_id.as_str())
                    && self.design.viewport.as_api_str() == viewport
                {
                    self.design.preview_loading = false;
                    self.design.preview_error = Some(error);
                }
            }
            BackendEvent::DesignExported {
                conv_id,
                artifact_id: _,
                export,
            } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.last_export = Some(export);
                }
            }
            BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id,
                new_version,
            } => {
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_deref() == Some(artifact_id.as_str())
                {
                    self.design.selected_version = Some(new_version);
                    self.render_active_design_preview();
                }
            }
            BackendEvent::DesignSystemLoaded { conv_id, response } => {
                self.design.system_loading = false;
                self.design.system_error = None;
                if self.app.active_session == Some(conv_id)
                    && let Some(sys) = response.system.as_ref()
                    && self
                        .design
                        .system_selected_mode
                        .as_deref()
                        .is_none_or(|m| !sys.modes.iter().any(|x| x == m))
                {
                    self.design.system_selected_mode = sys.modes.first().cloned();
                }
                self.design.system_by_room.insert(conv_id, response);
            }
            BackendEvent::DesignSystemFailed { conv_id, error } => {
                if self.app.active_session == Some(conv_id) {
                    self.design.system_loading = false;
                    self.design.system_error = Some(error);
                }
            }
            BackendEvent::DesignCheckLoaded {
                conv_id,
                artifact_id,
                response,
            } => {
                self.design.check_loading = false;
                self.design.check_error = None;
                self.design
                    .check_by_key
                    .insert((conv_id, artifact_id), response);
            }
            BackendEvent::DesignCheckFailed {
                conv_id,
                artifact_id,
                error,
            } => {
                if self.app.active_session == Some(conv_id)
                    && self.design.selected_artifact.as_deref() == Some(artifact_id.as_str())
                {
                    self.design.check_loading = false;
                    self.design.check_error = Some(error);
                }
            }
        }
    }

    /// Sends a deduplicated `MarkSeen` update to the server for `conv_id`.
    pub fn maybe_mark_seen(&mut self, conv_id: ConversationId) {
        self.app.mark_session_seen(conv_id);
        let session_ts = self
            .app
            .session_by_id(conv_id)
            .map(|s| {
                s.updated_at
                    .max(s.ended_at.unwrap_or(0))
                    .max(s.chat_at.unwrap_or(0))
            })
            .unwrap_or(0);
        let (entry_ts, latest_id) = self
            .app
            .rooms
            .get(&conv_id)
            .map(|r| {
                let last_id = r.order.last().copied().unwrap_or(0);
                let ts = r
                    .entries
                    .get(&last_id)
                    .and_then(|e| match e {
                        ClientEntry::User { at, .. }
                        | ClientEntry::Assistant { at, .. }
                        | ClientEntry::ToolResult { at, .. } => *at,
                        _ => None,
                    })
                    .unwrap_or(0);
                (ts, last_id)
            })
            .unwrap_or((0, 0));
        let watermark = session_ts.max(entry_ts).max(latest_id);
        if watermark == 0 {
            return;
        }
        let prev = self.last_seen_sent.get(&conv_id).copied().unwrap_or(0);
        if watermark > prev {
            self.last_seen_sent.insert(conv_id, watermark);
            self.send_command(BackendCommand::MarkSeen {
                items: vec![(conv_id, watermark)],
            });
        }
    }

    /// Sends an `AppAction` to the background worker and applies responsive optimistic updates.
    pub fn dispatch(&mut self, action: AppAction) {
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.apply_local_fallback(&action);
            return;
        }

        // Optimistic UI feedback where appropriate
        match &action {
            AppAction::Connect { url, token } => {
                self.app.server_url = url.clone();
                self.app.server_token = token.clone();
                self.app.connection = ConnectionStatus::Connecting { url: url.clone() };
            }
            AppAction::SpawnLocalServer => {
                self.app.connection = ConnectionStatus::Discovering;
                self.app.push_notice("info", "Starting local Pi Pocket server…");
            }
            AppAction::SwitchSession(id) => {
                self.save_current_draft();
                self.app.active_session = *id;
                if let Some(cid) = *id {
                    self.app.mark_session_seen(cid);
                    // Seed an instant placeholder room from session metadata so switching
                    // between sessions never flashes Home while SSE `view` is in flight.
                    if !self.app.rooms.contains_key(&cid)
                        && let Some(meta) = self.app.session_by_id(cid).cloned()
                    {
                        let mut placeholder = RoomState::default();
                        placeholder.header.id = cid;
                        placeholder.header.title = meta.display_title().to_string();
                        placeholder.header.cwd = meta.cwd.clone();
                        placeholder.header.worktree = meta.worktree.clone();
                        placeholder.agent.cwd = meta.cwd;
                        placeholder.agent.model_name = meta.model;
                        self.app.rooms.insert(cid, placeholder);
                    }
                }
                self.load_current_draft();
                self.sync_notes_editor();
                self.sync_diff_state();
            }
            AppAction::RespondApproval { approval_id, allow } => {
                for room in self.app.rooms.values_mut() {
                    room.approvals.retain(|a| a.id != *approval_id);
                }
                for sess in &mut self.app.sessions {
                    if sess.approval.as_ref().is_some_and(|a| a.id == *approval_id) {
                        sess.approval = None;
                        sess.waiting = false;
                    }
                }
                self.app.push_notice(
                    "info",
                    if *allow { "Approval allowed" } else { "Approval denied" },
                );
            }
            _ => {}
        }

        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(BackendCommand::App(action));
        }
    }

    fn apply_local_fallback(&mut self, action: &AppAction) {
        match action {
            AppAction::SwitchSession(id) => {
                self.save_current_draft();
                self.app.active_session = *id;
                if let Some(cid) = *id {
                    self.app.mark_session_seen(cid);
                    // Seed an instant placeholder room from session metadata so switching
                    // between sessions never flashes Home while SSE `view` is in flight.
                    if !self.app.rooms.contains_key(&cid)
                        && let Some(meta) = self.app.session_by_id(cid).cloned()
                    {
                        let mut placeholder = RoomState::default();
                        placeholder.header.id = cid;
                        placeholder.header.title = meta.display_title().to_string();
                        placeholder.header.cwd = meta.cwd.clone();
                        placeholder.header.worktree = meta.worktree.clone();
                        placeholder.agent.cwd = meta.cwd;
                        placeholder.agent.model_name = meta.model;
                        self.app.rooms.insert(cid, placeholder);
                    }
                }
                self.load_current_draft();
                self.sync_notes_editor();
                self.sync_diff_state();
            }
            AppAction::Submit { id, text, .. } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    let next_id = room.order.iter().copied().max().unwrap_or(100) + 1;
                    room.entries.insert(
                        next_id,
                        ClientEntry::User {
                            id: next_id,
                            text: text.clone(),
                            images: 0,
                            from: Some(self.app.user.name.clone()),
                            files: None,
                            at: Some(1_765_970_000_000),
                        },
                    );
                    room.order.push(next_id);
                    room.live.busy = true;
                    room.live_blocks = vec![ClientBlock::Text {
                        text: format!(
                            "*(Demo mode)* Received your prompt: **{}**\n\nConnect to a running Pi Pocket server via **Server** in the rail to stream live Pi Durable responses.",
                            text.lines().next().unwrap_or(text)
                        ),
                    }];
                }
            }
            AppAction::Abort(id) => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    room.live.busy = false;
                    room.live.generation = None;
                    room.live_blocks.clear();
                }
                self.app.push_notice("info", "Stopped active run");
            }
            AppAction::RespondApproval { approval_id, allow } => {
                for room in self.app.rooms.values_mut() {
                    room.approvals.retain(|a| a.id != *approval_id);
                }
                for sess in &mut self.app.sessions {
                    if sess.approval.as_ref().is_some_and(|a| a.id == *approval_id) {
                        sess.approval = None;
                        sess.waiting = false;
                    }
                }
                self.app.push_notice(
                    "info",
                    if *allow { "Approved command" } else { "Denied command" },
                );
            }
            AppAction::SetPlan { id, on } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    room.plan = Some(pp_protocol::types::PlanState {
                        on: *on,
                        by: Some(self.app.user.name.clone()),
                        at: None,
                    });
                }
            }
            AppAction::ApprovePlan(id) => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    room.plan = None;
                }
                self.app.push_notice("info", "Plan approved");
            }
            AppAction::Configure {
                id,
                model,
                thinking_level,
                cwd,
            } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    if let Some(m) = model {
                        room.agent.model = Some(m.clone());
                        if let Some(ms) = self
                            .app
                            .models
                            .iter()
                            .find(|x| x.provider == m.provider && x.id == m.model_id)
                        {
                            room.agent.model_name = Some(ms.name.clone());
                            room.agent.context_window = Some(ms.context_window);
                        }
                    }
                    if let Some(tl) = thinking_level {
                        room.agent.thinking_level = tl.clone();
                    }
                    if let Some(dir) = cwd {
                        room.agent.cwd = dir.clone();
                        room.header.cwd = dir.clone();
                    }
                }
            }
            AppAction::SendChat { id, text, .. } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    room.chat.push(pp_protocol::types::ChatMessage {
                        id: format!("local-{}", room.chat.len() + 1),
                        user_id: self.app.user.id.clone(),
                        name: if self.app.user.name.is_empty() {
                            "You".into()
                        } else {
                            self.app.user.name.clone()
                        },
                        text: text.clone(),
                        at: 1_765_970_000_000,
                        kind: None,
                        mentions: None,
                        quote: None,
                    });
                }
            }
            AppAction::TogglePin { id, entry_id } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    if let Some(pos) = room.pins.iter().position(|p| p.entry_id == Some(*entry_id)) {
                        room.pins.remove(pos);
                    } else {
                        room.pins.push(pp_protocol::types::PinItem {
                            entry_id: Some(*entry_id),
                            chat_id: None,
                            by: Some(self.app.user.name.clone()),
                            at: None,
                        });
                    }
                }
            }
            AppAction::ToggleReaction { id, entry_id, emoji } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    let key = entry_id.to_string();
                    let by_emoji = room.reactions.entry(key).or_default();
                    let users = by_emoji.entry(emoji.clone()).or_default();
                    let uid = self.app.user.id.clone();
                    if let Some(p) = users.iter().position(|u| u == &uid) {
                        users.remove(p);
                    } else {
                        users.push(uid);
                    }
                }
            }
            AppAction::SaveNotes { id, text, rev } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    room.notes = Some(pp_protocol::types::NotesEvent {
                        conversation_id: *id,
                        text: text.clone(),
                        rev: rev + 1,
                        by: Some(self.app.user.name.clone()),
                        at: None,
                    });
                }
                self.app.push_notice("info", "Notes saved");
            }
            AppAction::CreateSession { cwd, title, .. } => {
                let next_id = self.app.sessions.iter().map(|s| s.id).max().unwrap_or(0) + 1;
                let item = pp_protocol::types::SessionListItem {
                    id: next_id,
                    title: title.clone().or_else(|| Some("New session".into())),
                    cwd: cwd.clone(),
                    updated_at: 1_765_970_000_000,
                    ..Default::default()
                };
                let mut room = RoomState::default();
                room.header.id = next_id;
                room.header.title = item.display_title().to_string();
                room.header.cwd = cwd.clone();
                room.agent.cwd = cwd.clone();
                self.app.sessions.insert(0, item);
                self.app.rooms.insert(next_id, room);
                self.app.active_session = Some(next_id);
                self.app.active_modal = None;
            }
            AppAction::Connect { url, token } => {
                self.app.server_url = url.clone();
                self.app.server_token = token.clone();
                self.app.push_notice("warning", "Network worker inactive in demo mode");
            }
            _ => {}
        }
    }

    /// Alias for [`Self::select_session`].
    pub fn switch_to_session(&mut self, id: ConversationId) {
        self.select_session(id);
    }

    /// Keyed wake handle for auto-dismissing the active floating toast notice.
    const NOTICE_WAKE_KEY: WakeKey = WakeKey::new(0x4E4F_5449_4345);

    /// Records archived session IDs and pushes an auto-expiring `"Undo"` toast (7.0s TTL).
    pub fn record_undo_archive(&mut self, ids: Vec<ConversationId>) {
        if ids.is_empty() {
            return;
        }
        let count = ids.len();
        self.undo_archive_ids = ids;
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        self.app.push_action_notice("info", msg, "Undo");
    }

    /// Pauses or resumes the active notice countdown when hovered/unhovered, matching
    /// `holdNotice` in `pi-pocket/web/notices.js:49-67`.
    pub fn set_notice_hovered(&mut self, id: u64, hovered: bool, tx: &mut Tx) {
        if hovered {
            self.notice_hovered_id = Some(id);
            if self.notice_active_id == Some(id)
                && let Some(deadline) = self.notice_active_deadline.take()
                && let Some(n) = self.app.notices.iter_mut().find(|n| n.id == id)
            {
                n.remaining_secs = (deadline - self.now_secs).max(0.0);
            }
            tx.cancel_wake(Self::NOTICE_WAKE_KEY);
        } else if self.notice_hovered_id == Some(id) {
            self.notice_hovered_id = None;
            if let Some(n) = self.app.notices.iter_mut().find(|n| n.id == id) {
                n.remaining_secs = n.remaining_secs.max(pp_state::NOTICE_RESUME_MIN_SECS);
                let deadline = self.now_secs + n.remaining_secs;
                self.notice_active_id = Some(id);
                self.notice_active_deadline = Some(deadline);
                tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
            }
        }
    }

    /// Dismisses a single notice by ID and cleans up any associated Undo or timer state.
    pub fn dismiss_notice_by_id(&mut self, id: u64) {
        let was_undo = self
            .app
            .notices
            .iter()
            .find(|n| n.id == id)
            .is_some_and(|n| n.label.as_deref() == Some("Undo"));
        self.app.dismiss_notice(id);
        if was_undo {
            self.undo_archive_ids.clear();
        }
        if self.notice_hovered_id == Some(id) {
            self.notice_hovered_id = None;
        }
        if self.notice_active_id == Some(id) {
            self.notice_active_id = None;
            self.notice_active_deadline = None;
        }
    }

    /// Clears all active notices and associated Undo/timer state.
    pub fn clear_all_notices(&mut self) {
        self.app.notices.clear();
        self.undo_archive_ids.clear();
        self.notice_hovered_id = None;
        self.notice_active_id = None;
        self.notice_active_deadline = None;
    }

    /// Advances the front notice countdown on logical clock `now` and schedules the exact
    /// expiration wake via `tx.wake_at_key`. Returns `true` if any notice expired.
    pub fn tick_notices(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;

        for n in &mut self.app.notices {
            if n.created_at.is_none() {
                n.created_at = Some(now);
            }
        }

        // Clear stale hover/active IDs if the notice was evicted or dismissed externally
        if let Some(hid) = self.notice_hovered_id
            && !self.app.notices.iter().any(|n| n.id == hid)
        {
            self.notice_hovered_id = None;
        }
        if let Some(aid) = self.notice_active_id
            && !self.app.notices.iter().any(|n| n.id == aid)
        {
            self.notice_active_id = None;
            self.notice_active_deadline = None;
        }

        loop {
            let Some(front_id) = self.app.front_notice(self.notice_hovered_id).map(|n| n.id) else {
                self.notice_active_id = None;
                self.notice_active_deadline = None;
                tx.cancel_wake(Self::NOTICE_WAKE_KEY);
                return changed;
            };

            if self.notice_hovered_id == Some(front_id) {
                if self.notice_active_id == Some(front_id)
                    && let Some(deadline) = self.notice_active_deadline.take()
                    && let Some(n) = self.app.notices.iter_mut().find(|n| n.id == front_id)
                {
                    n.remaining_secs = (deadline - now).max(0.0);
                }
                tx.cancel_wake(Self::NOTICE_WAKE_KEY);
                return changed;
            }

            if self.notice_active_id == Some(front_id)
                && let Some(deadline) = self.notice_active_deadline
            {
                if now >= deadline - 1e-4 {
                    self.dismiss_notice_by_id(front_id);
                    changed = true;
                    continue;
                }
                if let Some(n) = self.app.notices.iter_mut().find(|n| n.id == front_id) {
                    n.remaining_secs = (deadline - now).max(0.0);
                }
                tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
                return changed;
            }

            // Pause any previously active notice that got preempted (e.g. by an Undo notice)
            if let Some(prev_id) = self.notice_active_id
                && prev_id != front_id
                && let Some(prev_dl) = self.notice_active_deadline.take()
                && let Some(prev) = self.app.notices.iter_mut().find(|n| n.id == prev_id)
            {
                prev.remaining_secs = (prev_dl - now).max(pp_state::NOTICE_RESUME_MIN_SECS);
            }

            let remaining = self
                .app
                .notices
                .iter()
                .find(|n| n.id == front_id)
                .map_or(pp_state::NOTICE_INFO_TTL_SECS, |n| n.remaining_secs);
            let deadline = now + remaining;
            self.notice_active_id = Some(front_id);
            self.notice_active_deadline = Some(deadline);
            tx.wake_at_key(Self::NOTICE_WAKE_KEY, deadline);
            return changed;
        }
    }

    pub fn select_session(&mut self, id: ConversationId) {
        let prev_session = self.app.active_session;
        if self.workspace_board.is_some() {
            self.close_workspace_board();
        }
        self.transcript_limit = 36;
        self.dispatch(AppAction::SwitchSession(Some(id)));
        self.maybe_mark_seen(id);
        // Automatically fetch metadata for the newly selected room when connected
        if self.cmd_tx.is_some() && !self.app.demo_mode {
            self.send_command(BackendCommand::App(AppAction::LoadChanges(id)));
            self.send_command(BackendCommand::App(AppAction::LoadFiles(id)));
            self.send_command(BackendCommand::App(AppAction::LoadPrompts(id)));
            self.maybe_load_room_extensions(id, true);
            if self.app.inspector == InspectorTab::Browser && prev_session != Some(id) {
                self.send_command(BackendCommand::App(AppAction::LoadBrowser(id)));
                self.send_command(BackendCommand::StartBrowserFrames { conv_id: id });
            }
            if self.app.inspector == InspectorTab::Design && prev_session != Some(id) {
                self.design.selected_artifact = None;
                self.design.selected_version = None;
                self.design.preview_key = None;
                self.design.preview_loading = false;
                self.design.preview_error = None;
                self.design.artifacts_loading = true;
                self.design.system_loading = true;
                self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: id });
                self.send_command(BackendCommand::LoadDesignSystem { conv_id: id });
            }
            self.prefetch_visible_entry_images(id);
        }
    }

    /// Returns `true` when `conv_id` is an ordinary session eligible for session-only
    /// extension routes (`ask-someone`, `antigravity`).
    ///
    /// Subagents, PiP boards, and bare conversations are excluded from the server's
    /// session catalogue and return HTTP 404 on those routes.
    pub fn is_ordinary_session(&self, conv_id: ConversationId) -> bool {
        if let Some(room) = self.app.rooms.get(&conv_id)
            && (room.header.kind == "subagent"
                || room.header.kind == "conversation"
                || room.header.parent.is_some()
                || room.header.pip == Some(true))
        {
            return false;
        }
        if self
            .app
            .subagents_board
            .iter()
            .any(|e| e.conversation_id == conv_id || e.id == conv_id)
        {
            return false;
        }
        if self
            .app
            .rooms
            .values()
            .any(|r| r.subagents.iter().any(|sub| sub.conversation_id == conv_id))
        {
            return false;
        }
        if !self.app.sessions.is_empty() {
            return self.app.sessions.iter().any(|s| s.id == conv_id);
        }
        true
    }

    /// Loads Antigravity runs and Ask-Someone questions for `conv_id` when those extensions are active.
    pub fn maybe_load_room_extensions(&mut self, conv_id: ConversationId, force: bool) {
        if self.cmd_tx.is_none() || self.app.demo_mode {
            return;
        }
        if !self.is_ordinary_session(conv_id) {
            return;
        }
        let has_agy = has_extension_named(&self.app.server_meta.extensions, "antigravity");
        let has_ask_someone = has_extension_named(&self.app.server_meta.extensions, "ask-someone");
        if has_agy && (force || !self.agy_runs_requested.contains(&conv_id)) {
            self.agy_runs_requested.insert(conv_id);
            self.send_command(BackendCommand::LoadAgyRuns { conv_id });
        }
        if has_ask_someone && (force || !self.ask_someone_requested.contains(&conv_id)) {
            self.ask_someone_requested.insert(conv_id);
            self.send_command(BackendCommand::LoadAskSomeone { conv_id });
        }
    }

    /// Opens a child subagent session, auto-unhiding it if hidden and dismissing unresolved failures.
    pub fn open_subagent(&mut self, subagent_conv_id: ConversationId) {
        let mut is_hidden = false;
        let mut dismiss_at: Option<u64> = None;

        if let Some(entry) = self
            .app
            .subagents_board
            .iter()
            .find(|e| e.conversation_id == subagent_conv_id || e.id == subagent_conv_id)
        {
            if entry.hidden {
                is_hidden = true;
            }
            if entry.is_unresolved_failure() {
                dismiss_at = Some(entry.answered_at.or(entry.asked_at).unwrap_or(0));
            }
        } else if let Some(room) = self.app.active_room()
            && let Some(sub) = room
                .subagents
                .iter()
                .find(|s| s.conversation_id == subagent_conv_id)
        {
            if sub.hidden {
                is_hidden = true;
            }
            if sub.failed && !sub.dealt {
                dismiss_at = Some(sub.answered_at.or(sub.asked_at).unwrap_or(0));
            }
        }

        if is_hidden {
            self.send_command(BackendCommand::SetSubagentHidden {
                conv_id: subagent_conv_id,
                hidden: false,
                at: None,
            });
        }
        if let Some(at) = dismiss_at {
            self.send_command(BackendCommand::DismissSubagent {
                conv_id: subagent_conv_id,
                at,
            });
        }
        self.select_session(subagent_conv_id);
    }

    /// Opens a full-pane workspace board (`Subagents`, `Running`, or `Family`) and kicks off live loaders.
    pub fn open_workspace_board(&mut self, board: WorkspaceBoard) {
        let was_subagents = matches!(self.workspace_board, Some(WorkspaceBoard::Subagents));
        let now_subagents = matches!(board, WorkspaceBoard::Subagents);
        if was_subagents && !now_subagents {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        match &board {
            WorkspaceBoard::Subagents => {
                self.workspace_board = Some(board);
                self.send_command(BackendCommand::LoadSubagentsBoard);
                self.send_command(BackendCommand::SubscribeSubagents { on: true });
            }
            WorkspaceBoard::Running => {
                self.workspace_board = Some(board);
                self.send_command(BackendCommand::LoadRunningBoard);
            }
            WorkspaceBoard::Family { .. } => {
                self.workspace_board = Some(board);
            }
        }
    }

    /// Closes any open workspace board and unsubscribes live subagent updates if needed.
    pub fn close_workspace_board(&mut self) {
        if matches!(self.workspace_board, Some(WorkspaceBoard::Subagents)) {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        self.workspace_board = None;
    }

    /// Opens a rich desktop overlay (mapping `ModelPicker`/`Shortcuts` cleanly onto existing modals).
    pub fn open_overlay(&mut self, ov: Overlay) {
        let was_agy = matches!(self.overlay, Some(Overlay::AgyRunView));
        let now_agy = matches!(ov, Overlay::AgyRunView);
        if was_agy && !now_agy {
            self.agy_stop_armed = false;
            self.send_command(BackendCommand::StopAgyPolling);
        }
        match ov {
            Overlay::ModelPicker => {
                self.overlay = None;
                self.app.active_modal = Some(ActiveModal::ModelPicker);
            }
            Overlay::Shortcuts => {
                self.overlay = None;
                self.app.active_modal = Some(ActiveModal::Shortcuts);
            }
            other => {
                self.app.active_modal = None;
                self.overlay = Some(other);
            }
        }
        if now_agy {
            self.agy_stop_armed = false;
            self.agy_expand_all = false;
            self.agy_expanded_steps.clear();
            self.agy_step_diffs.clear();
            if let Some(viewer) = self.agy_run_viewer.as_ref() {
                let conv_id = viewer.conv_id;
                let run_id = viewer.run_id.clone();
                self.send_command(BackendCommand::StartAgyPolling { conv_id, run_id });
            }
        }
    }

    /// Opens in-transcript Find and fires `LoadEarlierContext` if earlier entries can be loaded.
    pub fn open_find(&mut self, initial_query: &str) {
        let Some(id) = self.app.active_session else {
            return;
        };
        if !initial_query.is_empty() {
            self.find_query = initial_query.to_string();
        }
        self.find_selected_idx = 0;
        self.open_overlay(Overlay::Find);
        if let Some(room) = self.app.rooms.get(&id)
            && let Some(&first_id) = room.order.first()
            && first_id > 1
            && !self.find_loading_history
        {
            self.find_loading_history = true;
            self.send_command(BackendCommand::LoadEarlierContext {
                id,
                before: first_id,
                from: Some(200),
            });
        }
    }

    pub fn open_inspector(&mut self, tab: InspectorTab) {
        let was_browser = self.app.inspector == InspectorTab::Browser;
        let was_subagents = self.app.inspector == InspectorTab::Subagents;
        let was_pip = self.app.inspector == InspectorTab::Pip;
        self.app.toggle_inspector(tab);
        let now = self.app.inspector;

        if was_browser && now != InspectorTab::Browser {
            self.send_command(BackendCommand::StopBrowserFrames);
        }
        if was_subagents && now != InspectorTab::Subagents {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        if was_pip && now != InspectorTab::Pip {
            self.dispatch(AppAction::TogglePip(false));
        }

        if now == InspectorTab::None {
            return;
        }
        match now {
            InspectorTab::Subagents => {
                self.send_command(BackendCommand::LoadSubagentsBoard);
                self.send_command(BackendCommand::SubscribeSubagents { on: true });
            }
            InspectorTab::Running => {
                self.send_command(BackendCommand::LoadRunningBoard);
            }
            InspectorTab::Pip => {
                self.dispatch(AppAction::TogglePip(true));
            }
            InspectorTab::Browser => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadBrowser(id));
                    self.send_command(BackendCommand::StartBrowserFrames { conv_id: id });
                }
            }
            InspectorTab::Files => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadFiles(id));
                }
            }
            InspectorTab::Changes => {
                if let Some(id) = self.app.active_session {
                    self.dispatch(AppAction::LoadChanges(id));
                    self.sync_diff_state();
                }
            }
            InspectorTab::People => self.sync_notes_editor(),
            InspectorTab::Peeks => {
                let ids: Vec<ConversationId> = self
                    .app
                    .sessions
                    .iter()
                    .filter(|s| !s.is_archived() && Some(s.id) != self.app.active_session)
                    .take(12)
                    .map(|s| s.id)
                    .collect();
                self.dispatch(AppAction::SubscribePeeks(ids));
            }
            InspectorTab::Design => {
                self.open_design_studio(self.design.selected_artifact.clone());
            }
            InspectorTab::None => {}
        }
    }

    /// Returns HTML design artifacts for `conv_id`, merging the server's Design API list
    /// with any HTML artifacts already present in `room.artifacts`.
    pub fn design_artifacts_for(&self, conv_id: ConversationId) -> Vec<DesignArtifactSummary> {
        let server_list = self.design.artifacts_by_room.get(&conv_id);
        let mut by_id: HashMap<String, DesignArtifactSummary> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        if let Some(list) = server_list {
            for item in list {
                order.push(item.id.clone());
                by_id.insert(item.id.clone(), item.clone());
            }
        }

        if let Some(room) = self.app.rooms.get(&conv_id) {
            for art in &room.artifacts {
                if !art.r#type.eq_ignore_ascii_case("html") {
                    continue;
                }
                if !by_id.contains_key(&art.id) {
                    let count = art.versions.max(1);
                    let versions = (1..=count)
                        .map(|v| DesignVersionMeta {
                            version: v,
                            size: art.size,
                            created_at: art.updated_at,
                            restored_from: None,
                        })
                        .collect();
                    order.push(art.id.clone());
                    by_id.insert(
                        art.id.clone(),
                        DesignArtifactSummary {
                            id: art.id.clone(),
                            title: if art.title.is_empty() {
                                art.id.clone()
                            } else {
                                art.title.clone()
                            },
                            group: art.group.clone(),
                            kind: art
                                .kind
                                .clone()
                                .filter(|k| !k.is_empty())
                                .unwrap_or_else(|| "page".to_string()),
                            versions,
                        },
                    );
                }
            }
        }

        order
            .into_iter()
            .filter_map(|id| by_id.remove(&id))
            .collect()
    }

    /// Opens the native Design Studio (`InspectorTab::Design`), widens the inspector pane
    /// for comfortable canvas viewing, and loads artifacts, design system, detail, and preview.
    pub fn open_design_studio(&mut self, artifact_id: Option<String>) {
        let was_browser = self.app.inspector == InspectorTab::Browser;
        let was_subagents = self.app.inspector == InspectorTab::Subagents;
        let was_pip = self.app.inspector == InspectorTab::Pip;

        if was_browser {
            self.send_command(BackendCommand::StopBrowserFrames);
        }
        if was_subagents {
            self.send_command(BackendCommand::SubscribeSubagents { on: false });
        }
        if was_pip {
            self.dispatch(AppAction::TogglePip(false));
        }

        self.app.inspector = InspectorTab::Design;
        if self.inspector_pane.width() < 620.0 {
            self.inspector_pane.set_width(640.0_f32.clamp(620.0, 960.0));
        }

        let clean_arg = artifact_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(arg) = clean_arg {
            if arg.eq_ignore_ascii_case("system") {
                self.design.tab = DesignTab::System;
            } else {
                self.design.tab = DesignTab::Canvas;
                self.design.selected_artifact = Some(arg);
                self.design.selected_version = None;
            }
        }

        let Some(conv_id) = self.app.active_session else {
            return;
        };

        self.design.artifacts_loading = true;
        self.design.artifacts_error = None;
        self.design.system_loading = true;
        self.design.system_error = None;
        self.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
        self.send_command(BackendCommand::LoadDesignSystem { conv_id });

        let available = self.design_artifacts_for(conv_id);
        let chosen = self
            .design
            .selected_artifact
            .clone()
            .or_else(|| available.first().map(|a| a.id.clone()));

        if let Some(art_id) = chosen {
            let ver = self.design.selected_version.or_else(|| {
                available
                    .iter()
                    .find(|a| a.id == art_id)
                    .map(DesignArtifactSummary::latest_version)
            });
            self.design.selected_artifact = Some(art_id.clone());
            self.design.selected_version = ver;
            self.send_command(BackendCommand::LoadDesignDetail {
                conv_id,
                artifact_id: art_id,
            });
            self.render_active_design_preview();
        }
    }

    /// Selects a specific design artifact/version in Design Studio and fetches its detail & preview.
    pub fn select_design_artifact(&mut self, artifact_id: String, version: Option<u32>) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let resolved_ver = version.or_else(|| {
            self.design_artifacts_for(conv_id)
                .into_iter()
                .find(|a| a.id == artifact_id)
                .map(|a| a.latest_version())
        });
        self.design.selected_artifact = Some(artifact_id.clone());
        self.design.selected_version = resolved_ver;
        self.design.preview_error = None;
        self.send_command(BackendCommand::LoadDesignDetail {
            conv_id,
            artifact_id,
        });
        self.render_active_design_preview();
    }

    /// Requests a crisp Chromium PNG preview for the currently selected design artifact/version/viewport.
    pub fn render_active_design_preview(&mut self) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let Some(artifact_id) = self.design.selected_artifact.clone() else {
            return;
        };
        let version = self.design.selected_version;
        let viewport = self.design.viewport.as_api_str().to_string();
        let ver_num = version.unwrap_or(0);
        let cache_key = format!("design:{conv_id}:{artifact_id}:{ver_num}:{viewport}");
        if self.decoded_images.contains_key(&cache_key) {
            self.design.preview_key = Some(cache_key);
            self.design.preview_loading = false;
            self.design.preview_error = None;
            return;
        }
        self.design.preview_loading = true;
        self.design.preview_error = None;
        self.send_command(BackendCommand::RenderDesignPreview {
            conv_id,
            artifact_id,
            version,
            viewport,
        });
    }

    /// Runs the server-side Design Check / Lint pass on the active design artifact.
    pub fn run_active_design_check(&mut self) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let Some(artifact_id) = self.design.selected_artifact.clone() else {
            return;
        };
        self.design.check_loading = true;
        self.design.check_error = None;
        self.send_command(BackendCommand::RunDesignCheck {
            conv_id,
            artifact_id,
            version: self.design.selected_version,
            viewport: self.design.viewport.as_api_str().to_string(),
            color_scheme: self.design.backdrop.color_scheme_arg().map(str::to_string),
        });
    }

    /// Places a generated prompt or feedback message into the session composer for review before sending.
    pub fn insert_into_composer(&mut self, msg: String) {
        let existing = self.composer_edit.text.trim();
        let next = if existing.is_empty() {
            msg
        } else {
            format!("{existing}\n\n{msg}")
        };
        self.composer_edit.replace_text(&next);
        self.app.set_active_draft(next);
        self.save_prefs();
    }

    /// Handles SSE `ext` events emitted by `pocket-design` (`comments`, `system`, `open`).
    fn handle_design_ext_event(&mut self, event: &str, data: &serde_json::Value) {
        let conv_id = data
            .get("conversation")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));

        match event {
            "open" => {
                if let Some(cid) = conv_id
                    && self.app.active_session != Some(cid)
                {
                    self.select_session(cid);
                }
                let artifact = data
                    .get("artifact")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                self.open_design_studio(artifact);
            }
            "comments" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                {
                    if let Some(art) = data
                        .get("artifact")
                        .and_then(serde_json::Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.send_command(BackendCommand::LoadDesignDetail {
                            conv_id: cid,
                            artifact_id: art.to_string(),
                        });
                    }
                    self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: cid });
                }
            }
            "system" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                {
                    self.send_command(BackendCommand::LoadDesignSystem { conv_id: cid });
                }
            }
            _ => {}
        }
    }

    pub fn toggle_split_pane(&mut self) {
        if self.app.split_session.is_some() {
            self.app.split_session = None;
            return;
        }
        // Pick the best secondary session (first non-active, non-archived session)
        let candidate = self
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .find(|s| Some(s.id) != self.app.active_session)
            .map(|s| s.id);
        if let Some(cid) = candidate {
            self.app.split_session = Some(cid);
        } else {
            self.app
                .push_notice("info", "Open another session to use split view");
        }
    }

    pub fn save_current_draft(&mut self) {
        self.app.set_active_draft(self.composer_edit.text.clone());
        self.save_prefs();
    }

    pub fn load_current_draft(&mut self) {
        let draft = self.app.active_draft().to_string();
        self.composer_edit.replace_text(&draft);
    }

    pub fn sync_notes_editor(&mut self) {
        if let Some(text) = self
            .app
            .active_room()
            .and_then(|r| r.notes.as_ref())
            .map(|n| n.text.clone())
            && self.notes_edit.text != text
        {
            self.notes_edit.replace_text(&text);
        }
    }

    pub fn sync_extension_setting_edits(&mut self, slug: &str) {
        if let Some(schema) = self.app.extension_settings.get(slug).cloned() {
            for field in &schema.fields {
                let edit_key = format!("{slug}:{}", field.name);
                let val_str = if field.secret.unwrap_or(false) {
                    String::new()
                } else {
                    match schema.values.get(&field.name) {
                        Some(serde_json::Value::String(s)) => s.clone(),
                        Some(serde_json::Value::Number(n)) => n.to_string(),
                        _ => String::new(),
                    }
                };
                self.ext_setting_edits
                    .insert(edit_key, TextEdit::new(&val_str));
            }
            self.ext_setting_drafts.remove(slug);
        }
    }

    pub fn sync_auto_compact_edit(&mut self) {
        let model_key = self
            .app
            .active_room()
            .and_then(|r| r.agent.model.as_ref())
            .map(|m| format!("{}/{}", m.provider, m.model_id));
        let existing = model_key
            .as_deref()
            .and_then(|k| self.app.server_meta.model_auto_compact_at.get(k))
            .copied();
        let text = existing.map(pp_state::format_token_count).unwrap_or_default();
        self.auto_compact_edit.replace_text(&text);
    }

    pub fn sync_diff_state(&mut self) {
        let Some(id) = self.app.active_session else {
            return;
        };
        let Some(room) = self.app.rooms.get(&id) else {
            return;
        };
        let path = room.selected_diff_path.clone().unwrap_or_default();
        let patch = room.selected_diff_patch.as_deref().unwrap_or("");
        let key = (id, path, patch.len(), self.app.diff_split);
        if self.diff_cache_key.as_ref() == Some(&key) {
            return;
        }
        let files = parse_unified_diff(patch);
        let mut ds = DiffState::new(files);
        ds.set_mode(if self.app.diff_split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        });
        self.diff_state = ds;
        self.diff_cache_key = Some(key);
    }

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

    /// Executes a composer slash command (e.g. `"/plan on"`, `"/find foo"`, `"/updates"`).
    /// Returns `true` if handled locally or dispatched as a command.
    pub fn execute_slash_command(&mut self, raw: &str) -> bool {
        let Some(rest) = raw.trim().strip_prefix('/') else {
            return false;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        let active_id = self.app.active_session;

        match cmd.as_str() {
            "model" => {
                if let (Some(id), Some((provider, model_id))) = (active_id, arg.split_once('/'))
                    && !provider.is_empty()
                    && !model_id.is_empty()
                {
                    self.dispatch(AppAction::Configure {
                        id,
                        model: Some(ModelRef {
                            provider: provider.to_string(),
                            model_id: model_id.to_string(),
                        }),
                        thinking_level: None,
                        cwd: None,
                    });
                } else {
                    self.run_named_action("model-picker");
                }
                true
            }
            "think" | "thinking" => {
                if let Some(id) = active_id
                    && !arg.is_empty()
                {
                    self.dispatch(AppAction::Configure {
                        id,
                        model: None,
                        thinking_level: Some(arg.to_string()),
                        cwd: None,
                    });
                } else {
                    self.run_named_action("toggle-thinking");
                }
                true
            }
            "plan" => {
                if let Some(id) = active_id {
                    if arg.eq_ignore_ascii_case("on") {
                        self.dispatch(AppAction::SetPlan { id, on: true });
                    } else if arg.eq_ignore_ascii_case("off") {
                        self.dispatch(AppAction::SetPlan { id, on: false });
                    } else {
                        self.run_named_action("toggle-plan");
                    }
                }
                true
            }
            "approve" => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::ApprovePlan(id));
                }
                true
            }
            "shell" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::RunShell {
                            id,
                            command: arg.to_string(),
                            context: true,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /shell <command>");
                    }
                }
                true
            }
            "goal" => {
                if let Some(id) = active_id {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("goal"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else if !arg.is_empty() {
                        self.dispatch(AppAction::Submit {
                            id,
                            text: format!("/goal {arg}"),
                            mode: self.app.send_mode,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /goal <test-command>");
                    }
                }
                true
            }
            "watch" => {
                if let Some(id) = active_id {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("watch"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else if !arg.is_empty() {
                        self.dispatch(AppAction::Submit {
                            id,
                            text: format!("/watch {arg}"),
                            mode: self.app.send_mode,
                        });
                    } else {
                        self.app.push_notice("info", "Usage: /watch <pr-number>");
                    }
                }
                true
            }
            "turns" => {
                if let Some(id) = active_id {
                    let act = if arg.is_empty() { "take" } else { arg };
                    self.dispatch(AppAction::TurnsAction {
                        id,
                        action: act.to_string(),
                    });
                }
                true
            }
            "abort" | "stop" => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::Abort(id));
                }
                true
            }
            "compact" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::CompactWithInstructions {
                            id,
                            instructions: Some(arg.to_string()),
                        });
                    } else {
                        self.dispatch(AppAction::Compact(id));
                    }
                }
                true
            }
            "reset" => {
                if let Some(id) = active_id {
                    if !arg.is_empty() {
                        self.dispatch(AppAction::ResetWithNote {
                            id,
                            note: Some(arg.to_string()),
                        });
                    } else {
                        self.dispatch(AppAction::Reset(id));
                    }
                }
                true
            }
            "fork" => {
                if let Some(id) = active_id {
                    let worktree = arg.contains("--worktree") || arg.eq_ignore_ascii_case("worktree");
                    self.send_command(BackendCommand::ForkSession {
                        id,
                        entry_id: None,
                        worktree,
                    });
                }
                true
            }
            "rename" if !arg.is_empty() => {
                if let Some(id) = active_id {
                    self.dispatch(AppAction::UpdateSession {
                        id,
                        title: Some(arg.to_string()),
                        archived: None,
                    });
                }
                true
            }
            "archive" => {
                if let Some(id) = active_id {
                    let currently_archived = self
                        .app
                        .session_by_id(id)
                        .is_some_and(pp_protocol::types::SessionListItem::is_archived);
                    if !currently_archived {
                        self.record_undo_archive(vec![id]);
                    }
                    self.dispatch(AppAction::UpdateSession {
                        id,
                        title: None,
                        archived: Some(!currently_archived),
                    });
                }
                true
            }
            "find" => {
                self.open_find(arg);
                true
            }
            "export" => {
                if let Some(id) = active_id {
                    self.send_command(BackendCommand::ExportMarkdown { id });
                }
                true
            }
            "invite" => {
                if !arg.is_empty() {
                    self.invite_role = arg.to_string();
                }
                self.open_overlay(Overlay::Invite);
                true
            }
            "people" => {
                self.open_overlay(Overlay::People);
                self.send_command(BackendCommand::ListUsers);
                true
            }
            "subagents" => {
                self.open_workspace_board(WorkspaceBoard::Subagents);
                true
            }
            "running" => {
                self.open_workspace_board(WorkspaceBoard::Running);
                true
            }
            "tags" => {
                if !arg.is_empty() {
                    if let Some(pos) = self.app.tag_filter.iter().position(|t| t == arg) {
                        self.app.tag_filter.remove(pos);
                    } else {
                        self.app.tag_filter.push(arg.to_string());
                    }
                    self.save_prefs();
                } else if let Some(id) = active_id {
                    self.tag_edit_ids = vec![id];
                    self.tag_edit_input.clear();
                    self.open_overlay(Overlay::EditTags);
                } else {
                    self.open_overlay(Overlay::FilterTags);
                }
                true
            }
            "cleanup" => {
                self.run_named_action("cleanup");
                true
            }
            "updates" => {
                self.run_named_action("updates");
                true
            }
            "trust" => {
                if !arg.is_empty()
                    && let Some(id) = active_id
                {
                    if let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case("trust"))
                        .cloned()
                    {
                        self.dispatch(AppAction::RunExtensionCommand {
                            id,
                            command_id: ext_cmd.id,
                            args: arg.to_string(),
                        });
                    } else {
                        self.open_overlay(Overlay::Trust);
                    }
                } else {
                    self.open_overlay(Overlay::Trust);
                }
                true
            }
            "files" => {
                self.open_inspector(InspectorTab::Files);
                true
            }
            "changes" => {
                self.open_inspector(InspectorTab::Changes);
                true
            }
            "chat" => {
                self.open_inspector(InspectorTab::People);
                true
            }
            "peeks" => {
                self.open_inspector(InspectorTab::Peeks);
                true
            }
            "branch" => {
                self.run_named_action("branch-picker");
                true
            }
            "theme" => {
                if arg.eq_ignore_ascii_case("desktop") {
                    self.select_theme_id("desktop");
                } else if !arg.is_empty()
                    && let Some((_, def)) = palette_by_id(arg)
                {
                    self.select_theme_id(def.id);
                } else {
                    self.open_launcher("#");
                }
                true
            }
            "new" => {
                self.run_named_action("new-session");
                true
            }
            "split" => {
                self.toggle_split_pane();
                true
            }
            "shortcuts" => {
                self.open_overlay(Overlay::Shortcuts);
                true
            }
            "settings" => {
                self.run_named_action("settings");
                true
            }
            "extensions" => {
                self.run_named_action("extensions");
                true
            }
            "providers" => {
                self.run_named_action("providers");
                true
            }
            "usage" => {
                self.run_named_action("usage-spend");
                true
            }
            "memory" => {
                self.run_named_action("memory");
                true
            }
            "schedule" | "schedules" => {
                self.run_named_action("schedules");
                true
            }
            "background" => {
                self.run_named_action("background");
                true
            }
            "artifacts" => {
                self.run_named_action("artifacts");
                true
            }
            "hooks" => {
                self.run_named_action("hooks");
                true
            }
            "pip" => {
                self.run_named_action("toggle-pip");
                true
            }
            "browser" => {
                self.run_named_action("toggle-browser");
                true
            }
            "design" | "design-open" => {
                let target = if arg.is_empty() {
                    None
                } else {
                    Some(arg.to_string())
                };
                self.open_design_studio(target);
                true
            }
            "instructions" => {
                self.run_named_action("session-instructions");
                true
            }
            other => {
                // Check server-registered extension commands (`hello.server.extensionCommands`)
                if let Some(id) = active_id
                    && let Some(ext_cmd) = self
                        .app
                        .server_meta
                        .extension_commands
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(other))
                        .cloned()
                {
                    self.dispatch(AppAction::RunExtensionCommand {
                        id,
                        command_id: ext_cmd.id,
                        args: arg.to_string(),
                    });
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn submit_composer(&mut self) {
        self.submit_composer_with_mode(self.app.send_mode);
    }

    pub fn submit_composer_with_mode(&mut self, mode: SendMode) {
        let raw = self.composer_edit.text.trim().to_string();
        let has_uploaded_attachments = self
            .pending_attachments
            .iter()
            .any(|a| a.uploaded.is_some());
        if raw.is_empty() && !has_uploaded_attachments {
            return;
        }
        let Some(id) = self.app.active_session else {
            return;
        };

        // Direct shell execution (`!!cmd` hidden, `!cmd` in context)
        if let Some(cmd) = raw.strip_prefix("!!") {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.composer_edit.clear();
                self.app.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: false,
                });
                return;
            }
        } else if let Some(cmd) = raw.strip_prefix('!') {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                self.composer_edit.clear();
                self.app.set_active_draft(String::new());
                self.dispatch(AppAction::RunShell {
                    id,
                    command: cmd.to_string(),
                    context: true,
                });
                return;
            }
        }

        // Built-in client slash commands & server extension commands
        if raw.starts_with('/') && self.execute_slash_command(&raw) {
            self.composer_edit.clear();
            self.app.set_active_draft(String::new());
            self.save_prefs();
            return;
        }

        // Prepend quoted passage if present
        let final_text = if let Some((_, quote)) = self.app.quoted_entry.take() {
            let quoted_lines: String = quote
                .lines()
                .take(4)
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{quoted_lines}\n\n{raw}")
        } else {
            raw.clone()
        };

        if !raw.is_empty() {
            self.app.sent_history.push(raw);
            if self.app.sent_history.len() > pp_state::prefs::MAX_SENT_HISTORY {
                let excess = self.app.sent_history.len() - pp_state::prefs::MAX_SENT_HISTORY;
                self.app.sent_history.drain(0..excess);
            }
        }
        self.app.history_idx = None;
        self.composer_edit.clear();
        self.app.set_active_draft(String::new());
        self.save_prefs();

        let attachments: Vec<Attachment> = self
            .pending_attachments
            .drain(..)
            .filter_map(|p| {
                p.uploaded.map(|u| Attachment {
                    path: u.path,
                    name: if u.name.is_empty() { p.filename } else { u.name },
                    mime: if u.mime.is_empty() { p.mime } else { u.mime },
                    size: u.size,
                })
            })
            .collect();

        if attachments.is_empty() {
            self.dispatch(AppAction::Submit {
                id,
                text: final_text,
                mode,
            });
        } else {
            self.send_command(BackendCommand::SubmitWithAttachments {
                id,
                text: final_text,
                mode,
                attachments,
            });
        }
    }

    pub fn apply_scene(&mut self, scene: &str) {
        self.workspace_board = None;
        self.overlay = None;
        self.surface_pending.clear();
        self.surface_confirm = None;
        self.team_bar_open.clear();
        self.team_bar_show_finished.clear();
        let scene_lower = scene.trim().to_ascii_lowercase();
        if scene_lower == "stress" {
            apply_demo_scene(&mut self.app, "chat");
            // Simulate a heavy real-world server with 226 sessions!
            let base_len = self.app.sessions.len();
            for i in base_len..226 {
                let id = 1000 + i as u64;
                self.app.sessions.push(pp_protocol::types::SessionListItem {
                    id,
                    title: Some(format!("Session #{id} · Refactor worker module {}", i % 17)),
                    cwd: format!("/mnt/games/Development/project-{}", i % 9),
                    updated_at: 1_760_000_000_000 - (i as u64 * 60_000),
                    model: Some("claude-sonnet-4-6".into()),
                    ..Default::default()
                });
            }
            self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
        } else {
            apply_demo_scene(&mut self.app, &scene_lower);
        }
        if scene_lower == "boards" {
            self.workspace_board = Some(WorkspaceBoard::Subagents);
        } else if scene_lower == "ask"
            && let Some(active_id) = self.app.active_session
        {
            self.team_bar_open.insert(active_id, true);
            self.team_bar_show_finished.insert(active_id, true);
        }
        self.theme_id = palette_at(self.app.palette_index).id.to_string();
        self.last_synced_palette_index = self.app.palette_index;
        self.connect_url_edit.replace_text(&self.app.server_url);
        self.launcher_edit.replace_text(&self.app.launcher_query);
        self.sync_notes_editor();
        self.sync_diff_state();
        self.load_current_draft();
    }
}

/// Merges an incoming [`AgyStepsResponse`] into an existing viewer snapshot.
/// When `incoming.fresh` is `true` (or the generation changed / no snapshot exists yet),
/// replaces the step list cleanly; otherwise updates matching steps by `key`, appends
/// new ones, and keeps steps ordered by `seq`.
pub fn merge_agy_steps_response(
    slot: &mut Option<AgyStepsResponse>,
    mut incoming: AgyStepsResponse,
) {
    let replace = incoming.fresh
        || slot
            .as_ref()
            .is_none_or(|prev| !incoming.r#gen.is_empty() && prev.r#gen != incoming.r#gen);

    if replace {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    }

    let Some(prev) = slot.as_mut() else {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    };

    for step in incoming.steps {
        let key = step.get("key").and_then(serde_json::Value::as_str);
        if let Some(k) = key
            && let Some(existing) = prev
                .steps
                .iter_mut()
                .find(|s| s.get("key").and_then(serde_json::Value::as_str) == Some(k))
        {
            *existing = step;
        } else {
            prev.steps.push(step);
        }
    }
    sort_agy_steps(&mut prev.steps);

    prev.r#gen = incoming.r#gen;
    prev.rev = incoming.rev;
    prev.fresh = false;
    prev.more = incoming.more;
    prev.gone = incoming.gone;
    if incoming.earlier.is_some() {
        prev.earlier = incoming.earlier;
    }
    if incoming.brief.is_some() {
        prev.brief = incoming.brief;
    }
    prev.meta = incoming.meta;
    prev.steer = incoming.steer;
    prev.steers = incoming.steers;
    prev.run = incoming.run;
}

fn sort_agy_steps(steps: &mut [serde_json::Value]) {
    steps.sort_by_key(|s| {
        s.get("seq")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::MAX)
    });
}

fn format_agy_diff_value(diff: &serde_json::Value) -> String {
    let state = diff
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match state {
        "clean" => "#info:No changes against HEAD.".to_string(),
        "missing" => "#info:The file is not there now.".to_string(),
        "no-git" => "#info:Not a git repository.".to_string(),
        _ => {
            let text = diff
                .get("diff")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if text.trim().is_empty() {
                "#info:No diff available.".to_string()
            } else {
                text.to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc as tokio_mpsc;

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
}
