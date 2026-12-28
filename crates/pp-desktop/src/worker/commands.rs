use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use pp_protocol::types::{
    AutoCleanupPreview, AutoCleanupStatus, CustomProviderInput, ExtensionsResponse, ListedModel,
    ScheduledPurge, WorktreeInventory,
};
use pp_protocol::{
    AgyRunSummary, AgyStepsResponse, Attachment, CleanupJobResponse, CleanupPlanResponse,
    ClientEntry, ConversationId, DesignArtifactSummary, DesignCheckResponse, DesignDetailResponse,
    DesignExportResponse, DesignSystemResponse, ProjectTrust, ServerEvent, TrustChoice,
    TypingPlace, UploadedAttachment,
};
use pp_state::{AppAction, SendMode};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DesignCheckTarget {
    pub conv_id: ConversationId,
    pub artifact_id: String,
    pub version: u32,
    pub viewport: String,
    pub canvas_size: (u32, u32),
    pub color_scheme: String,
    pub mode: Option<String>,
    pub revision: Option<String>,
}

/// Unified command channel from the UI thread to the background Tokio worker.
///
/// Variants are grouped in lanes (`// lane: …`). Add a new variant at the end of its own lane,
/// in `is_passive` below, and in the same lane of `dispatch.rs`.
#[derive(Debug, Clone)]
pub enum BackendCommand {
    /// Existing `pp_state::AppAction` commands.
    App(AppAction),

    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    MarkSeen {
        items: Vec<(ConversationId, u64)>,
    },
    /// Tells the server whether this window is in view (`POST /api/visibility`, P-046): the
    /// server shows the person away, and sends notifications only while it is not.
    SetVisibility {
        tab: String,
        visible: bool,
    },
    /// Reads one Pi CLI session before it is continued (`GET /api/pi-sessions/preview`, P-027).
    LoadPiSessionPreview {
        path: String,
    },
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    SetFolderFavorite {
        path: String,
        starred: bool,
    },
    CreateFolder {
        path: String,
    },
    /// Makes or changes one of the person's workspaces.
    SaveWorkspace {
        /// The sheet that it comes from.
        draft: String,
        change: Box<pp_protocol::types::WorkspaceChange>,
    },
    /// Takes the name of a workspace away.
    DeleteWorkspace {
        id: String,
        name: String,
        folders: Vec<String>,
    },
    RestoreWorkspace(Box<pp_protocol::types::DeletedWorkspace>),
    LoadSessionTags,
    UpdateSessionTags {
        ids: Vec<ConversationId>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    CleanupPlan {
        ids: Option<Vec<ConversationId>>,
        older_than_days: Option<u32>,
    },
    CleanupWorktrees {
        ids: Vec<ConversationId>,
    },
    CleanupRemove {
        ids: Vec<ConversationId>,
    },
    CleanupJob,
    /// Scans Pocket's managed worktree roots, stale Git records, and retained branches (P-018).
    CleanupWorktreeInventory,
    /// Removes eligible worktree(s) from the inventory and refreshes inventory & plan (P-018).
    CleanupInventoryRemoveWorktrees {
        ids: Vec<ConversationId>,
        older_than_days: Option<u32>,
    },
    /// Reads automatic worktree cleanup status (P-018).
    CleanupAutoStatus,
    /// Previews which archived worktrees qualify for automatic cleanup (P-018).
    CleanupAutoPreview {
        idle_days: Option<u32>,
        open_confirm: bool,
    },
    /// Updates automatic worktree cleanup config (`enabled` and/or `idle_days`, P-018).
    CleanupAutoConfig {
        enabled: Option<bool>,
        idle_days: Option<u32>,
    },
    /// Schedules a database purge (and optional compaction) for the next server restart (P-018).
    CleanupSchedulePurge {
        compact: bool,
        older_than_days: Option<u32>,
    },
    /// Cancels a scheduled database purge (P-018).
    CleanupCancelPurge {
        older_than_days: Option<u32>,
    },
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    LoadEarlierHistory {
        id: ConversationId,
        before: Option<u64>,
        around: Option<u64>,
        until: Option<u64>,
    },
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    LoadWorktreePreview {
        conv_id: Option<ConversationId>,
        cwd: Option<String>,
    },
    /// Loads earlier entries of the active context: `rows` rows (default
    /// [`pp_state::EARLIER_CONTEXT_ROWS`]) before the entry `before`, the first loaded id
    /// (`pp_state::earlier_anchor`).
    LoadEarlierContext {
        id: ConversationId,
        before: u64,
        rows: Option<u32>,
    },
    LoadFullEntry {
        id: ConversationId,
        entry_id: u64,
    },
    ExportMarkdown {
        id: ConversationId,
    },
    /// Stops a running `!` shell command in `conv_id` (P-088).
    StopShell {
        conv_id: ConversationId,
        task_id: u64,
    },
    /// Fetches project trust status for `id` (`GET /api/c/:id/trust`, P-050).
    LoadTrust {
        id: ConversationId,
    },
    /// Saves the owner's project trust choice (`POST /api/c/:id/trust`, P-050).
    SetTrust {
        id: ConversationId,
        choice: TrustChoice,
    },
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    ForkSession {
        id: ConversationId,
        entry_id: Option<u64>,
        worktree: bool,
    },
    ResendEntry {
        id: ConversationId,
        entry_id: u64,
        text: Option<String>,
        model: Option<(String, String)>,
        worktree: bool,
    },
    /// The composer's send (P-121, P-129). The worker answers with
    /// [`BackendEvent::SubmitAccepted`] or [`BackendEvent::SubmitFailed`].
    SubmitWithAttachments {
        id: ConversationId,
        text: String,
        mode: SendMode,
        attachments: Vec<Attachment>,
        /// Kept for the same message until the server accepts it.
        request_id: String,
        /// "Send @files along": the files the message names with `@` go along.
        inline_files: bool,
    },
    /// A message to PiP with a quote's source session `about` (X-289, X-297, `web/pip.js` `send`).
    /// The worker answers with [`BackendEvent::SubmitAccepted`] or [`BackendEvent::SubmitFailed`].
    SubmitToPip {
        id: ConversationId,
        text: String,
        mode: SendMode,
        about: Option<ConversationId>,
        /// Kept for the same message until the server accepts it.
        request_id: String,
        attachments: Vec<Attachment>,
    },
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    /// Takes one's own queued message back into the composer (`POST /api/c/:id/edit-queued`, P-144).
    EditQueued {
        conv_id: ConversationId,
        submission_id: u64,
    },
    /// Takes one's own held message back into the composer (`POST /api/c/:id/held`, P-145).
    EditHeld {
        conv_id: ConversationId,
        key: String,
    },
    // ── lane: composer.input ──────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    UploadAttachment {
        conv_id: ConversationId,
        local_id: u64,
        path: PathBuf,
    },
    /// Tells others in `id` where this person is typing, or `None` when stopped (P-049).
    SendTyping {
        id: ConversationId,
        place: Option<TypingPlace>,
    },
    // ── lane: composer.slash ──────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    /// Sets the session's verification goal (`POST /api/c/:id/goal { command }`, P-130).
    SetGoal {
        id: ConversationId,
        command: String,
        /// Composer sending record id so a failure restores the typed command (T-39).
        request_id: Option<String>,
    },
    /// Drops or dismisses the session's goal (`POST /api/c/:id/goal { clear: true }`, P-130).
    ClearGoal {
        id: ConversationId,
    },
    /// Starts watching a pull request for this session (`POST /api/c/:id/watch`, P-132).
    WatchPr {
        id: ConversationId,
        pr: Option<String>,
        /// Composer sending record id so a failure restores the typed command (T-39).
        request_id: Option<String>,
    },
    /// Stops or dismisses the session's pull request watch (`POST /api/c/:id/watch { stop: true }`, P-132).
    UnwatchPr {
        id: ConversationId,
    },
    // ── lane: transcript.view ─────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    FetchEntryImage {
        conv_id: ConversationId,
        entry_id: u64,
        index: usize,
    },
    // ── lane: transcript.tools ────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    // ── lane: transcript.cards ────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    RespondApprovalWithValues {
        id: String,
        allow: bool,
        values: Option<HashMap<String, String>>,
    },
    LoadArtifactContent {
        conv_id: ConversationId,
        artifact_id: String,
        version: String,
    },
    LoadShares {
        conv_id: ConversationId,
    },
    CreateShare {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        hours: Option<u32>,
    },
    RevokeShare {
        conv_id: ConversationId,
        token: String,
    },
    LoadAskSomeone {
        conv_id: ConversationId,
    },
    CreateAskSomeoneLink {
        conv_id: ConversationId,
        qid: String,
        hours: u32,
    },
    DeleteAskSomeoneLink {
        conv_id: ConversationId,
        qid: String,
    },
    DeleteAskSomeone {
        conv_id: ConversationId,
        qid: String,
    },
    MarkAskSomeoneUsed {
        conv_id: ConversationId,
        qid: String,
    },
    DownloadArtifact {
        conv_id: ConversationId,
        artifact_id: String,
        artifact_type: String,
        version: Option<u32>,
        dest_dir: Option<PathBuf>,
    },
    Widget {
        scope: Arc<WidgetScope>,
        ticket: uuid::Uuid,
        request: Box<pp_protocol::client::widgets::Request>,
    },
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    /// Asks the provider limit gate to try the waiting run right now (`POST /api/c/:id/limit/retry`, P-087).
    RetryLimit {
        conv_id: ConversationId,
    },
    /// A live message delta did not fit (ST-08): connect the event stream again for a full view.
    /// The worker loop runs it (`spawn/connect.rs` `resync`).
    Resync,
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    /// Discovers models listed by an OpenAI-compatible endpoint (`POST /api/custom-providers/discover`, P-170).
    DiscoverCustomModels {
        base_url: String,
        api_key: Option<String>,
        saved_id: Option<String>,
    },
    /// Creates a custom provider with its chosen models (`POST /api/custom-providers`, P-169).
    CreateCustomProvider {
        input: CustomProviderInput,
    },
    /// Updates an existing custom provider (`PUT /api/custom-providers/:id`, P-171).
    UpdateCustomProvider {
        id: String,
        input: CustomProviderInput,
    },
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    LoadUpdatesStatus,
    CheckUpdates,
    ApplyUpdates {
        confirm_warning: bool,
        allow_busy: bool,
    },
    /// Installs the newest supported server release (`compat::server_update_spec`) into the
    /// managed server folder (X-41).
    UpdateManagedServer,
    /// The preference `check_app_updates`; the first one starts the app update schedule (UPD).
    SetAppUpdateChecks {
        enabled: bool,
    },
    /// Asks GitHub for a newer Pi Pocket Desktop now (UPD).
    CheckAppUpdate,
    /// Downloads, verifies and installs this release of Pi Pocket Desktop (UPD).
    ApplyAppUpdate {
        release: Box<crate::updater::Release>,
    },
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    /// Sets or clears a person's spend limit (`POST /api/spend { person, budget }`, P-172).
    SetPersonBudget {
        person: String,
        budget: Option<f64>,
    },
    LoadCodexUsage {
        connection: String,
        request_id: uuid::Uuid,
        fresh: bool,
    },
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    /// Creates a scheduled message (quick words or structured data) with device `zone` (P-177, P-178).
    AddSchedule {
        conv_id: ConversationId,
        schedule: pp_protocol::types::NewSchedule,
    },
    /// Updates an existing scheduled message (`PUT /schedules/:id`, P-179).
    UpdateSchedule {
        conv_id: ConversationId,
        schedule_id: String,
        change: pp_protocol::types::ScheduleChange,
    },
    /// Edits a memory lesson's text (`POST /memory/:lessonId`, P-173).
    EditMemory {
        conv_id: ConversationId,
        lesson_id: String,
        text: String,
        pending_all: bool,
    },
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    CreateHookWith(pp_protocol::types::NewHook),
    UpdateHookInstructions {
        hook_id: String,
        instructions: String,
    },
    RotateHookSecret {
        hook_id: String,
    },
    SetRepoWatchAnyone {
        watch_id: String,
        anyone: bool,
    },
    /// Polls a background task's output slice from byte offset `from` for live tailing (P-197).
    PollBackgroundOutput {
        conv_id: ConversationId,
        task_id: u64,
        attempt_id: Option<String>,
        from: Option<u64>,
        chars: usize,
    },
    /// Loads a page of job status and recent adverse outcomes (`GET /background/jobs`, P-198).
    LoadBackgroundJobs {
        conv_id: ConversationId,
        after: Option<String>,
    },
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    LoadRunningBoard,
    StopTask {
        conv_id: ConversationId,
        kind: String,
        task_id: u64,
    },
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    DismissSubagent {
        conv_id: ConversationId,
        at: u64,
    },
    SetSubagentHidden {
        conv_id: ConversationId,
        hidden: bool,
        at: Option<u64>,
    },
    SubscribeSubagents {
        on: bool,
    },
    LoadSubagentsBoard,
    /// Team bar "Stop jobs" (X-102): loads `GET /api/c/:id/background` and stops each running
    /// job, as the web does in the click.
    StopWorkerBackgroundJobs {
        conv_id: ConversationId,
    },
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    LoadDiffContext {
        conv_id: ConversationId,
        path: String,
        file_idx: usize,
    },
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    StartBrowserFrames {
        conv_id: ConversationId,
    },
    StopBrowserFrames,
    SendBrowserInput {
        conv_id: ConversationId,
        events: Vec<Value>,
    },
    FetchFileImage {
        conv_id: ConversationId,
        path: String,
    },
    /// The file of an image in a reply (`![alt](path)`).
    FetchReplyImage {
        conv_id: ConversationId,
        path: String,
        /// The number of the request, which its answer carries.
        request: u64,
    },
    /// Downloads a session file from the server and writes it to `dest` (P-204).
    DownloadSessionFile {
        conv_id: ConversationId,
        path: String,
        dest: std::path::PathBuf,
    },
    /// Asks the server to reveal `path` in the host OS file manager (owner only, P-205).
    RevealSessionPath {
        conv_id: ConversationId,
        path: String,
    },
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    CreateInvite {
        role: Option<String>,
        session: Option<ConversationId>,
        minutes: Option<u32>,
    },
    CancelInvite {
        code: String,
    },
    SwitchAccessMode {
        mode: String,
    },
    ListUsers,
    UpdateUser {
        user_id: String,
        patch: Value,
    },
    RemoveUser {
        user_id: String,
    },
    /// Updates this person's display name (`POST /api/me { name }`, P-041).
    SetMyName {
        name: String,
    },
    /// Uploads a new profile photo from `path` (`POST /api/me/avatar`, P-048).
    UploadAvatar {
        path: PathBuf,
    },
    /// Removes this person's profile photo (`DELETE /api/me/avatar`, P-048).
    RemoveAvatar,
    /// Fetches a person's profile photo (`GET /api/avatar/:id?v=<version>`, P-048).
    FetchAvatar {
        user_id: String,
        version: u64,
    },
    /// Ends this sign-in (`POST /api/logout`) and disconnects this server (P-042).
    SignOut,
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    LoadDesktopTheme,
    SetDesktopThemePolling {
        enabled: bool,
    },
    /// GET `/api/themes`; the list comes back as a `themes` event (P-051).
    LoadServerThemes,
    /// Reads the `--o-*` tokens of server themes' stylesheets (X-35): `(theme id, rev, paths)`.
    LoadThemeStylesheets {
        sheets: Vec<(String, Option<String>, Vec<String>)>,
    },
    /// PUT `/api/themes/default`: `(look, colors)` for new browsers, or `None` (P-053, owner).
    SetThemeDefault {
        choice: Option<(String, String)>,
        message: String,
    },
    /// POST `/api/themes/duplicate` (owner).
    DuplicateTheme {
        from: String,
        name: String,
        colors_only: bool,
    },
    /// PUT `/api/themes/:id/fonts` (P-052, owner).
    SetThemeFonts {
        theme_id: String,
        change: pp_protocol::types::ThemeFontsChange,
    },
    /// GET `/api/themes/:id/edit`, then a new session in the theme's folder with its first message.
    EditThemeWithPi {
        theme_id: String,
    },
    /// DELETE `/api/themes/:id` (owner).
    DeleteTheme {
        theme_id: String,
    },
    /// GET `/api/theme/wallpaper`: fetches the desktop theme's wallpaper image (P-054).
    FetchThemeWallpaper {
        stamp: String,
    },
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    OpenInWebApp {
        target: String,
        owner: bool,
    },
    LoadClassifierActivity,
    /// GET `/api/extensions` for the feature switches; `load` says which request it answers.
    LoadFeatures {
        load: u64,
    },
    /// POST `/api/extensions/:file` from a feature switch.
    SwitchFeature {
        file: String,
        enabled: bool,
    },
    /// POST `/api/onboarding` (owner).
    FinishSetup,
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    LoadGallerySource {
        name: String,
    },
    StartGalleryReview {
        name: String,
    },
    LoadGallerySettings,
    SaveGallerySettings {
        index: String,
    },
    LoadGalleryShare {
        file: String,
    },
    // ── lane: extensions.relay ────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    LoadRelayConnectors,
    ToggleRelayConnector {
        id: String,
        input: Box<pp_protocol::types::RelayConnectorInput>,
    },
    DeleteRelayConnector {
        id: String,
    },
    CreateRelayConnector {
        input: Box<pp_protocol::types::RelayConnectorInput>,
    },
    UpdateRelayConnector {
        id: String,
        input: Box<pp_protocol::types::RelayConnectorInput>,
    },
    // ── lane: extensions.sandbox ──────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    LoadSandboxStatus,
    StartSandboxSetup,
    CreateSandbox {
        request: Box<pp_protocol::types::GondolinCreateSandbox>,
    },
    StopSandbox {
        id: String,
    },
    ResetSandbox {
        id: String,
    },
    DeleteSandbox {
        id: String,
    },
    LoadSandboxDiff {
        id: String,
    },
    ApplySandbox {
        id: String,
        request: Box<pp_protocol::types::GondolinApplyRequest>,
    },
    // ── lane: extensions.hush ────────────────────────────────────────
    //    extensions.hush: add new items at the end of this lane.
    // ── end of extensions.hush lane header ──
    LoadHushStatus,
    HushSetup,
    HushRemove,
    HushSetTier {
        tier: String,
    },
    LoadLocalClassifier,
    SetupLocalClassifier,
    RemoveLocalClassifier,
    LoadPippenStatus,
    PippenSetup,
    PippenRemove,
    // ── lane: design ──────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    LoadDesignArtifacts {
        conv_id: ConversationId,
    },
    LoadDesignDetail {
        conv_id: ConversationId,
        artifact_id: String,
    },
    ExportDesign {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        format: String,
        viewport: Option<String>,
        tweaks: Option<Value>,
        slide: Option<u32>,
    },
    RestoreDesignVersion {
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
    },
    AddDesignComment {
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
        text: String,
        selector: Option<String>,
        picked: Option<Box<pp_protocol::types::DesignCommentTarget>>,
    },
    ToggleDesignComment {
        conv_id: ConversationId,
        artifact_id: String,
        comment_id: String,
        resolved: bool,
    },
    DeleteDesignComment {
        conv_id: ConversationId,
        artifact_id: String,
        comment_id: String,
    },
    AcceptDesignFinding {
        conv_id: ConversationId,
        artifact_id: String,
        finding_id: String,
        rule: String,
        message: String,
    },
    UnacceptDesignFinding {
        conv_id: ConversationId,
        artifact_id: String,
        finding_id: String,
    },
    LoadDesignSystem {
        conv_id: ConversationId,
        /// Optional `?revision=` for quiet reloads (X-325).
        revision: Option<String>,
    },
    RunDesignCheck {
        target: DesignCheckTarget,
        request: u64,
    },
    FixDesignExact {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        viewport: String,
        color_scheme: Option<String>,
        mode: Option<String>,
    },
    /// `POST c/:id/system` (P-226): saves token edits and guidelines, or adds or removes a mode.
    SaveDesignSystem {
        conv_id: ConversationId,
        change: Box<pp_protocol::types::DesignSystemChange>,
        kind: DesignSaveKind,
    },
    /// `POST c/:id/system/docs` (P-227): publishes the design system documentation page as an artifact.
    PublishDesignSystemDocs {
        conv_id: ConversationId,
    },
    /// `POST c/:id/system/export` (P-227): exports compiled tokens as a zip in the session folder.
    ExportDesignSystem {
        conv_id: ConversationId,
    },
    /// `POST c/:id/designs/:artifact/resolve` (P-223): resolves multiple comments at once.
    ResolveDesignCommentsBatch {
        conv_id: ConversationId,
        artifact_id: String,
        ids: Vec<String>,
    },
    /// `POST c/:id/designs/:artifact/tweaks` (P-225): saves or clears this person's tweak values.
    SaveDesignTweaks {
        conv_id: ConversationId,
        artifact_id: String,
        values: Option<Value>,
    },
    /// `GET /a/:conv/:artifact/:version` (P-225, P-222): loads HTML source to read tweaks manifest and deck slides.
    LoadDesignSource {
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
    },
    StartDesignLive {
        conv_id: ConversationId,
        serial: u64,
        request: Box<pp_protocol::types::DesignRenderRequest>,
        present: bool,
        lease: super::DesignLiveLease,
    },
    RenderDesign {
        conv_id: ConversationId,
        serial: u64,
        request: Box<pp_protocol::types::DesignRenderRequest>,
        point: Option<pp_protocol::types::DesignPoint>,
    },
    // ── lane: agy ─────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    LoadAgyRuns {
        conv_id: ConversationId,
    },
    LoadAgySteps {
        conv_id: ConversationId,
        run_id: String,
        since: u64,
        r#gen: String,
        tail: usize,
    },
    StartAgyPolling {
        conv_id: ConversationId,
        run_id: String,
    },
    StopAgyPolling,
    LoadAgyDiff {
        conv_id: ConversationId,
        run_id: String,
        path: String,
    },
    LoadAgyRawOutput {
        conv_id: ConversationId,
        run_id: String,
    },
    /// GET `/api/x/antigravity/models` and `/agents` for the defaults sheet pickers (P-229).
    LoadAgyCatalogs {
        refresh: bool,
    },
    StopAgyRun {
        conv_id: ConversationId,
        run_id: String,
    },
    SteerAgyRun {
        conv_id: ConversationId,
        run_id: String,
        message: String,
    },
    // ── lane: pip_voice ───────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    /// Opens microphone capture and streams 16 kHz PCM chunks to `/api/x/hush/listen` (P-148).
    StartDictation {
        session_id: u64,
    },
    /// Stops capture immediately and flushes queued PCM with `end: true` (P-148).
    StopDictation {
        session_id: u64,
    },
    /// Aborts dictation immediately, releases the microphone, and drops pending results (P-148).
    AbortDictation {
        session_id: u64,
    },
    /// Asks PiP in Assistant mode (`POST /api/pip/ask`) and long-polls `/api/pip/turns/:turn`.
    AssistantAsk {
        turn_seq: u64,
        text: String,
        request_id: String,
        visible: bool,
    },
    /// Stops following the active Assistant mode turn (PiP keeps working on the server).
    StopAssistantTurn {
        turn_seq: u64,
    },
    /// Warms up Pippen voice on the server (`POST /api/x/pippen-voice/prepare`).
    AssistantPrepareSpeech,
    /// Pre-fetches the next Pippen voice utterance (`POST /api/x/pippen-voice/speak` with `queue: true`).
    AssistantPrefetchSpeech {
        text: String,
    },
    /// Synthesizes and streams one Pippen voice utterance (`POST /api/x/pippen-voice/speak`).
    AssistantSpeak {
        turn_seq: u64,
        utterance_id: u64,
        text: String,
        queue: bool,
    },
    /// Stops active Pippen voice playback and cancels any in-flight speech synthesis.
    AssistantStopSpeech,
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    /// A Connect while a connection works (SF-01): the worker first asks the new address with
    /// the key (`GET /api/me`), and switches only when it answers. The worker loop runs it.
    /// Its `Debug` text never shows the key (X-224).
    TryConnect {
        url: String,
        token: HiddenToken,
    },
    /// The person closed the Connect dialog: a `TryConnect` that is still under way ends, and
    /// the working connection stays (SF-01). The worker loop runs it.
    CancelConnect,
    /// The app quits (CONN-FIX-7b): the worker stops every server process tree that this app
    /// started, then sets `done`. A server that the app found running stays.
    StopServersForQuit {
        done: super::QuitSignal,
    },
    /// Clears the remembered server file (`connection.json`) so the next launch uses local
    /// discovery/spawning instead.
    ForgetSavedServer,
}

