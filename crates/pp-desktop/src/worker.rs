use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use pp_protocol::{
    AgyRunSummary, AgyStepsResponse, Attachment, BrowserFramePoll, CleanupJobResponse,
    CleanupPlanResponse, ClientEntry, ConversationId, DesignArtifactSummary, DesignCheckResponse,
    DesignDetailResponse, DesignExportResponse, DesignSystemResponse, NoticeEvent, PocketClient,
    ServerEvent, UploadedAttachment, access_mode_label,
    discovery::{
        default_data_dir, discover_local_server, ensure_server_installed, locate_node_runtime,
        read_launcher_access_mode, spawn_server_from_source_with_access,
    },
    is_valid_access_mode,
    sse::run_sse_loop,
};
use pp_state::{AppAction, ConnectionStatus, LocalPrefs, SendMode};
use rune::AppHandle;
use serde_json::{Value, json};
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{info, warn};

use crate::app_state::DesktopState;

const MAX_UPLOAD_PREVIEW_BYTES: usize = 5 * 1024 * 1024;

/// Unified command channel from the UI thread to the background Tokio worker.
#[derive(Debug, Clone)]
pub enum BackendCommand {
    /// Existing `pp_state::AppAction` commands.
    App(AppAction),

    // --- Subagents & Boards ---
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

    // --- Approvals with AskCard Form Values ---
    RespondApprovalWithValues {
        id: String,
        allow: bool,
        values: Option<HashMap<String, String>>,
    },

    // --- Message Actions, History Pagination & Export ---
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
    MarkSeen {
        items: Vec<(ConversationId, u64)>,
    },
    SubmitWithAttachments {
        id: ConversationId,
        text: String,
        mode: SendMode,
        attachments: Vec<Attachment>,
    },

    // --- Uploads & Off-Thread Image Fetching ---
    UploadAttachment {
        conv_id: ConversationId,
        local_id: u64,
        path: PathBuf,
    },
    FetchEntryImage {
        conv_id: ConversationId,
        entry_id: u64,
        index: usize,
    },
    FetchFileImage {
        conv_id: ConversationId,
        path: String,
    },

    // --- Live Browser JPEG Frame Loop & Input ---
    StartBrowserFrames {
        conv_id: ConversationId,
    },
    StopBrowserFrames,
    SendBrowserInput {
        conv_id: ConversationId,
        events: Vec<Value>,
    },

    // --- People & Invites ---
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

    // --- Artifacts, Shares, Folders, Omarchy Theme ---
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
    SetFolderFavorite {
        path: String,
        starred: bool,
    },
    CreateFolder {
        path: String,
    },
    LoadDesktopTheme,
    SetDesktopThemePolling {
        enabled: bool,
    },

    // --- Built-in Extensions ---
    LoadSessionTags,
    UpdateSessionTags {
        ids: Vec<ConversationId>,
        add: Vec<String>,
        remove: Vec<String>,
    },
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

    // --- Design Studio Extension (`pocket-design`) ---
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

fn user_facing_error(err: &pp_protocol::ProtocolError) -> String {
    match err {
        pp_protocol::ProtocolError::Api { message, .. } if !message.trim().is_empty() => {
            message.clone()
        }
        other => other.to_string(),
    }
}

/// Unified event channel from the background Tokio worker to the UI thread.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    Server(ServerEvent),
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
    AttachmentUploaded {
        conv_id: ConversationId,
        local_id: u64,
        result: Result<UploadedAttachment, String>,
        preview_bytes: Option<Vec<u8>>,
    },
    ImageBytesReady {
        key: String,
        bytes: Vec<u8>,
    },
    ImageFetchFailed {
        key: String,
    },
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
    ArtifactContentLoaded {
        key: String,
        content: String,
    },
    ArtifactContentFailed {
        key: String,
    },
    AgyRunsStatus {
        conv_id: ConversationId,
        eligible: bool,
        runs: Vec<AgyRunSummary>,
        error: Option<String>,
    },
    AskSomeoneFailed {
        conv_id: ConversationId,
        error: String,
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
    CleanupPlanLoaded(CleanupPlanResponse),
    CleanupJobLoaded(CleanupJobResponse),
    SwitchedToNewSession(ConversationId),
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

    // --- Design Studio Extension ---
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
}

/// Infers a MIME type from a file path's extension.
pub fn infer_mime_from_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        Some("pdf") => "application/pdf",
        Some("txt" | "log") => "text/plain",
        Some("md" | "markdown") => "text/markdown",
        Some("json") => "application/json",
        Some("rs") => "text/x-rust",
        Some("ts" | "tsx") => "text/typescript",
        Some("js" | "jsx" | "mjs" | "cjs") => "text/javascript",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("toml") => "application/toml",
        Some("yaml" | "yml") => "application/yaml",
        Some("xml") => "application/xml",
        Some("csv") => "text/csv",
        Some("py") => "text/x-python",
        Some("sh" | "bash" | "zsh") => "text/x-shellscript",
        Some("c" | "h") => "text/x-c",
        Some("cpp" | "cc" | "cxx" | "hpp") => "text/x-c++",
        Some("go") => "text/x-go",
        Some("java") => "text/x-java",
        Some("sql") => "application/sql",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

fn parse_session_tags_map(
    raw: HashMap<String, Vec<String>>,
) -> HashMap<ConversationId, Vec<String>> {
    raw.into_iter()
        .filter_map(|(k, v)| k.parse::<ConversationId>().ok().map(|id| (id, v)))
        .collect()
}

fn parse_conv_id_from_value(v: Option<&Value>) -> Option<ConversationId> {
    let val = v?;
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.parse::<u64>().ok()))
}

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub repo_dir: PathBuf,
    pub auto_spawn: bool,
    pub access_mode: Option<String>,
    pub demo_scene: Option<String>,
}

impl LaunchConfig {
    pub fn from_env_and_args() -> Self {
        let mut url = std::env::var("PI_POCKET_URL").ok().filter(|s| !s.is_empty());
        let mut token = std::env::var("PI_POCKET_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        let mut data_dir = std::env::var("PI_POCKET_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut access_mode = std::env::var("PI_POCKET_ACCESS")
            .ok()
            .filter(|s| is_valid_access_mode(s));
        let repo_dir = std::env::var("PI_POCKET_REPO")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/mnt/games/Development/pi-pocket"));
        let mut auto_spawn = true;
        let mut demo_scene = None;

        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--url" if i + 1 < args.len() => {
                    url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--token" if i + 1 < args.len() => {
                    token = Some(args[i + 1].clone());
                    i += 2;
                }
                "--data-dir" if i + 1 < args.len() => {
                    data_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--access" | "-a" if i + 1 < args.len() => {
                    if is_valid_access_mode(&args[i + 1]) {
                        access_mode = Some(args[i + 1].clone());
                    }
                    i += 2;
                }
                "--spawn-server" => {
                    auto_spawn = true;
                    i += 1;
                }
                "--no-auto-spawn" => {
                    auto_spawn = false;
                    i += 1;
                }
                "--demo" => {
                    demo_scene = Some(
                        args.get(i + 1)
                            .filter(|s| !s.starts_with('-'))
                            .cloned()
                            .unwrap_or_else(|| "chat".to_string()),
                    );
                    if args.get(i + 1).is_some_and(|s| !s.starts_with('-')) {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }

        Self {
            url,
            token,
            data_dir,
            repo_dir,
            auto_spawn,
            access_mode,
            demo_scene,
        }
    }
}

/// Spawns the background Tokio runtime thread that drives SSE streaming and HTTP actions.
pub fn spawn_backend_worker(
    cfg: LaunchConfig,
    tab_id: String,
    ui: AppHandle<DesktopState>,
    ev_tx: mpsc::Sender<BackendEvent>,
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<BackendCommand>,
) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start tokio runtime");

        rt.block_on(async move {
            let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
                let ev_tx = ev_tx.clone();
                let ui = ui.clone();
                Arc::new(move |ev: BackendEvent| {
                    let _ = ev_tx.send(ev);
                    ui.wake();
                })
            };
            let emit_server: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
                let emit = emit.clone();
                Arc::new(move |ev: ServerEvent| {
                    emit(BackendEvent::Server(ev));
                })
            };

