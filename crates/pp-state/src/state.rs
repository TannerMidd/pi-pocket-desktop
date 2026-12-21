use std::collections::{HashMap, HashSet};

use pp_protocol::types::{
    AgentConfigView, AgyRunSummary, ApprovalRequest, ArtifactOverviewEntry, AskSomeoneQuestion,
    BackgroundTaskItem, BranchStatus, BranchesResponse, BrowserConsoleEntry, BrowserServerItem,
    BrowserState, ChangesResponse, ChatMessage, ClassifierModelOption, ClientBlock, ClientEntry,
    ClientLiveUpdate, ConversationHeader, ConversationId, ConversationStats, CustomProviderRow,
    DesktopTheme, ExtensionSettingsSchema, ExtensionsResponse, FileViewResponse, FsBrowseResponse,
    GalleryIndexResponse, GalleryUpdatePreview, GoalState, GuardStatus, HeldItem, HooksResponse,
    InboxItem, InviteResponse, MemoryView, ModelRef, ModelSummary, NotesEvent, NoticeLink,
    PeekSummary, PersonSummary, PiCliSessionItem, PinItem, PipStatus, PlanState, PresencePerson,
    ProjectTrust, PromptTemplate, ProviderRow, RunningBoard, ScheduleItem, ServerMeta,
    SessionArtifact, SessionListItem, SharesResponse, SpendSummary, SubagentBoardEntry,
    SubagentSummary, SurfaceView, TurnsState, UpdatesStatus, UsageSnapshot, UserInfo, WatchState,
    WorktreePreview,
};
use serde_json::Value;

use crate::priority::{Priority, SeenClock, Slot};
use crate::themes::{ColumnWidth, Density, PaletteDef, ThemeLook, ThinkingMode, palette_at};

/// Live server connection lifecycle state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConnectionStatus {
    #[default]
    Disconnected,
    Discovering,
    Connecting {
        url: String,
    },
    Connected {
        url: String,
    },
    Reconnecting {
        url: String,
        attempt: u32,
        reason: String,
    },
    Error {
        message: String,
    },
}

impl ConnectionStatus {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::Discovering => "Discovering",
            Self::Connecting { .. } => "Connecting",
            Self::Connected { .. } => "Connected",
            Self::Reconnecting { .. } => "Reconnecting",
            Self::Error { .. } => "Error",
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Connecting { url } | Self::Connected { url } | Self::Reconnecting { url, .. } => {
                Some(url.as_str())
            }
            Self::Disconnected | Self::Discovering | Self::Error { .. } => None,
        }
    }
}

/// Top-level navigation destinations in the left icon rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RailDestination {
    #[default]
    Sessions,
    Activity,
    Tools,
    Account,
}

impl RailDestination {
    pub const ALL: &'static [RailDestination] = &[
        RailDestination::Sessions,
        RailDestination::Activity,
        RailDestination::Tools,
        RailDestination::Account,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sessions => "Sessions",
            Self::Activity => "Activity",
            Self::Tools => "Tools",
            Self::Account => "Account",
        }
    }
}

/// Filter tabs in the sessions sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Priority,
    Recent,
    Folders,
    Archived,
}

impl SidebarTab {
    pub const ALL: &'static [SidebarTab] = &[
        SidebarTab::Priority,
        SidebarTab::Recent,
        SidebarTab::Folders,
        SidebarTab::Archived,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Priority => "Priority",
            Self::Recent => "Recent",
            Self::Folders => "Folders",
            Self::Archived => "Archived",
        }
    }
}

/// Right-hand inspector drawer tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    None,
    Files,
    Changes,
    People,
    Peeks,
    Subagents,
    Running,
    Browser,
    Pip,
    Design,
}

impl InspectorTab {
    pub fn is_open(self) -> bool {
        self != Self::None
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Closed",
            Self::Files => "Files",
            Self::Changes => "Changes",
            Self::People => "People",
            Self::Peeks => "Peeks",
            Self::Subagents => "Subagents",
            Self::Running => "Running",
            Self::Browser => "Browser",
            Self::Pip => "PiP",
            Self::Design => "Design",
        }
    }
}

/// Subtabs inside the People inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeopleTab {
    #[default]
    Chat,
    Notes,
    Pins,
}

impl PeopleTab {
    pub const ALL: &'static [PeopleTab] = &[PeopleTab::Chat, PeopleTab::Notes, PeopleTab::Pins];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Notes => "Notes",
            Self::Pins => "Pins",
        }
    }
}

/// Message delivery mode when submitting to a busy session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SendMode {
    #[default]
    Steer,
    FollowUp,
    Interrupt,
}

impl SendMode {
    pub const ALL: &'static [SendMode] =
        &[SendMode::Steer, SendMode::FollowUp, SendMode::Interrupt];

    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Steer => "steer",
            Self::FollowUp => "followUp",
            Self::Interrupt => "interrupt",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Steer => "Steer",
            Self::FollowUp => "Follow-up",
            Self::Interrupt => "Interrupt",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Steer => Self::FollowUp,
            Self::FollowUp => Self::Interrupt,
            Self::Interrupt => Self::Steer,
        }
    }
}

/// Modal dialogs layered above the desktop workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    ModelPicker,
    NewSession,
    Appearance,
    Connect,
    BranchPicker,
    Shortcuts,
    ContextInfo,
    Settings,
    Providers,
    UsageSpend,
    Extensions,
    Memory,
    Schedules,
    Background,
    Artifacts,
    Hooks,
    Notifications,
    Relay,
    Sandbox,
    Hush,
    PiSessions,
    SessionInstructions,
    CompactCustom,
    ResetHandoff,
    SessionMenu,
}

/// Default notice lifetimes in seconds, matching `pi-pocket/web/notices.js`.
pub const NOTICE_INFO_TTL_SECS: f64 = 4.5;
pub const NOTICE_ACTION_TTL_SECS: f64 = 7.0;
pub const NOTICE_ERROR_TTL_SECS: f64 = 9.0;
/// Minimum remaining lifetime after unhovering a held notice (`notices.js:62`).
pub const NOTICE_RESUME_MIN_SECS: f64 = 1.0;

/// Returns whether a notice level is treated as an error for TTL and retention capping.
pub fn is_error_notice_level(level: &str) -> bool {
    let lower = level.to_ascii_lowercase();
    lower.contains("err") || lower == "danger"
}

/// Computes the web-parity auto-dismiss lifetime (in seconds) for a notice.
pub fn notice_life_secs(level: &str, has_action: bool) -> f64 {
    if is_error_notice_level(level) {
        NOTICE_ERROR_TTL_SECS
    } else if has_action {
        NOTICE_ACTION_TTL_SECS
    } else {
        NOTICE_INFO_TTL_SECS
    }
}

/// Exact port of `kept()` in `pi-pocket/web/notices.js:36-46`:
/// keeps at most the 2 newest errors and up to `3 - errors.len()` newest other unlabeled
/// notices, while preserving any labeled action notice (e.g. Undo) in original order.
fn keep_bounded_notices(notices: Vec<UiNotice>) -> Vec<UiNotice> {
    let keep_errors: HashSet<u64> = notices
        .iter()
        .filter(|n| is_error_notice_level(&n.level))
        .rev()
        .take(2)
        .map(|n| n.id)
        .collect();
    let other_cap = 3usize.saturating_sub(keep_errors.len());
    let keep_others: HashSet<u64> = notices
        .iter()
        .filter(|n| !n.has_action() && !is_error_notice_level(&n.level))
        .rev()
        .take(other_cap)
        .map(|n| n.id)
        .collect();
    notices
        .into_iter()
        .filter(|n| n.has_action() || keep_errors.contains(&n.id) || keep_others.contains(&n.id))
        .collect()
}