/// Classifies an [`AppAction`] as passive/background (`true`) vs. user-initiated (`false`).
///
/// Passive/background loads (session switch metadata, panel auto-loads, polls, subscriptions)
/// must never raise global error banners (`ServerEvent::ActionError`). They log with `warn!`
/// and update per-panel inline error/empty state where applicable.
pub fn is_passive_action(action: &AppAction) -> bool {
    match action {
        // Lanes: a package appends new items only at the end of its own lane.
        // ── lane: sessions.list ───────────────────────────────────────────
        //    sessions.list: add new items at the end of this lane.
        // ── end of sessions.list lane header ──
        AppAction::BrowseFs { .. } => true,
        AppAction::SwitchSession(_) | AppAction::CreateSession { .. } => false,
        // ── lane: sessions.actions ────────────────────────────────────────
        //    sessions.actions: add new items at the end of this lane.
        // ── end of sessions.actions lane header ──
        AppAction::UpdateSession { .. }
        | AppAction::Fork { .. }
        | AppAction::RemoveWorktree { .. } => false,
        // ── lane: sessions.find ───────────────────────────────────────────
        //    sessions.find: add new items at the end of this lane.
        // ── end of sessions.find lane header ──
        // ── lane: conversation ────────────────────────────────────────────
        //    conversation: add new items at the end of this lane.
        // ── end of conversation lane header ──
        AppAction::LoadBranches(_) | AppAction::LoadPrompts(_) => true,
        AppAction::Configure { .. }
        | AppAction::ConfigurePip { .. }
        | AppAction::SetPlan { .. }
        | AppAction::ApprovePlan(_)
        | AppAction::Compact(_)
        | AppAction::Reset(_)
        | AppAction::SwitchBranch { .. }
        | AppAction::SetInstructions { .. }
        | AppAction::CompactWithInstructions { .. }
        | AppAction::ResetWithNote { .. } => false,
        // ── lane: composer.send ───────────────────────────────────────────
        //    composer.send: add new items at the end of this lane.
        // ── end of composer.send lane header ──
        AppAction::Submit { .. } | AppAction::RunShell { .. } => false,
        // ── lane: composer.queue ──────────────────────────────────────────
        //    composer.queue: add new items at the end of this lane.
        // ── end of composer.queue lane header ──
        AppAction::Withdraw { .. }
        | AppAction::MoveQueued { .. }
        | AppAction::HeldSend(_)
        | AppAction::HeldDrop { .. } => false,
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
        AppAction::LoadArtifacts => true,
        AppAction::RespondApproval { .. }
        | AppAction::DeleteArtifact { .. }
        | AppAction::ActSurface { .. } => false,
        // ── lane: transcript.live ─────────────────────────────────────────
        //    transcript.live: add new items at the end of this lane.
        // ── end of transcript.live lane header ──
        AppAction::Abort(_) | AppAction::TurnsAction { .. } => false,
        // ── lane: settings.providers ──────────────────────────────────────
        //    settings.providers: add new items at the end of this lane.
        // ── end of settings.providers lane header ──
        AppAction::LoadProviders => true,
        AppAction::ProviderLogin { .. }
        | AppAction::ProviderLogout(_)
        | AppAction::AnswerAuthPrompt { .. }
        | AppAction::CancelAuthFlow(_)
        | AppAction::CreateCustomProvider { .. }
        | AppAction::DeleteCustomProvider(_) => false,
        // ── lane: settings.server ─────────────────────────────────────────
        //    settings.server: add new items at the end of this lane.
        // ── end of settings.server lane header ──
        AppAction::RestartServer
        | AppAction::SetModelAutoCompact { .. }
        | AppAction::UpdateServerSetting { .. }
        | AppAction::SetSubagentModel { .. }
        | AppAction::RefreshModels
        | AppAction::InstallGuardModel => false,
        // ── lane: settings.usage ──────────────────────────────────────────
        //    settings.usage: add new items at the end of this lane.
        // ── end of settings.usage lane header ──
        AppAction::LoadUsage | AppAction::LoadSpend => true,
        AppAction::RefreshUsage(_) | AppAction::SetSessionBudget { .. } => false,
        // ── lane: tools.memory_schedules ──────────────────────────────────
        //    tools.memory_schedules: add new items at the end of this lane.
        // ── end of tools.memory_schedules lane header ──
        AppAction::LoadMemory { .. } => true,
        AppAction::AddMemory { .. }
        | AppAction::ApproveMemory { .. }
        | AppAction::DiscardMemory { .. }
        | AppAction::RemoveMemory { .. }
        | AppAction::CreateSchedule { .. }
        | AppAction::PauseSchedule { .. }
        | AppAction::CancelSchedule { .. } => false,
        // ── lane: tools.hooks_background ──────────────────────────────────
        //    tools.hooks_background: add new items at the end of this lane.
        // ── end of tools.hooks_background lane header ──
        AppAction::LoadBackground(_)
        | AppAction::LoadBackgroundOutput { .. }
        | AppAction::LoadHooks
        | AppAction::LoadPiSessions(_) => true,
        AppAction::StopBackground { .. }
        | AppAction::CreateHook { .. }
        | AppAction::RemoveHook(_)
        | AppAction::RemoveRepoWatch(_)
        | AppAction::ContinuePiSession(_) => false,
        // ── lane: boards.running ──────────────────────────────────────────
        //    boards.running: add new items at the end of this lane.
        // ── end of boards.running lane header ──
        AppAction::LoadRunningBoard => true,
        // ── lane: boards.team ─────────────────────────────────────────────
        //    boards.team: add new items at the end of this lane.
        // ── end of boards.team lane header ──
        AppAction::SubscribePeeks(_) | AppAction::LoadSubagentsBoard => true,
        // ── lane: panels.changes ──────────────────────────────────────────
        //    panels.changes: add new items at the end of this lane.
        // ── end of panels.changes lane header ──
        AppAction::LoadChanges(_) | AppAction::LoadDiff { .. } => true,
        AppAction::RevertChange { .. } => false,
        // ── lane: panels.files_browser ────────────────────────────────────
        //    panels.files_browser: add new items at the end of this lane.
        // ── end of panels.files_browser lane header ──
        AppAction::LoadFiles(_) | AppAction::LoadBrowser(_) => true,
        AppAction::ViewFile { .. } | AppAction::BrowserAction { .. } => false,
        // ── lane: people ──────────────────────────────────────────────────
        //    people: add new items at the end of this lane.
        // ── end of people lane header ──
        AppAction::SendChat { .. }
        | AppAction::ToggleReaction { .. }
        | AppAction::TogglePin { .. }
        | AppAction::SaveNotes { .. } => false,
        // ── lane: appearance ──────────────────────────────────────────────
        //    appearance: add new items at the end of this lane.
        // ── end of appearance lane header ──
        // ── lane: extensions.ui ───────────────────────────────────────────
        //    extensions.ui: add new items at the end of this lane.
        // ── end of extensions.ui lane header ──
        AppAction::LoadExtensionSettings(_) => true,
        AppAction::SetExtensionEnabled { .. }
        | AppAction::ReloadExtension(_)
        | AppAction::SaveExtensionSettings { .. }
        | AppAction::RunExtensionCommand { .. }
        | AppAction::StopExtensionCommand { .. } => false,
        // ── lane: extensions.gallery ──────────────────────────────────────
        //    extensions.gallery: add new items at the end of this lane.
        // ── end of extensions.gallery lane header ──
        AppAction::LoadGallery { refresh: false } => true,
        AppAction::LoadGallery { refresh: true }
        | AppAction::GalleryInstall { .. }
        | AppAction::GalleryPreviewUpdate(_)
        | AppAction::GalleryApplyUpdate { .. }
        | AppAction::GalleryUninstall(_) => false,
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
        AppAction::TogglePip(_) => true,
        // ── lane: notify ──────────────────────────────────────────────────
        //    notify: add new items at the end of this lane.
        // ── end of notify lane header ──
        // ── lane: protocol ────────────────────────────────────────────────
        //    protocol: add new items at the end of this lane.
        // ── end of protocol lane header ──
        AppAction::Connect { .. } | AppAction::SpawnLocalServer => false,
    }
}

