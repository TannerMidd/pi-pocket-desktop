//! Native Design Studio state and actions.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pp_protocol::types::{
    ConversationId, DesignArtifactSummary, DesignCheckResponse, DesignDetailResponse,
    DesignExportResponse, DesignSystemChange, DesignSystemData, DesignSystemExportResponse,
    DesignSystemProblem, DesignSystemResponse, DesignTokenModeValue, DesignTokenRef,
    DesignTokenSet, DesignVersionMeta,
};
use pp_state::InspectorTab;
use rune::TextEdit;
use serde_json::{Map, Value};

use crate::worker::{BackendCommand, DesignCheckTarget, DesignSaveKind};

#[derive(Debug, Clone)]
pub struct DesignCheck {
    pub target: DesignCheckTarget,
    pub result: Option<Result<DesignCheckResponse, String>>,
}

mod history;
pub(crate) mod render;

use super::DesktopState;
use super::design_tools::{
    DesignCanvasDock, DesignCompareState, DesignTextEdit, DesignTweakKnob, DesignZoom,
    add_design_text_edit, clamp_viewport_height, clamp_viewport_width, count_deck_slides_in_html,
    parse_tweaks_manifest,
};

/// Active mode tab inside the native Design Studio inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignTab {
    #[default]
    Canvas,
    Versions,
    Comments,
    System,
    Check,
}

/// Device viewport preset for Design Studio previews, exports, and checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignViewport {
    #[default]
    Desktop,
    Tablet,
    Mobile,
    Slide,
    Custom,
}

impl DesignViewport {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Tablet => "tablet",
            Self::Mobile => "mobile",
            Self::Slide => "1280x720",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tablet => "Tablet",
            Self::Mobile => "Mobile",
            Self::Slide => "Slide",
            Self::Custom => "Custom",
        }
    }

    pub fn base_dimensions(self) -> (u32, u32) {
        match self {
            Self::Desktop => (1920, 1080),
            Self::Tablet => (820, 1180),
            Self::Mobile => (390, 844),
            Self::Slide => (1280, 720),
            Self::Custom => (800, 600),
        }
    }

    pub fn dimensions_label(self) -> &'static str {
        match self {
            Self::Desktop => "1920×1080",
            Self::Tablet => "820×1180",
            Self::Mobile => "390×844",
            Self::Slide => "1280×720",
            Self::Custom => "Custom",
        }
    }
}

/// Canvas backdrop preference inside Design Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignBackdrop {
    #[default]
    Auto,
    Light,
    Dark,
}

impl DesignBackdrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn color_scheme_arg(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Light => Some("light"),
            Self::Dark => Some("dark"),
        }
    }
}

/// The most modes a design system can have (`system-routes.ts`, `LIMITS.modes`).
pub const DESIGN_SYSTEM_MAX_MODES: usize = 8;

/// Where a save of the design system editor is (P-226, web `s.save.status`).
#[derive(Debug, Clone, Default)]
pub enum DesignSaveStatus {
    #[default]
    Idle,
    Saving,
    /// The last save worked: the note says what it saved.
    Saved {
        note: String,
    },
    /// The system changed since the edits began (HTTP 409): Save is off until Load again.
    Conflict {
        message: String,
    },
    /// The server refused the save, or it did not answer: Save says Try again.
    Refused {
        error: String,
        problems: Vec<DesignSystemProblem>,
    },
}

/// Problems compare by level and message (`DesignSystemProblem` has no `PartialEq`).
impl PartialEq for DesignSaveStatus {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Idle, Self::Idle) | (Self::Saving, Self::Saving) => true,
            (Self::Saved { note: a }, Self::Saved { note: b }) => a == b,
            (Self::Conflict { message: a }, Self::Conflict { message: b }) => a == b,
            (
                Self::Refused {
                    error: a,
                    problems: pa,
                },
                Self::Refused {
                    error: b,
                    problems: pb,
                },
            ) => {
                a == b
                    && pa.len() == pb.len()
                    && pa
                        .iter()
                        .zip(pb)
                        .all(|(x, y)| x.level == y.level && x.message == y.message)
            }
            _ => false,
        }
    }
}

/// The unsaved edits of the design system of one conversation (P-226).
#[derive(Debug, Clone, Default)]
pub struct DesignSystemDraft {
    history: history::History,
    /// The value text typed for a token in a mode, by `(mode, token)`.
    pub values: BTreeMap<(String, String), String>,
    /// Tokens of a mode that is not the default that go back to the default's value.
    pub resets: BTreeSet<(String, String)>,
    /// The guidelines text, when it differs from the saved text.
    pub guidelines: Option<String>,
    /// The revision that the edits began on: a save sends it as `baseRevision`.
    pub base_revision: Option<String>,
    pub status: DesignSaveStatus,
    /// Load again is under way: the next load moves the edits onto its revision.
    pub reload_keeps_edits: bool,
    /// A mode change is under way.
    pub mode_busy: bool,
}

impl DesignSystemDraft {
    pub(crate) fn has_edits(&self) -> bool {
        !self.values.is_empty() || !self.resets.is_empty() || self.guidelines.is_some()
    }
}

/// The value text of a saved token value: `{alias}`, a string, `16px`, or JSON.
pub fn design_token_raw_text(saved: &DesignTokenModeValue) -> String {
    if let Some(alias) = saved.alias.as_deref().filter(|a| !a.trim().is_empty()) {
        return format!("{{{alias}}}");
    }
    match &saved.value {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Null => saved.css.clone(),
        Value::Object(map) => match (map.get("value"), map.get("unit").and_then(Value::as_str)) {
            (Some(Value::Number(n)), Some(unit)) if map.len() == 2 => format!("{n}{unit}"),
            _ => saved.value.to_string(),
        },
        other => other.to_string(),
    }
}

fn design_saved_raw(saved: &DesignTokenModeValue) -> Value {
    match saved.alias.as_deref().filter(|a| !a.trim().is_empty()) {
        Some(alias) => Value::String(format!("{{{alias}}}")),
        None => saved.value.clone(),
    }
}

/// The value to send for `text`, in the shape of the saved value: a number stays a number, and
/// `{"value", "unit"}` takes `16px`. `{a.b}` is an alias; `{…}` or `[…]` that is JSON is sent
/// as JSON; other text is a string.
pub fn design_token_value_from_text(text: &str, saved: Option<&DesignTokenModeValue>) -> Value {
    let t = text.trim();
    let is_alias = t.len() > 2
        && t.starts_with('{')
        && t.ends_with('}')
        && !t[1..t.len() - 1].contains(['{', '}']);
    if is_alias && serde_json::from_str::<Value>(t).is_err() {
        return Value::String(t.to_string());
    }
    if (t.starts_with('{') || t.starts_with('['))
        && let Ok(json) = serde_json::from_str::<Value>(t)
    {
        return json;
    }
    match saved.map(|s| &s.value) {
        Some(Value::Number(_)) => {
            if let Some(n) = t.parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                return Value::Number(clean_number(n));
            }
        }
        Some(Value::Object(map)) if map.contains_key("value") && map.contains_key("unit") => {
            let split = t
                .char_indices()
                .find(|(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
                .map_or(t.len(), |(i, _)| i);
            let (num, unit) = t.split_at(split);
            if let Some(n) = num
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                && !unit.trim().is_empty()
            {
                return serde_json::json!({ "value": clean_number(n), "unit": unit.trim() });
            }
        }
        _ => {}
    }
    Value::String(t.to_string())
}

/// `16.0` as `16`, so a number compares equal to the saved integer.
fn clean_number(n: serde_json::Number) -> serde_json::Number {
    match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => serde_json::Number::from(f as i64),
        _ => n,
    }
}

/// The slug of a new mode name, as the web `ModesPopover` makes it.
pub fn design_mode_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

/// Why a new mode of `name` cannot be added to `modes`, in the web's words; `None` when it can,
/// or when the name is empty.
pub fn design_mode_name_error(modes: &[String], name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return None;
    }
    let slug = design_mode_slug(name);
    let well_formed = slug.len() <= 32
        && slug.starts_with(|c: char| c.is_ascii_lowercase())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if modes.contains(&slug) {
        Some("There is a mode by that name.")
    } else if modes.len() >= DESIGN_SYSTEM_MAX_MODES {
        Some("A system can have 8 modes at most.")
    } else if !well_formed {
        Some("A mode name starts with a letter, then letters, numbers, or dashes.")
    } else {
        None
    }
}

/// True when `token` has its own value in `mode` (a mode that is not the default): only such a
/// value can go back to the default's (`system.overrides`, else a value that differs).
fn design_token_has_override(sys: &DesignSystemData, mode: &str, token: &str) -> bool {
    if sys.modes.first().map(String::as_str) == Some(mode) {
        return false;
    }
    if let Some(list) = sys
        .extra
        .get("overrides")
        .and_then(|o| o.get(mode))
        .and_then(Value::as_array)
    {
        return list.iter().any(|v| v.as_str() == Some(token));
    }
    let Some(tok) = sys.tokens.iter().find(|t| t.name == token) else {
        return false;
    };
    let default = sys.modes.first().and_then(|m| tok.modes.get(m));
    match (tok.modes.get(mode), default) {
        (Some(own), Some(base)) => design_saved_raw(own) != design_saved_raw(base),
        _ => false,
    }
}

