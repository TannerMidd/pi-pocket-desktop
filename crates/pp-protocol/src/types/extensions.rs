use super::*;

/// The server's Codex CLI sign-in, not a Pi provider or a Pi usage window.
#[derive(Debug, Clone)]
pub struct CodexUsage {
    pub at: u64,
    pub limits: Vec<CodexLimit>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexLimit {
    pub label: String,
    /// Used, not remaining.
    pub percent: f64,
    pub resets_at: Option<String>,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionCommandInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub args: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionUiModuleInfo {
    pub module: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandReceipt {
    #[serde(default)]
    pub task_id: u64,
    #[serde(default)]
    pub status: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub clipped: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInstalledInfo {
    pub name: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub read_only_tools: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub sections: Vec<String>,
    #[serde(default)]
    pub wraps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionWebInfo {
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub access: Option<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub public_page: bool,
    #[serde(default)]
    pub service: bool,
    #[serde(default)]
    pub settings: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionModuleRow {
    pub file: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub pip: Option<bool>,
    #[serde(default)]
    pub extensions: Vec<ExtensionInstalledInfo>,
    #[serde(default)]
    pub web: Option<ExtensionWebInfo>,
    #[serde(default)]
    pub error: Option<String>,
}

impl ExtensionModuleRow {
    pub fn slug(&self) -> &str {
        self.file.strip_suffix(".ts").unwrap_or(&self.file)
    }

    pub fn has_settings(&self) -> bool {
        self.web.as_ref().is_some_and(|w| w.settings)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionsResponse {
    #[serde(default)]
    pub modules: Vec<ExtensionModuleRow>,
    #[serde(default)]
    pub guard: GuardStatus,
    #[serde(default)]
    pub drop_ins: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionSettingChoice {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionSettingField {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub secret: Option<bool>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub choices: Option<Vec<ExtensionSettingChoice>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionSettingsSchema {
    #[serde(default)]
    pub fields: Vec<ExtensionSettingField>,
    #[serde(default)]
    pub values: HashMap<String, Value>,
    #[serde(default)]
    pub set: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryEntry {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub pin: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub installed: Option<Value>,
    #[serde(default)]
    pub declares: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryInstalledItem {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub update: Option<Value>,
    #[serde(default)]
    pub revoked: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryIndexResponse {
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub entries: Vec<GalleryEntry>,
    #[serde(default)]
    pub installed: Vec<GalleryInstalledItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryUpdatePreview {
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub diff: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub to: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtSseEvent {
    pub module: String,
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceView {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub call_id: String,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub pv: u64,
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub components: HashMap<String, Value>,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub computed: Option<serde_json::Map<String, Value>>,
    #[serde(default)]
    pub waiting: bool,
    #[serde(default, rename = "final", alias = "finalNote")]
    pub final_note: Option<Value>,
    #[serde(default)]
    pub fallbacks: HashMap<String, String>,
    #[serde(default)]
    pub can: HashMap<String, bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceActResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub delivered: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionTagsResponse {
    #[serde(default)]
    pub tags: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyRunSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub started_at: u64,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub result_status: Option<String>,
    #[serde(default)]
    pub finished_reason: Option<String>,
    #[serde(default)]
    pub has_report: bool,
    #[serde(default)]
    pub active_step: Option<Value>,
    #[serde(default)]
    pub tool_count: u32,
    #[serde(default)]
    pub last_tool: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub turns: Option<u32>,
    #[serde(default)]
    pub can_steer: bool,
    #[serde(default)]
    pub steer_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyRunsResponse {
    #[serde(default)]
    pub eligible: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub runs: Vec<AgyRunSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyStepsResponse {
    #[serde(default, rename = "gen")]
    pub r#gen: String,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub gone: u64,
    #[serde(default)]
    pub earlier: Option<Value>,
    #[serde(default)]
    pub brief: Option<String>,
    #[serde(default)]
    pub steps: Vec<Value>,
    #[serde(default)]
    pub meta: Value,
    #[serde(default)]
    pub steer: Value,
    #[serde(default)]
    pub steers: Vec<Value>,
    #[serde(default)]
    pub run: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AskSomeoneQuestion {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub conversation: ConversationId,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub link: Option<Value>,
    #[serde(default)]
    pub answer: Option<Value>,
    #[serde(default)]
    pub used: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AskSomeoneListResponse {
    #[serde(default)]
    pub questions: Vec<AskSomeoneQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesStatus {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub install_kind: String,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub repository: String,
    #[serde(default)]
    pub beta: bool,
    #[serde(default)]
    pub latest: Option<Value>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub checked_at: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub cautions: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_u32_or_bool")]
    pub busy: u32,
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub last: Option<Value>,
    #[serde(default)]
    pub supervised: bool,
    #[serde(default)]
    pub rollback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPlanResponse {
    #[serde(default)]
    pub sessions: Vec<Value>,
    #[serde(default)]
    pub storage: Value,
    #[serde(default)]
    pub job: Option<Value>,
    #[serde(default)]
    pub auto_cleanup: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanupJobResponse {
    #[serde(default)]
    pub job: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeFolderEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
    /// `session`, `incomplete-removal`, `pending-creation`, `orphan`, or `ambiguous`.
    #[serde(default)]
    pub kind: String,
    /// Who owns the folder: an object with `status` and fields that depend on it.
    #[serde(default)]
    pub ownership: Value,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_activity_at: Option<u64>,
    #[serde(default)]
    pub last_activity_source: String,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub bytes_truncated: bool,
    #[serde(default)]
    pub git_state: String,
    #[serde(default)]
    pub eligible_for_removal: bool,
    #[serde(default)]
    pub protected_reason: Option<String>,
    #[serde(default)]
    pub git_registered: Option<bool>,
    #[serde(default)]
    pub git_locked: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StaleGitWorktreeEntry {
    #[serde(default)]
    pub repo_path: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub branch: Option<String>,
    /// `prunable`, `unowned`, or `locked-unowned`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub detail: String,
    /// `"unknown"` or an object with `sessionId`.
    #[serde(default)]
    pub ownership: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RetainedBranchEntry {
    #[serde(default)]
    pub repo_path: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_commit_at: Option<u64>,
    #[serde(default)]
    pub checked_out_in: Option<String>,
    /// `active-worktree`, `retained`, or `unknown`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub ownership: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InspectedRepoSummary {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub common_dir: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInventoryLimits {
    #[serde(default)]
    pub max_entries: u64,
    #[serde(default)]
    pub max_repos: u64,
    #[serde(default)]
    pub max_branches_per_repo: u64,
    #[serde(default)]
    pub max_files_per_entry: u64,
    #[serde(default)]
    pub max_total_files: u64,
    #[serde(default)]
    pub max_scan_ms: u64,
    #[serde(default)]
    pub truncated_entries: bool,
    #[serde(default)]
    pub truncated_repos: bool,
    #[serde(default)]
    pub truncated_branches: bool,
    #[serde(default)]
    pub truncated_sizes: bool,
    #[serde(default)]
    pub timed_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInventorySummary {
    #[serde(default)]
    pub folder_count: u64,
    #[serde(default)]
    pub eligible_count: u64,
    #[serde(default)]
    pub eligible_bytes: u64,
    #[serde(default)]
    pub eligible_bytes_truncated: bool,
    #[serde(default)]
    pub protected_count: u64,
    #[serde(default)]
    pub orphan_count: u64,
    #[serde(default)]
    pub ambiguous_count: u64,
    #[serde(default)]
    pub total_disk_bytes: u64,
    #[serde(default)]
    pub total_disk_bytes_truncated: bool,
    #[serde(default)]
    pub stale_registration_count: u64,
    #[serde(default)]
    pub leftover_branch_count: u64,
    #[serde(default)]
    pub live_branch_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInventory {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub scanned_at: u64,
    #[serde(default)]
    pub root_path: String,
    #[serde(default)]
    pub root_error: Option<String>,
    #[serde(default)]
    pub roots: Vec<Value>,
    #[serde(default)]
    pub folders: Vec<WorktreeFolderEntry>,
    #[serde(default)]
    pub stale_registrations: Vec<StaleGitWorktreeEntry>,
    #[serde(default)]
    pub branches: Vec<RetainedBranchEntry>,
    #[serde(default)]
    pub repos: Vec<InspectedRepoSummary>,
    #[serde(default)]
    pub summary: WorktreeInventorySummary,
    #[serde(default)]
    pub limits: WorktreeInventoryLimits,
    #[serde(default)]
    pub errors: Vec<String>,
}

/// `POST /api/x/session-cleanup/worktree-inventory`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInventoryResponse {
    #[serde(default)]
    pub inventory: WorktreeInventory,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub idle_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupStatus {
    #[serde(default)]
    pub config: AutoCleanupConfig,
    #[serde(default)]
    pub running: bool,
    /// The last sweep's outcome (`removed`, `skipped`, `bytesFreed`, …), or `None`.
    #[serde(default)]
    pub last_outcome: Option<Value>,
    #[serde(default)]
    pub min_idle_days: u32,
    #[serde(default)]
    pub max_idle_days: u32,
    #[serde(default)]
    pub max_removals_per_sweep: u32,
    #[serde(default)]
    pub max_evaluations_per_run: u32,
}

/// `GET /api/x/session-cleanup/auto-cleanup` and `POST …/auto-cleanup-config`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupStatusResponse {
    #[serde(default)]
    pub auto_cleanup: AutoCleanupStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupPreviewItem {
    #[serde(default)]
    pub session_id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub path: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub updated_at: u64,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub bytes_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupSkippedItem {
    #[serde(default)]
    pub session_id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupPreview {
    #[serde(default)]
    pub idle_days: u32,
    #[serde(default)]
    pub eligible: Vec<AutoCleanupPreviewItem>,
    #[serde(default)]
    pub skipped: Vec<AutoCleanupSkippedItem>,
    #[serde(default)]
    pub skipped_total: u64,
    #[serde(default)]
    pub estimated_bytes: u64,
    #[serde(default)]
    pub bytes_truncated: bool,
    #[serde(default)]
    pub max_removals_per_sweep: u32,
    #[serde(default)]
    pub evaluated_count: u64,
    #[serde(default)]
    pub total_candidates: u64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub timed_out: bool,
}

/// `POST /api/x/session-cleanup/auto-cleanup-preview`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupPreviewResponse {
    #[serde(default)]
    pub preview: AutoCleanupPreview,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledPurge {
    #[serde(default)]
    pub sessions: u64,
    #[serde(default)]
    pub compact: bool,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub requested_at: u64,
}

/// `POST /api/x/session-cleanup/schedule-purge`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SchedulePurgeResponse {
    #[serde(default)]
    pub scheduled: ScheduledPurge,
}

/// `POST /api/x/session-cleanup/cancel-purge`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CancelPurgeResponse {
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyModel {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub orchestrator: bool,
    #[serde(default)]
    pub baked_effort: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyAgent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub description: String,
}

/// `GET /api/x/antigravity/models`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyModelsResponse {
    #[serde(default)]
    pub models: Vec<AgyModel>,
    #[serde(default)]
    pub binary: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub fetched_at: u64,
    #[serde(default)]
    pub background_enabled: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// `GET /api/x/antigravity/agents`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgyAgentsResponse {
    #[serde(default)]
    pub agents: Vec<AgyAgent>,
    #[serde(default)]
    pub binary: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub fetched_at: u64,
    #[serde(default)]
    pub background_enabled: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// The status of a local model (Hush, Pippen voice): `state` is `unavailable`, `installing`, `ready`, `failed`, or
/// `missing`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelStatus {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub size_mb: u32,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub latest_version: String,
    #[serde(default)]
    pub update_available: bool,
    #[serde(default)]
    pub update_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HushTier {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub size_mb: u32,
    #[serde(default)]
    pub ram_mb: u32,
    #[serde(default)]
    pub installed: bool,
}

/// `GET /api/x/hush/status` (and the answer of `POST`/`DELETE setup`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HushStatus {
    #[serde(flatten)]
    pub model: LocalModelStatus,
    #[serde(default)]
    pub tier: String,
    #[serde(default)]
    pub tiers: Vec<HushTier>,
}

/// `POST /api/x/hush/listen`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HushListenResponse {
    #[serde(default)]
    pub stream: String,
    #[serde(default, rename = "final")]
    pub final_text: Vec<String>,
    #[serde(default)]
    pub partial: String,
}

/// `POST /api/x/pippen-voice/prepare`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PippenPrepareResponse {
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub sample_rate: u32,
}

/// The audio of `POST /api/x/pippen-voice/speak`: raw PCM, as the response headers describe it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PippenSpeech {
    /// From `x-sample-rate`.
    pub sample_rate: Option<u32>,
    /// From `x-channels`.
    pub channels: Option<u32>,
    /// From `x-sample-format`, such as `pcm-s16le`.
    pub sample_format: Option<String>,
    pub pcm: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierSourceTotals {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub answered: u64,
    #[serde(default)]
    pub failed: u64,
    #[serde(default)]
    pub timed_out: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierActivityEvent {
    #[serde(default)]
    pub source: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub elapsed_ms: u64,
    /// `answered`, `failed`, or `timed-out`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub verdicts: Vec<String>,
}

/// `GET /api/x/classifier-hub/activity`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierActivity {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub started_at: u64,
    #[serde(default)]
    pub totals: Vec<ClassifierSourceTotals>,
    #[serde(default)]
    pub recent: Vec<ClassifierActivityEvent>,
    #[serde(default)]
    pub classifier_model: Option<String>,
}

/// An extension installed from the gallery, as `GET /api/x/gallery/installed` lists it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryInstalledExtension {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub index: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub installed_at: u64,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub update: Option<Value>,
    #[serde(default)]
    pub revoked: Option<String>,
    #[serde(default)]
    pub listed: bool,
    #[serde(default)]
    pub unlisted: Option<String>,
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub declares: Value,
}

/// `GET /api/x/gallery/installed`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryInstalledResponse {
    #[serde(default)]
    pub items: Vec<GalleryInstalledExtension>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GallerySourceFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub missing: bool,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

/// `GET /api/x/gallery/source/:name`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GallerySource {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    /// `installed` or `index`.
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub files: Vec<GallerySourceFile>,
}

/// `GET /api/x/gallery/review/:name`: a folder and a prompt for a review session.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryReview {
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub prompt: String,
}

/// `GET /api/x/gallery/share/:file` and `GET /api/x/gallery/share-theme/:id`: a draft index entry.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GalleryShareDraft {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub entry: Value,
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub declares_known: bool,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub contributing_url: Option<String>,
    #[serde(default)]
    pub new_entry_page: Option<String>,
}

/// `GET`/`POST /api/x/gallery/settings`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GallerySettings {
    #[serde(default)]
    pub index: String,
    #[serde(default)]
    pub default: String,
}

/// `POST /api/x/updates/apply`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesApplyResponse {
    #[serde(default)]
    pub restarting: bool,
    #[serde(default)]
    pub version: String,
}