/// Infers a replacement group for unlabeled `"info"` notices so repeated status updates
/// of the same kind replace each other instead of stacking.
fn info_notice_kind(message: &str) -> Option<String> {
    let trimmed = message.trim();
    if trimmed == "Copied" || trimmed.starts_with("Copied ") {
        return Some("copied".to_string());
    }
    if trimmed.starts_with("Compacting") || trimmed.starts_with("Compacted") {
        return Some("compact".to_string());
    }
    if trimmed.starts_with("Restored ") {
        return Some("restored".to_string());
    }
    if trimmed.starts_with("Jumped to ") {
        return Some("jumped".to_string());
    }
    if trimmed == "Notes saved" || trimmed.starts_with("Saved ") {
        return Some("saved".to_string());
    }
    if trimmed.starts_with("Exported ") {
        return Some("exported".to_string());
    }
    if trimmed.starts_with("Press Esc again") {
        return Some("esc-stop".to_string());
    }
    if trimmed.starts_with("Usage: /") {
        return Some("slash-usage".to_string());
    }
    if trimmed.starts_with("Added ") {
        return Some("added-prompt".to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("Pi finished · ") {
        let session = rest.split(':').next().unwrap_or(rest).trim();
        if !session.is_empty() {
            return Some(format!("pi-finished:{session}"));
        }
    }
    None
}

/// Typed action carried by a [`UiNotice`] toast (X-208, X-209).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiNoticeAction {
    /// Open the web app for unsupported extension browser modules (X-80, X-209).
    /// Carries the server origin and module slugs so dismissing persists per server.
    OpenInWebApp {
        server_origin: Option<String>,
        modules: Vec<String>,
    },
    /// Reveal a downloaded local file in the system file manager (X-208).
    ShowInFolder { path: std::path::PathBuf },
    /// Copy text (such as a refused userinfo link) to the clipboard (X-235).
    CopyText { text: String },
}

/// Ephemeral floating toast notice shown in the UI.
#[derive(Debug, Clone, PartialEq)]
pub struct UiNotice {
    pub id: u64,
    pub level: String,
    pub message: String,
    /// Optional action button label (e.g. `"Undo"`). Labeled notices keep their place over bursts.
    pub label: Option<String>,
    /// Optional typed action button (e.g. `"Show in folder"`, `"Open in web app"`).
    pub action: Option<UiNoticeAction>,
    /// Optional navigation link (e.g. mention notice opening a session's chat).
    pub link: Option<NoticeLink>,
    /// True when triggered directly by a local user action (copy, archive, save, …).
    /// Action feedback takes front priority over queued background/server notices.
    pub user_action: bool,
    /// True for a notice about the connection itself (a local server start, a restart, an
    /// error of the new connection): it stays when the window switches servers. Every other
    /// notice belongs to the server it came from and goes on a switch (SC-01).
    pub connection: bool,
    /// Total lifetime in seconds (4.5s info/warning, 7.0s action/link, 9.0s error).
    pub life_secs: f64,
    /// Remaining lifetime in seconds (ticks down only while shown in front and not hovered).
    pub remaining_secs: f64,
    /// Logical clock timestamp (`now_secs`) when first observed by the frame loop.
    pub created_at: Option<f64>,
}

impl UiNotice {
    /// `true` when this notice carries a labeled or typed action button.
    pub fn has_action(&self) -> bool {
        self.label.is_some() || self.action.is_some()
    }
}

/// Providers can reuse a call id, even within one answer. Count each occurrence.
#[derive(Debug, Clone, Default)]
struct CallCounts {
    calls: usize,
    results: usize,
}

impl CallCounts {
    // For fold motion, any result ends all calls with its id. Transcript pairing is ordered separately.
    fn unfinished(&self) -> usize {
        if self.results == 0 { self.calls } else { 0 }
    }
}

#[derive(Debug, Clone, Default)]
struct CallIndex {
    by_id: HashMap<String, CallCounts>,
    unfinished: usize,
}

impl CallIndex {
    fn update(&mut self, id: &str, change: impl FnOnce(&mut CallCounts)) {
        let counts = match self.by_id.get_mut(id) {
            Some(counts) => counts,
            None => self.by_id.entry(id.to_owned()).or_default(),
        };
        self.unfinished -= counts.unfinished();
        change(counts);
        self.unfinished += counts.unfinished();
        if counts.calls == 0 && counts.results == 0 {
            self.by_id.remove(id);
        }
    }

    fn adjust(&mut self, entry: &ClientEntry, change: fn(&mut usize)) {
        match entry {
            ClientEntry::Assistant { blocks, .. } => {
                for block in blocks {
                    if let ClientBlock::ToolCall { id, .. } = block {
                        if id.is_empty() {
                            // Anonymous calls count as running but never pair with slots or results.
                            change(&mut self.unfinished);
                        } else {
                            self.update(id, |counts| change(&mut counts.calls));
                        }
                    }
                }
            }
            ClientEntry::ToolResult { call_id, .. } if !call_id.is_empty() => {
                self.update(call_id, |counts| change(&mut counts.results));
            }
            _ => {}
        }
    }
}

/// Loaded entries and the assistant calls that already have a place in the transcript.
#[derive(Debug, Clone, Default)]
pub struct RoomEntries {
    by_id: HashMap<u64, ClientEntry>,
    calls: CallIndex,
}

// Read-only map access: all writes must also update the call counts.
impl std::ops::Deref for RoomEntries {
    type Target = HashMap<u64, ClientEntry>;

    fn deref(&self) -> &Self::Target {
        &self.by_id
    }
}

impl FromIterator<(u64, ClientEntry)> for RoomEntries {
    fn from_iter<T: IntoIterator<Item = (u64, ClientEntry)>>(iter: T) -> Self {
        let iter = iter.into_iter();
        let mut entries = Self::default();
        entries.by_id.reserve(iter.size_hint().0);
        for (id, entry) in iter {
            entries.insert(id, entry);
        }
        entries
    }
}

impl RoomEntries {
    pub fn has_paired_call(&self, call_id: &str) -> bool {
        self.calls
            .by_id
            .get(call_id)
            .is_some_and(|counts| counts.calls > 0)
    }

    pub fn unfinished_call_count(&self) -> usize {
        self.calls.unfinished
    }

    pub fn insert(&mut self, id: u64, entry: ClientEntry) -> Option<ClientEntry> {
        self.calls.adjust(&entry, |n| *n += 1);
        let previous = self.by_id.insert(id, entry);
        if let Some(old) = &previous {
            self.calls.adjust(old, |n| *n -= 1);
        }
        previous
    }

    pub fn remove(&mut self, id: &u64) -> Option<ClientEntry> {
        let entry = self.by_id.remove(id)?;
        self.calls.adjust(&entry, |n| *n -= 1);
        Some(entry)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&u64, &ClientEntry) -> bool) {
        self.by_id.retain(|id, entry| {
            if keep(id, entry) {
                return true;
            }
            self.calls.adjust(entry, |n| *n -= 1);
            false
        });
    }

    pub fn clear(&mut self) {
        self.by_id.clear();
        self.calls = CallIndex::default();
    }

    pub fn shrink_to_fit(&mut self) {
        self.by_id.shrink_to_fit();
        self.calls.by_id.shrink_to_fit();
    }
}

/// Full projected view of a single conversation room.
#[derive(Debug, Clone, Default)]
pub struct RoomState {
    pub header: ConversationHeader,
    pub entries: RoomEntries,
    pub entry_revs: HashMap<u64, u64>,
    pub entries_rev: u64,
    /// Incremented whenever a full view snapshot replaces or resyncs this room (`view.full == true`,
    /// order-misfit reset, or cached snapshot restore) so transcript motion treats reloaded history
    /// as settled rather than live arrivals.
    pub full_view_rev: u64,
    pub order: Vec<u64>,
    pub live_blocks: Vec<ClientBlock>,
    pub live: ClientLiveUpdate,
    pub agent: AgentConfigView,
    pub stats: ConversationStats,
    pub clients: u32,
    pub viewers: Vec<String>,
    pub approvals: Vec<ApprovalRequest>,
    pub inbox: Vec<InboxItem>,
    pub held: Vec<HeldItem>,
    pub subagents: Vec<SubagentSummary>,
    pub subagents_held: bool,
    pub linked_reports_held: bool,
    pub artifacts: Vec<SessionArtifact>,
    pub trust: Option<Value>,
    pub history_entries: Vec<ClientEntry>,
    pub history_has_more: bool,
    pub history_next_before: Option<u64>,
    pub worktree_preview: Option<WorktreePreview>,
    pub agy_runs: Vec<AgyRunSummary>,
    pub agy_eligible: Option<bool>,
    pub agy_error: Option<String>,
    pub ask_someone_questions: Vec<AskSomeoneQuestion>,
    pub ask_someone_error: Option<String>,
    pub authors: HashMap<String, String>,
    pub reactions: HashMap<String, HashMap<String, Vec<String>>>,
    pub pins: Vec<PinItem>,
    pub turns: TurnsState,
    pub plan: Option<PlanState>,
    pub branch: Option<BranchStatus>,
    pub workspace_unavailable: Option<String>,
    pub goal: Option<GoalState>,
    pub watch: Option<WatchState>,
    pub chat: Vec<ChatMessage>,
    pub notes: Option<NotesEvent>,
    pub presence: Vec<PresencePerson>,
    pub files: Vec<String>,
    pub selected_file_path: Option<String>,
    pub selected_file_view: Option<FileViewResponse>,
    pub changes: Option<ChangesResponse>,
    pub selected_diff_path: Option<String>,
    pub selected_diff_patch: Option<String>,
    pub branches: Option<BranchesResponse>,
    pub prompts: Vec<PromptTemplate>,
    pub schedules: Vec<ScheduleItem>,
    pub surfaces: HashMap<String, SurfaceView>,
    pub memory: Option<MemoryView>,
    pub background: Vec<BackgroundTaskItem>,
    pub selected_bg_task: Option<u64>,
    pub selected_bg_output: Option<String>,
    pub browser: Option<BrowserState>,
    pub browser_error: Option<String>,
    pub browser_console: Vec<BrowserConsoleEntry>,
    pub browser_servers: Vec<BrowserServerItem>,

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
    /// Project trust status loaded via `GET`/`POST /api/c/:id/trust`, tagged with the room `cwd`
    /// it was fetched for so a folder change does not display a stale answer (P-050).
    pub project_trust: Option<(String, ProjectTrust)>,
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
    /// Server's `missing` message when this session is gone or no longer shared (ST-23).
    pub missing: Option<String>,
    /// The count of room switches when this room last showed (ST-16): the least recent goes first.
    pub visited: u64,
    /// What this room keeps, in JSON bytes, with the `entries_rev` it was measured at (ST-16).
    pub kept_size: Option<(u64, usize)>,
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
    /// Latest known patch fingerprint per file path (updated on `ServerEvent::DiffLoaded`).
    pub diff_patch_hashes: HashMap<String, String>,
    pub changes_error: Option<String>,
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    /// Optional 1-based line number to scroll to and mark in the file viewer (X-58).
    pub selected_file_line: Option<u32>,
    /// Reads run in parallel. Only the latest request can replace this preview.
    pub file_view_request: Option<u64>,
    pub file_view_error: Option<String>,
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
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
    /// Who allowed or denied each tool call, by call id (the view's `decisions`).
    pub decisions: HashMap<String, pp_protocol::types::ToolDecision>,
    /// The session each linked session's address names, for this person (the view's `linkedPeers`).
    pub linked_peers: HashMap<String, ConversationId>,
    /// The last version number of each deleted artifact, by id (the view's `artifactsEnded`).
    pub artifacts_ended: HashMap<String, u64>,
}

impl RoomState {
    pub fn display_title(&self) -> &str {
        if self.header.title.trim().is_empty() {
            "New session"
        } else {
            &self.header.title
        }
    }