/// The change that `draft` makes to `sys`, and how many changes it holds. Edits of a token or a
/// mode that is gone, and values equal to the saved ones, are left out.
pub fn design_system_change_of(
    sys: &DesignSystemData,
    draft: &DesignSystemDraft,
) -> (DesignSystemChange, usize) {
    let mut change = DesignSystemChange::default();
    for ((mode, token), text) in &draft.values {
        let Some(tok) = sys.tokens.iter().find(|t| &t.name == token) else {
            continue;
        };
        if !sys.modes.iter().any(|m| m == mode) {
            continue;
        }
        let saved = tok.modes.get(mode);
        let value = design_token_value_from_text(text, saved);
        if saved.is_some_and(|s| design_saved_raw(s) == value) {
            continue;
        }
        change.set.push(DesignTokenSet {
            mode: mode.clone(),
            token: token.clone(),
            value,
        });
    }
    let remove: Vec<DesignTokenRef> = draft
        .resets
        .iter()
        .filter(|(mode, token)| design_token_has_override(sys, mode, token))
        .map(|(mode, token)| DesignTokenRef {
            mode: mode.clone(),
            token: token.clone(),
        })
        .collect();
    let guidelines = draft.guidelines.clone().filter(|g| *g != sys.guidelines);
    let count = change.set.len() + remove.len() + usize::from(guidelines.is_some());
    if !remove.is_empty() {
        change.remove = Some(remove);
    }
    change.guidelines = guidelines;
    change.base_revision = draft
        .base_revision
        .clone()
        .or_else(|| (!sys.revision.is_empty()).then(|| sys.revision.clone()));
    (change, count)
}

/// Compact signature of `room.artifacts` (ids and newest versions) per conversation (ST-12).
pub type DesignArtifactsSignature = Vec<(String, u32, u32)>;

/// Local input belongs to the same session, artifact and version as its submission.
#[derive(Default)]
pub struct DesignReviewDraft {
    pub slide_number: TextEdit,
    pub comment: TextEdit,
    pub comment_selector: TextEdit,
    pub comment_target: Option<pp_protocol::types::DesignCommentTarget>,
    pub selector: TextEdit,
    pub before: TextEdit,
    pub after: TextEdit,
    /// A picked CSS selector such as "h1" must not be interpreted as a typed data-pid.
    pub picked: Option<(String, Option<String>)>,
}

/// State for the native Design Studio (`InspectorTab::Design`).
pub struct DesignStudioState {
    pub(crate) render: render::DesignRender,
    pub tab: DesignTab,
    pub selected_artifact: Option<String>,
    pub selected_version: Option<u32>,
    pub viewport: DesignViewport,
    /// When true, swaps width and height of the active viewport preset (P-220).
    pub viewport_swapped: bool,
    /// Custom viewport dimensions in CSS pixels (P-220).
    pub custom_width: u32,
    pub custom_height: u32,
    pub custom_width_edit: TextEdit,
    pub custom_height_edit: TextEdit,
    /// Preview zoom level on the Canvas tab (P-220).
    pub zoom: DesignZoom,
    /// Side-by-side PNG compare state for two versions (P-221).
    pub compare: DesignCompareState,
    /// Current 1-based slide index when inspecting a deck artifact (P-222).
    pub deck_slide: u32,
    /// Parsed `<section class="slide">` count per `(conv_id, artifact_id, version)` (P-222).
    pub deck_slide_count_by_key: HashMap<(ConversationId, String, u32), u32>,
    /// Active dock inside the Canvas tab (P-224 Text edits, P-225 Tweaks).
    pub canvas_dock: DesignCanvasDock,
    /// Queued text edits per `(conv_id, artifact_id, version)` (P-224).
    pub text_edits_by_key: HashMap<(ConversationId, String, u32), Vec<DesignTextEdit>>,
    pub review_drafts: HashMap<(ConversationId, String, u32), DesignReviewDraft>,
    /// Parsed `pocket-tweaks` manifest knobs per `(conv_id, artifact_id, version)` (P-225).
    pub tweaks_knobs_by_key: HashMap<(ConversationId, String, u32), Vec<DesignTweakKnob>>,
    /// Working tweak values per `(conv_id, artifact_id)` (P-225).
    pub tweaks_draft_by_key: HashMap<(ConversationId, String), Map<String, Value>>,
    /// Text inputs for tweak values keyed by `(conv_id, artifact_id, knob_name)` (P-225).
    pub tweaks_text_edits: HashMap<(ConversationId, String, String), TextEdit>,
    /// Custom tweak add form (when no manifest is present or adding extra vars) (P-225).
    pub tweaks_custom_name_edit: TextEdit,
    pub tweaks_custom_value_edit: TextEdit,
    pub tweaks_saving: bool,
    /// Comment IDs most recently sent to Pi, offered for one-click batch resolve (P-223).
    pub sent_comment_ids: HashMap<(ConversationId, String), Vec<String>>,
    /// Busy/result flags for P-227 (`system/docs` and `system/export`).
    pub system_docs_busy: bool,
    pub system_export_busy: bool,
    pub last_system_export: Option<DesignSystemExportResponse>,
    pub backdrop: DesignBackdrop,
    pub artifacts_by_room: HashMap<ConversationId, Vec<DesignArtifactSummary>>,
    pub artifacts_signature_by_room: HashMap<ConversationId, DesignArtifactsSignature>,
    pub artifacts_loading: bool,
    pub artifacts_error: Option<String>,
    pub detail_by_key: HashMap<(ConversationId, String), DesignDetailResponse>,
    pub system_by_room: HashMap<ConversationId, DesignSystemResponse>,
    pub system_loading: bool,
    pub system_error: Option<String>,
    pub system_selected_mode: Option<String>,
    pub system_search: HashMap<ConversationId, TextEdit>,
    /// Unsaved design system edits and the save status, by conversation (P-226).
    pub system_drafts: HashMap<ConversationId, DesignSystemDraft>,
    /// The value fields of the editor, by `(conversation, mode, token)` (P-226).
    pub system_value_edits: HashMap<(ConversationId, String, String), TextEdit>,
    /// The guidelines field of the editor, by conversation.
    pub system_guidelines_edits: HashMap<ConversationId, TextEdit>,
    /// The name field of a new mode.
    pub system_mode_name_edit: TextEdit,
    /// The Modes panel is open.
    pub system_modes_open: bool,
    /// The mode whose Remove asks "Delete its file".
    pub system_mode_remove_asking: Option<String>,
    /// Discard asked "Discard N?" for this count of changes.
    pub system_discard_asked: Option<usize>,
    pub check: Option<DesignCheck>,
    pub check_mode: Option<String>,
    check_request: u64,
    pub last_export: Option<(ConversationId, String, Option<u32>, DesignExportResponse)>,
}

impl Default for DesignStudioState {
    fn default() -> Self {
        Self {
            tab: DesignTab::Canvas,
            render: render::DesignRender::default(),
            selected_artifact: None,
            selected_version: None,
            viewport: DesignViewport::Desktop,
            viewport_swapped: false,
            custom_width: 800,
            custom_height: 600,
            custom_width_edit: TextEdit::new("800"),
            custom_height_edit: TextEdit::new("600"),
            zoom: DesignZoom::Fit,
            compare: DesignCompareState::default(),
            deck_slide: 1,
            deck_slide_count_by_key: HashMap::new(),
            canvas_dock: DesignCanvasDock::None,
            text_edits_by_key: HashMap::new(),
            review_drafts: HashMap::new(),
            tweaks_knobs_by_key: HashMap::new(),
            tweaks_draft_by_key: HashMap::new(),
            tweaks_text_edits: HashMap::new(),
            tweaks_custom_name_edit: TextEdit::default(),
            tweaks_custom_value_edit: TextEdit::default(),
            tweaks_saving: false,
            sent_comment_ids: HashMap::new(),
            system_docs_busy: false,
            system_export_busy: false,
            last_system_export: None,
            backdrop: DesignBackdrop::Auto,
            artifacts_by_room: HashMap::new(),
            artifacts_signature_by_room: HashMap::new(),
            artifacts_loading: false,
            artifacts_error: None,
            detail_by_key: HashMap::new(),
            system_by_room: HashMap::new(),
            system_loading: false,
            system_error: None,
            system_selected_mode: None,
            system_search: HashMap::new(),
            system_drafts: HashMap::new(),
            system_value_edits: HashMap::new(),
            system_guidelines_edits: HashMap::new(),
            system_mode_name_edit: TextEdit::default(),
            system_modes_open: false,
            system_mode_remove_asking: None,
            system_discard_asked: None,
            check: None,
            check_mode: None,
            check_request: 0,
            last_export: None,
        }
    }
}

impl DesignStudioState {
    // ':' cannot occur in a mode slug. A real mode named 'both' stays selectable.
    pub(crate) const COMPARE_MODES: &str = ":both";

    pub(super) fn retain_system_mode(&mut self, modes: &[String]) {
        if self.system_selected_mode.as_ref().is_none_or(|mode| {
            !(modes.contains(mode) || (mode == Self::COMPARE_MODES && modes.len() > 1))
        }) {
            self.system_selected_mode = modes.first().cloned();
        }
    }

    /// Active viewport dimensions in CSS pixels after applying `viewport_swapped` or `Custom`.
    pub fn effective_viewport_dimensions(&self) -> (u32, u32) {
        let (w, h) = match self.viewport {
            DesignViewport::Custom => (
                clamp_viewport_width(self.custom_width),
                clamp_viewport_height(self.custom_height),
            ),
            other => other.base_dimensions(),
        };
        if self.viewport_swapped && self.viewport != DesignViewport::Custom {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Viewport string sent to `POST /api/x/design/c/:id/export` (preset name or `WIDTHxHEIGHT`).
    pub fn effective_viewport_api_str(&self) -> String {
        if !self.viewport_swapped
            && matches!(
                self.viewport,
                DesignViewport::Desktop | DesignViewport::Tablet | DesignViewport::Mobile
            )
        {
            return self.viewport.as_api_str().to_string();
        }
        let (w, h) = self.effective_viewport_dimensions();
        format!("{}x{}", clamp_viewport_width(w), clamp_viewport_height(h))
    }

    /// Nearest preset name (`mobile`, `tablet`, or `desktop`) for `/system/check` and `/system/fix`
    /// (matching `devices.js:exportViewport`).
    pub fn check_viewport_api_str(&self) -> &'static str {
        if !self.viewport_swapped {
            match self.viewport {
                DesignViewport::Mobile => return "mobile",
                DesignViewport::Tablet => return "tablet",
                DesignViewport::Desktop => return "desktop",
                DesignViewport::Slide | DesignViewport::Custom => {}
            }
        }
        let (w, _) = self.effective_viewport_dimensions();
        if w <= 500 {
            "mobile"
        } else if w <= 1000 {
            "tablet"
        } else {
            "desktop"
        }
    }

    /// Human-readable `W×H` label for the current viewport and swap state.
    pub fn effective_dimensions_label(&self) -> String {
        let (w, h) = self.effective_viewport_dimensions();
        format!("{w}×{h}")
    }

    /// Working or saved tweak values for `(conv_id, artifact_id)`, if non-empty.
    pub fn active_tweaks_value(&self, conv_id: ConversationId, artifact_id: &str) -> Option<Value> {
        let key = (conv_id, artifact_id.to_string());
        if let Some(draft) = self.tweaks_draft_by_key.get(&key) {
            return (!draft.is_empty()).then(|| Value::Object(draft.clone()));
        }
        self.detail_by_key
            .get(&key)
            .and_then(|d| d.tweaks.as_ref())
            .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
            .cloned()
    }
}

impl DesktopState {
    /// Drops the editor fields of `conv_id` that hold no edit, so they show the saved values.
    pub(super) fn prune_design_system_fields(&mut self, conv_id: ConversationId) {
        let (values, guidelines): (BTreeSet<(String, String)>, bool) =
            match self.design.system_drafts.get(&conv_id) {
                Some(d) => (d.values.keys().cloned().collect(), d.guidelines.is_some()),
                None => (BTreeSet::new(), false),
            };
        self.design
            .system_value_edits
            .retain(|(c, m, tk), _| *c != conv_id || values.contains(&(m.clone(), tk.clone())));
        if !guidelines {
            self.design.system_guidelines_edits.remove(&conv_id);
        }
    }

