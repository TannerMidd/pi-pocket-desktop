#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::mpsc;

use pp_protocol::types::{
    CleanupPlanResponse, ClientBlock, ClientEntry, ConversationId, NamedSkill, ProjectTrust,
    ServerEvent, TrustChoice, UploadedAttachment,
};
use pp_state::{
    ActiveModal, AppAction, AppState, ConnectionStatus, LocalPrefs, PaletteDef, PresentationModes,
    RoomState, ThemeLook, ThinkingMode, apply_demo_scene, palette_at, palette_by_id,
};
use rune::{Image, ImageCache, Pixels, TextEdit};
use rune_kit::diff::DiffState;
use rune_kit::shell::PaneState;

use crate::theme_kit::{PocketPaletteSpec, PocketTheme, palette_spec_from_def};
pub(crate) use launcher::{LauncherRoute, LauncherScope, LauncherShellState};
pub use settings_ws::{SettingsSection, SettingsWorkspaceState, is_workspace_modal, section_for_modal};
use crate::worker::{BackendCommand, BackendEvent};

mod agy;
mod assistant;
mod composer;
mod design;
mod design_tools;
mod dictation;
mod events;
mod history;
mod images;
mod invite;
mod kept_prefs;
mod launcher;
mod notices;
mod peeks;
pub(crate) use peeks::PeekTarget;
pub(crate) use workspaces::WorkspaceDraft;
pub(crate) use reply_images::{is_reply_image, reply_image_key};
mod prefs_saver;
mod reply_images;
mod sessions;
pub(crate) mod setup;
mod settings_ws;
mod slash;
#[cfg(test)]
mod tests;
mod viewer;
pub(crate) mod widget_panes;
pub(crate) mod widgets;
mod widget_index;
mod workspaces;

/// An unsaved shared-notes edit and the notes revision it started from (`web/notes-drafts.js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotesDraft {
    pub text: String,
    pub base: u64,
}

/// Device-local transcript snapshot cache state (P-061, `web/view-cache.js`).
#[derive(Debug, Default)]
pub struct ViewCacheUiState {
    /// Cache folder; `None` in tests until a test sets a temp folder, and when disabled.
    pub dir: Option<std::path::PathBuf>,
    /// Conversations currently showing a cached snapshot until the server's `View` arrives.
    pub stale: HashSet<ConversationId>,
}

/// Preview of a Pi CLI session before it is continued (P-027, `web/sheets/pi-sessions.js`).
#[derive(Default)]
pub struct PiSessionsUiState {
    pub selected: String,
    pub preview: Option<pp_protocol::types::PiSessionPreview>,
    pub loading: bool,
    pub error: Option<String>,
}

use agy::format_agy_diff_value;
pub use agy::{
    AGY_CUSTOM, AGY_SETTINGS_SLUG, AgyDefaultsState, AgyInvalidField, AgyRunViewerState,
    agy_has_baked_effort, agy_model_groups, merge_agy_steps_response,
};
pub use assistant::{AssistantPhase, AssistantState, HoldSource, assistant_enabled, pip_available};
#[cfg(test)]
pub(crate) use composer::broken_pastes;
pub use composer::{
    ComposerInputState, PipQuote, ReplySelection, SendingMessage, SessionAttachments,
};
pub(crate) use composer::{
    inline_quotes, mentions_files, quoted_line, restored_attachment_preview_key,
    restored_image_upload_path,
};
pub(crate) use design::render::{DesignFrame, DesignPick, DesignSlot, RenderSpec};
pub use design::{
    DesignBackdrop, DesignCheck, DesignSaveStatus, DesignStudioState, DesignTab, DesignViewport,
    design_mode_name_error, design_token_raw_text,
};
#[cfg(test)]
pub use design_tools::DesignTweakOption;
pub use design_tools::{
    DesignCanvasDock, DesignTextEdit, DesignTweakKind, DesignTweakKnob, DesignZoom,
    coerce_tweak_value, design_preview_cache_key, format_tweak_display, is_valid_tweak_name,
};
pub use dictation::{
    DICTATION_HINT_TEXT, DictationState, DictationTarget, MIC_ARIA_LABEL, MicButtonState,
};
#[cfg(test)]
pub use dictation::{MIC_TITLE_LISTENING, MIC_TITLE_READY};
pub(crate) use sessions::FIND_FULL_READS_LIMIT;
pub use sessions::FindState;

fn normalized_peek_ids(ids: &[ConversationId]) -> Vec<ConversationId> {
    let mut out = ids.to_vec();
    out.sort_unstable();
    out.dedup();
    out
}

