use std::collections::HashMap;
use std::path::PathBuf;

use pp_protocol::{
    AgyRunSummary, AgyStepsResponse, Attachment, CleanupJobResponse, CleanupPlanResponse,
    ClientEntry, ConversationId, DesignArtifactSummary, DesignCheckResponse, DesignDetailResponse,
    DesignExportResponse, DesignSystemResponse, ServerEvent, UploadedAttachment,
};
use pp_state::{AppAction, SendMode};
use serde_json::Value;

/// Unified command channel from the UI thread to the background Tokio worker.
///
/// Variants are grouped in area sections (`// ── area: … ──`). Add a new variant at the end
/// of its own area section, and route it to the handler of its area in `dispatch.rs`.
#[derive(Debug, Clone)]
pub enum BackendCommand {
    /// Existing `pp_state::AppAction` commands.
    App(AppAction),

    // ── area: sessions ──
    MarkSeen {
        items: Vec<(ConversationId, u64)>,
    },
    SetFolderFavorite {
        path: String,
        starred: bool,
    },
    CreateFolder {
        path: String,
    },

    // ── area: conversation ──
    LoadWorktreePreview {
        conv_id: Option<ConversationId>,
        cwd: Option<String>,
    },
    LoadEarlierContext {
        id: ConversationId,
        before: u64,
        from: Option<u64>,
    },
    LoadEarlierHistory {
        id: ConversationId,
        before: Option<u64>,
        around: Option<u64>,
        until: Option<u64>,
    },
    LoadFullEntry {
        id: ConversationId,
        entry_id: u64,
    },
    ExportMarkdown {
        id: ConversationId,
    },

    // ── area: composer ──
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
    SubmitWithAttachments {
        id: ConversationId,
        text: String,
        mode: SendMode,
        attachments: Vec<Attachment>,
    },
    UploadAttachment {
        conv_id: ConversationId,
        local_id: u64,
        path: PathBuf,
    },

    // ── area: transcript ──
    RespondApprovalWithValues {
        id: String,
        allow: bool,
        values: Option<HashMap<String, String>>,
    },
    FetchEntryImage {
        conv_id: ConversationId,
        entry_id: u64,
        index: usize,
    },

    // ── area: settings ──

    // ── area: tools ──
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

    // ── area: boards ──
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
    LoadRunningBoard,
    LoadSubagentsBoard,

    // ── area: panels ──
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

    // ── area: people ──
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

    // ── area: appearance ──
    LoadDesktopTheme,
    SetDesktopThemePolling {
        enabled: bool,
    },

