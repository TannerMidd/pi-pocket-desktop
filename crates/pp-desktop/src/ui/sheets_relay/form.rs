//! Relay sheet Add and Edit forms, plus the connector kind picker (B3-32b: P-230).
//!
//! Mirrors `pi-pocket/src/server/extensions/pocket-relay/index.js:344-1015`.
//! Secrets are write-only: a saved secret is never shown again (only `"Set"`, `Replace`, `Clear`),
//! and secret draft text is redacted from `Debug` output and held in `.secure()` `TextEdit`s.

use std::collections::HashMap;
use std::fmt;

use pp_protocol::ConversationId;
use pp_protocol::types::{
    RelayConnectorField, RelayConnectorInput, RelayConnectorKind, RelayConnectorView,
    RelayConnectorsResponse, RelaySecretChange, RelaySessionRef,
};
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextArea, TextInput};
use serde_json::{Number, Value};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, choice_pill, compact_btn, compact_icon_btn, danger_compact_icon_btn,
    danger_icon_btn, modal_header, secondary_btn, sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

use super::RELAY_ICON;
use super::list::{now_ms, render_error_box, render_status_block, render_switch, session_label};

const MAX_NAME: usize = 60;
const MAX_INSTRUCTIONS: usize = 2000;
const MAX_OWNERS: usize = 20;
const MAX_OWNER_LEN: usize = 100;
const PER_HOUR_MIN: u32 = 1;
const PER_HOUR_MAX: u32 = 600;
const PER_AUTHOR_MIN: u32 = 1;
const PER_AUTHOR_MAX: u32 = 120;

/// Active view inside the Relay modal sheet.
#[derive(Debug, Default)]
pub(crate) enum RelaySheetView {
    #[default]
    List,
    PickKind,
    Form(Box<RelayFormState>),
}

/// Edit state of one secret field on the form (`pocket-relay/index.js:381-458`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SecretMode {
    /// Leave the server's saved secret untouched (or unset if none exists).
    #[default]
    Keep,
    /// User is entering a new secret value to send on save.
    Replace,
    /// User marked a saved secret to be cleared (`null`) on save.
    Clear,
}

/// Write-only draft for one secret field. `Debug` never prints the secret text.
pub(crate) struct RelaySecretDraft {
    pub mode: SecretMode,
    pub edit: TextEdit,
}

impl RelaySecretDraft {
    pub(crate) fn new() -> Self {
        Self {
            mode: SecretMode::Keep,
            edit: TextEdit::default().secure(),
        }
    }
}

impl Default for RelaySecretDraft {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for RelaySecretDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelaySecretDraft")
            .field("mode", &self.mode)
            .field("has_text", &(!self.edit.text.is_empty()))
            .finish()
    }
}

/// Form state for creating or editing a relay connector. Stored boxed inside `RelaySheetView`.
pub(crate) struct RelayFormState {
    /// `None` when adding a new connector, `Some(id)` when editing an existing one.
    pub editing_id: Option<String>,
    pub kind: String,
    pub name_edit: TextEdit,
    pub target: Option<ConversationId>,
    pub session_picker_open: bool,
    pub text_edits: HashMap<String, TextEdit>,
    pub bool_values: HashMap<String, bool>,
    pub choice_values: HashMap<String, String>,
    pub secret_values: HashMap<String, RelaySecretDraft>,
    pub instructions_edit: TextEdit,
    pub owners_edit: TextEdit,
    pub mention_only: bool,
    pub per_hour_edit: TextEdit,
    pub per_author_edit: TextEdit,
    pub enabled: bool,
    /// Client-side validation failure: `(field_key, message)`.
    pub invalid: Option<(String, String)>,
    /// Server-side error from POST/PUT/DELETE (already routed through `user_facing_error`).
    pub save_error: Option<String>,
    pub saving: bool,
    pub confirm_delete: bool,
}

impl fmt::Debug for RelayFormState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut secret_modes: Vec<(&String, SecretMode)> = self
            .secret_values
            .iter()
            .map(|(k, v)| (k, v.mode))
            .collect();
        secret_modes.sort_by(|a, b| a.0.cmp(b.0));
        f.debug_struct("RelayFormState")
            .field("editing_id", &self.editing_id)
            .field("kind", &self.kind)
            .field("name", &self.name_edit.text)
            .field("target", &self.target)
            .field("enabled", &self.enabled)
            .field("mention_only", &self.mention_only)
            .field("secret_modes", &secret_modes)
            .field("saving", &self.saving)
            .field("invalid", &self.invalid)
            .field("save_error", &self.save_error)
            .finish()
    }
}