            let shared_connection_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let subagents_seq = Arc::new(AtomicU64::new(0));
            let last_desktop_theme_stamp: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let mut active_client: Option<PocketClient> = None;
            let mut sse_shutdown: Option<watch::Sender<bool>> = None;
            type BootstrapResult = Option<(tokio::process::Child, String, String)>;
            enum AccessSwitchOutcome {
                Switched {
                    child: tokio::process::Child,
                    url: String,
                    token: String,
                    mode: String,
                },
                Failed {
                    mode: String,
                    message: String,
                    external_command: Option<String>,
                },
            }
            let mut browser_frames_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut agy_poll_task: Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)> =
                None;
            let mut spawned_child: Option<tokio::process::Child> = None;
            let mut current_access_mode: String = cfg
                .access_mode
                .clone()
                .filter(|m| is_valid_access_mode(m))
                .or_else(|| {
                    if cfg!(test) {
                        None
                    } else {
                        let data_dir = cfg.data_dir.clone().unwrap_or_else(default_data_dir);
                        read_launcher_access_mode(&data_dir).or_else(|| {
                            LocalPrefs::load()
                                .access_mode
                                .filter(|m| is_valid_access_mode(m))
                        })
                    }
                })
                .unwrap_or_else(|| "local".to_string());
            let (bootstrap_tx, mut bootstrap_rx) =
                tokio_mpsc::unbounded_channel::<BootstrapResult>();
            let mut bootstrap_task: Option<tokio::task::JoinHandle<()>> = None;
            let (access_switch_tx, mut access_switch_rx) =
                tokio_mpsc::unbounded_channel::<AccessSwitchOutcome>();
            let mut access_switch_task: Option<tokio::task::JoinHandle<()>> = None;
            let mut switch_seq: u64 = 0;
            let mut desktop_theme_polling = false;

            let cancel_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = slot.take() {
                    handle.abort();
                }
            };

            let launch_bootstrap = |slot: &mut Option<tokio::task::JoinHandle<()>>,
                                    repo_dir: PathBuf,
                                    data_dir: Option<PathBuf>,
                                    access_mode: String,
                                    ui_handle: AppHandle<DesktopState>,
                                    emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync>,
                                    tx: tokio_mpsc::UnboundedSender<BootstrapResult>| {
                if let Some(prev) = slot.take() {
                    prev.abort();
                }
                *slot = Some(tokio::spawn(async move {
                    let result = try_spawn_and_wait(
                        &repo_dir,
                        data_dir.as_deref(),
                        Some(access_mode.as_str()),
                        &ui_handle,
                        &emit_srv,
                    )
                    .await;
                    let _ = tx.send(result);
                }));
            };

            let stop_browser_frames =
                |slot: &mut Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)>| {
                    if let Some((sd, handle)) = slot.take() {
                        let _ = sd.send(true);
                        handle.abort();
                    }
                };

            let stop_agy_polling =
                |slot: &mut Option<(watch::Sender<bool>, tokio::task::JoinHandle<()>)>| {
                    if let Some((sd, handle)) = slot.take() {
                        let _ = sd.send(true);
                        handle.abort();
                    }
                };

            let start_connection = |url: String,
                                    token: String,
                                    tab_id: &str,
                                    sse_shutdown: &mut Option<watch::Sender<bool>>,
                                    active_client: &mut Option<PocketClient>,
                                    shared_conn_id: &Arc<Mutex<Option<String>>>,
                                    last_stamp: &Arc<Mutex<Option<String>>>,
                                    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>| {
                if let Some(prev) = sse_shutdown.take() {
                    let _ = prev.send(true);
                }
                if let Ok(mut guard) = shared_conn_id.lock() {
                    *guard = None;
                }
                match PocketClient::new(&url, &token) {
                    Ok(client) => {
                        *active_client = Some(client.clone());
                        let (sd_tx, sd_rx) = watch::channel(false);
                        *sse_shutdown = Some(sd_tx);

                        let emit_cb = emit_srv.clone();
                        let conn_id_slot = shared_conn_id.clone();
                        let stamp_slot = last_stamp.clone();
                        let sse_client = client.clone();
                        let tab = tab_id.to_string();
                        tokio::spawn(async move {
                            run_sse_loop(client, tab, None, sd_rx, move |ev| {
                                match &ev {
                                    ServerEvent::Hello(h) => {
                                        if let Ok(mut guard) = conn_id_slot.lock() {
                                            *guard = Some(h.connection.clone());
                                        }
                                        // Auto-load Omarchy desktop theme, session tags, and updates status on connect.
                                        let c = sse_client.clone();
                                        let emit_init = emit_cb.clone();
                                        let stamps = stamp_slot.clone();
                                        tokio::spawn(async move {
                                            if let Ok(resp) = c.get_desktop_theme().await {
                                                if let Ok(mut guard) = stamps.lock() {
                                                    *guard = resp
                                                        .theme
                                                        .as_ref()
                                                        .map(|t| t.stamp.clone());
                                                }
                                                emit_init(ServerEvent::DesktopThemeLoaded(
                                                    resp.theme,
                                                ));
                                            }
                                            if let Ok(tags) = c.get_session_tags().await {
                                                emit_init(ServerEvent::SessionTagsLoaded(
                                                    parse_session_tags_map(tags.tags),
                                                ));
                                            }
                                            if let Ok(status) = c.get_updates_status().await {
                                                emit_init(ServerEvent::UpdatesStatusLoaded(status));
                                            }
                                        });
                                    }
                                    ServerEvent::ExtEvent(ext) => {
                                        if ext.module == "session-tags" && ext.event == "changed" {
                                            let c = sse_client.clone();
                                            let emit_ext = emit_cb.clone();
                                            tokio::spawn(async move {
                                                if let Ok(tags) = c.get_session_tags().await {
                                                    emit_ext(ServerEvent::SessionTagsLoaded(
                                                        parse_session_tags_map(tags.tags),
                                                    ));
                                                }
                                            });
                                        } else if (ext.module == "antigravity"
                                            || ext.module == "pocket-antigravity"
                                            || ext.module.ends_with("-antigravity"))
                                            && ext.event == "runs"
                                            && let Some(cid) =
                                                parse_conv_id_from_value(ext.data.get("session"))
                                        {
                                            let c = sse_client.clone();
                                            let emit_ext = emit_cb.clone();
                                            tokio::spawn(async move {
                                                if let Ok(resp) = c.get_agy_runs(cid).await {
                                                    emit_ext(ServerEvent::AgyRunsLoaded {
                                                        conversation_id: cid,
                                                        runs: resp.runs,
                                                    });
                                                }
                                            });
                                        } else if (ext.module == "ask-someone"
                                            || ext.module == "pocket-ask-someone"
                                            || ext.module.ends_with("-ask-someone"))
                                            && let Some(cid) = parse_conv_id_from_value(
                                                ext.data.get("conversation"),
                                            )
                                        {
                                            let c = sse_client.clone();
                                            let emit_ext = emit_cb.clone();
                                            tokio::spawn(async move {
                                                if let Ok(resp) =
                                                    c.get_ask_someone_questions(cid).await
                                                {
                                                    emit_ext(ServerEvent::AskSomeoneLoaded {
                                                        conversation_id: cid,
                                                        questions: resp.questions,
                                                    });
                                                }
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                                emit_cb(ev);
                            })
                            .await;
                        });
                    }
                    Err(e) => {
                        emit_srv(ServerEvent::Disconnected {
                            reason: format!("Invalid server URL: {e}"),
                        });
                    }
                }
            };

            // Initial connection / auto-discovery & seamless local server bootstrap
            if let Some(url) = cfg.url.clone() {
                let token = cfg.token.clone().unwrap_or_default();
                start_connection(
                    url,
                    token,
                    &tab_id,
                    &mut sse_shutdown,
                    &mut active_client,
                    &shared_connection_id,
                    &last_desktop_theme_stamp,
                    &emit_server,
                );
            } else if let Some((url, token, detected_access)) =
                probe_local_server(cfg.data_dir.as_deref()).await
            {
                if let Some(mode) = detected_access {
                    current_access_mode = mode.clone();
                    emit(BackendEvent::DetectedServerAccess { mode, url: None });
                }
                info!(url = %url, access = %current_access_mode, "Connected directly to running local Pi Pocket server");
                start_connection(
                    url,
                    token,
                    &tab_id,
                    &mut sse_shutdown,
                    &mut active_client,
                    &shared_connection_id,
                    &last_desktop_theme_stamp,
                    &emit_server,
                );
            } else if cfg.auto_spawn {
                launch_bootstrap(
                    &mut bootstrap_task,
                    cfg.repo_dir.clone(),
                    cfg.data_dir.clone(),
                    current_access_mode.clone(),
                    ui.clone(),
                    emit_server.clone(),
                    bootstrap_tx.clone(),
                );
            } else {
                emit_server(ServerEvent::Disconnected {
                    reason: "No running local Pi Pocket server found. Connect or start one.".into(),
                });
            }

            // 6-second Omarchy desktop theme poll timer
            let mut theme_poll_interval = tokio::time::interval(Duration::from_secs(6));
            theme_poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Consume immediate first tick
            theme_poll_interval.tick().await;

            // Command dispatch + periodic desktop theme sync loop
            loop {
                tokio::select! {
                    Some(bootstrap_result) = bootstrap_rx.recv() => {
                        bootstrap_task = None;
                        if let Some((child, url, token)) = bootstrap_result {
                            spawned_child = Some(child);
                            start_connection(
                                url,
                                token,
                                &tab_id,
                                &mut sse_shutdown,
                                &mut active_client,
                                &shared_connection_id,
                                &last_desktop_theme_stamp,
                                &emit_server,
                            );
                        }
                    }
                    Some(switch_outcome) = access_switch_rx.recv() => {
                        access_switch_task = None;
                        match switch_outcome {
                            AccessSwitchOutcome::Switched {
                                child,
                                url,
                                token,
                                mode,
                            } => {
                                spawned_child = Some(child);
                                current_access_mode = mode.clone();
                                start_connection(
                                    url.clone(),
                                    token,
                                    &tab_id,
                                    &mut sse_shutdown,
                                    &mut active_client,
                                    &shared_connection_id,
                                    &last_desktop_theme_stamp,
                                    &emit_server,
                                );
                                emit(BackendEvent::AccessModeSwitched {
                                    mode: mode.clone(),
                                    url: Some(url),
                                    message: format!(
                                        "Server access switched to {}",
                                        access_mode_label(&mode)
                                    ),
                                });
                            }
                            AccessSwitchOutcome::Failed {
                                mode,
                                message,
                                external_command,
                            } => {
                                emit(BackendEvent::AccessModeError {
                                    mode,
                                    message,
                                    external_command,
                                });
                            }
                        }
                    }
                    _ = theme_poll_interval.tick(), if desktop_theme_polling => {
                        if let Some(client) = active_client.clone() {
                            let emit_poll = emit_server.clone();
                            let stamps = last_desktop_theme_stamp.clone();
                            tokio::spawn(async move {
                                if let Ok(resp) = client.get_desktop_theme().await {
                                    let new_stamp = resp.theme.as_ref().map(|t| t.stamp.clone());
                                    let changed = stamps
                                        .lock()
                                        .ok()
                                        .map(|mut g| {
                                            if *g != new_stamp {
                                                *g = new_stamp;
                                                true
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(true);
                                    if changed {
                                        emit_poll(ServerEvent::DesktopThemeLoaded(resp.theme));
                                    }
                                }
                            });
                        }
                    }
                    maybe_cmd = cmd_rx.recv() => {
                        let Some(cmd) = maybe_cmd else {
                            break;
                        };
                        match cmd {
                            BackendCommand::App(AppAction::Connect { url, token }) => {
                                cancel_bootstrap(&mut bootstrap_task);
                                cancel_bootstrap(&mut access_switch_task);
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                start_connection(
                                    url,
                                    token,
                                    &tab_id,
                                    &mut sse_shutdown,
                                    &mut active_client,
                                    &shared_connection_id,
                                    &last_desktop_theme_stamp,
                                    &emit_server,
                                );
                            }
                            BackendCommand::App(AppAction::SpawnLocalServer) => {
                                cancel_bootstrap(&mut access_switch_task);
                                stop_browser_frames(&mut browser_frames_task);
                                stop_agy_polling(&mut agy_poll_task);
                                if let Some((url, token, detected_access)) =
                                    probe_local_server(cfg.data_dir.as_deref()).await
                                {
                                    if let Some(mode) = detected_access {
                                        current_access_mode = mode.clone();
                                        emit(BackendEvent::DetectedServerAccess {
                                            mode,
                                            url: None,
                                        });
                                    }
                                    cancel_bootstrap(&mut bootstrap_task);
                                    start_connection(
                                        url,
                                        token,
                                        &tab_id,
                                        &mut sse_shutdown,
                                        &mut active_client,
                                        &shared_connection_id,
                                        &last_desktop_theme_stamp,
                                        &emit_server,
                                    );
                                } else if bootstrap_task
                                    .as_ref()
                                    .is_some_and(|handle| !handle.is_finished())
                                {
                                    emit_server(ServerEvent::Notice(NoticeEvent {
                                        level: "info".into(),
                                        message: "Local Pi Pocket server is already starting…"
                                            .into(),
                                    }));
                                } else {
                                    if let Some(old) = spawned_child.take() {
                                        shutdown_managed_child(old).await;
                                    }
                                    launch_bootstrap(
                                        &mut bootstrap_task,
                                        cfg.repo_dir.clone(),
                                        cfg.data_dir.clone(),
                                        current_access_mode.clone(),
                                        ui.clone(),
                                        emit_server.clone(),
                                        bootstrap_tx.clone(),
                                    );
                                }
                            }
                            BackendCommand::SwitchAccessMode { mode } => {
                                if !is_valid_access_mode(&mode) {
                                    emit(BackendEvent::AccessModeError {
                                        mode: mode.clone(),
                                        message: format!("Unsupported access mode: {mode}"),
                                        external_command: None,
                                    });
                                    continue;
                                }
                                current_access_mode = mode.clone();
                                cancel_bootstrap(&mut bootstrap_task);
                                cancel_bootstrap(&mut access_switch_task);

                                if let Some(old_child) = spawned_child.take() {
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    if let Some(sd) = sse_shutdown.take() {
                                        let _ = sd.send(true);
                                    }
                                    active_client = None;

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    access_switch_task = Some(tokio::spawn(async move {
                                        emit_srv(ServerEvent::Notice(NoticeEvent {
                                            level: "info".into(),
                                            message: format!(
                                                "Restarting Pi Pocket server in {} mode…",
                                                access_mode_label(&mode)
                                            ),
                                        }));
                                        shutdown_managed_child(old_child).await;
                                        match try_spawn_and_wait(
                                            &repo_dir,
                                            data_dir.as_deref(),
                                            Some(mode.as_str()),
                                            &ui_handle,
                                            &emit_srv,
                                        )
                                        .await
                                        {
                                            Some((child, url, token)) => {
                                                let _ = tx.send(AccessSwitchOutcome::Switched {
                                                    child,
                                                    url,
                                                    token,
                                                    mode,
                                                });
                                            }
                                            None => {
                                                let hint = match mode.as_str() {
                                                    "cloudflare" => "Ensure internet access is available and cloudflared can run.",
                                                    "tailscale" | "tailscale-serve" => "Ensure Tailscale is installed, running, and connected on this machine.",
                                                    "lan" => "Ensure a local network interface is connected.",
                                                    _ => "Check your local Pi Pocket server installation.",
                                                };
                                                let _ = tx.send(AccessSwitchOutcome::Failed {
                                                    mode: mode.clone(),
                                                    message: format!(
                                                        "Failed to start Pi Pocket server in {} mode. {hint}",
                                                        access_mode_label(&mode)
                                                    ),
                                                    external_command: None,
                                                });
                                            }
                                        }
                                    }));
                                } else if cfg.url.is_none()
                                    && probe_local_server(cfg.data_dir.as_deref()).await.is_none()
                                {
                                    // No local server currently running — start a managed server in the requested mode.
                                    stop_browser_frames(&mut browser_frames_task);
                                    stop_agy_polling(&mut agy_poll_task);
                                    if let Some(sd) = sse_shutdown.take() {
                                        let _ = sd.send(true);
                                    }
                                    active_client = None;

                                    let repo_dir = cfg.repo_dir.clone();
                                    let data_dir = cfg.data_dir.clone();
                                    let ui_handle = ui.clone();
                                    let emit_srv = emit_server.clone();
                                    let tx = access_switch_tx.clone();
                                    access_switch_task = Some(tokio::spawn(async move {
                                        match try_spawn_and_wait(
                                            &repo_dir,
                                            data_dir.as_deref(),
                                            Some(mode.as_str()),
                                            &ui_handle,
                                            &emit_srv,
                                        )
                                        .await
                                        {
                                            Some((child, url, token)) => {
                                                let _ = tx.send(AccessSwitchOutcome::Switched {
                                                    child,
                                                    url,
                                                    token,
                                                    mode,
                                                });
                                            }
                                            None => {
                                                let _ = tx.send(AccessSwitchOutcome::Failed {
                                                    mode: mode.clone(),
                                                    message: format!(
                                                        "Failed to start Pi Pocket server in {} mode.",
                                                        access_mode_label(&mode)
                                                    ),
                                                    external_command: None,
                                                });
                                            }
                                        }
                                    }));
                                } else {
                                    let cli_cmd = format!("pi-pocket --access {mode}");
                                    emit(BackendEvent::AccessModeError {
                                        mode: mode.clone(),
                                        message: format!(
                                            "This Pi Pocket server was started outside Desktop (not managed by this window). Restart it externally with `{cli_cmd}` to switch to {} mode.",
                                            access_mode_label(&mode)
                                        ),
                                        external_command: Some(cli_cmd),
                                    });
                                }
                            }
                            BackendCommand::SetDesktopThemePolling { enabled } => {
                                desktop_theme_polling = enabled;
                                if enabled && let Some(client) = active_client.clone() {
                                    let emit_poll = emit_server.clone();
                                    let stamps = last_desktop_theme_stamp.clone();
                                    tokio::spawn(async move {
                                        if let Ok(resp) = client.get_desktop_theme().await {
                                            if let Ok(mut g) = stamps.lock() {
                                                *g = resp.theme.as_ref().map(|t| t.stamp.clone());
                                            }
                                            emit_poll(ServerEvent::DesktopThemeLoaded(resp.theme));
                                        }
                                    });
                                }
                            }
                            BackendCommand::StopBrowserFrames => {
                                stop_browser_frames(&mut browser_frames_task);
                            }
                            BackendCommand::StartBrowserFrames { conv_id } => {
                                stop_browser_frames(&mut browser_frames_task);
                                let Some(client) = active_client.clone() else {
                                    continue;
                                };
                                let (sd_tx, mut sd_rx) = watch::channel(false);
                                let emit_frames = emit.clone();
                                let handle = tokio::spawn(async move {
                                    let mut seq: u64 = 0;
                                    let mut backoff_ms: u64 = 400;
                                    loop {
                                        if *sd_rx.borrow() {
                                            break;
                                        }
                                        let fetch_res = tokio::select! {
                                            _ = sd_rx.changed() => break,
                                            res = client.fetch_browser_frame(conv_id, seq) => res,
                                        };
                                        match fetch_res {
                                            Ok(BrowserFramePoll::Frame(f)) => {
                                                seq = f.seq;
                                                backoff_ms = 400;
                                                emit_frames(BackendEvent::BrowserFrame {
                                                    conv_id,
                                                    seq: f.seq,
                                                    width: f.width,
                                                    height: f.height,
                                                    jpeg: f.jpeg,
                                                });
                                            }
                                            Ok(BrowserFramePoll::NoChange { closed: true }) => {
                                                backoff_ms = 400;
                                                tokio::select! {
                                                    _ = sd_rx.changed() => break,
                                                    _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
                                                }
                                            }
                                            Ok(BrowserFramePoll::NoChange { closed: false }) => {
                                                backoff_ms = 400;
                                                tokio::select! {
                                                    _ = sd_rx.changed() => break,
                                                    _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                                                }
                                            }
                                            Err(_) => {
                                                let wait = Duration::from_millis(backoff_ms);
                                                backoff_ms = (backoff_ms * 2).min(5000);
                                                tokio::select! {
                                                    _ = sd_rx.changed() => break,
                                                    _ = tokio::time::sleep(wait) => {}
                                                }
                                            }
                                        }
                                    }
                                });
                                browser_frames_task = Some((sd_tx, handle));
                            }
                            BackendCommand::StopAgyPolling => {
                                stop_agy_polling(&mut agy_poll_task);
                            }
                            BackendCommand::StartAgyPolling { conv_id, run_id } => {
                                stop_agy_polling(&mut agy_poll_task);
                                let Some(client) = active_client.clone() else {
                                    continue;
                                };
                                let (sd_tx, mut sd_rx) = watch::channel(false);
                                let emit_agy = emit.clone();
                                let handle = tokio::spawn(async move {
                                    let mut since: u64 = 0;
                                    let mut gen_id = String::new();
                                    loop {
                                        if *sd_rx.borrow() {
                                            break;
                                        }
                                        let fetch_res = tokio::select! {
                                            _ = sd_rx.changed() => break,
                                            res = client.get_agy_steps(conv_id, &run_id, since, &gen_id, 300) => res,
                                        };
                                        match fetch_res {
                                            Ok(steps) => {
                                                let more = steps.more;
                                                let run_status = steps
                                                    .run
                                                    .get("status")
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("");
                                                let live = matches!(
                                                    run_status,
                                                    "running" | "starting"
                                                );
                                                gen_id = steps.r#gen.clone();
                                                since = if more { 0 } else { steps.rev };
                                                emit_agy(BackendEvent::AgyStepsLoaded {
                                                    conv_id,
                                                    run_id: run_id.clone(),
                                                    steps,
                                                });
                                                if more {
                                                    tokio::select! {
                                                        _ = sd_rx.changed() => break,
                                                        _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                                                    }
                                                } else if !live {
                                                    break;
                                                } else {
                                                    tokio::select! {
                                                        _ = sd_rx.changed() => break,
                                                        _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                                                    }
                                                }
                                            }
                                            Err(pp_protocol::ProtocolError::Api {
                                                status: 401 | 403 | 404,
                                                ..
                                            }) => {
                                                break;
                                            }
                                            Err(_) => {
                                                tokio::select! {
                                                    _ = sd_rx.changed() => break,
                                                    _ = tokio::time::sleep(Duration::from_millis(3000)) => {}
                                                }
                                            }
                                        }
                                    }
                                });
                                agy_poll_task = Some((sd_tx, handle));
                            }
                            other => {
                                let Some(client) = active_client.clone() else {
                                    if !other.is_passive() {
                                        emit_server(ServerEvent::ActionError(
                                            "Not connected to a Pi Pocket server".into(),
                                        ));
                                    }
                                    continue;
                                };
                                let conn_id = shared_connection_id
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.clone());
                                let emit_ev = emit.clone();
                                let emit_srv = emit_server.clone();
                                let tab = tab_id.clone();
                                let sub_seq = subagents_seq.clone();
                                let bg_map = bg_attempt_ids.clone();
                                if matches!(
                                    other,
                                    BackendCommand::App(AppAction::SwitchSession(_))
                                        | BackendCommand::ForkSession { .. }
                                        | BackendCommand::ResendEntry { .. }
                                ) {
                                    switch_seq += 1;
                                }
                                let seq = switch_seq;
                                tokio::spawn(async move {
                                    execute_command(
                                        client, conn_id, tab, seq, sub_seq, bg_map, other,
                                        &emit_ev, &emit_srv,
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                }
            }

            cancel_bootstrap(&mut bootstrap_task);
            cancel_bootstrap(&mut access_switch_task);
            stop_browser_frames(&mut browser_frames_task);
            stop_agy_polling(&mut agy_poll_task);
            if let Some(sd) = sse_shutdown.take() {
                let _ = sd.send(true);
            }
            if let Some(child) = spawned_child.take() {
                shutdown_managed_child(child).await;
            }
        });
    });
}

/// Gracefully shuts down a Desktop-managed `pi-pocket --desktop` launcher process.
///
/// Dropping `stdin` triggers the launcher's built-in `--desktop` EOF shutdown path, which cleanly
/// tears down any Cloudflare tunnel or Tailscale Serve mount and releases `launcher.lock`.
/// Falls back to SIGKILL if the process does not exit within 5 seconds.
async fn shutdown_managed_child(mut child: tokio::process::Child) {
    drop(child.stdin.take());
    if tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

async fn probe_local_server(
    data_dir: Option<&Path>,
) -> Option<(String, String, Option<String>)> {
    let found = discover_local_server(data_dir)?;
    let probe_client = PocketClient::new(&found.url, &found.token).ok()?;
    let probe = tokio::time::timeout(Duration::from_secs(2), probe_client.probe_info()).await;
    if matches!(probe, Ok(Ok(_))) {
        Some((found.url, found.token, found.access_mode))
    } else {
        None
    }
}

async fn try_spawn_and_wait(
    repo_dir: &Path,
    data_dir: Option<&Path>,
    access_mode: Option<&str>,
    ui: &AppHandle<DesktopState>,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Option<(tokio::process::Child, String, String)> {
    let set_discovering = || {
        ui.update(|st, _| {
            st.app.connection = ConnectionStatus::Discovering;
        });
    };
    let emit_notice = |level: &str, message: String| {
        emit(ServerEvent::Notice(NoticeEvent {
            level: level.to_string(),
            message,
        }));
    };

    set_discovering();

    let source = match ensure_server_installed(Some(repo_dir), |status| {
        info!("{status}");
        set_discovering();
        emit_notice("info", status.to_string());
    })
    .await
    {
        Ok(src) => src,
        Err(e) => {
            let msg = e.to_string();
            warn!("Failed to install/locate local Pi Pocket server: {msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    };

    let node_label = locate_node_runtime()
        .map(|n| n.label())
        .unwrap_or("system");
    let mode_label = access_mode
        .filter(|m| is_valid_access_mode(m))
        .map(access_mode_label)
        .unwrap_or("Local");
    info!(
        source = source.label(),
        node = node_label,
        access = access_mode.unwrap_or("local"),
        entry = %source.entry_path().display(),
        "Starting local Pi Pocket server"
    );
    set_discovering();
    emit_notice(
        "info",
        format!(
            "Starting Pi Pocket server ({}, {mode_label})…",
            source.label()
        ),
    );

    let mut child = match spawn_server_from_source_with_access(&source, data_dir, None, access_mode)
    {
        Ok(c) => c,
        Err(e) => {
            let msg = format!(
                "Failed to spawn local Pi Pocket server ({}): {e}",
                source.label()
            );
            warn!("{msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    };

    // Poll up to 30 seconds (120 × 250ms) for the freshly started server (and any Cloudflare
    // Quick Tunnel / Tailscale Serve setup) to write config.json and answer /api/pocket/info.
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(250)).await;

        if let Some((url, token, _)) = probe_local_server(data_dir).await {
            info!(
                url = %url,
                source = source.label(),
                access = access_mode.unwrap_or("local"),
                "Local Pi Pocket server is ready"
            );
            emit_notice(
                "info",
                format!(
                    "Pi Pocket server ready ({}, {mode_label})",
                    source.label()
                ),
            );
            return Some((child, url, token));
        }

        if let Ok(Some(status)) = child.try_wait() {
            let msg = format!(
                "Pi Pocket server ({}, {mode_label}) exited before becoming ready ({status})",
                source.label()
            );
            warn!("{msg}");
            emit_notice("error", msg.clone());
            emit(ServerEvent::Disconnected { reason: msg });
            return None;
        }
    }

    shutdown_managed_child(child).await;
    let msg = format!(
        "Timed out waiting for Pi Pocket server ({mode_label}) to start"
    );
    warn!("{msg}");
    emit_notice("error", msg.clone());
    emit(ServerEvent::Disconnected { reason: msg });
    None
}

async fn handle_action(
    client: PocketClient,
    conn_id: Option<String>,
    seq: u64,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    action: AppAction,
    emit: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match action {
        AppAction::SwitchSession(id) => {
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, id, seq).await?;
            }
        }
        AppAction::CreateSession {
            cwd,
            title,
            worktree,
        } => {
            let new_id = client
                .create_session(Some(&cwd), title.as_deref(), worktree)
                .await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq + 1).await?;
            }
        }
        AppAction::UpdateSession {
            id,
            title,
            archived,
        } => {
            client
                .update_session(id, title.as_deref(), archived)
                .await?;
        }
        AppAction::Submit { id, text, mode } => {
            let req_id = PocketClient::new_request_id();
            client
                .submit(id, &text, &req_id, Some(mode.as_api_str()), &[])
                .await?;
        }
        AppAction::Abort(id) => {
            client.abort(id).await?;
        }
        AppAction::Withdraw { id, submission_id } => {
            client.withdraw(id, submission_id).await?;
        }
        AppAction::MoveQueued {
            id,
            submission_id,
            mode,
        } => {
            client
                .move_queued(id, submission_id, mode.as_api_str())
                .await?;
        }
        AppAction::HeldSend(id) => {
            let _ = client.held_action(id, "send", None).await?;
        }
        AppAction::HeldDrop { id, key } => {
            let _ = client.held_action(id, "drop", Some(&key)).await?;
        }
        AppAction::RespondApproval { approval_id, allow } => {
            client.respond_approval(&approval_id, allow).await?;
        }
        AppAction::Configure {
            id,
            model,
            thinking_level,
            cwd,
        } => {
            client
                .configure(
                    id,
                    model.as_ref(),
                    thinking_level.as_deref(),
                    cwd.as_deref(),
                )
                .await?;
        }
        AppAction::SetPlan { id, on } => {
            client.set_plan(id, on).await?;
        }
        AppAction::ApprovePlan(id) => {
            client.approve_plan(id).await?;
        }
        AppAction::RunShell {
            id,
            command,
            context,
        } => {
            let _ = client.run_shell(id, &command, context).await?;
        }
        AppAction::Fork {
            id,
            entry_id,
            worktree,
        } => {
            let forked = client.fork(id, entry_id, worktree).await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(forked), seq + 1).await?;
            }
        }
        AppAction::Compact(id) => {
            client.compact(id, None).await?;
        }
        AppAction::Reset(id) => {
            client.reset(id, None).await?;
        }
        AppAction::LoadFiles(id) => {
            let resp = client.list_files(id).await?;
            emit(ServerEvent::FilesLoaded {
                conversation_id: id,
                files: resp.files,
            });
        }
        AppAction::ViewFile { id, path } => {
            let view = client.view_file(id, &path).await?;
            emit(ServerEvent::FileViewed {
                conversation_id: id,
                view,
            });
        }
        AppAction::LoadChanges(id) => {
            let changes = client.get_changes(id).await?;
            let first_path = changes.files.first().map(|f| f.path.clone());
            emit(ServerEvent::ChangesLoaded {
                conversation_id: id,
                changes,
            });
            if let Some(p) = first_path
                && let Ok(patch) = client.get_diff(id, &p).await
            {
                emit(ServerEvent::DiffLoaded {
                    conversation_id: id,
                    path: p,
                    patch,
                });
            }
        }
        AppAction::LoadDiff { id, path } => {
            let patch = client.get_diff(id, &path).await?;
            emit(ServerEvent::DiffLoaded {
                conversation_id: id,
                path,
                patch,
            });
        }
        AppAction::RevertChange { id, path } => {
            client.revert_change(id, &path).await?;
            let changes = client.get_changes(id).await?;
            emit(ServerEvent::ChangesLoaded {
                conversation_id: id,
                changes,
            });
        }
        AppAction::LoadBranches(id) => {
            let branches = client.get_branches(id).await?;
            emit(ServerEvent::BranchesLoaded {
                conversation_id: id,
                branches,
            });
        }
        AppAction::LoadPrompts(id) => {
            let prompts = client.get_prompts(id).await?;
            emit(ServerEvent::PromptsLoaded {
                conversation_id: id,
                prompts,
            });
        }
        AppAction::SwitchBranch { id, name, create } => {
            let _ = client.switch_branch(id, &name, create).await?;
            let branches = client.get_branches(id).await?;
            emit(ServerEvent::BranchesLoaded {
                conversation_id: id,
                branches,
            });
        }
        AppAction::SendChat {
            id,
            text,
            quote_entry_id,
        } => {
            let req_id = PocketClient::new_request_id();
            let _ = client.send_chat(id, &text, &req_id, quote_entry_id).await?;
        }
        AppAction::ToggleReaction {
            id,
            entry_id,
            emoji,
        } => {
            client.toggle_reaction(id, entry_id, &emoji).await?;
        }
        AppAction::TogglePin { id, entry_id } => {
            let _ = client.toggle_pin(id, entry_id).await?;
        }
        AppAction::SaveNotes { id, text, rev } => {
            let notes = client.save_notes(id, &text, rev).await?;
            emit(ServerEvent::Notes(notes));
        }
        AppAction::TurnsAction { id, action } => {
            client.turns_action(id, &action, None).await?;
        }
        AppAction::BrowseFs { path, hidden } => {
            let fs = client.browse_fs(path.as_deref(), hidden).await?;
            emit(ServerEvent::FsLoaded(fs));
        }
        AppAction::SubscribePeeks(ids) => {
            if let Some(cid) = conn_id {
                client.subscribe_peeks(&cid, &ids).await?;
            }
        }
        AppAction::RestartServer => {
            client.restart_server().await?;
        }
        // --- Full Feature Parity Actions ---
        AppAction::SetModelAutoCompact { model, tokens } => {
            let map = client.set_model_auto_compact(&model, tokens).await?;
            emit(ServerEvent::ModelAutoCompactUpdated(map));
        }
        AppAction::UpdateServerSetting { key, value } => {
            client.update_setting(&key, value).await?;
        }
        AppAction::SetSubagentModel { model, allowed } => {
            let list = client.set_subagent_model(&model, allowed).await?;
            emit(ServerEvent::SubagentModelsUpdated(list));
        }
        AppAction::SetInstructions { id, text } => {
            client.set_instructions(id, &text).await?;
        }
        AppAction::CompactWithInstructions { id, instructions } => {
            client.compact(id, instructions.as_deref()).await?;
        }
        AppAction::ResetWithNote { id, note } => {
            client.reset(id, note.as_deref()).await?;
        }
        AppAction::LoadProviders => {
            let rows = client.get_providers().await?;
            emit(ServerEvent::ProvidersLoaded(rows));
            if let Ok(custom) = client.get_custom_providers().await {
                emit(ServerEvent::CustomProvidersLoaded(custom));
            }
            if let Ok(classifiers) = client.get_classifier_models().await {
                emit(ServerEvent::ClassifierModelsLoaded(classifiers));
            }
        }
        AppAction::ProviderLogin {
            provider_id,
            login_type,
        } => {
            let _flow_id = client.provider_login(&provider_id, &login_type).await?;
        }
        AppAction::ProviderLogout(provider_id) => {
            client.provider_logout(&provider_id).await?;
            let rows = client.get_providers().await?;
            emit(ServerEvent::ProvidersLoaded(rows));
        }
        AppAction::AnswerAuthPrompt {
            flow_id,
            prompt_id,
            value,
            cancel,
        } => {
            client
                .answer_auth_prompt(&flow_id, &prompt_id, value.as_deref(), cancel)
                .await?;
        }
        AppAction::CancelAuthFlow(flow_id) => {
            client.cancel_auth_flow(&flow_id).await?;
        }
        AppAction::RefreshModels => {
            client.refresh_models().await?;
        }
        AppAction::CreateCustomProvider {
            name,
            base_url,
            api_key,
            no_key,
        } => {
            let _ = client
                .create_custom_provider(&name, &base_url, api_key.as_deref(), no_key)
                .await?;
            let custom = client.get_custom_providers().await?;
            emit(ServerEvent::CustomProvidersLoaded(custom));
        }
        AppAction::DeleteCustomProvider(id) => {
            client.delete_custom_provider(&id).await?;
            let custom = client.get_custom_providers().await?;
            emit(ServerEvent::CustomProvidersLoaded(custom));
        }
        AppAction::LoadUsage => {
            let snap = client.get_usage().await?;
            emit(ServerEvent::UsageSnapshotLoaded(snap));
        }
        AppAction::RefreshUsage(provider) => {
            let snap = client.refresh_usage(provider.as_deref()).await?;
            emit(ServerEvent::UsageSnapshotLoaded(snap));
        }
        AppAction::LoadSpend => {
            let summary = client.get_spend().await?;
            emit(ServerEvent::SpendLoaded(summary));
        }
        AppAction::SetSessionBudget { session, budget } => {
            let summary = client.set_session_budget(session, budget).await?;
            emit(ServerEvent::SpendLoaded(summary));
        }
        AppAction::LoadMemory { id, pending_all } => {
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::AddMemory { id, text, scope } => {
            let _ = client.add_memory(id, &text, &scope).await?;
            let view = client.get_memory(id, false).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::ApproveMemory {
            id,
            lesson_id,
            text,
            forget,
            pending_all,
        } => {
            let _ = client
                .approve_memory(id, &lesson_id, text.as_deref(), forget, pending_all)
                .await?;
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::DiscardMemory {
            id,
            lesson_id,
            pending_all,
        } => {
            let _ = client.discard_memory(id, &lesson_id, pending_all).await?;
            let view = client.get_memory(id, pending_all).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::RemoveMemory { id, lesson_id } => {
            let _ = client.remove_memory(id, &lesson_id).await?;
            let view = client.get_memory(id, false).await?;
            emit(ServerEvent::MemoryLoaded {
                conversation_id: id,
                view,
            });
        }
        AppAction::CreateSchedule {
            id,
            when,
            compact_before,
        } => {
            let _ = client.create_schedule(id, &when, compact_before).await?;
        }
        AppAction::PauseSchedule {
            id,
            schedule_id,
            paused,
        } => {
            let _ = client.pause_schedule(id, &schedule_id, paused).await?;
        }
        AppAction::CancelSchedule { id, schedule_id } => {
            client.cancel_schedule(id, &schedule_id).await?;
        }
        AppAction::LoadBackground(id) => {
            let resp = client.get_background(id).await?;
            if let Ok(mut map) = bg_attempt_ids.lock() {
                for t in &resp.tasks {
                    map.insert((id, t.task_id), t.id.clone());
                }
            }
            emit(ServerEvent::BackgroundLoaded {
                conversation_id: id,
                tasks: resp.tasks,
            });
        }
        AppAction::LoadBackgroundOutput { id, task_id } => {
            let cached_attempt = bg_attempt_ids
                .lock()
                .ok()
                .and_then(|map| map.get(&(id, task_id)).cloned());
            let attempt_id = if let Some(aid) = cached_attempt {
                aid
            } else {
                // Refresh task list so we resolve durable `taskId` -> string attempt `id` (e.g. "000202")
                let mut resolved = None;
                if let Ok(resp) = client.get_background(id).await {
                    if let Ok(mut map) = bg_attempt_ids.lock() {
                        for t in &resp.tasks {
                            if t.task_id == task_id {
                                resolved = Some(t.id.clone());
                            }
                            map.insert((id, t.task_id), t.id.clone());
                        }
                    }
                    emit(ServerEvent::BackgroundLoaded {
                        conversation_id: id,
                        tasks: resp.tasks,
                    });
                }
                resolved.unwrap_or_else(|| task_id.to_string())
            };
            let output = client
                .get_background_output(id, &attempt_id, None, Some(20_000))
                .await?;
            emit(ServerEvent::BackgroundOutputLoaded {
                conversation_id: id,
                task_id,
                output,
            });
        }
        AppAction::StopBackground { id, task_id } => {
            client.stop_background(id, task_id).await?;
            let resp = client.get_background(id).await?;
            if let Ok(mut map) = bg_attempt_ids.lock() {
                for t in &resp.tasks {
                    map.insert((id, t.task_id), t.id.clone());
                }
            }
            emit(ServerEvent::BackgroundLoaded {
                conversation_id: id,
                tasks: resp.tasks,
            });
        }
        AppAction::LoadArtifacts => {
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
        }
        AppAction::DeleteArtifact { id, artifact_id } => {
            client.delete_artifact(id, &artifact_id).await?;
            let items = client.get_artifacts().await?;
            emit(ServerEvent::ArtifactsLoaded(items));
        }
        AppAction::LoadHooks => {
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::CreateHook {
            target,
            name,
            instructions,
        } => {
            let _ = client.create_hook(target, &name, &instructions).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::RemoveHook(hook_id) => {
            client.remove_hook(&hook_id).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::RemoveRepoWatch(watch_id) => {
            client.remove_repo_watch(&watch_id).await?;
            let hooks = client.get_hooks().await?;
            emit(ServerEvent::HooksLoaded(hooks));
        }
        AppAction::LoadRunningBoard => {
            let board = client.get_running_board().await?;
            emit(ServerEvent::RunningBoardLoaded(board));
        }
        AppAction::LoadSubagentsBoard => {
            let entries = client.get_subagents_board().await?;
            emit(ServerEvent::SubagentsBoardLoaded(entries));
            if let Some(cid) = conn_id {
                let _ = client.subscribe_subagents(&cid, true).await;
            }
        }
        AppAction::TogglePip(on) => {
            if let Some(cid) = conn_id {
                let pip = client.toggle_pip(&cid, on).await?;
                emit(ServerEvent::PipUpdated(pip));
            }
        }
        AppAction::LoadPiSessions(q) => {
            let resp = client.get_pi_sessions(q.as_deref()).await?;
            emit(ServerEvent::PiSessionsLoaded(resp.sessions));
        }
        AppAction::ContinuePiSession(path) => {
            let new_id = client.continue_pi_session(&path).await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq + 1).await?;
            }
        }
        AppAction::LoadBrowser(id) => {
            let state = client.get_browser_state(id).await?;
            emit(ServerEvent::BrowserStateLoaded {
                conversation_id: id,
                state,
            });
            if let Ok(entries) = client.get_browser_console(id).await {
                emit(ServerEvent::BrowserConsoleLoaded {
                    conversation_id: id,
                    entries,
                });
            }
            if let Ok(servers) = client.get_browser_servers(id).await {
                emit(ServerEvent::BrowserServersLoaded {
                    conversation_id: id,
                    servers,
                });
            }
        }
        AppAction::BrowserAction { id, action, body } => {
            let state = client.browser_action(id, &action, body).await?;
            emit(ServerEvent::BrowserStateLoaded {
                conversation_id: id,
                state,
            });
        }
        AppAction::LoadExtensions => {
            let resp = client.get_extensions().await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::SetExtensionEnabled { file, enabled } => {
            let resp = client.set_extension_enabled(&file, enabled).await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::ReloadExtension(file) => {
            let resp = client.reload_extension(&file).await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::InstallGuardModel => {
            let resp = client.install_guard_model().await?;
            emit(ServerEvent::ExtensionsLoaded(resp));
        }
        AppAction::LoadExtensionSettings(slug) => {
            let schema = client.get_extension_settings(&slug).await?;
            emit(ServerEvent::ExtensionSettingsLoaded { slug, schema });
        }
        AppAction::SaveExtensionSettings { slug, patch } => {
            let schema = client.put_extension_settings(&slug, patch).await?;
            emit(ServerEvent::ExtensionSettingsLoaded { slug, schema });
            emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: "Extension settings saved".into(),
            }));
        }
        AppAction::RunExtensionCommand {
            id,
            command_id,
            args,
        } => {
            let req_id = PocketClient::new_request_id();
            let receipt = client
                .run_extension_command(id, &command_id, &args, &req_id)
                .await?;
            if receipt.kind == "toast"
                && let Some(msg) = receipt.message
            {
                emit(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                    level: receipt.level.unwrap_or_else(|| "info".into()),
                    message: msg,
                }));
            }
        }
        AppAction::StopExtensionCommand { id, task_id } => {
            client.stop_extension_command(id, task_id).await?;
        }
        AppAction::LoadGallery { refresh } => {
            let index = client.gallery_index(refresh).await?;
            emit(ServerEvent::GalleryIndexLoaded(index));
            if let Ok(reach) = client.gallery_reach().await {
                emit(ServerEvent::GalleryReachLoaded(reach));
            }
        }
        AppAction::GalleryInstall {
            name,
            pin,
            enable_file,
        } => {
            let _ = client.gallery_install(&name, &pin).await?;
            if let Some(file) = enable_file {
                let resp = client.set_extension_enabled(&file, true).await?;
                emit(ServerEvent::ExtensionsLoaded(resp));
            } else if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(false).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
        }
        AppAction::GalleryPreviewUpdate(name) => {
            let preview = client.gallery_update_preview(&name).await?;
            emit(ServerEvent::GalleryUpdatePreviewLoaded(preview));
        }
        AppAction::GalleryApplyUpdate { name, pin, enabled } => {
            let _ = client.gallery_update_apply(&name, &pin, enabled).await?;
            if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(true).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
        }
        AppAction::GalleryUninstall(name) => {
            client.gallery_uninstall(&name).await?;
            if let Ok(resp) = client.get_extensions().await {
                emit(ServerEvent::ExtensionsLoaded(resp));
            }
            if let Ok(index) = client.gallery_index(false).await {
                emit(ServerEvent::GalleryIndexLoaded(index));
            }
        }
        AppAction::ActSurface {
            id,
            surface_id,
            pv,
            set,
            event,
        } => {
            let _ = client
                .act_surface(id, &surface_id, pv, set, event.as_deref())
                .await?;
        }
        AppAction::Connect { .. } | AppAction::SpawnLocalServer => {}
    }
    Ok(())
}

/// Runs a single [`BackendCommand`], turning errors into `ServerEvent::ActionError` ONLY for
/// user-initiated commands. Passive/background commands log with `warn!` and emit per-feature
/// quiet failure events where applicable.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_command(
    client: PocketClient,
    conn_id: Option<String>,
    tab_id: String,
    seq: u64,
    subagents_seq: Arc<AtomicU64>,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) {
    let passive = cmd.is_passive();
    if let Err(err) = handle_command(
        client,
        conn_id,
        tab_id,
        seq,
        subagents_seq,
        bg_attempt_ids,
        cmd,
        emit,
        emit_srv,
    )
    .await
    {
        if passive {
            warn!("Passive backend command failed: {err}");
        } else {
            warn!("Backend command failed: {err}");
            emit_srv(ServerEvent::ActionError(err.to_string()));
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_command(
    client: PocketClient,
    conn_id: Option<String>,
    tab_id: String,
    seq: u64,
    subagents_seq: Arc<AtomicU64>,
    bg_attempt_ids: Arc<Mutex<HashMap<(ConversationId, u64), String>>>,
    cmd: BackendCommand,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::App(AppAction::LoadBrowser(id)) => {
            match client.get_browser_state(id).await {
                Ok(state) => {
                    emit_srv(ServerEvent::BrowserStateLoaded {
                        conversation_id: id,
                        state,
                    });
                    if let Ok(entries) = client.get_browser_console(id).await {
                        emit_srv(ServerEvent::BrowserConsoleLoaded {
                            conversation_id: id,
                            entries,
                        });
                    }
                    if let Ok(servers) = client.get_browser_servers(id).await {
                        emit_srv(ServerEvent::BrowserServersLoaded {
                            conversation_id: id,
                            servers,
                        });
                    }
                }
                Err(err) => {
                    warn!("LoadBrowser failed for {id}: {err}");
                    emit(BackendEvent::BrowserLoadFailed {
                        conv_id: id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::App(action) => {
            handle_action(client, conn_id, seq, bg_attempt_ids, action, emit_srv).await?;
        }

        // --- Subagents & Boards ---
        BackendCommand::DismissSubagent { conv_id, at } => {
            let resp = client.dismiss_subagent(conv_id, at).await?;
            if resp.get("newer").and_then(Value::as_bool) == Some(true) {
                emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                    level: "info".into(),
                    message: "Not dismissed: subagent failed again since.".into(),
                }));
            }
        }
        BackendCommand::SetSubagentHidden {
            conv_id,
            hidden,
            at,
        } => {
            client.set_subagent_hidden(conv_id, hidden, at).await?;
        }
        BackendCommand::SubscribeSubagents { on } => {
            let my_seq = subagents_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let connection = conn_id.as_deref().unwrap_or(tab_id.as_str());
            if subagents_seq.load(Ordering::SeqCst) == my_seq {
                client.subscribe_subagents(connection, on).await?;
            }
        }
        BackendCommand::LoadRunningBoard => {
            let board = client.get_running_board().await?;
            emit_srv(ServerEvent::RunningBoardLoaded(board));
        }
        BackendCommand::LoadSubagentsBoard => {
            let entries = client.get_subagents_board().await?;
            emit_srv(ServerEvent::SubagentsBoardLoaded(entries));
        }

        // --- Approvals with AskCard Form Values ---
        BackendCommand::RespondApprovalWithValues { id, allow, values } => {
            client
                .respond_approval_with_values(&id, allow, values)
                .await?;
        }

        // --- Message Actions, History Pagination & Export ---
        BackendCommand::ForkSession {
            id,
            entry_id,
            worktree,
        } => {
            let new_id = client.fork(id, entry_id, worktree).await?;
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq).await?;
            }
            emit(BackendEvent::SwitchedToNewSession(new_id));
            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: "Opened the new session. The original is unchanged.".into(),
            }));
        }
        BackendCommand::ResendEntry {
            id,
            entry_id,
            text,
            model,
            worktree,
        } => {
            let new_id = if model.is_some() || worktree {
                let mut body = serde_json::Map::new();
                body.insert("entryId".into(), json!(entry_id));
                if let Some(t) = text.as_deref() {
                    body.insert("text".into(), json!(t));
                }
                if let Some((provider, model_id)) = model.as_ref() {
                    body.insert(
                        "model".into(),
                        json!({ "provider": provider, "modelId": model_id }),
                    );
                }
                if worktree {
                    body.insert("worktree".into(), json!(true));
                }
                let resp: Value = client
                    .post_json(&format!("/api/c/{id}/resend"), &Value::Object(body))
                    .await?;
                resp.get("id")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| pp_protocol::ProtocolError::Api {
                        status: 500,
                        message: "Missing conversation id in resend response".into(),
                    })?
            } else {
                client.resend(id, entry_id, text.as_deref()).await?
            };
            if let Some(cid) = conn_id {
                client.switch_conversation(&cid, Some(new_id), seq).await?;
            }
            emit(BackendEvent::SwitchedToNewSession(new_id));
        }
        BackendCommand::LoadWorktreePreview { conv_id, cwd } => {
            let preview = client.get_worktree_preview(conv_id, cwd.as_deref()).await?;
            emit_srv(ServerEvent::WorktreePreviewLoaded {
                conversation_id: conv_id,
                preview,
            });
        }
        BackendCommand::LoadEarlierContext { id, before, from } => {
            let rows = from.unwrap_or(60).clamp(1, 500) as u32;
            match client.load_context(id, before, rows).await {
                Ok(entries) => {
                    emit(BackendEvent::ContextPageLoaded {
                        conv_id: id,
                        entries,
                    });
                }
                Err(err) => {
                    warn!("LoadEarlierContext failed for {id}: {err}");
                    emit(BackendEvent::ContextPageFailed { conv_id: id });
                }
            }
        }
        BackendCommand::LoadEarlierHistory {
            id,
            before,
            around,
            until,
        } => {
            let page = client.load_history(id, before, around, until).await?;
            emit_srv(ServerEvent::HistoryLoaded {
                conversation_id: id,
                page,
            });
        }
        BackendCommand::LoadFullEntry { id, entry_id } => {
            let entry = client.load_full_entry(id, entry_id).await?;
            emit(BackendEvent::FullEntryLoaded { conv_id: id, entry });
        }
        BackendCommand::ExportMarkdown { id } => {
            let markdown = client.export_markdown(id).await?;
            emit(BackendEvent::ExportedMarkdown {
                conv_id: id,
                markdown,
            });
        }
        BackendCommand::MarkSeen { items } => {
            if !items.is_empty() {
                client.mark_seen(&items).await?;
            }
        }
        BackendCommand::SubmitWithAttachments {
            id,
            text,
            mode,
            attachments,
        } => {
            let req_id = PocketClient::new_request_id();
            client
                .submit(id, &text, &req_id, Some(mode.as_api_str()), &attachments)
                .await?;
        }

        // --- Uploads & Off-Thread Image Fetching ---
        BackendCommand::UploadAttachment {
            conv_id,
            local_id,
            path,
        } => {
            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment")
                .to_string();
            let mime = infer_mime_from_path(&path);
            match tokio::fs::read(&path).await {
                Ok(bytes) => {
                    let preview_bytes = if mime.starts_with("image/")
                        && bytes.len() <= MAX_UPLOAD_PREVIEW_BYTES
                    {
                        Some(bytes.clone())
                    } else {
                        None
                    };
                    let res = client
                        .upload_attachment(conv_id, &filename, mime, bytes)
                        .await
                        .map_err(|e| e.to_string());
                    emit(BackendEvent::AttachmentUploaded {
                        conv_id,
                        local_id,
                        result: res,
                        preview_bytes,
                    });
                }
                Err(e) => {
                    emit(BackendEvent::AttachmentUploaded {
                        conv_id,
                        local_id,
                        result: Err(format!("Failed to read {}: {e}", path.display())),
                        preview_bytes: None,
                    });
                }
            }
        }
        BackendCommand::FetchEntryImage {
            conv_id,
            entry_id,
            index,
        } => {
            let key = format!("entry:{conv_id}:{entry_id}:{index}");
            match client.fetch_entry_image(conv_id, entry_id, index).await {
                Ok(bytes) => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                Err(err) => {
                    warn!("FetchEntryImage failed for {key}: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::FetchFileImage { conv_id, path } => {
            let key = format!("file:{conv_id}:{path}");
            match client.fetch_session_file_bytes(conv_id, &path).await {
                Ok(bytes) => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                Err(err) => {
                    warn!("FetchFileImage failed for {key}: {err}");
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }

        // --- Live Browser Input (Start/Stop handled in main worker loop) ---
        BackendCommand::StartBrowserFrames { .. } | BackendCommand::StopBrowserFrames => {}
        BackendCommand::SendBrowserInput { conv_id, events } => {
            client.send_browser_input(conv_id, &events).await?;
        }

        // --- People & Invites ---
        BackendCommand::CreateInvite {
            role,
            session,
            minutes,
        } => {
            let invite = client
                .create_invite(role.as_deref(), session, minutes)
                .await?;
            emit_srv(ServerEvent::InviteCreated(invite));
        }
        BackendCommand::CancelInvite { code } => {
            client.cancel_invite(&code).await?;
        }
        BackendCommand::ListUsers => {
            let users = client.list_users().await?;
            emit_srv(ServerEvent::Users(users));
        }
        BackendCommand::UpdateUser { user_id, patch } => {
            let users = client.update_user(&user_id, patch).await?;
            emit_srv(ServerEvent::Users(users));
        }
        BackendCommand::RemoveUser { user_id } => {
            client.remove_user(&user_id).await?;
            let users = client.list_users().await?;
            emit_srv(ServerEvent::Users(users));
        }

        // --- Artifacts, Shares, Folders, Omarchy Theme ---
        BackendCommand::LoadArtifactContent {
            conv_id,
            artifact_id,
            version,
        } => {
            let key = format!("{conv_id}:{artifact_id}:{version}");
            match client
                .get_artifact_content(conv_id, &artifact_id, &version)
                .await
            {
                Ok(content) => {
                    emit(BackendEvent::ArtifactContentLoaded { key, content });
                }
                Err(err) => {
                    warn!("LoadArtifactContent failed for {key}: {err}");
                    emit(BackendEvent::ArtifactContentFailed { key });
                }
            }
        }
        BackendCommand::LoadShares { conv_id } => {
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        BackendCommand::CreateShare {
            conv_id,
            artifact_id,
            version,
            hours,
        } => {
            let _ = client
                .create_share(conv_id, &artifact_id, version, hours)
                .await?;
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        BackendCommand::RevokeShare { conv_id, token } => {
            client.revoke_share(conv_id, &token).await?;
            let shares = client.get_shares(conv_id).await?;
            emit_srv(ServerEvent::SharesLoaded {
                conversation_id: conv_id,
                shares,
            });
        }
        BackendCommand::SetFolderFavorite { path, starred } => {
            client.set_folder_favorite(&path, starred).await?;
        }
        BackendCommand::CreateFolder { path } => {
            client.create_folder(&path).await?;
            let parent = Path::new(&path)
                .parent()
                .and_then(|p| p.to_str())
                .filter(|s| !s.is_empty());
            if let Ok(fs) = client.browse_fs(parent, false).await {
                emit_srv(ServerEvent::FsLoaded(fs));
            }
        }
        BackendCommand::LoadDesktopTheme => {
            let resp = client.get_desktop_theme().await?;
            emit_srv(ServerEvent::DesktopThemeLoaded(resp.theme));
        }
        BackendCommand::SetDesktopThemePolling { .. } => {}

        // --- Built-in Extensions ---
        BackendCommand::LoadSessionTags => {
            let resp = client.get_session_tags().await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::UpdateSessionTags { ids, add, remove } => {
            let resp = client.update_session_tags(&ids, &add, &remove).await?;
            emit_srv(ServerEvent::SessionTagsLoaded(parse_session_tags_map(
                resp.tags,
            )));
        }
        BackendCommand::LoadAgyRuns { conv_id } => match client.get_agy_runs(conv_id).await {
            Ok(resp) => {
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: resp.eligible,
                    runs: resp.runs,
                    error: None,
                });
            }
            Err(pp_protocol::ProtocolError::Api { status: 404, .. }) => {
                // PiP boards and subagents are not ordinary sessions: mark ineligible quietly.
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: false,
                    runs: Vec::new(),
                    error: None,
                });
            }
            Err(err) => {
                warn!("LoadAgyRuns failed for {conv_id}: {err}");
                emit(BackendEvent::AgyRunsStatus {
                    conv_id,
                    eligible: true,
                    runs: Vec::new(),
                    error: Some(user_facing_error(&err)),
                });
            }
        },
        BackendCommand::LoadAgySteps {
            conv_id,
            run_id,
            since,
            r#gen,
            tail,
        } => {
            let steps = client
                .get_agy_steps(conv_id, &run_id, since, &r#gen, tail)
                .await?;
            emit(BackendEvent::AgyStepsLoaded {
                conv_id,
                run_id,
                steps,
            });
        }
        BackendCommand::StartAgyPolling { .. }
        | BackendCommand::StopAgyPolling
        | BackendCommand::SwitchAccessMode { .. } => {}
        BackendCommand::LoadAgyDiff {
            conv_id,
            run_id,
            path,
        } => {
            let diff = client.get_agy_diff(conv_id, &run_id, &path).await?;
            emit(BackendEvent::AgyDiffLoaded {
                conv_id,
                run_id,
                path,
                diff,
            });
        }
        BackendCommand::LoadAgyRawOutput { conv_id, run_id } => {
            let resp = client
                .get_background_output(conv_id, &run_id, None, Some(20_000))
                .await?;
            emit(BackendEvent::AgyRawOutputLoaded {
                conv_id,
                run_id,
                output: resp.text,
            });
        }
        BackendCommand::StopAgyRun { conv_id, run_id } => {
            let _ = client.stop_agy_run(conv_id, &run_id).await?;
            if let Ok(resp) = client.get_agy_runs(conv_id).await {
                emit_srv(ServerEvent::AgyRunsLoaded {
                    conversation_id: conv_id,
                    runs: resp.runs,
                });
            }
        }
        BackendCommand::SteerAgyRun {
            conv_id,
            run_id,
            message,
        } => {
            client.steer_agy_run(conv_id, &run_id, &message).await?;
        }
        BackendCommand::LoadAskSomeone { conv_id } => {
            match client.get_ask_someone_questions(conv_id).await {
                Ok(resp) => {
                    emit_srv(ServerEvent::AskSomeoneLoaded {
                        conversation_id: conv_id,
                        questions: resp.questions,
                    });
                }
                Err(err) => {
                    warn!("LoadAskSomeone failed for {conv_id}: {err}");
                    emit(BackendEvent::AskSomeoneFailed {
                        conv_id,
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::CreateAskSomeoneLink {
            conv_id,
            qid,
            hours,
        } => {
            let _ = client.create_ask_someone_link(conv_id, &qid, hours).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeoneLink { conv_id, qid } => {
            client.delete_ask_someone_link(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::DeleteAskSomeone { conv_id, qid } => {
            client.delete_ask_someone_question(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::MarkAskSomeoneUsed { conv_id, qid } => {
            client.mark_ask_someone_used(conv_id, &qid).await?;
            if let Ok(resp) = client.get_ask_someone_questions(conv_id).await {
                emit_srv(ServerEvent::AskSomeoneLoaded {
                    conversation_id: conv_id,
                    questions: resp.questions,
                });
            }
        }
        BackendCommand::LoadUpdatesStatus => {
            let status = client.get_updates_status().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::CheckUpdates => {
            let status = client.check_updates().await?;
            emit_srv(ServerEvent::UpdatesStatusLoaded(status));
        }
        BackendCommand::ApplyUpdates { confirm_warning } => {
            let _ = client.apply_updates(confirm_warning).await?;
            if let Ok(status) = client.get_updates_status().await {
                emit_srv(ServerEvent::UpdatesStatusLoaded(status));
            }
            emit_srv(ServerEvent::Notice(pp_protocol::types::NoticeEvent {
                level: "info".into(),
                message: "Update started.".into(),
            }));
        }
        BackendCommand::CleanupPlan {
            ids,
            older_than_days,
        } => {
            let plan = client
                .cleanup_plan(ids.as_deref(), older_than_days)
                .await?;
            emit(BackendEvent::CleanupPlanLoaded(plan));
        }
        BackendCommand::CleanupWorktrees { ids } => {
            let _ = client.cleanup_worktrees(&ids).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupRemove { ids } => {
            let _ = client.cleanup_remove(&ids, true).await?;
            if let Ok(job) = client.cleanup_job().await {
                emit(BackendEvent::CleanupJobLoaded(job));
            }
        }
        BackendCommand::CleanupJob => {
            let job = client.cleanup_job().await?;
            emit(BackendEvent::CleanupJobLoaded(job));
        }

        // --- Design Studio Extension ---
        BackendCommand::LoadDesignArtifacts { conv_id } => {
            match client.get_design_artifacts(conv_id).await {
                Ok(artifacts) => {
                    emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
                }
                Err(err) => {
                    emit(BackendEvent::DesignArtifactsFailed {
                        conv_id,
                        error: err.to_string(),
                    });
                }
            }
        }
        BackendCommand::LoadDesignDetail {
            conv_id,
            artifact_id,
        } => match client.get_design_detail(conv_id, &artifact_id).await {
            Ok(detail) => {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
            Err(err) => {
                warn!("LoadDesignDetail failed for {conv_id}/{artifact_id}: {err}");
                emit(BackendEvent::DesignDetailFailed {
                    conv_id,
                    artifact_id,
                    error: user_facing_error(&err),
                });
            }
        },
        BackendCommand::RenderDesignPreview {
            conv_id,
            artifact_id,
            version,
            viewport,
        } => {
            let exported = client
                .export_design(conv_id, &artifact_id, version, "png", Some(&viewport))
                .await;
            match exported {
                Ok(res) => {
                    match client.download_session_file(conv_id, &res.relative).await {
                        Ok(bytes) => {
                            let ver = version.unwrap_or(0);
                            let key = format!("design:{conv_id}:{artifact_id}:{ver}:{viewport}");
                            emit(BackendEvent::DesignPreviewReady {
                                conv_id,
                                artifact_id,
                                version: ver,
                                viewport,
                                key,
                                bytes,
                            });
                        }
                        Err(err) => {
                            emit(BackendEvent::DesignPreviewFailed {
                                conv_id,
                                artifact_id,
                                viewport,
                                error: err.to_string(),
                            });
                        }
                    }
                }
                Err(err) => {
                    emit(BackendEvent::DesignPreviewFailed {
                        conv_id,
                        artifact_id,
                        viewport,
                        error: err.to_string(),
                    });
                }
            }
        }
        BackendCommand::ExportDesign {
            conv_id,
            artifact_id,
            version,
            format,
            viewport,
        } => {
            let export = client
                .export_design(
                    conv_id,
                    &artifact_id,
                    version,
                    &format,
                    viewport.as_deref(),
                )
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: format!("Exported {} to {}", export.name, export.path),
            }));
            emit(BackendEvent::DesignExported {
                conv_id,
                artifact_id,
                export,
            });
        }
        BackendCommand::RestoreDesignVersion {
            conv_id,
            artifact_id,
            version,
        } => {
            let new_version = client
                .restore_design_version(conv_id, &artifact_id, version)
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: format!("Restored v{version} as new version v{new_version}"),
            }));
            emit(BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id: artifact_id.clone(),
                new_version,
            });
            if let Ok(artifacts) = client.get_design_artifacts(conv_id).await {
                emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
            }
        }
        BackendCommand::AddDesignComment {
            conv_id,
            artifact_id,
            version,
            text,
            selector,
        } => {
            let _ = client
                .add_design_comment(
                    conv_id,
                    &artifact_id,
                    version,
                    &text,
                    selector.as_deref(),
                )
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::ToggleDesignComment {
            conv_id,
            artifact_id,
            comment_id,
            resolved,
        } => {
            let _ = client
                .resolve_design_comment(conv_id, &artifact_id, &comment_id, resolved)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::DeleteDesignComment {
            conv_id,
            artifact_id,
            comment_id,
        } => {
            client
                .delete_design_comment(conv_id, &artifact_id, &comment_id)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::AcceptDesignFinding {
            conv_id,
            artifact_id,
            finding_id,
            rule,
            message,
        } => {
            client
                .accept_design_finding(conv_id, &artifact_id, &finding_id, &rule, &message)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::UnacceptDesignFinding {
            conv_id,
            artifact_id,
            finding_id,
        } => {
            client
                .unaccept_design_finding(conv_id, &artifact_id, &finding_id)
                .await?;
            if let Ok(detail) = client.get_design_detail(conv_id, &artifact_id).await {
                emit(BackendEvent::DesignDetailLoaded {
                    conv_id,
                    artifact_id,
                    detail,
                });
            }
        }
        BackendCommand::LoadDesignSystem { conv_id } => {
            match client.get_design_system(conv_id).await {
                Ok(response) => {
                    emit(BackendEvent::DesignSystemLoaded { conv_id, response });
                }
                Err(err) => {
                    emit(BackendEvent::DesignSystemFailed {
                        conv_id,
                        error: err.to_string(),
                    });
                }
            }
        }
        BackendCommand::RunDesignCheck {
            conv_id,
            artifact_id,
            version,
            viewport,
            color_scheme,
        } => {
            match client
                .check_design(
                    conv_id,
                    &artifact_id,
                    version,
                    Some(&viewport),
                    color_scheme.as_deref(),
                )
                .await
            {
                Ok(response) => {
                    emit(BackendEvent::DesignCheckLoaded {
                        conv_id,
                        artifact_id,
                        response,
                    });
                }
                Err(err) => {
                    emit(BackendEvent::DesignCheckFailed {
                        conv_id,
                        artifact_id,
                        error: err.to_string(),
                    });
                }
            }
        }
        BackendCommand::FixDesignExact {
            conv_id,
            artifact_id,
            version,
            viewport,
            color_scheme,
        } => {
            let made = client
                .fix_design(
                    conv_id,
                    &artifact_id,
                    version,
                    Some(&viewport),
                    color_scheme.as_deref(),
                )
                .await?;
            emit_srv(ServerEvent::Notice(NoticeEvent {
                level: "info".into(),
                message: format!(
                    "Fixed {} exact match{} → v{}",
                    made.fixed,
                    if made.fixed == 1 { "" } else { "es" },
                    made.version
                ),
            }));
            emit(BackendEvent::DesignVersionRestored {
                conv_id,
                artifact_id: artifact_id.clone(),
                new_version: made.version,
            });
            if let Ok(artifacts) = client.get_design_artifacts(conv_id).await {
                emit(BackendEvent::DesignArtifactsLoaded { conv_id, artifacts });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_404_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback mock server");
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let body = if first_line.contains("/ask-someone/") {
                        r#"{"error":"No such source conversation."}"#
                    } else if first_line.contains("/antigravity/") {
                        r#"{"error":"Session not found."}"#
                    } else if first_line.contains("/browser") {
                        r#"{"error":"The browser is off."}"#
                    } else if first_line.contains("/image/") {
                        r#"{"error":"No such image"}"#
                    } else {
                        r#"{"error":"Not found"}"#
                    };
                    let resp = format!(
                        "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn passive_commands_never_emit_action_error_while_user_actions_do() {
        let (base_url, server_task) = spawn_mock_404_server().await;
        let client = PocketClient::new(&base_url, "test-token").expect("client");

        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| {
                events.lock().unwrap().push(ev);
            })
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };

        let sub_seq = Arc::new(AtomicU64::new(0));
        let bg_map = Arc::new(Mutex::new(HashMap::new()));

        let passive_cmds = vec![
            BackendCommand::LoadAskSomeone { conv_id: 77 },
            BackendCommand::LoadAgyRuns { conv_id: 77 },
            BackendCommand::LoadAgySteps {
                conv_id: 77,
                run_id: "0001".into(),
                since: 0,
                r#gen: String::new(),
                tail: 50,
            },
            BackendCommand::LoadUpdatesStatus,
            BackendCommand::LoadDesignDetail {
                conv_id: 77,
                artifact_id: "hero".into(),
            },
            BackendCommand::FetchEntryImage {
                conv_id: 77,
                entry_id: 1,
                index: 0,
            },
            BackendCommand::FetchFileImage {
                conv_id: 77,
                path: "screen.png".into(),
            },
            BackendCommand::LoadEarlierContext {
                id: 77,
                before: 5,
                from: Some(20),
            },
            BackendCommand::LoadArtifactContent {
                conv_id: 77,
                artifact_id: "a1".into(),
                version: "1".into(),
            },
            BackendCommand::MarkSeen {
                items: vec![(77, 1000)],
            },
            BackendCommand::LoadDesktopTheme,
            BackendCommand::App(AppAction::LoadBrowser(77)),
            BackendCommand::App(AppAction::LoadFiles(77)),
            BackendCommand::App(AppAction::LoadChanges(77)),
            BackendCommand::App(AppAction::LoadPrompts(77)),
        ];

        for cmd in passive_cmds {
            assert!(cmd.is_passive(), "expected passive: {cmd:?}");
            execute_command(
                client.clone(),
                Some("conn-1".into()),
                "tab-1".into(),
                1,
                sub_seq.clone(),
                bg_map.clone(),
                cmd,
                &emit,
                &emit_srv,
            )
            .await;
        }

        let captured = events.lock().unwrap().clone();
        assert!(
            !captured
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "passive commands must never emit ActionError, got: {captured:?}"
        );
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::AskSomeoneFailed { conv_id: 77, error }
                if error == "No such source conversation."
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::AgyRunsStatus {
                conv_id: 77,
                eligible: false,
                runs,
                error: None,
            } if runs.is_empty()
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::BrowserLoadFailed { conv_id: 77, error }
                if error == "The browser is off."
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::ImageFetchFailed { key } if key == "entry:77:1:0"
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::ImageFetchFailed { key } if key == "file:77:screen.png"
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::DesignDetailFailed { conv_id: 77, artifact_id, .. }
                if artifact_id == "hero"
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::ContextPageFailed { conv_id: 77 }
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            BackendEvent::ArtifactContentFailed { key } if key == "77:a1:1"
        )));

        // Contrast: a user-initiated command failing with 404 MUST emit ActionError.
        events.lock().unwrap().clear();
        let user_cmd = BackendCommand::App(AppAction::Abort(77));
        assert!(!user_cmd.is_passive());
        execute_command(
            client,
            Some("conn-1".into()),
            "tab-1".into(),
            1,
            sub_seq,
            bg_map,
            user_cmd,
            &emit,
            &emit_srv,
        )
        .await;
        let user_events = events.lock().unwrap().clone();
        assert!(
            user_events
                .iter()
                .any(|e| matches!(e, BackendEvent::Server(ServerEvent::ActionError(_)))),
            "user-initiated command failure must emit ActionError, got: {user_events:?}"
        );

        server_task.abort();
    }
}