    /// Only people who can steer edit the design system (web `canEdit`: the role is not viewer).
    pub fn design_system_can_edit(&self) -> bool {
        !self.app.user.role.eq_ignore_ascii_case("viewer")
    }

    /// The loaded design system of `conv_id`.
    pub fn design_system_of(&self, conv_id: ConversationId) -> Option<&DesignSystemData> {
        self.design
            .system_by_room
            .get(&conv_id)
            .and_then(|r| r.system.as_ref())
    }

    /// The draft of `conv_id`, or an empty one.
    pub fn design_system_draft(&self, conv_id: ConversationId) -> Option<&DesignSystemDraft> {
        self.design.system_drafts.get(&conv_id)
    }

    /// The number of unsaved changes of the design system of `conv_id`.
    pub fn design_system_unsaved_count(&self, conv_id: ConversationId) -> usize {
        match (
            self.design_system_of(conv_id),
            self.design.system_drafts.get(&conv_id),
        ) {
            (Some(sys), Some(draft)) => design_system_change_of(sys, draft).1,
            _ => 0,
        }
    }

    /// The draft of `conv_id` for an edit: it remembers the revision the edits begin on.
    fn design_system_draft_for_edit(&mut self, conv_id: ConversationId) -> &mut DesignSystemDraft {
        let revision = self
            .design_system_of(conv_id)
            .map(|s| s.revision.clone())
            .filter(|r| !r.is_empty());
        let draft = self.design.system_drafts.entry(conv_id).or_default();
        if !draft.has_edits() {
            draft.base_revision = revision;
        }
        if matches!(draft.status, DesignSaveStatus::Saved { .. }) {
            draft.status = DesignSaveStatus::Idle;
        }
        draft
    }

    /// Sets the value text of `token` in `mode`. A text equal to the saved value drops the edit.
    pub fn design_system_set_value(
        &mut self,
        conv_id: ConversationId,
        mode: &str,
        token: &str,
        text: String,
    ) {
        if !self.design_system_can_edit() {
            return;
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return;
        };
        let saved = sys
            .tokens
            .iter()
            .find(|t| t.name == token)
            .and_then(|t| t.modes.get(mode))
            .map(design_saved_raw);
        let same = saved.as_ref().is_some_and(|raw| {
            let shape = sys
                .tokens
                .iter()
                .find(|t| t.name == token)
                .and_then(|t| t.modes.get(mode));
            design_token_value_from_text(&text, shape) == *raw
        });
        let key = (mode.to_string(), token.to_string());
        let draft = self.design_system_draft_for_edit(conv_id);
        draft.record(Some(&key), (!same).then_some(text.as_str()), false, true);
        draft.resets.remove(&key);
        if same {
            draft.values.remove(&key);
        } else {
            draft.values.insert(key, text);
        }
    }

    /// Gives the value of `token` in `mode` (not the default mode) back to the default's.
    pub fn design_system_reset_value(&mut self, conv_id: ConversationId, mode: &str, token: &str) {
        if !self.design_system_can_edit() {
            return;
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return;
        };
        let overridden = design_token_has_override(sys, mode, token);
        let key = (mode.to_string(), token.to_string());
        self.design
            .system_value_edits
            .remove(&(conv_id, key.0.clone(), key.1.clone()));
        let draft = self.design_system_draft_for_edit(conv_id);
        draft.record(Some(&key), None, overridden, false);
        draft.values.remove(&key);
        if overridden {
            draft.resets.insert(key);
        }
    }

    /// Sets the guidelines text. A text equal to the saved one drops the edit.
    pub fn design_system_set_guidelines(&mut self, conv_id: ConversationId, text: String) {
        if !self.design_system_can_edit() {
            return;
        }
        let Some(saved) = self.design_system_of(conv_id).map(|s| s.guidelines.clone()) else {
            return;
        };
        let draft = self.design_system_draft_for_edit(conv_id);
        let value = (text != saved).then_some(text);
        draft.record(None, value.as_deref(), false, true);
        draft.guidelines = value;
    }

    /// Sends the edits of `conv_id` with `baseRevision`. Nothing happens for a viewer, while a
    /// save runs, during a conflict, or with no change.
    pub fn save_design_system(&mut self, conv_id: ConversationId) -> bool {
        if !self.design_system_can_edit() {
            return false;
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return false;
        };
        let Some(draft) = self.design.system_drafts.get(&conv_id) else {
            return false;
        };
        if matches!(
            draft.status,
            DesignSaveStatus::Saving | DesignSaveStatus::Conflict { .. }
        ) {
            return false;
        }
        let (change, count) = design_system_change_of(sys, draft);
        if count == 0 {
            return false;
        }
        if let Some(draft) = self.design.system_drafts.get_mut(&conv_id) {
            draft.status = DesignSaveStatus::Saving;
        }
        self.send_command(BackendCommand::SaveDesignSystem {
            conv_id,
            change: Box::new(change),
            kind: DesignSaveKind::Edits { count },
        });
        true
    }

    /// Drops every unsaved edit of `conv_id`.
    pub fn discard_design_system_edits(&mut self, conv_id: ConversationId) {
        if let Some(draft) = self.design.system_drafts.get_mut(&conv_id) {
            if draft.status == DesignSaveStatus::Saving {
                return;
            }
            draft.clear_history();
            draft.values.clear();
            draft.resets.clear();
            draft.guidelines = None;
            draft.base_revision = None;
            draft.status = DesignSaveStatus::Idle;
        }
        self.prune_design_system_fields(conv_id);
    }

    /// Load again (after a conflict): loads the system and keeps the edits, which then apply to
    /// the new revision.
    pub fn reload_design_system_keeping_edits(&mut self, conv_id: ConversationId) {
        let draft = self.design.system_drafts.entry(conv_id).or_default();
        draft.status = DesignSaveStatus::Idle;
        draft.clear_history();
        draft.reload_keeps_edits = true;
        self.design.system_loading = true;
        self.design.system_error = None;
        self.send_command(BackendCommand::LoadDesignSystem {
            conv_id,
            revision: None,
        });
    }

    /// Publishes the design system documentation page as an HTML artifact (P-227).
    pub fn publish_design_system_docs(&mut self, conv_id: ConversationId) -> bool {
        if !self.design_system_can_edit() || self.design.system_docs_busy {
            return false;
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return false;
        };
        if sys
            .problems
            .iter()
            .any(|p| p.level.eq_ignore_ascii_case("error"))
        {
            return false;
        }
        self.design.system_docs_busy = true;
        self.send_command(BackendCommand::PublishDesignSystemDocs { conv_id });
        true
    }

    /// Exports the design system compiled tokens zip to the session folder (P-227).
    pub fn export_design_system_code(&mut self, conv_id: ConversationId) -> bool {
        if !self.design_system_can_edit() || self.design.system_export_busy {
            return false;
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return false;
        };
        if sys
            .problems
            .iter()
            .any(|p| p.level.eq_ignore_ascii_case("error"))
        {
            return false;
        }
        self.design.system_export_busy = true;
        self.send_command(BackendCommand::ExportDesignSystem { conv_id });
        true
    }

    /// Batch-resolves open comments on `artifact_id` via `POST .../resolve` (P-223).
    pub fn resolve_design_comments_batch(
        &mut self,
        conv_id: ConversationId,
        artifact_id: String,
        ids: Vec<String>,
    ) -> bool {
        if !self.design_system_can_edit() || ids.is_empty() {
            return false;
        }
        self.design
            .sent_comment_ids
            .remove(&(conv_id, artifact_id.clone()));
        self.send_command(BackendCommand::ResolveDesignCommentsBatch {
            conv_id,
            artifact_id,
            ids,
        });
        true
    }

    /// Swaps width and height of the active Design Canvas viewport (P-220).
    pub fn swap_design_viewport(&mut self) {
        if self.design.viewport == DesignViewport::Custom {
            std::mem::swap(
                &mut self.design.custom_width,
                &mut self.design.custom_height,
            );
            self.design.custom_width = clamp_viewport_width(self.design.custom_width);
            self.design.custom_height = clamp_viewport_height(self.design.custom_height);
            self.design.custom_width_edit = TextEdit::new(self.design.custom_width.to_string());
            self.design.custom_height_edit = TextEdit::new(self.design.custom_height.to_string());
        } else {
            self.design.viewport_swapped = !self.design.viewport_swapped;
        }
    }