    pub fn is_busy(&self) -> bool {
        self.live.busy || self.live.generation.is_some() || !self.live.tools.is_empty()
    }

    pub fn ordered_entries(&self) -> Vec<&ClientEntry> {
        self.order
            .iter()
            .filter_map(|id| self.entries.get(id))
            .collect()
    }

    pub fn context_percent(&self) -> Option<f32> {
        let used = self.stats.context_tokens?;
        let window = self.agent.context_window?;
        if window == 0 {
            return None;
        }
        Some(((used as f64 / window as f64) * 100.0).clamp(0.0, 100.0) as f32)
    }

    pub fn running_tools_count(&self) -> usize {
        self.live
            .tools
            .iter()
            .filter(|t| t.status.eq_ignore_ascii_case("running") || t.status.is_empty())
            .count()
    }

    pub fn changed_files_count(&self) -> usize {
        self.changes.as_ref().map_or(0, |c| c.files.len())
    }

    pub fn is_pinned_entry(&self, entry_id: u64) -> bool {
        self.pins.iter().any(|p| p.entry_id == Some(entry_id))
    }
}

/// Cheap immutable snapshots for model pickers. An edit detaches from any
/// existing snapshot, even when the vector has spare capacity and keeps its length.
#[derive(Debug, Default, Clone)]
pub struct ModelCatalog(std::sync::Arc<Vec<ModelSummary>>);

