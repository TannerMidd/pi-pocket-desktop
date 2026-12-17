use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinCheckLine {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinImage {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub git: bool,
}

/// The host check: whether this machine can run Gondolin VMs.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinHostCheck {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub lines: Vec<GondolinCheckLine>,
    /// `krun` or `qemu`.
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub images: Vec<GondolinImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinSettings {
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub network_mode: String,
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub memory_mb: u32,
    #[serde(default)]
    pub cpus: u32,
    #[serde(default)]
    pub disk_mb: u32,
    #[serde(default)]
    pub idle_minutes: u32,
}

/// Where a sandbox's `/workspace` came from. `kind` is `empty`, `git`, or `repo`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinSandboxSource {
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_uncommitted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinSandbox {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default)]
    pub source: GondolinSandboxSource,
    #[serde(default)]
    pub network_mode: String,
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    /// `stopped`, `starting`, or `running`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub has_snapshot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinConversationRef {
    #[serde(default)]
    pub id: ConversationId,
    #[serde(default)]
    pub archived: bool,
}

/// The state of the host setup (`POST setup` answers it too).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinSetupState {
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// `GET /api/x/gondolin/status`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinStatus {
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub check: GondolinHostCheck,
    #[serde(default)]
    pub settings: GondolinSettings,
    #[serde(default)]
    pub sandboxes: Vec<GondolinSandbox>,
    /// Sandbox id by conversation id (the keys are numbers as text).
    #[serde(default)]
    pub sandbox_by_conversation: HashMap<String, String>,
    #[serde(default)]
    pub conversation_by_sandbox: HashMap<String, GondolinConversationRef>,
    /// Local folder by conversation id (the keys are numbers as text).
    #[serde(default)]
    pub cwd_by_conversation: HashMap<String, String>,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub setup: GondolinSetupState,
}

/// `GET /api/x/gondolin/sandboxes`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinSandboxesResponse {
    #[serde(default)]
    pub sandboxes: Vec<GondolinSandbox>,
}

/// The body of `POST /api/x/gondolin/sandboxes`. `source` is `empty`, `repo` (with `source_path`), or `git`
/// (with `repo_url`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinCreateSandbox {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_uncommitted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
    /// `off`, `allowlist`, or `open`; the server's setting when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_hosts: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinCreateSandboxResponse {
    #[serde(default)]
    pub sandbox: Option<GondolinSandbox>,
    #[serde(default)]
    pub conversation_id: ConversationId,
}

/// The answer of `stop`, `reset`, and `DELETE` of a sandbox.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinOkResponse {
    #[serde(default)]
    pub ok: bool,
    /// Only for `DELETE`: the sessions that the server archived with the sandbox.
    #[serde(default)]
    pub archived_sessions: Vec<ConversationId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinPatchFile {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub old_path: Option<String>,
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub removed: u64,
    /// `added`, `modified`, `deleted`, or `renamed`.
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinRiskyFile {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub reason: String,
}

/// `GET /api/x/gondolin/sandboxes/:id/diff`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinDiff {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub patch: String,
    /// SHA-256 of `patch`: `apply` needs it.
    #[serde(default)]
    pub patch_hash: String,
    #[serde(default)]
    pub files: Vec<GondolinPatchFile>,
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub risky_files: Vec<GondolinRiskyFile>,
    #[serde(default)]
    pub total_added: u64,
    #[serde(default)]
    pub total_removed: u64,
    #[serde(default)]
    pub source_repo: Option<String>,
}

/// The body of `POST /api/x/gondolin/sandboxes/:id/apply`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinApplyRequest {
    /// The local repository; the sandbox's source repository when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_path: Option<String>,
    /// `sandbox/<id>` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_message: Option<String>,
    /// The `patch_hash` of the diff that the owner reviewed.
    #[serde(default)]
    pub patch_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GondolinApplyResponse {
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub files_changed: u64,
}