    /// Applies the custom width/height text inputs (P-220).
    pub fn apply_custom_design_viewport(&mut self) {
        let w = self
            .design
            .custom_width_edit
            .text
            .trim()
            .parse::<u32>()
            .unwrap_or(self.design.custom_width);
        let h = self
            .design
            .custom_height_edit
            .text
            .trim()
            .parse::<u32>()
            .unwrap_or(self.design.custom_height);
        self.design.custom_width = clamp_viewport_width(w);
        self.design.custom_height = clamp_viewport_height(h);
        self.design.custom_width_edit = TextEdit::new(self.design.custom_width.to_string());
        self.design.custom_height_edit = TextEdit::new(self.design.custom_height.to_string());
        self.design.viewport = DesignViewport::Custom;
        self.design.viewport_swapped = false;
    }

    /// Opens side-by-side PNG compare mode on the Canvas tab (P-221).
    pub fn open_design_compare(&mut self, left: u32, right: u32) {
        self.design.tab = DesignTab::Canvas;
        self.design.compare = DesignCompareState {
            active: true,
            left: left.max(1),
            right: right.max(1),
        };
    }

    /// Swaps the Before and After versions in compare mode (P-221).
    pub fn swap_design_compare(&mut self) {
        if self.design.compare.active {
            std::mem::swap(
                &mut self.design.compare.left,
                &mut self.design.compare.right,
            );
        }
    }

    /// Updates the compared versions (P-221).
    pub fn set_design_compare_versions(&mut self, left: u32, right: u32) {
        self.design.compare.left = left.max(1);
        self.design.compare.right = right.max(1);
    }

    /// Leaves side-by-side compare mode (P-221).
    pub fn close_design_compare(&mut self) {
        self.design.compare.active = false;
    }

    pub fn design_selection_matches(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
    ) -> bool {
        self.app.active_session == Some(conv_id)
            && self.design.selected_artifact.as_deref() == Some(artifact_id)
            && self.design.selected_version == Some(version)
    }

