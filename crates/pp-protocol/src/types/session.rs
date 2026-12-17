use super::*;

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
