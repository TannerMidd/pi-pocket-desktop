use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProposal {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub forget: Option<bool>,
    #[serde(default)]
    pub by_pi: bool,
    #[serde(default)]
    pub by_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLesson {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub project_name: Option<String>,
    #[serde(default)]
    pub by_pi: bool,
    #[serde(default)]
    pub by_name: Option<String>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub proposal: Option<MemoryProposal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryView {
    #[serde(default)]
    pub pending_all: Option<bool>,
    #[serde(default)]
    pub owner: bool,
    #[serde(default)]
    pub can_write: bool,
    #[serde(default)]
    pub lessons: Vec<MemoryLesson>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleItem {
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub next: u64,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub every: Option<Value>,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub runs: u32,
    #[serde(default)]
    pub paused: Option<Value>,
    #[serde(default)]
    pub compact_before: Option<bool>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTaskItem {
    pub id: String,
    #[serde(default)]
    pub task_id: u64,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub code: Option<i32>,
    #[serde(default)]
    pub notify: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub started_at: u64,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ended_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTasksResponse {
    #[serde(default)]
    pub tasks: Vec<BackgroundTaskItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundOutputResponse {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub to: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactOverviewEntry {
    pub session: ConversationId,
    #[serde(default)]
    pub session_title: String,
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "type")]
    pub kind_type: String,
    #[serde(default)]
    pub current: u32,
    #[serde(default)]
    pub versions: u32,
    #[serde(default)]
    pub size: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookView {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub target: Value,
    #[serde(default)]
    pub target_title: String,
    #[serde(default)]
    pub pip: bool,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoWatchView {
    pub id: String,
    pub repo: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub target_title: String,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub errors: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HooksResponse {
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub hooks: Vec<HookView>,
    #[serde(default)]
    pub repo_watches: Vec<RepoWatchView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningBoardTask {
    pub id: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub subagent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningBoardSession {
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub approvals: u32,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub tasks: Vec<RunningBoardTask>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunningBoard {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub now: u64,
    #[serde(default)]
    pub sessions: Vec<RunningBoardSession>,
    #[serde(default)]
    pub schedules: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubagentBoardEntry {
    pub id: ConversationId,
    #[serde(default)]
    pub name: String,
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub waiting: Option<bool>,
    #[serde(default)]
    pub runs_on: Option<SubagentRunsOn>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub limited: Option<u64>,
    #[serde(default)]
    pub asked: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub asked_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub answered_at: Option<u64>,
    #[serde(default)]
    pub failed: Option<bool>,
    #[serde(default)]
    pub stopped: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub dealt: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub reporting: bool,
    #[serde(default)]
    pub approval: Option<SubagentApprovalBrief>,
}

impl SubagentBoardEntry {
    pub fn derived_state(&self) -> &'static str {
        if self.waiting == Some(true) {
            "waiting"
        } else if self.busy {
            "working"
        } else if self.stopped == Some(true) {
            "stopped"
        } else if self.failed == Some(true) {
            "failed"
        } else {
            "done"
        }
    }

    pub fn is_unresolved_failure(&self) -> bool {
        self.derived_state() == "failed" && !self.dealt
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PipStatus {
    pub id: ConversationId,
    #[serde(default)]
    pub busy: bool,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ended_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiCliSessionItem {
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub modified: u64,
    #[serde(default)]
    pub messages: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PiCliSessionsResponse {
    #[serde(default)]
    pub sessions: Vec<PiCliSessionItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BrowserState {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub errors: u32,
    #[serde(default)]
    pub logs: u32,
    #[serde(default)]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserConsoleEntry {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserServerItem {
    pub port: u16,
    pub url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserFrameResult {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserFramePoll {
    Frame(BrowserFrameResult),
    NoChange { closed: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShareView {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "type")]
    pub r#type: String,
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SharesResponse {
    #[serde(default)]
    pub shares: Vec<ShareView>,
    #[serde(default)]
    pub base: Option<String>,
}