    pub fn jump_to_design_slide(&mut self, key: &(ConversationId, String, u32)) {
        if !self.design_selection_matches(key.0, &key.1, key.2) {
            return;
        }
        let Some(&count) = self.design.deck_slide_count_by_key.get(key) else {
            return;
        };
        let field = &mut self
            .design
            .review_drafts
            .entry(key.clone())
            .or_default()
            .slide_number;
        let Some(slide) = field
            .text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=count).contains(n))
        else {
            self.app.push_notice(
                "warning",
                format!("Enter a slide number from 1 to {count}."),
            );
            return;
        };
        field.clear();
        self.select_design_slide(slide);
    }

    /// Steps to 1-based slide `slide` on the active deck artifact (P-222).
    pub fn select_design_slide(&mut self, slide: u32) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let Some(art_id) = self.design.selected_artifact.clone() else {
            return;
        };
        let ver = self.design.selected_version.unwrap_or(1);
        let max_slides = self
            .design
            .deck_slide_count_by_key
            .get(&(conv_id, art_id, ver))
            .copied()
            .filter(|n| *n > 0)
            .unwrap_or(100);
        let clamped = slide.clamp(1, max_slides);
        if self.design.deck_slide != clamped {
            self.design.deck_slide = clamped;
        }
    }

    /// Queues or merges a text edit for `(conv_id, artifact_id, version)` (P-224).
    pub fn add_design_text_edit_for(
        &mut self,
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
        edit: DesignTextEdit,
    ) {
        let entry = self
            .design
            .text_edits_by_key
            .entry((conv_id, artifact_id, version))
            .or_default();
        add_design_text_edit(entry, edit);
    }

    /// Updates one working tweak value locally (P-225).
    pub fn set_design_tweak_value(
        &mut self,
        conv_id: ConversationId,
        artifact_id: String,
        name: String,
        value: Value,
    ) {
        let map = self
            .design
            .tweaks_draft_by_key
            .entry((conv_id, artifact_id))
            .or_default();
        map.insert(name, value);
    }

    /// Saves the current working tweaks via `POST .../tweaks` (P-225).
    pub fn save_design_tweaks_now(&mut self, conv_id: ConversationId, artifact_id: String) -> bool {
        if !self.design_system_can_edit() || self.design.tweaks_saving {
            return false;
        }
        let values = self
            .design
            .tweaks_draft_by_key
            .get(&(conv_id, artifact_id.clone()))
            .filter(|m| !m.is_empty())
            .map(|m| Value::Object(m.clone()));
        self.design.tweaks_saving = true;
        self.send_command(BackendCommand::SaveDesignTweaks {
            conv_id,
            artifact_id,
            values,
        });
        true
    }

    /// Resets tweaks for `(conv_id, artifact_id)` to defaults via `POST .../tweaks` with `null` (P-225).
    pub fn reset_design_tweaks(&mut self, conv_id: ConversationId, artifact_id: String) -> bool {
        if !self.design_system_can_edit() || self.design.tweaks_saving {
            return false;
        }
        self.design
            .tweaks_draft_by_key
            .remove(&(conv_id, artifact_id.clone()));
        self.design
            .tweaks_text_edits
            .retain(|(c, a, _), _| *c != conv_id || a != &artifact_id);
        self.design.tweaks_saving = true;
        self.send_command(BackendCommand::SaveDesignTweaks {
            conv_id,
            artifact_id,
            values: None,
        });
        true
    }

    /// Parses fetched design HTML for tweaks manifest (P-225) and deck slide count (P-222).
    pub(super) fn ingest_design_source(
        &mut self,
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
        html: &str,
    ) {
        let knobs = parse_tweaks_manifest(html);
        self.design
            .tweaks_knobs_by_key
            .insert((conv_id, artifact_id.clone(), version), knobs);
        let slides = count_deck_slides_in_html(html);
        if slides > 0 {
            if self.design_selection_matches(conv_id, &artifact_id, version) {
                self.design.deck_slide = self.design.deck_slide.min(slides);
            }
            self.design
                .deck_slide_count_by_key
                .insert((conv_id, artifact_id, version), slides);
        }
    }

    /// Adds an empty mode `name` (its slug). Returns the web's reason when it cannot.
    pub fn add_design_system_mode(
        &mut self,
        conv_id: ConversationId,
        name: &str,
    ) -> Result<(), &'static str> {
        if !self.design_system_can_edit() {
            return Err("Only people who can steer can edit.");
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return Err("There is no design system.");
        };
        if let Some(why) = design_mode_name_error(&sys.modes, name) {
            return Err(why);
        }
        let slug = design_mode_slug(name);
        if slug.is_empty() {
            return Err("A mode name starts with a letter, then letters, numbers, or dashes.");
        }
        let base = (!sys.revision.is_empty()).then(|| sys.revision.clone());
        self.send_mode_change(conv_id, slug, true, base);
        Ok(())
    }

    /// Removes the mode `name` and its file. The default mode (the first) cannot go.
    pub fn remove_design_system_mode(
        &mut self,
        conv_id: ConversationId,
        name: &str,
    ) -> Result<(), &'static str> {
        if !self.design_system_can_edit() {
            return Err("Only people who can steer can edit.");
        }
        let Some(sys) = self.design_system_of(conv_id) else {
            return Err("There is no design system.");
        };
        match sys.modes.iter().position(|m| m == name) {
            None => return Err("There is no such mode."),
            Some(0) => return Err("The default mode is the tokens file: it cannot be removed."),
            Some(_) => {}
        }
        let base = (!sys.revision.is_empty()).then(|| sys.revision.clone());
        self.send_mode_change(conv_id, name.to_string(), false, base);
        Ok(())
    }

    fn send_mode_change(
        &mut self,
        conv_id: ConversationId,
        name: String,
        add: bool,
        base_revision: Option<String>,
    ) {
        self.design
            .system_drafts
            .entry(conv_id)
            .or_default()
            .mode_busy = true;
        let change = DesignSystemChange {
            modes: Some(HashMap::from([(name.clone(), add)])),
            base_revision,
            ..DesignSystemChange::default()
        };
        let kind = if add {
            DesignSaveKind::AddMode(name)
        } else {
            DesignSaveKind::RemoveMode(name)
        };
        self.send_command(BackendCommand::SaveDesignSystem {
            conv_id,
            change: Box::new(change),
            kind,
        });
    }

    /// `DesignSystemSaved`: shows the new system; an edit save clears the edits and notes what
    /// it saved.
    pub(super) fn design_system_saved(
        &mut self,
        conv_id: ConversationId,
        kind: DesignSaveKind,
        base_revision: Option<String>,
        system: DesignSystemData,
    ) {
        let new_revision = system.revision.clone();
        let css = system.dist.get("tokens.css").copied().unwrap_or(0);
        if self.app.active_session == Some(conv_id) {
            self.design.retain_system_mode(&system.modes);
        }
        self.design.system_by_room.insert(
            conv_id,
            DesignSystemResponse {
                system: Some(system),
                ..DesignSystemResponse::default()
            },
        );
        let draft = self.design.system_drafts.entry(conv_id).or_default();
        draft.clear_history();
        let (name, removed) = match kind {
            DesignSaveKind::Edits { count } => {
                draft.values.clear();
                draft.resets.clear();
                draft.guidelines = None;
                draft.base_revision = None;
                let size = if css > 0 {
                    format!(" · tokens.css {:.1} KB", css as f64 / 1024.0)
                } else {
                    String::new()
                };
                draft.status = DesignSaveStatus::Saved {
                    note: format!(
                        "Saved {count} change{}{size}",
                        if count == 1 { "" } else { "s" }
                    ),
                };
                self.prune_design_system_fields(conv_id);
                return;
            }
            DesignSaveKind::AddMode(name) => (name, false),
            DesignSaveKind::RemoveMode(name) => (name, true),
        };
        draft.mode_busy = false;
        if removed {
            draft.values.retain(|(m, _), _| *m != name);
            draft.resets.retain(|(m, _)| *m != name);
        }
        // The edits began on the revision that this change came from: they move with it.
        if draft.base_revision.is_some() && draft.base_revision == base_revision {
            draft.base_revision = Some(new_revision);
        }
        if matches!(
            draft.status,
            DesignSaveStatus::Idle | DesignSaveStatus::Saved { .. }
        ) {
            draft.status = DesignSaveStatus::Saved {
                note: if removed {
                    format!("Removed {name}")
                } else {
                    format!("Added the {name} mode")
                },
            };
        }
        self.prune_design_system_fields(conv_id);
    }

    /// `DesignSystemSaveRefused` and `DesignSystemSaveConflict`: an edit save keeps the edits and
    /// shows why; a mode change shows a notice.
    pub(super) fn design_system_save_failed(
        &mut self,
        conv_id: ConversationId,
        kind: DesignSaveKind,
        status: DesignSaveStatus,
    ) {
        let draft = self.design.system_drafts.entry(conv_id).or_default();
        if let DesignSaveKind::Edits { .. } = kind {
            draft.status = status;
            return;
        }
        draft.mode_busy = false;
        let error = match status {
            DesignSaveStatus::Conflict { message } => message,
            DesignSaveStatus::Refused { error, .. } => error,
            _ => return,
        };
        self.app
            .push_notice("error", format!("Design system: {error}"));
    }

    /// Computes the `(id, current, versions)` signature of `room.artifacts` for `conv_id` (ST-12).
    fn design_artifacts_signature(&self, conv_id: ConversationId) -> DesignArtifactsSignature {
        self.app
            .rooms
            .get(&conv_id)
            .map(|room| {
                room.artifacts
                    .iter()
                    .map(|art| (art.id.clone(), art.current, art.versions))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Sends `LoadDesignArtifacts` for `conv_id` only when `room.artifacts` changed since the
    /// last recorded signature for that conversation (ST-12).
    pub(super) fn maybe_reload_design_artifacts(&mut self, conv_id: ConversationId) {
        let sig = self.design_artifacts_signature(conv_id);
        if self.design.artifacts_signature_by_room.get(&conv_id) != Some(&sig) {
            self.design.artifacts_signature_by_room.insert(conv_id, sig);
            self.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
        }
    }

    /// Returns HTML design artifacts for `conv_id`, merging the server's Design API list
    /// with any HTML artifacts already present in `room.artifacts`.
    pub fn design_artifacts_for(&self, conv_id: ConversationId) -> Vec<DesignArtifactSummary> {
        let server_list = self.design.artifacts_by_room.get(&conv_id);
        let mut by_id: HashMap<String, DesignArtifactSummary> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        if let Some(list) = server_list {
            for item in list {
                order.push(item.id.clone());
                by_id.insert(item.id.clone(), item.clone());
            }
        }

        if let Some(room) = self.app.rooms.get(&conv_id) {
            for art in &room.artifacts {
                if !art.r#type.eq_ignore_ascii_case("html") {
                    continue;
                }
                if !by_id.contains_key(&art.id) {
                    let count = art.versions.max(1);
                    let versions = (1..=count)
                        .map(|v| DesignVersionMeta {
                            version: v,
                            size: art.size,
                            created_at: art.updated_at,
                            restored_from: None,
                        })
                        .collect();
                    order.push(art.id.clone());
                    by_id.insert(
                        art.id.clone(),
                        DesignArtifactSummary {
                            id: art.id.clone(),
                            title: if art.title.is_empty() {
                                art.id.clone()
                            } else {
                                art.title.clone()
                            },
                            group: art.group.clone(),
                            kind: art
                                .kind
                                .clone()
                                .filter(|k| !k.is_empty())
                                .unwrap_or_else(|| "page".to_string()),
                            versions,
                        },
                    );
                }
            }
        }

        order
            .into_iter()
            .filter_map(|id| by_id.remove(&id))
            .collect()
    }

    pub(super) fn reset_design_selection(&mut self) {
        self.design.render.reset();
        self.design.selected_artifact = None;
        self.design.selected_version = None;
        self.design.compare.active = false;
        self.design.deck_slide = 1;
        self.design.check = None;
        self.design.check_mode = None;
        self.design.last_export = None;
    }

    pub fn open_artifact_in_design(
        &mut self,
        conv_id: ConversationId,
        artifact_id: String,
        version: u32,
    ) {
        if self.app.active_session != Some(conv_id) {
            self.select_session(conv_id);
        }
        if self.app.active_session != Some(conv_id) {
            return;
        }
        // Seed the selection after switching. A viewer ID is literal, even for `system`.
        self.reset_design_selection();
        self.design.tab = DesignTab::Canvas;
        self.design.selected_artifact = Some(artifact_id);
        self.design.selected_version = Some(version);
        self.open_design_studio(None);
    }

    /// Opens the native Design Studio (`InspectorTab::Design`), widens the inspector pane
    /// for comfortable canvas viewing, and loads artifacts, design system, detail, and source.
    pub fn open_design_studio(&mut self, artifact_id: Option<String>) {
        let was = self.app.inspector;
        self.app.inspector = InspectorTab::Design;
        self.leave_inspector_tab(was, InspectorTab::Design);
        if self.inspector_pane.width() < 620.0 {
            self.inspector_pane.set_width(640.0_f32.clamp(620.0, 960.0));
        }

        let clean_arg = artifact_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(arg) = clean_arg {
            if arg.eq_ignore_ascii_case("system") {
                self.design.tab = DesignTab::System;
            } else {
                self.design.tab = DesignTab::Canvas;
                self.design.selected_artifact = Some(arg);
                self.design.selected_version = None;
            }
        }

        let Some(conv_id) = self.app.active_session else {
            return;
        };

        self.design.artifacts_loading = true;
        self.design.artifacts_error = None;
        self.design.system_loading = true;
        self.design.system_error = None;
        let sig = self.design_artifacts_signature(conv_id);
        self.design.artifacts_signature_by_room.insert(conv_id, sig);
        self.send_command(BackendCommand::LoadDesignArtifacts { conv_id });
        if crate::ui::server_compat::server_feature_available(
            self,
            crate::ui::server_compat::ServerFeature::DesignSystem,
        ) {
            self.send_command(BackendCommand::LoadDesignSystem {
                conv_id,
                revision: None,
            });
        }

        let available = self.design_artifacts_for(conv_id);
        let chosen = self
            .design
            .selected_artifact
            .clone()
            .or_else(|| available.first().map(|a| a.id.clone()));

        if let Some(art_id) = chosen {
            let ver = self.design.selected_version.or_else(|| {
                available
                    .iter()
                    .find(|a| a.id == art_id)
                    .map(DesignArtifactSummary::latest_version)
            });
            self.design.selected_artifact = Some(art_id.clone());
            self.design.selected_version = ver;
            self.send_command(BackendCommand::LoadDesignDetail {
                conv_id,
                artifact_id: art_id.clone(),
            });
            if let Some(v) = ver {
                self.send_command(BackendCommand::LoadDesignSource {
                    conv_id,
                    artifact_id: art_id,
                    version: v,
                });
            }
        }
    }

    /// Selects a design artifact/version and fetches its detail and source.
    pub fn select_design_artifact(&mut self, artifact_id: String, version: Option<u32>) {
        let Some(conv_id) = self.app.active_session else {
            return;
        };
        let resolved_ver = version.or_else(|| {
            self.design_artifacts_for(conv_id)
                .into_iter()
                .find(|a| a.id == artifact_id)
                .map(|a| a.latest_version())
        });
        let changed_artifact =
            self.design.selected_artifact.as_deref() != Some(artifact_id.as_str());
        self.design.selected_artifact = Some(artifact_id.clone());
        self.design.selected_version = resolved_ver;
        self.design.artifacts_error = None;
        if changed_artifact {
            self.design.render.reset();
            self.design.compare.active = false;
            self.design.deck_slide = 1;
        } else if let Some(version) = resolved_ver
            && let Some(&slides) =
                self.design
                    .deck_slide_count_by_key
                    .get(&(conv_id, artifact_id.clone(), version))
        {
            self.design.deck_slide = self.design.deck_slide.min(slides);
        }
        self.send_command(BackendCommand::LoadDesignDetail {
            conv_id,
            artifact_id: artifact_id.clone(),
        });
        if let Some(v) = resolved_ver {
            self.send_command(BackendCommand::LoadDesignSource {
                conv_id,
                artifact_id,
                version: v,
            });
        }
    }

    pub fn design_check_target(
        &self,
        conv_id: ConversationId,
        artifact_id: &str,
        version: u32,
    ) -> DesignCheckTarget {
        let sys = self.design_system_of(conv_id);
        let wanted = self.design.backdrop.color_scheme_arg().unwrap_or("light");
        let mode = sys.and_then(|system| {
            let modes = &system.modes;
            self.design
                .check_mode
                .as_ref()
                .filter(|m| modes.contains(m))
                .or_else(|| modes.iter().find(|m| m.as_str() == wanted))
                .or_else(|| {
                    modes.iter().find(|m| {
                        system
                            .schemes
                            .get(*m)
                            .is_some_and(|scheme| scheme == wanted)
                    })
                })
                .or_else(|| modes.first())
        });
        let scheme = mode.map_or(wanted, |name| {
            sys.and_then(|s| s.schemes.get(name)).map_or(
                if name == "dark" { "dark" } else { "light" },
                String::as_str,
            )
        });
        DesignCheckTarget {
            conv_id,
            artifact_id: artifact_id.into(),
            version,
            viewport: self.design.check_viewport_api_str().into(),
            canvas_size: self.design.effective_viewport_dimensions(),
            mode: mode.cloned(),
            color_scheme: scheme.to_string(),
            revision: sys.map(|s| s.revision.clone()),
        }
    }

    pub fn run_active_design_check(&mut self) {
        let (Some(cid), Some(id), Some(version)) = (
            self.app.active_session,
            self.design.selected_artifact.as_deref(),
            self.design.selected_version,
        ) else {
            return;
        };
        if !self.design_system_can_edit() {
            return;
        }
        let target = self.design_check_target(cid, id, version);
        self.design.check_request = self.design.check_request.wrapping_add(1);
        self.design.check = Some(DesignCheck {
            target: target.clone(),
            result: None,
        });
        self.send_command(BackendCommand::RunDesignCheck {
            target,
            request: self.design.check_request,
        });
    }

    pub(super) fn finish_design_check(
        &mut self,
        request: u64,
        result: Result<DesignCheckResponse, String>,
    ) {
        if self.design.check_request != request {
            return;
        }
        let Some(check) = self.design.check.as_ref() else {
            return;
        };
        let target = &check.target;
        if self.app.active_session != Some(target.conv_id)
            || self.design.selected_artifact.as_ref() != Some(&target.artifact_id)
            || self.design.selected_version != Some(target.version)
            || *target
                != self.design_check_target(target.conv_id, &target.artifact_id, target.version)
        {
            self.design.check = None;
            return;
        }
        let result = result.and_then(|res| {
            let preset = match target.viewport.as_str() {
                "mobile" => DesignViewport::Mobile,
                "tablet" => DesignViewport::Tablet,
                _ => DesignViewport::Desktop,
            };
            if res.id != target.artifact_id
                || res.version != target.version
                || res
                    .report
                    .viewport
                    .as_ref()
                    .is_some_and(|v| (v.width, v.height) != preset.base_dimensions())
                || target
                    .mode
                    .as_ref()
                    .is_some_and(|m| res.report.mode.as_ref() != Some(m))
                || res.report.color_scheme != target.color_scheme
            {
                Err("The check did not match this design. Refresh and try again.".into())
            } else {
                Ok(res)
            }
        });
        if let Some(check) = self.design.check.as_mut() {
            check.result = Some(result);
        }
    }

    /// Handles SSE `ext` events emitted by `pocket-design` (`comments`, `system`, `open`).
    pub(super) fn handle_design_ext_event(&mut self, event: &str, data: &serde_json::Value) {
        let conv_id = data.get("conversation").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        });

        match event {
            "open" => {
                if let Some(cid) = conv_id
                    && self.app.active_session != Some(cid)
                {
                    self.select_session(cid);
                }
                let artifact = data
                    .get("artifact")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                self.open_design_studio(artifact);
            }
            "comments" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                {
                    if let Some(art) = data
                        .get("artifact")
                        .and_then(serde_json::Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.send_command(BackendCommand::LoadDesignDetail {
                            conv_id: cid,
                            artifact_id: art.to_string(),
                        });
                    }
                    self.send_command(BackendCommand::LoadDesignArtifacts { conv_id: cid });
                }
            }
            "system" => {
                if self.app.inspector == InspectorTab::Design
                    && let Some(cid) = conv_id
                    && self.app.active_session == Some(cid)
                    && crate::ui::server_compat::server_feature_available(
                        self,
                        crate::ui::server_compat::ServerFeature::DesignSystem,
                    )
                {
                    let revision = self
                        .design_system_of(cid)
                        .map(|s| s.revision.clone())
                        .filter(|r| !r.is_empty());
                    self.send_command(BackendCommand::LoadDesignSystem {
                        conv_id: cid,
                        revision,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod t139_tests {
    //! P-226: the design system editor state (draft, save, conflict, refusal, modes).

    use std::collections::HashMap;

    use pp_protocol::types::{
        DesignResolvedToken, DesignSystemChange, DesignSystemData, DesignSystemProblem,
        DesignSystemResponse, DesignTokenModeValue,
    };
    use serde_json::{Value, json};
    use tokio::sync::mpsc as tokio_mpsc;

    use super::{DesignSaveStatus, design_mode_name_error, design_mode_slug};
    use crate::app_state::DesktopState;
    use crate::worker::{BackendCommand, BackendEvent, DesignSaveKind};

    const CONV: u64 = 7;

    fn mode_value(value: Value) -> DesignTokenModeValue {
        DesignTokenModeValue {
            css: value.as_str().unwrap_or_default().to_string(),
            value,
            ..Default::default()
        }
    }

    fn token(name: &str, ty: &str, modes: &[(&str, Value)]) -> DesignResolvedToken {
        DesignResolvedToken {
            name: name.into(),
            token_type: ty.into(),
            modes: modes
                .iter()
                .map(|(m, v)| ((*m).to_string(), mode_value(v.clone())))
                .collect(),
            ..Default::default()
        }
    }

    fn system(revision: &str, modes: &[&str]) -> DesignSystemData {
        let mut extra = HashMap::new();
        extra.insert("overrides".to_string(), json!({ "dark": ["color.brand"] }));
        DesignSystemData {
            name: "Pocket UI".into(),
            modes: modes.iter().map(|m| (*m).to_string()).collect(),
            tokens: vec![
                token(
                    "color.brand",
                    "color",
                    &[("light", json!("#111111")), ("dark", json!("#222222"))],
                ),
                token(
                    "space.md",
                    "dimension",
                    &[
                        ("light", json!({ "value": 16, "unit": "px" })),
                        ("dark", json!({ "value": 16, "unit": "px" })),
                    ],
                ),
            ],
            guidelines: "Keep it calm.".into(),
            revision: revision.into(),
            extra,
            ..Default::default()
        }
    }

    type Rx = tokio_mpsc::UnboundedReceiver<BackendCommand>;

    fn editor_state(role: &str) -> (DesktopState, Rx) {
        let (tx, rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.active_session = Some(CONV);
        st.app.user.role = role.into();
        st.apply_backend_event(BackendEvent::DesignSystemLoaded {
            conv_id: CONV,
            response: DesignSystemResponse {
                system: Some(system("rev1", &["light", "dark"])),
                ..Default::default()
            },
        });
        (st, rx)
    }

    fn drain(rx: &mut Rx) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(c) = rx.try_recv() {
            out.push(c);
        }
        out
    }

    #[test]
    fn design_checks_bind_session_artifact_version_mode_size_and_revision() {
        let (mut st, mut rx) = editor_state("owner");
        st.design.selected_artifact = Some("poster".into());
        st.design.selected_version = Some(2);
        st.design.viewport = super::DesignViewport::Custom;
        st.design.check_mode = Some("dark".into());
        st.run_active_design_check();
        let BackendCommand::RunDesignCheck { target, request } = rx.try_recv().unwrap() else {
            panic!("missing check")
        };
        assert_eq!(target.viewport, "tablet");
        assert_eq!(target.canvas_size, (800, 600));
        assert_eq!(target.mode.as_deref(), Some("dark"));
        assert_eq!(target.color_scheme, "dark");
        assert_eq!(target.revision.as_deref(), Some("rev1"));
        assert_ne!(target, st.design_check_target(CONV + 1, "poster", 2));
        assert_ne!(target, st.design_check_target(CONV, "another", 2));
        assert_ne!(target, st.design_check_target(CONV, "poster", 1));
        let response = || {
            serde_json::from_value::<pp_protocol::types::DesignCheckResponse>(json!({
            "id":"poster", "version":2, "report":{"colorScheme":"dark", "mode":"dark", "viewport":{"width":820, "height":1180}}
        })).unwrap()
        };
        st.run_active_design_check();
        st.apply_backend_event(BackendEvent::DesignCheckFailed {
            request,
            error: "obsolete".into(),
        });
        assert!(st.design.check.as_ref().unwrap().result.is_none());
        let next = st.design.check_request;
        st.apply_backend_event(BackendEvent::DesignCheckLoaded {
            request: next,
            response: response(),
        });
        assert!(matches!(
            st.design.check.as_ref().unwrap().result,
            Some(Ok(_))
        ));
        st.design.check_mode = Some("light".into());
        assert_ne!(target, st.design_check_target(CONV, "poster", 2));
        st.design.check_mode = Some("dark".into());
        st.run_active_design_check();
        st.design.custom_width += 1;
        st.finish_design_check(st.design.check_request, Ok(response()));
        assert!(st.design.check.is_none(), "same preset, different size");
        st.run_active_design_check();
        st.design
            .system_by_room
            .get_mut(&CONV)
            .unwrap()
            .system
            .as_mut()
            .unwrap()
            .revision = "rev2".into();
        st.finish_design_check(st.design.check_request, Ok(response()));
        assert!(st.design.check.is_none(), "changed system");
        st.run_active_design_check();
        let mut wrong = response();
        wrong.version = 1;
        st.finish_design_check(st.design.check_request, Ok(wrong));
        assert!(matches!(
            st.design.check.as_ref().unwrap().result,
            Some(Err(_))
        ));
        st.run_active_design_check();
        st.app.active_session = Some(CONV + 1);
        st.finish_design_check(st.design.check_request, Err("previous session".into()));
        assert!(st.design.check.is_none());
        let (mut viewer, mut rx) = editor_state("viewer");
        viewer.design.selected_artifact = Some("poster".into());
        viewer.design.selected_version = Some(2);
        viewer.run_active_design_check();
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn artifact_handoff_pins_origin_and_version_across_session_loads() {
        use pp_protocol::types::{DesignArtifactSummary, DesignVersionMeta};

        let (mut st, mut rx) = editor_state("viewer");
        let origin = CONV + 1;
        let artifact = DesignArtifactSummary {
            id: "system".into(),
            versions: (1..=3)
                .map(|version| DesignVersionMeta {
                    version,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        st.design
            .artifacts_by_room
            .insert(CONV, vec![artifact.clone()]);
        st.design.selected_artifact = Some(artifact.id.clone());
        st.design.selected_version = Some(3);
        st.design.compare.active = true;
        st.design.deck_slide = 4;
        st.open_artifact_in_design(origin, artifact.id.clone(), 2);
        assert_eq!(st.app.active_session, Some(origin));
        assert_eq!(st.app.inspector, pp_state::InspectorTab::Design);
        assert_eq!(st.design.tab, super::DesignTab::Canvas);
        assert!(!st.design.compare.active);
        assert_eq!(st.design.deck_slide, 1);
        let sources: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::LoadDesignSource {
                    conv_id,
                    artifact_id,
                    version,
                } => Some((conv_id, artifact_id, version)),
                _ => None,
            })
            .collect();
        assert_eq!(sources, vec![(origin, artifact.id.clone(), 2)]);
        for conv_id in [origin, CONV] {
            st.apply_backend_event(BackendEvent::DesignArtifactsLoaded {
                conv_id,
                artifacts: vec![artifact.clone()],
            });
            assert_eq!(st.design.selected_artifact.as_deref(), Some("system"));
            assert_eq!(st.design.selected_version, Some(2));
        }
        for artifacts in [
            vec![],
            vec![DesignArtifactSummary {
                versions: vec![DesignVersionMeta {
                    version: 3,
                    ..Default::default()
                }],
                ..artifact.clone()
            }],
        ] {
            st.apply_backend_event(BackendEvent::DesignArtifactsLoaded {
                conv_id: origin,
                artifacts,
            });
            assert_eq!(st.design.selected_artifact.as_deref(), Some("system"));
            assert_eq!(st.design.selected_version, Some(2));
            assert_eq!(
                st.design.artifacts_error.is_some(),
                !st.design.artifacts_by_room[&origin].is_empty()
            );
        }
        st.select_session(CONV);
        assert_eq!(st.design.selected_version, None);
        assert_eq!(st.design.selected_artifact, None);
    }

    fn saves(rx: &mut Rx) -> Vec<(DesignSystemChange, DesignSaveKind)> {
        drain(rx)
            .into_iter()
            .filter_map(|c| match c {
                BackendCommand::SaveDesignSystem {
                    conv_id: CONV,
                    change,
                    kind,
                } => Some((*change, kind)),
                _ => None,
            })
            .collect()
    }

    fn status(st: &DesktopState) -> DesignSaveStatus {
        st.design_system_draft(CONV)
            .map(|d| d.status.clone())
            .unwrap_or_default()
    }

    /// Edits a value, a reset, and the guidelines, then saves.
    fn edit_and_save(st: &mut DesktopState, rx: &mut Rx) -> DesignSystemChange {
        st.design_system_set_value(CONV, "light", "color.brand", "#e85d3c".into());
        st.design_system_set_value(CONV, "light", "space.md", "24px".into());
        st.design_system_reset_value(CONV, "dark", "color.brand");
        st.design_system_set_guidelines(CONV, "Be calm.".into());
        assert_eq!(st.design_system_unsaved_count(CONV), 4);
        assert!(st.save_design_system(CONV), "Save must send the edits");
        let mut sent = saves(rx);
        assert_eq!(sent.len(), 1, "one SaveDesignSystem command");
        let (change, kind) = sent.remove(0);
        assert_eq!(kind, DesignSaveKind::Edits { count: 4 });
        assert_eq!(status(st), DesignSaveStatus::Saving);
        change
    }

    #[test]
    fn t139_save_sends_set_remove_guidelines_base_revision() {
        let (mut st, mut rx) = editor_state("owner");
        // A value equal to the saved one is no change.
        st.design_system_set_value(CONV, "light", "space.md", "16px".into());
        assert_eq!(st.design_system_unsaved_count(CONV), 0);
        assert!(!st.save_design_system(CONV), "no change: nothing to send");
        assert!(saves(&mut rx).is_empty());

        // The edits begin on rev1. A reload to rev2 (another person saved) does not move them.
        st.design_system_set_value(CONV, "light", "color.brand", "#000000".into());
        st.apply_backend_event(BackendEvent::DesignSystemLoaded {
            conv_id: CONV,
            response: DesignSystemResponse {
                system: Some(system("rev2", &["light", "dark"])),
                ..Default::default()
            },
        });

        let change = edit_and_save(&mut st, &mut rx);
        let body = serde_json::to_value(&change).unwrap();
        assert_eq!(
            body,
            json!({
                "set": [
                    { "mode": "light", "token": "color.brand", "value": "#e85d3c" },
                    { "mode": "light", "token": "space.md", "value": { "value": 24, "unit": "px" } }
                ],
                "remove": [{ "mode": "dark", "token": "color.brand" }],
                "guidelines": "Be calm.",
                "baseRevision": "rev1"
            })
        );

        // A second Save while the first runs sends nothing.
        assert!(!st.save_design_system(CONV));
        assert!(saves(&mut rx).is_empty());

        // Saved: the edits go, the note says what was saved, and the new system shows.
        let mut saved = system("rev3", &["light", "dark"]);
        saved.dist.insert("tokens.css".into(), 2048);
        st.apply_backend_event(BackendEvent::DesignSystemSaved {
            conv_id: CONV,
            kind: DesignSaveKind::Edits { count: 4 },
            base_revision: Some("rev1".into()),
            system: Box::new(saved),
        });
        assert_eq!(st.design_system_unsaved_count(CONV), 0);
        assert_eq!(
            status(&st),
            DesignSaveStatus::Saved {
                note: "Saved 4 changes · tokens.css 2.0 KB".into()
            }
        );
        assert_eq!(st.design_system_of(CONV).unwrap().revision, "rev3");
    }

    #[test]
    fn t139_conflict_keeps_edits_and_disables_save() {
        let (mut st, mut rx) = editor_state("owner");
        edit_and_save(&mut st, &mut rx);
        st.apply_backend_event(BackendEvent::DesignSystemSaveConflict {
            conv_id: CONV,
            kind: DesignSaveKind::Edits { count: 4 },
            error: "The design system changed since you opened it. Load it again; your edits stay."
                .into(),
        });
        assert!(matches!(status(&st), DesignSaveStatus::Conflict { .. }));
        assert_eq!(st.design_system_unsaved_count(CONV), 4, "the edits stay");
        assert!(
            !st.save_design_system(CONV),
            "Save is off during a conflict"
        );
        assert!(saves(&mut rx).is_empty());
    }

    #[test]
    fn t139_load_again_after_conflict_keeps_edits() {
        let (mut st, mut rx) = editor_state("owner");
        edit_and_save(&mut st, &mut rx);
        st.apply_backend_event(BackendEvent::DesignSystemSaveConflict {
            conv_id: CONV,
            kind: DesignSaveKind::Edits { count: 4 },
            error: "changed".into(),
        });
        st.reload_design_system_keeping_edits(CONV);
        assert!(
            drain(&mut rx).iter().any(|c| matches!(
                c,
                BackendCommand::LoadDesignSystem {
                    conv_id: CONV,
                    revision: None
                }
            )),
            "Load again loads the system"
        );
        assert_eq!(status(&st), DesignSaveStatus::Idle);
        st.apply_backend_event(BackendEvent::DesignSystemLoaded {
            conv_id: CONV,
            response: DesignSystemResponse {
                system: Some(system("rev2", &["light", "dark"])),
                ..Default::default()
            },
        });
        assert_eq!(st.design_system_unsaved_count(CONV), 4, "the edits stay");
        assert!(st.save_design_system(CONV));
        let sent = saves(&mut rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].0.base_revision.as_deref(),
            Some("rev2"),
            "the edits now apply to the new revision"
        );
        assert_eq!(sent[0].0.set.len(), 2);
        assert_eq!(sent[0].0.guidelines.as_deref(), Some("Be calm."));
    }

    #[test]
    fn t139_refusal_shows_problems() {
        let (mut st, mut rx) = editor_state("owner");
        edit_and_save(&mut st, &mut rx);
        st.apply_backend_event(BackendEvent::DesignSystemSaveRefused {
            conv_id: CONV,
            kind: DesignSaveKind::Edits { count: 4 },
            error: "Bad token".into(),
            problems: vec![DesignSystemProblem {
                level: "error".into(),
                message: "color.brand is not a color".into(),
                ..Default::default()
            }],
        });
        match status(&st) {
            DesignSaveStatus::Refused { error, problems } => {
                assert_eq!(error, "Bad token");
                assert_eq!(problems.len(), 1);
                assert_eq!(problems[0].message, "color.brand is not a color");
            }
            other => panic!("expected Refused, got {other:?}"),
        }
        assert_eq!(st.design_system_unsaved_count(CONV), 4, "the edits stay");
        assert!(
            st.save_design_system(CONV),
            "Try again sends the edits again"
        );
        assert_eq!(saves(&mut rx).len(), 1);

        // Discard drops every edit.
        st.apply_backend_event(BackendEvent::DesignSystemSaveRefused {
            conv_id: CONV,
            kind: DesignSaveKind::Edits { count: 4 },
            error: "Bad token".into(),
            problems: Vec::new(),
        });
        st.discard_design_system_edits(CONV);
        assert_eq!(st.design_system_unsaved_count(CONV), 0);
        assert_eq!(status(&st), DesignSaveStatus::Idle);
    }

    #[test]
    fn t139_modes_add_remove_limits() {
        let modes: Vec<String> = ["light", "dark"].iter().map(|m| m.to_string()).collect();
        assert_eq!(design_mode_name_error(&modes, ""), None);
        assert_eq!(
            design_mode_name_error(&modes, "Dark"),
            Some("There is a mode by that name.")
        );
        assert_eq!(
            design_mode_name_error(&modes, "9lives"),
            Some("A mode name starts with a letter, then letters, numbers, or dashes.")
        );
        assert_eq!(design_mode_slug("High Contrast!"), "high-contrast");
        let full: Vec<String> = (0..8).map(|i| format!("m{i}")).collect();
        assert_eq!(
            design_mode_name_error(&full, "extra"),
            Some("A system can have 8 modes at most.")
        );

        let (mut st, mut rx) = editor_state("owner");
        assert_eq!(
            st.add_design_system_mode(CONV, "dark"),
            Err("There is a mode by that name.")
        );
        assert_eq!(
            st.remove_design_system_mode(CONV, "light"),
            Err("The default mode is the tokens file: it cannot be removed.")
        );
        assert!(
            saves(&mut rx).is_empty(),
            "a refused mode change sends nothing"
        );

        assert_eq!(st.add_design_system_mode(CONV, "High Contrast"), Ok(()));
        let sent = saves(&mut rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, DesignSaveKind::AddMode("high-contrast".into()));
        assert_eq!(
            serde_json::to_value(&sent[0].0).unwrap(),
            json!({ "modes": { "high-contrast": {} }, "baseRevision": "rev1" })
        );

        // An edit in dark, then dark goes: its edits go with it, and the others move to the
        // new revision.
        st.design_system_set_value(CONV, "dark", "color.brand", "#333333".into());
        st.design_system_set_value(CONV, "light", "color.brand", "#444444".into());
        assert_eq!(st.remove_design_system_mode(CONV, "dark"), Ok(()));
        let sent = saves(&mut rx);
        assert_eq!(sent[0].1, DesignSaveKind::RemoveMode("dark".into()));
        assert_eq!(
            serde_json::to_value(&sent[0].0).unwrap(),
            json!({ "modes": { "dark": null }, "baseRevision": "rev1" })
        );
        st.apply_backend_event(BackendEvent::DesignSystemSaved {
            conv_id: CONV,
            kind: DesignSaveKind::RemoveMode("dark".into()),
            base_revision: Some("rev1".into()),
            system: Box::new(system("rev2", &["light"])),
        });
        assert_eq!(st.design_system_unsaved_count(CONV), 1);
        assert!(st.save_design_system(CONV));
        let sent = saves(&mut rx);
        assert_eq!(sent[0].0.base_revision.as_deref(), Some("rev2"));
        assert_eq!(sent[0].0.set.len(), 1);
        assert_eq!(sent[0].0.set[0].mode, "light");

        // A refused mode change is a notice; it does not touch the save status.
        st.apply_backend_event(BackendEvent::DesignSystemSaveRefused {
            conv_id: CONV,
            kind: DesignSaveKind::AddMode("x".into()),
            error: "A system has up to 8 modes.".into(),
            problems: Vec::new(),
        });
        assert_eq!(status(&st), DesignSaveStatus::Saving);
    }

    #[test]
    fn t139_viewer_cannot_save() {
        let (mut st, mut rx) = editor_state("viewer");
        assert!(!st.design_system_can_edit());
        st.design_system_set_value(CONV, "light", "color.brand", "#e85d3c".into());
        st.design_system_set_guidelines(CONV, "Mine now.".into());
        assert_eq!(
            st.design_system_unsaved_count(CONV),
            0,
            "a viewer makes no edit"
        );
        assert!(!st.save_design_system(CONV));
        assert!(st.add_design_system_mode(CONV, "contrast").is_err());
        assert!(st.remove_design_system_mode(CONV, "dark").is_err());
        assert!(saves(&mut rx).is_empty(), "a viewer sends no save");
    }

    #[test]
    fn par1_x325_unchanged_keeps_loaded_system_and_sse_sends_revision() {
        let (mut st, mut rx) = editor_state("owner");
        st.app.inspector = pp_state::InspectorTab::Design;
        st.app.active_session = Some(CONV);

        // SSE `system` event sends current revision as `?revision=`.
        st.handle_design_ext_event("system", &json!({ "conversation": CONV }));
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::LoadDesignSystem {
                conv_id: CONV,
                revision: Some(r),
            } if r == "rev1"
        )));

        // Applying an `unchanged: true` response keeps the already-shown design system intact.
        st.apply_backend_event(BackendEvent::DesignSystemLoaded {
            conv_id: CONV,
            response: DesignSystemResponse {
                system: None,
                unchanged: true,
                revision: Some("rev1".into()),
                ..DesignSystemResponse::default()
            },
        });
        assert_eq!(
            st.design_system_of(CONV).map(|s| s.revision.as_str()),
            Some("rev1"),
            "unchanged reload must keep the shown design system"
        );
    }

    #[test]
    fn par1_p227_publish_docs_and_export_code_state_guards() {
        let (mut st, mut rx) = editor_state("owner");
        st.app.active_session = Some(CONV);
        assert!(st.publish_design_system_docs(CONV));
        assert!(st.design.system_docs_busy);
        assert!(!st.publish_design_system_docs(CONV), "busy blocks repeat");

        assert!(st.export_design_system_code(CONV));
        assert!(st.design.system_export_busy);
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::PublishDesignSystemDocs { conv_id: CONV }))
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::ExportDesignSystem { conv_id: CONV }))
        );

        st.apply_backend_event(BackendEvent::DesignSystemDocsPublished {
            conv_id: CONV,
            docs: pp_protocol::types::DesignSystemDocsResponse {
                id: "design-system-docs".into(),
                version: 3,
            },
        });
        assert!(!st.design.system_docs_busy);
        assert_eq!(st.design.tab, super::DesignTab::Canvas);
        assert_eq!(
            st.design.selected_artifact.as_deref(),
            Some("design-system-docs")
        );
        assert_eq!(st.design.selected_version, Some(3));

        st.apply_backend_event(BackendEvent::DesignSystemExported {
            conv_id: CONV,
            export: pp_protocol::types::DesignSystemExportResponse {
                path: "/w/exports/pocket-ui-tokens.zip".into(),
                relative: "exports/pocket-ui-tokens.zip".into(),
                name: "pocket-ui-tokens.zip".into(),
                size: 2048,
            },
        });
        assert!(!st.design.system_export_busy);
        assert_eq!(
            st.design
                .last_system_export
                .as_ref()
                .map(|e| e.name.as_str()),
            Some("pocket-ui-tokens.zip")
        );

        // Viewer cannot publish or export.
        let (mut viewer, _rx2) = editor_state("viewer");
        assert!(!viewer.publish_design_system_docs(CONV));
        assert!(!viewer.export_design_system_code(CONV));
    }

    #[test]
    fn deck_source_only_clamps_the_matching_slide_selection() {
        let (mut st, _rx) = editor_state("owner");
        st.app.active_session = Some(CONV);
        st.design.selected_artifact = Some("pitch".into());
        st.design.selected_version = Some(3);
        st.design.deck_slide = 22;
        let short = r#"<section class="slide">Intro</section>"#;
        for (room, id, version) in [
            (CONV + 1, "pitch", 3),
            (CONV, "other", 3),
            (CONV, "pitch", 2),
        ] {
            st.ingest_design_source(room, id.into(), version, short);
            assert_eq!(st.design.deck_slide, 22);
        }
        st.ingest_design_source(CONV, "pitch".into(), 3, &short.repeat(20));
        assert_eq!(st.design.deck_slide, 20);
        st.select_design_artifact("pitch".into(), Some(2));
        assert_eq!(
            st.design.deck_slide, 1,
            "use the cached count before the reply"
        );
    }

    #[test]
    fn par1_p220_p221_p222_p223_p225_state_actions() {
        let (mut st, mut rx) = editor_state("owner");
        st.app.active_session = Some(CONV);
        st.design.artifacts_by_room.insert(
            CONV,
            vec![pp_protocol::types::DesignArtifactSummary {
                id: "deck".into(),
                title: "Pitch Deck".into(),
                group: None,
                kind: "deck".into(),
                versions: vec![
                    pp_protocol::types::DesignVersionMeta {
                        version: 1,
                        ..Default::default()
                    },
                    pp_protocol::types::DesignVersionMeta {
                        version: 2,
                        ..Default::default()
                    },
                ],
            }],
        );
        st.design.selected_artifact = Some("deck".into());
        st.design.selected_version = Some(2);

        // P-220: viewport swap + custom clamping + check preset mapping
        st.design.viewport = super::DesignViewport::Mobile;
        assert_eq!(st.design.effective_viewport_api_str(), "mobile");
        st.swap_design_viewport();
        assert_eq!(st.design.effective_viewport_api_str(), "844x390");
        assert_eq!(st.design.check_viewport_api_str(), "tablet");
        st.design.custom_width_edit = rune::TextEdit::new("9999");
        st.design.custom_height_edit = rune::TextEdit::new("100");
        st.apply_custom_design_viewport();
        assert_eq!(st.design.effective_viewport_dimensions(), (2560, 240));
        assert_eq!(st.design.effective_viewport_api_str(), "2560x240");
        assert_eq!(st.design.check_viewport_api_str(), "desktop");

        // P-221: compare open & swap
        st.open_design_compare(1, 2);
        assert!(st.design.compare.active);
        assert_eq!((st.design.compare.left, st.design.compare.right), (1, 2));
        st.swap_design_compare();
        assert_eq!((st.design.compare.left, st.design.compare.right), (2, 1));
        st.close_design_compare();
        assert!(!st.design.compare.active);

        // P-222: deck slide parsing and stepping
        st.ingest_design_source(
            CONV,
            "deck".into(),
            2,
            r#"<section class="slide">1</section><section class="slide">2</section><section class="slide">3</section>"#,
        );
        assert_eq!(
            st.design
                .deck_slide_count_by_key
                .get(&(CONV, "deck".into(), 2)),
            Some(&3)
        );
        st.select_design_slide(2);
        assert_eq!(st.design.deck_slide, 2);
        st.select_design_slide(99);
        assert_eq!(st.design.deck_slide, 3);

        // P-223: batch resolve clears sent_comment_ids and sends ResolveDesignCommentsBatch
        st.design
            .sent_comment_ids
            .insert((CONV, "deck".into()), vec!["c1".into()]);
        assert!(st.resolve_design_comments_batch(CONV, "deck".into(), vec!["c1".into()]));
        assert!(
            !st.design
                .sent_comment_ids
                .contains_key(&(CONV, "deck".into()))
        );

        // P-225: save and reset tweaks
        st.set_design_tweak_value(CONV, "deck".into(), "--accent".into(), json!("#e85d3c"));
        assert!(st.save_design_tweaks_now(CONV, "deck".into()));
        st.apply_backend_event(BackendEvent::DesignTweaksSaved {
            conv_id: CONV,
            artifact_id: "deck".into(),
            values: Some(json!({ "--accent": "#e85d3c" })),
        });
        assert!(!st.design.tweaks_saving);
        assert!(st.reset_design_tweaks(CONV, "deck".into()));

        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::ResolveDesignCommentsBatch {
                conv_id: CONV,
                artifact_id,
                ids
            } if artifact_id == "deck" && ids == &["c1"]
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SaveDesignTweaks {
                conv_id: CONV,
                artifact_id,
                values: Some(_),
            } if artifact_id == "deck"
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            BackendCommand::SaveDesignTweaks {
                conv_id: CONV,
                artifact_id,
                values: None,
            } if artifact_id == "deck"
        )));
    }
}
