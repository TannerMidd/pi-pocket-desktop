use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLessonSource {
    #[serde(default, alias = "conversationId")]
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
    pub by: Option<String>,
    #[serde(default)]
    pub by_name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub created_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub updated_at: Option<u64>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub from: Option<MemoryLessonSource>,
    #[serde(default)]
    pub mine: bool,
    #[serde(default)]
    pub proposal: Option<MemoryProposal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProject {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLimits {
    #[serde(default)]
    pub project: Option<u32>,
    #[serde(default)]
    pub everywhere: Option<u32>,
    #[serde(default)]
    pub session: Option<u32>,
    #[serde(default)]
    pub text: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryView {
    #[serde(default)]
    pub pending_all: Option<bool>,
    #[serde(default)]
    pub project: Option<MemoryProject>,
    #[serde(default)]
    pub owner: bool,
    #[serde(default)]
    pub can_write: bool,
    #[serde(default)]
    pub lessons: Vec<MemoryLesson>,
    #[serde(default)]
    pub limits: Option<MemoryLimits>,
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
    // ── area: protocol ──
    /// Who made it (user id).
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub paused_by: Option<String>,
    /// Why it does not run now (for example, its session was stopped).
    #[serde(default)]
    pub held: Option<String>,
    /// Times it was skipped, and when the last was.
    #[serde(default)]
    pub skipped: Option<u32>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub skipped_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub created_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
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
    #[serde(default)]
    pub skipped: u64,
    #[serde(default)]
    pub item: Option<BackgroundTaskItem>,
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
    // ── area: protocol ──
    /// GitHub posts must carry a signature made with the secret (the secret is not in the address).
    #[serde(default)]
    pub signed: bool,
    /// GitHub posts about what people outside the repository wrote reach Pi too.
    #[serde(default)]
    pub anyone: bool,
    /// The secret of a signed hook, shown to its people to give GitHub.
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub created_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_at: Option<u64>,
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
    // ── area: protocol ──
    /// Issues and PRs from anyone reach Pi, not only from the repository's people.
    #[serde(default)]
    pub anyone: bool,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub assigned: Option<bool>,
    #[serde(default)]
    pub target: Option<ConversationId>,
    #[serde(default)]
    pub pip: bool,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub by_pi: bool,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub created_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_at: Option<u64>,
    #[serde(default)]
    pub note: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RunningBoardTask {
    pub id: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub status: String,
    /// The conversation the task works in: the session, or one of its subagents.
    #[serde(default)]
    pub conversation_id: Option<ConversationId>,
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

// ── area: protocol ──

/// One background job attempt in a job status report (`GET /api/c/:id/background/jobs`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobStatusRow {
    /// The worker session's address, or `self` for the session's own jobs.
    #[serde(default)]
    pub worker: String,
    #[serde(default)]
    pub job_id: String,
    #[serde(default)]
    pub attempt_id: String,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub resumed_from: Option<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub started_at: u64,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub queued: bool,
    /// `exited`, `timeout`, `failure`, `stopped`, or `lost`.
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub code: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub process_observed_at: Option<u64>,
    /// `fresh`, `stale`, or `unknown`.
    #[serde(default)]
    pub process_freshness: String,
    #[serde(default)]
    pub process_alive: Option<bool>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_output_at: Option<u64>,
    #[serde(default)]
    pub output_bytes: Option<u64>,
}

/// A session's job status and the jobs of the workers it leads (`GET /api/c/:id/background/jobs`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobSupervision {
    #[serde(default)]
    pub current: Vec<JobStatusRow>,
    /// Recent adverse outcomes (failures, timeouts, lost processes).
    #[serde(default)]
    pub failures: Vec<JobStatusRow>,
    #[serde(default)]
    pub truncated: bool,
    /// The cursor for the next page (`after`).
    #[serde(default)]
    pub next: Option<String>,
}

/// The hours of a repeat, and its days (0 Sunday … 6 Saturday; all days when absent).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepeatWindow {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<Vec<u8>>,
}

/// When a schedule repeats: every so many minutes, or at a clock time (`every` of a schedule).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum ScheduleRepeat {
    Every {
        minutes: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<RepeatWindow>,
    },
    At {
        /// A clock time, `HH:MM`, in the schedule's zone.
        at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        days: Option<Vec<u8>>,
    },
}

/// A new schedule (`POST /api/c/:id/schedules`): `when` in words (`in 2h check the deploy`), or `text` with
/// `next` and/or `every` as data. `zone` is the person's IANA time zone, for clock times.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewSchedule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The first time, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<ScheduleRepeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_before: Option<bool>,
}

/// A change to a schedule (`PUT /api/c/:id/schedules/:scheduleId`). `version` is the schedule's `version` as
/// the editor saw it: the server refuses a save made from an older copy.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleChange {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<ScheduleRepeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_before: Option<bool>,
}

/// The session a new webhook messages: a session, or the person's PiP (made when they have none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTarget {
    Session(ConversationId),
    Pip,
}

impl Serialize for HookTarget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Session(id) => serializer.serialize_u64(*id),
            Self::Pip => serializer.serialize_str("pip"),
        }
    }
}

/// A new webhook (`POST /api/hooks`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewHook {
    pub target: HookTarget,
    pub name: String,
    pub instructions: String,
    /// GitHub: posts must carry a signature made with the secret.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub signed: bool,
    /// GitHub: posts about what people outside the repository wrote reach Pi too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub anyone: bool,
}

/// A tool call of an assistant turn that waits on an answer.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnApproval {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub tool: String,
}

/// What assistant mode says at once while PiP works (`ack`), and at the end (`rest`), as Markdown.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TurnSpeech {
    #[serde(default)]
    pub ack: Option<String>,
    #[serde(default)]
    pub rest: Option<String>,
}

/// One assistant-mode turn (`POST /api/pip/ask`, `GET /api/pip/turns/:turn`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssistantTurn {
    pub turn: u64,
    /// PiP's conversation id.
    #[serde(default)]
    pub pip: ConversationId,
    /// `queued`, `working`, `done`, `stopped`, or `failed`.
    #[serde(default)]
    pub state: String,
    /// The turn's rows from index `have` of the read.
    #[serde(default)]
    pub rows: Vec<ClientEntry>,
    /// How many rows the turn has.
    #[serde(default)]
    pub count: u64,
    /// The live answer while it streams.
    #[serde(default)]
    pub partial: Option<Vec<ClientBlock>>,
    #[serde(default)]
    pub approvals: Vec<TurnApproval>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub speech: TurnSpeech,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub seen_at: Option<u64>,
    /// A fingerprint of the whole turn: send it back as `v` to wait for a change.
    #[serde(default)]
    pub v: String,
}

impl AssistantTurn {
    /// The turn ended: it will not change again.
    pub fn is_final(&self) -> bool {
        matches!(self.state.as_str(), "done" | "stopped" | "failed")
    }
}
