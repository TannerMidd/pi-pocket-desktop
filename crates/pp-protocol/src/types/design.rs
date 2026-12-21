use super::*;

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

#[derive(Clone, Debug, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignRenderRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tweaks: Option<Value>,
    pub viewport: String,
    pub scale: f32,
    pub color_scheme: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    pub full_page: bool,
    pub check: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct DesignPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignFrameInfo {
    pub css_width: u32,
    pub css_height: u32,
    pub width: u32,
    pub height: u32,
    pub mime: String,
    pub encoding: String,
    pub bytes: usize,
    pub data: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignSnapshot {
    pub render_key: String,
    pub revision: String,
    pub frame: DesignFrameInfo,
    pub scroll: DesignPoint,
    // Visual commands omit the probe and diagnostics, but always return a frame.
    #[serde(default)]
    pub geometry: Vec<DesignCommentTarget>,
    #[serde(default)]
    pub text_blocks: Vec<DesignCommentTarget>,
    pub deck: Option<Value>,
    pub check: Option<DesignCheckReport>,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub failed_requests: Vec<String>,
    pub artifact: Option<Value>,
    pub component: Option<Value>,
    #[serde(default)]
    pub geometry_truncated: bool,
    #[serde(default)]
    pub text_blocks_truncated: bool,
}

/// Create and poll carry session metadata; commands carry a result instead.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignSessionFrame {
    #[serde(default)]
    pub session_id: String,
    pub seq: u64,
    #[serde(default)]
    pub capabilities: String,
    #[serde(flatten)]
    pub snapshot: DesignSnapshot,
    #[serde(default)]
    pub result: Value,
}

/// The JSON envelope of one render-session SSE event, with the type-specific fields in `payload`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignSessionEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub session_id: String,
    pub seq: u64,
    pub revision: String,
    pub render_key: String,
    pub at: u64,
    #[serde(flatten)]
    pub payload: Value,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignHit {
    pub render_key: String,
    pub revision: String,
    pub point: DesignPoint,
    pub scroll: DesignPoint,
    pub target: Option<DesignCommentTarget>,
    pub text_block: Option<DesignCommentTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCommentTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default)]
    pub rect: Option<Value>,
    #[serde(default)]
    pub elements: Vec<Value>,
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
pub struct DesignCheckViewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckReport {
    #[serde(default)]
    pub viewport: Option<DesignCheckViewport>,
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

/// A token value to set in one mode of the design system.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignTokenSet {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub value: Value,
}

/// A token in one mode: its value goes back to the base value.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignTokenRef {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub token: String,
}

fn serialize_design_modes<S: serde::Serializer>(
    modes: &Option<HashMap<String, bool>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;

    let empty = HashMap::new();
    let modes = modes.as_ref().unwrap_or(&empty);
    let mut map = serializer.serialize_map(Some(modes.len()))?;
    for (name, add) in modes {
        if *add {
            map.serialize_entry(name, &serde_json::Map::new())?;
        } else {
            map.serialize_entry(name, &Value::Null)?;
        }
    }
    map.end()
}

/// The body of `POST /api/x/design/c/:id/system`. Empty parts are not sent.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemChange {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub set: Vec<DesignTokenSet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<Vec<DesignTokenRef>>,
    /// Modes to add (`true`, sent as `{}`) or remove (`false`, sent as `null`).
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_design_modes"
    )]
    pub modes: Option<HashMap<String, bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidelines: Option<String>,
    /// The `revision` the change is based on: the server refuses it (409) when the system changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
}

/// The answer of `POST /api/x/design/c/:id/system`: the saved system, or why it was refused.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemSaveResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub system: Option<DesignSystemData>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub problems: Vec<DesignSystemProblem>,
}

/// `POST /api/x/design/c/:id/system/docs`: the artifact that shows the system's documentation.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemDocsResponse {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: u32,
}

/// `POST /api/x/design/c/:id/system/export`: a zip of the compiled tokens in the session's folder.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignSystemExportResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub relative: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
}
