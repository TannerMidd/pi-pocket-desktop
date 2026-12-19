use super::*;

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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
    /// Login method (`oauth` or `api_key`) reported by the server on `done` (`ok: false`).
    #[serde(default)]
    pub login_type: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct UsageHold {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub until: u64,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct UsageModelHold {
    #[serde(default)]
    pub model_id: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub until: u64,
    #[serde(default)]
    pub reason: String,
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
    #[serde(default)]
    pub held: Option<UsageHold>,
    #[serde(default)]
    pub model_holds: Vec<UsageModelHold>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageSnapshot {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub providers: Vec<UsageProvider>,
}

/// Response from `POST /api/usage/refresh` (`UsageRefreshResult` in `src/server/usage.ts`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageRefreshResult {
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub providers: Vec<UsageProvider>,
    #[serde(default)]
    pub refreshed: Vec<String>,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub cooldown_ms: u64,
    #[serde(default)]
    pub failed: Vec<String>,
}

impl UsageRefreshResult {
    pub fn snapshot(&self) -> UsageSnapshot {
        UsageSnapshot {
            at: self.at,
            providers: self.providers.clone(),
        }
    }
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
pub struct SpendTeamMemberRow {
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub spent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendTeamRow {
    pub lead: ConversationId,
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub members: Vec<SpendTeamMemberRow>,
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
    pub teams: Vec<SpendTeamRow>,
    #[serde(default)]
    pub people: Vec<SpendPersonRow>,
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

// ── area: protocol ──

/// The server's themes (`GET /api/themes`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThemesResponse {
    #[serde(default)]
    pub themes: Vec<ThemeInfo>,
}

/// Where to edit a theme with Pi (`GET /api/themes/:id/edit`): its folder and a first message.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEditDraft {
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub draft: String,
}

/// A theme's fonts to save (`PUT /api/themes/:id/fonts`). Each field has 3 states, as the web app
/// sends them: `None` is left out (the server keeps what it saved), `Some(None)` is `null` (back to
/// the theme's own), and `Some(Some(value))` sets the value.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeFontsChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sans: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mono: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ligatures: Option<Option<bool>>,
}

/// The local Pulse Nano classifier (`/api/classifier/local`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalClassifierStatus {
    #[serde(default)]
    pub spec: String,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub runtime_available: bool,
    /// `ready`, `missing`, `downloading`, `failed`, or `unavailable`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub update_available: Option<bool>,
    #[serde(default)]
    pub backbone: Option<String>,
    #[serde(default)]
    pub size_mb: Option<f64>,
    #[serde(default)]
    pub detail: String,
}

/// A provider catalog that failed during a model refresh.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelRefreshError {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub message: String,
}

/// What a model refresh found (`POST /api/models/refresh`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelRefreshResult {
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    #[serde(default)]
    pub total: u32,
    /// The server could not reach the network.
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub errors: Vec<ModelRefreshError>,
}

/// A thinking level of a custom model, and what it sends the endpoint (`off` can send `""`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingTier {
    pub level: String,
    #[serde(default)]
    pub value: String,
}

/// A model's price in dollars per million tokens.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelPrice {
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
}

/// A custom provider's model as the server reads it back (`models` of a custom provider).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomModelInfo {
    pub id: String,
    #[serde(default)]
    pub images: bool,
    /// The levels it thinks at; none when it does not think.
    #[serde(default)]
    pub thinking: Option<Vec<ThinkingTier>>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub cost: Option<ModelPrice>,
}

impl CustomProviderRow {
    /// The provider's models, typed. A model the server sends in another shape is left out.
    pub fn model_infos(&self) -> Vec<CustomModelInfo> {
        self.models
            .iter()
            .filter_map(|model| serde_json::from_value(model.clone()).ok())
            .collect()
    }
}

/// A model to save on a custom provider. A field of `None` is left out: on a change the server keeps it as it
/// was; `Some(None)` sends `null` (Pi's default, or "does not think", or "costs nothing").
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomModelInput {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<Option<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<Option<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<Option<Vec<ThinkingTier>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<Option<ModelPrice>>,
}

/// A custom provider to make (`POST /api/custom-providers`) or change (`PUT /api/custom-providers/:id`).
/// On a change, a field of `None` keeps what the provider has; `api_key` is write-only.
#[derive(Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CustomProviderInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<CustomModelInput>>,
}

impl std::fmt::Debug for CustomProviderInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomProviderInput")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("no_key", &self.no_key)
            .field("models", &self.models)
            .finish()
    }
}

/// A model an endpoint lists (`POST /api/custom-providers/discover`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ListedModel {
    pub id: String,
    /// A vLLM server's `max_model_len`.
    #[serde(default)]
    pub context_window: Option<u64>,
}
