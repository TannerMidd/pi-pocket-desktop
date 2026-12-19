//! Antigravity (`agy`) run viewer state and step merging.

use pp_protocol::types::{
    AgyAgent, AgyAgentsResponse, AgyModel, AgyModelsResponse, AgyStepsResponse, ConversationId,
    ExtensionSettingsSchema,
};
use pp_state::AppAction;
use rune::TextEdit;
use serde_json::{Map, Number, Value};

use super::DesktopState;
use crate::worker::BackendCommand;

/// The Antigravity extension's settings slug on the server (`pocket-antigravity.ts`).
pub const AGY_SETTINGS_SLUG: &str = "antigravity";
/// The custom value of the model and agent pickers (`web/sheets/antigravity` `CUSTOM`).
pub const AGY_CUSTOM: &str = "__custom__";


/// Viewer state for inspecting and steering an Antigravity (`agy`) run.
#[derive(Debug, Clone)]
pub struct AgyRunViewerState {
    pub conv_id: ConversationId,
    pub run_id: String,
    pub steps: Option<AgyStepsResponse>,
    pub raw_mode: bool,
    pub raw_output: Option<String>,
    pub steer_draft: String,
}

/// Merges an incoming [`AgyStepsResponse`] into an existing viewer snapshot.
/// When `incoming.fresh` is `true` (or the generation changed / no snapshot exists yet),
/// replaces the step list cleanly; otherwise updates matching steps by `key`, appends
/// new ones, and keeps steps ordered by `seq`.
pub fn merge_agy_steps_response(
    slot: &mut Option<AgyStepsResponse>,
    mut incoming: AgyStepsResponse,
) {
    let replace = incoming.fresh
        || slot
            .as_ref()
            .is_none_or(|prev| !incoming.r#gen.is_empty() && prev.r#gen != incoming.r#gen);

    if replace {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    }

    let Some(prev) = slot.as_mut() else {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    };

    for step in incoming.steps {
        let key = step.get("key").and_then(serde_json::Value::as_str);
        if let Some(k) = key
            && let Some(existing) = prev
                .steps
                .iter_mut()
                .find(|s| s.get("key").and_then(serde_json::Value::as_str) == Some(k))
        {
            *existing = step;
        } else {
            prev.steps.push(step);
        }
    }
    sort_agy_steps(&mut prev.steps);

    prev.r#gen = incoming.r#gen;
    prev.rev = incoming.rev;
    prev.fresh = false;
    prev.more = incoming.more;
    prev.gone = incoming.gone;
    if incoming.earlier.is_some() {
        prev.earlier = incoming.earlier;
    }
    if incoming.brief.is_some() {
        prev.brief = incoming.brief;
    }
    prev.meta = incoming.meta;
    prev.steer = incoming.steer;
    prev.steers = incoming.steers;
    prev.run = incoming.run;
}

fn sort_agy_steps(steps: &mut [serde_json::Value]) {
    steps.sort_by_key(|s| {
        s.get("seq")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::MAX)
    });
}

