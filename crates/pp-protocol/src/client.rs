use crate::types::{
    AgyRunsResponse, AgyStepsResponse, ArtifactOverviewEntry, AskSomeoneListResponse, Attachment,
    BackgroundOutputResponse, BackgroundTasksResponse, BranchesResponse, BrowserConsoleEntry,
    BrowserFramePoll, BrowserFrameResult, BrowserServerItem, BrowserState, ChangesResponse,
    ChatMessage, ClassifierModelOption, CleanupJobResponse, CleanupPlanResponse, ClientEntry,
    CommandReceipt, ConversationId, CustomProviderRow, DesignArtifactSummary,
    DesignArtifactsResponse, DesignCheckResponse, DesignComment, DesignCommentResponse,
    DesignDetailResponse, DesignExportResponse, DesignFixResponse, DesignRestoreResponse,
    DesignSystemResponse, DesktopThemeResponse, ExtensionSettingsSchema, ExtensionsResponse,
    FileViewResponse, FilesListResponse, FsBrowseResponse, GalleryIndexResponse,
    GalleryUpdatePreview, HelloPayload, HistoryPageResponse, HookView, HooksResponse,
    InviteResponse, MemoryView, ModelRef, NotesEvent, PiCliSessionsResponse, PipStatus,
    PocketInfo, PromptTemplate, ProviderRow, RunningBoard, ScheduleItem, SessionListItem,
    SessionTagsResponse, ShareView, SharesResponse, SpendSummary, SubagentBoardEntry,
    SubmitResponse, SurfaceActResponse, UpdatesStatus, UploadedAttachment, UsageSnapshot,
    UserSummary, WorktreePreview,
};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use thiserror::Error;

const POCKET_HEADER_NAME: HeaderName = HeaderName::from_static("x-pocket");
const POCKET_HEADER_VALUE: HeaderValue = HeaderValue::from_static("1");

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("API error (HTTP {status}): {message}")]
    Api { status: u16, message: String },

    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid URL: {0}")]
    InvalidUrl(String),

    #[error("Disconnected from server")]
    Disconnected,
}