impl ModelCatalog {
    pub fn same_snapshot(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<Vec<ModelSummary>> for ModelCatalog {
    fn from(models: Vec<ModelSummary>) -> Self {
        Self(models.into())
    }
}

impl FromIterator<ModelSummary> for ModelCatalog {
    fn from_iter<I: IntoIterator<Item = ModelSummary>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl std::ops::Deref for ModelCatalog {
    type Target = Vec<ModelSummary>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ModelCatalog {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl<'a> IntoIterator for &'a ModelCatalog {
    type Item = &'a ModelSummary;
    type IntoIter = std::slice::Iter<'a, ModelSummary>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Complete client-side application state for Pi Pocket Desktop.
#[derive(Clone)]
pub struct AppState {
    pub connection: ConnectionStatus,
    pub server_url: String,
    pub server_token: String,
    pub connection_id: Option<String>,
    pub tab_id: String,
    pub switch_seq: u64,

    pub user: UserInfo,
    pub users: Vec<PersonSummary>,
    pub models: ModelCatalog,
    pub guard: GuardStatus,
    pub server_meta: Box<ServerMeta>,
    pub folder_favorites: Vec<String>,
    pub usage_summary: Option<String>,

    pub sessions: Vec<SessionListItem>,
    pub sessions_rev: u64,
    pub active_session: Option<ConversationId>,
    pub rooms: HashMap<ConversationId, RoomState>,
    pub peeks: HashMap<ConversationId, PeekSummary>,
    /// Goes up each time a peek line arrives, so a memo sees a new line with the same count
    /// (X-130).
    pub peeks_rev: u64,

    pub rail_dest: RailDestination,
    pub sidebar_tab: SidebarTab,
    pub sidebar_folded: bool,
    pub sidebar_search: String,
    pub show_session_tabs: bool,
    /// Pinned sessions in user pin order (web `pinned`, P-016).
    pub pinned_sessions: Vec<ConversationId>,
    pub seen_at: HashMap<ConversationId, u64>,

    pub inspector: InspectorTab,
    pub people_tab: PeopleTab,
    pub diff_split: bool,

    pub send_mode: SendMode,
    pub drafts: HashMap<ConversationId, String>,
    pub sent_history: Vec<String>,
    pub history_idx: Option<usize>,
    /// Reply's quotes for each session, in the order they were added (`web` `replyQuotes`).
    pub quoted_entries: HashMap<ConversationId, Vec<(u64, String)>>,
    pub people_quote: Option<(u64, String)>,

    pub expanded_tools: HashSet<String>,
    pub expanded_groups: HashSet<String>,
    pub expanded_thoughts: HashSet<String>,

    pub look: ThemeLook,
    pub palette_index: usize,
    pub preview_palette_id: Option<String>,
    pub density: Density,
    pub column_width: ColumnWidth,
    pub thinking_mode: ThinkingMode,
    pub fold_activity: bool,
    pub font_size: f32,

    pub launcher_open: bool,
    pub launcher_query: String,
    pub launcher_selected: usize,

    pub active_modal: Option<ActiveModal>,
    pub fs_browse: Option<FsBrowseResponse>,
    pub new_session_cwd: String,
    pub new_session_title: String,
    pub new_session_worktree: bool,

    pub notices: Vec<UiNotice>,
    pub next_notice_id: u64,
    pub esc_pressed_at: Option<f64>,
    pub demo_mode: bool,

    // Full Pi Pocket parity state
    pub providers: Vec<ProviderRow>,
    pub custom_providers: Vec<CustomProviderRow>,
    pub classifier_models: Vec<ClassifierModelOption>,
    pub auth_flow: Option<crate::auth_flow::AuthFlowState>,
    pub usage_snapshot: Option<UsageSnapshot>,
    pub spend_summary: Option<SpendSummary>,
    pub extensions: Option<ExtensionsResponse>,
    pub selected_extension_file: Option<String>,
    pub extension_settings: HashMap<String, ExtensionSettingsSchema>,
    pub gallery_index: Option<GalleryIndexResponse>,
    pub gallery_reach: HashMap<String, Value>,
    pub gallery_update_preview: Option<GalleryUpdatePreview>,
    pub artifacts: Vec<ArtifactOverviewEntry>,
    pub hooks: Option<HooksResponse>,
    pub running_board: Option<RunningBoard>,
    pub subagents_board: Vec<SubagentBoardEntry>,
    pub pi_sessions: Vec<PiCliSessionItem>,
    pub pip_status: Option<PipStatus>,
    pub pip_room: Option<Box<RoomState>>,
    // 100% Web Parity state
    pub desktop_theme: Option<DesktopTheme>,
    pub session_tags: HashMap<ConversationId, Vec<String>>,
    pub updates_status: Option<Box<UpdatesStatus>>,
    pub shares: HashMap<ConversationId, SharesResponse>,
    pub active_invite: Option<InviteResponse>,
    pub favorite_models: HashSet<String>,
    pub viewed_diffs: HashSet<String>,
    pub work_cleared_at: HashMap<ConversationId, u64>,
    pub tag_filter: Vec<String>,
    pub multi_selected: HashSet<ConversationId>,
    pub expanded_families: HashSet<ConversationId>,

    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    /// The server clock and the start of seen marks (web `since`), from the first `hello` (ST-11).
    pub seen_clock: SeenClock,
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    /// Worktree placement previews keyed by folder path (`cwd`), including folders with no open
    /// session (`P-024`).
    pub worktree_previews: HashMap<String, WorktreePreview>,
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
    /// A live message delta did not fit (ST-08): the window must connect again for a full view.
    /// The desktop app takes it and sends `BackendCommand::Resync`.
    pub resync_needed: bool,
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    /// Sign-ins that ended or that the person closed: later `auth` events for them are ignored.
    pub auth_flows_ended: HashSet<String>,
    /// The last sign-in the person started here: provider id and login type.
    pub auth_login_requested: Option<(String, String)>,
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    /// Goes up each time the server's `memory` SSE event arrives (X-165).
    pub memory_rev: u64,
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    /// Goes up each time a background task list (or the running board, which lists the jobs
    /// too) arrives: the team bar reads the jobs of worker sessions (X-101).
    pub background_rev: u64,
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    /// Diff layout preference (`Auto`, `Unified`, or `Split`); `Auto` splits at >= 900 pt.
    pub diff_layout: crate::changes_view::DiffLayout,
    /// Viewed changed files keyed by `"{conversation_id}:{path}@{patch_hash}"` (`P-207`).
    pub viewed_diff_keys: HashSet<String>,
    /// Files previously marked viewed whose diff patch has since changed.
    pub stale_viewed_diffs: HashSet<(ConversationId, String)>,
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    /// The server's theme folders (`hello.themes`, the `themes` event); `None` until the server listed them.
    pub server_themes: Option<Vec<crate::themes::ServerTheme>>,
    /// Show a Reply button when selecting text in the transcript (`web/theme.js` `quoteReply`, X-291).
    pub quote_reply: bool,
    /// Show an Ask PiP button when selecting text in the transcript (`web/theme.js` `askPipQuote`, X-291).
    pub ask_pip_quote: bool,
    /// How Reply's quotes draw in the message box (`web/theme.js` `quoteStyle`, X-291).
    pub quote_style: crate::prefs::QuoteStyle,
    pub topbar_layout: crate::prefs::SlotLayout,
    pub places_layout: crate::prefs::SlotLayout,
    pub reply_layout: crate::prefs::SlotLayout,
    /// Custom order of status line slot ids (`LocalPrefs::status_order`, P-116).
    pub status_order: Vec<String>,
    /// Hidden status line slot ids (`LocalPrefs::status_hidden`, P-116).
    pub status_hidden: std::collections::BTreeSet<String>,
    /// Tiled windows look: pane gaps, rounded corners, and active border (P-054).
    pub tiling: bool,
    /// Show the desktop theme's wallpaper behind tiled window gaps (P-054).
    pub wallpaper: bool,
    /// Motion preference for animated working marks (P-054).
    pub motion: crate::prefs::MotionPref,
    /// How running and finished tool calls (and pending `!` shells) behave in the transcript.
    pub tool_calls: crate::prefs::ToolCallsPref,
    /// Pending lessons in folded activity groups: card or badge (P-055).
    pub folded_lessons: crate::prefs::FoldedLessons,
    /// Wait for fresh updates before showing a cached session you return to (P-055).
    pub wait_for_updates: bool,
    /// Where PiP opens: floating corner window or full conversation view (`LocalPrefs::pip_mode`).
    pub pip_mode: crate::prefs::PipMode,
    /// Local code ligatures preference (`LocalPrefs::code_ligatures`).
    pub code_ligatures: crate::prefs::CodeLigaturesPref,
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    /// Custom order of composer slot ids (`LocalPrefs::composer_order`, P-147).
    pub composer_order: Vec<String>,
    /// Hidden composer slot ids (`LocalPrefs::composer_hidden`, P-147).
    pub composer_hidden: std::collections::BTreeSet<String>,
    /// Latest generic `status` SSE `ext` event payload per module name (P-274).
    pub ext_statuses: HashMap<String, serde_json::Value>,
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
    /// Whether Assistant mode (hold-to-talk voice overlay) is enabled on this device (`LocalPrefs::assistant_mode`).
    pub assistant_mode: bool,
    /// Whether Assistant mode speaks PiP's replies aloud via Pippen voice (`LocalPrefs::assistant_speak`).
    pub assistant_speak: bool,
    /// Custom hold-to-talk shortcut, or `None` for the platform default (`LocalPrefs::assistant_shortcut`).
    pub assistant_shortcut: Option<crate::prefs::AssistantShortcut>,
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    /// Per-device notification settings (`LocalPrefs::notify`).
    pub notify_prefs: crate::prefs::NotifyPrefs,
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    /// Bearer tokens remembered in memory per normalized origin (`scheme://host:port`, lower case).
    /// Never written to `prefs.json` (SEC-05).
    pub server_tokens: HashMap<String, String>,
    /// In-flight Connect token `(normalized_origin, token)`, stored in `server_tokens` only when
    /// `ServerEvent::Connected` confirms that origin (SEC-05).
    pub pending_connect_token: Option<(String, String)>,
    /// Address submitted in the Connect dialog whose first connection has not succeeded yet.
    /// While it is set, a failure keeps the Connect dialog open with an error (SB-04).
    pub connect_trial: Option<String>,
    /// Readable reason of the last failure of `connect_trial`, shown in the Connect dialog
    /// ([`crate::connect_failure`], SB-04).
    pub connect_error: Option<String>,
    /// Origins whose token in `server_tokens` the app found itself (auto-discovery, a local
    /// start, the command line, the key of an open connection), not one the person typed. An
    /// empty key field uses it, but the Connect dialog never shows it (SF-02).
    pub found_token_origins: HashSet<String>,
    /// The token of `pending_connect_token` was found by the app, not typed (SF-02).
    pub pending_token_found: bool,
    /// `connect_trial` is a try that keeps the working connection until the new address
    /// answers: the server state, the stream and the status line stay on the current server, and
    /// its events do not end the try (SF-01).
    pub connect_keeps_current: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            connection: ConnectionStatus::Disconnected,
            server_url: String::new(),
            server_token: String::new(),
            connection_id: None,
            tab_id: uuid::Uuid::new_v4().to_string(),
            switch_seq: 0,

            user: UserInfo::default(),
            users: Vec::new(),
            models: ModelCatalog::default(),
            guard: GuardStatus::default(),
            server_meta: Box::default(),
            folder_favorites: Vec::new(),
            usage_summary: None,

            sessions: Vec::new(),
            sessions_rev: 0,
            active_session: None,
            rooms: HashMap::new(),
            peeks: HashMap::new(),
            peeks_rev: 0,

            rail_dest: RailDestination::Sessions,
            sidebar_tab: SidebarTab::Priority,
            sidebar_folded: false,
            sidebar_search: String::new(),
            show_session_tabs: false,
            pinned_sessions: Vec::new(),
            seen_at: HashMap::new(),

            inspector: InspectorTab::None,
            people_tab: PeopleTab::Chat,
            diff_split: false,

            send_mode: SendMode::Steer,
            drafts: HashMap::new(),
            sent_history: Vec::new(),
            history_idx: None,
            quoted_entries: HashMap::new(),
            people_quote: None,

            expanded_tools: HashSet::new(),
            expanded_groups: HashSet::new(),
            expanded_thoughts: HashSet::new(),

            look: ThemeLook::Pocket,
            palette_index: 0,
            preview_palette_id: None,
            density: Density::Comfortable,
            column_width: ColumnWidth::Comfortable,
            thinking_mode: ThinkingMode::Folded,
            fold_activity: true,
            font_size: crate::DEFAULT_TEXT_SIZE,

            launcher_open: false,
            launcher_query: String::new(),
            launcher_selected: 0,

            active_modal: None,
            fs_browse: None,
            new_session_cwd: String::new(),
            new_session_title: String::new(),
            new_session_worktree: false,

            notices: Vec::new(),
            next_notice_id: 1,
            esc_pressed_at: None,
            demo_mode: false,

            providers: Vec::new(),
            custom_providers: Vec::new(),
            classifier_models: Vec::new(),
            auth_flow: None,
            usage_snapshot: None,
            spend_summary: None,
            extensions: None,
            selected_extension_file: None,
            extension_settings: HashMap::new(),
            gallery_index: None,
            gallery_reach: HashMap::new(),
            gallery_update_preview: None,
            artifacts: Vec::new(),
            hooks: None,
            running_board: None,
            subagents_board: Vec::new(),
            pi_sessions: Vec::new(),
            pip_status: None,
            pip_room: None,
            desktop_theme: None,
            session_tags: HashMap::new(),
            updates_status: None,
            shares: HashMap::new(),
            active_invite: None,
            favorite_models: HashSet::new(),
            viewed_diffs: HashSet::new(),
            work_cleared_at: HashMap::new(),
            tag_filter: Vec::new(),
            multi_selected: HashSet::new(),
            expanded_families: HashSet::new(),
            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            seen_clock: SeenClock::default(),
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            worktree_previews: HashMap::new(),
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
            resync_needed: false,
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            auth_flows_ended: HashSet::new(),
            auth_login_requested: None,
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            memory_rev: 0,
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            background_rev: 0,
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            diff_layout: crate::changes_view::DiffLayout::Auto,
            viewed_diff_keys: HashSet::new(),
            stale_viewed_diffs: HashSet::new(),
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            server_themes: None,
            quote_reply: true,
            ask_pip_quote: true,
            quote_style: crate::prefs::QuoteStyle::default(),
            topbar_layout: Default::default(),
            places_layout: Default::default(),
            reply_layout: Default::default(),
            status_order: Vec::new(),
            status_hidden: std::collections::BTreeSet::new(),
            tiling: true,
            wallpaper: false,
            motion: crate::prefs::MotionPref::default(),
            tool_calls: crate::prefs::ToolCallsPref::default(),
            folded_lessons: crate::prefs::FoldedLessons::default(),
            wait_for_updates: false,
            pip_mode: crate::prefs::PipMode::default(),
            code_ligatures: crate::prefs::CodeLigaturesPref::default(),
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            composer_order: Vec::new(),
            composer_hidden: std::collections::BTreeSet::new(),
            ext_statuses: HashMap::new(),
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
            assistant_mode: true,
            assistant_speak: false,
            assistant_shortcut: None,
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            notify_prefs: crate::prefs::NotifyPrefs::default(),
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
            server_tokens: HashMap::new(),
            pending_connect_token: None,
            connect_trial: None,
            connect_error: None,
            found_token_origins: HashSet::new(),
            pending_token_found: false,
            connect_keeps_current: false,
        }
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently active palette, honoring live hover previews.
    pub fn active_palette(&self) -> &'static PaletteDef {
        let preview_idx = self
            .preview_palette_id
            .as_deref()
            .and_then(crate::themes::palette_by_id)
            .map(|(idx, _)| idx);
        palette_at(preview_idx.unwrap_or(self.palette_index))
    }

    /// Returns the projected room for the active primary conversation, if any.
    pub fn active_room(&self) -> Option<&RoomState> {
        let id = self.active_session?;
        self.rooms.get(&id)
    }

    /// Returns a mutable reference to the active primary conversation room.
    pub fn active_room_mut(&mut self) -> Option<&mut RoomState> {
        let id = self.active_session?;
        self.rooms.get_mut(&id)
    }

    /// Returns the `SessionListItem` metadata for the active session.
    pub fn active_session_item(&self) -> Option<&SessionListItem> {
        let id = self.active_session?;
        self.session_by_id(id)
    }

    /// Finds a session list item by conversation ID.
    pub fn session_by_id(&self, id: ConversationId) -> Option<&SessionListItem> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Count of non-archived sessions in the Needs you group (web `needsYouCount`).
    pub fn needs_you_count(&self) -> usize {
        Priority::new(self).count(Slot::Needs)
    }

    /// Count of non-archived sessions in the Working group.
    pub fn working_count(&self) -> usize {
        Priority::new(self).count(Slot::Working)
    }

    /// Count of non-archived sessions in the Ready to read group.
    pub fn ready_to_read_count(&self) -> usize {
        Priority::new(self).count(Slot::Ready)
    }

    /// Deterministic ordering of active sessions for `Mod+1..9` quick-jump shortcuts:
    /// pinned sessions first, followed by priority buckets (needs_you, ready_to_read, working, quiet).
    /// A sidebar search does not change it (`Priority::workspace_order`).
    pub fn ordered_sessions_for_shortcuts(&self) -> Vec<&SessionListItem> {
        Priority::new(self).workspace_order()
    }

    /// Pushes a local user-action UI toast notice, applying web-parity retention (`kept()` in
    /// `notices.js`): at most 2 errors and up to `3 - errors.len()` other unlabeled notices,
    /// while preserving any labeled action notice (such as Undo).
    pub fn push_notice(&mut self, level: impl Into<String>, message: impl Into<String>) {
        self.push_notice_inner(level, message, None, None, None, true, false);
    }

    /// Pushes a UI toast notice carrying an action button label (e.g. `"Undo"`, 7.0s TTL).
    pub fn push_action_notice(
        &mut self,
        level: impl Into<String>,
        message: impl Into<String>,
        label: impl Into<String>,
    ) {
        self.push_notice_inner(level, message, Some(label.into()), None, None, true, false);
    }

    /// Pushes a UI toast notice carrying a typed [`UiNoticeAction`] (7.0s TTL, X-208).
    pub fn push_typed_notice(
        &mut self,
        level: impl Into<String>,
        message: impl Into<String>,
        action: UiNoticeAction,
    ) {
        self.push_notice_inner(level, message, None, None, Some(action), true, false);
    }

    /// Pushes a UI toast notice carrying both a display label and a typed [`UiNoticeAction`] (X-209).
    pub fn push_labeled_typed_notice(
        &mut self,
        level: impl Into<String>,
        message: impl Into<String>,
        label: impl Into<String>,
        action: UiNoticeAction,
    ) {
        self.push_notice_inner(
            level,
            message,
            Some(label.into()),
            None,
            Some(action),
            true,
            false,
        );
    }

    /// Pushes a notice about the connection itself, which stays when the window switches
    /// servers (SC-01).
    pub fn push_connection_notice(&mut self, level: impl Into<String>, message: impl Into<String>) {
        self.push_notice_inner(level, message, None, None, None, false, true);
    }

    /// Pushes a server/background notice (such as `"Pi finished"` or a chat mention with a link).
    /// Local user-action feedback takes front priority over queued server notices.
    pub fn push_server_notice(
        &mut self,
        level: impl Into<String>,
        message: impl Into<String>,
        link: Option<NoticeLink>,
    ) {
        self.push_notice_inner(level, message, None, link, None, false, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_notice_inner(
        &mut self,
        level: impl Into<String>,
        message: impl Into<String>,
        label: Option<String>,
        link: Option<NoticeLink>,
        action: Option<UiNoticeAction>,
        user_action: bool,
        connection: bool,
    ) {
        let level = level.into();
        let message = message.into();
        // Replace an existing labeled action notice with the same label (e.g. consecutive Undo)
        if let Some(ref lbl) = label {
            self.notices
                .retain(|n| n.label.as_deref() != Some(lbl.as_str()));
        }
        // Replace an existing typed action notice of the same kind (e.g. consecutive downloads).
        if let Some(ref act) = action {
            self.notices.retain(|n| {
                !matches!(
                    (&n.action, act),
                    (
                        Some(UiNoticeAction::ShowInFolder { .. }),
                        UiNoticeAction::ShowInFolder { .. }
                    ) | (
                        Some(UiNoticeAction::OpenInWebApp { .. }),
                        UiNoticeAction::OpenInWebApp { .. }
                    ) | (
                        Some(UiNoticeAction::CopyText { .. }),
                        UiNoticeAction::CopyText { .. }
                    )
                )
            });
        }
        // Info notices of the same kind replace each other instead of stacking.
        if label.is_none()
            && action.is_none()
            && link.is_none()
            && level.eq_ignore_ascii_case("info")
            && let Some(kind) = info_notice_kind(&message)
        {
            self.notices.retain(|n| {
                !(n.label.is_none()
                    && n.action.is_none()
                    && n.link.is_none()
                    && n.level.eq_ignore_ascii_case("info")
                    && info_notice_kind(&n.message).as_deref() == Some(kind.as_str()))
            });
        }
        // Replace any existing identical notice so re-triggering refreshes its timer and order.
        self.notices.retain(|n| {
            !(n.level == level
                && n.message == message
                && n.label == label
                && n.action == action
                && n.link == link)
        });
        let life_secs = notice_life_secs(
            &level,
            label.is_some() || link.is_some() || action.is_some(),
        );
        let id = self.next_notice_id;
        self.next_notice_id = self.next_notice_id.saturating_add(1);
        self.notices.push(UiNotice {
            id,
            level,
            message,
            label,
            action,
            link,
            user_action,
            connection,
            life_secs,
            remaining_secs: life_secs,
            created_at: None,
        });
        self.notices = keep_bounded_notices(std::mem::take(&mut self.notices));
    }

    /// Returns the front notice to display:
    /// 1. Keeps a currently hovered notice in place.
    /// 2. Prioritizes the newest labeled or typed action notice (e.g. Undo, Show in folder).
    /// 3. Prioritizes the newest local user-action feedback notice (e.g. `"Copied reply"`).
    /// 4. Falls back to the oldest queued background/server notice (FIFO).
    pub fn front_notice(&self, held_id: Option<u64>) -> Option<&UiNotice> {
        if let Some(hid) = held_id
            && let Some(n) = self.notices.iter().find(|n| n.id == hid)
        {
            return Some(n);
        }
        self.notices
            .iter()
            .rev()
            .find(|n| n.has_action())
            .or_else(|| self.notices.iter().rev().find(|n| n.user_action))
            .or_else(|| self.notices.first())
    }

    /// Dismisses a notice by ID.
    pub fn dismiss_notice(&mut self, id: u64) {
        self.notices.retain(|n| n.id != id);
    }

    /// Dismisses every queued notice.
    pub fn clear_notices(&mut self) {
        self.notices.clear();
    }

    /// Returns the draft composer text for the active session, or empty string.
    pub fn active_draft(&self) -> &str {
        self.active_session
            .and_then(|id| self.drafts.get(&id))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Updates the draft composer text for the active session.
    pub fn set_active_draft(&mut self, text: String) {
        if let Some(id) = self.active_session {
            if text.is_empty() {
                self.drafts.remove(&id);
            } else {
                self.drafts.insert(id, text);
            }
        }
    }

    /// Returns the first quote `(entry_id, excerpt)` of session `id`, if any.
    pub fn quoted_entry_of(&self, id: ConversationId) -> Option<&(u64, String)> {
        self.quoted_entries_of(id).first()
    }

    /// Returns every quote `(entry_id, excerpt)` of session `id`, in the order they were added.
    pub fn quoted_entries_of(&self, id: ConversationId) -> &[(u64, String)] {
        self.quoted_entries.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Returns the first quote `(entry_id, excerpt)` of the active session, if any.
    pub fn active_quoted_entry(&self) -> Option<&(u64, String)> {
        self.active_session.and_then(|id| self.quoted_entry_of(id))
    }

    /// Replaces the quotes of session `id` with `quote`, or clears them all for `None`.
    pub fn set_quoted_entry(&mut self, id: ConversationId, quote: Option<(u64, String)>) {
        match quote {
            Some(q) => {
                self.quoted_entries.insert(id, vec![q]);
            }
            None => {
                self.quoted_entries.remove(&id);
            }
        }
    }

    /// Adds `quote` after the quotes of session `id` (`web/composer-state.js` `quoteReply`).
    pub fn push_quoted_entry(&mut self, id: ConversationId, quote: (u64, String)) {
        self.quoted_entries.entry(id).or_default().push(quote);
    }

    /// Removes quote `index` of session `id`; the others keep their order.
    pub fn remove_quoted_entry(&mut self, id: ConversationId, index: usize) {
        if let Some(list) = self.quoted_entries.get_mut(&id) {
            if index < list.len() {
                list.remove(index);
            }
            if list.is_empty() {
                self.quoted_entries.remove(&id);
            }
        }
    }

    /// Removes and returns every quote of session `id`, in order.
    pub fn take_quoted_entries(&mut self, id: ConversationId) -> Vec<(u64, String)> {
        self.quoted_entries.remove(&id).unwrap_or_default()
    }

    /// Marks a session as read up to its latest known activity timestamp.
    ///
    /// Keeps the max so opening a session locally never lowers a newer `seen_at` synced from
    /// another device, and bumps `sessions_rev` only when the stored timestamp grows (X-210).
    pub fn mark_session_seen(&mut self, id: ConversationId) {
        if let Some(item) = self.session_by_id(id) {
            let ts = item
                .updated_at
                .max(item.ended_at.unwrap_or(0))
                .max(item.chat_at.unwrap_or(0));
            if ts > 0 {
                let grew = match self.seen_at.get_mut(&id) {
                    Some(existing) => {
                        if ts > *existing {
                            *existing = ts;
                            true
                        } else {
                            false
                        }
                    }
                    None => {
                        self.seen_at.insert(id, ts);
                        true
                    }
                };
                if grew {
                    self.sessions_rev = self.sessions_rev.wrapping_add(1);
                }
            }
        }
    }

    /// Toggles an inspector tab (clicking the active tab closes the inspector).
    pub fn toggle_inspector(&mut self, tab: InspectorTab) {
        if self.inspector == tab {
            self.inspector = InspectorTab::None;
        } else {
            self.inspector = tab;
        }
    }

    /// Pins a session at the end of the user's pin order if it is not already pinned (P-016).
    pub fn pin_session(&mut self, id: ConversationId) -> bool {
        if self.pinned_sessions.contains(&id) {
            return false;
        }
        self.pinned_sessions.push(id);
        self.sessions_rev = self.sessions_rev.wrapping_add(1);
        true
    }

    /// Unpins a session while preserving the order of the remaining pinned sessions (P-016).
    pub fn unpin_session(&mut self, id: ConversationId) -> bool {
        let Some(pos) = self.pinned_sessions.iter().position(|&each| each == id) else {
            return false;
        };
        self.pinned_sessions.remove(pos);
        self.sessions_rev = self.sessions_rev.wrapping_add(1);
        true
    }

    /// Toggles whether a session is pinned in the desktop tab/sidebar strip (web `togglePin`).
    pub fn toggle_pin_session(&mut self, id: ConversationId) {
        if !self.unpin_session(id) {
            self.pin_session(id);
        }
    }

    /// Moves a pinned session to the top (`to_bottom == false`) or bottom (`to_bottom == true`)
    /// of the user's pin order (web `movePin`, P-016). Returns `true` when the order changed.
    pub fn move_pin_session(&mut self, id: ConversationId, to_bottom: bool) -> bool {
        let Some(pos) = self.pinned_sessions.iter().position(|&each| each == id) else {
            return false;
        };
        let target = if to_bottom {
            self.pinned_sessions.len() - 1
        } else {
            0
        };
        if pos == target {
            return false;
        }
        self.pinned_sessions.remove(pos);
        if to_bottom {
            self.pinned_sessions.push(id);
        } else {
            self.pinned_sessions.insert(0, id);
        }
        self.sessions_rev = self.sessions_rev.wrapping_add(1);
        true
    }

    /// Replaces the pinned session list while deduplicating in order (P-016).
    pub fn set_pinned_sessions(&mut self, ids: impl IntoIterator<Item = ConversationId>) {
        let mut next = Vec::new();
        for id in ids {
            if !next.contains(&id) {
                next.push(id);
            }
        }
        if self.pinned_sessions != next {
            self.pinned_sessions = next;
            self.sessions_rev = self.sessions_rev.wrapping_add(1);
        }
    }

    /// Replaces the sidebar fold keys (`"sb-*"`) in `expanded_groups` without touching
    /// transcript activity fold keys, bumping `sessions_rev` when any key changed (X-329).
    pub fn set_sidebar_closed_groups(&mut self, keys: impl IntoIterator<Item = String>) -> bool {
        let next: HashSet<String> = keys
            .into_iter()
            .filter(|k| k.starts_with(crate::prefs::SIDEBAR_GROUP_KEY_PREFIX))
            .collect();
        let current_count = self
            .expanded_groups
            .iter()
            .filter(|k| k.starts_with(crate::prefs::SIDEBAR_GROUP_KEY_PREFIX))
            .count();
        if current_count == next.len() && next.iter().all(|k| self.expanded_groups.contains(k)) {
            return false;
        }
        self.expanded_groups
            .retain(|k| !k.starts_with(crate::prefs::SIDEBAR_GROUP_KEY_PREFIX));
        self.expanded_groups.extend(next);
        self.sessions_rev = self.sessions_rev.wrapping_add(1);
        true
    }

    /// Sorted sidebar fold keys (`"sb-*"`) currently closed in `expanded_groups` (X-329).
    pub fn sidebar_closed_groups(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .expanded_groups
            .iter()
            .filter(|k| k.starts_with(crate::prefs::SIDEBAR_GROUP_KEY_PREFIX))
            .cloned()
            .collect();
        out.sort();
        out
    }
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted_tokens: Vec<(&str, &str)> = self
            .server_tokens
            .keys()
            .map(|origin| (origin.as_str(), "***"))
            .collect();
        let redacted_pending = self
            .pending_connect_token
            .as_ref()
            .map(|(origin, _)| (origin.as_str(), "***"));
        f.debug_struct("AppState")
            .field("connection", &self.connection)
            .field("server_url", &self.server_url)
            .field("server_token", &"***")
            .field("server_tokens", &redacted_tokens)
            .field("pending_connect_token", &redacted_pending)
            .field("connection_id", &self.connection_id)
            .field("tab_id", &self.tab_id)
            .field("active_session", &self.active_session)
            .field("sessions_len", &self.sessions.len())
            .field("rooms_len", &self.rooms.len())
            .finish_non_exhaustive()
    }
}

/// Commands dispatched from the Rune UI thread to the background Tokio client worker.
#[derive(Clone)]
pub enum AppAction {
    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    SwitchSession(Option<ConversationId>),
    CreateSession {
        cwd: String,
        title: Option<String>,
        worktree: bool,
    },
    BrowseFs {
        path: Option<String>,
        hidden: bool,
    },
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    UpdateSession {
        id: ConversationId,
        title: Option<String>,
        archived: Option<bool>,
    },
    Fork {
        id: ConversationId,
        entry_id: Option<u64>,
        worktree: bool,
    },
    RemoveWorktree {
        id: ConversationId,
        force: bool,
    },
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    ConfigurePip {
        id: ConversationId,
        model: Option<ModelRef>,
        thinking_level: Option<String>,
    },
    Configure {
        id: ConversationId,
        model: Option<ModelRef>,
        thinking_level: Option<String>,
        cwd: Option<String>,
    },
    SetPlan {
        id: ConversationId,
        on: bool,
    },
    ApprovePlan(ConversationId),
    Compact(ConversationId),
    Reset(ConversationId),
    LoadBranches(ConversationId),
    LoadPrompts(ConversationId),
    SwitchBranch {
        id: ConversationId,
        name: String,
        create: bool,
        track: Option<String>,
    },
    SetInstructions {
        id: ConversationId,
        text: String,
    },
    CompactWithInstructions {
        id: ConversationId,
        instructions: Option<String>,
    },
    ResetWithNote {
        id: ConversationId,
        note: Option<String>,
    },
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    Submit {
        id: ConversationId,
        text: String,
        mode: SendMode,
    },
    RunShell {
        id: ConversationId,
        command: String,
        context: bool,
    },
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    Withdraw {
        id: ConversationId,
        submission_id: u64,
    },
    MoveQueued {
        id: ConversationId,
        submission_id: u64,
        mode: SendMode,
    },
    HeldSend(ConversationId),
    HeldDrop {
        id: ConversationId,
        key: String,
    },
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
    RespondApproval {
        approval_id: String,
        allow: bool,
    },
    LoadArtifacts,
    DeleteArtifact {
        id: ConversationId,
        artifact_id: String,
    },
    ActSurface {
        id: ConversationId,
        surface_id: String,
        pv: u64,
        set: Option<HashMap<String, Value>>,
        event: Option<String>,
    },
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    Abort(ConversationId),
    TurnsAction {
        id: ConversationId,
        action: String,
    },
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    LoadProviders,
    ProviderLogin {
        provider_id: String,
        login_type: String,
    },
    ProviderLogout(String),
    AnswerAuthPrompt {
        flow_id: String,
        prompt_id: String,
        value: Option<String>,
        cancel: bool,
    },
    CancelAuthFlow(String),
    CreateCustomProvider {
        name: String,
        base_url: String,
        api_key: Option<String>,
        no_key: bool,
    },
    DeleteCustomProvider(String),
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    RestartServer,
    SetModelAutoCompact {
        model: String,
        tokens: Option<u64>,
    },
    UpdateServerSetting {
        key: String,
        value: Value,
    },
    SetSubagentModel {
        model: String,
        allowed: bool,
    },
    RefreshModels,
    InstallGuardModel,
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    LoadUsage,
    RefreshUsage(Option<String>),
    LoadSpend,
    SetSessionBudget {
        session: ConversationId,
        budget: Option<f64>,
    },
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    LoadMemory {
        id: ConversationId,
        pending_all: bool,
    },
    AddMemory {
        id: ConversationId,
        text: String,
        scope: String,
    },
    ApproveMemory {
        id: ConversationId,
        lesson_id: String,
        text: Option<String>,
        forget: Option<bool>,
        pending_all: bool,
    },
    DiscardMemory {
        id: ConversationId,
        lesson_id: String,
        pending_all: bool,
    },
    RemoveMemory {
        id: ConversationId,
        lesson_id: String,
    },
    CreateSchedule {
        id: ConversationId,
        when: String,
        compact_before: bool,
    },
    PauseSchedule {
        id: ConversationId,
        schedule_id: String,
        paused: bool,
    },
    CancelSchedule {
        id: ConversationId,
        schedule_id: String,
    },
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    LoadBackground(ConversationId),
    LoadBackgroundOutput {
        id: ConversationId,
        task_id: u64,
    },
    StopBackground {
        id: ConversationId,
        task_id: u64,
    },
    LoadHooks,
    CreateHook {
        target: ConversationId,
        name: String,
        instructions: String,
    },
    RemoveHook(String),
    RemoveRepoWatch(String),
    LoadPiSessions(Option<String>),
    ContinuePiSession(String),
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    LoadRunningBoard,
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    SubscribePeeks(Vec<ConversationId>),
    LoadSubagentsBoard,
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    LoadChanges(ConversationId),
    LoadDiff {
        id: ConversationId,
        path: String,
    },
    RevertChange {
        id: ConversationId,
        path: String,
        is_new: bool,
    },
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    LoadFiles(ConversationId),
    ViewFile {
        id: ConversationId,
        path: String,
        request_id: u64,
    },
    LoadBrowser(ConversationId),
    BrowserAction {
        id: ConversationId,
        action: String,
        body: Value,
    },
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    SendChat {
        id: ConversationId,
        text: String,
        quote_entry_id: Option<u64>,
    },
    ToggleReaction {
        id: ConversationId,
        entry_id: u64,
        emoji: String,
    },
    TogglePin {
        id: ConversationId,
        entry_id: u64,
    },
    SaveNotes {
        id: ConversationId,
        text: String,
        rev: u64,
    },
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    LoadExtensions,
    SetExtensionEnabled {
        file: String,
        enabled: bool,
    },
    ReloadExtension(String),
    LoadExtensionSettings(String),
    SaveExtensionSettings {
        slug: String,
        patch: Value,
    },
    RunExtensionCommand {
        id: ConversationId,
        command_id: String,
        args: String,
    },
    StopExtensionCommand {
        id: ConversationId,
        task_id: u64,
    },
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    LoadGallery {
        refresh: bool,
    },
    GalleryInstall {
        name: String,
        pin: String,
        enable_file: Option<String>,
    },
    GalleryPreviewUpdate(String),
    GalleryApplyUpdate {
        name: String,
        pin: String,
        enabled: bool,
    },
    GalleryUninstall(String),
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
    TogglePip(bool),
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    Connect {
        url: String,
        token: String,
    },
    SpawnLocalServer,
}

impl std::fmt::Debug for AppAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SwitchSession(id) => f.debug_tuple("SwitchSession").field(id).finish(),
            Self::CreateSession {
                cwd,
                title,
                worktree,
            } => f
                .debug_struct("CreateSession")
                .field("cwd", cwd)
                .field("title", title)
                .field("worktree", worktree)
                .finish(),
            Self::BrowseFs { path, hidden } => f
                .debug_struct("BrowseFs")
                .field("path", path)
                .field("hidden", hidden)
                .finish(),
            Self::UpdateSession {
                id,
                title,
                archived,
            } => f
                .debug_struct("UpdateSession")
                .field("id", id)
                .field("title", title)
                .field("archived", archived)
                .finish(),
            Self::Fork {
                id,
                entry_id,
                worktree,
            } => f
                .debug_struct("Fork")
                .field("id", id)
                .field("entry_id", entry_id)
                .field("worktree", worktree)
                .finish(),
            Self::RemoveWorktree { id, force } => f
                .debug_struct("RemoveWorktree")
                .field("id", id)
                .field("force", force)
                .finish(),
            Self::ConfigurePip {
                id,
                model,
                thinking_level,
            } => f
                .debug_struct("ConfigurePip")
                .field("id", id)
                .field("model", model)
                .field("thinking_level", thinking_level)
                .finish(),
            Self::Configure {
                id,
                model,
                thinking_level,
                cwd,
            } => f
                .debug_struct("Configure")
                .field("id", id)
                .field("model", model)
                .field("thinking_level", thinking_level)
                .field("cwd", cwd)
                .finish(),
            Self::SetPlan { id, on } => f
                .debug_struct("SetPlan")
                .field("id", id)
                .field("on", on)
                .finish(),
            Self::ApprovePlan(id) => f.debug_tuple("ApprovePlan").field(id).finish(),
            Self::Compact(id) => f.debug_tuple("Compact").field(id).finish(),
            Self::Reset(id) => f.debug_tuple("Reset").field(id).finish(),
            Self::LoadBranches(id) => f.debug_tuple("LoadBranches").field(id).finish(),
            Self::LoadPrompts(id) => f.debug_tuple("LoadPrompts").field(id).finish(),
            Self::SwitchBranch {
                id,
                name,
                create,
                track,
            } => f
                .debug_struct("SwitchBranch")
                .field("id", id)
                .field("name", name)
                .field("create", create)
                .field("track", track)
                .finish(),
            Self::SetInstructions { id, text } => f
                .debug_struct("SetInstructions")
                .field("id", id)
                .field("text", text)
                .finish(),
            Self::CompactWithInstructions { id, instructions } => f
                .debug_struct("CompactWithInstructions")
                .field("id", id)
                .field("instructions", instructions)
                .finish(),
            Self::ResetWithNote { id, note } => f
                .debug_struct("ResetWithNote")
                .field("id", id)
                .field("note", note)
                .finish(),
            Self::Submit { id, text, mode } => f
                .debug_struct("Submit")
                .field("id", id)
                .field("text", text)
                .field("mode", mode)
                .finish(),
            Self::RunShell {
                id,
                command,
                context,
            } => f
                .debug_struct("RunShell")
                .field("id", id)
                .field("command", command)
                .field("context", context)
                .finish(),
            Self::Withdraw { id, submission_id } => f
                .debug_struct("Withdraw")
                .field("id", id)
                .field("submission_id", submission_id)
                .finish(),
            Self::MoveQueued {
                id,
                submission_id,
                mode,
            } => f
                .debug_struct("MoveQueued")
                .field("id", id)
                .field("submission_id", submission_id)
                .field("mode", mode)
                .finish(),
            Self::HeldSend(id) => f.debug_tuple("HeldSend").field(id).finish(),
            Self::HeldDrop { id, key } => f
                .debug_struct("HeldDrop")
                .field("id", id)
                .field("key", key)
                .finish(),
            Self::RespondApproval { approval_id, allow } => f
                .debug_struct("RespondApproval")
                .field("approval_id", approval_id)
                .field("allow", allow)
                .finish(),
            Self::LoadArtifacts => f.write_str("LoadArtifacts"),
            Self::DeleteArtifact { id, artifact_id } => f
                .debug_struct("DeleteArtifact")
                .field("id", id)
                .field("artifact_id", artifact_id)
                .finish(),
            Self::ActSurface {
                id,
                surface_id,
                pv,
                set,
                event,
            } => f
                .debug_struct("ActSurface")
                .field("id", id)
                .field("surface_id", surface_id)
                .field("pv", pv)
                .field("set", set)
                .field("event", event)
                .finish(),
            Self::Abort(id) => f.debug_tuple("Abort").field(id).finish(),
            Self::TurnsAction { id, action } => f
                .debug_struct("TurnsAction")
                .field("id", id)
                .field("action", action)
                .finish(),
            Self::LoadProviders => f.write_str("LoadProviders"),
            Self::ProviderLogin {
                provider_id,
                login_type,
            } => f
                .debug_struct("ProviderLogin")
                .field("provider_id", provider_id)
                .field("login_type", login_type)
                .finish(),
            Self::ProviderLogout(provider_id) => {
                f.debug_tuple("ProviderLogout").field(provider_id).finish()
            }
            Self::AnswerAuthPrompt {
                flow_id,
                prompt_id,
                value,
                cancel,
            } => f
                .debug_struct("AnswerAuthPrompt")
                .field("flow_id", flow_id)
                .field("prompt_id", prompt_id)
                .field("value", &value.as_ref().map(|_| "***"))
                .field("cancel", cancel)
                .finish(),
            Self::CancelAuthFlow(flow_id) => {
                f.debug_tuple("CancelAuthFlow").field(flow_id).finish()
            }
            Self::CreateCustomProvider {
                name,
                base_url,
                api_key,
                no_key,
            } => f
                .debug_struct("CreateCustomProvider")
                .field("name", name)
                .field("base_url", base_url)
                .field("api_key", &api_key.as_ref().map(|_| "***"))
                .field("no_key", no_key)
                .finish(),
            Self::DeleteCustomProvider(name) => {
                f.debug_tuple("DeleteCustomProvider").field(name).finish()
            }
            Self::RestartServer => f.write_str("RestartServer"),
            Self::SetModelAutoCompact { model, tokens } => f
                .debug_struct("SetModelAutoCompact")
                .field("model", model)
                .field("tokens", tokens)
                .finish(),
            Self::UpdateServerSetting { key, value } => f
                .debug_struct("UpdateServerSetting")
                .field("key", key)
                .field("value", value)
                .finish(),
            Self::SetSubagentModel { model, allowed } => f
                .debug_struct("SetSubagentModel")
                .field("model", model)
                .field("allowed", allowed)
                .finish(),
            Self::RefreshModels => f.write_str("RefreshModels"),
            Self::InstallGuardModel => f.write_str("InstallGuardModel"),
            Self::LoadUsage => f.write_str("LoadUsage"),
            Self::RefreshUsage(provider) => f.debug_tuple("RefreshUsage").field(provider).finish(),
            Self::LoadSpend => f.write_str("LoadSpend"),
            Self::SetSessionBudget { session, budget } => f
                .debug_struct("SetSessionBudget")
                .field("session", session)
                .field("budget", budget)
                .finish(),
            Self::LoadMemory { id, pending_all } => f
                .debug_struct("LoadMemory")
                .field("id", id)
                .field("pending_all", pending_all)
                .finish(),
            Self::AddMemory { id, text, scope } => f
                .debug_struct("AddMemory")
                .field("id", id)
                .field("text", text)
                .field("scope", scope)
                .finish(),
            Self::ApproveMemory {
                id,
                lesson_id,
                text,
                forget,
                pending_all,
            } => f
                .debug_struct("ApproveMemory")
                .field("id", id)
                .field("lesson_id", lesson_id)
                .field("text", text)
                .field("forget", forget)
                .field("pending_all", pending_all)
                .finish(),
            Self::DiscardMemory {
                id,
                lesson_id,
                pending_all,
            } => f
                .debug_struct("DiscardMemory")
                .field("id", id)
                .field("lesson_id", lesson_id)
                .field("pending_all", pending_all)
                .finish(),
            Self::RemoveMemory { id, lesson_id } => f
                .debug_struct("RemoveMemory")
                .field("id", id)
                .field("lesson_id", lesson_id)
                .finish(),
            Self::CreateSchedule {
                id,
                when,
                compact_before,
            } => f
                .debug_struct("CreateSchedule")
                .field("id", id)
                .field("when", when)
                .field("compact_before", compact_before)
                .finish(),
            Self::PauseSchedule {
                id,
                schedule_id,
                paused,
            } => f
                .debug_struct("PauseSchedule")
                .field("id", id)
                .field("schedule_id", schedule_id)
                .field("paused", paused)
                .finish(),
            Self::CancelSchedule { id, schedule_id } => f
                .debug_struct("CancelSchedule")
                .field("id", id)
                .field("schedule_id", schedule_id)
                .finish(),
            Self::LoadBackground(id) => f.debug_tuple("LoadBackground").field(id).finish(),
            Self::LoadBackgroundOutput { id, task_id } => f
                .debug_struct("LoadBackgroundOutput")
                .field("id", id)
                .field("task_id", task_id)
                .finish(),
            Self::StopBackground { id, task_id } => f
                .debug_struct("StopBackground")
                .field("id", id)
                .field("task_id", task_id)
                .finish(),
            Self::LoadHooks => f.write_str("LoadHooks"),
            Self::CreateHook {
                target,
                name,
                instructions,
            } => f
                .debug_struct("CreateHook")
                .field("target", target)
                .field("name", name)
                .field("instructions", instructions)
                .finish(),
            Self::RemoveHook(id) => f.debug_tuple("RemoveHook").field(id).finish(),
            Self::RemoveRepoWatch(id) => f.debug_tuple("RemoveRepoWatch").field(id).finish(),
            Self::LoadPiSessions(cwd) => f.debug_tuple("LoadPiSessions").field(cwd).finish(),
            Self::ContinuePiSession(id) => f.debug_tuple("ContinuePiSession").field(id).finish(),
            Self::LoadRunningBoard => f.write_str("LoadRunningBoard"),
            Self::SubscribePeeks(ids) => f.debug_tuple("SubscribePeeks").field(ids).finish(),
            Self::LoadSubagentsBoard => f.write_str("LoadSubagentsBoard"),
            Self::LoadChanges(id) => f.debug_tuple("LoadChanges").field(id).finish(),
            Self::LoadDiff { id, path } => f
                .debug_struct("LoadDiff")
                .field("id", id)
                .field("path", path)
                .finish(),
            Self::RevertChange { id, path, is_new } => f
                .debug_struct("RevertChange")
                .field("id", id)
                .field("path", path)
                .field("is_new", is_new)
                .finish(),
            Self::LoadFiles(id) => f.debug_tuple("LoadFiles").field(id).finish(),
            Self::ViewFile { id, path, .. } => f
                .debug_struct("ViewFile")
                .field("id", id)
                .field("path", path)
                .finish(),
            Self::LoadBrowser(id) => f.debug_tuple("LoadBrowser").field(id).finish(),
            Self::BrowserAction { id, action, body } => f
                .debug_struct("BrowserAction")
                .field("id", id)
                .field("action", action)
                .field("body", body)
                .finish(),
            Self::SendChat {
                id,
                text,
                quote_entry_id,
            } => f
                .debug_struct("SendChat")
                .field("id", id)
                .field("text", text)
                .field("quote_entry_id", quote_entry_id)
                .finish(),
            Self::ToggleReaction {
                id,
                entry_id,
                emoji,
            } => f
                .debug_struct("ToggleReaction")
                .field("id", id)
                .field("entry_id", entry_id)
                .field("emoji", emoji)
                .finish(),
            Self::TogglePin { id, entry_id } => f
                .debug_struct("TogglePin")
                .field("id", id)
                .field("entry_id", entry_id)
                .finish(),
            Self::SaveNotes { id, text, rev } => f
                .debug_struct("SaveNotes")
                .field("id", id)
                .field("text", text)
                .field("rev", rev)
                .finish(),
            Self::LoadExtensions => f.write_str("LoadExtensions"),
            Self::SetExtensionEnabled { file, enabled } => f
                .debug_struct("SetExtensionEnabled")
                .field("file", file)
                .field("enabled", enabled)
                .finish(),
            Self::ReloadExtension(file) => f.debug_tuple("ReloadExtension").field(file).finish(),
            Self::LoadExtensionSettings(slug) => {
                f.debug_tuple("LoadExtensionSettings").field(slug).finish()
            }
            Self::SaveExtensionSettings { slug, patch } => f
                .debug_struct("SaveExtensionSettings")
                .field("slug", slug)
                .field("patch", patch)
                .finish(),
            Self::RunExtensionCommand {
                id,
                command_id,
                args,
            } => f
                .debug_struct("RunExtensionCommand")
                .field("id", id)
                .field("command_id", command_id)
                .field("args", args)
                .finish(),
            Self::StopExtensionCommand { id, task_id } => f
                .debug_struct("StopExtensionCommand")
                .field("id", id)
                .field("task_id", task_id)
                .finish(),
            Self::LoadGallery { refresh } => f
                .debug_struct("LoadGallery")
                .field("refresh", refresh)
                .finish(),
            Self::GalleryInstall {
                name,
                pin,
                enable_file,
            } => f
                .debug_struct("GalleryInstall")
                .field("name", name)
                .field("pin", pin)
                .field("enable_file", enable_file)
                .finish(),
            Self::GalleryPreviewUpdate(name) => {
                f.debug_tuple("GalleryPreviewUpdate").field(name).finish()
            }
            Self::GalleryApplyUpdate { name, pin, enabled } => f
                .debug_struct("GalleryApplyUpdate")
                .field("name", name)
                .field("pin", pin)
                .field("enabled", enabled)
                .finish(),
            Self::GalleryUninstall(name) => f.debug_tuple("GalleryUninstall").field(name).finish(),
            Self::TogglePip(on) => f.debug_tuple("TogglePip").field(on).finish(),
            Self::Connect { url, token: _ } => f
                .debug_struct("Connect")
                .field("url", url)
                .field("token", &"***")
                .finish(),
            Self::SpawnLocalServer => f.write_str("SpawnLocalServer"),
        }
    }
}

#[cfg(test)]
mod t56_tests {
    use super::*;

    #[test]
    fn t56_sd04_empty_room_display_title_is_new_session() {
        let mut room = RoomState::default();
        assert_eq!(room.display_title(), "New session");

        room.header.title = "   \t ".to_string();
        assert_eq!(room.display_title(), "New session");

        room.header.title = "Fix auth bug".to_string();
        assert_eq!(room.display_title(), "Fix auth bug");
    }
}

#[cfg(test)]
mod t23_tests {
    use super::*;

    #[test]
    fn t23_sec08_debug_redacts_token() {
        let connect_secret = "t23-connect-secret-token";
        let action = AppAction::Connect {
            url: "http://127.0.0.1:8787".to_string(),
            token: connect_secret.to_string(),
        };
        let action_dbg = format!("{action:?}");
        assert!(
            !action_dbg.contains(connect_secret),
            "AppAction::Connect Debug leaked token: {action_dbg}"
        );
        assert!(
            action_dbg.contains("***"),
            "AppAction::Connect Debug should print redacted marker: {action_dbg}"
        );
        assert!(
            action_dbg.contains("http://127.0.0.1:8787"),
            "AppAction::Connect Debug should preserve url: {action_dbg}"
        );

        let api_secret = "t23-custom-provider-api-key";
        let provider_action = AppAction::CreateCustomProvider {
            name: "my-provider".to_string(),
            base_url: "https://api.example.com".to_string(),
            api_key: Some(api_secret.to_string()),
            no_key: false,
        };
        let provider_dbg = format!("{provider_action:?}");
        assert!(
            !provider_dbg.contains(api_secret),
            "AppAction::CreateCustomProvider Debug leaked api_key: {provider_dbg}"
        );
        assert!(
            provider_dbg.contains("***"),
            "AppAction::CreateCustomProvider Debug should print redacted marker: {provider_dbg}"
        );

        let mut st = AppState::new();
        st.server_url = "http://127.0.0.1:8787".to_string();
        st.server_token = "t23-state-server-token".to_string();
        st.server_tokens.insert(
            "http://127.0.0.1:8787".to_string(),
            "t23-state-origin-token".to_string(),
        );
        st.pending_connect_token = Some((
            "http://127.0.0.1:8788".to_string(),
            "t23-state-pending-token".to_string(),
        ));
        let st_dbg = format!("{st:?}");
        assert!(
            !st_dbg.contains("t23-state-server-token"),
            "AppState Debug leaked server_token: {st_dbg}"
        );
        assert!(
            !st_dbg.contains("t23-state-origin-token"),
            "AppState Debug leaked server_tokens value: {st_dbg}"
        );
        assert!(
            !st_dbg.contains("t23-state-pending-token"),
            "AppState Debug leaked pending_connect_token: {st_dbg}"
        );
        assert!(
            st_dbg.contains("***"),
            "AppState Debug should print redacted marker: {st_dbg}"
        );
    }
}

#[cfg(test)]
mod t65_tests {
    use pp_protocol::types::SessionListItem;

    use super::AppState;

    /// X-210: `mark_session_seen` keeps the max `seen_at` timestamp and bumps `sessions_rev`
    /// only when the stored timestamp actually grows (matching the T-10 `ServerEvent::Seen` rule).
    #[test]
    fn t65_x210_mark_session_seen_never_lowers() {
        let mut st = AppState::default();
        st.sessions.push(SessionListItem {
            id: 7,
            updated_at: 500,
            ended_at: Some(400),
            chat_at: Some(300),
            ..SessionListItem::default()
        });

        // Initial mark sets seen_at and bumps sessions_rev.
        let rev0 = st.sessions_rev;
        st.mark_session_seen(7);
        assert_eq!(st.seen_at.get(&7), Some(&500));
        assert_eq!(
            st.sessions_rev,
            rev0.wrapping_add(1),
            "first seen mark must bump sessions_rev"
        );

        // Calling mark_session_seen again at the same timestamp must not bump sessions_rev.
        let rev1 = st.sessions_rev;
        st.mark_session_seen(7);
        assert_eq!(st.seen_at.get(&7), Some(&500));
        assert_eq!(
            st.sessions_rev, rev1,
            "equal timestamp must not bump sessions_rev"
        );

        // A newer seen_at synced from another device must never be lowered by opening locally.
        st.seen_at.insert(7, 1_000);
        let rev2 = st.sessions_rev;
        st.mark_session_seen(7);
        assert_eq!(
            st.seen_at.get(&7),
            Some(&1_000),
            "X-210: mark_session_seen must never lower a newer seen_at"
        );
        assert_eq!(
            st.sessions_rev, rev2,
            "X-210: mark_session_seen must not bump sessions_rev when seen_at does not grow"
        );

        // Once the session has newer activity, mark_session_seen advances seen_at and bumps rev.
        st.sessions[0].ended_at = Some(1_500);
        st.mark_session_seen(7);
        assert_eq!(st.seen_at.get(&7), Some(&1_500));
        assert_eq!(
            st.sessions_rev,
            rev2.wrapping_add(1),
            "growing seen_at must bump sessions_rev"
        );
    }
}