fn json_value_to_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn start_field_string(field: &RelayConnectorField, values: Option<&HashMap<String, Value>>) -> String {
    let raw = values
        .and_then(|map| map.get(&field.name))
        .or(field.default.as_ref());
    match raw {
        Some(v) if !v.is_null() => json_value_to_string(v),
        _ if field.field_type == "choice" => field
            .choices
            .first()
            .map(|c| c.value.clone())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn start_field_bool(field: &RelayConnectorField, values: Option<&HashMap<String, Value>>) -> bool {
    values
        .and_then(|map| map.get(&field.name))
        .or(field.default.as_ref())
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn parse_owner_ids(raw: &str) -> Vec<String> {
    raw.split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn author_limit_visible(kind: &RelayConnectorKind, form: &RelayFormState) -> bool {
    match &kind.author_limit {
        Value::Bool(b) => *b,
        Value::Null => true,
        Value::String(field_name) => {
            if let Some(ed) = form.text_edits.get(field_name) {
                !ed.text.trim().is_empty()
            } else if let Some(ch) = form.choice_values.get(field_name) {
                !ch.trim().is_empty()
            } else {
                form.bool_values.get(field_name).copied().unwrap_or(false)
            }
        }
        _ => false,
    }
}

impl RelayFormState {
    /// Initializes a blank Add form for `kind`, matching `pocket-relay/index.js:652-679`.
    pub(crate) fn for_add(
        kind: &RelayConnectorKind,
        sessions: &[RelaySessionRef],
        active_session: Option<ConversationId>,
    ) -> Self {
        let mut text_edits = HashMap::new();
        let mut bool_values = HashMap::new();
        let mut choice_values = HashMap::new();
        let mut secret_values = HashMap::new();

        for field in &kind.fields {
            match field.field_type.as_str() {
                "secret" => {
                    secret_values.insert(field.name.clone(), RelaySecretDraft::new());
                }
                "boolean" => {
                    bool_values.insert(field.name.clone(), start_field_bool(field, None));
                }
                "choice" => {
                    choice_values.insert(field.name.clone(), start_field_string(field, None));
                }
                _ => {
                    text_edits.insert(
                        field.name.clone(),
                        TextEdit::new(start_field_string(field, None)),
                    );
                }
            }
        }

        let target = active_session
            .filter(|id| sessions.iter().any(|s| !s.archived && s.id == *id))
            .or_else(|| sessions.iter().find(|s| !s.archived).map(|s| s.id));

        Self {
            editing_id: None,
            kind: kind.kind.clone(),
            name_edit: TextEdit::new(&kind.label),
            target,
            session_picker_open: false,
            text_edits,
            bool_values,
            choice_values,
            secret_values,
            instructions_edit: TextEdit::default(),
            owners_edit: TextEdit::default(),
            mention_only: false,
            per_hour_edit: TextEdit::new("30"),
            per_author_edit: TextEdit::new("10"),
            enabled: true,
            invalid: None,
            save_error: None,
            saving: false,
            confirm_delete: false,
        }
    }

    /// Initializes an Edit form for an existing `connector`. Never populates any secret value.
    pub(crate) fn for_edit(
        connector: &RelayConnectorView,
        kind: Option<&RelayConnectorKind>,
    ) -> Self {
        let mut text_edits = HashMap::new();
        let mut bool_values = HashMap::new();
        let mut choice_values = HashMap::new();
        let mut secret_values = HashMap::new();

        if let Some(kind) = kind {
            for field in &kind.fields {
                match field.field_type.as_str() {
                    "secret" => {
                        secret_values.insert(field.name.clone(), RelaySecretDraft::new());
                    }
                    "boolean" => {
                        bool_values.insert(
                            field.name.clone(),
                            start_field_bool(field, Some(&connector.values)),
                        );
                    }
                    "choice" => {
                        choice_values.insert(
                            field.name.clone(),
                            start_field_string(field, Some(&connector.values)),
                        );
                    }
                    _ => {
                        text_edits.insert(
                            field.name.clone(),
                            TextEdit::new(start_field_string(field, Some(&connector.values))),
                        );
                    }
                }
            }
        }

        let per_hour = if connector.per_hour == 0 {
            30
        } else {
            connector.per_hour
        };
        let per_author = if connector.per_author == 0 {
            10
        } else {
            connector.per_author
        };

        Self {
            editing_id: Some(connector.id.clone()),
            kind: connector.kind.clone(),
            name_edit: TextEdit::new(&connector.name),
            target: Some(connector.target),
            session_picker_open: false,
            text_edits,
            bool_values,
            choice_values,
            secret_values,
            instructions_edit: TextEdit::new(&connector.instructions),
            owners_edit: TextEdit::new(connector.owner_ids.join("\n")),
            mention_only: connector.mention_only,
            per_hour_edit: TextEdit::new(per_hour.to_string()),
            per_author_edit: TextEdit::new(per_author.to_string()),
            enabled: connector.enabled,
            invalid: None,
            save_error: None,
            saving: false,
            confirm_delete: false,
        }
    }
}

fn secret_is_set(connector: Option<&RelayConnectorView>, name: &str) -> bool {
    connector
        .and_then(|c| c.secrets.get(name).copied())
        .unwrap_or(false)
}

/// Validates the form before submit (`pocket-relay/index.js:531-613`).
pub(crate) fn validate_form(
    form: &RelayFormState,
    kind: &RelayConnectorKind,
    connector: Option<&RelayConnectorView>,
) -> Result<(), (String, String)> {
    let name = form.name_edit.text.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err((
            "relay-name".into(),
            format!("A name is 1 to {MAX_NAME} characters."),
        ));
    }

    if form.target.is_none() {
        return Err((
            "relay-target".into(),
            "Choose the session that gets the messages.".into(),
        ));
    }

    for field in &kind.fields {
        let at = format!("relay-field-{}", field.name);
        match field.field_type.as_str() {
            "secret" => {
                let is_set = secret_is_set(connector, &field.name);
                let draft = form.secret_values.get(&field.name);
                let has = match draft {
                    Some(d) => match d.mode {
                        SecretMode::Replace => !d.edit.text.trim().is_empty(),
                        SecretMode::Clear => false,
                        SecretMode::Keep => {
                            if is_set {
                                true
                            } else {
                                !d.edit.text.trim().is_empty()
                            }
                        }
                    },
                    None => is_set,
                };
                if field.required && !has {
                    return Err((at, format!("Fill in {}.", field.label)));
                }
            }
            "number" => {
                let raw = form
                    .text_edits
                    .get(&field.name)
                    .map(|e| e.text.trim())
                    .unwrap_or("");
                if raw.is_empty() {
                    if field.required {
                        return Err((at, format!("Fill in {}.", field.label)));
                    }
                } else {
                    let parsed = raw.parse::<f64>().ok().filter(|n| n.is_finite());
                    let low = field.min.unwrap_or(f64::NEG_INFINITY);
                    let high = field.max.unwrap_or(f64::INFINITY);
                    let ok = parsed.is_some_and(|n| n >= low && n <= high);
                    if !ok {
                        let msg = if low.is_finite() && high.is_finite() {
                            format!("{} is a number from {low} to {high}.", field.label)
                        } else {
                            format!("{} is a number.", field.label)
                        };
                        return Err((at, msg));
                    }
                }
            }
            "boolean" => {}
            "choice" => {
                let raw = form
                    .choice_values
                    .get(&field.name)
                    .map(String::as_str)
                    .unwrap_or("");
                if field.required && raw.trim().is_empty() {
                    return Err((at, format!("Fill in {}.", field.label)));
                }
            }
            _ => {
                let raw = form
                    .text_edits
                    .get(&field.name)
                    .map(|e| e.text.trim())
                    .unwrap_or("");
                if field.required && raw.is_empty() {
                    return Err((at, format!("Fill in {}.", field.label)));
                }
            }
        }
    }

    if form.instructions_edit.text.chars().count() > MAX_INSTRUCTIONS {
        return Err((
            "relay-instructions".into(),
            format!("Instructions are {MAX_INSTRUCTIONS} characters at most."),
        ));
    }

    let owners = parse_owner_ids(&form.owners_edit.text);
    if owners.len() > MAX_OWNERS {
        return Err((
            "relay-owners".into(),
            format!("List {MAX_OWNERS} owner IDs at most."),
        ));
    }
    if owners.iter().any(|id| id.chars().count() > MAX_OWNER_LEN) {
        return Err((
            "relay-owners".into(),
            format!("An owner ID is {MAX_OWNER_LEN} characters at most."),
        ));
    }

    let per_hour = form.per_hour_edit.text.trim().parse::<u32>().ok();
    if !per_hour.is_some_and(|n| (PER_HOUR_MIN..=PER_HOUR_MAX).contains(&n)) {
        return Err((
            "relay-per-hour".into(),
            format!(
                "The limit per hour is a whole number from {PER_HOUR_MIN} to {PER_HOUR_MAX}."
            ),
        ));
    }

    let per_author = form.per_author_edit.text.trim().parse::<u32>().ok();
    if !per_author.is_some_and(|n| (PER_AUTHOR_MIN..=PER_AUTHOR_MAX).contains(&n)) {
        return Err((
            "relay-author".into(),
            format!(
                "The limit per author is a whole number from {PER_AUTHOR_MIN} to {PER_AUTHOR_MAX}."
            ),
        ));
    }

    Ok(())
}

/// Converts a validated form into a `RelayConnectorInput` (`pocket-relay/index.js:615-650`).
pub(crate) fn build_connector_input(
    form: &RelayFormState,
    kind: &RelayConnectorKind,
    connector: Option<&RelayConnectorView>,
) -> RelayConnectorInput {
    let mut values = HashMap::new();
    let mut secrets = HashMap::new();

    for field in &kind.fields {
        match field.field_type.as_str() {
            "secret" => {
                let is_set = secret_is_set(connector, &field.name);
                if let Some(draft) = form.secret_values.get(&field.name) {
                    match draft.mode {
                        SecretMode::Clear => {
                            secrets.insert(field.name.clone(), RelaySecretChange::Clear);
                        }
                        SecretMode::Replace => {
                            let trimmed = draft.edit.text.trim();
                            if !trimmed.is_empty() {
                                secrets.insert(
                                    field.name.clone(),
                                    RelaySecretChange::Set(trimmed.to_string()),
                                );
                            }
                        }
                        SecretMode::Keep => {
                            if !is_set {
                                let trimmed = draft.edit.text.trim();
                                if !trimmed.is_empty() {
                                    secrets.insert(
                                        field.name.clone(),
                                        RelaySecretChange::Set(trimmed.to_string()),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            "number" => {
                if let Some(raw) = form
                    .text_edits
                    .get(&field.name)
                    .map(|e| e.text.trim())
                    .filter(|s| !s.is_empty())
                {
                    if let Ok(i) = raw.parse::<i64>() {
                        values.insert(field.name.clone(), Value::Number(Number::from(i)));
                    } else if let Ok(f) = raw.parse::<f64>()
                        && let Some(num) = Number::from_f64(f)
                    {
                        values.insert(field.name.clone(), Value::Number(num));
                    }
                }
            }
            "boolean" => {
                let val = form.bool_values.get(&field.name).copied().unwrap_or(false);
                values.insert(field.name.clone(), Value::Bool(val));
            }
            "choice" => {
                let val = form
                    .choice_values
                    .get(&field.name)
                    .cloned()
                    .unwrap_or_default();
                values.insert(field.name.clone(), Value::String(val));
            }
            "textarea" => {
                let val = form
                    .text_edits
                    .get(&field.name)
                    .map(|e| e.text.clone())
                    .unwrap_or_default();
                values.insert(field.name.clone(), Value::String(val));
            }
            _ => {
                let val = form
                    .text_edits
                    .get(&field.name)
                    .map(|e| e.text.trim().to_string())
                    .unwrap_or_default();
                values.insert(field.name.clone(), Value::String(val));
            }
        }
    }

    let per_hour = form
        .per_hour_edit
        .text
        .trim()
        .parse::<u32>()
        .unwrap_or(30);
    let per_author = form
        .per_author_edit
        .text
        .trim()
        .parse::<u32>()
        .unwrap_or(10);

    RelayConnectorInput {
        name: form.name_edit.text.trim().to_string(),
        kind: kind.kind.clone(),
        enabled: form.enabled,
        target: form.target.unwrap_or(0),
        instructions: form.instructions_edit.text.clone(),
        owner_ids: parse_owner_ids(&form.owners_edit.text),
        mention_only: if kind.mentions {
            form.mention_only
        } else {
            false
        },
        per_hour,
        per_author,
        values,
        secrets,
    }
}

fn form_mut(st: &mut DesktopState) -> Option<&mut RelayFormState> {
    match &mut st.relay_ui.view {
        RelaySheetView::Form(form) => Some(form),
        _ => None,
    }
}

fn submit_relay_form(st: &mut DesktopState) {
    let Some((editing_id, kind_clone, connector_clone)) = (|| {
        let form = match &st.relay_ui.view {
            RelaySheetView::Form(f) => f,
            _ => return None,
        };
        let resp = st.relay_ui.data.as_ref()?;
        let connector = form
            .editing_id
            .as_deref()
            .and_then(|id| resp.connectors.iter().find(|c| c.id == id))
            .cloned();
        let kind_name = connector
            .as_ref()
            .map(|c| c.kind.as_str())
            .unwrap_or(form.kind.as_str());
        let kind = resp.kinds.iter().find(|k| k.kind == kind_name)?.clone();
        Some((form.editing_id.clone(), kind, connector))
    })() else {
        return;
    };

    let validation = match &st.relay_ui.view {
        RelaySheetView::Form(form) => validate_form(form, &kind_clone, connector_clone.as_ref()),
        _ => return,
    };

    if let Err((at, msg)) = validation {
        if let Some(form) = form_mut(st) {
            form.invalid = Some((at, msg));
            form.save_error = None;
        }
        return;
    }

    let input = match &st.relay_ui.view {
        RelaySheetView::Form(form) => {
            build_connector_input(form, &kind_clone, connector_clone.as_ref())
        }
        _ => return,
    };

    if let Some(form) = form_mut(st) {
        form.invalid = None;
        form.save_error = None;
        form.saving = true;
    }

    match editing_id {
        Some(id) => {
            st.send_command(BackendCommand::UpdateRelayConnector {
                id,
                input: Box::new(input),
            });
        }
        None => {
            st.send_command(BackendCommand::CreateRelayConnector {
                input: Box::new(input),
            });
        }
    }
}

fn render_field_label(
    label: &str,
    note: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut r = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(text(label).font(k.ty.small_medium).color(t.text).flow());
    if let Some(note_text) = note {
        r = r.child(text(note_text).font(k.ty.small).color(t.muted).flow());
    }
    r
}

fn render_validation_note(
    field_key: &str,
    invalid: Option<&(String, String)>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let (at, msg) = invalid?;
    if at != field_key {
        return None;
    }
    Some(
        text(msg)
            .key(format!("relay-invalid-{field_key}"))
            .font(k.ty.small)
            .color(t.err)
            .flow(),
    )
}

fn render_secret_control(
    field: &RelayConnectorField,
    is_set: bool,
    draft: &RelaySecretDraft,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let name = field.name.clone();
    if draft.mode == SecretMode::Replace || (!is_set && draft.mode != SecretMode::Clear) {
        let placeholder = field
            .placeholder
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(if is_set { "New value" } else { "" });

        let name_edit = name.clone();
        let name_change = name.clone();
        let input_el = if field.multiline {
            TextArea::new(&draft.edit)
                .secure()
                .label(&field.label)
                .placeholder(placeholder)
                .width(None)
                .rows(3)
                .max_height(110.0)
                .return_inserts_newline(true)
                .on_edit(move |st: &mut DesktopState| {
                    let form = match &mut st.relay_ui.view {
                        RelaySheetView::Form(f) => f,
                        _ => unreachable!("relay form edit callback outside form view"),
                    };
                    &mut form
                        .secret_values
                        .entry(name_edit.clone())
                        .or_default()
                        .edit
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    if let Some(form) = form_mut(st) {
                        form.invalid = None;
                        let entry = form.secret_values.entry(name_change.clone()).or_default();
                        entry.mode = SecretMode::Replace;
                    }
                })
                .build(k)
        } else {
            TextInput::new(&draft.edit)
                .secure()
                .label(&field.label)
                .placeholder(placeholder)
                .width(None)
                .on_edit(move |st: &mut DesktopState| {
                    let form = match &mut st.relay_ui.view {
                        RelaySheetView::Form(f) => f,
                        _ => unreachable!("relay form edit callback outside form view"),
                    };
                    &mut form
                        .secret_values
                        .entry(name_edit.clone())
                        .or_default()
                        .edit
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    if let Some(form) = form_mut(st) {
                        form.invalid = None;
                        let entry = form.secret_values.entry(name_change.clone()).or_default();
                        entry.mode = SecretMode::Replace;
                    }
                })
                .build(k)
        };

        let mut line = row()
            .key(format!("relay-secret-edit-{name}"))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(
                col()
                    .key(format!("relay-field-{name}"))
                    .grow(1.0)
                    .min_w(0.0)
                    .child(input_el),
            );

        if is_set {
            let name_keep = name.clone();
            let keep_label = format!("Keep the {} that is set", field.label);
            let keep_body = row()
                .key(format!("relay-secret-keep-{name}"))
                .px(9.0)
                .py(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair_strong)
                .hover_fill(k.c.hover)
                .child(text("Keep").font(k.ty.small_medium).color(t.text));
            line = line.child(sheet_button(
                keep_body,
                keep_label,
                false,
                k,
                move |st: &mut DesktopState| {
                    if let Some(form) = form_mut(st) {
                        form.invalid = None;
                        form.secret_values
                            .insert(name_keep.clone(), RelaySecretDraft::new());
                    }
                },
            ));
        }

        return line;
    }

    if draft.mode == SecretMode::Clear {
        let name_undo = name.clone();
        return row()
            .key(format!("relay-field-{name}"))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .child(
                badge_pill("Clears on save", t.warn, t.warn_soft, k, t)
                    .key(format!("relay-secret-status-{name}")),
            )
            .child(compact_btn(
                format!("relay-secret-undo-{name}"),
                "Undo",
                k,
                t,
                move |st: &mut DesktopState| {
                    if let Some(form) = form_mut(st) {
                        form.invalid = None;
                        form.secret_values
                            .insert(name_undo.clone(), RelaySecretDraft::new());
                    }
                },
            ));
    }

    // Secret is set on the server and currently kept: show "Set" + Replace + Clear.
    let name_replace = name.clone();
    let replace_label = format!("Replace {}", field.label);
    let replace_body = row()
        .key(format!("relay-secret-replace-{name}"))
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(text("Replace").font(k.ty.small_medium).color(t.text));
    let replace_btn = sheet_button(
        replace_body,
        replace_label,
        false,
        k,
        move |st: &mut DesktopState| {
            if let Some(form) = form_mut(st) {
                form.invalid = None;
                form.secret_values.insert(
                    name_replace.clone(),
                    RelaySecretDraft {
                        mode: SecretMode::Replace,
                        edit: TextEdit::default().secure(),
                    },
                );
            }
        },
    );

    let name_clear = name.clone();
    let clear_label = format!("Clear {}", field.label);
    let clear_body = row()
        .key(format!("relay-secret-clear-{name}"))
        .px(9.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .hover_fill(k.c.hover)
        .child(text("Clear").font(k.ty.small_medium).color(t.muted));
    let clear_btn = sheet_button(
        clear_body,
        clear_label,
        false,
        k,
        move |st: &mut DesktopState| {
            if let Some(form) = form_mut(st) {
                form.invalid = None;
                form.secret_values.insert(
                    name_clear.clone(),
                    RelaySecretDraft {
                        mode: SecretMode::Clear,
                        edit: TextEdit::default().secure(),
                    },
                );
            }
        },
    );

    row()
        .key(format!("relay-field-{name}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            badge_pill("Set", t.ok, t.ok_soft, k, t)
                .key(format!("relay-secret-status-{name}")),
        )
        .child(replace_btn)
        .child(clear_btn)
}

fn render_dynamic_field(
    field: &RelayConnectorField,
    form: &RelayFormState,
    connector: Option<&RelayConnectorView>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let field_key = format!("relay-field-{}", field.name);
    let desc_el = field
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|d| text(d).font(k.ty.small).color(t.muted).flow());

    if field.field_type == "boolean" {
        let on = form
            .bool_values
            .get(&field.name)
            .copied()
            .unwrap_or(false);
        let fname = field.name.clone();
        let mut block = col()
            .key(format!("relay-field-wrap-{}", field.name))
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .items_center()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                text(&field.label)
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .flow(),
                            ),
                    )
                    .child(render_switch(
                        field_key,
                        &field.label,
                        on,
                        form.saving,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                                f.bool_values.insert(fname.clone(), !on);
                            }
                        },
                    )),
            );
        if let Some(d) = desc_el {
            block = block.child(d);
        }
        return block;
    }

    let is_set = secret_is_set(connector, &field.name);
    let optional = !field.required
        && matches!(
            field.field_type.as_str(),
            "text" | "textarea" | "number"
        );
    let note = if field.field_type == "secret" && !is_set {
        Some("Not set")
    } else if optional {
        Some("(optional)")
    } else {
        None
    };

    let control = match field.field_type.as_str() {
        "secret" => {
            let empty_secret = RelaySecretDraft::new();
            let draft = form
                .secret_values
                .get(&field.name)
                .unwrap_or(&empty_secret);
            render_secret_control(field, is_set, draft, k, t)
        }
        "choice" => {
            let current = form
                .choice_values
                .get(&field.name)
                .map(String::as_str)
                .unwrap_or("");
            let mut pills = row()
                .key(field_key.clone())
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center();
            for choice in &field.choices {
                let active = current == choice.value;
                let fname = field.name.clone();
                let val = choice.value.clone();
                let label = if choice.label.trim().is_empty() {
                    choice.value.as_str()
                } else {
                    choice.label.as_str()
                };
                pills = pills.child(choice_pill(
                    format!("relay-choice-{}-{}", field.name, choice.value),
                    label,
                    active,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.invalid = None;
                            f.choice_values.insert(fname.clone(), val.clone());
                        }
                    },
                ));
            }
            pills
        }
        "textarea" => {
            let empty = TextEdit::default();
            let edit_ref = form.text_edits.get(&field.name).unwrap_or(&empty);
            let fname_edit = field.name.clone();
            let placeholder = field.placeholder.as_deref().unwrap_or("");
            col()
                .key(field_key.clone())
                .w_full()
                .min_w(0.0)
                .child(
                    TextArea::new(edit_ref)
                        .label(&field.label)
                        .placeholder(placeholder)
                        .width(None)
                        .rows(3)
                        .max_height(110.0)
                        .return_inserts_newline(true)
                        .on_edit(move |st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay form textarea callback outside form view"),
                            };
                            f.text_edits.entry(fname_edit.clone()).or_default()
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                )
        }
        _ => {
            // "text" or "number"
            let empty = TextEdit::default();
            let edit_ref = form.text_edits.get(&field.name).unwrap_or(&empty);
            let fname_edit = field.name.clone();
            let placeholder = if let Some(ph) = field.placeholder.as_deref().filter(|s| !s.is_empty())
            {
                ph.to_string()
            } else if field.field_type == "number" {
                match (field.min, field.max) {
                    (Some(lo), Some(hi)) => format!("{lo}..{hi}"),
                    (Some(lo), None) => format!(">= {lo}"),
                    (None, Some(hi)) => format!("<= {hi}"),
                    (None, None) => String::new(),
                }
            } else {
                String::new()
            };
            col()
                .key(field_key.clone())
                .w_full()
                .min_w(0.0)
                .child(
                    TextInput::new(edit_ref)
                        .label(&field.label)
                        .placeholder(placeholder)
                        .width(None)
                        .on_edit(move |st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay form input callback outside form view"),
                            };
                            f.text_edits.entry(fname_edit.clone()).or_default()
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                )
        }
    };

    let mut block = col()
        .key(format!("relay-field-wrap-{}", field.name))
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .child(render_field_label(&field.label, note, k, t))
        .child(control);

    if let Some(err_el) = render_validation_note(&field_key, form.invalid.as_ref(), k, t) {
        block = block.child(err_el);
    }
    if let Some(d) = desc_el {
        block = block.child(d);
    }
    block
}

fn render_session_selector(
    form: &RelayFormState,
    resp: &RelayConnectorsResponse,
    connector: Option<&RelayConnectorView>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let current_label = match form.target {
        Some(id) => session_label(resp, id),
        None => "Choose a session".to_string(),
    };

    let trigger_body = row()
        .key("relay-target-trigger")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(&current_label)
                        .font(k.ty.small_medium)
                        .color(if form.target.is_some() { t.text } else { t.muted })
                        .flow(),
                ),
        )
        .child(icons::svg(&icons::CHEVRON_DOWN, 13.0, t.muted).a11y_hidden());

    let trigger = sheet_button(
        trigger_body,
        format!("Session: {current_label}"),
        form.saving,
        k,
        |st: &mut DesktopState| {
            if let Some(f) = form_mut(st) {
                f.session_picker_open = !f.session_picker_open;
            }
        },
    );

    let mut block = col()
        .key("relay-target")
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .child(render_field_label("Session", None, k, t))
        .child(trigger);

    if form.session_picker_open {
        let mut options: Vec<(ConversationId, String)> = Vec::new();
        if let Some(conn) = connector
            && !resp.sessions.iter().any(|s| s.id == conn.target)
        {
            options.push((conn.target, session_label(resp, conn.target)));
        }
        for s in &resp.sessions {
            if !s.archived || connector.is_some_and(|c| c.target == s.id) {
                let label = if s.archived {
                    format!("{} (archived)", s.title)
                } else {
                    s.title.clone()
                };
                options.push((s.id, label));
            }
        }

        let mut list = col()
            .key("relay-target-list")
            .w_full()
            .min_w(0.0)
            .padding(6.0)
            .gap(4.0)
            .radius(8.0)
            .fill(t.well)
            .border(1.0, t.hair_strong);

        if options.is_empty() {
            list = list.child(
                text("No open sessions available.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        } else {
            for (sid, title) in options {
                let selected = form.target == Some(sid);
                let opt_body = row()
                    .key(format!("relay-target-opt-{sid}"))
                    .w_full()
                    .min_w(0.0)
                    .px(9.0)
                    .py(6.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(if selected { t.brand_soft } else { Color::TRANSPARENT })
                    .border(
                        1.0,
                        if selected {
                            t.brand.alpha(0.45)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .hover_fill(if selected { t.brand_soft } else { k.c.hover })
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                text(&title)
                                    .font(k.ty.small_medium)
                                    .color(if selected { t.brand } else { t.text })
                                    .flow(),
                            ),
                    )
                    .child(if selected {
                        icons::svg(&icons::CHECK, 12.5, t.brand).a11y_hidden()
                    } else {
                        el().size(12.5, 12.5)
                    });
                list = list.child(sheet_toggle(
                    opt_body,
                    title,
                    None,
                    selected,
                    k,
                    move |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.target = Some(sid);
                            f.session_picker_open = false;
                            f.invalid = None;
                        }
                    },
                ));
            }
        }
        block = block.child(list);
    }

    if let Some(err_el) = render_validation_note("relay-target", form.invalid.as_ref(), k, t) {
        block = block.child(err_el);
    }

    block
}

fn render_primary_save_btn(saving: bool, k: &Kit, t: &PocketTokens) -> El {
    let label = if saving { "Saving…" } else { "Save" };
    let body = row()
        .key("relay-form-save")
        .px(14.0)
        .py(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, saving, k, submit_relay_form)
}

fn render_form_remove_confirm(connector: &RelayConnectorView, k: &Kit, t: &PocketTokens) -> El {
    let cid = connector.id.clone();
    let msg = format!(
        "Remove {}? Its messages stop. This cannot be undone.",
        connector.name
    );
    col()
        .key("relay-form-remove-confirm-box")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(8.0)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.42))
        .child(text(msg).font(k.ty.small).color(t.text).flow())
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .justify_end()
                .items_center()
                .child(compact_btn(
                    "relay-form-remove-cancel",
                    "Cancel",
                    k,
                    t,
                    |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.confirm_delete = false;
                        }
                    },
                ))
                .child(danger_compact_icon_btn(
                    "relay-form-remove-confirm",
                    &icons::TRASH,
                    12.0,
                    "Confirm delete",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.confirm_delete = false;
                            f.saving = true;
                            f.save_error = None;
                        }
                        st.relay_ui.busy_ids.insert(cid.clone());
                        st.relay_ui.row_errors.remove(&cid);
                        st.send_command(BackendCommand::DeleteRelayConnector { id: cid.clone() });
                    },
                )),
        )
}

