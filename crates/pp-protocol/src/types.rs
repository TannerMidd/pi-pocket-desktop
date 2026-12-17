use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub type ConversationId = u64;

/// Deserializes a millisecond/epoch timestamp (`u64`) leniently from JSON integers,
/// floating-point numbers (e.g. Node.js `performance.timeOrigin + performance.now()`),
/// or `null` (defaulting to `0`).
pub fn de_u64_lenient<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(de_opt_u64_lenient(deserializer)?.unwrap_or(0))
}

/// Deserializes an optional millisecond/epoch timestamp (`Option<u64>`) leniently from
/// JSON `null`, integers, or floating-point numbers (rounded and clamped `>= 0`).
pub fn de_opt_u64_lenient<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct LenientOptU64Visitor;

    impl<'de> serde::de::Visitor<'de> for LenientOptU64Visitor {
        type Value = Option<u64>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("null, integer, or non-negative float timestamp")
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.max(0) as u64))
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            if !v.is_finite() || v <= 0.0 {
                Ok(Some(0))
            } else if v >= u64::MAX as f64 {
                Ok(Some(u64::MAX))
            } else {
                Ok(Some(v.round() as u64))
            }
        }
    }

    deserializer.deserialize_option(LenientOptU64Visitor)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PocketInfo {
    pub name: String,
    pub bridge: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherRunning {
    pub version: u32,
    pub pid: u32,
    pub url: Option<String>,
    #[serde(default)]
    pub desktop: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    pub id: String,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub sessions: Option<Vec<ConversationId>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonSummary {
    pub id: String,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_seen: Option<u64>,
    #[serde(default)]
    pub sessions: Option<Vec<ConversationId>>,
}

pub type UserSummary = PersonSummary;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSummary {
    pub provider: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub context_window: u64,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub images: bool,
    #[serde(default)]
    pub levels: Vec<String>,
    #[serde(default)]
    pub scoped: Option<bool>,
    #[serde(default)]
    pub sign_in: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GuardStatus {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub model: Option<Value>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerAccessInfo {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// Supported Pi Pocket CLI `--access` modes: `(id, short_label, description)`.
pub const ACCESS_MODES: &[(&str, &str, &str)] = &[
    ("local", "Local", "This device only (127.0.0.1)"),
    ("lan", "LAN", "Local Wi-Fi / LAN (0.0.0.0)"),
    (
        "cloudflare",
        "Cloudflare",
        "Public HTTPS tunnel from anywhere (cellular / Wi-Fi)",
    ),
    ("tailscale", "Tailscale", "Reachable on your Tailscale IP"),
    (
        "tailscale-serve",
        "TS Serve",
        "HTTPS via Tailscale Serve on your tailnet",
    ),
];

/// Returns `true` if `mode` is one of the valid Pi Pocket `--access` CLI modes.
pub fn is_valid_access_mode(mode: &str) -> bool {
    ACCESS_MODES.iter().any(|(id, _, _)| *id == mode)
}

/// Returns the short UI label for an access mode id.
pub fn access_mode_label(mode: &str) -> &'static str {
    ACCESS_MODES
        .iter()
        .find(|(id, _, _)| *id == mode)
        .map(|(_, label, _)| *label)
        .unwrap_or("Local")
}

/// Returns the human-readable description for an access mode id.
pub fn access_mode_description(mode: &str) -> &'static str {
    ACCESS_MODES
        .iter()
        .find(|(id, _, _)| *id == mode)
        .map(|(_, _, desc)| *desc)
        .unwrap_or("This device only (127.0.0.1)")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ServerMeta {
    #[serde(default)]
    pub pocket_version: Option<String>,
    #[serde(default)]
    pub access: Option<ServerAccessInfo>,
    #[serde(default)]
    pub supervised: bool,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub home: Option<String>,
    #[serde(default)]
    pub default_cwd: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub build: Option<String>,
    #[serde(default)]
    pub reactions: Vec<String>,
    #[serde(default)]
    pub approval_rule: Option<String>,
    #[serde(default)]
    pub worktrees_enabled: bool,
    #[serde(default)]
    pub worktree_cleanup_on_complete: bool,
    #[serde(default)]
    pub worktree_cleanup_delay_hours: u32,
    #[serde(default)]
    pub pip: bool,
    #[serde(default)]
    pub pip_compact_at: u64,
    #[serde(default)]
    pub default_model: Option<DefaultModelSpec>,
    #[serde(default)]
    pub model_auto_compact_at: HashMap<String, u64>,
    #[serde(default)]
    pub subagent_models: Vec<String>,
    #[serde(default)]
    pub limit_wait_hours: u32,
    #[serde(default)]
    pub classifier_model: Option<String>,
    #[serde(default)]
    pub extension_commands: Vec<ExtensionCommandInfo>,
    #[serde(default)]
    pub ui: Vec<ExtensionUiModuleInfo>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeInfo {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub rev: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloPayload {
    #[serde(default)]
    pub connection: String,
    pub user: UserInfo,
    #[serde(default)]
    pub users: Vec<PersonSummary>,
    #[serde(default)]
    pub models: Vec<ModelSummary>,
    #[serde(default)]
    pub guard: GuardStatus,
    #[serde(default)]
    pub server: ServerMeta,
    #[serde(default)]
    pub folder_favorites: Vec<String>,
    #[serde(default)]
    pub themes: Vec<ThemeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorktree {
    #[serde(default)]
    pub path: Option<String>,
    pub branch: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStopped {
    pub by: String,
    #[serde(default)]
    pub who: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStep {
    pub text: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub eta: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionApprovalBrief {
    pub id: String,
    pub conversation_id: ConversationId,
    pub tool: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub form: Option<bool>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedSubagentBrief {
    pub name: String,
    pub conversation_id: ConversationId,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedPerson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkRef {
    pub id: ConversationId,
    #[serde(default)]
    pub entry_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkRef {
    pub id: ConversationId,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionListItem {
    pub id: ConversationId,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub updated_at: u64,
    #[serde(default)]
    pub created_by: Option<String>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub forked_from: Option<ForkRef>,
    #[serde(default)]
    pub linked_from: Option<LinkRef>,
    #[serde(default)]
    pub linked_origin: Option<bool>,
    #[serde(default)]
    pub budget: Option<f64>,
    #[serde(default)]
    pub worktree: Option<SessionWorktree>,
    #[serde(default)]
    pub step: Option<SessionStep>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub waiting: bool,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub run_at: Option<u64>,
    #[serde(default)]
    pub stopped: Option<SessionStopped>,
    #[serde(default)]
    pub queued: Option<u32>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub limited: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub failed: Option<bool>,
    #[serde(default)]
    pub failure: Option<String>,
    #[serde(default)]
    pub failed_agents: Option<Vec<FailedSubagentBrief>>,
    #[serde(default)]
    pub approval: Option<SessionApprovalBrief>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub people: Option<Vec<NamedPerson>>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub chat_at: Option<u64>,
    #[serde(default)]
    pub chat_by: Option<String>,
    #[serde(default)]
    pub subagents: Option<HashMap<String, u32>>,
    #[serde(default)]
    pub background: Option<u32>,
    #[serde(default)]
    pub background_queued: Option<u32>,
    #[serde(default)]
    pub spend: Option<f64>,
}

impl SessionListItem {
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or("Untitled session")
    }

    pub fn is_archived(&self) -> bool {
        self.archived.unwrap_or(false)
    }

    pub fn is_failed(&self) -> bool {
        self.failed.unwrap_or(false)
    }

    pub fn has_failed_agents(&self) -> bool {
        self.failed_agents
            .as_ref()
            .is_some_and(|list| !list.is_empty())
    }

    pub fn folder_basename(&self) -> &str {
        self.cwd
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.cwd)
    }
}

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
    #[serde(default)]
    pub in_repository: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientBlock {
    Text {
        #[serde(default)]
        text: String,
    },
    Thinking {
        #[serde(default)]
        text: String,
        #[serde(default)]
        redacted: Option<bool>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolCall {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        clipped: Option<HashMap<String, u64>>,
        #[serde(default)]
        partial: Option<bool>,
    },
    #[serde(other)]
    Unknown,
}

/// Delta-capable block inside `live.generation.message` when `keep` is present.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LiveBlockItem {
    Text {
        #[serde(default)]
        from: Option<usize>,
        #[serde(default)]
        text: String,
    },
    Thinking {
        #[serde(default)]
        from: Option<usize>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        redacted: Option<bool>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolCall {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        clipped: Option<HashMap<String, u64>>,
        #[serde(default)]
        partial: Option<bool>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveMessagePayload {
    #[serde(default)]
    pub keep: Option<usize>,
    #[serde(default)]
    pub blocks: Vec<LiveBlockItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryInfo {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveGeneration {
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub message: Option<LiveMessagePayload>,
    #[serde(default)]
    pub retry: Option<RetryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientToolSlot {
    pub call_id: String,
    #[serde(default)]
    pub task_id: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCompaction {
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub retry: Option<RetryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveLimit {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub until: u64,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub probing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClientLiveUpdate {
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub generation: Option<LiveGeneration>,
    #[serde(default)]
    pub tools: Vec<ClientToolSlot>,
    #[serde(default)]
    pub compactions: Vec<LiveCompaction>,
    #[serde(default)]
    pub limit: Option<LiveLimit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    pub name: String,
    pub mime: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClientEntry {
    User {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        images: u32,
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        files: Option<Vec<Value>>,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
    },
    Assistant {
        id: u64,
        #[serde(default)]
        blocks: Vec<ClientBlock>,
        #[serde(default, rename = "stopReason")]
        stop_reason: Option<String>,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        provider: Option<String>,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
        #[serde(default)]
        partial: Option<bool>,
    },
    ToolResult {
        id: u64,
        #[serde(default, rename = "callId")]
        call_id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        text: String,
        #[serde(default, rename = "isError")]
        is_error: bool,
        #[serde(default, deserialize_with = "de_opt_u64_lenient")]
        at: Option<u64>,
        #[serde(default)]
        details: Option<Value>,
        #[serde(default)]
        clipped: Option<Value>,
        #[serde(default)]
        images: Option<u32>,
        #[serde(default)]
        partial: Option<bool>,
    },
    Compaction {
        id: u64,
        #[serde(default)]
        summary: String,
    },
    Reset {
        id: u64,
        #[serde(default)]
        text: Option<String>,
    },
    Shell {
        id: u64,
        #[serde(default)]
        command: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        code: Option<i32>,
        #[serde(default)]
        truncated: Option<bool>,
    },
    Command {
        id: u64,
        #[serde(default)]
        command: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        truncated: Option<bool>,
    },
    Note {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        name: String,
    },
    TurnNote {
        id: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        source: String,
    },
    FromPi {
        id: u64,
        #[serde(default)]
        title: String,
        #[serde(default)]
        file: String,
    },
    Other {
        id: u64,
        #[serde(default, rename = "entryKind")]
        entry_kind: Option<String>,
    },
}

impl ClientEntry {
    pub fn id(&self) -> u64 {
        match self {
            Self::User { id, .. }
            | Self::Assistant { id, .. }
            | Self::ToolResult { id, .. }
            | Self::Compaction { id, .. }
            | Self::Reset { id, .. }
            | Self::Shell { id, .. }
            | Self::Command { id, .. }
            | Self::Note { id, .. }
            | Self::TurnNote { id, .. }
            | Self::FromPi { id, .. }
            | Self::Other { id, .. } => *id,
        }
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchState {
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: String,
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
            pub size: Option<u64>,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            pub updated_at: Option<u64>,
        }

        let h = Helper::deserialize(deserializer)?;
        let (versions, fallback_current, fallback_size, fallback_updated_at) = match h.versions {
            Some(RawArtifactVersions::Count(n)) => (n, n, 0, 0),
            Some(RawArtifactVersions::List(list)) => {
                let count = list.len() as u32;
                let latest = list.iter().max_by_key(|v| v.version);
                let cur = latest.map(|v| v.version).unwrap_or(count);
                let sz = latest.map(|v| v.size).unwrap_or(0);
                let ts = latest.map(|v| v.created_at).unwrap_or(0);
                (count, cur, sz, ts)
            }
            None => (0, 0, 0, 0),
        };

        Ok(SessionArtifact {
            id: h.id,
            title: h.title,
            r#type: h.r#type,
            kind: h.kind,
            group: h.group,
            current: h.current.unwrap_or(fallback_current),
            versions,
            size: h.size.unwrap_or(fallback_size),
            updated_at: h.updated_at.unwrap_or(fallback_updated_at),
        })
    }
}

/// Deserializes `subagentsHeld` / `linkedReportsHeld`, which on the wire may be a boolean,
/// a non-empty reason string (truthy), or JSON `null` (`Some(false)` so incremental frames clear it).
fn deserialize_opt_bool_or_reason<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(Some(false)),
        Value::Bool(b) => Ok(Some(b)),
        Value::String(s) => Ok(Some(!s.trim().is_empty())),
        _ => Ok(Some(true)),
    }
}

fn deserialize_u32_or_bool<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(0),
        Value::Bool(b) => Ok(u32::from(b)),
        Value::Number(n) => Ok(n.as_u64().unwrap_or(0) as u32),
        _ => Ok(0),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ViewPayload {
    #[serde(default)]
    pub full: bool,
    pub conversation: ConversationHeader,
    #[serde(default)]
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
    #[serde(default)]
    pub branch: Option<Option<BranchStatus>>,
    #[serde(default)]
    pub workspace_unavailable: Option<Option<String>>,
    #[serde(default)]
    pub goal: Option<Option<GoalState>>,
    #[serde(default)]
    pub watch: Option<Option<WatchState>>,
    #[serde(default)]
    pub schedules: Option<Vec<ScheduleItem>>,
    #[serde(default)]
    pub surfaces: Option<HashMap<String, SurfaceView>>,
    #[serde(default)]
    pub surfaces_gone: Option<Vec<String>>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeEvent {
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingEvent {
    pub conversation_id: ConversationId,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    pub kind: String,
    #[serde(default)]
    pub added: Option<u32>,
    #[serde(default)]
    pub removed: Option<u32>,
    #[serde(default)]
    pub by_pi: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepoMeta {
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub head: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChangesResponse {
    #[serde(default)]
    pub repo: Option<RepoMeta>,
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default)]
    pub more: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesListResponse {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub same: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    #[serde(default)]
    pub dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileViewResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default)]
    pub entries: Option<Vec<FolderEntry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBranch {
    pub name: String,
    #[serde(default)]
    pub current: bool,
    #[serde(default)]
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BranchesResponse {
    #[serde(default)]
    pub local: Vec<LocalBranch>,
    #[serde(default)]
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsDir {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FsBrowseResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub dirs: Vec<FsDir>,
    #[serde(default)]
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplate {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub skill: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResponse {
    pub submission_id: u64,
    pub request_id: String,
}

/// Typed events emitted from the background SSE / HTTP client to the Rune UI thread.
#[derive(Debug, Clone)]
pub enum ServerEvent {
    Connected { url: String },
    Reconnecting { attempt: u32, reason: String },
    Disconnected { reason: String },
    Hello(Box<HelloPayload>),
    Sessions(Vec<SessionListItem>),
    Switched(SwitchedEvent),
    View(Box<ViewPayload>),
    Chat(ChatEvent),
    Notes(NotesEvent),
    Presence(PresenceEvent),
    Peek(PeekSummary),
    Users(Vec<PersonSummary>),
    Models(Vec<ModelSummary>),
    FolderFavorites(Vec<String>),
    Seen(HashMap<String, u64>),
    Usage(Value),
    Notice(NoticeEvent),
    Missing(MissingEvent),
    Notify(EmbedderNotifyEvent),
    Closing,
    // Responses to async on-demand fetches:
    FilesLoaded { conversation_id: ConversationId, files: Vec<String> },
    FileViewed { conversation_id: ConversationId, view: FileViewResponse },
    ChangesLoaded { conversation_id: ConversationId, changes: ChangesResponse },
    DiffLoaded { conversation_id: ConversationId, path: String, patch: String },
    BranchesLoaded { conversation_id: ConversationId, branches: BranchesResponse },
    PromptsLoaded { conversation_id: ConversationId, prompts: Vec<PromptTemplate> },
    FsLoaded(FsBrowseResponse),
    // Full Feature Parity events & async responses:
    AuthEvent(AuthEventPayload),
    ExtEvent(ExtSseEvent),
    MemoryChanged,
    PipUpdated(Option<PipStatus>),
    PipView(Box<ViewPayload>),
    SubagentsBoardLoaded(Vec<SubagentBoardEntry>),
    BrowserStateLoaded { conversation_id: ConversationId, state: BrowserState },
    BrowserConsoleLoaded { conversation_id: ConversationId, entries: Vec<BrowserConsoleEntry> },
    BrowserServersLoaded { conversation_id: ConversationId, servers: Vec<BrowserServerItem> },
    ProvidersLoaded(Vec<ProviderRow>),
    CustomProvidersLoaded(Vec<CustomProviderRow>),
    ClassifierModelsLoaded(Vec<ClassifierModelOption>),
    UsageSnapshotLoaded(UsageSnapshot),
    SpendLoaded(SpendSummary),
    ModelAutoCompactUpdated(HashMap<String, u64>),
    SubagentModelsUpdated(Vec<String>),
    MemoryLoaded { conversation_id: ConversationId, view: MemoryView },
    BackgroundLoaded { conversation_id: ConversationId, tasks: Vec<BackgroundTaskItem> },
    BackgroundOutputLoaded { conversation_id: ConversationId, task_id: u64, output: BackgroundOutputResponse },
    ArtifactsLoaded(Vec<ArtifactOverviewEntry>),
    HooksLoaded(HooksResponse),
    RunningBoardLoaded(RunningBoard),
    PiSessionsLoaded(Vec<PiCliSessionItem>),
    ExtensionsLoaded(ExtensionsResponse),
    ExtensionSettingsLoaded { slug: String, schema: ExtensionSettingsSchema },
    GalleryIndexLoaded(GalleryIndexResponse),
    GalleryReachLoaded(HashMap<String, Value>),
    GalleryUpdatePreviewLoaded(GalleryUpdatePreview),
    // 100% Web Parity async responses:
    DesktopThemeLoaded(Option<DesktopTheme>),
    SessionTagsLoaded(HashMap<ConversationId, Vec<String>>),
    UpdatesStatusLoaded(UpdatesStatus),
    SharesLoaded { conversation_id: ConversationId, shares: SharesResponse },
    InviteCreated(InviteResponse),
    HistoryLoaded { conversation_id: ConversationId, page: HistoryPageResponse },
    WorktreePreviewLoaded { conversation_id: Option<ConversationId>, preview: WorktreePreview },
    AgyRunsLoaded { conversation_id: ConversationId, runs: Vec<AgyRunSummary> },
    AskSomeoneLoaded { conversation_id: ConversationId, questions: Vec<AskSomeoneQuestion> },
    ActionError(String),
}

// ===========================================================================
// Full Feature Parity Types: Settings, Providers, Usage, Spend, Memory,
// Schedules, Background, Artifacts, Hooks, Running/Subagents Boards, PiP,
// Browser, Pi Sessions, Extensions, Extension Settings, Gallery & Surfaces
// ===========================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DefaultModelSpec {
    pub provider: String,
    pub model_id: String,
    #[serde(default)]
    pub thinking_level: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub api_key: bool,
    #[serde(default)]
    pub oauth: Option<String>,
    #[serde(default)]
    pub pi_only: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub models: u32,
    #[serde(default)]
    pub classifiers: u32,
    #[serde(default)]
    pub needs_sign_in: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierModelOption {
    pub spec: String,
    pub name: String,
    #[serde(default)]
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomProviderRow {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub models: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthEventPayload {
    pub flow_id: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub provider_name: String,
    pub step: String,
    #[serde(default)]
    pub prompt_id: Option<String>,
    #[serde(default)]
    pub prompt: Option<Value>,
    #[serde(default)]
    pub event: Option<Value>,
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub left: Option<u32>,
    #[serde(default)]
    pub tiny: Option<bool>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub reset_at: Option<u64>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageProvider {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub as_of: Option<u64>,
    #[serde(default)]
    pub refreshable: Option<bool>,
    #[serde(default)]
    pub windows: Vec<UsageWindow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageSnapshot {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub providers: Vec<UsageProvider>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendSessionRow {
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub budget: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendPersonRow {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub budget: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpendSummary {
    #[serde(default)]
    pub total: Option<f64>,
    #[serde(default)]
    pub sessions: Vec<SpendSessionRow>,
    #[serde(default)]
    pub people: Vec<SpendPersonRow>,
}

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

// --- Extensions & Gallery ---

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

// --- Interactive Surfaces ---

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

// ===========================================================================
// 100% Web Parity Wire Types (pi-pocket@0.36.1)
// ===========================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorktreePreview {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageResponse {
    #[serde(default)]
    pub entries: Vec<ClientEntry>,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_before: Option<u64>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UploadedAttachment {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub size: u64,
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

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InviteGrant {
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub sessions: Option<Vec<ConversationId>>,
}

impl<'de> Deserialize<'de> for InviteGrant {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Helper {
            #[serde(default)]
            role: String,
            #[serde(default)]
            sessions: Option<Vec<ConversationId>>,
            #[serde(default)]
            session: Option<Value>,
        }

        let h = Helper::deserialize(deserializer)?;
        let sessions = h.sessions.or_else(|| {
            let val = h.session?;
            match val {
                Value::Number(n) => n.as_u64().map(|id| vec![id]),
                Value::String(s) => s.parse::<u64>().ok().map(|id| vec![id]),
                _ => None,
            }
        });
        Ok(InviteGrant {
            role: h.role,
            sessions,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InviteResponse {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub minutes: u32,
    #[serde(default)]
    pub grant: InviteGrant,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub svg: Option<String>,
    #[serde(default)]
    pub alternatives: Vec<String>,
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub access: Option<ServerAccessInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopTheme {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub colors: HashMap<String, String>,
    #[serde(default)]
    pub wallpaper: bool,
    #[serde(default)]
    pub stamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesktopThemeResponse {
    #[serde(default)]
    pub theme: Option<DesktopTheme>,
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

// --- Built-in Extensions Wire Types ---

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

// ===========================================================================
// Design Studio Extension (`pocket-design` / `/api/x/design/...`)
// ===========================================================================

fn default_design_kind() -> String {
    "page".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesignVersionMeta {
    #[serde(default)]
    pub version: u32,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub size: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default)]
    pub restored_from: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesignArtifactSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default = "default_design_kind")]
    pub kind: String,
    #[serde(default)]
    pub versions: Vec<DesignVersionMeta>,
}

impl DesignArtifactSummary {
    pub fn latest_version(&self) -> u32 {
        self.versions
            .iter()
            .map(|v| v.version)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    pub fn is_deck(&self) -> bool {
        self.kind.eq_ignore_ascii_case("deck")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignArtifactsResponse {
    #[serde(default)]
    pub artifacts: Vec<DesignArtifactSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCommentTarget {
    #[serde(default)]
    pub pid: Option<String>,
    #[serde(default)]
    pub selector: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub rect: Option<Value>,
    #[serde(default)]
    pub styles: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCommentResolved {
    #[serde(default)]
    pub by: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignComment {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub by_name: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub resolved: Option<DesignCommentResolved>,
    #[serde(default)]
    pub target: DesignCommentTarget,
}

impl DesignComment {
    pub fn is_resolved(&self) -> bool {
        self.resolved.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCommentResponse {
    #[serde(default)]
    pub comment: DesignComment,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignAcceptedFinding {
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub by_name: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignDetailResponse {
    #[serde(default)]
    pub comments: Vec<DesignComment>,
    #[serde(default)]
    pub tweaks: Option<Value>,
    #[serde(default)]
    pub accepted: HashMap<String, DesignAcceptedFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignRestoreResponse {
    #[serde(default)]
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignExportResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub relative: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignTokenModeValue {
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub css: String,
    #[serde(default)]
    pub literal: Option<String>,
    #[serde(default)]
    pub hex: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignResolvedToken {
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub css_var: String,
    #[serde(default, rename = "type")]
    pub token_type: String,
    #[serde(default)]
    pub tier: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub modes: HashMap<String, DesignTokenModeValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignComponentSpec {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub states: Vec<String>,
    #[serde(default)]
    pub tokens: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemProblem {
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemData {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub schemes: HashMap<String, String>,
    #[serde(default)]
    pub tokens: Vec<DesignResolvedToken>,
    #[serde(default)]
    pub components: Vec<DesignComponentSpec>,
    #[serde(default)]
    pub guidelines: String,
    #[serde(default)]
    pub problems: Vec<DesignSystemProblem>,
    #[serde(default)]
    pub notes: Vec<DesignSystemProblem>,
    #[serde(default)]
    pub dist: HashMap<String, u64>,
    #[serde(default)]
    pub revision: String,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemResponse {
    #[serde(default)]
    pub system: Option<DesignSystemData>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub legacy: Option<u64>,
    #[serde(default)]
    pub unchanged: bool,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl DesignSystemResponse {
    pub fn exists(&self) -> bool {
        self.system.is_some()
    }

    pub fn name(&self) -> &str {
        self.system
            .as_ref()
            .map(|s| s.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Design System")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckFinding {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub rule: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub selector: String,
    #[serde(default)]
    pub pid: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub suggestion: Option<String>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub fixable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckSummary {
    #[serde(default)]
    pub errors: u32,
    #[serde(default)]
    pub warnings: u32,
    #[serde(default)]
    pub elements: u32,
    #[serde(default)]
    pub by_rule: HashMap<String, u32>,
    #[serde(default)]
    pub accepted: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckReport {
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub color_scheme: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub findings: Vec<DesignCheckFinding>,
    #[serde(default)]
    pub accepted: Vec<DesignCheckFinding>,
    #[serde(default)]
    pub summary: DesignCheckSummary,
    #[serde(default)]
    pub without_system: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckResponse {
    #[serde(default)]
    pub report: DesignCheckReport,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignFixResponse {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub fixed: u32,
    #[serde(default)]
    pub again: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_live_background_payload_with_float_timestamps() {
        let json = r#"{
            "tasks": [
                {
                    "id": "000202",
                    "taskId": 2095140,
                    "command": "agy --agent pi-worker --output-format stream-json",
                    "cwd": "/mnt/games/Development/pi-pocket-rune",
                    "status": "exited",
                    "queued": false,
                    "outcome": "exited 0",
                    "code": 0,
                    "notify": true,
                    "startedAt": 1797538591002.4092,
                    "endedAt": 1797539435747.1414,
                    "source": "antigravity"
                },
                {
                    "id": "000203",
                    "taskId": 2095141,
                    "command": "cargo test",
                    "cwd": "/tmp",
                    "status": "running",
                    "queued": false,
                    "outcome": "running",
                    "code": null,
                    "notify": false,
                    "startedAt": 1797539500000.9,
                    "endedAt": null,
                    "source": null
                }
            ]
        }"#;

        let resp: BackgroundTasksResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.tasks.len(), 2);

        let first = &resp.tasks[0];
        assert_eq!(first.id, "000202");
        assert_eq!(first.task_id, 2_095_140);
        assert_eq!(first.status, "exited");
        assert_eq!(first.code, Some(0));
        assert!(first.notify);
        assert_eq!(first.source.as_deref(), Some("antigravity"));
        assert_eq!(first.started_at, 1_797_538_591_002);
        assert_eq!(first.ended_at, Some(1_797_539_435_747));

        let second = &resp.tasks[1];
        assert_eq!(second.id, "000203");
        assert!(!second.notify);
        assert!(second.source.is_none());
        assert_eq!(second.started_at, 1_797_539_500_001);
        assert_eq!(second.ended_at, None);
    }

    #[test]
    fn deserializes_live_agy_runs_payload_with_float_timestamps() {
        let json = r#"{
            "eligible": true,
            "runs": [
                {
                    "id": "000202",
                    "title": "Fix background task timestamps and virtual terminal",
                    "status": "exited",
                    "outcome": "exited 0",
                    "startedAt": 1797538591002.4092,
                    "endedAt": 1797539435747.1414,
                    "cwd": "/mnt/games/Development/pi-pocket-rune",
                    "folder": "pi-pocket-rune",
                    "conversationId": "conv-abc-123",
                    "model": "gemini-4-neon-high",
                    "agent": "pi-worker",
                    "resultStatus": "SUCCESS",
                    "hasReport": true,
                    "toolCount": 14,
                    "lastTool": "run_command (cargo test)",
                    "turns": 6,
                    "canSteer": false
                }
            ]
        }"#;

        let resp: AgyRunsResponse = serde_json::from_str(json).unwrap();
        assert!(resp.eligible);
        assert_eq!(resp.runs.len(), 1);
        let run = &resp.runs[0];
        assert_eq!(run.id, "000202");
        assert_eq!(run.started_at, 1_797_538_591_002);
        assert_eq!(run.ended_at, Some(1_797_539_435_747));
        assert_eq!(run.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(run.agent.as_deref(), Some("pi-worker"));
        assert_eq!(run.tool_count, 14);
        assert_eq!(run.turns, Some(6));
        assert!(run.has_report);
    }

    #[test]
    fn lenient_timestamps_handle_null_negative_and_floats() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Sample {
            #[serde(default, deserialize_with = "de_u64_lenient")]
            a: u64,
            #[serde(default, deserialize_with = "de_u64_lenient")]
            b: u64,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            c: Option<u64>,
            #[serde(default, deserialize_with = "de_opt_u64_lenient")]
            d: Option<u64>,
        }

        let s: Sample =
            serde_json::from_str(r#"{"a": null, "b": -42, "c": 12.6, "d": null}"#).unwrap();
        assert_eq!(s.a, 0);
        assert_eq!(s.b, 0);
        assert_eq!(s.c, Some(13));
        assert_eq!(s.d, None);
    }

    #[test]
    fn deserializes_design_artifacts_detail_system_and_check_payloads() {
        let artifacts_json = r#"{
            "artifacts": [
                {
                    "id": "hero-v1",
                    "title": "Landing Hero",
                    "group": "hero-explorations",
                    "kind": "deck",
                    "versions": [
                        { "version": 1, "size": 4200, "createdAt": 1765000000123.4 },
                        { "version": 2, "size": 4512, "createdAt": 1765000099000, "restoredFrom": 1 }
                    ]
                }
            ]
        }"#;
        let arts: DesignArtifactsResponse = serde_json::from_str(artifacts_json).unwrap();
        assert_eq!(arts.artifacts.len(), 1);
        assert_eq!(arts.artifacts[0].latest_version(), 2);
        assert!(arts.artifacts[0].is_deck());
        assert_eq!(arts.artifacts[0].group.as_deref(), Some("hero-explorations"));
        assert_eq!(arts.artifacts[0].versions[1].restored_from, Some(1));

        let detail_json = r#"{
            "comments": [
                {
                    "id": "ab12cd34",
                    "version": 2,
                    "text": "Tighten CTA contrast",
                    "by": "u1",
                    "byName": "Tanner",
                    "at": 1765000100000.5,
                    "target": { "selector": "button.cta", "tag": "button", "text": "Start", "html": "<button>", "styles": {} }
                }
            ],
            "tweaks": { "--radius": "12px" },
            "accepted": {
                "contrast-1a2b3c4d5e": { "by": "u1", "byName": "Tanner", "at": 1765000100000, "rule": "contrast", "message": "ok" }
            }
        }"#;
        let detail: DesignDetailResponse = serde_json::from_str(detail_json).unwrap();
        assert_eq!(detail.comments.len(), 1);
        assert!(!detail.comments[0].is_resolved());
        assert_eq!(detail.comments[0].target.selector, "button.cta");
        assert!(detail.accepted.contains_key("contrast-1a2b3c4d5e"));

        let sys_json = r##"{
            "system": {
                "name": "Pocket UI",
                "modes": ["light", "dark"],
                "schemes": { "light": "light", "dark": "dark" },
                "tokens": [
                    {
                        "name": "color.brand",
                        "cssVar": "--color-brand",
                        "type": "color",
                        "tier": "semantic",
                        "modes": {
                            "light": { "value": "#e85d3c", "css": "#e85d3c", "hex": "#e85d3c" }
                        }
                    }
                ],
                "components": [
                    { "slug": "button", "name": "Button", "description": "Primary CTA", "states": ["default", "hover"], "tokens": ["color.brand"] }
                ],
                "guidelines": "Keep contrast above 4.5:1.",
                "problems": [],
                "revision": "rev123"
            },
            "legacy": null
        }"##;
        let sys: DesignSystemResponse = serde_json::from_str(sys_json).unwrap();
        assert!(sys.exists());
        assert_eq!(sys.name(), "Pocket UI");
        let sd = sys.system.unwrap();
        assert_eq!(sd.tokens.len(), 1);
        assert_eq!(sd.tokens[0].token_type, "color");
        assert_eq!(sd.components.len(), 1);

        let check_json = r#"{
            "id": "hero-v1",
            "version": 2,
            "report": {
                "colorScheme": "dark",
                "findings": [
                    {
                        "id": "contrast-1a2b3c4d5e",
                        "rule": "contrast",
                        "level": "error",
                        "selector": "button.cta",
                        "message": "Contrast ratio 2.8:1 is below 4.5:1",
                        "suggestion": "--color-brand",
                        "fixable": true
                    }
                ],
                "accepted": [],
                "summary": { "errors": 1, "warnings": 0, "elements": 42 },
                "withoutSystem": false
            }
        }"#;
        let check: DesignCheckResponse = serde_json::from_str(check_json).unwrap();
        assert_eq!(check.version, 2);
        assert_eq!(check.report.findings.len(), 1);
        assert_eq!(check.report.summary.errors, 1);
        assert!(check.report.findings[0].fixable);
    }

    #[test]
    fn server_access_info_and_invite_serde_roundtrip() {
        assert!(is_valid_access_mode("local"));
        assert!(is_valid_access_mode("lan"));
        assert!(is_valid_access_mode("cloudflare"));
        assert!(is_valid_access_mode("tailscale"));
        assert!(is_valid_access_mode("tailscale-serve"));
        assert!(!is_valid_access_mode("ngrok"));
        assert_eq!(access_mode_label("cloudflare"), "Cloudflare");
        assert_eq!(access_mode_label("tailscale-serve"), "TS Serve");

        let invite_json = r#"{
            "code": "ABCD1234",
            "minutes": 15,
            "grant": { "role": "owner" },
            "url": "https://demo.trycloudflare.com/join/ABCD1234",
            "svg": "<svg viewBox=\"0 0 31 31\"></svg>",
            "alternatives": ["http://192.168.1.5:8787/join/ABCD1234"],
            "local": false,
            "access": { "mode": "cloudflare", "url": "https://demo.trycloudflare.com" }
        }"#;
        let inv: InviteResponse = serde_json::from_str(invite_json).unwrap();
        assert_eq!(inv.code, "ABCD1234");
        assert_eq!(inv.minutes, 15);
        assert_eq!(inv.grant.role, "owner");
        assert!(!inv.local);
        assert_eq!(
            inv.access,
            Some(ServerAccessInfo {
                mode: "cloudflare".into(),
                url: Some("https://demo.trycloudflare.com".into()),
            })
        );

        let meta_json = r#"{
            "pocketVersion": "0.12.0",
            "access": { "mode": "tailscale-serve", "url": "https://box.tailnet.ts.net" }
        }"#;
        let meta: ServerMeta = serde_json::from_str(meta_json).unwrap();
        assert_eq!(
            meta.access,
            Some(ServerAccessInfo {
                mode: "tailscale-serve".into(),
                url: Some("https://box.tailnet.ts.net".into()),
            })
        );
    }
}