pub(super) fn format_agy_diff_value(diff: &serde_json::Value) -> String {
    let state = diff
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match state {
        "clean" => "#info:No changes against HEAD.".to_string(),
        "missing" => "#info:The file is not there now.".to_string(),
        "no-git" => "#info:Not a git repository.".to_string(),
        _ => {
            let text = diff
                .get("diff")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if text.trim().is_empty() {
                "#info:No diff available.".to_string()
            } else {
                text.to_string()
            }
        }
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyInvalidField {
    Limit,
    Compact,
    Binary,
}

/// State of the owner-wide Antigravity defaults sheet (`web/sheets/antigravity` defaults editor).
#[derive(Debug, Clone)]
pub struct AgyDefaultsState {
    pub loaded: bool,
    pub loading: bool,
    pub catalogs_loaded: bool,
    pub saving: bool,
    pub saved: bool,
    pub error: Option<String>,
    pub invalid: Option<(AgyInvalidField, String)>,
    pub models: Vec<AgyModel>,
    pub agents: Vec<AgyAgent>,
    pub models_error: Option<String>,
    pub agents_error: Option<String>,
    pub background_enabled: bool,
    pub model_family: String,
    pub model_variant: String,
    pub custom_model_edit: Box<TextEdit>,
    pub effort: String,
    pub agent_choice: String,
    pub custom_agent_edit: Box<TextEdit>,
    pub worker: bool,
    pub mode: String,
    pub sandbox: bool,
    pub approve: bool,
    pub time_limit_edit: Box<TextEdit>,
    pub auto_compact_edit: Box<TextEdit>,
    pub binary_edit: Box<TextEdit>,
}

impl Default for AgyDefaultsState {
    fn default() -> Self {
        Self {
            loaded: false,
            loading: false,
            catalogs_loaded: false,
            saving: false,
            saved: false,
            error: None,
            invalid: None,
            models: Vec::new(),
            agents: Vec::new(),
            models_error: None,
            agents_error: None,
            background_enabled: true,
            model_family: String::new(),
            model_variant: String::new(),
            custom_model_edit: Box::default(),
            effort: "default".into(),
            agent_choice: String::new(),
            custom_agent_edit: Box::default(),
            worker: false,
            mode: "plan".into(),
            sandbox: true,
            approve: true,
            time_limit_edit: Box::default(),
            auto_compact_edit: Box::default(),
            binary_edit: Box::default(),
        }
    }
}

/// Models by family, in catalog order; thinking variants keep the web's order.
#[derive(Debug, Clone)]
pub struct AgyModelGroup {
    pub family: String,
    pub orchestrator: bool,
    pub models: Vec<AgyModel>,
}

const AGY_VARIANT_ORDER: &[&str] = &["low", "medium", "high", "xhigh", "extra", "max"];

pub fn agy_model_groups(models: &[AgyModel]) -> Vec<AgyModelGroup> {
    let mut groups: Vec<AgyModelGroup> = Vec::new();
    for item in models {
        let family = if !item.family.is_empty() {
            item.family.clone()
        } else if !item.label.is_empty() {
            item.label.clone()
        } else {
            item.id.clone()
        };
        if let Some(group) = groups.iter_mut().find(|g| g.family == family) {
            group.models.push(item.clone());
        } else {
            groups.push(AgyModelGroup {
                family,
                orchestrator: item.orchestrator,
                models: vec![item.clone()],
            });
        }
    }
    for group in &mut groups {
        let has_thinking = group.models.len() > 1
            && group.models.iter().all(|item| {
                AGY_VARIANT_ORDER
                    .iter()
                    .any(|v| item.variant.eq_ignore_ascii_case(v))
            });
        if has_thinking {
            group.models.sort_by_key(|item| {
                AGY_VARIANT_ORDER
                    .iter()
                    .position(|v| item.variant.eq_ignore_ascii_case(v))
                    .unwrap_or(usize::MAX)
            });
        }
    }
    groups
}

pub fn agy_is_orchestrator(model: &str, models: &[AgyModel]) -> bool {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(item) = models.iter().find(|m| m.id == trimmed) {
        return item.orchestrator;
    }
    let lower = trimmed.to_ascii_lowercase();
    let starts_with_work = |prefix: &str| -> bool {
        lower
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', ' ', '(']))
    };
    starts_with_work("gemini-pro-orchestrator") || starts_with_work("orchestrator")
}

pub fn agy_has_baked_effort(model: &str, models: &[AgyModel]) -> bool {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(item) = models.iter().find(|m| m.id == trimmed) {
        return item.baked_effort || item.orchestrator;
    }
    if agy_is_orchestrator(trimmed, models) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    ["-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

#[derive(Debug, Clone)]
struct AgySavedValues {
    model: String,
    effort: String,
    agent: String,
    worker: bool,
    mode: String,
    sandbox: bool,
    approve: bool,
    limit: f64,
    auto_compact: String,
    binary: String,
}

fn schema_value<'a>(schema: Option<&'a ExtensionSettingsSchema>, name: &str) -> Option<&'a Value> {
    let schema = schema?;
    schema
        .values
        .get(name)
        .or_else(|| {
            schema
                .fields
                .iter()
                .find(|f| f.name == name)
                .and_then(|f| f.default.as_ref())
        })
}

fn schema_string(schema: Option<&ExtensionSettingsSchema>, name: &str, default: &str) -> String {
    schema_value(schema, name)
        .and_then(Value::as_str)
        .unwrap_or(default)
        .to_string()
}

fn schema_bool(schema: Option<&ExtensionSettingsSchema>, name: &str, default: bool) -> bool {
    schema_value(schema, name)
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn schema_number(schema: Option<&ExtensionSettingsSchema>, name: &str, default: f64) -> f64 {
    schema_value(schema, name)
        .and_then(Value::as_f64)
        .unwrap_or(default)
}

impl AgySavedValues {
    fn from_schema(schema: Option<&ExtensionSettingsSchema>) -> Self {
        Self {
            model: schema_string(schema, "model", "").trim().to_string(),
            effort: schema_string(schema, "effort", "default"),
            agent: schema_string(schema, "agent", "").trim().to_string(),
            worker: schema_bool(schema, "worker", false),
            mode: schema_string(schema, "mode", "plan"),
            sandbox: schema_bool(schema, "sandbox", true),
            approve: schema_bool(schema, "approve", true),
            limit: schema_number(schema, "timeLimitMinutes", 30.0),
            auto_compact: schema_string(schema, "autoCompact", "").trim().to_string(),
            binary: schema_string(schema, "binary", "").trim().to_string(),
        }
    }
}

fn format_limit(limit: f64) -> String {
    if limit.fract() == 0.0 {
        format!("{}", limit as i64)
    } else {
        format!("{limit}")
    }
}

impl AgyDefaultsState {
    pub fn effective_model(&self) -> String {
        if self.model_family.is_empty() {
            return String::new();
        }
        if self.model_family == AGY_CUSTOM {
            return self.custom_model_edit.text.trim().to_string();
        }
        if !self.model_variant.is_empty() {
            return self.model_variant.clone();
        }
        let groups = agy_model_groups(&self.models);
        groups
            .iter()
            .find(|g| g.family == self.model_family)
            .and_then(|g| g.models.first())
            .map(|m| m.id.clone())
            .unwrap_or_default()
    }

    pub fn effective_agent(&self) -> String {
        if self.agent_choice.is_empty() {
            return String::new();
        }
        if self.agent_choice == AGY_CUSTOM {
            return self.custom_agent_edit.text.trim().to_string();
        }
        self.agent_choice.clone()
    }

    pub fn parsed_limit(&self) -> f64 {
        let trimmed = self.time_limit_edit.text.trim();
        if trimmed.is_empty() {
            return 30.0;
        }
        trimmed.parse::<f64>().unwrap_or(f64::NAN)
    }

    pub fn apply_model_selection(&mut self, model: &str) {
        if model.is_empty() {
            self.model_family.clear();
            self.model_variant.clear();
            self.custom_model_edit.replace_text("");
            return;
        }
        if let Some(matched) = self.models.iter().find(|m| m.id == model) {
            self.model_family = if !matched.family.is_empty() {
                matched.family.clone()
            } else if !matched.label.is_empty() {
                matched.label.clone()
            } else {
                matched.id.clone()
            };
            self.model_variant = matched.id.clone();
            self.custom_model_edit.replace_text("");
        } else {
            self.model_family = AGY_CUSTOM.to_string();
            self.model_variant.clear();
            self.custom_model_edit.replace_text(model);
        }
    }

    pub fn apply_agent_selection(&mut self, agent: &str) {
        if agent.is_empty() {
            self.agent_choice.clear();
            self.custom_agent_edit.replace_text("");
        } else if self.agents.iter().any(|a| a.id == agent) {
            self.agent_choice = agent.to_string();
            self.custom_agent_edit.replace_text("");
        } else {
            self.agent_choice = AGY_CUSTOM.to_string();
            self.custom_agent_edit.replace_text(agent);
        }
    }

    fn apply_schema(&mut self, schema: Option<&ExtensionSettingsSchema>) {
        let saved = AgySavedValues::from_schema(schema);
        self.apply_model_selection(&saved.model);
        self.effort = if saved.effort.is_empty() {
            "default".to_string()
        } else {
            saved.effort.clone()
        };
        self.apply_agent_selection(&saved.agent);
        self.worker = saved.worker;
        self.mode = saved.mode;
        self.sandbox = saved.sandbox;
        self.approve = saved.approve;
        self.time_limit_edit
            .replace_text(&format_limit(saved.limit));
        self.auto_compact_edit.replace_text(&saved.auto_compact);
        self.binary_edit.replace_text(&saved.binary);
        self.loaded = true;
        self.saved = false;
    }

    pub fn is_dirty(&self, schema: &ExtensionSettingsSchema) -> bool {
        let saved = AgySavedValues::from_schema(Some(schema));
        let model = self.effective_model();
        let baked = agy_has_baked_effort(&model, &self.models);
        model != saved.model
            || (!baked && self.effort != saved.effort)
            || self.effective_agent() != saved.agent
            || self.worker != saved.worker
            || self.mode != saved.mode
            || self.sandbox != saved.sandbox
            || self.approve != saved.approve
            || self.parsed_limit() != saved.limit
            || self.auto_compact_edit.text.trim() != saved.auto_compact
            || self.binary_edit.text.trim() != saved.binary
    }

    pub fn active_group(&self) -> Option<AgyModelGroup> {
        agy_model_groups(&self.models)
            .into_iter()
            .find(|g| g.family == self.model_family)
    }

    pub fn selected_agent(&self) -> Option<AgyAgent> {
        if self.agent_choice.is_empty() || self.agent_choice == AGY_CUSTOM {
            return None;
        }
        self.agents
            .iter()
            .find(|a| a.id == self.agent_choice)
            .cloned()
    }
}

/// Mirrors `validateAutoCompact` in `web/sheets/antigravity`.
pub fn validate_agy_auto_compact(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, ',' | '_') && !c.is_whitespace())
        .collect();
    if clean.is_empty() {
        return None;
    }
    if let Some(pct) = clean.strip_suffix('%') {
        let value = pct.parse::<f64>().ok()?;
        if pct.chars().all(|c| c.is_ascii_digit()) && (20.0..=100.0).contains(&value) {
            return None;
        }
        return Some("Auto-compact percentage must be between 20% and 100%.".into());
    }
    let lower = clean.to_ascii_lowercase();
    let (digits, unit) = if let Some(d) = lower.strip_suffix('m') {
        (d, 1_000_000.0)
    } else if let Some(d) = lower.strip_suffix('k') {
        (d, 1000.0)
    } else {
        (lower.as_str(), 1.0)
    };
    if let Ok(value) = digits.parse::<f64>() {
        let count = (value * unit).round();
        if count >= 100_000.0 && count <= 9_007_199_254_740_991.0 {
            return None;
        }
        return Some("Auto-compact token count must be at least 100K (100000).".into());
    }
    Some("Auto-compact threshold must be a token count (e.g. 250K) or percentage (e.g. 40%).".into())
}

/// Mirrors `validateBinaryPath` in `web/sheets/antigravity`.
pub fn validate_agy_binary(raw: &str) -> Option<String> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    if clean.contains('\0') {
        return Some("Path to agy cannot contain null bytes.".into());
    }
    let bytes = clean.as_bytes();
    let drive_path = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    if !clean.starts_with('/') && !drive_path {
        return Some("Path to agy must be an absolute path, or empty to use PATH.".into());
    }
    None
}

impl DesktopState {
    pub fn reset_agy_defaults_sheet(&mut self) {
        self.agy_defaults.loading = false;
        self.agy_defaults.loaded = false;
        self.agy_defaults.catalogs_loaded = false;
        self.agy_defaults.saved = false;
        self.agy_defaults.saving = false;
        self.agy_defaults.error = None;
        self.agy_defaults.invalid = None;
        self.agy_defaults.models.clear();
        self.agy_defaults.agents.clear();
        self.agy_defaults.models_error = None;
        self.agy_defaults.agents_error = None;
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.agy_defaults.apply_schema(None);
            return;
        }
        self.dispatch(AppAction::LoadExtensionSettings(
            AGY_SETTINGS_SLUG.to_string(),
        ));
        self.reload_agy_catalogs(false);
    }

    pub fn reload_agy_catalogs(&mut self, refresh: bool) {
        if self.app.demo_mode || self.cmd_tx.is_none() {
            return;
        }
        self.agy_defaults.loading = true;
        self.agy_defaults.saved = false;
        self.agy_defaults.models_error = None;
        self.agy_defaults.agents_error = None;
        self.send_command(BackendCommand::LoadAgyCatalogs { refresh });
    }

    pub fn sync_agy_defaults_from_schema(&mut self) {
        let Some(schema) = self
            .app
            .extension_settings
            .get(AGY_SETTINGS_SLUG)
            .cloned()
            .or_else(|| self.app.extension_settings.get("pocket-antigravity").cloned())
        else {
            return;
        };
        let was_saving = self.agy_defaults.saving;
        if was_saving {
            self.agy_defaults.saving = false;
        }
        if !self.agy_defaults.loaded || was_saving || !self.agy_defaults.is_dirty(&schema) {
            self.agy_defaults.apply_schema(Some(&schema));
            if was_saving {
                self.agy_defaults.saved = true;
            }
        }
    }

    pub fn apply_agy_catalogs(&mut self, models: AgyModelsResponse, agents: AgyAgentsResponse) {
        self.agy_defaults.loading = false;
        self.agy_defaults.catalogs_loaded = true;
        self.agy_defaults.background_enabled =
            models.background_enabled && agents.background_enabled;
        self.agy_defaults.models_error = models.error;
        self.agy_defaults.agents_error = agents.error;
        self.agy_defaults.models = models.models;
        self.agy_defaults.agents = agents.agents;
        let schema = self
            .app
            .extension_settings
            .get(AGY_SETTINGS_SLUG)
            .cloned();
        if let Some(schema) = schema {
            let saved = AgySavedValues::from_schema(Some(&schema));
            if self.agy_defaults.effective_model() == saved.model {
                self.agy_defaults.apply_model_selection(&saved.model);
            }
            if self.agy_defaults.effective_agent() == saved.agent {
                self.agy_defaults.apply_agent_selection(&saved.agent);
            }
        }
    }

    pub fn agy_catalogs_failed(&mut self, error: String) {
        self.agy_defaults.loading = false;
        self.agy_defaults.models_error = Some(error.clone());
        self.agy_defaults.agents_error = Some(error);
    }

    pub fn select_agy_model_family(&mut self, family: &str) {
        self.agy_defaults.model_family = family.to_string();
        self.agy_defaults.saved = false;
        if family.is_empty() || family == AGY_CUSTOM {
            self.agy_defaults.model_variant.clear();
            if family == AGY_CUSTOM && self.agy_defaults.custom_model_edit.text.is_empty() {
                let saved = self
                    .app
                    .extension_settings
                    .get(AGY_SETTINGS_SLUG)
                    .map(|sc| AgySavedValues::from_schema(Some(sc)).model)
                    .unwrap_or_default();
                if !saved.is_empty() {
                    self.agy_defaults.custom_model_edit.replace_text(&saved);
                }
            }
            return;
        }
        let groups = agy_model_groups(&self.agy_defaults.models);
        if let Some(group) = groups.iter().find(|g| g.family == family) {
            let preferred = group
                .models
                .iter()
                .find(|m| m.variant.eq_ignore_ascii_case("high"))
                .or_else(|| {
                    group
                        .models
                        .iter()
                        .find(|m| m.variant.eq_ignore_ascii_case("medium"))
                })
                .or_else(|| group.models.first());
            if let Some(item) = preferred {
                self.agy_defaults.model_variant = item.id.clone();
            }
        }
    }

    pub fn select_agy_agent_choice(&mut self, choice: &str) {
        self.agy_defaults.agent_choice = choice.to_string();
        self.agy_defaults.saved = false;
        if choice == AGY_CUSTOM && self.agy_defaults.custom_agent_edit.text.is_empty() {
            let saved = self
                .app
                .extension_settings
                .get(AGY_SETTINGS_SLUG)
                .map(|sc| AgySavedValues::from_schema(Some(sc)).agent)
                .unwrap_or_default();
            if !saved.is_empty() {
                self.agy_defaults.custom_agent_edit.replace_text(&saved);
            }
        }
    }

    pub fn save_agy_defaults(&mut self) {
        if self.agy_defaults.saving || self.app.demo_mode || self.cmd_tx.is_none() {
            return;
        }
        let limit = self.agy_defaults.parsed_limit();
        if !limit.is_finite() || !(0.0..=1440.0).contains(&limit) {
            self.agy_defaults.invalid = Some((
                AgyInvalidField::Limit,
                "Enter 0 to 1440 minutes.".into(),
            ));
            return;
        }
        if let Some(message) = validate_agy_auto_compact(&self.agy_defaults.auto_compact_edit.text) {
            self.agy_defaults.invalid = Some((AgyInvalidField::Compact, message));
            return;
        }
        if let Some(message) = validate_agy_binary(&self.agy_defaults.binary_edit.text) {
            self.agy_defaults.invalid = Some((AgyInvalidField::Binary, message));
            return;
        }
        self.agy_defaults.invalid = None;
        self.agy_defaults.error = None;
        self.agy_defaults.saved = false;
        let model = self.agy_defaults.effective_model();
        let baked = agy_has_baked_effort(&model, &self.agy_defaults.models);
        let mut patch = Map::new();
        patch.insert("model".into(), Value::String(model));
        if !baked {
            patch.insert(
                "effort".into(),
                Value::String(self.agy_defaults.effort.clone()),
            );
        }
        patch.insert(
            "agent".into(),
            Value::String(self.agy_defaults.effective_agent()),
        );
        patch.insert("worker".into(), Value::Bool(self.agy_defaults.worker));
        patch.insert(
            "mode".into(),
            Value::String(self.agy_defaults.mode.clone()),
        );
        patch.insert("sandbox".into(), Value::Bool(self.agy_defaults.sandbox));
        patch.insert("approve".into(), Value::Bool(self.agy_defaults.approve));
        patch.insert(
            "timeLimitMinutes".into(),
            Value::Number(Number::from(limit.round() as i64)),
        );
        patch.insert(
            "autoCompact".into(),
            Value::String(self.agy_defaults.auto_compact_edit.text.trim().to_string()),
        );
        patch.insert(
            "binary".into(),
            Value::String(self.agy_defaults.binary_edit.text.trim().to_string()),
        );
        self.agy_defaults.saving = true;
        self.dispatch(AppAction::SaveExtensionSettings {
            slug: AGY_SETTINGS_SLUG.to_string(),
            patch: Value::Object(patch),
        });
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        AgyAgent, AgyAgentsResponse, AgyModel, AgyModelsResponse, ExtensionSettingsSchema,
        ServerEvent,
    };
    use pp_state::AppAction;
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::Overlay;
    use crate::worker::{BackendCommand, BackendEvent};

    fn schema(values: serde_json::Value) -> ExtensionSettingsSchema {
        ExtensionSettingsSchema {
            fields: Vec::new(),
            values: serde_json::from_value(values).unwrap_or_default(),
            set: Vec::new(),
        }
    }

    fn agy_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new(Some(tx), None);
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn models_response() -> AgyModelsResponse {
        AgyModelsResponse {
            models: vec![
                AgyModel {
                    id: "gemini-4-neon-high".into(),
                    label: "High".into(),
                    family: "Gemini 4 Neon".into(),
                    variant: "high".into(),
                    orchestrator: false,
                    baked_effort: false,
                },
                AgyModel {
                    id: "gemini-4-neon-low".into(),
                    label: "Low".into(),
                    family: "Gemini 4 Neon".into(),
                    variant: "low".into(),
                    orchestrator: false,
                    baked_effort: false,
                },
            ],
            binary: "/usr/bin/agy".into(),
            fetched_at: 1,
            background_enabled: true,
            error: None,
        }
    }

    fn agents_response() -> AgyAgentsResponse {
        AgyAgentsResponse {
            agents: vec![AgyAgent {
                id: "custom-agent".into(),
                description: "Runs custom tasks".into(),
            }],
            binary: "/usr/bin/agy".into(),
            fetched_at: 1,
            background_enabled: true,
            error: None,
        }
    }

    #[test]
    fn p229_open_loads_settings_and_catalogs_and_maps_saved_model() {
        let (mut st, mut rx) = agy_state();
        st.open_overlay(Overlay::AgyDefaults);
        assert_eq!(st.overlay, Some(Overlay::AgyDefaults));
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::LoadExtensionSettings(slug)) if slug == AGY_SETTINGS_SLUG
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::LoadAgyCatalogs { refresh: false }
        )));
        assert!(st.agy_defaults.loading);

        let saved = schema(json!({
            "model": "gemini-4-neon-high",
            "effort": "high",
            "agent": "custom-agent",
            "worker": true,
            "mode": "auto",
            "sandbox": false,
            "approve": false,
            "timeLimitMinutes": 45,
            "autoCompact": "250K",
            "binary": "/usr/bin/agy"
        }));
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtensionSettingsLoaded {
            slug: AGY_SETTINGS_SLUG.into(),
            schema: saved.clone(),
        }));
        assert!(st.agy_defaults.loaded);
        assert_eq!(st.agy_defaults.model_family, AGY_CUSTOM);
        assert_eq!(st.agy_defaults.effective_model(), "gemini-4-neon-high");
        assert_eq!(st.agy_defaults.agent_choice, AGY_CUSTOM);
        assert_eq!(st.agy_defaults.time_limit_edit.text, "45");

        st.apply_backend_event(BackendEvent::AgyCatalogsLoaded {
            models: models_response(),
            agents: agents_response(),
        });
        assert!(!st.agy_defaults.loading);
        assert_eq!(st.agy_defaults.model_family, "Gemini 4 Neon");
        assert_eq!(st.agy_defaults.model_variant, "gemini-4-neon-high");
        assert_eq!(st.agy_defaults.agent_choice, "custom-agent");
        assert!(!st.agy_defaults.is_dirty(&saved));
        assert_eq!(
            st.agy_defaults.selected_agent().map(|a| a.description),
            Some("Runs custom tasks".into())
        );
    }

    #[test]
    fn p229_save_sends_patch_and_clears_saving_on_answer() {
        let (mut st, mut rx) = agy_state();
        let saved = schema(json!({
            "model": "",
            "effort": "default",
            "agent": "",
            "worker": false,
            "mode": "plan",
            "sandbox": true,
            "approve": true,
            "timeLimitMinutes": 30,
            "autoCompact": "",
            "binary": ""
        }));
        st.app
            .extension_settings
            .insert(AGY_SETTINGS_SLUG.into(), saved.clone());
        st.open_overlay(Overlay::AgyDefaults);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtensionSettingsLoaded {
            slug: AGY_SETTINGS_SLUG.into(),
            schema: saved,
        }));
        st.apply_backend_event(BackendEvent::AgyCatalogsLoaded {
            models: models_response(),
            agents: agents_response(),
        });
        let _ = drain(&mut rx);

        st.select_agy_model_family("Gemini 4 Neon");
        assert_eq!(st.agy_defaults.model_variant, "gemini-4-neon-high");
        st.agy_defaults.model_variant = "gemini-4-neon-low".into();
        st.agy_defaults.effort = "medium".into();
        st.select_agy_agent_choice("custom-agent");
        st.agy_defaults.worker = true;
        st.agy_defaults.mode = "accept-edits".into();
        st.agy_defaults.sandbox = false;
        st.agy_defaults.approve = false;
        st.agy_defaults.time_limit_edit.replace_text("60");
        st.agy_defaults.auto_compact_edit.replace_text("40%");
        st.agy_defaults.binary_edit.replace_text("/opt/agy");
        let schema_now = st.app.extension_settings.get(AGY_SETTINGS_SLUG).unwrap().clone();
        assert!(st.agy_defaults.is_dirty(&schema_now));

        st.save_agy_defaults();
        assert!(st.agy_defaults.saving);
        let cmds = drain(&mut rx);
        let patch = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::App(AppAction::SaveExtensionSettings { slug, patch })
                    if slug == AGY_SETTINGS_SLUG =>
                {
                    Some(patch.clone())
                }
                _ => None,
            })
            .expect("P-229: Save defaults must send SaveExtensionSettings");
        assert_eq!(patch["model"], "gemini-4-neon-low");
        assert_eq!(patch["effort"], "medium");
        assert_eq!(patch["agent"], "custom-agent");
        assert_eq!(patch["worker"], true);
        assert_eq!(patch["mode"], "accept-edits");
        assert_eq!(patch["sandbox"], false);
        assert_eq!(patch["approve"], false);
        assert_eq!(patch["timeLimitMinutes"], 60);
        assert_eq!(patch["autoCompact"], "40%");
        assert_eq!(patch["binary"], "/opt/agy");

        let updated = schema(patch);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtensionSettingsLoaded {
            slug: AGY_SETTINGS_SLUG.into(),
            schema: updated.clone(),
        }));
        assert!(!st.agy_defaults.saving);
        assert!(st.agy_defaults.saved);
        assert!(!st.agy_defaults.is_dirty(&updated));
    }

    #[test]
    fn p229_validation_blocks_bad_values() {
        let (mut st, mut rx) = agy_state();
        st.app
            .extension_settings
            .insert(AGY_SETTINGS_SLUG.into(), schema(json!({"timeLimitMinutes": 30})));
        st.open_overlay(Overlay::AgyDefaults);
        let _ = drain(&mut rx);

        st.agy_defaults.time_limit_edit.replace_text("2000");
        st.save_agy_defaults();
        assert_eq!(
            st.agy_defaults.invalid.as_ref().map(|(f, m)| (*f, m.as_str())),
            Some((AgyInvalidField::Limit, "Enter 0 to 1440 minutes."))
        );
        assert!(drain(&mut rx).is_empty(), "invalid limit must not save");

        st.agy_defaults.time_limit_edit.replace_text("30");
        st.agy_defaults.auto_compact_edit.replace_text("50K");
        st.save_agy_defaults();
        assert_eq!(
            st.agy_defaults.invalid.as_ref().map(|(f, _)| *f),
            Some(AgyInvalidField::Compact)
        );
        assert!(drain(&mut rx).is_empty());

        st.agy_defaults.auto_compact_edit.replace_text("");
        st.agy_defaults.binary_edit.replace_text("agy");
        st.save_agy_defaults();
        assert_eq!(
            st.agy_defaults.invalid.as_ref().map(|(f, _)| *f),
            Some(AgyInvalidField::Binary)
        );
        assert!(drain(&mut rx).is_empty());

        assert_eq!(validate_agy_auto_compact("250K"), None);
        assert_eq!(validate_agy_auto_compact("40%"), None);
        assert!(validate_agy_auto_compact("10%").is_some());
        assert_eq!(validate_agy_binary("/usr/bin/agy"), None);
        assert_eq!(validate_agy_binary("C:\\Tools\\agy.exe"), None);
        assert!(validate_agy_binary("relative/agy").is_some());
    }

    #[test]
    fn p229_baked_effort_is_hidden_and_not_saved() {
        let (mut st, mut rx) = agy_state();
        let saved = schema(json!({
            "model": "gemini-pro-orchestrator",
            "effort": "high",
            "timeLimitMinutes": 30
        }));
        st.app
            .extension_settings
            .insert(AGY_SETTINGS_SLUG.into(), saved.clone());
        st.open_overlay(Overlay::AgyDefaults);
        st.apply_backend_event(BackendEvent::Server(ServerEvent::ExtensionSettingsLoaded {
            slug: AGY_SETTINGS_SLUG.into(),
            schema: saved.clone(),
        }));
        let _ = drain(&mut rx);
        assert!(agy_has_baked_effort(
            &st.agy_defaults.effective_model(),
            &st.agy_defaults.models
        ));
        assert!(!st.agy_defaults.is_dirty(&saved));

        st.agy_defaults.effort = "low".into();
        assert!(
            !st.agy_defaults.is_dirty(&saved),
            "P-229: effort is ignored for a baked-effort model"
        );
        st.agy_defaults.worker = true;
        st.save_agy_defaults();
        let cmds = drain(&mut rx);
        let patch = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::App(AppAction::SaveExtensionSettings { slug, patch })
                    if slug == AGY_SETTINGS_SLUG =>
                {
                    Some(patch.clone())
                }
                _ => None,
            })
            .expect("save request");
        assert!(patch.get("effort").is_none(), "baked model omits effort");
    }

    #[test]
    fn p229_catalog_failure_is_shown_and_background_warning_uses_flag() {
        let (mut st, mut rx) = agy_state();
        st.app.extension_settings.insert(
            AGY_SETTINGS_SLUG.into(),
            schema(json!({"timeLimitMinutes": 30})),
        );
        st.open_overlay(Overlay::AgyDefaults);
        let _ = drain(&mut rx);
        st.agy_catalogs_failed("agy not found".into());
        assert!(!st.agy_defaults.loading);
        assert_eq!(
            st.agy_defaults.models_error.as_deref(),
            Some("agy not found")
        );
        assert_eq!(st.agy_defaults.agents_error.as_deref(), Some("agy not found"));

        let mut models = models_response();
        models.background_enabled = false;
        let mut agents = agents_response();
        agents.background_enabled = false;
        st.apply_agy_catalogs(models, agents);
        assert!(!st.agy_defaults.background_enabled);
    }
}