/// Renders the kind picker view (`RelaySheetView::PickKind`, matching `pocket-relay/index.js:344-379`).
pub(super) fn render_kind_picker_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let back_btn = compact_icon_btn(
        "relay-back-btn",
        &icons::BACK,
        12.5,
        "Back",
        k,
        &t,
        |st: &mut DesktopState| {
            st.relay_ui.close_form();
        },
    );

    let header = modal_header(
        "relay",
        &RELAY_ICON,
        "Add connector",
        Some("Choose a kind of connector to connect to a session"),
        Some(back_btn),
        k,
        &t,
    );

    let mut body_inner = col()
        .key("relay-kind-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0);

    match s.relay_ui.data.as_ref() {
        None => {
            if let Some(err) = s.relay_ui.load_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "relay-kind-load-error".into(),
                    err,
                    k,
                    &t,
                ));
            } else {
                body_inner = body_inner.child(
                    text("Reading the kinds…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            }
        }
        Some(resp) if resp.kinds.is_empty() => {
            body_inner = body_inner.child(
                col()
                    .key("relay-kind-empty")
                    .w_full()
                    .min_w(0.0)
                    .padding(16.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(
                        text("No kinds of connector are loaded.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );
        }
        Some(resp) => {
            for kind in &resp.kinds {
                let kind_name = kind.kind.clone();
                let label = if kind.label.trim().is_empty() {
                    kind.kind.as_str()
                } else {
                    kind.label.as_str()
                };
                let capability = if kind.reply { "Read & reply" } else { "Read-only" };
                let (cap_fg, cap_bg) = if kind.reply {
                    (t.brand, t.brand_soft)
                } else {
                    (t.muted, t.well)
                };

                let mut info = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(8.0)
                            .flex_wrap()
                            .items_center()
                            .child(
                                text(label)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .flow(),
                            )
                            .child(badge_pill(capability, cap_fg, cap_bg, k, &t)),
                    );

                if let Some(desc) = kind
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    info = info.child(text(desc).font(k.ty.small).color(t.muted).flow());
                }

                let card_body = row()
                    .key(format!("relay-kind-{}", kind.kind))
                    .w_full()
                    .min_w(0.0)
                    .padding(12.0)
                    .gap(10.0)
                    .items_center()
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .hover_fill(k.c.hover)
                    .child(info)
                    .child(icons::svg(&icons::CHEVRON_RIGHT, 14.0, t.faint).a11y_hidden());

                body_inner = body_inner.child(sheet_button(
                    card_body,
                    format!("Add {label} connector"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        let Some(resp) = st.relay_ui.data.as_ref() else {
                            return;
                        };
                        let Some(found_kind) = resp.kinds.iter().find(|k| k.kind == kind_name)
                        else {
                            return;
                        };
                        let form = RelayFormState::for_add(
                            found_kind,
                            &resp.sessions,
                            st.app.active_session,
                        );
                        st.relay_ui.view = RelaySheetView::Form(Box::new(form));
                    },
                ));
            }
        }
    }

    col()
        .key("relay-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("relay-scroll")
                .w_full()
                .h(500.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_inner)
                .pocket_scroll_bar(k),
        )
}

/// Renders the Add or Edit connector form (`RelaySheetView::Form`, matching `pocket-relay/index.js:698-1015`).
pub(super) fn render_form_modal(s: &DesktopState, form: &RelayFormState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let is_edit = form.editing_id.is_some();

    let back_btn = compact_icon_btn(
        "relay-back-btn",
        &icons::BACK,
        12.5,
        "Back",
        k,
        &t,
        move |st: &mut DesktopState| {
            if is_edit {
                st.relay_ui.close_form();
            } else {
                st.relay_ui.open_kind_picker();
            }
        },
    );

    let resp_opt = s.relay_ui.data.as_ref();
    let connector = form
        .editing_id
        .as_deref()
        .and_then(|id| resp_opt.and_then(|r| r.connectors.iter().find(|c| c.id == id)));
    let kind_name = connector
        .map(|c| c.kind.as_str())
        .unwrap_or(form.kind.as_str());
    let kind_opt = resp_opt.and_then(|r| r.kinds.iter().find(|k| k.kind == kind_name));

    let title = if is_edit {
        "Edit connector"
    } else {
        "New connector"
    };
    let subtitle = if let Some(conn) = connector {
        conn.name.clone()
    } else if let Some(kind) = kind_opt {
        kind.label.clone()
    } else {
        form.kind.clone()
    };

    let header = modal_header(
        "relay",
        &RELAY_ICON,
        title,
        Some(&subtitle),
        Some(back_btn),
        k,
        &t,
    );

    let mut body_inner = col()
        .key("relay-form-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(12.0);

    match resp_opt {
        None => {
            if let Some(err) = s.relay_ui.load_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "relay-form-load-error".into(),
                    err,
                    k,
                    &t,
                ));
            } else {
                body_inner = body_inner.child(
                    text("Reading the connector…")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                );
            }
        }
        Some(_) if is_edit && connector.is_none() => {
            body_inner = body_inner
                .child(
                    text("This connector is gone.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .justify_end()
                        .child(secondary_btn(
                            "relay-form-back-list",
                            "Back to the list",
                            k,
                            &t,
                            |st: &mut DesktopState| st.relay_ui.close_form(),
                        )),
                );
        }
        Some(_) if kind_opt.is_none() => {
            body_inner = body_inner.child(
                text(format!("{kind_name} is not loaded."))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            if let Some(conn) = connector {
                body_inner = body_inner.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .padding(12.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .child(render_status_block(conn, now_ms(), k, &t)),
                );
            }
            if let Some(err) = form.save_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "relay-form-error".into(),
                    err,
                    k,
                    &t,
                ));
            }
            let mut footer = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .justify_end()
                .items_center();
            if connector.is_some() {
                footer = footer.child(danger_icon_btn(
                    "relay-form-remove",
                    &icons::TRASH,
                    12.5,
                    "Remove",
                    k,
                    &t,
                    |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.confirm_delete = !f.confirm_delete;
                        }
                    },
                ));
            }
            footer = footer.child(secondary_btn(
                "relay-form-back-list",
                "Back to the list",
                k,
                &t,
                |st: &mut DesktopState| st.relay_ui.close_form(),
            ));
            body_inner = body_inner.child(footer);
            if form.confirm_delete
                && let Some(conn) = connector
            {
                body_inner = body_inner.child(render_form_remove_confirm(conn, k, &t));
            }
        }
        Some(resp) => {
            let kind = kind_opt.expect("checked above");

            // Status summary card when editing an existing connector.
            if let Some(conn) = connector {
                body_inner = body_inner.child(
                    col()
                        .key("relay-form-status-card")
                        .w_full()
                        .min_w(0.0)
                        .padding(12.0)
                        .gap(8.0)
                        .radius(t.r_card)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .child(
                            text(&kind.label)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .flow(),
                        )
                        .child(render_status_block(conn, now_ms(), k, &t)),
                );
            }

            // Name
            let mut name_col = col()
                .key("relay-name")
                .w_full()
                .min_w(0.0)
                .gap(5.0)
                .child(render_field_label("Name", None, k, &t))
                .child(
                    TextInput::new(&form.name_edit)
                        .label("Name")
                        .placeholder(&kind.label)
                        .width(None)
                        .on_edit(|st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay name callback outside form view"),
                            };
                            &mut f.name_edit
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                );
            if let Some(err_el) = render_validation_note("relay-name", form.invalid.as_ref(), k, &t)
            {
                name_col = name_col.child(err_el);
            }
            body_inner = body_inner.child(name_col);

            // Target session
            body_inner = body_inner.child(render_session_selector(form, resp, connector, k, &t));

            // Dynamic per-kind fields
            for field in &kind.fields {
                body_inner =
                    body_inner.child(render_dynamic_field(field, form, connector, k, &t));
            }

            // Instructions (optional)
            let mut instr_col = col()
                .key("relay-instructions")
                .w_full()
                .min_w(0.0)
                .gap(5.0)
                .child(render_field_label("Instructions", Some("(optional)"), k, &t))
                .child(
                    TextArea::new(&form.instructions_edit)
                        .label("Instructions")
                        .placeholder("How Pi answers these messages")
                        .width(None)
                        .rows(4)
                        .max_height(120.0)
                        .return_inserts_newline(true)
                        .on_edit(|st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay instructions callback outside form view"),
                            };
                            &mut f.instructions_edit
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                );
            if let Some(err_el) =
                render_validation_note("relay-instructions", form.invalid.as_ref(), k, &t)
            {
                instr_col = instr_col.child(err_el);
            }
            body_inner = body_inner.child(instr_col);

            // Owner IDs (optional)
            let mut owners_col = col()
                .key("relay-owners")
                .w_full()
                .min_w(0.0)
                .gap(5.0)
                .child(render_field_label("Your IDs", Some("(optional)"), k, &t))
                .child(
                    TextArea::new(&form.owners_edit)
                        .label("Your IDs")
                        .placeholder("One on each line, or comma separated")
                        .width(None)
                        .rows(2)
                        .max_height(84.0)
                        .return_inserts_newline(true)
                        .on_edit(|st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay owners callback outside form view"),
                            };
                            &mut f.owners_edit
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                );
            if let Some(err_el) =
                render_validation_note("relay-owners", form.invalid.as_ref(), k, &t)
            {
                owners_col = owners_col.child(err_el);
            }
            owners_col = owners_col.child(
                text("Only authenticated account IDs match (not HTTP/RSS).")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
            body_inner = body_inner.child(owners_col);

            // Mention-only toggle
            if kind.mentions {
                let mention_on = form.mention_only;
                body_inner = body_inner.child(
                    row()
                        .key("relay-mention-only-row")
                        .w_full()
                        .min_w(0.0)
                        .gap(10.0)
                        .items_center()
                        .child(
                            col().grow(1.0).min_w(0.0).child(
                                text("Only messages that mention the bot")
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .flow(),
                            ),
                        )
                        .child(render_switch(
                            "relay-mention-only".into(),
                            "Only messages that mention the bot",
                            mention_on,
                            form.saving,
                            k,
                            &t,
                            move |st: &mut DesktopState| {
                                if let Some(f) = form_mut(st) {
                                    f.mention_only = !mention_on;
                                }
                            },
                        )),
                );
            }

            // Rate limits (per hour, and optionally per author per hour)
            let mut per_hour_col = col()
                .key("relay-per-hour")
                .grow(1.0)
                .min_w(0.0)
                .gap(5.0)
                .child(render_field_label("Messages per hour", None, k, &t))
                .child(
                    TextInput::new(&form.per_hour_edit)
                        .label("Messages per hour")
                        .placeholder("30")
                        .width(None)
                        .on_edit(|st: &mut DesktopState| {
                            let f = match &mut st.relay_ui.view {
                                RelaySheetView::Form(f) => f,
                                _ => unreachable!("relay per_hour callback outside form view"),
                            };
                            &mut f.per_hour_edit
                        })
                        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                            if let Some(f) = form_mut(st) {
                                f.invalid = None;
                            }
                        })
                        .build(k),
                );
            if let Some(err_el) =
                render_validation_note("relay-per-hour", form.invalid.as_ref(), k, &t)
            {
                per_hour_col = per_hour_col.child(err_el);
            }

            let mut limits_row = row()
                .key("relay-limits-pair")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(per_hour_col);

            if author_limit_visible(kind, form) {
                let mut per_author_col = col()
                    .key("relay-author")
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(5.0)
                    .child(render_field_label("Per author, per hour", None, k, &t))
                    .child(
                        TextInput::new(&form.per_author_edit)
                            .label("Per author, per hour")
                            .placeholder("10")
                            .width(None)
                            .on_edit(|st: &mut DesktopState| {
                                let f = match &mut st.relay_ui.view {
                                    RelaySheetView::Form(f) => f,
                                    _ => unreachable!("relay per_author callback outside form view"),
                                };
                                &mut f.per_author_edit
                            })
                            .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                                if let Some(f) = form_mut(st) {
                                    f.invalid = None;
                                }
                            })
                            .build(k),
                    );
                if let Some(err_el) =
                    render_validation_note("relay-author", form.invalid.as_ref(), k, &t)
                {
                    per_author_col = per_author_col.child(err_el);
                }
                limits_row = limits_row.child(per_author_col);
            }

            body_inner = body_inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(limits_row)
                    .child(
                        text("Messages past these limits are dropped.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            );

            // Connector on toggle
            let enabled_now = form.enabled;
            body_inner = body_inner.child(
                row()
                    .key("relay-enabled-row")
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .items_center()
                    .child(
                        col().grow(1.0).min_w(0.0).child(
                            text("Connector on")
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .flow(),
                        ),
                    )
                    .child(render_switch(
                        "relay-enabled".into(),
                        "Connector on",
                        enabled_now,
                        form.saving,
                        k,
                        &t,
                        move |st: &mut DesktopState| {
                            if let Some(f) = form_mut(st) {
                                f.enabled = !enabled_now;
                            }
                        },
                    )),
            );

            if let Some(err) = form.save_error.as_deref() {
                body_inner = body_inner.child(render_error_box(
                    "relay-form-error".into(),
                    err,
                    k,
                    &t,
                ));
            }

            // Action bar
            let mut footer = row()
                .key("relay-form-footer")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .items_center();

            if connector.is_some() {
                footer = footer.child(danger_icon_btn(
                    "relay-form-remove",
                    &icons::TRASH,
                    12.5,
                    "Remove",
                    k,
                    &t,
                    |st: &mut DesktopState| {
                        if let Some(f) = form_mut(st) {
                            f.confirm_delete = !f.confirm_delete;
                        }
                    },
                ));
            }

            footer = footer
                .child(el().grow(1.0))
                .child(secondary_btn(
                    "relay-form-cancel",
                    "Cancel",
                    k,
                    &t,
                    |st: &mut DesktopState| st.relay_ui.close_form(),
                ))
                .child(render_primary_save_btn(form.saving, k, &t));

            body_inner = body_inner.child(footer);

            if form.confirm_delete
                && let Some(conn) = connector
            {
                body_inner = body_inner.child(render_form_remove_confirm(conn, k, &t));
            }
        }
    }

    col()
        .key("relay-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .key("relay-scroll")
                .w_full()
                .h(500.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_inner)
                .pocket_scroll_bar(k),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ExtensionUiModuleInfo, RelayConnectorField, RelayConnectorKind, RelayConnectorStatus,
        RelayConnectorView, RelayConnectorsResponse, RelayFieldChoice, RelaySecretChange,
        RelaySessionRef,
    };
    use pp_state::ActiveModal;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn scroll_into_view(rt: &mut Runtime<DesktopState>, scroller_key: &str, key: &str, clock: &mut f64) {
        for _ in 0..16 {
            let scroller = rect_of(rt, scroller_key);
            let target = rect_of(rt, key);
            if target[1] >= scroller[1] + 4.0 && target[1] + target[3] <= scroller[1] + scroller[3] - 4.0 {
                break;
            }
            let delta = if target[1] + target[3] > scroller[1] + scroller[3] - 4.0 {
                -((target[1] + target[3]) - (scroller[1] + scroller[3] - 48.0)).max(120.0)
            } else {
                ((scroller[1] + 48.0) - target[1]).max(120.0)
            };
            rt.wheel(
                scroller[0] + scroller[2] * 0.5,
                scroller[1] + scroller[3] * 0.5,
                delta,
            );
            *clock += 0.1;
            rt.frame(*clock);
            settle(rt, clock);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        scroll_into_view(rt, "relay-scroll", key, clock);
        rt.click(key);
        *clock += 0.1;
        rt.frame(*clock);
        settle(rt, clock);
    }

    fn all_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .into_iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn discord_kind() -> RelayConnectorKind {
        RelayConnectorKind {
            kind: "discord".into(),
            label: "Discord".into(),
            description: Some("Connect a Discord bot to a session.".into()),
            shape: "stream".into(),
            mentions: true,
            author_limit: Value::Bool(true),
            reply: true,
            fields: vec![
                RelayConnectorField {
                    name: "token".into(),
                    label: "Bot token".into(),
                    field_type: "secret".into(),
                    required: true,
                    description: Some("Requires Message Content Intent.".into()),
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "channels".into(),
                    label: "Channels".into(),
                    field_type: "text".into(),
                    placeholder: Some("123456, 789012".into()),
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "directMessages".into(),
                    label: "Direct messages".into(),
                    field_type: "boolean".into(),
                    default: Some(Value::Bool(true)),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn http_kind() -> RelayConnectorKind {
        RelayConnectorKind {
            kind: "http".into(),
            label: "HTTP".into(),
            description: Some("Poll any JSON API.".into()),
            shape: "poll".into(),
            mentions: false,
            author_limit: Value::String("authorIdField".into()),
            reply: true,
            fields: vec![
                RelayConnectorField {
                    name: "url".into(),
                    label: "Poll URL".into(),
                    field_type: "text".into(),
                    required: true,
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "headers".into(),
                    label: "Poll headers".into(),
                    field_type: "secret".into(),
                    multiline: true,
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "interval".into(),
                    label: "Poll interval (seconds)".into(),
                    field_type: "number".into(),
                    default: Some(json!(60)),
                    min: Some(10.0),
                    max: Some(86400.0),
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "replyMethod".into(),
                    label: "Reply method".into(),
                    field_type: "choice".into(),
                    default: Some(json!("POST")),
                    choices: vec![
                        RelayFieldChoice {
                            value: "POST".into(),
                            label: "POST".into(),
                        },
                        RelayFieldChoice {
                            value: "PUT".into(),
                            label: "PUT".into(),
                        },
                    ],
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "replyTemplate".into(),
                    label: "Reply body".into(),
                    field_type: "textarea".into(),
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "authorIdField".into(),
                    label: "Author ID field".into(),
                    field_type: "text".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn setup_relay(
        kinds: Vec<RelayConnectorKind>,
        connectors: Vec<RelayConnectorView>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.active_session = Some(7);
        st.app.server_meta.ui.push(ExtensionUiModuleInfo {
            module: "pocket-relay".into(),
            title: "Relay".into(),
            url: "/x/pocket-relay/1/index.js".into(),
            tools: Vec::new(),
        });
        st.relay_ui.data = Some(RelayConnectorsResponse {
            kinds,
            connectors,
            sessions: vec![
                RelaySessionRef {
                    id: 7,
                    title: "Ops Inbox".into(),
                    archived: false,
                },
                RelaySessionRef {
                    id: 8,
                    title: "Team General".into(),
                    archived: false,
                },
            ],
        });
        st.app.active_modal = Some(ActiveModal::Relay);
        (st, rx)
    }

    #[test]
    fn b332b_p230_add_form_posts_create() {
        let (st, mut rx) = setup_relay(vec![discord_kind(), http_kind()], Vec::new());
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // 1. Open Kind Picker via Add connector button.
        click_key(&mut rt, "relay-add-btn", &mut clock);
        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::PickKind));
        assert_no_horizontal_overflow(&rt, "relay", "Relay kind picker");

        // 2. Pick Discord -> New connector form opens with defaults.
        click_key(&mut rt, "relay-kind-discord", &mut clock);
        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::Form(_)));
        assert_no_horizontal_overflow(&rt, "relay", "Relay add Discord form");

        // 3. Submitting without required Bot token fails validation and sends no command.
        click_key(&mut rt, "relay-form-save", &mut clock);
        assert!(rx.try_recv().is_err(), "invalid form must not send CreateRelayConnector");
        let joined_err = all_texts(&rt).join("\n");
        assert!(
            joined_err.contains("Fill in Bot token."),
            "expected required secret validation error:\n{joined_err}"
        );

        // 4. Fill name, required secret token, channels, and switch session to Team General (8).
        rt.update(|st, _tx| {
            if let RelaySheetView::Form(form) = &mut st.relay_ui.view {
                form.name_edit = TextEdit::new("Ops Discord");
                form.secret_values.insert(
                    "token".into(),
                    RelaySecretDraft {
                        mode: SecretMode::Replace,
                        edit: TextEdit::new("discord-secret-999").secure(),
                    },
                );
                form.text_edits
                    .insert("channels".into(), TextEdit::new("111, 222"));
                form.mention_only = true;
                // Debug representation must never leak secret values.
                let dbg = format!("{form:?}");
                assert!(
                    !dbg.contains("discord-secret-999"),
                    "Debug leaked secret: {dbg}"
                );
            }
        });
        settle(&mut rt, &mut clock);

        click_key(&mut rt, "relay-target-trigger", &mut clock);
        click_key(&mut rt, "relay-target-opt-8", &mut clock);
        click_key(&mut rt, "relay-form-save", &mut clock);

        let mut created_cmd = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::CreateRelayConnector { input } = cmd {
                created_cmd = Some(input);
            }
        }
        let input = created_cmd.expect("Save on Add form must send CreateRelayConnector");
        assert_eq!(input.name, "Ops Discord");
        assert_eq!(input.kind, "discord");
        assert_eq!(input.target, 8);
        assert!(input.enabled);
        assert!(input.mention_only);
        assert_eq!(input.per_hour, 30);
        assert_eq!(input.per_author, 10);
        assert_eq!(input.values.get("channels"), Some(&json!("111, 222")));
        assert_eq!(input.values.get("directMessages"), Some(&json!(true)));
        assert_eq!(
            input.secrets.get("token"),
            Some(&RelaySecretChange::Set("discord-secret-999".into()))
        );

        // 5. Server returns created view -> form closes to List, connector upserted, list reloads.
        let mut secrets = HashMap::new();
        secrets.insert("token".into(), true);
        rt.update(move |st, _tx| {
            st.apply_backend_event(BackendEvent::RelayConnectorCreated(Box::new(
                RelayConnectorView {
                    id: "c-created".into(),
                    name: "Ops Discord".into(),
                    kind: "discord".into(),
                    enabled: true,
                    target: 8,
                    per_hour: 30,
                    per_author: 10,
                    secrets,
                    status: RelayConnectorStatus {
                        state: "starting".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )));
        });
        settle(&mut rt, &mut clock);

        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::List));
        let mut reloaded = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadRelayConnectors) {
                reloaded = true;
            }
        }
        assert!(reloaded, "saving a new connector must reload the Relay list");
        let list_texts = all_texts(&rt).join("\n");
        assert!(list_texts.contains("Ops Discord"), "created connector missing:\n{list_texts}");
        assert!(!list_texts.contains("discord-secret-999"), "secret text must never appear in list");
        assert_no_horizontal_overflow(&rt, "relay", "Relay list after create");
    }

    #[test]
    fn b332b_p230_edit_keeps_secret_hidden() {
        let mut values = HashMap::new();
        values.insert("channels".into(), json!("424242"));
        values.insert("directMessages".into(), json!(true));
        let mut secrets = HashMap::new();
        secrets.insert("token".into(), true);
        let existing = RelayConnectorView {
            id: "c-discord".into(),
            name: "Team Discord".into(),
            kind: "discord".into(),
            enabled: true,
            target: 7,
            instructions: "Be concise".into(),
            owner_ids: vec!["owner-1".into()],
            mention_only: false,
            per_hour: 45,
            per_author: 12,
            values,
            secrets,
            status: RelayConnectorStatus {
                state: "running".into(),
                text: Some("Connected".into()),
                ..Default::default()
            },
            ..Default::default()
        };

        let (st, mut rx) = setup_relay(vec![discord_kind()], vec![existing]);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        // 1. Open Edit form from the card's Edit button.
        click_key(&mut rt, "relay-edit-c-discord", &mut clock);
        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::Form(_)));
        assert_no_horizontal_overflow(&rt, "relay", "Relay edit form with kept secret");

        // 2. Saved secret shows "Set" + "Replace" + "Clear", NOT an input box or secret value.
        assert!(has_key(&rt, "relay-secret-status-token"), "missing Set badge");
        assert!(has_key(&rt, "relay-secret-replace-token"), "missing Replace button");
        assert!(has_key(&rt, "relay-secret-clear-token"), "missing Clear button");
        assert!(
            !has_key(&rt, "relay-secret-edit-token"),
            "saved secret must stay hidden behind Set + Replace until Replace is clicked"
        );
        let texts = all_texts(&rt).join("\n");
        assert!(texts.contains("Set"), "expected 'Set' indicator:\n{texts}");
        assert!(texts.contains("Replace"), "expected 'Replace' button:\n{texts}");
        if let RelaySheetView::Form(form) = &rt.state.relay_ui.view {
            let draft = form.secret_values.get("token").expect("token draft");
            assert_eq!(draft.mode, SecretMode::Keep);
            assert!(draft.edit.text.is_empty());
            assert!(draft.edit.is_secure());
        }

        // 3. Edit name and save without touching the secret -> UpdateRelayConnector omits secret.
        rt.update(|st, _tx| {
            if let RelaySheetView::Form(form) = &mut st.relay_ui.view {
                form.name_edit = TextEdit::new("Team Discord Renamed");
            }
        });
        settle(&mut rt, &mut clock);
        click_key(&mut rt, "relay-form-save", &mut clock);

        let mut updated = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::UpdateRelayConnector { id, input } = cmd {
                updated = Some((id, input));
            }
        }
        let (id, input) = updated.expect("Save on Edit form must send UpdateRelayConnector");
        assert_eq!(id, "c-discord");
        assert_eq!(input.name, "Team Discord Renamed");
        assert!(
            input.secrets.is_empty(),
            "keeping an existing secret must omit it from UpdateRelayConnector.secrets"
        );
        assert_eq!(input.per_hour, 45);
        assert_eq!(input.per_author, 12);

        // Simulate save completion and verify list reload.
        let mut saved_secrets = HashMap::new();
        saved_secrets.insert("token".into(), true);
        rt.update(move |st, _tx| {
            st.apply_backend_event(BackendEvent::RelayConnectorSaved(Box::new(
                RelayConnectorView {
                    id: "c-discord".into(),
                    name: "Team Discord Renamed".into(),
                    kind: "discord".into(),
                    enabled: true,
                    target: 7,
                    per_hour: 45,
                    per_author: 12,
                    secrets: saved_secrets,
                    status: RelayConnectorStatus {
                        state: "running".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )));
        });
        settle(&mut rt, &mut clock);
        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::List));
        let mut reloaded = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::LoadRelayConnectors) {
                reloaded = true;
            }
        }
        assert!(reloaded, "saving an edited connector must reload the Relay list");

        // 4. Re-open Edit -> Replace reveals masked input + Keep; Keep hides it again; Replace + Save sends new secret.
        click_key(&mut rt, "relay-edit-c-discord", &mut clock);
        click_key(&mut rt, "relay-secret-replace-token", &mut clock);
        assert!(has_key(&rt, "relay-secret-edit-token"));
        assert!(has_key(&rt, "relay-secret-keep-token"));

        click_key(&mut rt, "relay-secret-keep-token", &mut clock);
        assert!(has_key(&rt, "relay-secret-replace-token"));
        assert!(!has_key(&rt, "relay-secret-edit-token"));

        click_key(&mut rt, "relay-secret-replace-token", &mut clock);
        rt.update(|st, _tx| {
            if let RelaySheetView::Form(form) = &mut st.relay_ui.view {
                let draft = form.secret_values.get_mut("token").expect("token draft");
                assert!(draft.edit.is_secure());
                draft.edit = TextEdit::new("rotated-secret-value").secure();
            }
        });
        settle(&mut rt, &mut clock);
        click_key(&mut rt, "relay-form-save", &mut clock);

        let mut rotated = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::UpdateRelayConnector { id, input } = cmd {
                rotated = Some((id, input));
            }
        }
        let (_, rotated_input) = rotated.expect("expected UpdateRelayConnector on secret replace");
        assert_eq!(
            rotated_input.secrets.get("token"),
            Some(&RelaySecretChange::Set("rotated-secret-value".into()))
        );
    }

    #[test]
    fn b332b_p230_http_field_types_clear_secret_and_save_error() {
        let mut values = HashMap::new();
        values.insert("url".into(), json!("https://api.example.com/events"));
        values.insert("interval".into(), json!(60));
        values.insert("replyMethod".into(), json!("POST"));
        let mut secrets = HashMap::new();
        secrets.insert("headers".into(), true);
        let existing = RelayConnectorView {
            id: "c-http".into(),
            name: "API Poller".into(),
            kind: "http".into(),
            enabled: true,
            target: 7,
            per_hour: 30,
            per_author: 10,
            values,
            secrets,
            status: RelayConnectorStatus {
                state: "running".into(),
                ..Default::default()
            },
            ..Default::default()
        };

        let (st, mut rx) = setup_relay(vec![http_kind()], vec![existing]);
        let mut rt = run(st, (720.0, 640.0));
        while rx.try_recv().is_ok() {}
        let mut clock = 2.0;

        click_key(&mut rt, "relay-edit-c-http", &mut clock);
        // Conditional authorLimit ("authorIdField") is hidden while authorIdField is empty.
        assert!(!has_key(&rt, "relay-author"));

        // Clear optional multiline secret, pick choice PUT, and set authorIdField.
        click_key(&mut rt, "relay-secret-clear-headers", &mut clock);
        assert!(all_texts(&rt).join("\n").contains("Clears on save"));
        click_key(&mut rt, "relay-choice-replyMethod-PUT", &mut clock);
        rt.update(|st, _tx| {
            if let RelaySheetView::Form(form) = &mut st.relay_ui.view {
                form.text_edits
                    .insert("authorIdField".into(), TextEdit::new("user.id"));
            }
        });
        settle(&mut rt, &mut clock);
        assert!(has_key(&rt, "relay-author"), "authorLimit field should appear once authorIdField is set");
        assert_no_horizontal_overflow(&rt, "relay", "HTTP edit form at 720px");

        click_key(&mut rt, "relay-form-save", &mut clock);
        let mut sent = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::UpdateRelayConnector { input, .. } = cmd {
                sent = Some(input);
            }
        }
        let input = sent.expect("expected UpdateRelayConnector for HTTP");
        assert_eq!(input.values.get("replyMethod"), Some(&json!("PUT")));
        assert_eq!(input.values.get("interval"), Some(&json!(60)));
        assert_eq!(input.secrets.get("headers"), Some(&RelaySecretChange::Clear));

        // Server error stays on the form, re-enables Save, and shows user-facing error text.
        rt.update(|st, _tx| {
            st.apply_backend_event(BackendEvent::RelayConnectorSaveFailed {
                error: "Another connector has this name.".into(),
            });
        });
        settle(&mut rt, &mut clock);
        assert!(matches!(rt.state.relay_ui.view, RelaySheetView::Form(ref f) if !f.saving));
        let texts = all_texts(&rt).join("\n");
        assert!(
            texts.contains("Another connector has this name."),
            "save error must appear in form:\n{texts}"
        );
        assert_no_horizontal_overflow(&rt, "relay", "HTTP edit form with server error");

        // Tab focus works across form buttons (T-46).
        let mut reached_back = false;
        for _ in 0..20 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("relay-back-btn") {
                reached_back = true;
                break;
            }
        }
        assert!(reached_back, "Tab inside Relay form must reach relay-back-btn");
    }

    #[test]
    fn b332b_p230_long_server_text_in_kind_picker_and_form_never_overflows() {
        let long = "VeryLongUnbreakableRelayKindAndFieldIdentifierWithoutSpaces_0123456789_abcdefghij";
        let kind = RelayConnectorKind {
            kind: "custom".into(),
            label: long.into(),
            description: Some(long.into()),
            shape: "poll".into(),
            mentions: true,
            author_limit: Value::Bool(true),
            reply: false,
            fields: vec![
                RelayConnectorField {
                    name: "secret_field".into(),
                    label: long.into(),
                    field_type: "secret".into(),
                    description: Some(long.into()),
                    required: true,
                    ..Default::default()
                },
                RelayConnectorField {
                    name: "text_field".into(),
                    label: long.into(),
                    field_type: "text".into(),
                    description: Some(long.into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let (mut st, _rx) = setup_relay(vec![kind], Vec::new());
        st.relay_ui.open_kind_picker();
        let mut rt = run(st, (720.0, 640.0));
        let mut clock = 2.0;

        assert_no_horizontal_overflow(&rt, "relay", "Kind picker with long server text");
        click_key(&mut rt, "relay-kind-custom", &mut clock);
        assert_no_horizontal_overflow(&rt, "relay", "Add form with long server text");
    }
}
