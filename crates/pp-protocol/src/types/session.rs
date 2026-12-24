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
    /// When the person set their picture (milliseconds): the picture's version, for
    /// `GET /api/avatar/:id?v=<avatar>`. None: no picture.
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub avatar: Option<u64>,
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

/// Unified Lancet Guard display state shared by the status line and Server Settings (SE-04, X-311).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardDisplayState {
    Active,
    Failed,
    Off,
}

impl GuardStatus {
    /// Classifies guard status consistently across the status line and Server Settings.
    pub fn display_state(&self) -> GuardDisplayState {
        if self.enabled {
            if self.ready || self.available {
                GuardDisplayState::Active
            } else {
                GuardDisplayState::Failed
            }
        } else {
            GuardDisplayState::Off
        }
    }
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

/// The owner's saved choices (`hello.server.choices`), by module file. A module that nobody chose is
/// in neither list, so the lists do not say what is on. A person who is not the owner gets `off`
/// alone, for the modules that can have saved work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExtensionChoices {
    #[serde(default)]
    pub on: Vec<String>,
    #[serde(default)]
    pub off: Vec<String>,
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
    /// The server sends peek tiles (`POST /api/peeks`, `peek` events); web `server.peeks`.
    #[serde(default)]
    pub peeks: bool,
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
    /// Owner-only status of the local Pulse Nano classifier (`hello.server.localClassifier`).
    #[serde(default)]
    pub local_classifier: Option<LocalClassifierStatus>,
    #[serde(default)]
    pub extension_commands: Vec<ExtensionCommandInfo>,
    #[serde(default)]
    pub ui: Vec<ExtensionUiModuleInfo>,
    /// Which modules the owner turned on or off, since server 0.37.
    #[serde(default)]
    pub choices: Option<ExtensionChoices>,
    /// Owner only: `"pending"` opens the first-run walkthrough; absent in an older profile.
    #[serde(default)]
    pub onboarding: Option<String>,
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
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    /// Ships with the app: it cannot be changed or removed.
    #[serde(default)]
    pub built_in: bool,
    /// Its palette by `colors.toml` key, when it has one.
    #[serde(default)]
    pub colors: Option<HashMap<String, String>>,
    /// A light palette beside it (`colors-light.toml`).
    #[serde(default)]
    pub colors_light: Option<HashMap<String, String>>,
    #[serde(default)]
    pub typography: Option<ThemeTypography>,
    /// Why it is not as its files are; with no good version it is not offered.
    #[serde(default)]
    pub problem: Option<String>,
    /// It can be chosen: it has a good version. Absent in older servers: treat as usable.
    #[serde(default)]
    pub usable: Option<bool>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// A theme's fonts: the first family of its `--sans` and `--mono`, and ligatures.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeTypography {
    #[serde(default)]
    pub sans: Option<String>,
    #[serde(default)]
    pub mono: Option<String>,
    #[serde(default)]
    pub ligatures: bool,
    /// The families its own stylesheets set, without what Appearance saved over them.
    #[serde(default)]
    pub own: Option<ThemeFontPick>,
}

/// Font families for `PUT /api/themes/:id/fonts` and `ThemeTypography.own`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFontPick {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloPayload {
    #[serde(default)]
    pub connection: String,
    pub user: UserInfo,
    #[serde(default, deserialize_with = "de_vec_tolerant")]
    pub users: Vec<PersonSummary>,
    #[serde(default, deserialize_with = "de_vec_tolerant")]
    pub models: Vec<ModelSummary>,
    #[serde(default)]
    pub guard: GuardStatus,
    #[serde(default)]
    pub server: ServerMeta,
    #[serde(default)]
    pub folder_favorites: Vec<String>,
    #[serde(default, deserialize_with = "de_vec_tolerant")]
    pub themes: Vec<ThemeInfo>,
    /// The person's own workspaces. `None` on a server older than 0.37.0-beta.3.
    #[serde(default)]
    pub workspaces: Option<PersonWorkspaces>,
}