impl BackendCommand {
    /// Returns `true` when this command is a passive/background load, poll, or subscription
    /// that must fail quietly (or in its own panel) rather than pushing a global toast banner.
    pub fn is_passive(&self) -> bool {
        match self {
            Self::App(action) => is_passive_action(action),

            // Lanes: a package appends new items only at the end of its own lane.
            // ── lane: sessions.list ───────────────────────────────────────────
            //    sessions.list: add new items at the end of this lane.
            // ── end of sessions.list lane header ──
            Self::MarkSeen { .. }
            | Self::SetVisibility { .. }
            | Self::LoadPiSessionPreview { .. } => true,
            // ── lane: sessions.actions ────────────────────────────────────────
            //    sessions.actions: add new items at the end of this lane.
            // ── end of sessions.actions lane header ──
            Self::LoadSessionTags
            | Self::CleanupPlan { .. }
            | Self::CleanupJob
            | Self::CleanupAutoStatus => true,
            Self::SetFolderFavorite { .. }
            | Self::CreateFolder { .. }
            | Self::SaveWorkspace { .. }
            | Self::DeleteWorkspace { .. }
            | Self::RestoreWorkspace(_)
            | Self::UpdateSessionTags { .. }
            | Self::CleanupWorktrees { .. }
            | Self::CleanupRemove { .. }
            | Self::CleanupWorktreeInventory
            | Self::CleanupInventoryRemoveWorktrees { .. }
            | Self::CleanupAutoPreview { .. }
            | Self::CleanupAutoConfig { .. }
            | Self::CleanupSchedulePurge { .. }
            | Self::CleanupCancelPurge { .. } => false,
            // ── lane: sessions.find ───────────────────────────────────────────
            //    sessions.find: add new items at the end of this lane.
            // ── end of sessions.find lane header ──
            Self::LoadEarlierHistory { .. } => true,
            // ── lane: conversation ────────────────────────────────────────────
            //    conversation: add new items at the end of this lane.
            // ── end of conversation lane header ──
            Self::LoadWorktreePreview { .. }
            | Self::LoadEarlierContext { .. }
            | Self::LoadFullEntry { .. }
            | Self::LoadTrust { .. } => true,
            Self::ExportMarkdown { .. } | Self::StopShell { .. } | Self::SetTrust { .. } => false,
            // ── lane: composer.send ───────────────────────────────────────────
            //    composer.send: add new items at the end of this lane.
            // ── end of composer.send lane header ──
            Self::ForkSession { .. }
            | Self::ResendEntry { .. }
            | Self::SubmitWithAttachments { .. }
            | Self::SubmitToPip { .. } => false,
            // ── lane: composer.queue ──────────────────────────────────────────
            //    composer.queue: add new items at the end of this lane.
            // ── end of composer.queue lane header ──
            Self::EditQueued { .. } | Self::EditHeld { .. } => false,
            // ── lane: composer.input ──────────────────────────────────────────
            //    composer.input: add new items at the end of this lane.
            // ── end of composer.input lane header ──
            Self::UploadAttachment { .. } => false,
            Self::SendTyping { .. } => true,
            // ── lane: composer.slash ──────────────────────────────────────────
            //    composer.slash: add new items at the end of this lane.
            // ── end of composer.slash lane header ──
            Self::SetGoal { .. }
            | Self::ClearGoal { .. }
            | Self::WatchPr { .. }
            | Self::UnwatchPr { .. } => false,
            // ── lane: transcript.view ─────────────────────────────────────────
            //    transcript.view: add new items at the end of this lane.
            // ── end of transcript.view lane header ──
            Self::FetchEntryImage { .. } => true,
            // ── lane: transcript.tools ────────────────────────────────────────
            //    transcript.tools: add new items at the end of this lane.
            // ── end of transcript.tools lane header ──
            // ── lane: transcript.cards ────────────────────────────────────────
            //    transcript.cards: add new items at the end of this lane.
            // ── end of transcript.cards lane header ──
            Self::LoadArtifactContent { .. }
            | Self::LoadShares { .. }
            | Self::LoadAskSomeone { .. } => true,
            Self::RespondApprovalWithValues { .. }
            | Self::CreateShare { .. }
            | Self::RevokeShare { .. }
            | Self::CreateAskSomeoneLink { .. }
            | Self::DeleteAskSomeoneLink { .. }
            | Self::DeleteAskSomeone { .. }
            | Self::MarkAskSomeoneUsed { .. }
            | Self::DownloadArtifact { .. } => false,
            Self::Widget { request, .. } => request.is_read(),
            // ── lane: transcript.live ─────────────────────────────────────────
            //    transcript.live: add new items at the end of this lane.
            // ── end of transcript.live lane header ──
            Self::RetryLimit { .. } => false,
            Self::Resync => true,
            // ── lane: settings.providers ──────────────────────────────────────
            //    settings.providers: add new items at the end of this lane.
            // ── end of settings.providers lane header ──
            Self::DiscoverCustomModels { .. }
            | Self::CreateCustomProvider { .. }
            | Self::UpdateCustomProvider { .. } => false,
            // ── lane: settings.server ─────────────────────────────────────────
            //    settings.server: add new items at the end of this lane.
            // ── end of settings.server lane header ──
            Self::LoadUpdatesStatus => true,
            Self::CheckUpdates | Self::ApplyUpdates { .. } | Self::UpdateManagedServer => false,
            Self::SetAppUpdateChecks { .. }
            | Self::CheckAppUpdate
            | Self::ApplyAppUpdate { .. } => false,
            // ── lane: settings.usage ──────────────────────────────────────────
            //    settings.usage: add new items at the end of this lane.
            // ── end of settings.usage lane header ──
            Self::SetPersonBudget { .. } => false,
            Self::LoadCodexUsage { .. } => true,
            // ── lane: tools.memory_schedules ──────────────────────────────────
            //    tools.memory_schedules: add new items at the end of this lane.
            // ── end of tools.memory_schedules lane header ──
            Self::AddSchedule { .. } | Self::UpdateSchedule { .. } | Self::EditMemory { .. } => {
                false
            }
            // ── lane: tools.hooks_background ──────────────────────────────────
            //    tools.hooks_background: add new items at the end of this lane.
            // ── end of tools.hooks_background lane header ──
            Self::CreateHookWith(_)
            | Self::UpdateHookInstructions { .. }
            | Self::RotateHookSecret { .. }
            | Self::SetRepoWatchAnyone { .. } => false,
            Self::PollBackgroundOutput { .. } | Self::LoadBackgroundJobs { .. } => true,
            // ── lane: boards.running ──────────────────────────────────────────
            //    boards.running: add new items at the end of this lane.
            // ── end of boards.running lane header ──
            Self::LoadRunningBoard => true,
            Self::StopTask { .. } => false,
            // ── lane: boards.team ─────────────────────────────────────────────
            //    boards.team: add new items at the end of this lane.
            // ── end of boards.team lane header ──
            Self::SubscribeSubagents { .. } | Self::LoadSubagentsBoard => true,
            Self::DismissSubagent { .. } | Self::SetSubagentHidden { .. } => false,
            Self::StopWorkerBackgroundJobs { .. } => false,
            // ── lane: panels.changes ──────────────────────────────────────────
            //    panels.changes: add new items at the end of this lane.
            // ── end of panels.changes lane header ──
            Self::LoadDiffContext { .. } => true,
            // ── lane: panels.files_browser ────────────────────────────────────
            //    panels.files_browser: add new items at the end of this lane.
            // ── end of panels.files_browser lane header ──
            Self::FetchFileImage { .. }
            | Self::FetchReplyImage { .. }
            | Self::StartBrowserFrames { .. }
            | Self::StopBrowserFrames => true,
            Self::SendBrowserInput { .. }
            | Self::DownloadSessionFile { .. }
            | Self::RevealSessionPath { .. } => false,
            // ── lane: people ──────────────────────────────────────────────────
            //    people: add new items at the end of this lane.
            // ── end of people lane header ──
            Self::ListUsers | Self::FetchAvatar { .. } => true,
            Self::CreateInvite { .. }
            | Self::CancelInvite { .. }
            | Self::SwitchAccessMode { .. }
            | Self::UpdateUser { .. }
            | Self::RemoveUser { .. }
            | Self::SetMyName { .. }
            | Self::UploadAvatar { .. }
            | Self::RemoveAvatar
            | Self::SignOut => false,
            // ── lane: appearance ──────────────────────────────────────────────
            //    appearance: add new items at the end of this lane.
            // ── end of appearance lane header ──
            Self::LoadDesktopTheme | Self::SetDesktopThemePolling { .. } => true,
            Self::LoadServerThemes
            | Self::LoadThemeStylesheets { .. }
            | Self::FetchThemeWallpaper { .. } => true,
            Self::SetThemeDefault { .. }
            | Self::DuplicateTheme { .. }
            | Self::SetThemeFonts { .. }
            | Self::EditThemeWithPi { .. }
            | Self::DeleteTheme { .. } => false,
            // ── lane: extensions.ui ───────────────────────────────────────────
            //    extensions.ui: add new items at the end of this lane.
            // ── end of extensions.ui lane header ──
            Self::OpenInWebApp { .. } => false,
            Self::LoadClassifierActivity | Self::LoadFeatures { .. } => true,
            Self::SwitchFeature { .. } | Self::FinishSetup => false,
            // ── lane: extensions.gallery ──────────────────────────────────────
            //    extensions.gallery: add new items at the end of this lane.
            // ── end of extensions.gallery lane header ──
            Self::LoadGallerySettings => true,
            Self::LoadGallerySource { .. }
            | Self::StartGalleryReview { .. }
            | Self::SaveGallerySettings { .. }
            | Self::LoadGalleryShare { .. } => false,
            // ── lane: extensions.relay ────────────────────────────────────────
            //    extensions.relay: add new items at the end of this lane.
            // ── end of extensions.relay lane header ──
            Self::LoadRelayConnectors => true,
            Self::ToggleRelayConnector { .. }
            | Self::DeleteRelayConnector { .. }
            | Self::CreateRelayConnector { .. }
            | Self::UpdateRelayConnector { .. } => false,
            // ── lane: extensions.sandbox ──────────────────────────────────────
            //    extensions.sandbox: add new items at the end of this lane.
            // ── end of extensions.sandbox lane header ──
            Self::LoadSandboxStatus | Self::LoadSandboxDiff { .. } => true,
            Self::StartSandboxSetup
            | Self::CreateSandbox { .. }
            | Self::StopSandbox { .. }
            | Self::ResetSandbox { .. }
            | Self::DeleteSandbox { .. }
            | Self::ApplySandbox { .. } => false,
            // ── lane: extensions.hush ────────────────────────────────────────
            //    extensions.hush: add new items at the end of this lane.
            // ── end of extensions.hush lane header ──
            Self::LoadHushStatus | Self::LoadLocalClassifier | Self::LoadPippenStatus => true,
            Self::HushSetup
            | Self::HushRemove
            | Self::HushSetTier { .. }
            | Self::SetupLocalClassifier
            | Self::RemoveLocalClassifier
            | Self::PippenSetup
            | Self::PippenRemove => false,
            // ── lane: design ──────────────────────────────────────────────────
            //    design: add new items at the end of this lane.
            // ── end of design lane header ──
            Self::LoadDesignArtifacts { .. }
            | Self::LoadDesignDetail { .. }
            | Self::LoadDesignSystem { .. }
            | Self::RunDesignCheck { .. }
            | Self::LoadDesignSource { .. }
            | Self::StartDesignLive { .. }
            | Self::RenderDesign { .. } => true,
            Self::ExportDesign { .. }
            | Self::RestoreDesignVersion { .. }
            | Self::AddDesignComment { .. }
            | Self::ToggleDesignComment { .. }
            | Self::DeleteDesignComment { .. }
            | Self::AcceptDesignFinding { .. }
            | Self::UnacceptDesignFinding { .. }
            | Self::FixDesignExact { .. }
            | Self::SaveDesignSystem { .. }
            | Self::PublishDesignSystemDocs { .. }
            | Self::ExportDesignSystem { .. }
            | Self::ResolveDesignCommentsBatch { .. }
            | Self::SaveDesignTweaks { .. } => false,
            // ── lane: agy ─────────────────────────────────────────────────────
            //    agy: add new items at the end of this lane.
            // ── end of agy lane header ──
            Self::LoadAgyRuns { .. }
            | Self::LoadAgySteps { .. }
            | Self::StartAgyPolling { .. }
            | Self::StopAgyPolling
            | Self::LoadAgyDiff { .. }
            | Self::LoadAgyRawOutput { .. }
            | Self::LoadAgyCatalogs { .. } => true,
            Self::StopAgyRun { .. } | Self::SteerAgyRun { .. } => false,
            // ── lane: pip_voice ───────────────────────────────────────────────
            //    pip_voice: add new items at the end of this lane.
            // ── end of pip_voice lane header ──
            Self::StartDictation { .. }
            | Self::StopDictation { .. }
            | Self::AbortDictation { .. }
            | Self::StopAssistantTurn { .. }
            | Self::AssistantPrepareSpeech
            | Self::AssistantPrefetchSpeech { .. }
            | Self::AssistantSpeak { .. }
            | Self::AssistantStopSpeech => true,
            Self::AssistantAsk { .. } => false,
            // ── lane: notify ──────────────────────────────────────────────────
            //    notify: add new items at the end of this lane.
            // ── end of notify lane header ──
            // ── lane: protocol ────────────────────────────────────────────────
            //    protocol: add new items at the end of this lane.
            // ── end of protocol lane header ──
            Self::TryConnect { .. } | Self::CancelConnect | Self::ForgetSavedServer => true,
            Self::StopServersForQuit { .. } => true,
        }
    }
}