    // ── area: extensions ──
    LoadSessionTags,
    UpdateSessionTags {
        ids: Vec<ConversationId>,
        add: Vec<String>,
        remove: Vec<String>,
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
    LoadUpdatesStatus,
    CheckUpdates,
    ApplyUpdates {
        confirm_warning: bool,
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

    // ── area: design ──
    LoadDesignArtifacts {
        conv_id: ConversationId,
    },
    LoadDesignDetail {
        conv_id: ConversationId,
        artifact_id: String,
    },
    RenderDesignPreview {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        viewport: String,
    },
    ExportDesign {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        format: String,
        viewport: Option<String>,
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
    },
    RunDesignCheck {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        viewport: String,
        color_scheme: Option<String>,
    },
    FixDesignExact {
        conv_id: ConversationId,
        artifact_id: String,
        version: Option<u32>,
        viewport: String,
        color_scheme: Option<String>,
    },

    // ── area: agy ──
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
    StopAgyRun {
        conv_id: ConversationId,
        run_id: String,
    },
    SteerAgyRun {
        conv_id: ConversationId,
        run_id: String,
        message: String,
    },

    // ── area: pip_voice ──

    // ── area: notify ──

    // ── area: protocol ──
}

/// Classifies an [`AppAction`] as passive/background (`true`) vs. user-initiated (`false`).
///
/// Passive/background loads (session switch metadata, panel auto-loads, polls, subscriptions)
/// must never raise global error banners (`ServerEvent::ActionError`). They log with `warn!`
/// and update per-panel inline error/empty state where applicable.
pub fn is_passive_action(action: &AppAction) -> bool {
    match action {
        AppAction::LoadFiles(_)
        | AppAction::LoadChanges(_)
        | AppAction::LoadDiff { .. }
        | AppAction::LoadBranches(_)
        | AppAction::LoadPrompts(_)
        | AppAction::BrowseFs { .. }
        | AppAction::SubscribePeeks(_)
        | AppAction::LoadProviders
        | AppAction::LoadUsage
        | AppAction::LoadSpend
        | AppAction::LoadMemory { .. }
        | AppAction::LoadBackground(_)
        | AppAction::LoadBackgroundOutput { .. }
        | AppAction::LoadArtifacts
        | AppAction::LoadHooks
        | AppAction::LoadRunningBoard
        | AppAction::LoadSubagentsBoard
        | AppAction::TogglePip(_)
        | AppAction::LoadPiSessions(_)
        | AppAction::LoadBrowser(_)
        | AppAction::LoadExtensions
        | AppAction::LoadExtensionSettings(_)
        | AppAction::LoadGallery { refresh: false } => true,

        AppAction::Connect { .. }
        | AppAction::SpawnLocalServer
        | AppAction::SwitchSession(_)
        | AppAction::CreateSession { .. }
        | AppAction::UpdateSession { .. }
        | AppAction::Submit { .. }
        | AppAction::Abort(_)
        | AppAction::Withdraw { .. }
        | AppAction::MoveQueued { .. }
        | AppAction::HeldSend(_)
        | AppAction::HeldDrop { .. }
        | AppAction::RespondApproval { .. }
        | AppAction::Configure { .. }
        | AppAction::SetPlan { .. }
        | AppAction::ApprovePlan(_)
        | AppAction::RunShell { .. }
        | AppAction::Fork { .. }
        | AppAction::Compact(_)
        | AppAction::Reset(_)
        | AppAction::ViewFile { .. }
        | AppAction::RevertChange { .. }
        | AppAction::SwitchBranch { .. }
        | AppAction::SendChat { .. }
        | AppAction::ToggleReaction { .. }
        | AppAction::TogglePin { .. }
        | AppAction::SaveNotes { .. }
        | AppAction::TurnsAction { .. }
        | AppAction::RestartServer
        | AppAction::SetModelAutoCompact { .. }
        | AppAction::UpdateServerSetting { .. }
        | AppAction::SetSubagentModel { .. }
        | AppAction::SetInstructions { .. }
        | AppAction::CompactWithInstructions { .. }
        | AppAction::ResetWithNote { .. }
        | AppAction::ProviderLogin { .. }
        | AppAction::ProviderLogout(_)
        | AppAction::AnswerAuthPrompt { .. }
        | AppAction::CancelAuthFlow(_)
        | AppAction::RefreshModels
        | AppAction::CreateCustomProvider { .. }
        | AppAction::DeleteCustomProvider(_)
        | AppAction::RefreshUsage(_)
        | AppAction::SetSessionBudget { .. }
        | AppAction::AddMemory { .. }
        | AppAction::ApproveMemory { .. }
        | AppAction::DiscardMemory { .. }
        | AppAction::RemoveMemory { .. }
        | AppAction::CreateSchedule { .. }
        | AppAction::PauseSchedule { .. }
        | AppAction::CancelSchedule { .. }
        | AppAction::StopBackground { .. }
        | AppAction::DeleteArtifact { .. }
        | AppAction::CreateHook { .. }
        | AppAction::RemoveHook(_)
        | AppAction::RemoveRepoWatch(_)
        | AppAction::ContinuePiSession(_)
        | AppAction::BrowserAction { .. }
        | AppAction::SetExtensionEnabled { .. }
        | AppAction::ReloadExtension(_)
        | AppAction::InstallGuardModel
        | AppAction::SaveExtensionSettings { .. }
        | AppAction::RunExtensionCommand { .. }
        | AppAction::StopExtensionCommand { .. }
        | AppAction::LoadGallery { refresh: true }
        | AppAction::GalleryInstall { .. }
        | AppAction::GalleryPreviewUpdate(_)
        | AppAction::GalleryApplyUpdate { .. }
        | AppAction::GalleryUninstall(_)
        | AppAction::ActSurface { .. } => false,
    }
}

impl BackendCommand {
    /// Returns `true` when this command is a passive/background load, poll, or subscription
    /// that must fail quietly (or in its own panel) rather than pushing a global toast banner.
    pub fn is_passive(&self) -> bool {
        match self {
            Self::App(action) => is_passive_action(action),

            Self::SubscribeSubagents { .. }
            | Self::LoadRunningBoard
            | Self::LoadSubagentsBoard
            | Self::LoadWorktreePreview { .. }
            | Self::LoadEarlierContext { .. }
            | Self::LoadEarlierHistory { .. }
            | Self::LoadFullEntry { .. }
            | Self::MarkSeen { .. }
            | Self::FetchEntryImage { .. }
            | Self::FetchFileImage { .. }
            | Self::StartBrowserFrames { .. }
            | Self::StopBrowserFrames
            | Self::ListUsers
            | Self::LoadArtifactContent { .. }
            | Self::LoadShares { .. }
            | Self::LoadDesktopTheme
            | Self::SetDesktopThemePolling { .. }
            | Self::LoadSessionTags
            | Self::LoadAgyRuns { .. }
            | Self::LoadAgySteps { .. }
            | Self::StartAgyPolling { .. }
            | Self::StopAgyPolling
            | Self::LoadAgyDiff { .. }
            | Self::LoadAgyRawOutput { .. }
            | Self::LoadAskSomeone { .. }
            | Self::LoadUpdatesStatus
            | Self::CleanupPlan { .. }
            | Self::CleanupJob
            | Self::LoadDesignArtifacts { .. }
            | Self::LoadDesignDetail { .. }
            | Self::RenderDesignPreview { .. }
            | Self::LoadDesignSystem { .. }
            | Self::RunDesignCheck { .. } => true,

            Self::DismissSubagent { .. }
            | Self::SetSubagentHidden { .. }
            | Self::RespondApprovalWithValues { .. }
            | Self::ForkSession { .. }
            | Self::ResendEntry { .. }
            | Self::ExportMarkdown { .. }
            | Self::SubmitWithAttachments { .. }
            | Self::UploadAttachment { .. }
            | Self::SendBrowserInput { .. }
            | Self::CreateInvite { .. }
            | Self::CancelInvite { .. }
            | Self::SwitchAccessMode { .. }
            | Self::UpdateUser { .. }
            | Self::RemoveUser { .. }
            | Self::CreateShare { .. }
            | Self::RevokeShare { .. }
            | Self::SetFolderFavorite { .. }
            | Self::CreateFolder { .. }
            | Self::UpdateSessionTags { .. }
            | Self::StopAgyRun { .. }
            | Self::SteerAgyRun { .. }
            | Self::CreateAskSomeoneLink { .. }
            | Self::DeleteAskSomeoneLink { .. }
            | Self::DeleteAskSomeone { .. }
            | Self::MarkAskSomeoneUsed { .. }
            | Self::CheckUpdates
            | Self::ApplyUpdates { .. }
            | Self::CleanupWorktrees { .. }
            | Self::CleanupRemove { .. }
            | Self::ExportDesign { .. }
            | Self::RestoreDesignVersion { .. }
            | Self::AddDesignComment { .. }
            | Self::ToggleDesignComment { .. }
            | Self::DeleteDesignComment { .. }
            | Self::AcceptDesignFinding { .. }
            | Self::UnacceptDesignFinding { .. }
            | Self::FixDesignExact { .. } => false,
        }
    }
}

/// Unified event channel from the background Tokio worker to the UI thread.
///
/// Variants are grouped in area sections (`// ── area: … ──`). Add a new variant at the end
/// of its own area section.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    Server(ServerEvent),

    // ── area: sessions ──

    // ── area: conversation ──
    ContextPageLoaded {
        conv_id: ConversationId,
        entries: Vec<ClientEntry>,
    },
    ContextPageFailed {
        conv_id: ConversationId,
    },
    FullEntryLoaded {
        conv_id: ConversationId,
        entry: ClientEntry,
    },
    ExportedMarkdown {
        conv_id: ConversationId,
        markdown: String,
    },

    // ── area: composer ──
    AttachmentUploaded {
        conv_id: ConversationId,
        local_id: u64,
        result: Result<UploadedAttachment, String>,
        preview_bytes: Option<Vec<u8>>,
    },
    SwitchedToNewSession(ConversationId),

    // ── area: transcript ──
    ImageBytesReady {
        key: String,
        bytes: Vec<u8>,
    },
    ImageFetchFailed {
        key: String,
    },

    // ── area: settings ──

    // ── area: tools ──
    ArtifactContentLoaded {
        key: String,
        content: String,
    },
    ArtifactContentFailed {
        key: String,
    },

    // ── area: boards ──

    // ── area: panels ──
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

    // ── area: people ──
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

    // ── area: appearance ──

    // ── area: extensions ──
    AskSomeoneFailed {
        conv_id: ConversationId,
        error: String,
    },
    CleanupPlanLoaded(CleanupPlanResponse),
    CleanupJobLoaded(CleanupJobResponse),

    // ── area: design ──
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
    DesignPreviewReady {
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
        viewport: String,
        key: String,
        bytes: Vec<u8>,
    },
    DesignPreviewFailed {
        conv_id: ConversationId,
        artifact_id: String,
        viewport: String,
        error: String,
    },
    DesignExported {
        conv_id: ConversationId,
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
        conv_id: ConversationId,
        artifact_id: String,
        response: DesignCheckResponse,
    },
    DesignCheckFailed {
        conv_id: ConversationId,
        artifact_id: String,
        error: String,
    },

    // ── area: agy ──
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

    // ── area: pip_voice ──

    // ── area: notify ──

    // ── area: protocol ──
}