/// The names one person gave to folders, and the order of their workspaces (event `workspaces`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonWorkspaces {
    #[serde(default)]
    pub items: Vec<NamedWorkspace>,
    /// Ids (`ws:…`), and `dir:<path>` for a folder that has no name.
    #[serde(default)]
    pub order: Vec<String>,
}

/// A name for one or more folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedWorkspace {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
}

/// What changed in one workspace (`POST /api/workspaces`): never the whole of it, so that two
/// devices at once keep each other's changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChange {
    pub id: String,
    pub create: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// The folder's own workspace (`dir:<path>`) that this one takes the place of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// The whole new order, made from `order_was`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_was: Option<Vec<String>>,
}

/// A deleted workspace with the order it was in: what `POST /api/workspaces/restore` takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedWorkspace {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub order: Vec<String>,
}

/// The answer to `POST /api/workspaces/delete`: `deleted` is `None` when another device was first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WorkspaceDeleted {
    #[serde(default)]
    pub deleted: Option<DeletedWorkspace>,
    #[serde(default)]
    pub workspaces: PersonWorkspaces,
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
    // ── area: protocol ──
    /// An open `ui` card in this session waits on a person (`waiting` is true too).
    #[serde(default)]
    pub card: Option<SessionCardBrief>,
    /// `Some(false)`: this session, as a lead, takes no run-end reports from the sessions it started.
    #[serde(default)]
    pub linked_reports: Option<bool>,
    /// The session's worktree was released (removed) when its work was accepted or archived.
    #[serde(default)]
    pub worktree_released: Option<WorktreeReleased>,
}

/// The oldest open `ui` card of a session that waits on a person (`card` of a session list item).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionCardBrief {
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    /// The session (the row's own, or one of its subagents) where the card is.
    #[serde(default)]
    pub conversation_id: ConversationId,
}

/// A worktree release record (`worktreeReleased`): `state` is `releasing` or `released`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeReleased {
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub state: String,
}

impl WorktreeReleased {
    /// The worktree is gone: the release finished.
    pub fn is_released(&self) -> bool {
        self.state == "released"
    }
}

impl SessionListItem {
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or("New session")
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

// ── area: protocol ──

/// One of the last messages of a Pi CLI session file, for its preview.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PiTailMessage {
    /// `user` or `assistant`.
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub text: String,
}

/// The Pi Pocket session that continues a Pi CLI session already.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PiSessionContinued {
    pub id: ConversationId,
    /// The file has messages that the Pi Pocket session does not have.
    #[serde(default)]
    pub behind: bool,
}

/// A Pi CLI session to look at before it is continued (`GET /api/pi-sessions/preview?path=`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PiSessionPreview {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub cwd_exists: bool,
    #[serde(default)]
    pub messages: u64,
    /// `provider/modelId`, or none.
    #[serde(default)]
    pub model: Option<String>,
    /// The model is available on this server.
    #[serde(default)]
    pub model_here: bool,
    #[serde(default)]
    pub last: Vec<PiTailMessage>,
    #[serde(default)]
    pub pocket: Option<PiSessionContinued>,
}

#[cfg(test)]
mod t56_tests {
    use super::*;

    #[test]
    fn t56_sd04_empty_session_list_item_display_title_is_new_session() {
        let mut item = SessionListItem::default();
        assert_eq!(item.display_title(), "New session");

        item.title = Some("   ".to_string());
        assert_eq!(item.display_title(), "New session");

        item.title = Some("Refactor parser".to_string());
        assert_eq!(item.display_title(), "Refactor parser");
    }

    #[test]
    fn t56_se04_guard_display_state_covers_all_combinations() {
        let mut g = GuardStatus::default();
        assert_eq!(g.display_state(), GuardDisplayState::Off);

        g.available = true;
        assert_eq!(g.display_state(), GuardDisplayState::Off);

        g.enabled = true;
        g.available = false;
        g.ready = false;
        assert_eq!(g.display_state(), GuardDisplayState::Failed);

        g.available = true;
        assert_eq!(g.display_state(), GuardDisplayState::Active);

        g.available = false;
        g.ready = true;
        assert_eq!(g.display_state(), GuardDisplayState::Active);
    }
}
