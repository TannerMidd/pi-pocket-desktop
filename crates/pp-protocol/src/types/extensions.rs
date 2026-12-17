use super::*;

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
    #[serde(default)]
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
