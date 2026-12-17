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