/// Matches a server extension name against `base` (e.g. `"antigravity"` matches
/// `"antigravity"`, `"pocket-antigravity"`, `"antigravity.ts"`, or `"*-antigravity"`).
pub fn has_extension_named(extensions: &[String], base: &str) -> bool {
    let base_lower = base.to_ascii_lowercase();
    let pocket_prefixed = format!("pocket-{base_lower}");
    let dash_suffix = format!("-{base_lower}");
    extensions.iter().any(|raw| {
        let name = raw.strip_suffix(".ts").unwrap_or(raw).to_ascii_lowercase();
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
        ClientEntry::WidgetSend { by_name, name, version, json, .. } => {
            format!("{by_name} · {name} v{version}\n{json}")
        }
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

/// Snapshot of a session's list summary when the user last viewed or left it (web `view-cache.js`
/// `seenOf`, P-055).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoomSeenSnapshot {
    pub updated_at: u64,
    pub ended_at: Option<u64>,
    pub busy: bool,
}

/// Tracks kept-room update snapshots and whether the active session is waiting for fresh updates
/// before displaying a cached transcript (Appearance "Wait for updates", P-055).
#[derive(Default, Debug)]
pub(crate) struct SessionHoldState {
    pub seen_snapshots: HashMap<ConversationId, RoomSeenSnapshot>,
    pub holding: Option<ConversationId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactMutation {
    Delete { versions: u32, from_list: bool },
    Revoke { token: String, version: Option<u32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactConfirmation {
    pub conv_id: ConversationId,
    pub artifact_id: String,
    pub title: String,
    pub mutation: ArtifactMutation,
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
    ArtifactConfirm(ArtifactConfirmation),
    Invite,
    People,
    EditTags,
    FilterTags,
    AgyRuns,
    AgyRunView,
    AgyDefaults,
    AskSomeone,
    Updates,
    SessionCleanup,
    Worktree,
    HistorySearch,
    Trust,
    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    // ── lane: composer.input ──────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    // ── lane: composer.slash ──────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    // ── lane: transcript.view ─────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    // ── lane: transcript.tools ────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    // ── lane: transcript.cards ────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    ClassifierHub,
    /// The menu under the sidebar's title: which workspace shows.
    Workspaces,
    /// Where a new session of a workspace starts. `home`: Home's button opened it.
    WorkspaceStart { id: String, home: bool },
    /// New and Edit (`DesktopState::workspace_draft`).
    Workspace,
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    // ── lane: extensions.relay ────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    // ── lane: extensions.sandbox ──────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    // ── lane: design ──────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    // ── lane: agy ─────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    // ── lane: pip_voice ───────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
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

type AskDraftMap = HashMap<String, HashMap<String, String>>;

pub struct DesktopState {
    pub app: Box<AppState>,

    // Active theme identifier (including `"desktop"` for Omarchy live theme sync)
    pub theme_id: String,
    pub presentation_mode: PresentationModes,
    last_synced_palette_index: usize,

    // Rich parity overlays
    pub overlay: Option<Overlay>,
    /// Show hidden folders in the folder picker (P-020).
    pub show_hidden_folders: bool,
    /// Open new sessions in the server's default workspace (P-021).
    pub always_default_folder: bool,
    /// What the person changed in the New or Edit workspace sheet.
    pub(crate) workspace_draft: Option<Box<WorkspaceDraft>>,
    /// Per-session inspector tab memory, oldest first (P-044).
    pub session_inspectors: Vec<(ConversationId, pp_state::InspectorTab)>,
    /// Shortcut ids pinned to the rail, in pin order (P-040).
    pub rail_pins: Vec<String>,
    /// The session just left when the active session changed (web `lastLeft`, P-114).
    pub last_left_session: Option<ConversationId>,
    /// The Peeks tab's tile order, kept while sessions stay selected (web `slots`, P-114).
    pub peek_slots: std::cell::RefCell<Vec<ConversationId>>,
    pub peeks_enabled: bool,
    pub(crate) peek_visibility: Box<peeks::PeekVisibility>,
    /// SH-02: an element of the workspace had focus when focus last left it for an overlay.
    /// Rune's modal layer keeps that element and gives focus back to it when the overlay
    /// closes. `false` when nothing had focus: the overlay then gives focus to the composer.
    pub(crate) workspace_had_focus: bool,

    // Off-thread image decoding & live browser frame state
    pub image_cache: Option<ImageCache>,
    pub decoded_images: HashMap<String, Image>,
    pub svg_rasters: Box<images::SvgRasters>,
    pub reply_images: Box<reply_images::ReplyImages>,
    pub image_requests_inflight: HashSet<String>,
    pub browser_frame_meta: HashMap<ConversationId, (u64, u32, u32)>,
    pub browser_frame_rev: u64,
    pub browser_fit: bool,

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

    // AskCard form drafts & composer attachments
    pub ask_drafts: HashMap<String, HashMap<String, String>>,
    pub ask_other_drafts: HashMap<String, HashMap<String, String>>,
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
    pub agy_run_viewer: Option<Box<AgyRunViewerState>>,
    /// Owner-wide Antigravity defaults sheet state (P-229).
    pub agy_defaults: Box<AgyDefaultsState>,
    /// Device-local session transcript snapshot cache (P-061).
    pub view_cache: Box<ViewCacheUiState>,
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
    /// The access switch that runs started in the Connect dialog while a connection worked: a
    /// close of the dialog stops it (SL-01). The worker stops only a switch that keeps that
    /// connection; for another switch it does nothing, and the switch ends with its own event.
    pub access_switch_from_connect: bool,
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
    pub composer_edit: Box<TextEdit>,
    pub sidebar_search_edit: Box<TextEdit>,
    pub launcher_edit: Box<TextEdit>,
    pub chat_edit: Box<TextEdit>,
    pub notes_edit: Box<TextEdit>,
    /// Unsaved shared-notes drafts by conversation (`web/notes-drafts.js`).
    pub notes_drafts: HashMap<ConversationId, NotesDraft>,
    /// A notes save on its way to the server: `(conversation_id, submitted_text)`.
    pub notes_saving: Option<(ConversationId, String)>,
    pub connect_url_edit: Box<TextEdit>,
    pub connect_token_edit: Box<TextEdit>,
    pub new_session_title_edit: Box<TextEdit>,
    pub new_session_cwd_edit: Box<TextEdit>,
    pub model_filter_edit: Box<TextEdit>,
    pub file_filter_edit: Box<TextEdit>,

    // Full Feature Parity editors & sheet state
    pub auto_compact_edit: Box<TextEdit>,
    pub instructions_edit: Box<TextEdit>,
    pub compact_instructions_edit: Box<TextEdit>,
    pub reset_handoff_edit: Box<TextEdit>,
    pub auth_prompt_edit: Box<TextEdit>,
    pub custom_prov_name_edit: Box<TextEdit>,
    pub custom_prov_url_edit: Box<TextEdit>,
    pub custom_prov_key_edit: Box<TextEdit>,
    pub budget_edit: Box<TextEdit>,
    pub ext_search_edit: Box<TextEdit>,
    pub ext_tab: u8,
    pub ext_state_filter: u8,
    pub ext_setting_edits: HashMap<String, TextEdit>,
    pub ext_setting_drafts: HashMap<String, HashMap<String, serde_json::Value>>,
    pub ext_confirm_toggle: Option<(String, bool, String)>,
    pub memory_new_edit: Box<TextEdit>,
    pub memory_scope: String,
    pub schedule_when_edit: Box<TextEdit>,
    pub schedule_compact_before: bool,
    pub hook_name_edit: Box<TextEdit>,
    pub hook_instructions_edit: Box<TextEdit>,
    pub pi_sessions_search_edit: Box<TextEdit>,
    /// Chosen Pi CLI session and its preview (P-027).
    pub pi_sessions_ui: Box<PiSessionsUiState>,
    pub browser_url_edit: Box<TextEdit>,
    pub pip_edit: Box<TextEdit>,
    pub surface_pending: HashMap<String, HashMap<String, serde_json::Value>>,
    /// Server revision that takes over each pending surface value by path (P-112).
    pub surface_pending_until: HashMap<String, HashMap<String, u64>>,
    /// Keys of surface requests on their way, per surface id (P-112).
    pub surface_busy: HashMap<String, std::collections::HashSet<String>>,
    /// The error line under a surface card (P-112).
    pub surface_error: HashMap<String, String>,
    pub surface_text_edits: HashMap<String, TextEdit>,
    pub surface_confirm: Option<(String, String, u64, String)>,

    // Native Design Studio state (`InspectorTab::Design`)
    pub design: Box<DesignStudioState>,
    pub(crate) widget_scope: Option<std::sync::Arc<crate::worker::WidgetScope>>,
    pub(crate) widgets: Box<widgets::WidgetLibrary>,
    pub(crate) widget_index: Box<widget_index::WidgetIndex>,
    /// The widgets that run in the app. A session change does not touch them.
    pub(crate) panes: Box<widget_panes::Panes>,

    // Resizable shell panes
    pub sidebar_pane: PaneState,
    pub inspector_pane: PaneState,
    pub active_resize: Option<ActiveResizeGuide>,

    // Cached diff viewer state (kept in sync with active room's selected_diff_patch)
    pub diff_state: Box<DiffState>,
    pub diff_cache_key: Option<(ConversationId, String, usize, bool)>,

    // Composer autocomplete popup selection
    pub autocomplete_idx: usize,

    // Performance windowing & progressive disclosure for large workspaces (200+ sessions)
    pub quiet_expanded: bool,
    pub sidebar_limit: usize,
    /// The approval whose call a needs-you row shows (web `asking`).
    pub reviewing: Option<String>,
    pub transcript_limit: usize,

    // Async bridge to background Tokio network worker
    pub cmd_tx: Option<tokio::sync::mpsc::UnboundedSender<BackendCommand>>,
    pub event_rx: Option<mpsc::Receiver<BackendEvent>>,

    // Monotonic app clock in seconds (updated in poll)
    pub now_secs: f64,

    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    /// Session index / family board view state (scope, sort, dropdowns, search) (B3-26g).
    pub(crate) session_index: Option<Box<crate::ui::boards::SessionIndexState>>,
    /// Whether Alt is held to show 1–9 shortcut badges on sidebar rows and top-bar tabs (P-034).
    pub alt_held: bool,
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    /// In-flight worktree removal `(conversation_id, branch)` (P-026).
    pub worktree_remove_busy: Option<(ConversationId, String)>,
    /// Conversation whose worktree removal hit 409 "uncommitted changes" (P-026).
    pub worktree_remove_dirty: Option<ConversationId>,
    /// When `Some(id)`, the worktree overlay shows the folder picker in change-folder mode (P-025).
    pub change_folder_session: Option<ConversationId>,
    /// What the Undo of the last "Dismissed …" notice of a failed run puts back (X-160).
    pub undo_dismiss_seen: Vec<sessions::DismissedSeen>,
    /// Worktree inventory, auto clean-up settings/preview, and purge scheduling state (P-018).
    pub(crate) cleanup_ui: Box<crate::ui::overlays_parity::CleanupUiState>,
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    /// Whole-session Find paging, cut-entry full reads, and Pinned sub-view state (P-029, P-030).
    pub find: FindState,
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    /// Project folders whose trust bar was dismissed with "Not now" for this tab (P-050).
    pub trust_deferred_folders: HashSet<String>,
    /// Last `cwd` per conversation for which `LoadTrust` was requested so repeated views skip refetching (P-050).
    pub trust_requested_for: HashMap<ConversationId, String>,
    /// Inline load error for the Project Trust sheet, keyed by conversation id `(cwd, message)` (P-050).
    pub trust_load_error: HashMap<ConversationId, (String, String)>,
    /// Conversation currently saving a `SetTrust` decision (prevents duplicate submits, P-050).
    pub trust_saving: Option<ConversationId>,
    /// Open state and anchor key of the top bar's "More" overflow menu (X-26).
    pub topbar_more_menu: Option<crate::ui::topbar::TopbarMoreMenu>,
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    /// Composer attachments of each session (P-128).
    pub pending_attachments: SessionAttachments,
    /// Messages on their way to the server, by request id (P-121).
    pub sending_messages: HashMap<String, SendingMessage>,
    /// The fingerprint and request id of the last failed send of each session: the same message
    /// sent again keeps its id, so the server does not post it twice.
    pub retry_requests: HashMap<ConversationId, (String, String)>,
    /// `!` commands this window started that have no entry yet (X-119, web `pendingShells`).
    pub(crate) started_shells: Vec<crate::ui::transcript::StartedShell>,
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    /// Pending two-step Interrupt confirmation for a queued inbox message:
    /// `(conversation_id, submission_id, armed_at_secs)` (4 s window, P-143).
    pub queue_interrupt_pending: Option<(ConversationId, u64, f64)>,
    // ── lane: composer.input ──────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    /// Whether Escape hid the `/` slash-command popup for the current command draft (SB-01).
    pub autocomplete_hide_slash: bool,
    /// Byte start offset of the `@` file-mention token dismissed by Escape (SB-01).
    pub autocomplete_hidden_mention: Option<usize>,
    /// Long-paste placeholders (P-126) and typing throttle (P-049).
    pub composer_input: Box<ComposerInputState>,
    /// File-list refresh tracking for `@` mention autocomplete (P-137).
    pub(crate) autocomplete_files: Box<crate::ui::composer::AutocompleteFilesState>,
    // ── lane: composer.slash ──────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    /// Set by a slash command when refused (offline or missing args) so the composer keeps its text.
    pub(crate) slash_keep_text: bool,
    /// Text queued for Rune's clipboard by a slash command such as `/copy` (P-136).
    pub pending_clipboard: Option<String>,
    // ── lane: transcript.view ─────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    /// Image keys whose latest fetch failed (P-068): shows an inline error line and stops auto-refetch loops.
    pub image_fetch_failed: HashSet<String>,
    /// Image keys already auto-requested during row rendering (interior-mutable so `&DesktopState` views deduplicate).
    pub(crate) image_auto_requested: std::sync::Mutex<HashSet<String>>,
    /// Active transient "Copied" code-bar label `(block_id, expires_at_secs)` (X-30, 1.2 s).
    pub code_copied: Option<(String, f64)>,
    /// Long code blocks (> 30 lines) expanded by the user, keyed by block id (X-30).
    pub code_expanded: HashSet<String>,
    /// Text selected in a reply, for its Reply pill (P-117).
    pub(crate) reply_selection: Option<Box<ReplySelection>>,
    /// The passage in PiP's quote strip (X-289, `web/pip.js` `pipQuote`).
    pub(crate) pip_quote: Option<Box<PipQuote>>,
    /// Where each transcript pane's view is, by pane key (X-99). Interior-mutable: the view
    /// notes new rows while it draws.
    pub(crate) pane_scroll:
        std::cell::RefCell<HashMap<String, crate::ui::transcript::PaneScrollState>>,
    /// Saved reading place per session for `primary-scroll` (X-145).
    pub(crate) transcript_places: Box<crate::ui::transcript::TranscriptScrollPlaces>,
    /// Per-pane arrival tracker for transcript item entrance motion.
    pub(crate) transcript_motion: Box<crate::ui::transcript::motion::TranscriptMotionState>,
    // ── lane: transcript.tools ────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    /// Entry waiting for `ServerEvent::HistoryLoaded` before setting `scroll_to_entry_id` (P-095).
    pub pending_scroll_to_entry: Option<(ConversationId, u64)>,
    // ── lane: transcript.cards ────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    /// Anchor `(epoch_ms, frame_secs)` for deterministic elapsed/countdown clock reads (P-085, P-086).
    pub live_clock_anchor: std::cell::Cell<Option<(u64, f64)>>,
    /// Per-conversation run start `(newest_user_entry_id, start_epoch_ms)` (mirrors web `runsSeen`, P-085).
    pub live_run_starts: std::cell::RefCell<HashMap<ConversationId, (Option<u64>, u64)>>,
    /// Per-conversation expanded rate-limit / retry reason text (`whyOpen` in web, P-086, P-087).
    pub live_why_expanded: HashMap<ConversationId, String>,
    /// Last whole frame second ticked by `tick_live_line` (P-085, P-086).
    pub live_last_tick_sec: Option<i64>,
    /// Conversations with an in-flight `POST /api/c/:id/limit/retry` request (P-087).
    pub live_retry_inflight: HashSet<ConversationId>,
    /// Per-conversation turn-exit hand-off state `(active_user_id, Option<(ending_user_id, started_frame_secs)>)` (P-083).
    #[allow(clippy::type_complexity)]
    pub live_turn_exit:
        std::cell::RefCell<HashMap<ConversationId, (Option<u64>, Option<(u64, f64)>)>>,
    /// A `Resync` was sent and no new connection (`hello`) came since (ST-08): later misfits of
    /// the old stream ask for no second one.
    pub(crate) live_resync_asked: bool,
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    /// Search query for the Providers sheet (X-78).
    pub providers_search_edit: Box<TextEdit>,
    /// Search query for the Subagent models chooser in Providers (X-78).
    pub providers_subagent_search_edit: Box<TextEdit>,
    /// Filter for Subagent models in Providers: 0 = All models, 1 = Allowed (X-78).
    pub providers_subagent_filter: u8,
    /// True while `POST /api/models/refresh` is in flight (X-117).
    pub provider_refresh_loading: bool,
    /// Last successful `POST /api/models/refresh` result (X-117).
    pub provider_refresh_result: Option<pp_protocol::types::ModelRefreshResult>,
    /// Last top-level error when `POST /api/models/refresh` failed (X-117).
    pub provider_refresh_error: Option<String>,
    /// Last per-provider refresh errors keyed by lowercased provider id or name (X-117).
    pub provider_refresh_errors: HashMap<String, String>,
    /// Custom provider add/edit form, model discovery, and remove confirmation (P-169..P-171, X-08).
    pub custom_prov: Box<crate::ui::sheets_settings::CustomProviderFormState>,
    pub(crate) provider_page: crate::ui::sheets_settings::ProviderPage,
    pub(crate) subagent_extra_rows: usize,
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    /// Local state for the Update Pi Pocket overlay and restart polling (B1-12c).
    pub updates: crate::ui::overlays_parity::UpdatesUiState,
    /// The update of this app itself: check, download, install (UPD).
    pub app_update: Box<crate::updater::AppUpdateState>,
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    /// Inline limit editor and team expansion state for Usage & Spend (P-172, X-16).
    pub usage_spend_ui: crate::ui::sheets_settings::UsageSpendUiState,
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    /// Structured schedule editor and cancel-confirmation state for the Schedules sheet (B2-27b).
    pub(crate) schedules_ui: Box<crate::ui::sheets_tools::SchedulesSheetState>,
    /// Inline edit, two-tap remove confirm, scope filter, and pending-all state for the Memory sheet (B2-27a).
    pub(crate) memory_ui: Box<crate::ui::sheets_tools::MemorySheetState>,
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    /// Hooks sheet create form & inline row state (B2-28a: P-180..P-184).
    pub hook_create_signed: bool,
    pub hook_create_anyone: bool,
    pub hook_create_target_pip: bool,
    pub hook_creating: bool,
    pub hook_fresh_id: Option<String>,
    pub hook_fresh_rotated: bool,
    pub hook_editing_id: Option<String>,
    pub hook_edit_instructions: Box<TextEdit>,
    pub hook_edit_saving_id: Option<String>,
    pub hook_confirm_rotate_id: Option<String>,
    pub hook_rotating_id: Option<String>,
    pub hook_confirm_remove_id: Option<String>,
    pub watch_confirm_anyone_id: Option<String>,
    pub watch_confirm_remove_id: Option<String>,
    /// Background sheet live-tail output, auto-follow, and job status paging state (B2-28b: P-197, P-198).
    pub(crate) background_ui: Box<crate::ui::sheets_tools::BackgroundSheetState>,
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    /// Whether the current open visit to the Activity sidebar page has already sent its
    /// visit-entry `LoadRunningBoard` request (SG-01). Cleared when Activity unmounts.
    pub activity_running_board_loaded_visit: bool,
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    /// Pending two-step revert confirmations keyed by `(conversation_id, file.path)`,
    /// storing the app clock (`now_secs`) of the first press (4 s confirm window).
    pub changes_revert_pending: HashMap<(ConversationId, String), f64>,
    /// Last measured width of the Changes inspector tab (`changes-tab`) for `DiffLayout::Auto`.
    pub changes_inspector_width: f32,
    /// Collapsed directory paths in the Changes folder tree (`P-209`).
    pub changes_folded_dirs: HashSet<String>,
    /// Generation cell tracked inside `render_changes_tab` so layout/tree/viewed updates
    /// invalidate the enclosing `inspector-window` memo immediately.
    pub changes_ui_gen: std::rc::Rc<std::cell::Cell<u64>>,
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    /// Normalized ids last sent to this connection (X-107).
    pub last_peeks_sent: Option<Vec<ConversationId>>,
    /// Per-conversation soft line wrap switch for the Files inspector viewer (SC-04).
    pub file_viewer_wrap: HashMap<ConversationId, bool>,
    /// Generation cell tracked inside `render_file_viewer` so wrap toggles and image fetch
    /// updates invalidate the enclosing `inspector-window` memo immediately (SC-04, SC-05).
    pub file_viewer_ui_gen: std::rc::Rc<std::cell::Cell<u64>>,
    /// Per-conversation expanded folder paths in the Files panel tree (B3-35a, P-201).
    pub files_tree_expanded: HashMap<ConversationId, HashSet<String>>,
    /// Generation cell tracked inside `render_files_tab` so folder expand/collapse changes
    /// invalidate the enclosing `inspector-window` memo immediately (B3-35a, P-201).
    pub files_tree_ui_gen: std::rc::Rc<std::cell::Cell<u64>>,
    /// Per-conversation Markdown preview toggle override `(file_path, preview_on)` (P-202).
    /// Boxed to keep `DesktopState` stack frames compact in debug test builds.
    #[allow(clippy::box_collection)]
    pub file_viewer_preview: Box<HashMap<ConversationId, (String, bool)>>,
    /// Monotonic counter bumped on each `open_file_in_viewer` jump so re-clicking the same
    /// `path:line` link remounts the scroll anchor (X-58).
    pub file_viewer_jump_gen: u64,
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    /// Account card "Your name" and profile photo state (P-041, P-048).
    pub(crate) account_ui: Box<crate::ui::account::AccountUiState>,
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    /// The server themes section of Appearance (P-051, X-35), on the heap.
    pub(crate) theme_ui: Box<crate::ui::overlays::appearance::ThemeUiState>,
    /// Unified Settings workspace transient state (category, filter, inline default picker).
    pub(crate) settings_ws: Box<SettingsWorkspaceState>,
    /// Transient model picker session state (scope, candidate, staged level, in-place pane).
    pub(crate) model_picker: Option<Box<crate::ui::overlays::ModelPickerState>>,
    /// Command launcher transient state (scope, in-place branch route, saved state).
    pub(crate) launcher_shell: Option<Box<LauncherShellState>>,
    /// Kept-room update snapshots and hold state for Appearance's "Wait for updates" (P-055).
    pub(crate) session_hold: Box<SessionHoldState>,
    /// Floating PiP window & Board mode runtime + persisted geometry state (`web/pip.js`).
    pub(crate) pip_float: Box<PipFloatState>,
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    /// Per-server dismissed unsupported-extension start-up notices (X-209), on the heap.
    pub(crate) ext_notices: Box<crate::ext_ui::ExtensionNoticeState>,
    /// Classifier Hub sheet state (P-271), on the heap.
    pub(crate) classifier_hub: Box<crate::ext_ui::classifier_hub::ClassifierHubState>,
    /// The first-run walkthrough, on the heap.
    pub(crate) setup: Box<setup::SetupState>,
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    /// Gallery sub-views (View source, Share drop-in, index settings, review busy), on the heap.
    pub(crate) gallery_ui: Box<crate::ui::sheets_extensions::GalleryUiState>,
    // ── lane: extensions.relay ────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    /// Relay connectors sheet state (B3-32a: P-230). Boxed to keep `DesktopState` compact.
    pub(crate) relay_ui: Box<crate::ui::sheets_relay::RelaySheetState>,
    // ── lane: extensions.sandbox ──────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    /// Sandbox (Gondolin) sheet state (B3-33a: P-231). Boxed to keep `DesktopState` compact.
    pub(crate) sandbox_ui: Box<crate::ui::sheets_sandbox::SandboxSheetState>,
    // ── lane: extensions.hush ────────────────────────────────────────
    //    extensions.hush: add new items at the end of this lane.
    // ── end of extensions.hush lane header ──
    /// Hush dictation setup sheet state (P-151). Boxed to keep `DesktopState` compact.
    pub(crate) hush_ui: Box<crate::ui::sheets_extensions::HushSheetState>,
    // ── lane: design ──────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    // ── lane: agy ─────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    // ── lane: pip_voice ───────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    /// Native Hush dictation state and status (P-148). Boxed to keep `DesktopState` compact.
    pub dictation: Box<DictationState>,
    /// Native Voice Assistant mode and Pippen voice state. Boxed to keep `DesktopState` compact.
    pub assistant: Box<AssistantState>,
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    /// OS notifications: their rules, and what shows (P-047). A [`crate::notify::FakeNotifier`]
    /// until `main` installs the system's notifier, so tests and demo runs never post.
    pub notify: crate::notify::NotifyCenter,
    /// The window has focus (`App::on_focus`). No OS notification posts while it has, and the
    /// server hears it as this tab's visibility (P-046, P-047).
    pub window_focused: bool,
    /// The last visibility sent to the server, with the connection it went to (P-046).
    pub visibility_sent: Option<(String, bool)>,
    /// `sessions_rev` when the OS notifications last met the session list.
    pub notify_sessions_rev: u64,
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    /// The server version whose compatibility warning the user dismissed (X-01).
    pub server_compat_dismissed: Option<String>,
    /// After Connect to another server: the address of the server that this window left, until
    /// another server says `connected`. Events of the old server that were on their way are
    /// dropped until then (ST-14, TR-12).
    pub leaving_server: Option<String>,
    /// After a Connect to another server and until the worker starts the new connection
    /// (`ConnectionStarted`): a notice in that time comes from the server that this window left,
    /// and is dropped (X-131).
    pub awaiting_switch: bool,
    /// Debounced off-UI-thread preferences saver (ST-13); flushes on Drop/exit.
    prefs_saver: prefs_saver::PrefsSaver,
    /// What the prefs keep per server and person (T-45).
    kept: Box<kept_prefs::KeptScopes>,
    /// Normalized origin currently shown in `connect_url_edit` (SEC-05).
    pub connect_url_origin: Option<String>,
    /// Normalized origin that the current text in `connect_token_edit` belongs to (SEC-05).
    pub connect_token_origin: Option<String>,
    /// True after the Connect URL's origin changed to one with no saved token, so the dialog
    /// displays "Enter the access key for this server" (SEC-05).
    pub connect_token_hint: bool,
    /// "Start Local Pi Pocket Server" while a connection works: the working connection stays
    /// until the local server answers (`ConnectionStarted`), as a Connect try does (X-161).
    pub local_start_try: bool,
    /// Canonical URL of the remembered server stored in `connection.json`, if any.
    pub saved_server_url: Option<String>,
    /// Saved server URL to prefill in the Connect dialog after a startup fallback (even when 401
    /// cleared the saved key, so the user does not have to hunt for the address again).
    pub fallback_saved_url: Option<String>,
    /// `true` when the startup fallback kept `connection.json` on disk (unreachable/timeout).
    pub fallback_saved_kept: bool,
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
        #[cfg(test)]
        crate::test_fonts::use_app_fonts();
        // OWN-1c: test threads draw the working marks still. A headless `Runtime::frame(dt)` runs
        // 1 frame at each periodic wake inside `dt`, and about 550 test calls pass the absolute
        // clock as `dt`: a 10 Hz mark made them run millions of frames (`ui/working_mark.rs`).
        #[cfg(test)]
        crate::ui::working_mark::draw_still(true);
        let mut app = AppState::new();
        app.server_url = "http://127.0.0.1:8787".to_string();
        app.demo_mode = demo_mode;
        // The bundled demo behaves like a current server that sends peeks.
        if demo_mode {
            app.server_meta.peeks = true;
        }

        let mut st = Self {
            theme_id: palette_at(app.palette_index).id.to_string(),
            presentation_mode: PresentationModes::new(),
            last_synced_palette_index: app.palette_index,
            overlay: None,
            show_hidden_folders: false,
            always_default_folder: false,
            workspace_draft: None,
            session_inspectors: Vec::new(),
            rail_pins: pp_state::default_rail_pins(),
            last_left_session: None,
            peek_slots: std::cell::RefCell::new(Vec::new()),
            peeks_enabled: false,
            peek_visibility: Box::default(),
            workspace_had_focus: false,
            image_cache: None,
            decoded_images: HashMap::new(),
            svg_rasters: Default::default(),
            reply_images: Default::default(),
            image_requests_inflight: HashSet::new(),
            browser_frame_meta: HashMap::new(),
            browser_frame_rev: 0,
            browser_fit: true,
            workspace_board: None,
            team_bar_open: HashMap::new(),
            team_bar_show_finished: HashMap::new(),
            team_bar_stop_confirm: None,
            team_bar_stop_jobs: false,
            subagents_board_filter: String::new(),
            subagents_board_search: String::new(),
            subagents_board_selected: None,
            running_board_window_hours: 24,
            ask_drafts: HashMap::new(),
            ask_other_drafts: HashMap::new(),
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
            agy_defaults: Box::default(),
            view_cache: Box::default(),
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
            access_switch_from_connect: false,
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
            connect_url_edit: Box::new(TextEdit::new(&app.server_url)),
            connect_token_edit: Box::default(),
            new_session_title_edit: Box::default(),
            new_session_cwd_edit: Box::default(),
            composer_edit: Box::default(),
            sidebar_search_edit: Box::default(),
            launcher_edit: Box::default(),
            chat_edit: Box::default(),
            notes_edit: Box::default(),
            notes_drafts: HashMap::new(),
            notes_saving: None,
            model_filter_edit: Box::default(),
            file_filter_edit: Box::default(),
            auto_compact_edit: Box::default(),
            instructions_edit: Box::default(),
            compact_instructions_edit: Box::default(),
            reset_handoff_edit: Box::default(),
            auth_prompt_edit: Box::default(),
            custom_prov_name_edit: Box::default(),
            custom_prov_url_edit: Box::default(),
            custom_prov_key_edit: Box::default(),
            budget_edit: Box::default(),
            ext_search_edit: Box::default(),
            ext_tab: 0,
            ext_state_filter: 0,
            ext_setting_edits: HashMap::new(),
            ext_setting_drafts: HashMap::new(),
            ext_confirm_toggle: None,
            memory_new_edit: Box::default(),
            memory_scope: "project".to_string(),
            schedule_when_edit: Box::default(),
            schedule_compact_before: false,
            hook_name_edit: Box::default(),
            hook_instructions_edit: Box::default(),
            pi_sessions_search_edit: Box::default(),
            pi_sessions_ui: Box::default(),
            browser_url_edit: Box::default(),
            pip_edit: Box::default(),
            surface_pending: HashMap::new(),
            surface_pending_until: HashMap::new(),
            surface_busy: HashMap::new(),
            surface_error: HashMap::new(),
            surface_text_edits: HashMap::new(),
            surface_confirm: None,
            design: Box::default(),
            widgets: Box::default(),
            widget_scope: None,
            widget_index: Box::default(),
            panes: Box::default(),
            sidebar_pane: PaneState::new(312.0).range(220.0, 480.0),
            inspector_pane: PaneState::new(460.0).range(280.0, 960.0),
            active_resize: None,
            diff_state: Box::new(DiffState::new(Vec::new())),
            diff_cache_key: None,
            autocomplete_idx: 0,
            quiet_expanded: false,
            sidebar_limit: 24,
            reviewing: None,
            transcript_limit: 36,
            cmd_tx,
            event_rx,
            now_secs: 0.0,
            app: Box::new(app),
            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            session_index: None,
            alt_held: false,
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            worktree_remove_busy: None,
            worktree_remove_dirty: None,
            change_folder_session: None,
            undo_dismiss_seen: Vec::new(),
            cleanup_ui: Box::default(),
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            find: FindState::default(),
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            trust_deferred_folders: HashSet::new(),
            trust_requested_for: HashMap::new(),
            trust_load_error: HashMap::new(),
            trust_saving: None,
            topbar_more_menu: None,
            // ── lane: composer.send ───────────────────────────────────────────
            //    composer.send: add new items at the end of this lane.
            // ── end of composer.send lane header ──
            pending_attachments: SessionAttachments::default(),
            sending_messages: HashMap::new(),
            retry_requests: HashMap::new(),
            started_shells: Vec::new(),
            // ── lane: composer.queue ──────────────────────────────────────────
            //    composer.queue: add new items at the end of this lane.
            // ── end of composer.queue lane header ──
            queue_interrupt_pending: None,
            // ── lane: composer.input ──────────────────────────────────────────
            //    composer.input: add new items at the end of this lane.
            // ── end of composer.input lane header ──
            autocomplete_hide_slash: false,
            autocomplete_hidden_mention: None,
            composer_input: Box::default(),
            autocomplete_files: Box::default(),
            // ── lane: composer.slash ──────────────────────────────────────────
            //    composer.slash: add new items at the end of this lane.
            // ── end of composer.slash lane header ──
            slash_keep_text: false,
            pending_clipboard: None,
            // ── lane: transcript.view ─────────────────────────────────────────
            //    transcript.view: add new items at the end of this lane.
            // ── end of transcript.view lane header ──
            image_fetch_failed: HashSet::new(),
            image_auto_requested: std::sync::Mutex::new(HashSet::new()),
            code_copied: None,
            code_expanded: HashSet::new(),
            reply_selection: None,
            pip_quote: None,
            pane_scroll: std::cell::RefCell::new(HashMap::new()),
            transcript_places: Box::default(),
            transcript_motion: Box::default(),
            // ── lane: transcript.tools ────────────────────────────────────────
            //    transcript.tools: add new items at the end of this lane.
            // ── end of transcript.tools lane header ──
            pending_scroll_to_entry: None,
            // ── lane: transcript.cards ────────────────────────────────────────
            //    transcript.cards: add new items at the end of this lane.
            // ── end of transcript.cards lane header ──
            // ── lane: transcript.live ─────────────────────────────────────────
            //    transcript.live: add new items at the end of this lane.
            // ── end of transcript.live lane header ──
            live_clock_anchor: std::cell::Cell::new(None),
            live_run_starts: std::cell::RefCell::new(HashMap::new()),
            live_why_expanded: HashMap::new(),
            live_last_tick_sec: None,
            live_retry_inflight: HashSet::new(),
            live_turn_exit: std::cell::RefCell::new(HashMap::new()),
            live_resync_asked: false,
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            providers_search_edit: Box::default(),
            providers_subagent_search_edit: Box::default(),
            providers_subagent_filter: 0,
            provider_refresh_loading: false,
            provider_refresh_result: None,
            provider_refresh_error: None,
            provider_refresh_errors: HashMap::new(),
            custom_prov: Box::default(),
            provider_page: Default::default(),
            subagent_extra_rows: 0,
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            updates: crate::ui::overlays_parity::UpdatesUiState::default(),
            app_update: Box::default(),
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            usage_spend_ui: crate::ui::sheets_settings::UsageSpendUiState::default(),
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            schedules_ui: Box::default(),
            memory_ui: Box::default(),
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            hook_create_signed: true,
            hook_create_anyone: false,
            hook_create_target_pip: false,
            hook_creating: false,
            hook_fresh_id: None,
            hook_fresh_rotated: false,
            hook_editing_id: None,
            hook_edit_instructions: Box::default(),
            hook_edit_saving_id: None,
            hook_confirm_rotate_id: None,
            hook_rotating_id: None,
            hook_confirm_remove_id: None,
            watch_confirm_anyone_id: None,
            watch_confirm_remove_id: None,
            background_ui: Box::default(),
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            activity_running_board_loaded_visit: false,
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            changes_revert_pending: HashMap::new(),
            changes_inspector_width: 0.0,
            changes_folded_dirs: HashSet::new(),
            changes_ui_gen: std::rc::Rc::new(std::cell::Cell::new(0)),
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            last_peeks_sent: None,
            file_viewer_wrap: HashMap::new(),
            file_viewer_ui_gen: std::rc::Rc::new(std::cell::Cell::new(0)),
            files_tree_expanded: HashMap::new(),
            files_tree_ui_gen: std::rc::Rc::new(std::cell::Cell::new(0)),
            file_viewer_preview: Box::default(),
            file_viewer_jump_gen: 0,
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            account_ui: Box::default(),
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            theme_ui: Box::default(),
            settings_ws: Box::default(),
            model_picker: None,
            launcher_shell: None,
            session_hold: Box::default(),
            pip_float: Box::default(),
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            ext_notices: Box::default(),
            classifier_hub: Box::default(),
            setup: Box::default(),
            // ── lane: extensions.gallery ──────────────────────────────────────
            //    extensions.gallery: add new items at the end of this lane.
            // ── end of extensions.gallery lane header ──
            gallery_ui: Box::default(),
            // ── lane: extensions.relay ────────────────────────────────────────
            //    extensions.relay: add new items at the end of this lane.
            // ── end of extensions.relay lane header ──
            relay_ui: Box::default(),
            // ── lane: extensions.sandbox ──────────────────────────────────────
            //    extensions.sandbox: add new items at the end of this lane.
            // ── end of extensions.sandbox lane header ──
            sandbox_ui: Box::default(),
            // ── lane: extensions.hush ────────────────────────────────────────
            //    extensions.hush: add new items at the end of this lane.
            // ── end of extensions.hush lane header ──
            hush_ui: Box::default(),
            // ── lane: design ──────────────────────────────────────────────────
            //    design: add new items at the end of this lane.
            // ── end of design lane header ──
            // ── lane: agy ─────────────────────────────────────────────────────
            //    agy: add new items at the end of this lane.
            // ── end of agy lane header ──
            // ── lane: pip_voice ───────────────────────────────────────────────
            //    pip_voice: add new items at the end of this lane.
            // ── end of pip_voice lane header ──
            dictation: Box::default(),
            assistant: Box::default(),
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            notify: crate::notify::NotifyCenter::new(std::sync::Arc::new(
                crate::notify::FakeNotifier::new(),
            )),
            window_focused: true,
            visibility_sent: None,
            notify_sessions_rev: 0,
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
            server_compat_dismissed: None,
            leaving_server: None,
            awaiting_switch: false,
            prefs_saver: if demo_mode || cfg!(test) {
                prefs_saver::PrefsSaver::disabled()
            } else {
                prefs_saver::PrefsSaver::new_default()
            },
            kept: Box::default(),
            connect_url_origin: None,
            connect_token_origin: None,
            connect_token_hint: false,
            local_start_try: false,
            saved_server_url: None,
            fallback_saved_url: None,
            fallback_saved_kept: false,
        };
        st.connect_url_origin = pp_state::normalize_origin(&st.connect_url_edit.text);
        if !demo_mode && !cfg!(test) {
            st.view_cache.dir = pp_state::view_cache::default_view_cache_dir();
        }

        if !demo_mode && !cfg!(test) {
            st.hydrate_from_prefs(LocalPrefs::load());
            st.sync_app_update_checks();
        }
        st
    }

    /// Hydrates desktop state from a loaded [`LocalPrefs`] snapshot.
    pub fn hydrate_from_prefs(&mut self, prefs: LocalPrefs) {
        self.load_kept_prefs(&prefs);
        if let Some(builtin) = ThemeLook::from_id(&prefs.look) {
            self.app.look = builtin;
            self.theme_ui.server_look = None;
        } else {
            let id = prefs.look.trim();
            self.app.look = ThemeLook::Pocket;
            self.theme_ui.server_look = (!id.is_empty()).then(|| id.to_string());
        }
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
        self.app.font_size = pp_state::conversation_text_size(prefs.font_size);
        self.theme_ui.text_size_edit = None;
        self.app.set_pinned_sessions(prefs.pinned_sessions);
        self.ask_drafts = prefs.ask_drafts;
        self.ask_other_drafts = prefs.ask_other_drafts;
        self.session_inspectors = prefs
            .session_inspector_tabs
            .into_iter()
            .filter_map(|(id, tab)| {
                inspector_tab_from_id(&tab).map(|tab| (id, tab))
            })
            .collect();
        self.rail_pins = prefs
            .rail_pins
            .into_iter()
            .filter(|id| is_rail_pin_id(id))
            .collect();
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
        // SEC-01: an earlier access choice is not restored; the server says its mode in `hello`.
        // Lanes: a package appends new items only at the end of its own lane.
        // ── lane: sessions.list ───────────────────────────────────────────
        //    sessions.list: add new items at the end of this lane.
        // ── end of sessions.list lane header ──
        // ── lane: sessions.actions ────────────────────────────────────────
        //    sessions.actions: add new items at the end of this lane.
        // ── end of sessions.actions lane header ──
        // ── lane: sessions.find ───────────────────────────────────────────
        //    sessions.find: add new items at the end of this lane.
        // ── end of sessions.find lane header ──
        // ── lane: conversation ────────────────────────────────────────────
        //    conversation: add new items at the end of this lane.
        // ── end of conversation lane header ──
        // ── lane: composer.send ───────────────────────────────────────────
        //    composer.send: add new items at the end of this lane.
        // ── end of composer.send lane header ──
        // ── lane: composer.queue ──────────────────────────────────────────
        //    composer.queue: add new items at the end of this lane.
        // ── end of composer.queue lane header ──
        // ── lane: composer.input ──────────────────────────────────────────
        //    composer.input: add new items at the end of this lane.
        // ── end of composer.input lane header ──
        self.composer_input
            .load_legacy_drafts(self.app.drafts.clone(), prefs.draft_quotes);
        // ── lane: composer.slash ──────────────────────────────────────────
        //    composer.slash: add new items at the end of this lane.
        // ── end of composer.slash lane header ──
        // ── lane: transcript.view ─────────────────────────────────────────
        //    transcript.view: add new items at the end of this lane.
        // ── end of transcript.view lane header ──
        // ── lane: transcript.tools ────────────────────────────────────────
        //    transcript.tools: add new items at the end of this lane.
        // ── end of transcript.tools lane header ──
        // ── lane: transcript.cards ────────────────────────────────────────
        //    transcript.cards: add new items at the end of this lane.
        // ── end of transcript.cards lane header ──
        // ── lane: transcript.live ─────────────────────────────────────────
        //    transcript.live: add new items at the end of this lane.
        // ── end of transcript.live lane header ──
        // ── lane: settings.providers ──────────────────────────────────────
        //    settings.providers: add new items at the end of this lane.
        // ── end of settings.providers lane header ──
        // ── lane: settings.server ─────────────────────────────────────────
        //    settings.server: add new items at the end of this lane.
        // ── end of settings.server lane header ──
        self.app_update.check_enabled = prefs.check_app_updates;
        // ── lane: settings.usage ──────────────────────────────────────────
        //    settings.usage: add new items at the end of this lane.
        // ── end of settings.usage lane header ──
        // ── lane: tools.memory_schedules ──────────────────────────────────
        //    tools.memory_schedules: add new items at the end of this lane.
        // ── end of tools.memory_schedules lane header ──
        // ── lane: tools.hooks_background ──────────────────────────────────
        //    tools.hooks_background: add new items at the end of this lane.
        // ── end of tools.hooks_background lane header ──
        // ── lane: boards.running ──────────────────────────────────────────
        //    boards.running: add new items at the end of this lane.
        // ── end of boards.running lane header ──
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        // ── lane: panels.changes ──────────────────────────────────────────
        //    panels.changes: add new items at the end of this lane.
        // ── end of panels.changes lane header ──
        // ── lane: panels.files_browser ────────────────────────────────────
        //    panels.files_browser: add new items at the end of this lane.
        // ── end of panels.files_browser lane header ──
        // ── lane: people ──────────────────────────────────────────────────
        //    people: add new items at the end of this lane.
        // ── end of people lane header ──
        // ── lane: appearance ──────────────────────────────────────────────
        //    appearance: add new items at the end of this lane.
        // ── end of appearance lane header ──
        self.app.quote_reply = prefs.quote_reply;
        self.app.ask_pip_quote = prefs.ask_pip_quote;
        self.app.quote_style = prefs.quote_style;
        self.app.topbar_layout = prefs.topbar_layout;
        self.app.places_layout = prefs.places_layout;
        self.app.reply_layout = prefs.reply_layout;
        self.app.status_order = prefs.status_order;
        self.app.status_hidden = prefs.status_hidden;
        self.show_hidden_folders = prefs.show_hidden_folders;
        self.always_default_folder = prefs.always_default_folder;
        self.app.tiling = prefs.tiling;
        self.app.wallpaper = prefs.wallpaper;
        self.app.show_session_tabs = prefs.show_session_tabs;
        self.peeks_enabled = prefs.peeks;
        self.app.sidebar_folded = prefs.sidebar_folded;
        self.app.session_details = prefs.session_details;
        self.app.group_by_workspace = prefs.group_by_workspace;
        self.app.fold_activity = prefs.fold_activity;
        self.app.motion = prefs.motion;
        self.app.tool_calls = prefs.tool_calls;
        self.app.folded_lessons = prefs.folded_lessons;
        self.app.wait_for_updates = prefs.wait_for_updates;
        self.app.pip_mode = prefs.pip_mode;
        self.app.code_ligatures = prefs.code_ligatures;
        self.pip_float.size = prefs.pip_floating_size;
        self.pip_float.offset = prefs.pip_floating_offset;
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        self.ext_notices
            .load_from_prefs(&prefs.dismissed_extension_notices);
        self.app.composer_order = prefs.composer_order;
        self.app.composer_hidden = prefs.composer_hidden;
        // ── lane: extensions.gallery ──────────────────────────────────────
        //    extensions.gallery: add new items at the end of this lane.
        // ── end of extensions.gallery lane header ──
        // ── lane: extensions.relay ────────────────────────────────────────
        //    extensions.relay: add new items at the end of this lane.
        // ── end of extensions.relay lane header ──
        // ── lane: extensions.sandbox ──────────────────────────────────────
        //    extensions.sandbox: add new items at the end of this lane.
        // ── end of extensions.sandbox lane header ──
        // ── lane: design ──────────────────────────────────────────────────
        //    design: add new items at the end of this lane.
        // ── end of design lane header ──
        // ── lane: agy ─────────────────────────────────────────────────────
        //    agy: add new items at the end of this lane.
        // ── end of agy lane header ──
        // ── lane: pip_voice ───────────────────────────────────────────────
        //    pip_voice: add new items at the end of this lane.
        // ── end of pip_voice lane header ──
        self.app.assistant_mode = prefs.assistant_mode;
        self.app.assistant_speak = prefs.assistant_speak;
        self.app.assistant_shortcut = prefs
            .assistant_shortcut
            .clone()
            .filter(pp_state::AssistantShortcut::is_valid);
        // ── lane: notify ──────────────────────────────────────────────────
        //    notify: add new items at the end of this lane.
        // ── end of notify lane header ──
        self.app.notify_prefs = prefs.notify;
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
    }

    /// Snapshots current desktop state into a [`LocalPrefs`] value.
    /// Drafts of waiting ask cards that may be saved: no secret fields, only live approvals
    /// (P-111; web `keptAsks` in `web/transcript-approvals.js`).
    fn ask_drafts_for_prefs(&self) -> (AskDraftMap, AskDraftMap) {
        let mut live: HashMap<String, Vec<String>> = HashMap::new();
        let mut secret_fields: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        for room in self.app.rooms.values() {
            for approval in &room.approvals {
                live.entry(approval.id.clone()).or_default();
                if let Some(form) = approval.parsed_form() {
                    for field in form.fields {
                        if field.secret {
                            secret_fields
                                .entry(approval.id.clone())
                                .or_default()
                                .insert(field.name);
                        }
                    }
                }
            }
        }
        let filter = |source: &HashMap<String, HashMap<String, String>>| {
            source
                .iter()
                .filter(|(id, _)| live.contains_key(*id))
                .filter_map(|(id, fields)| {
                    let secrets = secret_fields.get(id);
                    let kept: HashMap<String, String> = fields
                        .iter()
                        .filter(|(name, _)| !secrets.is_some_and(|s| s.contains(*name)))
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect();
                    (!kept.is_empty()).then(|| (id.clone(), kept))
                })
                .collect::<HashMap<_, _>>()
        };
        (filter(&self.ask_drafts), filter(&self.ask_other_drafts))
    }

    /// Whether shortcut `id` is pinned to the rail (P-040, `isRailPinned`).
    pub fn is_rail_pinned(&self, id: &str) -> bool {
        self.rail_pins.iter().any(|each| each == id)
    }

    /// Pins or unpins shortcut `id` on the rail, keeping pin order (P-040, `toggleRailPin`).
    pub fn toggle_rail_pin(&mut self, id: &str) {
        if !is_rail_pin_id(id) {
            return;
        }
        if let Some(pos) = self.rail_pins.iter().position(|each| each == id) {
            self.rail_pins.remove(pos);
        } else {
            self.rail_pins.push(id.to_string());
        }
        self.save_prefs();
    }

    /// Remembers the inspector tab of `conversation` as the newest kept one (P-044).
    pub(crate) fn remember_inspector(&mut self, conversation: ConversationId, tab: pp_state::InspectorTab) {
        self.session_inspectors.retain(|(id, _)| *id != conversation);
        self.session_inspectors.push((conversation, tab));
        const KEPT: usize = 200;
        if self.session_inspectors.len() > KEPT {
            let drop = self.session_inspectors.len() - KEPT;
            self.session_inspectors.drain(..drop);
        }
    }

    /// The inspector tab kept for `conversation`, if it has one (P-044).
    pub(crate) fn kept_inspector(
        &self,
        conversation: ConversationId,
    ) -> Option<pp_state::InspectorTab> {
        self.session_inspectors
            .iter()
            .rev()
            .find(|(id, _)| *id == conversation)
            .map(|(_, tab)| *tab)
    }

    fn inspector_tabs_for_prefs(&self) -> Vec<(ConversationId, String)> {
        let mut pairs = self.session_inspectors.clone();
        if let Some(active) = self.app.active_session
            && matches!(
                self.app.inspector,
                pp_state::InspectorTab::Files
                    | pp_state::InspectorTab::Changes
                    | pp_state::InspectorTab::Browser
                    | pp_state::InspectorTab::People
                    | pp_state::InspectorTab::Design
            )
        {
            pairs.retain(|(id, _)| *id != active);
            pairs.push((active, self.app.inspector));
        }
        pairs
            .into_iter()
            .rev()
            .take(200)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|(id, tab)| (id, inspector_tab_id(tab).to_string()))
            .collect()
    }

    pub fn to_local_prefs(&self) -> LocalPrefs {
        let pinned_sessions = self.unscoped_pinned_for_prefs();
        let mut favorite_models: Vec<String> = self.app.favorite_models.iter().cloned().collect();
        favorite_models.sort();
        let viewed_diff_files = self.unscoped_viewed_for_prefs();
        let (drafts, draft_quotes) = self.drafts_for_prefs();
        let look = if !self.has_safe_live_scope()
            && let Some(server_look) = self
                .theme_ui
                .server_look
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
        {
            server_look.to_string()
        } else {
            self.app.look.id().to_string()
        };
        LocalPrefs {
            look,
            theme_id: self.theme_id.clone(),
            density: self.app.density,
            column_width: self.app.column_width,
            thinking_mode: self.app.thinking_mode,
            font_size: pp_state::conversation_text_size(self.app.font_size),
            pinned_sessions,
            favorite_models,
            viewed_diff_files,
            work_cleared_at: self.app.work_cleared_at.clone(),
            drafts,
            draft_quotes,
            // X-154: the flat list names no conversation and no person, so no scope can
            // recall it (web `person-storage.js` drops such records too); the scoped `history`
            // replaces it.
            sent_history: Vec::new(),
            tag_filter: self.app.tag_filter.clone(),
            sidebar_width: Some(self.sidebar_pane.width()),
            inspector_width: Some(self.inspector_pane.width()),
            presentation_mode: self.presentation_mode.clone(),
            // X-68 / SEC-01: access mode belongs to the running server and is never persisted.
            access_mode: None,
            scopes: self.kept_scopes_for_prefs(),
            diff_layout: Some(kept_prefs::diff_layout_name(self.app.diff_layout).to_string()),
            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            // ── lane: composer.send ───────────────────────────────────────────
            //    composer.send: add new items at the end of this lane.
            // ── end of composer.send lane header ──
            // ── lane: composer.queue ──────────────────────────────────────────
            //    composer.queue: add new items at the end of this lane.
            // ── end of composer.queue lane header ──
            // ── lane: composer.input ──────────────────────────────────────────
            //    composer.input: add new items at the end of this lane.
            // ── end of composer.input lane header ──
            // ── lane: composer.slash ──────────────────────────────────────────
            //    composer.slash: add new items at the end of this lane.
            // ── end of composer.slash lane header ──
            // ── lane: transcript.view ─────────────────────────────────────────
            //    transcript.view: add new items at the end of this lane.
            // ── end of transcript.view lane header ──
            // ── lane: transcript.tools ────────────────────────────────────────
            //    transcript.tools: add new items at the end of this lane.
            // ── end of transcript.tools lane header ──
            // ── lane: transcript.cards ────────────────────────────────────────
            //    transcript.cards: add new items at the end of this lane.
            // ── end of transcript.cards lane header ──
            // ── lane: transcript.live ─────────────────────────────────────────
            //    transcript.live: add new items at the end of this lane.
            // ── end of transcript.live lane header ──
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            check_app_updates: self.app_update.check_enabled,
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            quote_reply: self.app.quote_reply,
            ask_pip_quote: self.app.ask_pip_quote,
            quote_style: self.app.quote_style,
            topbar_layout: self.app.topbar_layout.clone(),
            places_layout: self.app.places_layout.clone(),
            reply_layout: self.app.reply_layout.clone(),
            status_order: self.app.status_order.clone(),
            status_hidden: self.app.status_hidden.clone(),
            show_hidden_folders: self.show_hidden_folders,
            always_default_folder: self.always_default_folder,
            ask_drafts: self.ask_drafts_for_prefs().0,
            ask_other_drafts: self.ask_drafts_for_prefs().1,
            session_inspector_tabs: self.inspector_tabs_for_prefs(),
            rail_pins: self.rail_pins.clone(),
            tiling: self.app.tiling,
            wallpaper: self.app.wallpaper,
            show_session_tabs: self.app.show_session_tabs,
            peeks: self.peeks_enabled,
            sidebar_folded: self.app.sidebar_folded,
            session_details: self.app.session_details,
            group_by_workspace: self.app.group_by_workspace,
            fold_activity: self.app.fold_activity,
            motion: self.app.motion,
            tool_calls: self.app.tool_calls,
            folded_lessons: self.app.folded_lessons,
            wait_for_updates: self.app.wait_for_updates,
            pip_mode: self.app.pip_mode,
            code_ligatures: self.app.code_ligatures,
            pip_floating_size: self.pip_float.size,
            pip_floating_offset: self.pip_float.offset,
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            dismissed_extension_notices: self.ext_notices.to_prefs(),
            composer_order: self.app.composer_order.clone(),
            composer_hidden: self.app.composer_hidden.clone(),
            // ── lane: extensions.gallery ──────────────────────────────────────
            //    extensions.gallery: add new items at the end of this lane.
            // ── end of extensions.gallery lane header ──
            // ── lane: extensions.relay ────────────────────────────────────────
            //    extensions.relay: add new items at the end of this lane.
            // ── end of extensions.relay lane header ──
            // ── lane: extensions.sandbox ──────────────────────────────────────
            //    extensions.sandbox: add new items at the end of this lane.
            // ── end of extensions.sandbox lane header ──
            // ── lane: design ──────────────────────────────────────────────────
            //    design: add new items at the end of this lane.
            // ── end of design lane header ──
            // ── lane: agy ─────────────────────────────────────────────────────
            //    agy: add new items at the end of this lane.
            // ── end of agy lane header ──
            // ── lane: pip_voice ───────────────────────────────────────────────
            //    pip_voice: add new items at the end of this lane.
            // ── end of pip_voice lane header ──
            assistant_mode: self.app.assistant_mode,
            assistant_speak: self.app.assistant_speak,
            assistant_shortcut: self.app.assistant_shortcut.clone(),
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            notify: self.app.notify_prefs,
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
        }
    }

    /// Marks local preferences dirty and wakes the debounced background saver (ST-13, X-98).
    /// No-op in demo/headless scene mode; the UI thread never writes the file.
    pub fn save_prefs(&self) {
        if self.app.demo_mode || !self.prefs_saver.is_enabled() {
            return;
        }
        self.note_kept_saved();
        self.prefs_saver.mark_dirty(self.to_local_prefs());
    }

    /// Writes any text queued by a slash command (such as `/copy`, P-136) to Rune's clipboard.
    pub(crate) fn flush_pending_clipboard(&mut self, tx: &mut rune::Tx) -> bool {
        if let Some(text) = self.pending_clipboard.take() {
            tx.copy(text);
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub(crate) fn set_prefs_saver_for_test(
        &mut self,
        debounce: std::time::Duration,
        sink: prefs_saver::PrefsSaveSink,
    ) {
        self.prefs_saver = prefs_saver::PrefsSaver::with_sink(debounce, sink);
    }

    /// Selects a theme by ID (including `"desktop"` for Omarchy live theme sync),
    /// updates desktop theme polling, and persists preferences. The look stays: as the web
    /// app's `chooseTheme`, a palette changes only the colors.
    pub fn select_theme_id(&mut self, theme_id: impl Into<String>) {
        let id = theme_id.into();
        let is_desktop = id == "desktop";
        if !is_desktop && let Some((idx, _)) = palette_by_id(&id) {
            self.app.palette_index = idx;
        }
        self.theme_id = id;
        self.app.preview_palette_id = None;
        self.last_synced_palette_index = self.app.palette_index;
        self.send_command(BackendCommand::SetDesktopThemePolling {
            enabled: is_desktop,
        });
        if is_desktop {
            self.send_command(BackendCommand::LoadDesktopTheme);
        }
        self.save_prefs();
    }

    pub fn palette_spec(&self) -> PocketPaletteSpec {
        PocketTheme::from_state(self).spec
    }

    /// Compact hashable version tuple covering all visual/theme/reading settings for `rune::memo`.
    pub fn theme_memo_key(&self) -> (PocketPaletteSpec, u32, u8, u8, u8, bool, u64) {
        let theme = PocketTheme::from_state(self);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        theme.stamp.hash(&mut hasher);
        self.app.tiling.hash(&mut hasher);
        self.app.wallpaper.hash(&mut hasher);
        self.app.motion.hash(&mut hasher);
        self.app.folded_lessons.hash(&mut hasher);
        self.app.diff_layout.label().hash(&mut hasher);
        if let Some((id, until)) = &self.code_copied
            && self.now_secs < *until
        {
            id.hash(&mut hasher);
        }
        if !self.code_expanded.is_empty() {
            let mut xor = 0u64;
            for id in &self.code_expanded {
                let mut ih = std::collections::hash_map::DefaultHasher::new();
                id.hash(&mut ih);
                xor ^= ih.finish();
            }
            (self.code_expanded.len(), xor).hash(&mut hasher);
        }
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
        let mut changed = self.end_connect_try_if_closed();

        // Expire transient code-bar "Copied" feedback (X-30, 1.2 s).
        if self
            .code_copied
            .as_ref()
            .is_some_and(|(_, until)| self.now_secs >= *until)
        {
            self.code_copied = None;
            changed = true;
        }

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

        changed |= self.finish_svg_rasters();
        changed |= self.update_reply_images();
        let mut drained = Vec::new();
        if let Some(rx) = &self.event_rx {
            while let Ok(ev) = rx.try_recv() {
                drained.push(ev);
            }
        }
        for ev in drained {
            if self.backend_event_changes_nothing(&ev) {
                continue;
            }
            changed |= self.take_backend_event_changed(ev);
        }
        self.save_prefs_if_kept_changed();
        changed
    }

    /// An event that would leave the state as it is (X-246). The Background sheet asks for the
    /// job list every 3 s; the same list again must not count as a change for `poll`.
    fn backend_event_changes_nothing(&self, ev: &BackendEvent) -> bool {
        match ev {
            BackendEvent::Server(ServerEvent::BackgroundLoaded {
                conversation_id,
                tasks,
            }) => self
                .app
                .rooms
                .get(conversation_id)
                .is_some_and(|room| room.background == *tasks),
            _ => false,
        }
    }

    /// Applies one event of the worker. After Connect to another server, it drops the events of
    /// the old server until another server says `connected`; a `connected` or `hello` that starts
    /// another server or person also forgets this window's server state (ST-14, TR-12).
    pub fn take_backend_event(&mut self, ev: BackendEvent) {
        let _ = self.take_backend_event_changed(ev);
    }

    fn take_backend_event_changed(&mut self, ev: BackendEvent) -> bool {
        let mut changed = self.end_connect_try_if_closed();
        if let Some(left) = &self.leaving_server {
            match &ev {
                BackendEvent::Server(ServerEvent::Connected { url }) => {
                    if pp_state::normalize_server_url(url) == *left {
                        // A late reconnect of the old server's stream.
                        return changed;
                    }
                    self.leaving_server = None;
                    self.awaiting_switch = false;
                    changed = true;
                }
                BackendEvent::Server(ServerEvent::Notice(_)) if self.awaiting_switch => {
                    return changed;
                }
                BackendEvent::Server(
                    ServerEvent::Reconnecting { .. }
                    | ServerEvent::Disconnected { .. }
                    | ServerEvent::Closing
                    | ServerEvent::Notice(_),
                )
                | BackendEvent::ConnectionStarted { .. }
                | BackendEvent::ConnectProbeFailed { .. }
                | BackendEvent::LocalStartFailed { .. }
                | BackendEvent::SavedServerChanged { .. }
                | BackendEvent::SavedServerFallback { .. }
                | BackendEvent::DetectedServerAccess { .. }
                | BackendEvent::AccessModeSwitched { .. }
                | BackendEvent::AccessModeError { .. }
                | BackendEvent::AccessSwitchEnded { .. } => {}
                _ => return changed,
            }
        }
        let other_server = match &ev {
            BackendEvent::Server(ServerEvent::Connected { url }) => {
                pp_state::starts_other_server(&self.app, url)
            }
            BackendEvent::Server(ServerEvent::Hello(hello))
            | BackendEvent::SessionHello { hello, .. } => {
                pp_state::is_other_person(&self.app, &hello.user.id)
            }
            _ => false,
        };
        if other_server {
            self.forget_server_scope();
            changed = true;
        }
        changed | self.apply_backend_event_changed(ev)
    }

    /// Forgets what this window keeps of one server: the `AppState` part
    /// ([`pp_state::reset_server_scope`]) and the desktop caches and views of its sessions. Keeps
    /// the look, the layout, and the local prefs; saves the draft of the open session first.
    pub fn forget_server_scope(&mut self) {
        if self.app.active_session.is_some() {
            self.save_current_draft();
        }
        self.stash_kept_scope();
        pp_state::reset_server_scope(&mut self.app);
        self.widget_scope = None;
        *self.widgets = Default::default();
        *self.widget_index = Default::default();
        self.close_all_panes();
        // The sheet closes below, with every overlay of the old server.
        self.workspace_draft = None;
        self.quiet_expanded = false;
        self.forget_server_notices();
        self.composer_edit.replace_text("");
        self.pip_edit.clear();
        self.pip_float.pending_questions.clear();
        self.pip_quote = None;
        self.pip_float.open = false;
        self.pip_float.drag_origin = None;
        self.pip_float.board_return_session = None;
        self.pip_float.board_return_active = false;
        self.pip_float.pending_board_open = false;
        self.pip_float.focus_wanted = false;
        self.pip_float.return_focus_wanted = false;
        self.notes_drafts.clear();
        self.notes_saving = None;
        self.view_cache.stale.clear();
        self.stop_dictation(true);
        self.dictation.hush_status = None;
        self.close_assistant();
        self.assistant.pippen_status = None;
        self.hush_ui.pippen_status = None;
        self.hush_ui.pippen_loading = false;
        self.hush_ui.pippen_busy = false;
        self.hush_ui.pippen_error = None;
        self.hush_ui.pippen_confirm_remove = false;
        self.hush_ui.assistant_setup = None;
        self.overlay = None;
        self.decoded_images.clear();
        self.svg_rasters.clear();
        self.reset_reply_images();
        self.image_requests_inflight.clear();
        self.image_fetch_failed.clear();
        if let Ok(mut asked) = self.image_auto_requested.lock() {
            asked.clear();
        }
        self.browser_frame_meta.clear();
        self.browser_frame_rev = self.browser_frame_rev.wrapping_add(1);
        self.workspace_board = None;
        self.team_bar_open.clear();
        self.team_bar_show_finished.clear();
        self.team_bar_stop_confirm = None;
        self.subagents_board_selected = None;
        self.ask_drafts.clear();
        self.ask_other_drafts.clear();
        self.find_loading_history = false;
        self.highlighted_entry_id = None;
        self.scroll_to_entry_id = None;
        self.pending_scroll_to_entry = None;
        self.transcript_places.clear();
        self.transcript_motion.clear();
        self.lightbox_image_key = None;
        self.artifact_viewer = None;
        self.artifact_contents.clear();
        self.agy_run_viewer = None;
        self.agy_expanded_steps.clear();
        self.agy_step_diffs.clear();
        self.agy_stop_armed = false;
        self.agy_runs_requested.clear();
        self.ask_someone_requested.clear();
        self.cleanup_plan = None;
        self.cleanup_job = None;
        *self.cleanup_ui = Default::default();
        *self.gallery_ui = Default::default();
        *self.relay_ui = Default::default();
        *self.sandbox_ui = Default::default();
        *self.classifier_hub = Default::default();
        self.forget_setup();
        *self.hush_ui = Default::default();
        self.usage_spend_ui = Default::default();
        self.invite_qr_pixels = None;
        self.tag_edit_ids.clear();
        self.undo_archive_ids.clear();
        self.exported_markdown_preview = None;
        self.last_seen_sent.clear();
        self.ext_setting_edits.clear();
        self.ext_setting_drafts.clear();
        self.ext_confirm_toggle = None;
        self.model_picker = None;
        self.surface_pending.clear();
        self.surface_pending_until.clear();
        self.surface_busy.clear();
        self.surface_error.clear();
        self.surface_text_edits.clear();
        self.surface_confirm = None;
        *self.design = DesignStudioState::default();
        self.diff_cache_key = None;
        self.diff_selected_idx = 0;
        self.pending_attachments = SessionAttachments::default();
        self.sending_messages.clear();
        self.retry_requests.clear();
        self.changes_revert_pending.clear();
        self.last_peeks_sent = None;
        self.last_left_session = None;
        self.peek_slots.borrow_mut().clear();
        *self.peek_visibility = Default::default();
        self.file_viewer_wrap.clear();
        self.file_viewer_preview.clear();
        self.queue_interrupt_pending = None;
        self.autocomplete_idx = 0;
        self.autocomplete_hide_slash = false;
        self.autocomplete_hidden_mention = None;
        self.reset_history_browsing();
    }

    /// Sends an `AppAction` to the background worker and applies responsive optimistic updates.
    fn switch_session_inspector(&mut self, next: Option<ConversationId>) {
        if self.app.active_session == next {
            return;
        }
        self.reset_design_selection();
        let prev_tab = self.app.inspector;
        if !inspector_is_session_panel(prev_tab) {
            return;
        }
        if let Some(prev) = self.app.active_session {
            self.remember_inspector(prev, prev_tab);
        }
        let next_tab = next
            .and_then(|cid| self.kept_inspector(cid))
            .unwrap_or(pp_state::InspectorTab::None);
        self.app.inspector = next_tab;
        self.leave_inspector_tab(prev_tab, next_tab);
        match next_tab {
            pp_state::InspectorTab::Subagents => {
                self.send_command(BackendCommand::LoadSubagentsBoard);
                self.send_command(BackendCommand::SubscribeSubagents { on: true });
            }
            pp_state::InspectorTab::Running => {
                self.send_command(BackendCommand::LoadRunningBoard);
            }
            pp_state::InspectorTab::Pip => {
                self.dispatch(AppAction::TogglePip(true));
            }
            _ => {}
        }
        self.save_prefs();
    }

    pub fn dispatch(&mut self, action: AppAction) {
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.apply_local_fallback(&action);
            return;
        }

        // Optimistic UI feedback where appropriate
        match &action {
            AppAction::Connect { url, token } => {
                // ST-14: another server shows none of the old one's sessions, and the old one's
                // late answers are dropped until the new one says `connected`.
                let left = pp_state::normalize_server_url(&self.app.server_url);
                self.leaving_server = None;
                self.awaiting_switch = false;
                self.app.connect_keeps_current = false;
                if pp_state::normalize_server_url(url) != left {
                    self.forget_server_scope();
                    self.leaving_server = Some(left);
                    self.awaiting_switch = true;
                }
                self.app.server_url = url.clone();
                self.app.server_token = token.clone();
                self.set_pending_connect_token(url, token);
                self.app.connection = ConnectionStatus::Connecting { url: url.clone() };
            }
            AppAction::SpawnLocalServer => {
                // The local server can be the one that was left: its events are its own.
                self.leaving_server = None;
                self.awaiting_switch = false;
                self.app.pending_connect_token = None;
                self.app.pending_token_found = false;
                self.app.connect_trial = None;
                self.app.connect_error = None;
                if self.app.connection.is_connected() && self.app.connection_id.is_some() {
                    // X-161: a connection works. It stays, with its sessions, until the local
                    // server answers; the Connect dialog shows the start and its Cancel.
                    self.app.connect_keeps_current = true;
                    self.local_start_try = true;
                    self.reset_settings_workspace_if_open();
                    self.app.active_modal = Some(ActiveModal::Connect);
                } else {
                    self.app.connect_keeps_current = false;
                    self.local_start_try = false;
                    self.app.server_token.clear();
                    self.app.connection = ConnectionStatus::Discovering;
                    self.app
                        .push_connection_notice("info", "Starting local Pi Pocket server…");
                }
            }
            AppAction::SwitchSession(id) => {
                let prev = self.app.active_session;
                let changed = prev != *id;
                self.switch_session_inspector(*id);
                self.save_current_draft();
                self.app.active_session = *id;
                if changed {
                    if prev.is_some() {
                        self.last_left_session = prev;
                    }
                    self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
                    self.app.people_quote = None;
                }
                self.app.follow_open_session();
                if let Some(cid) = *id {
                    self.app.seen_clock.opened(cid);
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
                self.view_cache_on_switch(prev, *id);
                self.load_current_draft();
                self.sync_notes_editor();
                self.sync_diff_state();
            }
            AppAction::RespondApproval { approval_id, allow } => {
                self.remove_answered_approval(approval_id);
                self.app.push_notice(
                    "info",
                    if *allow {
                        "Approval allowed"
                    } else {
                        "Approval denied"
                    },
                );
            }
            AppAction::SubscribePeeks(ids) => {
                self.last_peeks_sent = Some(normalized_peek_ids(ids));
            }
            AppAction::LoadChanges(id) => {
                if let Some(room) = self.app.rooms.get_mut(id)
                    && room.changes_error.take().is_some()
                {
                    self.bump_changes_ui();
                }
            }
            _ => {}
        }

        // Board shares the ordinary picker and slash commands. Classify the target, not
        // the visible panel: a regular session can be configured underneath floating PiP.
        let action = match action {
            AppAction::Configure {
                id,
                model,
                thinking_level,
                cwd: None,
            } if self.is_pip_target(id) => AppAction::ConfigurePip {
                id,
                model,
                thinking_level,
            },
            other => other,
        };
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(BackendCommand::App(action));
        }
    }

    /// Whether the connected server sends peeks (`server.peeks` in web `peeksWanted`).
    pub(crate) fn supports_peeks(&self) -> bool {
        self.app.server_meta.peeks
            || self
                .app
                .server_meta
                .extra
                .get("peeks")
                .and_then(|v| v.as_bool())
                == Some(true)
    }

    fn remove_answered_approval(&mut self, approval_id: &str) {
        for room in self.app.rooms.values_mut() {
            room.approvals.retain(|a| a.id != approval_id);
        }
        for sess in &mut self.app.sessions {
            if let Some(ask) = sess.approval.take_if(|a| a.id == approval_id) {
                // More calls behind this one keep the session in Needs you (X-85).
                sess.waiting = ask.count > 1;
            }
        }
        for peek in self.app.peeks.values_mut() {
            peek.approvals.retain(|a| a.id != approval_id);
        }
        self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
        self.app.peeks_rev = self.app.peeks_rev.wrapping_add(1);
    }

    fn apply_local_fallback(&mut self, action: &AppAction) {
        match action {
            AppAction::SwitchSession(id) => {
                let prev = self.app.active_session;
                let changed = prev != *id;
                self.switch_session_inspector(*id);
                self.save_current_draft();
                self.app.active_session = *id;
                if changed {
                    if prev.is_some() {
                        self.last_left_session = prev;
                    }
                    self.app.sessions_rev = self.app.sessions_rev.wrapping_add(1);
                    self.app.people_quote = None;
                }
                self.app.follow_open_session();
                if let Some(cid) = *id {
                    self.app.seen_clock.opened(cid);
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
                self.view_cache_on_switch(prev, *id);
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
                            presentation: None,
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
                self.remove_answered_approval(approval_id);
                self.app.push_notice(
                    "info",
                    if *allow {
                        "Approved command"
                    } else {
                        "Denied command"
                    },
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
            AppAction::ConfigurePip {
                id,
                model,
                thinking_level,
            } => {
                self.apply_local_fallback(&AppAction::Configure {
                    id: *id,
                    model: model.clone(),
                    thinking_level: thinking_level.clone(),
                    cwd: None,
                });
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
            AppAction::SendChat {
                id,
                text,
                quote_entry_id,
            } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    let quote = quote_entry_id.map(|entry_id| {
                        let excerpt = room
                            .entries
                            .get(&entry_id)
                            .map(full_entry_markdown)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("Entry #{entry_id}"));
                        pp_protocol::types::ChatQuote {
                            entry_id,
                            text: excerpt,
                        }
                    });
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
                        quote,
                    });
                }
            }
            AppAction::TogglePin { id, entry_id } => {
                if let Some(room) = self.app.rooms.get_mut(id) {
                    if let Some(pos) = room.pins.iter().position(|p| p.entry_id == Some(*entry_id))
                    {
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
            AppAction::ToggleReaction {
                id,
                entry_id,
                emoji,
            } => {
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
                if self.notes_saving.as_ref().is_some_and(|(cid, _)| cid == id) {
                    self.notes_saving = None;
                    self.notes_drafts.remove(id);
                    self.sync_notes_editor();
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
                self.reset_settings_workspace_if_open();
                self.app.active_modal = None;
                self.select_session(next_id);
            }
            AppAction::Connect { url, token } => {
                self.app.server_url = url.clone();
                self.app.server_token = token.clone();
                self.app.pending_connect_token = None;
                self.app
                    .push_notice("warning", "Network worker inactive in demo mode");
            }
            _ => {}
        }
    }

    /// Opens a rich desktop overlay (mapping `ModelPicker`/`Shortcuts` cleanly onto existing modals).
    pub fn open_overlay(&mut self, ov: Overlay) {
        self.reset_settings_workspace_if_open();
        let was_agy = matches!(self.overlay, Some(Overlay::AgyRunView));
        let now_agy = matches!(ov, Overlay::AgyRunView);
        if was_agy && !now_agy {
            self.agy_stop_armed = false;
            self.send_command(BackendCommand::StopAgyPolling);
        }
        let picker_already_open =
            self.app.active_modal == Some(ActiveModal::ModelPicker) && self.model_picker.is_some();
        if ov != Overlay::ModelPicker || !picker_already_open {
            self.model_picker = None;
        }
        match ov {
            Overlay::ModelPicker => {
                self.overlay = None;
                self.app.active_modal = Some(ActiveModal::ModelPicker);
                if !picker_already_open {
                    crate::ui::overlays::init_model_picker_state(self);
                } else if let Some(picker) = self.model_picker.as_mut() {
                    // Ctrl+M expands an open menu without losing the search or staged choice.
                    picker.quick = None;
                }
            }
            Overlay::Shortcuts => {
                self.overlay = None;
                self.app.active_modal = Some(ActiveModal::Shortcuts);
            }
            Overlay::AgyDefaults => {
                self.app.active_modal = None;
                self.overlay = Some(Overlay::AgyDefaults);
                self.reset_agy_defaults_sheet();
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
        if matches!(self.overlay, Some(Overlay::Trust))
            && let Some(cid) = self.app.active_session
        {
            self.maybe_load_trust(cid, true);
        }
    }

    pub(crate) fn restore_extension_setting_edit(&mut self, slug: &str, name: &str, secret: bool) {
        let Some(schema) = self.app.extension_settings.get(slug) else {
            return;
        };
        let text = match schema.values.get(name) {
            Some(serde_json::Value::String(s)) if !secret => s.clone(),
            Some(serde_json::Value::Number(n)) if !secret => n.to_string(),
            _ => String::new(),
        };
        self.ext_setting_edits
            .insert(format!("{slug}:{name}"), TextEdit::new(&text));
    }

    pub fn sync_extension_setting_edits(&mut self, slug: &str) {
        if let Some(schema) = self.app.extension_settings.get(slug).cloned() {
            for field in &schema.fields {
                self.restore_extension_setting_edit(slug, &field.name, field.secret.unwrap_or(false));
            }
            self.ext_setting_drafts.remove(slug);
        }
        if slug == AGY_SETTINGS_SLUG || slug == "pocket-antigravity" {
            self.sync_agy_defaults_from_schema();
        }
    }

    /// Drops each pending surface value that the surface's revision has reached (P-112,
    /// `prunePending` in `web/surfaces-model.js`).
    pub(crate) fn prune_surface_pending(&mut self) {
        let mut latest: HashMap<String, u64> = HashMap::new();
        for room in self.app.rooms.values() {
            for (sid, surf) in &room.surfaces {
                latest.insert(sid.clone(), surf.rev);
            }
        }
        let pending = &mut self.surface_pending;
        let untils = &mut self.surface_pending_until;
        pending.retain(|sid, paths| {
            if let Some(&rev) = latest.get(sid) {
                paths.retain(|path, _| {
                    untils
                        .get(sid)
                        .and_then(|m| m.get(path))
                        .is_none_or(|&until| rev < until)
                });
                if let Some(m) = untils.get_mut(sid) {
                    m.retain(|path, &mut until| paths.contains_key(path) && rev < until);
                }
                !paths.is_empty()
            } else if let Some(m) = untils.get(sid) {
                paths.retain(|path, _| !m.contains_key(path));
                !paths.is_empty()
            } else {
                true
            }
        });
        untils.retain(|_, m| !m.is_empty());
    }

    /// Marks `key` busy on surface `surface_id` (P-112).
    pub(crate) fn set_surface_busy(&mut self, surface_id: &str, key: &str) {
        self.surface_busy
            .entry(surface_id.to_string())
            .or_default()
            .insert(key.to_string());
    }

    /// Whether a surface request for `key` is on its way (P-112).
    pub(crate) fn surface_is_busy(&self, surface_id: &str, key: &str) -> bool {
        self.surface_busy
            .get(surface_id)
            .is_some_and(|keys| keys.contains(key))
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
        let text = existing
            .map(pp_state::format_token_count)
            .unwrap_or_default();
        self.auto_compact_edit.replace_text(&text);
    }

    pub fn apply_scene(&mut self, scene: &str) {
        self.workspace_board = None;
        self.overlay = None;
        self.model_picker = None;
        self.surface_pending.clear();
        self.surface_pending_until.clear();
        self.surface_busy.clear();
        self.surface_error.clear();
        self.surface_confirm = None;
        self.team_bar_open.clear();
        self.team_bar_show_finished.clear();
        self.transcript_motion.clear();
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
                    cwd: format!("/home/user/Development/project-{}", i % 9),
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

    /// Requests `GET /api/c/:id/trust` when the owner is viewing a live session whose current
    /// folder has not been loaded yet (or when `force` is true, as when opening `/trust`).
    pub fn maybe_load_trust(&mut self, conv_id: ConversationId, force: bool) {
        if self.cmd_tx.is_none() || self.app.demo_mode {
            return;
        }
        let Some(room) = self.app.rooms.get(&conv_id) else {
            return;
        };
        if !trust_available(self, room) {
            return;
        }
        let cwd = effective_room_cwd(room);
        if cwd.is_empty() {
            return;
        }
        let already_known = !force
            && (self
                .trust_requested_for
                .get(&conv_id)
                .is_some_and(|prev| prev == cwd)
                || room
                    .project_trust
                    .as_ref()
                    .is_some_and(|(for_cwd, _)| for_cwd == cwd));
        if already_known {
            return;
        }
        self.trust_requested_for.insert(conv_id, cwd.to_string());
        self.trust_load_error.remove(&conv_id);
        self.send_command(BackendCommand::LoadTrust { id: conv_id });
    }

    /// Submits an owner trust choice (`POST /api/c/:id/trust`) unless a save is already in flight.
    pub fn set_project_trust(&mut self, conv_id: ConversationId, choice: TrustChoice) {
        if self.trust_saving == Some(conv_id) {
            return;
        }
        self.trust_saving = Some(conv_id);
        self.send_command(BackendCommand::SetTrust {
            id: conv_id,
            choice,
        });
    }

    /// Hides the trust bar for `folder` in this window/tab until restart ("Not now", P-050).
    pub fn defer_project_trust(&mut self, folder: String) {
        self.trust_deferred_folders.insert(folder);
    }

    /// Returns `true` when `entry_id` is already loaded and drawable in `conv_id`'s transcript.
    pub(crate) fn room_has_loaded_entry(&self, conv_id: ConversationId, entry_id: u64) -> bool {
        self.app.rooms.get(&conv_id).is_some_and(|room| {
            if room.entries.contains_key(&entry_id) {
                let start = pp_state::loaded_from(room);
                if !room.order[..start].contains(&entry_id) {
                    return true;
                }
            }
            room.history_entries.iter().any(|e| e.id() == entry_id)
        })
    }

    /// Highlights `entry_id` and scrolls to it once loaded, fetching history around it if needed (P-095).
    pub fn jump_to_transcript_entry(&mut self, conv_id: ConversationId, entry_id: u64) {
        self.highlighted_entry_id = Some(entry_id);
        if self.room_has_loaded_entry(conv_id, entry_id) {
            self.pending_scroll_to_entry = None;
            self.scroll_to_entry_id = Some(entry_id);
        } else {
            self.scroll_to_entry_id = None;
            self.pending_scroll_to_entry = Some((conv_id, entry_id));
            self.send_command(BackendCommand::LoadEarlierHistory {
                id: conv_id,
                before: None,
                around: Some(entry_id),
                until: None,
            });
        }
    }

    /// Finishes a pending history jump after `ServerEvent::HistoryLoaded` is applied (P-095).
    pub(crate) fn on_history_loaded_scroll(
        &mut self,
        conv_id: ConversationId,
        around: Option<u64>,
    ) {
        let Some((pending_cid, pending_eid)) = self.pending_scroll_to_entry else {
            return;
        };
        if pending_cid != conv_id {
            return;
        }
        if self.room_has_loaded_entry(conv_id, pending_eid) {
            self.pending_scroll_to_entry = None;
            if self.app.active_session == Some(conv_id) {
                self.scroll_to_entry_id = Some(pending_eid);
            }
        } else if around == Some(pending_eid) {
            self.pending_scroll_to_entry = None;
        }
    }
}

/// Active working directory of `room` (`agent.cwd` when present, else `header.cwd`).
pub(crate) fn effective_room_cwd(room: &RoomState) -> &str {
    if !room.agent.cwd.is_empty() {
        room.agent.cwd.as_str()
    } else {
        room.header.cwd.as_str()
    }
}

/// Whether `conv_id`'s worktree has been released (checked on both room header and session list).
pub(crate) fn is_worktree_released(s: &DesktopState, conv_id: ConversationId) -> bool {
    s.app
        .rooms
        .get(&conv_id)
        .is_some_and(|r| r.header.worktree_released.is_some())
        || s.app
            .session_by_id(conv_id)
            .is_some_and(|sess| sess.worktree_released.is_some())
}

/// Only the owner decides project trust, and not after a worktree has been released (`web/trust.js:17`).
pub(crate) fn trust_available(s: &DesktopState, room: &RoomState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner") && !is_worktree_released(s, room.header.id)
}

/// Loaded [`ProjectTrust`] for `room`, only when it matches `room`'s current folder (`web/trust.js:37`).
pub(crate) fn current_trust(room: &RoomState) -> Option<&ProjectTrust> {
    let cwd = effective_room_cwd(room);
    if cwd.is_empty() {
        return None;
    }
    room.project_trust
        .as_ref()
        .and_then(|(for_cwd, info)| (for_cwd == cwd).then_some(info))
}

/// Formats skill names as `"deploy, review, and 3 more"` (`web/trust.js:78`).
pub(crate) fn format_skill_names(skills: &[NamedSkill], most: usize) -> String {
    if skills.len() <= most {
        return skills
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
    }
    let head = skills[..most]
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    format!("{head}, and {} more", skills.len() - most)
}

/// Formats the confirmation toast after `POST /api/c/:id/trust` (`web/trust.js:109-129`).
pub(crate) fn format_trust_notice(
    choice: TrustChoice,
    info: &ProjectTrust,
    home: Option<&str>,
) -> String {
    if !info.trusted {
        return "Not trusted: project model defaults and its own skills stay off. /trust changes that."
            .to_string();
    }
    let where_str = if choice == TrustChoice::TrustParent {
        let parent = info.parent.as_deref().unwrap_or(&info.folder);
        format!(
            "{} and the folders in it",
            pp_state::paths::short_path(parent, home)
        )
    } else {
        "this project".to_string()
    };
    let skills = if !info.skills.is_empty() {
        format!(
            " Pi has its skills from now on: {}.",
            format_skill_names(&info.skills, 3)
        )
    } else {
        String::new()
    };
    let defaults = if info.settings {
        " Project model defaults apply only to later new sessions; this session will not change."
    } else {
        ""
    };
    format!("Trusted {where_str}.{skills}{defaults}")
}


fn inspector_is_session_panel(tab: pp_state::InspectorTab) -> bool {
    use pp_state::InspectorTab;
    matches!(
        tab,
        InspectorTab::None
            | InspectorTab::Files
            | InspectorTab::Changes
            | InspectorTab::Browser
            | InspectorTab::People
            | InspectorTab::Design
    )
}

fn inspector_tab_id(tab: pp_state::InspectorTab) -> &'static str {
    use pp_state::InspectorTab;
    match tab {
        InspectorTab::None => "none",
        InspectorTab::Files => "files",
        InspectorTab::Changes => "changes",
        InspectorTab::People => "people",
        InspectorTab::Peeks => "peeks",
        InspectorTab::Subagents => "subagents",
        InspectorTab::Running => "running",
        InspectorTab::Browser => "browser",
        InspectorTab::Pip => "pip",
        InspectorTab::Design => "design",
    }
}

fn inspector_tab_from_id(id: &str) -> Option<pp_state::InspectorTab> {
    use pp_state::InspectorTab;
    Some(match id {
        "none" => InspectorTab::None,
        "files" => InspectorTab::Files,
        "changes" => InspectorTab::Changes,
        "people" => InspectorTab::People,
        "peeks" => InspectorTab::Peeks,
        "subagents" => InspectorTab::Subagents,
        "running" => InspectorTab::Running,
        "browser" => InspectorTab::Browser,
        "pip" => InspectorTab::Pip,
        "design" => InspectorTab::Design,
        _ => return None,
    })
}


/// The shortcut ids that can be pinned to the rail (`web/rail-pins.js`).
pub(crate) const RAIL_PIN_IDS: &[&str] = &[
    "core:running",
    "core:subagents",
    "core:pip",
    "core:peeks",
    "core:extensions",
    "core:all-artifacts",
    "core:widgets",
];

fn is_rail_pin_id(id: &str) -> bool {
    RAIL_PIN_IDS.contains(&id)
}

/// Runtime + persisted geometry state for Floating PiP and Board mode (`web/pip.js`, `web/pip-window.js`).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct PipFloatState {
    /// Whether the floating corner/sheet PiP window is currently open over the workspace.
    pub open: bool,
    /// Remembered floating PiP `(width, height)` in points (persisted in `LocalPrefs`).
    /// Never overwritten when a smaller viewport clamps the rendered size.
    pub size: Option<(f32, f32)>,
    /// Remembered drag offset `(dx, dy)` from the bottom-right corner anchor in points.
    /// Clamped into the viewport at render time without clobbering the saved preference.
    pub offset: Option<(f32, f32)>,
    /// Live in-progress drag/resize origin `(width, height, dx, dy)` so cancelled drags restore.
    pub drag_origin: Option<(f32, f32, f32, f32)>,
    /// Session open before PiP Board took the main pane (`None` means Home).
    pub board_return_session: Option<ConversationId>,
    /// True when PiP Board was opened via PiP controls so closing restores `board_return_session`.
    pub board_return_active: bool,
    /// Waiting for server `PipUpdated`/`PipView` id so we can open PiP Board once it arrives.
    pub pending_board_open: bool,
    pending_questions: Vec<(history::PersonScope, String)>,
    /// Request focus on PiP's composer input after floating PiP opens.
    pub focus_wanted: bool,
    /// Request focus return to the workspace composer after floating PiP closes.
    pub return_focus_wanted: bool,
}

impl DesktopState {
    /// PiP's conversation id, if known from `pip_status` or `pip_room`.
    pub(crate) fn pip_conversation_id(&self) -> Option<ConversationId> {
        self.app
            .pip_status
            .as_ref()
            .map(|p| p.id)
            .filter(|id| *id > 0)
            .or_else(|| {
                self.app
                    .pip_room
                    .as_ref()
                    .map(|r| r.header.id)
                    .filter(|&id| id > 0)
            })
            .or_else(|| {
                self.app.active_session.filter(|id| {
                    *id > 0
                        && self
                            .app
                            .rooms
                            .get(id)
                            .is_some_and(|room| room.header.pip == Some(true))
                })
            })
    }

    /// True when PiP's own conversation is open in the main session pane (Board / full view)
    /// with no workspace board over it (`web/pip.js` `pipBoard`).
    pub(crate) fn is_pip_board_open(&self) -> bool {
        if self.workspace_board.is_some() {
            return false;
        }
        let Some(active) = self.app.active_session else {
            return false;
        };
        self.is_pip_target(active)
    }

    pub(crate) fn is_pip_target(&self, id: ConversationId) -> bool {
        self.app
            .rooms
            .get(&id)
            .is_some_and(|r| r.header.pip == Some(true))
            || self.pip_conversation_id() == Some(id)
    }

    /// True when PiP is visible in any placement: floating window, docked inspector tab, or Board.
    pub(crate) fn is_pip_shown(&self) -> bool {
        self.pip_float.open
            || self.app.inspector == pp_state::InspectorTab::Pip
            || self.is_pip_board_open()
    }

    /// True when PiP's compact panel is open (either floating overlay or docked inspector tab).
    pub(crate) fn is_pip_panel_open(&self) -> bool {
        self.pip_float.open || self.app.inspector == pp_state::InspectorTab::Pip
    }

    /// Ensures `pip_id` exists in `self.app.rooms` marked `header.pip = Some(true)` and selects it
    /// in the main session pane.
    pub(crate) fn open_pip_conversation_in_main(&mut self, pip_id: ConversationId) {
        if !self.app.rooms.contains_key(&pip_id) {
            let mut room = self.app.pip_room.as_deref().cloned().unwrap_or_default();
            room.header.id = pip_id;
            if room.header.title.trim().is_empty() {
                room.header.title = "PiP".to_string();
            }
            room.header.pip = Some(true);
            self.app.rooms.insert(pip_id, room);
        } else if let Some(room) = self.app.rooms.get_mut(&pip_id) {
            room.header.pip = Some(true);
        }
        self.workspace_board = None;
        self.select_session(pip_id);
        if self.app.active_session == Some(pip_id) && !self.pip_edit.text.is_empty() {
            let existing = &self.composer_edit.text;
            let merged = if existing.is_empty() {
                self.pip_edit.text.clone()
            } else {
                format!("{existing}\n\n{}", self.pip_edit.text)
            };
            self.pip_edit.clear();
            self.composer_edit.replace_text(&merged);
            self.save_current_draft();
        }
    }

    fn take_board_draft(&mut self, id: ConversationId) {
        if self.app.active_session != Some(id) && !self.draft_for(id).is_empty() {
            let words = self.composer_input.expand(id, self.draft_for(id));
            self.append_pip_words(&words);
            self.composer_input.clear_pastes(id);
            self.set_draft_for(id, String::new());
        }
    }

    /// Opens PiP as the floating overlay window over the workspace (`web/pip.js` `"floating"`).
    pub(crate) fn open_pip_floating(&mut self) {
        if self.app.launcher_open {
            self.close_launcher(false);
        }
        // Never show PiP in both floating overlay and docked inspector at once.
        if self.app.inspector == pp_state::InspectorTab::Pip {
            self.app.inspector = pp_state::InspectorTab::None;
        }
        self.pip_float.pending_board_open = false;
        self.pip_float.return_focus_wanted = false;
        let was_open = self.pip_float.open;
        self.pip_float.open = true;
        if let Some(id) = self.pip_conversation_id() {
            self.take_board_draft(id);
        }
        self.pip_float.focus_wanted = true;
        if !was_open {
            self.dispatch(AppAction::TogglePip(true));
        }
    }

    /// Opens PiP as a full conversation in the main session pane (`web/pip.js` `"board"`).
    /// When `keep_modal` is true (switching modes from Appearance), keeps the open modal above it.
    pub(crate) fn open_pip_board(&mut self, keep_modal: bool) {
        if self.app.launcher_open {
            self.close_launcher(false);
        }
        if !keep_modal {
            self.reset_settings_workspace_if_open();
            self.app.active_modal = None;
            self.overlay = None;
        }
        if !self.is_pip_board_open() {
            self.pip_float.board_return_session = self.app.active_session;
            self.pip_float.board_return_active = true;
        }
        let had_panel = self.pip_float.open || self.app.inspector == pp_state::InspectorTab::Pip;
        self.pip_float.open = false;
        self.pip_float.drag_origin = None;
        if self.app.inspector == pp_state::InspectorTab::Pip {
            self.app.inspector = pp_state::InspectorTab::None;
        }
        self.stop_pip_dictation_if_closed();
        if let Some(pip_id) = self.pip_conversation_id() {
            self.pip_float.pending_board_open = false;
            if had_panel {
                self.dispatch(AppAction::TogglePip(false));
            }
            self.open_pip_conversation_in_main(pip_id);
        } else {
            // Ask server to create/report PiP id; `sync_pip_after_server_event` finishes opening.
            self.pip_float.pending_board_open = true;
            self.dispatch(AppAction::TogglePip(true));
        }
    }

    fn run_pip_command(&mut self, arg: &str) {
        let shown = self.is_pip_shown();
        if !shown {
            self.open_pip();
        }
        if arg.is_empty() {
            return;
        }
        let scope = self.current_person_scope();
        self.pip_float
            .pending_questions
            .push((scope, arg.to_owned()));
        if !self.app.demo_mode && self.cmd_tx.as_ref().is_none_or(|tx| tx.is_closed()) {
            self.restore_pending_pip();
        } else if let Some(id) = self.pip_conversation_id() {
            self.flush_pending_pip(id);
        } else if self.app.demo_mode {
            self.restore_pending_pip();
        } else if shown {
            self.dispatch(AppAction::TogglePip(true));
        }
    }

    fn flush_pending_pip(&mut self, id: ConversationId) {
        let scope = self.current_person_scope();
        for (owner, question) in std::mem::take(&mut self.pip_float.pending_questions) {
            if owner == scope {
                crate::ui::sheets_tools::send_pip_message(
                    self,
                    id,
                    question,
                    false,
                    pp_state::SendMode::Steer,
                );
            }
        }
    }

    fn restore_pending_pip(&mut self) {
        let scope = self.current_person_scope();
        let mut restored = false;
        for (owner, question) in std::mem::take(&mut self.pip_float.pending_questions) {
            if owner == scope {
                if self.is_pip_board_open()
                    && let Some(id) = self.app.active_session
                {
                    self.restore_words(id, true, &question);
                    self.save_prefs();
                } else {
                    self.append_pip_words(&question);
                }
                restored = true;
            }
        }
        if restored {
            self.app
                .push_notice("error", "PiP is not ready. Your message is in PiP’s box.");
        }
    }

    fn append_pip_words(&mut self, words: &str) {
        let previous = &self.pip_edit.text;
        let next = if previous.is_empty() {
            words.to_owned()
        } else {
            format!("{previous}\n\n{words}")
        };
        self.pip_edit.replace_text(&next);
    }

    /// Opens PiP according to `Appearance → PiP` (`Floating` or `Board`).
    pub(crate) fn open_pip(&mut self) {
        match self.app.pip_mode {
            pp_state::PipMode::Floating => self.open_pip_floating(),
            pp_state::PipMode::Board => self.open_pip_board(false),
        }
    }

    /// Closes PiP from whichever placement it currently occupies (floating, docked, or Board).
    pub(crate) fn close_pip(&mut self) {
        self.restore_pending_pip();
        self.pip_float.pending_board_open = false;
        self.pip_float.drag_origin = None;
        self.pip_float.focus_wanted = false;

        if self.is_pip_board_open() {
            let return_to = self.pip_float.board_return_session.take();
            let active_return = self.pip_float.board_return_active;
            self.pip_float.board_return_active = false;
            let cur = self.app.active_session;
            if let Some(prev_id) = return_to
                && Some(prev_id) != cur
            {
                self.select_session(prev_id);
            } else if active_return || cur.is_some() {
                self.close_workspace_board();
                self.dispatch(AppAction::SwitchSession(None));
            }
        }

        if self.pip_float.open {
            self.pip_float.open = false;
            self.pip_float.return_focus_wanted = true;
            self.surface_pending.remove("__pip__:panel");
            self.stop_pip_dictation_if_closed();
            if self.app.inspector != pp_state::InspectorTab::Pip {
                self.dispatch(AppAction::TogglePip(false));
            }
        }

        if self.app.inspector == pp_state::InspectorTab::Pip {
            self.open_inspector(pp_state::InspectorTab::Pip);
        }
    }

    /// Toggles PiP open or closed according to `Appearance → PiP` (`Alt+A`, rail button).
    pub(crate) fn toggle_pip(&mut self) {
        if self.is_pip_shown() {
            self.close_pip();
        } else {
            self.open_pip();
        }
    }

    /// Moves an open floating PiP panel into the docked inspector tab (`InspectorTab::Pip`).
    pub(crate) fn dock_pip_in_inspector(&mut self) {
        self.pip_float.open = false;
        self.pip_float.drag_origin = None;
        self.pip_float.focus_wanted = false;
        if self.app.inspector != pp_state::InspectorTab::Pip {
            self.open_inspector(pp_state::InspectorTab::Pip);
        }
    }

    /// Updates `Appearance → PiP` (`Floating` or `Board`) and moves an open PiP to the new place,
    /// matching `web/pip.js:244-270`.
    pub(crate) fn set_pip_mode(&mut self, mode: pp_state::PipMode) {
        if self.app.pip_mode == mode {
            return;
        }
        self.app.pip_mode = mode;
        self.save_prefs();

        match mode {
            pp_state::PipMode::Board if self.pip_float.open => {
                self.open_pip_board(true);
            }
            pp_state::PipMode::Floating if self.is_pip_board_open() => {
                let board = self.app.active_session;
                self.close_pip();
                if let Some(id) = board {
                    self.take_board_draft(id);
                }
                self.open_pip_floating();
            }
            _ => {}
        }
    }

    /// Completes a pending Board open once the server reports PiP's id, and closes PiP if the
    /// server disabled PiP in Extensions (`web/pip.js:225-282`).
    pub(crate) fn sync_pip_after_server_event(&mut self, is_hello: bool) {
        if is_hello && !self.app.demo_mode && !self.app.server_meta.pip {
            self.restore_pending_pip();
            if self.pip_float.open || self.is_pip_board_open() || self.pip_float.pending_board_open
            {
                self.close_pip();
            }
            return;
        }
        if let Some(id) = self.pip_conversation_id() {
            if self.is_pip_panel_open() {
                self.take_board_draft(id);
            }
            self.flush_pending_pip(id);
        }
        if self.pip_float.pending_board_open
            && self.app.pip_mode == pp_state::PipMode::Board
            && let Some(pip_id) = self.pip_conversation_id()
        {
            self.pip_float.pending_board_open = false;
            self.open_pip_conversation_in_main(pip_id);
            if !self.is_pip_panel_open() {
                self.dispatch(AppAction::TogglePip(false));
            }
        }
    }
}