/// Issued only with a worker Hello. The Arc identity is the generation: even a
/// reconnect with identical server, account and connection strings gets a new one.
#[derive(Debug)]
pub struct WidgetScope {
    pub server: String,
    pub person: String,
    pub connection: String,
}

#[derive(Debug, Clone)]
pub struct WidgetError {
    pub status: Option<u16>,
    pub message: String,
}

impl From<&str> for WidgetError {
    fn from(message: &str) -> Self {
        Self {
            status: None,
            message: message.into(),
        }
    }
}

/// Unified event channel from the background Tokio worker to the UI thread.
///
/// Variants are grouped in lanes (`// lane: …`). Add a new variant at the end of its own lane,
/// and handle it in the same lane of `app_state/events.rs`.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    Server(ServerEvent),
    /// Deliver the identity and its widget grant atomically, before restoring panes.
    SessionHello {
        hello: Box<pp_protocol::types::HelloPayload>,
        scope: Arc<WidgetScope>,
    },

    // Lanes: a package appends new items only at the end of its own lane.
    // ── lane: sessions.list ───────────────────────────────────────────
    //    sessions.list: add new items at the end of this lane.
    // ── end of sessions.list lane header ──
    /// The answer to a workspace's save: all of the person's workspaces, or why not.
    WorkspaceSaved {
        draft: String,
        change: Box<pp_protocol::types::WorkspaceChange>,
        result: Result<pp_protocol::types::PersonWorkspaces, String>,
    },
    WorkspaceDeleted {
        name: String,
        folders: Vec<String>,
        answer: Box<pp_protocol::types::WorkspaceDeleted>,
    },
    WorkspaceRestored {
        deleted: Box<pp_protocol::types::DeletedWorkspace>,
        result: Result<(), String>,
    },
    /// The Antigravity model and agent catalogs for the defaults sheet (P-229).
    AgyCatalogsLoaded {
        models: pp_protocol::types::AgyModelsResponse,
        agents: pp_protocol::types::AgyAgentsResponse,
    },
    /// Loading the Antigravity catalogs failed (P-229).
    AgyCatalogsFailed {
        error: String,
    },
    /// A Pi CLI session to look at before it is continued (P-027).
    PiSessionPreviewLoaded {
        path: String,
        preview: Box<pp_protocol::types::PiSessionPreview>,
    },
    /// Reading the Pi CLI session preview failed (P-027).
    PiSessionPreviewFailed {
        path: String,
        error: String,
    },
    // ── lane: sessions.actions ────────────────────────────────────────
    //    sessions.actions: add new items at the end of this lane.
    // ── end of sessions.actions lane header ──
    CleanupPlanLoaded(CleanupPlanResponse),
    CleanupJobLoaded(CleanupJobResponse),
    /// Worktree removal succeeded (`POST /api/c/:id/worktree`, P-026).
    WorktreeRemoved {
        conv_id: ConversationId,
    },
    /// Worktree removal hit 409 "uncommitted changes" (`POST /api/c/:id/worktree`, P-026).
    WorktreeRemoveDirty {
        conv_id: ConversationId,
    },
    /// Worktree removal failed for another reason; clears busy state (P-026).
    WorktreeRemoveFailed {
        conv_id: ConversationId,
    },
    /// A surface action was accepted with the surface's new revision (P-112).
    SurfaceActed {
        conv_id: ConversationId,
        surface_id: String,
        rev: u64,
    },
    /// A surface action failed; clears busy and shows the error line (P-112).
    SurfaceActionFailed {
        conv_id: ConversationId,
        surface_id: String,
        error: String,
    },
    /// Worktree inventory scan completed (P-018).
    CleanupWorktreeInventoryLoaded(WorktreeInventory),
    /// Worktree inventory scan or removal failed with a user-facing message (P-018).
    CleanupWorktreeInventoryFailed {
        error: String,
    },
    /// Inventory worktree removal finished (P-018).
    CleanupInventoryRemoveDone,
    /// Automatic worktree cleanup status loaded or updated (P-018).
    CleanupAutoStatusLoaded(AutoCleanupStatus),
    /// Automatic worktree cleanup scope preview loaded (P-018).
    CleanupAutoPreviewLoaded {
        preview: AutoCleanupPreview,
        open_confirm: bool,
    },
    /// Automatic worktree cleanup request failed with a user-facing message (P-018).
    CleanupAutoFailed {
        error: String,
    },
    /// Database purge scheduled for next server restart (P-018).
    CleanupPurgeScheduled(ScheduledPurge),
    /// Scheduled database purge cancelled (P-018).
    CleanupPurgeCancelled {
        cancelled: bool,
    },
    /// Scheduling or cancelling a database purge failed with a user-facing message (P-018).
    CleanupPurgeFailed {
        error: String,
    },
    /// Cleanup plan load failed with a user-facing message (X-221).
    CleanupPlanFailed {
        error: String,
    },
    // ── lane: sessions.find ───────────────────────────────────────────
    //    sessions.find: add new items at the end of this lane.
    // ── end of sessions.find lane header ──
    HistoryPageFailed {
        conv_id: ConversationId,
    },
    // ── lane: conversation ────────────────────────────────────────────
    //    conversation: add new items at the end of this lane.
    // ── end of conversation lane header ──
    ContextPageLoaded {
        conv_id: ConversationId,
        /// The anchor the page was asked for: a page for an old anchor is stale.
        before: u64,
        entries: Vec<ClientEntry>,
    },
    ContextPageFailed {
        conv_id: ConversationId,
    },
    FullEntryLoaded {
        conv_id: ConversationId,
        entry: ClientEntry,
    },
    FullEntryFailed {
        conv_id: ConversationId,
        entry_id: u64,
    },
    ExportedMarkdown {
        conv_id: ConversationId,
        markdown: String,
    },
    /// Project trust loaded via `GET /api/c/:id/trust` (P-050).
    TrustLoaded {
        conv_id: ConversationId,
        trust: ProjectTrust,
    },
    /// Project trust load failed (shown inside the Trust sheet if open, P-050).
    TrustLoadFailed {
        conv_id: ConversationId,
        error: String,
    },
    /// Project trust decision saved via `POST /api/c/:id/trust` (P-050).
    TrustUpdated {
        conv_id: ConversationId,
        choice: TrustChoice,
        trust: ProjectTrust,
    },
    /// Saving project trust failed; clears the in-flight saving flag (P-050).
    TrustUpdateFailed {
        conv_id: ConversationId,
    },
    // ── lane: composer.send ───────────────────────────────────────────
    //    composer.send: add new items at the end of this lane.
    // ── end of composer.send lane header ──
    SwitchedToNewSession(ConversationId),
    /// The server accepted the composer message `request_id`.
    SubmitAccepted {
        conv_id: ConversationId,
        request_id: String,
    },
    /// The composer message `request_id` did not go: the composer gives its text back (P-121).
    SubmitFailed {
        conv_id: ConversationId,
        request_id: String,
        error: String,
    },
    /// The server started the `!` command `task_id` (X-119): its pending row shows until its
    /// entry comes, also when the Running board does not list it.
    ShellStarted {
        conv_id: ConversationId,
        task_id: u64,
        command: String,
    },
    // ── lane: composer.queue ──────────────────────────────────────────
    //    composer.queue: add new items at the end of this lane.
    // ── end of composer.queue lane header ──
    /// Queued or held message returned by `edit-queued` / `held(edit)` (P-144, P-145).
    DraftTakenBack {
        conv_id: ConversationId,
        draft: pp_protocol::EditableDraft,
    },
    // ── lane: composer.input ──────────────────────────────────────────
    //    composer.input: add new items at the end of this lane.
    // ── end of composer.input lane header ──
    AttachmentUploaded {
        conv_id: ConversationId,
        local_id: u64,
        result: Result<UploadedAttachment, String>,
        preview_bytes: Option<Vec<u8>>,
    },
    // ── lane: composer.slash ──────────────────────────────────────────
    //    composer.slash: add new items at the end of this lane.
    // ── end of composer.slash lane header ──
    /// A composer slash command (`SetGoal` / `WatchPr`) succeeded (P-130, P-132, T-39).
    SlashCommandAccepted {
        conv_id: ConversationId,
        request_id: String,
    },
    /// A composer slash command (`SetGoal` / `WatchPr`) failed: restore its text to the box (T-39).
    SlashCommandFailed {
        conv_id: ConversationId,
        request_id: String,
        error: String,
    },
    // ── lane: transcript.view ─────────────────────────────────────────
    //    transcript.view: add new items at the end of this lane.
    // ── end of transcript.view lane header ──
    ImageBytesReady {
        key: String,
        bytes: Vec<u8>,
    },
    ImageFetchFailed {
        key: String,
    },
    /// The answer to `FetchReplyImage` number `request`; no `bytes` when it failed.
    ReplyImageAnswer {
        key: String,
        request: u64,
        bytes: Option<Vec<u8>>,
    },
    // ── lane: transcript.tools ────────────────────────────────────────
    //    transcript.tools: add new items at the end of this lane.
    // ── end of transcript.tools lane header ──
    // ── lane: transcript.cards ────────────────────────────────────────
    //    transcript.cards: add new items at the end of this lane.
    // ── end of transcript.cards lane header ──
    ArtifactContentLoaded {
        key: String,
        content: String,
    },
    ArtifactContentFailed {
        key: String,
    },
    AskSomeoneFailed {
        conv_id: ConversationId,
        error: String,
    },
    Widget {
        ticket: uuid::Uuid,
        result: Result<Box<pp_protocol::client::widgets::Reply>, WidgetError>,
    },
    // ── lane: transcript.live ─────────────────────────────────────────
    //    transcript.live: add new items at the end of this lane.
    // ── end of transcript.live lane header ──
    /// Outcome of `POST /api/c/:id/limit/retry` (`accepted == false` when the gate is already trying).
    LimitRetryResult {
        conv_id: ConversationId,
        accepted: bool,
    },
    /// Clears the in-flight Retry-now guard when the request errors out.
    LimitRetryFailed {
        conv_id: ConversationId,
    },
    // ── lane: settings.providers ──────────────────────────────────────
    //    settings.providers: add new items at the end of this lane.
    // ── end of settings.providers lane header ──
    /// Result of `POST /api/models/refresh` (X-117).
    ModelsRefreshed(pp_protocol::types::ModelRefreshResult),
    /// Failure of `POST /api/models/refresh` when the request itself errored (X-117).
    ModelsRefreshFailed(String),
    /// Models returned by `POST /api/custom-providers/discover` (P-170).
    CustomModelsDiscovered {
        models: Vec<ListedModel>,
    },
    /// Error from `POST /api/custom-providers/discover` formatted with `user_facing_error` (P-170).
    CustomModelsDiscoverFailed {
        error: String,
    },
    /// Custom provider created or updated successfully (P-169, P-171).
    CustomProviderSaved {
        id: String,
    },
    /// Custom provider create or update failed, formatted with `user_facing_error` (P-169, P-171).
    CustomProviderSaveFailed {
        error: String,
    },
    // ── lane: settings.server ─────────────────────────────────────────
    //    settings.server: add new items at the end of this lane.
    // ── end of settings.server lane header ──
    /// `GET` updates status failed (passive load or restart poll, P-187).
    UpdatesStatusFailed {
        error: String,
    },
    /// `POST` updates check failed.
    UpdatesCheckFailed {
        error: String,
    },
    /// `POST` updates apply accepted and server is restarting (P-186, P-187).
    UpdatesApplyStarted {
        version: String,
    },
    /// `POST` updates apply returned 409 because sessions are working (P-186).
    UpdatesApplyBusy {
        message: String,
    },
    /// `POST` updates apply failed with another error or lost contact during restart.
    UpdatesApplyFailed {
        error: String,
        lost_contact: bool,
    },
    /// Managed server update (`compat::server_update_spec`) succeeded (X-41).
    ManagedServerUpdated {
        version: Option<String>,
        managed_dir: String,
    },
    /// Managed server update failed (X-41).
    ManagedServerUpdateFailed {
        error: String,
    },
    /// An app update check started (UPD).
    AppUpdateChecking,
    /// An app update check ended: the newer release, none, or why it could not check (UPD).
    AppUpdateChecked {
        result: Result<Option<Box<crate::updater::Release>>, crate::updater::UpdateError>,
    },
    /// Bytes of the app update downloaded, and the total (UPD).
    AppUpdateProgress {
        done: u64,
        total: Option<u64>,
    },
    /// The app update is verified and installs (UPD).
    AppUpdateInstalling,
    /// The person did not want to quit for the app update; the installed app is as it was (UPD).
    AppUpdateStopped,
    /// The app update is in place: the app quits and starts again (UPD).
    AppUpdateRestarting,
    /// The app cannot install the update itself: the steps for a person (UPD).
    AppUpdateManual {
        steps: crate::updater::ManualSteps,
    },
    /// The app update failed; the installed app is as it was (UPD).
    AppUpdateFailed {
        error: String,
    },
    /// What an update that ran while the app was closed left (UPD).
    AppUpdateLastResult {
        result: crate::updater::UpdateResult,
    },
    // ── lane: settings.usage ──────────────────────────────────────────
    //    settings.usage: add new items at the end of this lane.
    // ── end of settings.usage lane header ──
    /// A person or session spend budget update succeeded (P-172).
    SpendBudgetSaved,
    /// A person or session spend budget update failed with a user-facing message (P-172).
    SpendBudgetFailed {
        error: String,
    },
    /// `GET /api/usage` completed (emitted right after `UsageSnapshotLoaded`).
    UsageLoaded,
    /// `GET /api/usage` failed with a user-facing message.
    UsageLoadFailed {
        error: String,
    },
    /// `POST /api/usage/refresh` completed with full refresh outcome (refreshed/cooldownMs/failed).
    UsageRefreshed(pp_protocol::types::UsageRefreshResult),
    /// `POST /api/usage/refresh` failed with a user-facing message.
    UsageRefreshFailed {
        error: String,
    },
    CodexUsageLoaded {
        request_id: uuid::Uuid,
        result: Result<pp_protocol::types::CodexUsage, &'static str>,
    },
    // ── lane: tools.memory_schedules ──────────────────────────────────
    //    tools.memory_schedules: add new items at the end of this lane.
    // ── end of tools.memory_schedules lane header ──
    ScheduleSaved {
        conv_id: ConversationId,
        item: pp_protocol::types::ScheduleItem,
    },
    ScheduleSaveFailed {
        conv_id: ConversationId,
        error: String,
    },
    /// Inline memory lesson edit succeeded (`POST /memory/:lessonId`, P-173).
    MemoryEdited {
        conv_id: ConversationId,
        lesson: pp_protocol::types::MemoryLesson,
    },
    /// Inline memory lesson edit failed (`POST /memory/:lessonId`, P-173).
    MemoryEditFailed {
        conv_id: ConversationId,
        lesson_id: String,
        error: String,
    },
    // ── lane: tools.hooks_background ──────────────────────────────────
    //    tools.hooks_background: add new items at the end of this lane.
    // ── end of tools.hooks_background lane header ──
    HookCreated(pp_protocol::types::HookView),
    HookCreateFailed,
    HookUpdated(pp_protocol::types::HookView),
    HookUpdateFailed {
        hook_id: String,
    },
    HookRotated(pp_protocol::types::HookView),
    HookRotateFailed {
        hook_id: String,
    },
    /// Incremental or initial output slice for a background task (P-197).
    BackgroundOutputPolled {
        conv_id: ConversationId,
        task_id: u64,
        attempt_id: String,
        requested_from: Option<u64>,
        output: pp_protocol::types::BackgroundOutputResponse,
    },
    /// Passive output fetch failed; clears in-flight state and shows inline message (P-197).
    BackgroundOutputFailed {
        conv_id: ConversationId,
        task_id: u64,
        error: String,
    },
    /// Loaded one page of job status and recent outcomes (P-198).
    BackgroundJobsLoaded {
        conv_id: ConversationId,
        after: Option<String>,
        page: pp_protocol::types::JobSupervision,
    },
    /// Passive job status load failed; shown inline in the Job status section (P-198).
    BackgroundJobsFailed {
        conv_id: ConversationId,
        after: Option<String>,
        error: String,
    },
    // ── lane: boards.running ──────────────────────────────────────────
    //    boards.running: add new items at the end of this lane.
    // ── end of boards.running lane header ──
    // ── lane: boards.team ─────────────────────────────────────────────
    //    boards.team: add new items at the end of this lane.
    // ── end of boards.team lane header ──
    // ── lane: panels.changes ──────────────────────────────────────────
    //    panels.changes: add new items at the end of this lane.
    // ── end of panels.changes lane header ──
    DiffContextLoaded {
        conv_id: ConversationId,
        path: String,
        file_idx: usize,
        text: Option<String>,
    },
    ChangesLoadFailed {
        conv_id: ConversationId,
        error: String,
    },
    // ── lane: panels.files_browser ────────────────────────────────────
    //    panels.files_browser: add new items at the end of this lane.
    // ── end of panels.files_browser lane header ──
    BrowserFrame {
        conv_id: ConversationId,
        seq: u64,
        width: u32,
        height: u32,
        jpeg: Vec<u8>,
    },
    BrowserLoadFailed {
        conv_id: ConversationId,
        error: String,
    },
    /// `DownloadSessionFile` finished writing `dest` on disk (X-208).
    FileDownloaded {
        dest: PathBuf,
        server_origin: Option<String>,
    },
    // ── lane: people ──────────────────────────────────────────────────
    //    people: add new items at the end of this lane.
    // ── end of people lane header ──
    DetectedServerAccess {
        mode: String,
        url: Option<String>,
    },
    AccessModeSwitched {
        mode: String,
        url: Option<String>,
        message: String,
    },
    AccessModeError {
        mode: String,
        message: String,
        external_command: Option<String>,
    },
    /// Another server choice stopped the access switch that ran (X-194).
    AccessSwitchEnded {
        mode: String,
        message: String,
    },
    /// `POST /api/me { name }` succeeded (P-041).
    MyNameSaved {
        name: String,
    },
    /// `POST /api/me { name }` failed; restores the optimistic name (P-041).
    MyNameSaveFailed,
    /// `POST /api/me/avatar` succeeded (P-048).
    AvatarUpdated,
    /// `DELETE /api/me/avatar` succeeded (P-048).
    AvatarRemoved,
    /// Uploading or removing a profile photo failed (P-048).
    AvatarActionFailed,
    /// `POST /api/logout` finished and the active server connection ended (P-042).
    SignedOut,
    // ── lane: appearance ──────────────────────────────────────────────
    //    appearance: add new items at the end of this lane.
    // ── end of appearance lane header ──
    /// The `--o-*` tokens read from server themes' stylesheets: `(theme id, rev, tokens)` (X-35).
    ThemeStylesheetsLoaded {
        tokens: Vec<(String, Option<String>, pp_state::CssTokens)>,
    },
    /// The owner made a theme (`DuplicateTheme`): its id and name.
    ThemeMade {
        id: String,
        name: String,
        colors_only: bool,
    },
    /// A session to edit a theme with Pi started: its first message goes into the message box.
    ThemeEditOpened {
        conv_id: ConversationId,
        draft: String,
    },
    /// A theme action the person asked for finished: a notice to show.
    ThemeNotice {
        message: String,
    },
    // ── lane: extensions.ui ───────────────────────────────────────────
    //    extensions.ui: add new items at the end of this lane.
    // ── end of extensions.ui lane header ──
    ClassifierActivityLoaded(Box<pp_protocol::types::ClassifierActivity>),
    ClassifierActivityFailed {
        error: String,
    },
    FeaturesLoaded {
        load: u64,
        result: Result<ExtensionsResponse, String>,
    },
    FeatureSwitched {
        file: String,
        enabled: bool,
        error: Option<String>,
    },
    SetupFinished(Result<String, String>),
    // ── lane: extensions.gallery ──────────────────────────────────────
    //    extensions.gallery: add new items at the end of this lane.
    // ── end of extensions.gallery lane header ──
    GallerySourceLoaded {
        name: String,
        source: pp_protocol::types::GallerySource,
    },
    GallerySourceFailed {
        name: String,
        error: String,
    },
    GalleryReviewStarted {
        conv_id: ConversationId,
    },
    GalleryReviewFailed {
        name: String,
        conv_id: Option<ConversationId>,
        error: String,
    },
    GallerySettingsLoaded(pp_protocol::types::GallerySettings),
    GallerySettingsSaved(pp_protocol::types::GallerySettings),
    GallerySettingsFailed {
        error: String,
    },
    GalleryShareLoaded {
        file: String,
        draft: Box<pp_protocol::types::GalleryShareDraft>,
    },
    GalleryShareFailed {
        file: String,
        error: String,
    },
    // ── lane: extensions.relay ────────────────────────────────────────
    //    extensions.relay: add new items at the end of this lane.
    // ── end of extensions.relay lane header ──
    RelayConnectorsLoaded(pp_protocol::types::RelayConnectorsResponse),
    RelayConnectorsFailed {
        error: String,
    },
    RelayConnectorUpdated(Box<pp_protocol::types::RelayConnectorView>),
    RelayConnectorUpdateFailed {
        id: String,
        error: String,
    },
    RelayConnectorDeleted {
        id: String,
    },
    RelayConnectorDeleteFailed {
        id: String,
        error: String,
    },
    RelayConnectorCreated(Box<pp_protocol::types::RelayConnectorView>),
    RelayConnectorSaved(Box<pp_protocol::types::RelayConnectorView>),
    RelayConnectorSaveFailed {
        error: String,
    },
    // ── lane: extensions.sandbox ──────────────────────────────────────
    //    extensions.sandbox: add new items at the end of this lane.
    // ── end of extensions.sandbox lane header ──
    SandboxStatusLoaded(Box<pp_protocol::types::GondolinStatus>),
    SandboxStatusFailed {
        error: String,
    },
    SandboxSetupStarted(pp_protocol::types::GondolinSetupState),
    SandboxSetupFailed {
        error: String,
    },
    SandboxCreated(Box<pp_protocol::types::GondolinCreateSandboxResponse>),
    SandboxCreateFailed {
        error: String,
    },
    SandboxStopped {
        id: String,
    },
    SandboxReset {
        id: String,
    },
    SandboxDeleted {
        id: String,
    },
    SandboxActionFailed {
        id: String,
        error: String,
    },
    SandboxDiffLoaded {
        id: String,
        diff: Box<pp_protocol::types::GondolinDiff>,
    },
    SandboxDiffFailed {
        id: String,
        error: String,
    },
    SandboxApplied {
        id: String,
        result: pp_protocol::types::GondolinApplyResponse,
    },
    SandboxApplyFailed {
        id: String,
        error: String,
    },
    // ── lane: extensions.hush ────────────────────────────────────────
    //    extensions.hush: add new items at the end of this lane.
    // ── end of extensions.hush lane header ──
    HushStatusLoaded(Box<pp_protocol::types::HushStatus>),
    HushFailed {
        error: String,
    },
    LocalClassifierLoaded(Box<pp_protocol::types::LocalClassifierStatus>),
    LocalClassifierFailed {
        error: String,
    },
    PippenStatusLoaded(Box<pp_protocol::types::LocalModelStatus>),
    /// `GET /api/x/pippen-voice/status` returned 404 (extension off or not authorized).
    PippenUnavailable,
    PippenFailed {
        error: String,
    },
    // ── lane: design ──────────────────────────────────────────────────
    //    design: add new items at the end of this lane.
    // ── end of design lane header ──
    DesignArtifactsLoaded {
        conv_id: ConversationId,
        artifacts: Vec<DesignArtifactSummary>,
    },
    DesignArtifactsFailed {
        conv_id: ConversationId,
        error: String,
    },
    DesignDetailLoaded {
        conv_id: ConversationId,
        artifact_id: String,
        detail: DesignDetailResponse,
    },
    DesignDetailFailed {
        conv_id: ConversationId,
        artifact_id: String,
        error: String,
    },
    DesignExported {
        conv_id: ConversationId,
        version: Option<u32>,
        artifact_id: String,
        export: DesignExportResponse,
    },
    DesignVersionRestored {
        conv_id: ConversationId,
        artifact_id: String,
        new_version: u32,
    },
    DesignSystemLoaded {
        conv_id: ConversationId,
        response: DesignSystemResponse,
    },
    DesignSystemFailed {
        conv_id: ConversationId,
        error: String,
    },
    DesignCheckLoaded {
        request: u64,
        response: DesignCheckResponse,
    },
    DesignCheckFailed {
        request: u64,
        error: String,
    },
    /// The server saved the change of `SaveDesignSystem` (P-226): `system` is the new system.
    DesignSystemSaved {
        conv_id: ConversationId,
        kind: DesignSaveKind,
        base_revision: Option<String>,
        system: Box<pp_protocol::types::DesignSystemData>,
    },
    /// The server refused the change (`ok: false`, a 400, or no answer): why, for a person.
    DesignSystemSaveRefused {
        conv_id: ConversationId,
        kind: DesignSaveKind,
        error: String,
        problems: Vec<pp_protocol::types::DesignSystemProblem>,
    },
    /// The design system changed since `base_revision` (HTTP 409): the edits stay.
    DesignSystemSaveConflict {
        conv_id: ConversationId,
        kind: DesignSaveKind,
        error: String,
    },
    /// `POST c/:id/system/docs` succeeded (P-227).
    DesignSystemDocsPublished {
        conv_id: ConversationId,
        docs: pp_protocol::types::DesignSystemDocsResponse,
    },
    /// `POST c/:id/system/docs` failed (P-227).
    DesignSystemDocsFailed {
        conv_id: ConversationId,
        error: String,
    },
    /// `POST c/:id/system/export` succeeded (P-227).
    DesignSystemExported {
        conv_id: ConversationId,
        export: pp_protocol::types::DesignSystemExportResponse,
    },
    /// `POST c/:id/system/export` failed (P-227).
    DesignSystemExportFailed {
        conv_id: ConversationId,
        error: String,
    },
    /// `POST c/:id/designs/:artifact/tweaks` succeeded (P-225).
    DesignTweaksSaved {
        conv_id: ConversationId,
        artifact_id: String,
        values: Option<Value>,
    },
    /// `POST c/:id/designs/:artifact/tweaks` failed (P-225).
    DesignTweaksSaveFailed {
        conv_id: ConversationId,
        artifact_id: String,
        error: String,
    },
    /// HTML source fetched for a design artifact version (P-225 tweaks manifest, P-222 deck slides).
    DesignSourceLoaded {
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
        html: String,
    },
    DesignLive {
        conv_id: ConversationId,
        serial: u64,
        update: Box<super::DesignLiveUpdate>,
    },
    DesignRendered {
        conv_id: ConversationId,
        serial: u64,
        result: Result<(rune::Image, Box<pp_protocol::types::DesignSnapshot>), String>,
    },
    DesignHitTested {
        conv_id: ConversationId,
        serial: u64,
        result: Result<Box<pp_protocol::types::DesignHit>, String>,
    },
    // ── lane: agy ─────────────────────────────────────────────────────
    //    agy: add new items at the end of this lane.
    // ── end of agy lane header ──
    AgyRunsStatus {
        conv_id: ConversationId,
        eligible: bool,
        runs: Vec<AgyRunSummary>,
        error: Option<String>,
    },
    AgyStepsLoaded {
        conv_id: ConversationId,
        run_id: String,
        steps: AgyStepsResponse,
    },
    AgyDiffLoaded {
        conv_id: ConversationId,
        run_id: String,
        path: String,
        diff: Value,
    },
    AgyRawOutputLoaded {
        conv_id: ConversationId,
        run_id: String,
        output: String,
    },
    // ── lane: pip_voice ───────────────────────────────────────────────
    //    pip_voice: add new items at the end of this lane.
    // ── end of pip_voice lane header ──
    PipOpenFailed,
    /// Cumulative `final_text` and latest `partial` from `/api/x/hush/listen` (P-148).
    DictationResult {
        session_id: u64,
        final_text: Vec<String>,
        partial: String,
    },
    /// Plain user-facing error notice that stops the active dictation session (P-148).
    DictationError {
        session_id: u64,
        message: String,
    },
    /// The dictation session closed and released its microphone (P-148).
    DictationEnded {
        session_id: u64,
    },
    DictationWaveform {
        session_id: u64,
        waveform: crate::dictation::Waveform,
    },
    /// `POST /api/pip/ask` failed before a turn snapshot was returned.
    AssistantAskFailed {
        turn_seq: u64,
        status: Option<u16>,
        error: String,
    },
    /// Latest server snapshot of the active Assistant mode turn.
    AssistantTurnSnapshot {
        turn_seq: u64,
        turn: Box<pp_protocol::types::AssistantTurn>,
    },
    /// Turn polling ended early on a terminal HTTP error (`401`/`403`/`404`).
    AssistantTurnStopped {
        turn_seq: u64,
        error: String,
    },
    /// Live normalized spoken output RMS level (`0.0..=1.0`) while Pippen speaks.
    AssistantSpeechLevel {
        turn_seq: u64,
        level: f32,
    },
    /// One spoken utterance finished playing cleanly.
    AssistantSpeechEnded {
        turn_seq: u64,
        utterance_id: u64,
    },
    /// One spoken utterance failed to synthesize or play.
    AssistantSpeechFailed {
        turn_seq: u64,
        utterance_id: u64,
        error: String,
    },
    // ── lane: notify ──────────────────────────────────────────────────
    //    notify: add new items at the end of this lane.
    // ── end of notify lane header ──
    // ── lane: protocol ────────────────────────────────────────────────
    //    protocol: add new items at the end of this lane.
    // ── end of protocol lane header ──
    /// The worker starts a connection to `url` with `token`, from any source: the Connect
    /// dialog, auto-discovery, a local start, the command line, or a key from `config.json`.
    /// The events of the connection before it can no longer arrive after this one (SF-01, SF-02).
    ConnectionStarted {
        url: String,
        token: HiddenToken,
    },
    /// The new address of a `TryConnect` did not answer, or refused the key: the working
    /// connection stays (SF-01).
    ConnectProbeFailed {
        url: String,
        reason: String,
    },
    /// The local start that the person asked for did not give a server that answers: why, in
    /// words for a person. A working connection stays (X-161).
    LocalStartFailed {
        reason: String,
    },
    /// The remembered server stored in `connection.json` changed (set on Connect, cleared on sign
    /// out / forget / refused key). Never carries a token.
    SavedServerChanged {
        url: Option<String>,
    },
    /// Startup tried the saved server `url` and fell back to local discovery/spawning. `kept` is
    /// `true` when `connection.json` stayed on disk (unreachable/timeout) and `false` when it was
    /// cleared (HTTP 401/403).
    SavedServerFallback {
        url: String,
        message: String,
        kept: bool,
    },
}

/// What a `SaveDesignSystem` command saves (P-226).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignSaveKind {
    /// Token edits and the guidelines: `count` changes.
    Edits { count: usize },
    /// A new, empty mode.
    AddMode(String),
    /// A mode and its file.
    RemoveMode(String),
}

/// A server key in a worker event. Its `Debug` text never shows the key.
#[derive(Clone, PartialEq, Eq)]
pub struct HiddenToken(pub String);

impl std::fmt::Debug for HiddenToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HiddenToken(..)")
    }
}