#[derive(Clone, Debug)]
pub struct PocketClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorBody {
    error: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdResponse {
    id: ConversationId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskIdResponse {
    task_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchResponse {
    branch: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinResponse {
    pinned: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedNotesResponse {
    #[serde(default)]
    conversation_id: Option<ConversationId>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    rev: u64,
    #[serde(default)]
    by: Option<String>,
    #[serde(default, deserialize_with = "crate::types::de_opt_u64_lenient")]
    at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateSessionBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    worktree: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSessionBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBody<'a> {
    connection: &'a str,
    c: Option<ConversationId>,
    seq: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PeeksBody<'a> {
    connection: &'a str,
    ids: &'a [ConversationId],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmitBody<'a> {
    text: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<&'a str>,
    #[serde(skip_serializing_if = "<[Attachment]>::is_empty")]
    attachments: &'a [Attachment],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmissionIdBody {
    submission_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MoveQueuedBody<'a> {
    submission_id: u64,
    mode: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HeldActionBody<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForkBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    entry_id: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    worktree: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResendBody<'a> {
    entry_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompactBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResetBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigureBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a ModelRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_level: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetPlanBody {
    on: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovePlanBody {
    approve: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalBody<'a> {
    allow: bool,
    source: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<HashMap<String, String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DismissSubagentBody {
    at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HideSubagentBody {
    hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserInputBody<'a> {
    events: &'a [Value],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateInviteBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<ConversationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    minutes: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CancelInviteBody<'a> {
    code: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateShareBody<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hours: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderFavoriteBody<'a> {
    path: &'a str,
    starred: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSessionTagsBody<'a> {
    ids: &'a [ConversationId],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    add: &'a [String],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    remove: &'a [String],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SteerAgyRunBody<'a> {
    message: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HoursBody {
    hours: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyUpdatesBody {
    confirm_warning: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupPlanBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    ids: Option<&'a [ConversationId]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    older_than_days: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupIdsBody<'a> {
    ids: &'a [ConversationId],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupRemoveBody<'a> {
    ids: &'a [ConversationId],
    #[serde(rename = "async", skip_serializing_if = "std::ops::Not::not")]
    async_mode: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShellBody<'a> {
    command: &'a str,
    context: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PathBody<'a> {
    path: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBranchBody<'a> {
    name: &'a str,
    create: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatQuoteRef {
    entry_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SendChatBody<'a> {
    text: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<ChatQuoteRef>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReactBody<'a> {
    entry_id: u64,
    emoji: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PinBody {
    entry_id: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveNotesBody<'a> {
    text: &'a str,
    rev: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TurnsBody<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeenItem {
    id: ConversationId,
    at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeenBody {
    items: Vec<SeenItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VisibilityBody<'a> {
    tab: &'a str,
    visible: bool,
}

#[derive(Serialize)]
struct EmptyBody {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelAutoCompactResponse {
    #[serde(default)]
    model_auto_compact_at: HashMap<String, u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentModelsResponse {
    #[serde(default)]
    subagent_models: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlowIdResponse {
    flow_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PipResponse {
    #[serde(default)]
    pip: Option<PipStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserConsoleResponse {
    #[serde(default)]
    entries: Vec<BrowserConsoleEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserServersResponse {
    #[serde(default)]
    servers: Vec<BrowserServerItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GalleryReachResponse {
    #[serde(default)]
    entries: HashMap<String, Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelAutoCompactBody<'a> {
    model: &'a str,
    tokens: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TextBody<'a> {
    text: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubagentModelBody<'a> {
    model: &'a str,
    allowed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderLoginBody<'a> {
    #[serde(rename = "type")]
    login_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthPromptAnswerBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cancel: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateCustomProviderBody<'a> {
    name: &'a str,
    base_url: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_key: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshUsageBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBudgetBody {
    session: ConversationId,
    budget: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PersonBudgetBody<'a> {
    person: &'a str,
    budget: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddMemoryBody<'a> {
    text: &'a str,
    scope: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApproveMemoryBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    forget: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateScheduleBody<'a> {
    when: &'a str,
    compact_before: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PauseScheduleBody {
    paused: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateHookBody<'a> {
    target: ConversationId,
    name: &'a str,
    instructions: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionToggleBody<'a> {
    connection: &'a str,
    on: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionEnabledBody {
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunExtensionCommandBody<'a> {
    command_id: &'a str,
    args: &'a str,
    request_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GalleryPinBody<'a> {
    pin: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GalleryUpdateBody<'a> {
    pin: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceActBody<'a> {
    pv: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    set: Option<HashMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<&'a str>,
}

impl PocketClient {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Result<Self, ProtocolError> {
        let raw = base_url.into();
        let normalized = normalize_base_url(&raw)?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()?;

        Ok(Self {
            http,
            base_url: normalized,
            token: token.into(),
        })
    }

    pub fn with_http_client(
        http: reqwest::Client,
        base_url: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self, ProtocolError> {
        let raw = base_url.into();
        let normalized = normalize_base_url(&raw)?;
        Ok(Self {
            http,
            base_url: normalized,
            token: token.into(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn with_token(&self, token: impl Into<String>) -> Self {
        Self {
            http: self.http.clone(),
            base_url: self.base_url.clone(),
            token: token.into(),
        }
    }

    /// Generates a fresh unique client request/tab identifier.
    pub fn new_request_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    pub(crate) fn build_url(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Url, ProtocolError> {
        // Join path relative to base_url (preserving any base path prefix if present).
        let joined = if path.starts_with('/') {
            format!("{}{}", self.base_url, path)
        } else {
            format!("{}/{}", self.base_url, path)
        };
        let mut url = Url::parse(&joined)
            .map_err(|e| ProtocolError::InvalidUrl(format!("{joined}: {e}")))?;

        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    pub(crate) fn auth_headers(&self, include_auth: bool, is_mutating: bool) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if include_auth && !self.token.is_empty() {
            let value = format!("Bearer {}", self.token);
            if let Ok(hv) = HeaderValue::from_str(&value) {
                headers.insert(AUTHORIZATION, hv);
            }
        }
        if is_mutating {
            headers.insert(POCKET_HEADER_NAME, POCKET_HEADER_VALUE);
        }
        headers
    }

    async fn send_request(
        &self,
        method: Method,
        url: Url,
        include_auth: bool,
        include_pocket_header: bool,
        json_body: Option<String>,
    ) -> Result<reqwest::Response, ProtocolError> {
        let is_mutating =
            include_pocket_header || matches!(method, Method::POST | Method::PUT | Method::DELETE);
        let headers = self.auth_headers(include_auth, is_mutating);

        let mut req = self.http.request(method, url).headers(headers);
        if let Some(body) = json_body {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }

        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let text = resp.text().await.unwrap_or_default();
            let message = extract_error_message(&text)
                .or_else(|| {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        status.canonical_reason().map(str::to_string)
                    } else {
                        Some(trimmed.to_string())
                    }
                })
                .unwrap_or_else(|| format!("HTTP {status_code}"));

            return Err(ProtocolError::Api {
                status: status_code,
                message,
            });
        }
        Ok(resp)
    }

    async fn get_json_with_query<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        include_auth: bool,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_request(Method::GET, url, include_auth, false, None)
            .await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn get_json_with_query_and_pocket_header<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_request(Method::GET, url, true, true, None)
            .await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn get_text_with_query(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<String, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_request(Method::GET, url, true, false, None)
            .await?;
        Ok(resp.text().await?)
    }

    async fn get_bytes_with_query(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Vec<u8>, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_request(Method::GET, url, true, false, None)
            .await?;
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ProtocolError> {
        self.get_json_with_query(path, &[], true).await
    }

    /// GET JSON with the `X-Pocket: 1` header attached (required for `/api/x/*` extension routes).
    pub async fn get_json_with_pocket_header<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, ProtocolError> {
        self.get_json_with_query_and_pocket_header(path, &[]).await
    }

    pub async fn get_text(&self, path: &str) -> Result<String, ProtocolError> {
        self.get_text_with_query(path, &[]).await
    }

    async fn post_json_with_query<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: &B,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let payload = serde_json::to_string(body)?;
        let resp = self
            .send_request(Method::POST, url, true, true, Some(payload))
            .await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ProtocolError> {
        self.post_json_with_query(path, &[], body).await
    }

    pub async fn put_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let payload = serde_json::to_string(body)?;
        let resp = self
            .send_request(Method::PUT, url, true, true, Some(payload))
            .await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let resp = self
            .send_request(Method::DELETE, url, true, true, None)
            .await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    // ─── Pi Pocket REST API ────────────────────────────────────────────────

    /// GET `/api/pocket/info` (no authentication required)
    pub async fn probe_info(&self) -> Result<PocketInfo, ProtocolError> {
        self.get_json_with_query("/api/pocket/info", &[], false)
            .await
    }

    /// GET `/api/me`
    pub async fn me(&self) -> Result<HelloPayload, ProtocolError> {
        self.get_json("/api/me").await
    }

    /// GET `/api/sessions`
    pub async fn sessions(&self) -> Result<Vec<SessionListItem>, ProtocolError> {
        self.get_json("/api/sessions").await
    }

    /// POST `/api/sessions`
    pub async fn create_session(
        &self,
        cwd: Option<&str>,
        title: Option<&str>,
        worktree: bool,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json(
                "/api/sessions",
                &CreateSessionBody {
                    cwd,
                    title,
                    worktree,
                },
            )
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/sessions/:id`
    pub async fn update_session(
        &self,
        id: ConversationId,
        title: Option<&str>,
        archived: Option<bool>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/sessions/{id}"),
                &UpdateSessionBody { title, archived },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/switch`
    pub async fn switch_conversation(
        &self,
        connection: &str,
        c: Option<ConversationId>,
        seq: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/switch", &SwitchBody { connection, c, seq })
            .await?;
        Ok(())
    }

    /// POST `/api/peeks`
    pub async fn subscribe_peeks(
        &self,
        connection: &str,
        ids: &[ConversationId],
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/peeks", &PeeksBody { connection, ids })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/submit`
    pub async fn submit(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        mode: Option<&str>,
        attachments: &[Attachment],
    ) -> Result<SubmitResponse, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/submit"),
            &SubmitBody {
                text,
                request_id,
                mode,
                attachments,
            },
        )
        .await
    }

    /// POST `/api/c/:id/abort`
    pub async fn abort(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/abort"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/withdraw`
    pub async fn withdraw(
        &self,
        id: ConversationId,
        submission_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/withdraw"),
                &SubmissionIdBody { submission_id },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/move`
    pub async fn move_queued(
        &self,
        id: ConversationId,
        submission_id: u64,
        mode: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/move"),
                &MoveQueuedBody {
                    submission_id,
                    mode,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/held`
    pub async fn held_action(
        &self,
        id: ConversationId,
        action: &str,
        key: Option<&str>,
    ) -> Result<Value, ProtocolError> {
        self.post_json(&format!("/api/c/{id}/held"), &HeldActionBody { action, key })
            .await
    }

    /// POST `/api/c/:id/fork`
    pub async fn fork(
        &self,
        id: ConversationId,
        entry_id: Option<u64>,
        worktree: bool,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json(&format!("/api/c/{id}/fork"), &ForkBody { entry_id, worktree })
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/c/:id/resend`
    pub async fn resend(
        &self,
        id: ConversationId,
        entry_id: u64,
        text: Option<&str>,
    ) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json(&format!("/api/c/{id}/resend"), &ResendBody { entry_id, text })
            .await?;
        Ok(resp.id)
    }

    /// POST `/api/c/:id/compact`
    pub async fn compact(
        &self,
        id: ConversationId,
        instructions: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/compact"),
                &CompactBody { instructions },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/reset`
    pub async fn reset(
        &self,
        id: ConversationId,
        note: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/reset"), &ResetBody { note })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/configure`
    pub async fn configure(
        &self,
        id: ConversationId,
        model: Option<&ModelRef>,
        thinking_level: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/configure"),
                &ConfigureBody {
                    model,
                    thinking_level,
                    cwd,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/plan`
    pub async fn set_plan(&self, id: ConversationId, on: bool) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/plan"), &SetPlanBody { on })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/plan` with `{"approve": true}`
    pub async fn approve_plan(&self, id: ConversationId) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/plan"),
                &ApprovePlanBody { approve: true },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/approvals/:id` with `{"allow": allow, "source": "app"}`
    pub async fn respond_approval(
        &self,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), ProtocolError> {
        self.respond_approval_with_values(approval_id, allow, None)
            .await
    }

    /// POST `/api/approvals/:id` with `{"allow": allow, "source": "app", "values"?: ...}`
    pub async fn respond_approval_with_values(
        &self,
        approval_id: &str,
        allow: bool,
        values: Option<HashMap<String, String>>,
    ) -> Result<(), ProtocolError> {
        let encoded_path = encode_approval_path(approval_id);
        let _: Value = self
            .post_json(
                &format!("/api/approvals/{encoded_path}"),
                &ApprovalBody {
                    allow,
                    source: "app",
                    values,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/shell`
    pub async fn run_shell(
        &self,
        id: ConversationId,
        command: &str,
        context: bool,
    ) -> Result<u64, ProtocolError> {
        let resp: TaskIdResponse = self
            .post_json(
                &format!("/api/c/{id}/shell"),
                &ShellBody { command, context },
            )
            .await?;
        Ok(resp.task_id)
    }

    /// GET `/api/c/:id/files`
    pub async fn list_files(
        &self,
        id: ConversationId,
    ) -> Result<FilesListResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/files")).await
    }

    /// GET `/api/c/:id/view?path=...`
    pub async fn view_file(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<FileViewResponse, ProtocolError> {
        self.get_json_with_query(&format!("/api/c/{id}/view"), &[("path", path)], true)
            .await
    }

    /// GET `/api/c/:id/changes`
    pub async fn get_changes(
        &self,
        id: ConversationId,
    ) -> Result<ChangesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/changes")).await
    }

    /// GET `/api/c/:id/changes/diff?path=...`
    pub async fn get_diff(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<String, ProtocolError> {
        self.get_text_with_query(&format!("/api/c/{id}/changes/diff"), &[("path", path)])
            .await
    }

    /// POST `/api/c/:id/changes/revert`
    pub async fn revert_change(
        &self,
        id: ConversationId,
        path: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/changes/revert"), &PathBody { path })
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/branches`
    pub async fn get_branches(
        &self,
        id: ConversationId,
    ) -> Result<BranchesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/branches")).await
    }

    /// POST `/api/c/:id/branch`
    pub async fn switch_branch(
        &self,
        id: ConversationId,
        name: &str,
        create: bool,
    ) -> Result<String, ProtocolError> {
        let resp: BranchResponse = self
            .post_json(
                &format!("/api/c/{id}/branch"),
                &SwitchBranchBody { name, create },
            )
            .await?;
        Ok(resp.branch)
    }

    /// POST `/api/c/:id/chat`
    pub async fn send_chat(
        &self,
        id: ConversationId,
        text: &str,
        request_id: &str,
        quote_entry_id: Option<u64>,
    ) -> Result<ChatMessage, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/chat"),
            &SendChatBody {
                text,
                request_id,
                quote: quote_entry_id.map(|entry_id| ChatQuoteRef { entry_id }),
            },
        )
        .await
    }

    /// POST `/api/c/:id/react`
    pub async fn toggle_reaction(
        &self,
        id: ConversationId,
        entry_id: u64,
        emoji: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/react"), &ReactBody { entry_id, emoji })
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/pin`
    pub async fn toggle_pin(
        &self,
        id: ConversationId,
        entry_id: u64,
    ) -> Result<bool, ProtocolError> {
        let resp: PinResponse = self
            .post_json(&format!("/api/c/{id}/pin"), &PinBody { entry_id })
            .await?;
        Ok(resp.pinned)
    }

    /// POST `/api/c/:id/notes`
    pub async fn save_notes(
        &self,
        id: ConversationId,
        text: &str,
        rev: u64,
    ) -> Result<NotesEvent, ProtocolError> {
        let saved: SavedNotesResponse = self
            .post_json(&format!("/api/c/{id}/notes"), &SaveNotesBody { text, rev })
            .await?;
        Ok(NotesEvent {
            conversation_id: saved.conversation_id.unwrap_or(id),
            text: saved.text,
            rev: saved.rev,
            by: saved.by,
            at: saved.at,
        })
    }

    /// POST `/api/c/:id/turns`
    pub async fn turns_action(
        &self,
        id: ConversationId,
        action: &str,
        to: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/turns"), &TurnsBody { action, to })
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/prompts`
    pub async fn get_prompts(
        &self,
        id: ConversationId,
    ) -> Result<Vec<PromptTemplate>, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/prompts")).await
    }

    /// GET `/api/fs`
    pub async fn browse_fs(
        &self,
        path: Option<&str>,
        hidden: bool,
    ) -> Result<FsBrowseResponse, ProtocolError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(p) = path {
            query.push(("path", p));
        }
        if hidden {
            query.push(("hidden", "1"));
        }
        self.get_json_with_query("/api/fs", &query, true).await
    }

    /// GET `/api/c/:id/context`
    pub async fn load_context(
        &self,
        id: ConversationId,
        before: u64,
        rows: u32,
    ) -> Result<Vec<ClientEntry>, ProtocolError> {
        let before_str = before.to_string();
        let rows_str = rows.to_string();
        self.get_json_with_query(
            &format!("/api/c/{id}/context"),
            &[("before", &before_str), ("rows", &rows_str)],
            true,
        )
        .await
    }

    /// GET `/api/c/:id/entry/:entryId`
    pub async fn load_full_entry(
        &self,
        id: ConversationId,
        entry_id: u64,
    ) -> Result<ClientEntry, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/entry/{entry_id}")).await
    }

    /// POST `/api/seen`
    pub async fn mark_seen(&self, items: &[(ConversationId, u64)]) -> Result<(), ProtocolError> {
        let body = SeenBody {
            items: items
                .iter()
                .map(|&(id, at)| SeenItem { id, at })
                .collect(),
        };
        let _: Value = self.post_json("/api/seen", &body).await?;
        Ok(())
    }

    /// POST `/api/visibility`
    pub async fn set_visibility(&self, tab: &str, visible: bool) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/visibility", &VisibilityBody { tab, visible })
            .await?;
        Ok(())
    }

    /// POST `/api/restart`
    pub async fn restart_server(&self) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/restart", &EmptyBody {}).await?;
        Ok(())
    }

    // ─── Auto-Compact & Context ────────────────────────────────────────────

    /// POST `/api/model-auto-compact`
    pub async fn set_model_auto_compact(
        &self,
        model: &str,
        tokens: Option<u64>,
    ) -> Result<HashMap<String, u64>, ProtocolError> {
        let resp: ModelAutoCompactResponse = self
            .post_json(
                "/api/model-auto-compact",
                &ModelAutoCompactBody { model, tokens },
            )
            .await?;
        Ok(resp.model_auto_compact_at)
    }

    /// POST `/api/c/:id/instructions`
    pub async fn set_instructions(
        &self,
        id: ConversationId,
        text: &str,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(&format!("/api/c/{id}/instructions"), &TextBody { text })
            .await?;
        Ok(())
    }

    // ─── Server Settings ───────────────────────────────────────────────────

    /// POST `/api/settings` with a single-key JSON object `{ key: value }`
    pub async fn update_setting(&self, key: &str, value: Value) -> Result<(), ProtocolError> {
        let mut map = serde_json::Map::with_capacity(1);
        map.insert(key.to_string(), value);
        let _: Value = self.post_json("/api/settings", &Value::Object(map)).await?;
        Ok(())
    }

    /// POST `/api/subagent-models`
    pub async fn set_subagent_model(
        &self,
        model: &str,
        allowed: bool,
    ) -> Result<Vec<String>, ProtocolError> {
        let resp: SubagentModelsResponse = self
            .post_json(
                "/api/subagent-models",
                &SubagentModelBody { model, allowed },
            )
            .await?;
        Ok(resp.subagent_models)
    }

    /// GET `/api/classifier-models`
    pub async fn get_classifier_models(&self) -> Result<Vec<ClassifierModelOption>, ProtocolError> {
        self.get_json("/api/classifier-models").await
    }

    // ─── Providers, Custom Providers, Usage & Spend ────────────────────────

    /// GET `/api/providers`
    pub async fn get_providers(&self) -> Result<Vec<ProviderRow>, ProtocolError> {
        self.get_json("/api/providers").await
    }

    /// POST `/api/providers/:id/login`
    pub async fn provider_login(
        &self,
        provider_id: &str,
        login_type: &str,
    ) -> Result<String, ProtocolError> {
        let encoded_id = percent_encode_segment(provider_id);
        let resp: FlowIdResponse = self
            .post_json(
                &format!("/api/providers/{encoded_id}/login"),
                &ProviderLoginBody { login_type },
            )
            .await?;
        Ok(resp.flow_id)
    }

    /// POST `/api/providers/:id/logout`
    pub async fn provider_logout(&self, provider_id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(provider_id);
        let _: Value = self
            .post_json(&format!("/api/providers/{encoded_id}/logout"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/auth/:flowId/:promptId`
    pub async fn answer_auth_prompt(
        &self,
        flow_id: &str,
        prompt_id: &str,
        value: Option<&str>,
        cancel: bool,
    ) -> Result<(), ProtocolError> {
        let encoded_flow = percent_encode_segment(flow_id);
        let encoded_prompt = percent_encode_segment(prompt_id);
        let _: Value = self
            .post_json(
                &format!("/api/auth/{encoded_flow}/{encoded_prompt}"),
                &AuthPromptAnswerBody { value, cancel },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/auth/:flowId/cancel`
    pub async fn cancel_auth_flow(&self, flow_id: &str) -> Result<(), ProtocolError> {
        let encoded_flow = percent_encode_segment(flow_id);
        let _: Value = self
            .post_json(&format!("/api/auth/{encoded_flow}/cancel"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/models/refresh`
    pub async fn refresh_models(&self) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/models/refresh", &EmptyBody {}).await?;
        Ok(())
    }

    /// GET `/api/custom-providers`
    pub async fn get_custom_providers(&self) -> Result<Vec<CustomProviderRow>, ProtocolError> {
        self.get_json("/api/custom-providers").await
    }

    /// POST `/api/custom-providers`
    pub async fn create_custom_provider(
        &self,
        name: &str,
        base_url: &str,
        api_key: Option<&str>,
        no_key: bool,
    ) -> Result<CustomProviderRow, ProtocolError> {
        self.post_json(
            "/api/custom-providers",
            &CreateCustomProviderBody {
                name,
                base_url,
                api_key,
                no_key,
            },
        )
        .await
    }

    /// DELETE `/api/custom-providers/:id`
    pub async fn delete_custom_provider(&self, id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(id);
        let _: Value = self
            .delete_json(&format!("/api/custom-providers/{encoded_id}"))
            .await?;
        Ok(())
    }

    /// GET `/api/usage`
    pub async fn get_usage(&self) -> Result<UsageSnapshot, ProtocolError> {
        self.get_json("/api/usage").await
    }

    /// POST `/api/usage/refresh`
    pub async fn refresh_usage(
        &self,
        provider: Option<&str>,
    ) -> Result<UsageSnapshot, ProtocolError> {
        self.post_json("/api/usage/refresh", &RefreshUsageBody { provider })
            .await
    }

    /// GET `/api/spend`
    pub async fn get_spend(&self) -> Result<SpendSummary, ProtocolError> {
        self.get_json("/api/spend").await
    }

    /// POST `/api/spend` (session budget)
    pub async fn set_session_budget(
        &self,
        session: ConversationId,
        budget: Option<f64>,
    ) -> Result<SpendSummary, ProtocolError> {
        self.post_json("/api/spend", &SessionBudgetBody { session, budget })
            .await
    }

    /// POST `/api/spend` (person budget)
    pub async fn set_person_budget(
        &self,
        person: &str,
        budget: Option<f64>,
    ) -> Result<SpendSummary, ProtocolError> {
        self.post_json("/api/spend", &PersonBudgetBody { person, budget })
            .await
    }

    // ─── Memory, Schedules, Background, Artifacts, Hooks, Boards, PiP, Pi-Sessions, Browser

    /// GET `/api/c/:id/memory` (optionally `?pending=all`)
    pub async fn get_memory(
        &self,
        id: ConversationId,
        pending_all: bool,
    ) -> Result<MemoryView, ProtocolError> {
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.get_json_with_query(&format!("/api/c/{id}/memory"), query, true)
            .await
    }

    /// POST `/api/c/:id/memory`
    pub async fn add_memory(
        &self,
        id: ConversationId,
        text: &str,
        scope: &str,
    ) -> Result<Value, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/memory"),
            &AddMemoryBody { text, scope },
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/approve` (optionally `?pending=all`)
    pub async fn approve_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
        text: Option<&str>,
        forget: Option<bool>,
        pending_all: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.post_json_with_query(
            &format!("/api/c/{id}/memory/{encoded_lesson}/approve"),
            query,
            &ApproveMemoryBody { text, forget },
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/discard` (optionally `?pending=all`)
    pub async fn discard_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
        pending_all: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        let query: &[(&str, &str)] = if pending_all {
            &[("pending", "all")]
        } else {
            &[]
        };
        self.post_json_with_query(
            &format!("/api/c/{id}/memory/{encoded_lesson}/discard"),
            query,
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/c/:id/memory/:lessonId/remove`
    pub async fn remove_memory(
        &self,
        id: ConversationId,
        lesson_id: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_lesson = percent_encode_segment(lesson_id);
        self.post_json(
            &format!("/api/c/{id}/memory/{encoded_lesson}/remove"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/c/:id/schedules`
    pub async fn create_schedule(
        &self,
        id: ConversationId,
        when: &str,
        compact_before: bool,
    ) -> Result<ScheduleItem, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/schedules"),
            &CreateScheduleBody {
                when,
                compact_before,
            },
        )
        .await
    }

    /// POST `/api/c/:id/schedules/:scheduleId/pause`
    pub async fn pause_schedule(
        &self,
        id: ConversationId,
        schedule_id: &str,
        paused: bool,
    ) -> Result<ScheduleItem, ProtocolError> {
        let encoded_schedule = percent_encode_segment(schedule_id);
        self.post_json(
            &format!("/api/c/{id}/schedules/{encoded_schedule}/pause"),
            &PauseScheduleBody { paused },
        )
        .await
    }

    /// POST `/api/c/:id/schedules/:scheduleId/cancel`
    pub async fn cancel_schedule(
        &self,
        id: ConversationId,
        schedule_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_schedule = percent_encode_segment(schedule_id);
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/schedules/{encoded_schedule}/cancel"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/background`
    pub async fn get_background(
        &self,
        id: ConversationId,
    ) -> Result<BackgroundTasksResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/background")).await
    }

    /// GET `/api/c/:id/background/:attemptId/output?chars=...(&from=...)`
    ///
    /// Note: the Pi Pocket server resolves output by `task.id` (attempt ID string such as
    /// `"000202"`), whereas `/stop` resolves by durable `task.taskId` (`u64`).
    pub async fn get_background_output(
        &self,
        id: ConversationId,
        attempt_id: &str,
        from: Option<u64>,
        chars: Option<usize>,
    ) -> Result<BackgroundOutputResponse, ProtocolError> {
        let encoded_attempt = percent_encode_segment(attempt_id);
        let chars_str = chars.map(|c| c.to_string());
        let from_str = from.map(|f| f.to_string());
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(ref c) = chars_str {
            query.push(("chars", c.as_str()));
        }
        if let Some(ref f) = from_str {
            query.push(("from", f.as_str()));
        }
        self.get_json_with_query_and_pocket_header(
            &format!("/api/c/{id}/background/{encoded_attempt}/output"),
            &query,
        )
        .await
    }

    /// POST `/api/c/:id/background/:taskId/stop`
    pub async fn stop_background(
        &self,
        id: ConversationId,
        task_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/background/{task_id}/stop"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/artifacts`
    pub async fn get_artifacts(&self) -> Result<Vec<ArtifactOverviewEntry>, ProtocolError> {
        self.get_json("/api/artifacts").await
    }

    /// DELETE `/api/c/:id/artifacts/:artifactId`
    pub async fn delete_artifact(
        &self,
        id: ConversationId,
        artifact_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_artifact = percent_encode_segment(artifact_id);
        let _: Value = self
            .delete_json(&format!("/api/c/{id}/artifacts/{encoded_artifact}"))
            .await?;
        Ok(())
    }

    /// GET `/api/hooks`
    pub async fn get_hooks(&self) -> Result<HooksResponse, ProtocolError> {
        self.get_json("/api/hooks").await
    }

    /// POST `/api/hooks`
    pub async fn create_hook(
        &self,
        target: ConversationId,
        name: &str,
        instructions: &str,
    ) -> Result<HookView, ProtocolError> {
        self.post_json(
            "/api/hooks",
            &CreateHookBody {
                target,
                name,
                instructions,
            },
        )
        .await
    }

    /// POST `/api/hooks/:hookId/remove`
    pub async fn remove_hook(&self, hook_id: &str) -> Result<(), ProtocolError> {
        let encoded_hook = percent_encode_segment(hook_id);
        let _: Value = self
            .post_json(&format!("/api/hooks/{encoded_hook}/remove"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/repo-watches/:watchId/remove`
    pub async fn remove_repo_watch(&self, watch_id: &str) -> Result<(), ProtocolError> {
        let encoded_watch = percent_encode_segment(watch_id);
        let _: Value = self
            .post_json(
                &format!("/api/repo-watches/{encoded_watch}/remove"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/running/board`
    pub async fn get_running_board(&self) -> Result<RunningBoard, ProtocolError> {
        self.get_json("/api/running/board").await
    }

    /// GET `/api/subagents`
    pub async fn get_subagents_board(&self) -> Result<Vec<SubagentBoardEntry>, ProtocolError> {
        self.get_json("/api/subagents").await
    }

    /// POST `/api/subagents`
    pub async fn subscribe_subagents(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/subagents", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(())
    }

    /// POST `/api/pip`
    pub async fn toggle_pip(
        &self,
        connection: &str,
        on: bool,
    ) -> Result<Option<PipStatus>, ProtocolError> {
        let resp: PipResponse = self
            .post_json("/api/pip", &ConnectionToggleBody { connection, on })
            .await?;
        Ok(resp.pip)
    }

    /// GET `/api/pi-sessions` (optionally `?q=...`)
    pub async fn get_pi_sessions(
        &self,
        q: Option<&str>,
    ) -> Result<PiCliSessionsResponse, ProtocolError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(q_str) = q {
            query.push(("q", q_str));
        }
        self.get_json_with_query("/api/pi-sessions", &query, true)
            .await
    }

    /// POST `/api/pi-sessions/continue`
    pub async fn continue_pi_session(&self, path: &str) -> Result<ConversationId, ProtocolError> {
        let resp: IdResponse = self
            .post_json("/api/pi-sessions/continue", &PathBody { path })
            .await?;
        Ok(resp.id)
    }

    /// GET `/api/c/:id/browser`
    pub async fn get_browser_state(
        &self,
        id: ConversationId,
    ) -> Result<BrowserState, ProtocolError> {
        self.get_json(&format!("/api/c/{id}/browser")).await
    }

    /// POST `/api/c/:id/browser/:action`
    pub async fn browser_action(
        &self,
        id: ConversationId,
        action: &str,
        body: Value,
    ) -> Result<BrowserState, ProtocolError> {
        let encoded_action = percent_encode_segment(action);
        self.post_json(&format!("/api/c/{id}/browser/{encoded_action}"), &body)
            .await
    }

    /// GET `/api/c/:id/browser/console`
    pub async fn get_browser_console(
        &self,
        id: ConversationId,
    ) -> Result<Vec<BrowserConsoleEntry>, ProtocolError> {
        let resp: BrowserConsoleResponse = self
            .get_json(&format!("/api/c/{id}/browser/console"))
            .await?;
        Ok(resp.entries)
    }

    /// GET `/api/c/:id/browser/servers`
    pub async fn get_browser_servers(
        &self,
        id: ConversationId,
    ) -> Result<Vec<BrowserServerItem>, ProtocolError> {
        let resp: BrowserServersResponse = self
            .get_json(&format!("/api/c/{id}/browser/servers"))
            .await?;
        Ok(resp.servers)
    }

    // ─── Extensions, Extension Settings, Extension Commands, Gallery & Surfaces

    /// GET `/api/extensions`
    pub async fn get_extensions(&self) -> Result<ExtensionsResponse, ProtocolError> {
        self.get_json("/api/extensions").await
    }

    /// POST `/api/extensions/<url-encoded file>`
    pub async fn set_extension_enabled(
        &self,
        file: &str,
        enabled: bool,
    ) -> Result<ExtensionsResponse, ProtocolError> {
        let encoded_file = percent_encode_segment(file);
        self.post_json(
            &format!("/api/extensions/{encoded_file}"),
            &ExtensionEnabledBody { enabled },
        )
        .await
    }

    /// POST `/api/extensions/<url-encoded file>/reload`
    pub async fn reload_extension(&self, file: &str) -> Result<ExtensionsResponse, ProtocolError> {
        let encoded_file = percent_encode_segment(file);
        self.post_json(
            &format!("/api/extensions/{encoded_file}/reload"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/guard/model`
    pub async fn install_guard_model(&self) -> Result<ExtensionsResponse, ProtocolError> {
        self.post_json("/api/guard/model", &EmptyBody {}).await
    }

    /// GET `/api/extension-settings/:slug`
    pub async fn get_extension_settings(
        &self,
        slug: &str,
    ) -> Result<ExtensionSettingsSchema, ProtocolError> {
        let encoded_slug = percent_encode_segment(slug);
        self.get_json(&format!("/api/extension-settings/{encoded_slug}"))
            .await
    }

    /// PUT `/api/extension-settings/:slug`
    pub async fn put_extension_settings(
        &self,
        slug: &str,
        patch: Value,
    ) -> Result<ExtensionSettingsSchema, ProtocolError> {
        let encoded_slug = percent_encode_segment(slug);
        self.put_json(&format!("/api/extension-settings/{encoded_slug}"), &patch)
            .await
    }

    /// POST `/api/c/:id/extension-commands`
    pub async fn run_extension_command(
        &self,
        id: ConversationId,
        command_id: &str,
        args: &str,
        request_id: &str,
    ) -> Result<CommandReceipt, ProtocolError> {
        self.post_json(
            &format!("/api/c/{id}/extension-commands"),
            &RunExtensionCommandBody {
                command_id,
                args,
                request_id,
            },
        )
        .await
    }

    /// POST `/api/c/:id/extension-commands/:taskId/stop`
    pub async fn stop_extension_command(
        &self,
        id: ConversationId,
        task_id: u64,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{id}/extension-commands/{task_id}/stop"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/gallery/index` (with `X-Pocket: 1`)
    pub async fn gallery_index(
        &self,
        refresh: bool,
    ) -> Result<GalleryIndexResponse, ProtocolError> {
        let query: &[(&str, &str)] = if refresh { &[("refresh", "1")] } else { &[] };
        self.get_json_with_query_and_pocket_header("/api/x/gallery/index", query)
            .await
    }

    /// GET `/api/x/gallery/reach` (with `X-Pocket: 1`, extracts `.entries`)
    pub async fn gallery_reach(&self) -> Result<HashMap<String, Value>, ProtocolError> {
        let resp: GalleryReachResponse = self
            .get_json_with_pocket_header("/api/x/gallery/reach")
            .await?;
        Ok(resp.entries)
    }

    /// POST `/api/x/gallery/install/:name`
    pub async fn gallery_install(&self, name: &str, pin: &str) -> Result<Value, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.post_json(
            &format!("/api/x/gallery/install/{encoded_name}"),
            &GalleryPinBody { pin },
        )
        .await
    }

    /// GET `/api/x/gallery/update/:name` (with `X-Pocket: 1`)
    pub async fn gallery_update_preview(
        &self,
        name: &str,
    ) -> Result<GalleryUpdatePreview, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.get_json_with_pocket_header(&format!("/api/x/gallery/update/{encoded_name}"))
            .await
    }

    /// POST `/api/x/gallery/update/:name`
    pub async fn gallery_update_apply(
        &self,
        name: &str,
        pin: &str,
        enabled: bool,
    ) -> Result<Value, ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        self.post_json(
            &format!("/api/x/gallery/update/{encoded_name}"),
            &GalleryUpdateBody { pin, enabled },
        )
        .await
    }

    /// POST `/api/x/gallery/uninstall/:name`
    pub async fn gallery_uninstall(&self, name: &str) -> Result<(), ProtocolError> {
        let encoded_name = percent_encode_segment(name);
        let _: Value = self
            .post_json(
                &format!("/api/x/gallery/uninstall/{encoded_name}"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// POST `/api/c/:id/surfaces/:surfaceId/act`
    pub async fn act_surface(
        &self,
        id: ConversationId,
        surface_id: &str,
        pv: u64,
        set: Option<HashMap<String, Value>>,
        event: Option<&str>,
    ) -> Result<SurfaceActResponse, ProtocolError> {
        let encoded_surface = percent_encode_segment(surface_id);
        self.post_json(
            &format!("/api/c/{id}/surfaces/{encoded_surface}/act"),
            &SurfaceActBody { pv, set, event },
        )
        .await
    }

    // ─── 100% Web Parity Endpoints (Subagents, Worktree, History, Export,
    //     Uploads, Media, Browser Frames/Input, Invites, Users, Desktop Theme,
    //     Artifacts/Shares, Folders & Built-in Extensions) ───────────────────

    /// POST `/api/c/:id/dismiss`
    pub async fn dismiss_subagent(
        &self,
        conv_id: ConversationId,
        at: u64,
    ) -> Result<Value, ProtocolError> {
        self.post_json(&format!("/api/c/{conv_id}/dismiss"), &DismissSubagentBody { at })
            .await
    }

    /// POST `/api/c/:id/hidden`
    pub async fn set_subagent_hidden(
        &self,
        conv_id: ConversationId,
        hidden: bool,
        at: Option<u64>,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{conv_id}/hidden"),
                &HideSubagentBody { hidden, at },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/c/:id/worktree-preview` or `/api/worktree-preview?cwd=...`
    pub async fn get_worktree_preview(
        &self,
        conv_id: Option<ConversationId>,
        cwd: Option<&str>,
    ) -> Result<WorktreePreview, ProtocolError> {
        if let Some(id) = conv_id {
            self.get_json(&format!("/api/c/{id}/worktree-preview")).await
        } else {
            let mut query: Vec<(&str, &str)> = Vec::new();
            if let Some(c) = cwd {
                query.push(("cwd", c));
            }
            self.get_json_with_query("/api/worktree-preview", &query, true)
                .await
        }
    }

    /// GET `/api/c/:id/history` (accepts both server JSON array `ClientEntry[]` and object page shape)
    pub async fn load_history(
        &self,
        conv_id: ConversationId,
        before: Option<u64>,
        around: Option<u64>,
        until: Option<u64>,
    ) -> Result<HistoryPageResponse, ProtocolError> {
        let before_s = before.map(|v| v.to_string());
        let around_s = around.map(|v| v.to_string());
        let until_s = until.map(|v| v.to_string());
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(ref b) = before_s {
            query.push(("before", b.as_str()));
        }
        if let Some(ref a) = around_s {
            query.push(("around", a.as_str()));
        }
        if let Some(ref u) = until_s {
            query.push(("until", u.as_str()));
        }
        let val: Value = self
            .get_json_with_query(&format!("/api/c/{conv_id}/history"), &query, true)
            .await?;
        if val.is_array() {
            let entries: Vec<ClientEntry> = serde_json::from_value(val)?;
            let next_before = entries.first().map(ClientEntry::id);
            let has_more = entries.len() >= 400;
            Ok(HistoryPageResponse {
                entries,
                has_more,
                next_before,
                extra: HashMap::new(),
            })
        } else {
            Ok(serde_json::from_value(val)?)
        }
    }

    /// GET `/api/c/:id/export`
    pub async fn export_markdown(&self, conv_id: ConversationId) -> Result<String, ProtocolError> {
        self.get_text(&format!("/api/c/{conv_id}/export")).await
    }

    /// POST `/api/c/:id/upload?name=...` (raw binary body, `Content-Type`, `X-Pocket: 1`)
    pub async fn upload_attachment(
        &self,
        conv_id: ConversationId,
        filename: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadedAttachment, ProtocolError> {
        let url = self.build_url(&format!("/api/c/{conv_id}/upload"), &[("name", filename)])?;
        let headers = self.auth_headers(true, true);
        let resp = self
            .http
            .post(url)
            .headers(headers)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let text = resp.text().await.unwrap_or_default();
            let message = extract_error_message(&text)
                .or_else(|| {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        status.canonical_reason().map(str::to_string)
                    } else {
                        Some(trimmed.to_string())
                    }
                })
                .unwrap_or_else(|| format!("HTTP {status_code}"));
            return Err(ProtocolError::Api {
                status: status_code,
                message,
            });
        }
        let body = resp.bytes().await?;
        Ok(serde_json::from_slice(&body)?)
    }

    /// GET `/api/c/:id/image/:entryId/:index`
    pub async fn fetch_entry_image(
        &self,
        conv_id: ConversationId,
        entry_id: u64,
        index: usize,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(&format!("/api/c/{conv_id}/image/{entry_id}/{index}"), &[])
            .await
    }

    /// GET `/api/c/:id/file?path=...`
    pub async fn fetch_session_file_bytes(
        &self,
        conv_id: ConversationId,
        path: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(&format!("/api/c/{conv_id}/file"), &[("path", path)])
            .await
    }

    /// GET `/api/c/:id/browser/frame?after=...`
    pub async fn fetch_browser_frame(
        &self,
        conv_id: ConversationId,
        after_seq: u64,
    ) -> Result<BrowserFramePoll, ProtocolError> {
        let after_str = after_seq.to_string();
        let url = self.build_url(
            &format!("/api/c/{conv_id}/browser/frame"),
            &[("after", after_str.as_str())],
        )?;
        let resp = self
            .send_request(Method::GET, url, true, false, None)
            .await?;
        if resp.status().as_u16() == 204 {
            let closed = resp.headers().contains_key("x-closed");
            return Ok(BrowserFramePoll::NoChange { closed });
        }
        let parse_u64 = |name: &str| -> u64 {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let seq = parse_u64("x-seq");
        let width = parse_u64("x-width") as u32;
        let height = parse_u64("x-height") as u32;
        let jpeg = resp.bytes().await?.to_vec();
        Ok(BrowserFramePoll::Frame(BrowserFrameResult {
            seq,
            width,
            height,
            jpeg,
        }))
    }

    /// POST `/api/c/:id/browser/input`
    pub async fn send_browser_input(
        &self,
        conv_id: ConversationId,
        events: &[Value],
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                &format!("/api/c/{conv_id}/browser/input"),
                &BrowserInputBody { events },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/invite`
    pub async fn create_invite(
        &self,
        role: Option<&str>,
        session: Option<ConversationId>,
        minutes: Option<u32>,
    ) -> Result<InviteResponse, ProtocolError> {
        self.post_json(
            "/api/invite",
            &CreateInviteBody {
                role,
                session,
                minutes,
            },
        )
        .await
    }

    /// POST `/api/invite/cancel`
    pub async fn cancel_invite(&self, code: &str) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json("/api/invite/cancel", &CancelInviteBody { code })
            .await?;
        Ok(())
    }

    /// GET `/api/users`
    pub async fn list_users(&self) -> Result<Vec<UserSummary>, ProtocolError> {
        self.get_json("/api/users").await
    }

    /// POST `/api/users/:id`
    pub async fn update_user(
        &self,
        user_id: &str,
        patch: Value,
    ) -> Result<Vec<UserSummary>, ProtocolError> {
        let encoded_id = percent_encode_segment(user_id);
        self.post_json(&format!("/api/users/{encoded_id}"), &patch)
            .await
    }

    /// POST `/api/users/:id/remove`
    pub async fn remove_user(&self, user_id: &str) -> Result<(), ProtocolError> {
        let encoded_id = percent_encode_segment(user_id);
        let _: Value = self
            .post_json(&format!("/api/users/{encoded_id}/remove"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// GET `/api/theme`
    pub async fn get_desktop_theme(&self) -> Result<DesktopThemeResponse, ProtocolError> {
        self.get_json("/api/theme").await
    }

    /// GET `/a/:convId/:artifactId/:version`
    pub async fn get_artifact_content(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: &str,
    ) -> Result<String, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_ver = percent_encode_segment(version);
        self.get_text(&format!("/a/{conv_id}/{encoded_art}/{encoded_ver}"))
            .await
    }

    /// GET `/api/c/:id/shares`
    pub async fn get_shares(&self, conv_id: ConversationId) -> Result<SharesResponse, ProtocolError> {
        self.get_json(&format!("/api/c/{conv_id}/shares")).await
    }

    /// POST `/api/c/:id/shares`
    pub async fn create_share(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        hours: Option<u32>,
    ) -> Result<ShareView, ProtocolError> {
        self.post_json(
            &format!("/api/c/{conv_id}/shares"),
            &CreateShareBody {
                id: artifact_id,
                version,
                hours,
            },
        )
        .await
    }

    /// POST `/api/c/:id/shares/:token`
    pub async fn revoke_share(
        &self,
        conv_id: ConversationId,
        token: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_tok = percent_encode_segment(token);
        let _: Value = self
            .post_json(&format!("/api/c/{conv_id}/shares/{encoded_tok}"), &EmptyBody {})
            .await?;
        Ok(())
    }

    /// POST `/api/folder-favorites` (`{ path, starred }`)
    pub async fn set_folder_favorite(
        &self,
        path: &str,
        favorite: bool,
    ) -> Result<(), ProtocolError> {
        let _: Value = self
            .post_json(
                "/api/folder-favorites",
                &FolderFavoriteBody {
                    path,
                    starred: favorite,
                },
            )
            .await?;
        Ok(())
    }

    /// POST `/api/fs` (`{ path }`)
    pub async fn create_folder(&self, path: &str) -> Result<(), ProtocolError> {
        let _: Value = self.post_json("/api/fs", &PathBody { path }).await?;
        Ok(())
    }

    // ─── Built-in Extensions (`/api/x/*`, all with `X-Pocket: 1`) ──────────

    /// GET `/api/x/session-tags/tags`
    pub async fn get_session_tags(&self) -> Result<SessionTagsResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/session-tags/tags")
            .await
    }

    /// POST `/api/x/session-tags/tags`
    pub async fn update_session_tags(
        &self,
        ids: &[ConversationId],
        add: &[String],
        remove: &[String],
    ) -> Result<SessionTagsResponse, ProtocolError> {
        self.post_json(
            "/api/x/session-tags/tags",
            &UpdateSessionTagsBody { ids, add, remove },
        )
        .await
    }

    /// GET `/api/x/antigravity/runs/:convId`
    pub async fn get_agy_runs(
        &self,
        conv_id: ConversationId,
    ) -> Result<AgyRunsResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/antigravity/runs/{conv_id}"))
            .await
    }

    /// GET `/api/x/antigravity/runs/:convId/:runId/steps?since=...&gen=...&tail=...`
    pub async fn get_agy_steps(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        since: u64,
        r#gen: &str,
        tail: usize,
    ) -> Result<AgyStepsResponse, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        let since_str = since.to_string();
        let tail_str = tail.to_string();
        let mut query: Vec<(&str, &str)> = vec![("since", since_str.as_str())];
        if !r#gen.is_empty() {
            query.push(("gen", r#gen));
        }
        if tail > 0 {
            query.push(("tail", tail_str.as_str()));
        }
        self.get_json_with_query_and_pocket_header(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/steps"),
            &query,
        )
        .await
    }

    /// POST `/api/x/antigravity/runs/:convId/:runId/stop`
    pub async fn stop_agy_run(
        &self,
        conv_id: ConversationId,
        run_id: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        self.post_json(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/stop"),
            &EmptyBody {},
        )
        .await
    }

    /// POST `/api/x/antigravity/runs/:convId/:runId/steer`
    pub async fn steer_agy_run(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        message: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        let _: Value = self
            .post_json(
                &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/steer"),
                &SteerAgyRunBody { message },
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/antigravity/runs/:convId/:runId/diff?path=...`
    pub async fn get_agy_diff(
        &self,
        conv_id: ConversationId,
        run_id: &str,
        path: &str,
    ) -> Result<Value, ProtocolError> {
        let encoded_run = percent_encode_segment(run_id);
        self.get_json_with_query_and_pocket_header(
            &format!("/api/x/antigravity/runs/{conv_id}/{encoded_run}/diff"),
            &[("path", path)],
        )
        .await
    }

    /// GET `/api/x/ask-someone/questions/:convId`
    pub async fn get_ask_someone_questions(
        &self,
        conv_id: ConversationId,
    ) -> Result<AskSomeoneListResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/ask-someone/questions/{conv_id}"))
            .await
    }

    /// POST `/api/x/ask-someone/questions/:convId/:qid/link`
    pub async fn create_ask_someone_link(
        &self,
        conv_id: ConversationId,
        qid: &str,
        hours: u32,
    ) -> Result<Value, ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        self.post_json(
            &format!("/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/link"),
            &HoursBody { hours },
        )
        .await
    }

    /// DELETE `/api/x/ask-someone/questions/:convId/:qid/link`
    pub async fn delete_ask_someone_link(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/link"
            ))
            .await?;
        Ok(())
    }

    /// DELETE `/api/x/ask-someone/questions/:convId/:qid`
    pub async fn delete_ask_someone_question(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/ask-someone/questions/{conv_id}/{encoded_qid}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/ask-someone/questions/:convId/:qid/used`
    pub async fn mark_ask_someone_used(
        &self,
        conv_id: ConversationId,
        qid: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_qid = percent_encode_segment(qid);
        let _: Value = self
            .post_json(
                &format!("/api/x/ask-someone/questions/{conv_id}/{encoded_qid}/used"),
                &EmptyBody {},
            )
            .await?;
        Ok(())
    }

    /// GET `/api/x/updates/status`
    pub async fn get_updates_status(&self) -> Result<UpdatesStatus, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/updates/status")
            .await
    }

    /// POST `/api/x/updates/check`
    pub async fn check_updates(&self) -> Result<UpdatesStatus, ProtocolError> {
        self.post_json("/api/x/updates/check", &EmptyBody {}).await
    }

    /// POST `/api/x/updates/apply`
    pub async fn apply_updates(&self, confirm_warning: bool) -> Result<Value, ProtocolError> {
        self.post_json(
            "/api/x/updates/apply",
            &ApplyUpdatesBody { confirm_warning },
        )
        .await
    }

    /// POST `/api/x/session-cleanup/plan`
    pub async fn cleanup_plan(
        &self,
        ids: Option<&[ConversationId]>,
        older_than_days: Option<u32>,
    ) -> Result<CleanupPlanResponse, ProtocolError> {
        self.post_json(
            "/api/x/session-cleanup/plan",
            &CleanupPlanBody {
                ids,
                older_than_days,
            },
        )
        .await
    }

    /// POST `/api/x/session-cleanup/clean-up`
    pub async fn cleanup_worktrees(
        &self,
        ids: &[ConversationId],
    ) -> Result<Value, ProtocolError> {
        self.post_json("/api/x/session-cleanup/clean-up", &CleanupIdsBody { ids })
            .await
    }

    /// POST `/api/x/session-cleanup/remove`
    pub async fn cleanup_remove(
        &self,
        ids: &[ConversationId],
        async_mode: bool,
    ) -> Result<Value, ProtocolError> {
        self.post_json(
            "/api/x/session-cleanup/remove",
            &CleanupRemoveBody { ids, async_mode },
        )
        .await
    }

    /// GET `/api/x/session-cleanup/job`
    pub async fn cleanup_job(&self) -> Result<CleanupJobResponse, ProtocolError> {
        self.get_json_with_pocket_header("/api/x/session-cleanup/job")
            .await
    }

    // ─── Design Studio Extension (`/api/x/design/...`) ──────────────────────

    /// GET `/api/x/design/c/:id/artifacts`
    pub async fn get_design_artifacts(
        &self,
        conv_id: ConversationId,
    ) -> Result<Vec<DesignArtifactSummary>, ProtocolError> {
        let resp: DesignArtifactsResponse = self
            .get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/artifacts"))
            .await?;
        Ok(resp.artifacts)
    }

    /// GET `/api/x/design/c/:id/designs/:artifact`
    pub async fn get_design_detail(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
    ) -> Result<DesignDetailResponse, ProtocolError> {
        let encoded = percent_encode_segment(artifact_id);
        self.get_json_with_pocket_header(&format!(
            "/api/x/design/c/{conv_id}/designs/{encoded}"
        ))
        .await
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/comments`
    pub async fn add_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
        text: &str,
        selector: Option<&str>,
    ) -> Result<DesignComment, ProtocolError> {
        let encoded = percent_encode_segment(artifact_id);
        let sel = selector
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("body");
        let body = serde_json::json!({
            "version": version,
            "text": text,
            "target": {
                "selector": sel,
                "tag": "",
                "text": "",
                "html": "",
                "rect": { "x": 0, "y": 0, "width": 0, "height": 0 },
                "styles": {}
            }
        });
        let resp: DesignCommentResponse = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded}/comments"),
                &body,
            )
            .await?;
        Ok(resp.comment)
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/comments/:comment`
    pub async fn resolve_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        comment_id: &str,
        resolved: bool,
    ) -> Result<DesignComment, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_comment = percent_encode_segment(comment_id);
        let body = serde_json::json!({ "resolved": resolved });
        let resp: DesignCommentResponse = self
            .post_json(
                &format!(
                    "/api/x/design/c/{conv_id}/designs/{encoded_art}/comments/{encoded_comment}"
                ),
                &body,
            )
            .await?;
        Ok(resp.comment)
    }

    /// DELETE `/api/x/design/c/:id/designs/:artifact/comments/:comment`
    pub async fn delete_design_comment(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        comment_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_comment = percent_encode_segment(comment_id);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/design/c/{conv_id}/designs/{encoded_art}/comments/{encoded_comment}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/resolve`
    pub async fn resolve_design_comments_batch(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        ids: &[String],
    ) -> Result<Value, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({ "ids": ids });
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/resolve"),
            &body,
        )
        .await
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/tweaks`
    pub async fn save_design_tweaks(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        values: Option<Value>,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({ "values": values });
        let _: Value = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/tweaks"),
                &body,
            )
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/restore`
    pub async fn restore_design_version(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
    ) -> Result<u32, ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let key = Self::new_request_id();
        let body = serde_json::json!({ "version": version, "key": key });
        let resp: DesignRestoreResponse = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/restore"),
                &body,
            )
            .await?;
        Ok(resp.version)
    }

    /// POST `/api/x/design/c/:id/designs/:artifact/accepted`
    pub async fn accept_design_finding(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        finding_id: &str,
        rule: &str,
        message: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let body = serde_json::json!({
            "id": finding_id,
            "rule": rule,
            "message": message,
        });
        let _: Value = self
            .post_json(
                &format!("/api/x/design/c/{conv_id}/designs/{encoded_art}/accepted"),
                &body,
            )
            .await?;
        Ok(())
    }

    /// DELETE `/api/x/design/c/:id/designs/:artifact/accepted/:finding`
    pub async fn unaccept_design_finding(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        finding_id: &str,
    ) -> Result<(), ProtocolError> {
        let encoded_art = percent_encode_segment(artifact_id);
        let encoded_finding = percent_encode_segment(finding_id);
        let _: Value = self
            .delete_json(&format!(
                "/api/x/design/c/{conv_id}/designs/{encoded_art}/accepted/{encoded_finding}"
            ))
            .await?;
        Ok(())
    }

    /// POST `/api/x/design/c/:id/export`
    pub async fn export_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        format: &str,
        viewport: Option<&str>,
    ) -> Result<DesignExportResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        map.insert("format".to_string(), Value::String(format.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        self.post_json(&format!("/api/x/design/c/{conv_id}/export"), &Value::Object(map))
            .await
    }

    /// GET `/api/c/:id/download?path=<relative>` (raw file bytes, e.g. exported PNG/PDF/etc.)
    pub async fn download_session_file(
        &self,
        conv_id: ConversationId,
        relative_path: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.get_bytes_with_query(
            &format!("/api/c/{conv_id}/download"),
            &[("path", relative_path)],
        )
        .await
    }

    /// GET `/api/x/design/c/:id/system`
    pub async fn get_design_system(
        &self,
        conv_id: ConversationId,
    ) -> Result<DesignSystemResponse, ProtocolError> {
        self.get_json_with_pocket_header(&format!("/api/x/design/c/{conv_id}/system"))
            .await
    }

    /// POST `/api/x/design/c/:id/system/check`
    pub async fn check_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
    ) -> Result<DesignCheckResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(scheme) = color_scheme {
            map.insert(
                "colorScheme".to_string(),
                Value::String(scheme.to_string()),
            );
        }
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/system/check"),
            &Value::Object(map),
        )
        .await
    }

    /// POST `/api/x/design/c/:id/system/fix`
    pub async fn fix_design(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: Option<u32>,
        viewport: Option<&str>,
        color_scheme: Option<&str>,
    ) -> Result<DesignFixResponse, ProtocolError> {
        let mut map = serde_json::Map::new();
        map.insert("id".to_string(), Value::String(artifact_id.to_string()));
        map.insert("key".to_string(), Value::String(Self::new_request_id()));
        if let Some(v) = version {
            map.insert("version".to_string(), Value::Number(v.into()));
        }
        if let Some(vp) = viewport {
            map.insert("viewport".to_string(), Value::String(vp.to_string()));
        }
        if let Some(scheme) = color_scheme {
            map.insert(
                "colorScheme".to_string(),
                Value::String(scheme.to_string()),
            );
        }
        self.post_json(
            &format!("/api/x/design/c/{conv_id}/system/fix"),
            &Value::Object(map),
        )
        .await
    }
}

fn normalize_base_url(raw: &str) -> Result<String, ProtocolError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ProtocolError::InvalidUrl("URL is empty".to_string()));
    }

    let parsed = Url::parse(trimmed)
        .map_err(|e| ProtocolError::InvalidUrl(format!("{trimmed}: {e}")))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(ProtocolError::InvalidUrl(format!(
                "unsupported URL scheme '{other}'"
            )));
        }
    }

    if parsed.host_str().is_none() {
        return Err(ProtocolError::InvalidUrl(format!(
            "missing host in URL '{trimmed}'"
        )));
    }

    Ok(trimmed.to_string())
}

fn extract_error_message(body: &str) -> Option<String> {
    let parsed: ApiErrorBody = serde_json::from_str(body).ok()?;
    parsed
        .error
        .filter(|s| !s.trim().is_empty())
        .or_else(|| parsed.message.filter(|s| !s.trim().is_empty()))
}

/// Approval IDs may contain `/` (e.g. `<call>/<n>`), which the server expects as
/// separate path segments (`parts.slice(1).join("/")`). Encode each segment without
/// encoding the `/` separator itself.
fn encode_approval_path(approval_id: &str) -> String {
    approval_id
        .split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_base_url_strips_trailing_slash_and_validates() {
        let client = PocketClient::new("  http://127.0.0.1:8787///  ", "tok").unwrap();
        assert_eq!(client.base_url(), "http://127.0.0.1:8787");
        assert_eq!(client.token(), "tok");

        assert!(matches!(
            PocketClient::new("", "tok"),
            Err(ProtocolError::InvalidUrl(_))
        ));
        assert!(matches!(
            PocketClient::new("ftp://example.com", "tok"),
            Err(ProtocolError::InvalidUrl(_))
        ));
    }

    #[test]
    fn headers_attach_auth_and_x_pocket_for_mutating() {
        let client = PocketClient::new("http://127.0.0.1:8787", "secret").unwrap();
        let get_headers = client.auth_headers(true, false);
        assert_eq!(
            get_headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );
        assert!(get_headers.get("x-pocket").is_none());

        let post_headers = client.auth_headers(true, true);
        assert_eq!(
            post_headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );
        assert_eq!(
            post_headers.get("x-pocket").unwrap().to_str().unwrap(),
            "1"
        );

        let unauth_headers = client.auth_headers(false, false);
        assert!(unauth_headers.get(AUTHORIZATION).is_none());
    }

    #[test]
    fn approval_path_preserves_slashes() {
        assert_eq!(encode_approval_path("call_1/0"), "call_1/0");
        assert_eq!(encode_approval_path("call 1/a?b"), "call%201/a%3Fb");
    }

    async fn spawn_mock_once(response_json: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end;
            loop {
                let n = stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "unexpected EOF before headers");
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
            }
            let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let content_len: usize = headers_str
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            stream.write_all(resp.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
            String::from_utf8_lossy(&buf).to_string()
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn gallery_get_attaches_x_pocket_header_and_extracts_reach() {
        let (base, server) =
            spawn_mock_once(r#"{"entries":{"foo":{"pin":"abc","status":"ok"}}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();

        let reach = client.gallery_reach().await.unwrap();
        assert_eq!(reach["foo"]["pin"], "abc");

        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/gallery/reach HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("authorization: bearer tok\r\n"));
    }

    #[tokio::test]
    async fn gallery_index_refresh_query_and_header() {
        let (base, server) =
            spawn_mock_once(r#"{"address":"https://example.com","entries":[],"installed":[]}"#)
                .await;
        let client = PocketClient::new(base, "tok").unwrap();

        let idx = client.gallery_index(true).await.unwrap();
        assert_eq!(idx.address, "https://example.com");

        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/gallery/index?refresh=1 HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
    }

    #[tokio::test]
    async fn update_setting_and_auto_compact_and_budget_bodies() {
        // update_setting sends single-key object
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client
            .update_setting("worktreesEnabled", serde_json::json!(true))
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/settings HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"worktreesEnabled":true}"#));

        // set_model_auto_compact sends null when clearing tokens
        let (base, server) =
            spawn_mock_once(r#"{"modelAutoCompactAt":{"anthropic/claude":120000}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let map = client
            .set_model_auto_compact("anthropic/claude", None)
            .await
            .unwrap();
        assert_eq!(map.get("anthropic/claude"), Some(&120000));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/model-auto-compact HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"model":"anthropic/claude","tokens":null}"#));

        // set_session_budget sends null budget when clearing
        let (base, server) = spawn_mock_once(r#"{"total":1.5,"sessions":[],"people":[]}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let summary = client.set_session_budget(4, None).await.unwrap();
        assert_eq!(summary.total, Some(1.5));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/spend HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"session":4,"budget":null}"#));
    }

    #[tokio::test]
    async fn memory_approve_and_pip_and_browser_wrappers() {
        let (base, server) = spawn_mock_once(r#"{"id":"l1"}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let _ = client
            .approve_memory(3, "les 1", Some("remember this"), None, true)
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(
            raw_req.starts_with("POST /api/c/3/memory/les%201/approve?pending=all HTTP/1.1\r\n")
        );
        assert!(raw_req.ends_with(r#"{"text":"remember this"}"#));

        let (base, server) = spawn_mock_once(r#"{"pip":{"id":99,"busy":false}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let pip = client.toggle_pip("conn-1", true).await.unwrap().unwrap();
        assert_eq!(pip.id, 99);
        assert!(!pip.busy);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/pip HTTP/1.1\r\n"));

        let (base, server) =
            spawn_mock_once(r#"{"entries":[{"seq":1,"level":"error","text":"boom"}]}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let logs = client.get_browser_console(3).await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].text, "boom");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/c/3/browser/console HTTP/1.1\r\n"));
    }

    async fn spawn_mock_raw(
        status_line: &'static str,
        extra_headers: &'static str,
        body: &'static [u8],
    ) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end;
            loop {
                let n = stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "unexpected EOF before headers");
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
            }
            let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let content_len: usize = headers_str
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }

            let mut resp = format!(
                "HTTP/1.1 {status_line}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes();
            resp.extend_from_slice(body);
            stream.write_all(&resp).await.unwrap();
            let _ = stream.shutdown().await;
            buf
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn web_parity_endpoints_upload_browser_frame_history_and_extensions() {
        // 1. upload_attachment sends raw bytes + Content-Type + X-Pocket: 1
        let (base, server) = spawn_mock_once(
            r#"{"path":"/tmp/up/a.png","name":"a.png","mime":"image/png","size":4}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let up = client
            .upload_attachment(7, "my img.png", "image/png", vec![0x89, 0x50, 0x4E, 0x47])
            .await
            .unwrap();
        assert_eq!(up.path, "/tmp/up/a.png");
        assert_eq!(up.size, 4);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/c/7/upload?name=my+img.png HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("content-type: image/png\r\n"));

        // 2. fetch_browser_frame 200 with headers & 204 with x-closed
        let (base, server) = spawn_mock_raw(
            "200 OK",
            "Content-Type: image/jpeg\r\nx-seq: 42\r\nx-width: 1280\r\nx-height: 720\r\n",
            b"\xff\xd8\xff",
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        match client.fetch_browser_frame(5, 41).await.unwrap() {
            BrowserFramePoll::Frame(f) => {
                assert_eq!(f.seq, 42);
                assert_eq!(f.width, 1280);
                assert_eq!(f.height, 720);
                assert_eq!(f.jpeg, b"\xff\xd8\xff");
            }
            other => panic!("expected frame, got {other:?}"),
        }
        let raw = String::from_utf8_lossy(&server.await.unwrap()).to_string();
        assert!(raw.starts_with("GET /api/c/5/browser/frame?after=41 HTTP/1.1\r\n"));

        let (base, _server) = spawn_mock_raw("204 No Content", "x-closed: 1\r\n", b"").await;
        let client = PocketClient::new(base, "tok").unwrap();
        assert_eq!(
            client.fetch_browser_frame(5, 42).await.unwrap(),
            BrowserFramePoll::NoChange { closed: true }
        );

        // 3. load_history parses array response from pi-pocket server
        let (base, server) =
            spawn_mock_once(r#"[{"kind":"user","id":10,"text":"older"}]"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let page = client.load_history(9, Some(20), None, None).await.unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.next_before, Some(10));
        assert!(!page.has_more);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/c/9/history?before=20 HTTP/1.1\r\n"));

        // 4. respond_approval_with_values sends values map + source: "app"
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let mut vals = HashMap::new();
        vals.insert("choice".to_string(), "Yes".to_string());
        client
            .respond_approval_with_values("call_1/0", true, Some(vals))
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/approvals/call_1/0 HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""source":"app""#));
        assert!(raw_req.contains(r#""choice":"Yes""#));

        // 5. set_folder_favorite uses `{ path, starred }` and create_folder uses `/api/fs`
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client.set_folder_favorite("/tmp/proj", true).await.unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/folder-favorites HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"path":"/tmp/proj","starred":true}"#));

        // 6. Built-in extensions attach X-Pocket: 1 on GET and POST
        let (base, server) =
            spawn_mock_once(r#"{"tags":{"42":["urgent","backend"]}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let tags = client.get_session_tags().await.unwrap();
        assert_eq!(tags.tags["42"], vec!["urgent", "backend"]);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/session-tags/tags HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(
            r#"{"version":"0.36.1","installKind":"git","repository":"org/repo","beta":false,"available":true,"blockers":[],"cautions":[],"busy":0,"supervised":true,"rollback":true}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let status = client.get_updates_status().await.unwrap();
        assert_eq!(status.version, "0.36.1");
        assert!(status.available);
        assert_eq!(status.busy, 0);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/updates/status HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(r#"{"job":null}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let job = client.cleanup_job().await.unwrap();
        assert!(job.job.is_none());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/session-cleanup/job HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 7. get_background_output uses attempt_id string & chars query
        let (base, server) = spawn_mock_once(
            r#"{"text":"hello\n","from":0,"to":6,"skipped":0,"item":{"id":"000202","status":"exited","endedAt":1797539435747.1414}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let bg_out = client
            .get_background_output(1624775, "000202", None, Some(20_000))
            .await
            .unwrap();
        assert_eq!(bg_out.text, "hello\n");
        assert_eq!(bg_out.to, 6);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with(
            "GET /api/c/1624775/background/000202/output?chars=20000 HTTP/1.1\r\n"
        ));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 8. get_agy_diff attaches X-Pocket: 1 and URL-encodes path query
        let (base, server) = spawn_mock_once(
            r#"{"path":"src/main.rs","state":"modified","diff":"@@ -1 +1 @@\n-a\n+b\n","added":1,"removed":1,"clipped":false}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let diff = client
            .get_agy_diff(1624775, "000202", "src/main.rs")
            .await
            .unwrap();
        assert_eq!(diff["state"], "modified");
        assert_eq!(diff["added"], 1);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with(
            "GET /api/x/antigravity/runs/1624775/000202/diff?path=src%2Fmain.rs HTTP/1.1\r\n"
        ));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
    }

    #[tokio::test]
    async fn design_studio_routes_match_server_wire_contract() {
        // 1. GET artifacts
        let (base, server) = spawn_mock_once(
            r#"{"artifacts":[{"id":"landing","title":"Landing","kind":"page","versions":[{"version":1,"size":1200,"createdAt":1000}]}]}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let arts = client.get_design_artifacts(12).await.unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].id, "landing");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/artifacts HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 2. GET design detail
        let (base, server) = spawn_mock_once(r#"{"comments":[],"tweaks":null,"accepted":{}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let detail = client.get_design_detail(12, "hero page").await.unwrap();
        assert!(detail.comments.is_empty());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/designs/hero%20page HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 3. POST add comment defaults empty selector to "body"
        let (base, server) = spawn_mock_once(
            r#"{"comment":{"id":"c1","version":1,"text":"Fix spacing","by":"u1","byName":"You","at":100,"target":{"selector":"body"}}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let c = client
            .add_design_comment(12, "landing", 1, "Fix spacing", Some("  "))
            .await
            .unwrap();
        assert_eq!(c.id, "c1");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/comments HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""selector":"body""#));

        // 4. POST resolve comment + DELETE comment
        let (base, server) = spawn_mock_once(
            r#"{"comment":{"id":"c1","version":1,"text":"Fix spacing","by":"u1","byName":"You","at":100,"resolved":{"by":"u1","at":200},"target":{"selector":"body"}}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let c = client
            .resolve_design_comment(12, "landing", "c1", true)
            .await
            .unwrap();
        assert!(c.is_resolved());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/comments/c1 HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"resolved":true}"#));

        let (base, server) = spawn_mock_once(r#"{}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client.delete_design_comment(12, "landing", "c1").await.unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("DELETE /api/x/design/c/12/designs/landing/comments/c1 HTTP/1.1\r\n"));

        // 5. POST restore version includes key
        let (base, server) = spawn_mock_once(r#"{"version":3}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let ver = client.restore_design_version(12, "landing", 1).await.unwrap();
        assert_eq!(ver, 3);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/restore HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""version":1"#));
        assert!(raw_req.contains(r#""key":""#));

        // 6. POST export + GET download
        let (base, server) = spawn_mock_once(
            r#"{"path":"/tmp/exports/landing.png","relative":"exports/landing.png","name":"landing.png","size":1024}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let exp = client
            .export_design(12, "landing", Some(2), "png", Some("desktop"))
            .await
            .unwrap();
        assert_eq!(exp.relative, "exports/landing.png");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/export HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""format":"png""#));
        assert!(raw_req.contains(r#""viewport":"desktop""#));

        let (base, server) =
            spawn_mock_raw("200 OK", "Content-Type: image/png\r\n", b"\x89PNG\r\n").await;
        let client = PocketClient::new(base, "tok").unwrap();
        let bytes = client
            .download_session_file(12, "exports/landing.png")
            .await
            .unwrap();
        assert_eq!(bytes, b"\x89PNG\r\n");
        let raw = String::from_utf8_lossy(&server.await.unwrap()).to_string();
        assert!(raw.starts_with("GET /api/c/12/download?path=exports%2Flanding.png HTTP/1.1\r\n"));

        // 7. GET system & POST system/check
        let (base, server) = spawn_mock_once(r#"{"system":null,"legacy":2048}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let sys = client.get_design_system(12).await.unwrap();
        assert!(!sys.exists());
        assert_eq!(sys.legacy, Some(2048));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/system HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(
            r#"{"id":"landing","version":2,"report":{"findings":[],"accepted":[],"summary":{"errors":0,"warnings":0,"elements":10},"withoutSystem":true}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let check = client
            .check_design(12, "landing", Some(2), Some("mobile"), Some("light"))
            .await
            .unwrap();
        assert_eq!(check.version, 2);
        assert!(check.report.without_system);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/system/check HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""viewport":"mobile""#));
        assert!(raw_req.contains(r#""colorScheme":"light""#));
    }
}
