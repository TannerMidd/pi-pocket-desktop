use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchedEvent {
    pub seq: u64,
    pub conversation_id: Option<ConversationId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSpend {
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub budget: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParentRef {
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversationHeader {
    pub id: ConversationId,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub pip: Option<bool>,
    #[serde(default)]
    pub parent: Option<ParentRef>,
    #[serde(default)]
    pub subagent_name: Option<String>,
    #[serde(default)]
    pub forked_from: Option<ForkRef>,
    #[serde(default)]
    pub spend: ConversationSpend,
    #[serde(default)]
    pub worktree: Option<SessionWorktree>,
    /// Present when the session's worktree was released (or is releasing); arrives ahead of the coalesced session list.
    #[serde(default)]
    pub worktree_released: Option<WorktreeReleased>,
    #[serde(default)]
    pub in_repository: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    pub provider: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfigView {
    #[serde(default)]
    pub model: Option<ModelRef>,
    #[serde(default)]
    pub thinking_level: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub reasoning: Option<bool>,
    #[serde(default)]
    pub images: Option<bool>,
    #[serde(default)]
    pub levels: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConversationStats {
    #[serde(default)]
    pub cost: f64,
    #[serde(default)]
    pub cache_rate: Option<f64>,
    #[serde(default)]
    pub context_tokens: Option<u64>,
    #[serde(default)]
    pub tokens_per_sec: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ttft_ms: Option<u64>,
    #[serde(default)]
    pub context_estimated: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AskChoice {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AskField {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub header: Option<String>,
    #[serde(default)]
    pub choices: Option<Vec<AskChoice>>,
    #[serde(default)]
    pub multiple: bool,
    #[serde(default)]
    pub other: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub autocomplete: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AskForm {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub submit: String,
    #[serde(default)]
    pub fields: Vec<AskField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub id: String,
    #[serde(default)]
    pub conversation_id: Option<ConversationId>,
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub created_at: Option<u64>,
    #[serde(default)]
    pub owner_only: Option<bool>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub at: Option<u64>,
    #[serde(default)]
    pub form: Option<Value>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl ApprovalRequest {
    /// Parses `self.form` into a typed [`AskForm`] when present and well-formed.
    pub fn parsed_form(&self) -> Option<AskForm> {
        let raw = self.form.as_ref()?;
        serde_json::from_value(raw.clone()).ok()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: u64,
    pub mode: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldItem {
    pub key: String,
    pub mode: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubagentRunsOn {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub thinking: Option<String>,
    #[serde(default)]
    pub other: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubagentApprovalBrief {
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSummary {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub waiting: Option<bool>,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub busy: bool,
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
    pub failed: bool,
    #[serde(default)]
    pub stopped: bool,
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
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl SubagentSummary {
    pub fn derived_state(&self) -> &str {
        if self.waiting == Some(true) {
            "waiting"
        } else if self.busy {
            "working"
        } else if self.stopped {
            "stopped"
        } else if self.failed {
            "failed"
        } else if !self.status.is_empty() {
            self.status.as_str()
        } else {
            "done"
        }
    }

    pub fn is_unresolved_failure(&self) -> bool {
        self.derived_state() == "failed" && !self.dealt
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinItem {
    #[serde(default)]
    pub entry_id: Option<u64>,
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TurnsState {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub driver: Option<String>,
    #[serde(default)]
    pub asks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanState {
    pub on: bool,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalState {
    pub command: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub max: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchState {
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub checks: Option<String>,
    #[serde(default)]
    pub sent: u32,
    #[serde(default)]
    pub max: u32,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub errors: u32,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub unchecked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BranchStatus {
    Branch { branch: String },
    Detached { detached: String },
}

impl BranchStatus {
    pub fn label(&self) -> &str {
        match self {
            Self::Branch { branch } => branch,
            Self::Detached { detached } => detached,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionArtifact {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "type")]
    pub r#type: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub current: u32,
    #[serde(default)]
    pub versions: u32,
    /// Exact version numbers present on the server when `versions` arrived as a list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub version_list: Vec<u32>,
    #[serde(default)]
    pub size: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub updated_at: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSessionArtifactVersion {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    size: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    created_at: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawArtifactVersions {
    Count(u32),
    List(Vec<RawSessionArtifactVersion>),
}

impl<'de> Deserialize<'de> for SessionArtifact {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Helper {
            pub id: String,
            #[serde(default)]
            pub title: String,
            #[serde(default, rename = "type")]
            pub r#type: String,
            #[serde(default)]
            pub kind: Option<String>,
            #[serde(default)]
            pub group: Option<String>,
            #[serde(default)]
            pub current: Option<u32>,
            #[serde(default)]
            pub versions: Option<RawArtifactVersions>,
            #[serde(default)]
            pub version_list: Vec<u32>,
            #[serde(default)]
            pub size: Option<u64>,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            pub updated_at: Option<u64>,
        }

        let h = Helper::deserialize(deserializer)?;
        let (versions, version_list, fallback_current, fallback_size, fallback_updated_at) =
            match h.versions {
                Some(RawArtifactVersions::Count(n)) => (n, h.version_list, n, 0, 0),
                Some(RawArtifactVersions::List(list)) => {
                    let count = list.len() as u32;
                    let nums: Vec<u32> = list.iter().map(|v| v.version).collect();
                    let latest = list.iter().max_by_key(|v| v.version);
                    let cur = latest.map(|v| v.version).unwrap_or(count);
                    let sz = latest.map(|v| v.size).unwrap_or(0);
                    let ts = latest.map(|v| v.created_at).unwrap_or(0);
                    (count, nums, cur, sz, ts)
                }
                None => (0, h.version_list, 0, 0, 0),
            };

        Ok(SessionArtifact {
            id: h.id,
            title: h.title,
            r#type: h.r#type,
            kind: h.kind,
            group: h.group,
            current: h.current.unwrap_or(fallback_current),
            versions,
            version_list,
            size: h.size.unwrap_or(fallback_size),
            updated_at: h.updated_at.unwrap_or(fallback_updated_at),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ViewPayload {
    #[serde(default)]
    pub full: bool,
    pub conversation: ConversationHeader,
    #[serde(default, deserialize_with = "de_entries_tolerant")]
    pub entries: Vec<ClientEntry>,
    #[serde(default)]
    pub order: Option<Vec<u64>>,
    #[serde(default)]
    pub order_from: Option<usize>,
    #[serde(default)]
    pub live: ClientLiveUpdate,
    #[serde(default)]
    pub agent: AgentConfigView,
    #[serde(default)]
    pub stats: ConversationStats,
    #[serde(default)]
    pub clients: u32,
    #[serde(default)]
    pub viewers: Vec<String>,
    #[serde(default)]
    pub approvals: Vec<ApprovalRequest>,
    // Slow-changing optional fields (retained from previous frame if None on incremental update)
    #[serde(default)]
    pub inbox: Option<Vec<InboxItem>>,
    #[serde(default)]
    pub held: Option<Vec<HeldItem>>,
    #[serde(default)]
    pub subagents: Option<Vec<SubagentSummary>>,
    #[serde(default, deserialize_with = "deserialize_opt_bool_or_reason")]
    pub subagents_held: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_opt_bool_or_reason")]
    pub linked_reports_held: Option<bool>,
    #[serde(default)]
    pub artifacts: Option<Vec<SessionArtifact>>,
    #[serde(default)]
    pub trust: Option<Value>,
    #[serde(default)]
    pub authors: Option<HashMap<String, String>>,
    #[serde(default)]
    pub reactions: Option<HashMap<String, HashMap<String, Vec<String>>>>,
    #[serde(default)]
    pub pins: Option<Vec<PinItem>>,
    #[serde(default)]
    pub turns: Option<TurnsState>,
    #[serde(default)]
    pub plan: Option<PlanState>,
    /// Absent: unchanged. `null`: cleared (`Some(None)`).
    #[serde(default, deserialize_with = "de_double_option")]
    pub branch: Option<Option<BranchStatus>>,
    /// Absent: unchanged. `null`: cleared (`Some(None)`).
    #[serde(default, deserialize_with = "de_double_option")]
    pub workspace_unavailable: Option<Option<String>>,
    /// Absent: unchanged. `null`: cleared (`Some(None)`).
    #[serde(default, deserialize_with = "de_double_option")]
    pub goal: Option<Option<GoalState>>,
    /// Absent: unchanged. `null`: cleared (`Some(None)`).
    #[serde(default, deserialize_with = "de_double_option")]
    pub watch: Option<Option<WatchState>>,
    #[serde(default)]
    pub schedules: Option<Vec<ScheduleItem>>,
    #[serde(default)]
    pub surfaces: Option<HashMap<String, SurfaceView>>,
    #[serde(default)]
    pub surfaces_gone: Option<Vec<String>>,
    // ── area: protocol ──
    /// Who allowed or denied each tool call, by call id.
    #[serde(default)]
    pub decisions: Option<HashMap<String, ToolDecision>>,
    /// The session each linked session's message is from, by its address (only sessions this person may open).
    #[serde(default)]
    pub linked_peers: Option<HashMap<String, ConversationId>>,
    /// The last version number of each deleted artifact, by id: inline cards at or under it show as deleted.
    #[serde(default)]
    pub artifacts_ended: Option<HashMap<String, u64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatQuote {
    pub entry_id: u64,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub mentions: Option<Vec<String>>,
    #[serde(default)]
    pub quote: Option<ChatQuote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatEvent {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub full: Option<bool>,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesEvent {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresencePerson {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub tabs: u32,
    #[serde(default)]
    pub typing: Option<String>,
    #[serde(default)]
    pub away: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceEvent {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub people: Vec<PresencePerson>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeekSummary {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub lines: Vec<Value>,
    #[serde(default)]
    pub agents: Vec<Value>,
    #[serde(default)]
    pub approvals: Vec<SessionApprovalBrief>,
}

/// Navigation target carried by a `notice` event (e.g. a chat mention).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeLink {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub sheet: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeEvent {
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub message: String,
    /// Where the notice leads (a chat mention: the session and its Chat sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<NoticeLink>,
    /// Normalized server origin for a notice belonging to one server (X-162).
    /// `None` for connection/launcher notices (SC-01) and raw wire payloads before scoping.
    #[serde(skip)]
    pub server_origin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingEvent {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub message: String,
}

/// A notification the server sends an embedder's live connection (`embedder-notify`,
/// `pi-pocket/src/server/push.ts` `EmbedderMessage`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedderNotifyEvent {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub urgency: String,
    /// The tool call an approval notification asks about (X-31); `None` for other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<EmbedderApproval>,
}

/// The approval of an `embedder-notify` event (`docs/embedders.md`, "Notifications").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedderApproval {
    /// The approval id (`POST /api/approvals/:id`).
    #[serde(default)]
    pub id: String,
    /// Web Push's rule: the person may allow it, and the whole call fits on one short line.
    /// Only then may a notification offer Allow; it always offers Deny.
    #[serde(default)]
    pub allow: bool,
    /// The person may allow it at all.
    #[serde(default)]
    pub may: bool,
    /// The whole call, never cut.
    #[serde(default)]
    pub call: String,
}

impl EmbedderNotifyEvent {
    /// The session a click opens, read from a server path (`/s/12`, `/s/12?chat=1` opens its
    /// Chat sheet). `None` for PiP (`/?pip=1`), Home (`/`), or another path.
    pub fn session_link(&self) -> Option<NoticeLink> {
        let url = self.url.trim();
        let path = match url.find("://") {
            Some(scheme) => {
                let rest = &url[scheme + 3..];
                rest.find('/').map_or("/", |slash| &rest[slash..])
            }
            None => url,
        };
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let digits = path
            .strip_prefix('/')
            .and_then(|p| p.strip_prefix("s/"))?
            .split('/')
            .next()?;
        let conversation_id = digits.parse::<ConversationId>().ok()?;
        let chat = query.split('&').any(|pair| pair == "chat=1");
        Some(NoticeLink {
            conversation_id,
            sheet: chat.then(|| "chat".to_string()),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageResponse {
    #[serde(default, deserialize_with = "de_entries_tolerant")]
    pub entries: Vec<ClientEntry>,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_before: Option<u64>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

// ── area: protocol ──

/// The answers Pi's `/trust` offers (`POST /api/c/:id/trust`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrustChoice {
    /// Trust the session's folder.
    Trust,
    /// Trust the folder above it, and so this one too.
    TrustParent,
    /// Do not trust it.
    Distrust,
}

/// A decision saved in Pi's trust store.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedTrust {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub trusted: bool,
}

/// A skill name and description, as the trust sheet lists them.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NamedSkill {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// Whether Pi trusts a session's project (`GET`/`POST /api/c/:id/trust`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTrust {
    #[serde(default)]
    pub folder: String,
    /// The folder above it, which `trust-parent` trusts; absent at the top.
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub saved: Option<SavedTrust>,
    /// Pi's `defaultProjectTrust` setting.
    #[serde(default)]
    pub default_project_trust: Option<Value>,
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub skills: Vec<NamedSkill>,
    #[serde(default)]
    pub own_skills: Vec<NamedSkill>,
    /// The project has a `.pi/settings.json` file.
    #[serde(default)]
    pub settings: bool,
    /// Ask the owner: project skills or settings exist and no decision applies.
    #[serde(default)]
    pub ask: bool,
    /// Pi's trust store cannot be read.
    #[serde(default)]
    pub unreadable: bool,
}

/// `POST /api/c/:id/watch` started watching this pull request.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatchStarted {
    #[serde(default)]
    pub number: u64,
}

/// Where a person types (`POST /api/c/:id/typing`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypingPlace {
    /// The chat box.
    Chat,
    /// The message box to Pi.
    Pi,
}

/// Who allowed or denied a tool call (`decisions` of a view, by call id).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolDecision {
    #[serde(default)]
    pub allow: bool,
    /// The person's name, or the rule or module that decided.
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    /// It answered an ask form (`host.ask`).
    #[serde(default)]
    pub ask: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t04_st22_notice_link_parses_conversation_and_sheet() {
        let mention: NoticeLink =
            serde_json::from_str(r#"{"conversationId":42,"sheet":"chat"}"#).unwrap();
        assert_eq!(
            mention,
            NoticeLink {
                conversation_id: 42,
                sheet: Some("chat".into()),
            }
        );

        let session_only: NoticeLink = serde_json::from_str(r#"{"conversationId":7}"#).unwrap();
        assert_eq!(
            session_only,
            NoticeLink {
                conversation_id: 7,
                sheet: None,
            }
        );
    }

    #[test]
    fn b221b_x31_approval_field_parsed() {
        // The server's `EmbedderMessage` for an approval (`src/server/alerts.ts` `push`).
        let approval: EmbedderNotifyEvent = serde_json::from_str(
            r#"{
                "title": "Pi needs approval · Deploy",
                "body": "bash: npm run deploy",
                "url": "/s/12",
                "tag": "approval-ap1",
                "urgency": "high",
                "approval": {
                    "id": "ap1",
                    "allow": true,
                    "may": true,
                    "call": "bash: npm run deploy"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(
            approval.approval,
            Some(EmbedderApproval {
                id: "ap1".into(),
                allow: true,
                may: true,
                call: "bash: npm run deploy".into(),
            })
        );
        assert_eq!(
            approval.session_link(),
            Some(NoticeLink {
                conversation_id: 12,
                sheet: None,
            })
        );

        // A long call: the person may allow it, but not from the notification.
        let long: EmbedderNotifyEvent = serde_json::from_str(
            r#"{"tag":"approval-ap2","approval":{"id":"ap2","allow":false,"may":true}}"#,
        )
        .unwrap();
        let brief = long.approval.expect("approval");
        assert!(!brief.allow && brief.may && brief.call.is_empty());

        // Other kinds have none, and a round trip leaves the field out.
        let done: EmbedderNotifyEvent = serde_json::from_str(
            r#"{"title":"Pi finished · X","url":"/s/3?chat=1","tag":"done-3"}"#,
        )
        .unwrap();
        assert_eq!(done.approval, None);
        assert!(!serde_json::to_string(&done).unwrap().contains("approval"));
        assert_eq!(
            done.session_link(),
            Some(NoticeLink {
                conversation_id: 3,
                sheet: Some("chat".into()),
            })
        );
        let pip = EmbedderNotifyEvent {
            url: "/?pip=1".into(),
            ..Default::default()
        };
        assert_eq!(pip.session_link(), None);
    }

    #[test]
    fn t67_x158_watch_state_parses_all_fields() {
        // Server payload shape from `pi-pocket/src/server/room.ts:970-984`.
        let raw = r#"{
            "number": 42,
            "url": "https://github.com/octo/repo/pull/42",
            "title": "Fix PR watch bar",
            "status": "watching",
            "checks": "passed",
            "sent": 2,
            "max": 5,
            "note": "Someone else is driving",
            "errors": 1,
            "by": "u-owner",
            "unchecked": true
        }"#;
        let parsed: WatchState = serde_json::from_str(raw).expect("parse full WatchState");
        assert_eq!(
            parsed,
            WatchState {
                number: 42,
                url: "https://github.com/octo/repo/pull/42".into(),
                title: "Fix PR watch bar".into(),
                status: "watching".into(),
                checks: Some("passed".into()),
                sent: 2,
                max: 5,
                note: Some("Someone else is driving".into()),
                errors: 1,
                by: Some("u-owner".into()),
                unchecked: true,
            }
        );

        // Server payload with nullable checks/note and omitted `unchecked`.
        let nullable = r#"{
            "number": 7,
            "url": "https://github.com/octo/repo/pull/7",
            "title": "Nullable fields",
            "status": "watching",
            "checks": null,
            "sent": 0,
            "max": 5,
            "note": null,
            "errors": 0,
            "by": "u-1"
        }"#;
        let parsed_null: WatchState =
            serde_json::from_str(nullable).expect("parse nullable WatchState");
        assert_eq!(parsed_null.checks, None);
        assert_eq!(parsed_null.note, None);
        assert_eq!(parsed_null.sent, 0);
        assert_eq!(parsed_null.max, 5);
        assert_eq!(parsed_null.errors, 0);
        assert_eq!(parsed_null.by.as_deref(), Some("u-1"));
        assert!(!parsed_null.unchecked);

        // Minimal legacy payload omits all new fields and still parses via `#[serde(default)]`.
        let minimal: WatchState =
            serde_json::from_str(r#"{"number":3,"status":"merged"}"#).expect("parse minimal");
        assert_eq!(
            minimal,
            WatchState {
                number: 3,
                status: "merged".into(),
                ..Default::default()
            }
        );
    }
}
