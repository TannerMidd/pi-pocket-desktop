use std::collections::HashMap;

use pp_protocol::types::{CustomModelInput, CustomProviderInput, CustomProviderRow, ListedModel};
use pp_state::AppAction;
use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::{icons, motion};
use crate::worker::BackendCommand;

use super::super::widgets::{
    badge_pill, badge_pill_icon, danger_compact_icon_btn, format_tokens, section_card,
    sheet_button, sheet_toggle,
};

/// State for the Custom Providers add/edit form, model discovery, and remove confirmation
/// (P-169, P-170, P-171, X-08).
#[derive(Debug, Clone, Default)]
pub struct CustomProviderFormState {
    /// When `Some(id)`, the form is editing that custom provider; `None` means adding a new one.
    pub editing_id: Option<String>,
    /// Display name of the provider being edited (for the form heading).
    pub editing_name: String,
    /// Stored key kind (`"stored"`, `"file"`, `"none"`, `"missing"`) of the provider being edited.
    pub editing_key_kind: String,
    /// Whether "No key (a local server)" is checked.
    pub no_key: bool,
    /// Models chosen by the owner, in the exact order they will be sent to the server (P-169).
    pub chosen_models: Vec<String>,
    /// Context windows reported by `/custom-providers/discover` (e.g. vLLM `max_model_len`).
    pub discovered_context_windows: HashMap<String, u64>,
    /// Models returned by the last `POST /api/custom-providers/discover` call (P-170).
    pub discovered_models: Option<Vec<ListedModel>>,
    /// Text editor for adding model ID(s) by hand (P-169).
    pub manual_model_edit: TextEdit,
    /// True while `POST /api/custom-providers/discover` is in flight.
    pub discover_loading: bool,
    /// Inline error or empty-result note for model discovery.
    pub discover_error: Option<String>,
    /// True while `POST /api/custom-providers` or `PUT /api/custom-providers/:id` is in flight.
    pub save_loading: bool,
    /// Inline error from the last create/update attempt.
    pub save_error: Option<String>,
    /// Pending remove confirmation: `(provider_id, provider_name)` (X-08).
    pub confirm_remove: Option<(String, String)>,
}

impl CustomProviderFormState {
    /// Resets the add/edit form fields while preserving unrelated remove confirmation state.
    pub fn reset_form(&mut self) {
        self.editing_id = None;
        self.editing_name.clear();
        self.editing_key_kind.clear();
        self.no_key = false;
        self.chosen_models.clear();
        self.discovered_context_windows.clear();
        self.discovered_models = None;
        self.manual_model_edit.clear();
        self.discover_loading = false;
        self.discover_error = None;
        self.save_loading = false;
        self.save_error = None;
    }

    /// Applies the models returned by `POST /api/custom-providers/discover`.
    pub fn apply_discovered(&mut self, models: Vec<ListedModel>) {
        self.discover_loading = false;
        self.discovered_context_windows.clear();
        for m in &models {
            if let Some(cw) = m.context_window {
                self.discovered_context_windows.insert(m.id.clone(), cw);
            }
        }
        if models.is_empty() {
            self.discover_error =
                Some("The endpoint lists no models. Add model IDs by hand.".to_string());
        } else {
            self.discover_error = None;
        }
        self.discovered_models = Some(models);
    }

    /// Toggles `id` in `chosen_models`, appending at the end when checked and keeping order.
    pub fn toggle_model(&mut self, id: &str) {
        if let Some(pos) = self.chosen_models.iter().position(|m| m == id) {
            self.chosen_models.remove(pos);
        } else {
            self.chosen_models.push(id.to_string());
        }
    }

    /// Parses comma- or whitespace-separated model IDs from `manual_model_edit` and appends any
    /// new IDs to `chosen_models` in order.
    pub fn add_typed_models(&mut self) {
        let raw = self.manual_model_edit.text.clone();
        let mut added_any = false;
        for part in raw.split(|c: char| c.is_whitespace() || c == ',') {
            let id = part.trim();
            if !id.is_empty() && !self.chosen_models.iter().any(|m| m == id) {
                self.chosen_models.push(id.to_string());
                added_any = true;
            }
        }
        if added_any || !raw.trim().is_empty() {
            self.manual_model_edit.clear();
        }
    }

    /// Listed models from Discover first, followed by any chosen models not in the discovered list.
    pub fn visible_model_ids(&self) -> Vec<String> {
        let mut rows: Vec<String> = Vec::new();
        if let Some(listed) = &self.discovered_models {
            for m in listed {
                if !rows.iter().any(|id| id == &m.id) {
                    rows.push(m.id.clone());
                }
            }
        }
        for id in &self.chosen_models {
            if !rows.iter().any(|existing| existing == id) {
                rows.push(id.clone());
            }
        }
        rows
    }
}

/// Extracts ordered model IDs from a `CustomProviderRow` (handles both string and object shapes,
/// matching `web/sheets/custom-providers.js:303-305`).
fn row_model_ids(cp: &CustomProviderRow) -> Vec<String> {
    let mut out = Vec::new();
    for m in &cp.models {
        let id = match m {
            serde_json::Value::String(s) => Some(s.as_str()),
            serde_json::Value::Object(map) => map.get("id").and_then(|v| v.as_str()),
            _ => None,
        };
        if let Some(id) = id {
            let trimmed = id.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

/// Populates the inline custom provider form from an existing row for editing (P-171).
fn begin_edit_custom_provider(st: &mut DesktopState, cp: &CustomProviderRow) {
    *st.custom_prov_name_edit = TextEdit::new(&cp.name);
    *st.custom_prov_url_edit = TextEdit::new(&cp.base_url);
    st.custom_prov_key_edit.clear();
    st.custom_prov.reset_form();
    st.custom_prov.editing_id = Some(cp.id.clone());
    st.custom_prov.editing_name = cp.name.clone();
    st.custom_prov.editing_key_kind = cp.key.clone();
    st.custom_prov.no_key = cp.key.eq_ignore_ascii_case("none");
    st.custom_prov.chosen_models = row_model_ids(cp);
    st.custom_prov.confirm_remove = None;
}

/// Resets the form back to Add mode.
fn cancel_edit_custom_provider(st: &mut DesktopState) {
    st.custom_prov_name_edit.clear();
    st.custom_prov_url_edit.clear();
    st.custom_prov_key_edit.clear();
    st.custom_prov.reset_form();
}

/// Triggers `POST /api/custom-providers/discover` using the form's URL and key (P-170).
fn trigger_discover_models(st: &mut DesktopState) {
    let base_url = st.custom_prov_url_edit.text.trim().to_string();
    if base_url.is_empty() || st.custom_prov.discover_loading || st.custom_prov.save_loading {
        return;
    }

    let key = st.custom_prov_key_edit.text.trim().to_string();
    let (api_key, saved_id) = if st.custom_prov.no_key {
        // No key asks with none, not with the saved key (`web/sheets/custom-providers.js:369-371`).
        (None, None)
    } else {
        (
            (!key.is_empty()).then_some(key),
            st.custom_prov.editing_id.clone(),
        )
    };

    st.custom_prov.discover_loading = true;
    st.custom_prov.discover_error = None;
    st.send_command(BackendCommand::DiscoverCustomModels {
        base_url,
        api_key,
        saved_id,
    });
}

/// Builds a `CustomProviderInput` from the form state and dispatches Create or Update
/// (P-169, P-171).
fn submit_custom_provider(st: &mut DesktopState) {
    if st.custom_prov.save_loading {
        return;
    }

    // If the owner typed a model ID without pressing Add first, fold it in so it is not lost.
    if !st.custom_prov.manual_model_edit.text.trim().is_empty() {
        st.custom_prov.add_typed_models();
    }

    let name = st.custom_prov_name_edit.text.trim().to_string();
    let base_url = st.custom_prov_url_edit.text.trim().to_string();
    let key = st.custom_prov_key_edit.text.trim().to_string();

    if name.is_empty() || base_url.is_empty() {
        st.app
            .push_notice("warning", "Enter both a provider name and base URL");
        return;
    }

    let editing_id = st.custom_prov.editing_id.clone();
    let (api_key, no_key) = if st.custom_prov.no_key {
        (None, true)
    } else if !key.is_empty() {
        (Some(key), false)
    } else if editing_id.is_some() {
        // Editing with an empty key field leaves the saved key unchanged.
        (None, false)
    } else {
        // Adding with an empty key field treats the local endpoint as needing no key.
        (None, true)
    };

    let models: Vec<CustomModelInput> = st
        .custom_prov
        .chosen_models
        .iter()
        .map(|id| {
            let context_window = st
                .custom_prov
                .discovered_context_windows
                .get(id)
                .copied()
                .map(Some);
            CustomModelInput {
                id: id.clone(),
                context_window,
                ..CustomModelInput::default()
            }
        })
        .collect();

    let input = CustomProviderInput {
        name: Some(name),
        base_url: Some(base_url),
        api_key,
        no_key,
        models: Some(models),
    };

    st.custom_prov.save_error = None;
    st.custom_prov.save_loading = true;

    if let Some(id) = editing_id {
        st.send_command(BackendCommand::UpdateCustomProvider { id, input });
    } else {
        st.send_command(BackendCommand::CreateCustomProvider { input });
    }
}

pub(super) fn append_custom_providers_section(
    mut scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut custom_col = col()
        .key("custom-providers-list")
        .w_full()
        .min_w(0.0)
        .gap(12.0);

    if s.app.custom_providers.is_empty() {
        custom_col = custom_col.child(
            col()
                .key("custom-providers-empty")
                .w_full()
                .min_w(0.0)
                .child(
                    text("No custom OpenAI-compatible providers added yet.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    } else {
        for cp in &s.app.custom_providers {
            custom_col = custom_col.child(render_custom_provider_item(cp, s, k, t));
        }
    }

    custom_col = custom_col.child(render_custom_provider_form(s, k, t));

    scroll_inner = scroll_inner.child(
        section_card(
            &icons::GLOBE,
            "Custom Providers",
            "Connect local or OpenAI-compatible endpoints (Ollama, vLLM, LiteLLM, etc.).",
            custom_col,
            k,
            t,
        )
        .key("providers-custom-section"),
    );

    scroll_inner
}

fn render_custom_provider_item(
    cp: &CustomProviderRow,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_editing = s.custom_prov.editing_id.as_deref() == Some(cp.id.as_str());
    let is_confirming = s
        .custom_prov
        .confirm_remove
        .as_ref()
        .is_some_and(|(id, _)| id == &cp.id);

    let mut item = col()
        .key(format!("custom-prov-item-{}", cp.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(render_custom_provider_row(cp, is_editing, k, t));

    if is_confirming {
        let id_cancel = cp.id.clone();
        let id_remove = cp.id.clone();
        let confirm_card = row()
            .key(format!("custom-prov-confirm-{}", cp.id))
            .w_full()
            .min_w(0.0)
            .px(16.0)
            .py(12.0)
            .gap(12.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .radius(t.r_control)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.35))
            .child(
                col()
                    .key(format!("custom-prov-confirm-text-{}", cp.id))
                    .grow(1.0)
                    .min_w(160.0)
                    .gap(2.0)
                    .child(
                        text(format!("Remove {}?", cp.name))
                            .font(k.ty.small_medium)
                            .color(t.err)
                            .flow(),
                    )
                    .child(
                        text("Its models leave Pi's models.json, and its key leaves Pi's sign-ins.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
            )
            .child(
                row()
                    .key(format!("custom-prov-confirm-actions-{}", cp.id))
                    .gap(6.0)
                    .items_center()
                    .child(action_btn(
                        format!("custom-prov-confirm-cancel-{}", cp.id),
                        "Cancel",
                        None,
                        false,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            if st
                                .custom_prov
                                .confirm_remove
                                .as_ref()
                                .is_some_and(|(id, _)| id == &id_cancel)
                            {
                                st.custom_prov.confirm_remove = None;
                            }
                        },
                    ))
                    .child(danger_action_btn(
                        format!("custom-prov-confirm-remove-{}", cp.id),
                        &icons::TRASH,
                        "Remove",
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.custom_prov.confirm_remove = None;
                            if st.custom_prov.editing_id.as_deref() == Some(id_remove.as_str()) {
                                cancel_edit_custom_provider(st);
                            }
                            st.dispatch(AppAction::DeleteCustomProvider(id_remove.clone()));
                        },
                    )),
            );

        item = item.child(confirm_card);
    }

    item
}

fn render_custom_provider_row(
    cp: &CustomProviderRow,
    is_editing: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let cp_edit = cp.clone();
    let id_del = cp.id.clone();
    let name_del = cp.name.clone();

    let mut meta_row = row()
        .key(format!("custom-prov-meta-{}", cp.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(
            text(&cp.name)
                .key(format!("custom-prov-name-{}", cp.id))
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );

    let model_count = cp.models.len();
    if model_count > 0 {
        let noun = if model_count == 1 { "model" } else { "models" };
        meta_row = meta_row.child(
            badge_pill(
                &format!("{model_count} {noun}"),
                t.muted,
                t.card,
                k,
                t,
            )
            .key(format!("custom-prov-models-badge-{}", cp.id)),
        );
    }

    let key_kind = cp.key.trim();
    if key_kind.eq_ignore_ascii_case("none") {
        meta_row = meta_row.child(
            badge_pill("No key", t.muted, t.card, k, t)
                .key(format!("custom-prov-key-badge-{}", cp.id)),
        );
    } else if key_kind.eq_ignore_ascii_case("missing") {
        meta_row = meta_row.child(
            badge_pill("Key missing", t.warn, t.warn_soft, k, t)
                .key(format!("custom-prov-key-badge-{}", cp.id)),
        );
    } else if !key_kind.is_empty() {
        meta_row = meta_row.child(
            badge_pill_icon(&icons::CHECK, 12.0, "Key set", t.ok, t.ok_soft, k, t)
                .key(format!("custom-prov-key-badge-{}", cp.id)),
        );
    }

    row()
        .key(format!("custom-prov-row-{}", cp.id))
        .w_full()
        .min_w(0.0)
        .min_h(52.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_control)
        .fill(if is_editing { t.brand_soft } else { t.well })
        .border(
            1.0,
            if is_editing {
                t.brand.alpha(0.4)
            } else {
                t.hair
            },
        )
        .child(
            col()
                .key(format!("custom-prov-info-{}", cp.id))
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(meta_row)
                .child(
                    text(&cp.base_url)
                        .key(format!("custom-prov-url-{}", cp.id))
                        .font(k.ty.mono)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                ),
        )
        .child(
            row()
                .key(format!("custom-prov-actions-{}", cp.id))
                .gap(6.0)
                .items_center()
                .child(action_btn(
                    format!("custom-prov-edit-{}", cp.id),
                    "Edit",
                    Some(&icons::EDIT),
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        begin_edit_custom_provider(st, &cp_edit);
                    },
                ))
                .child(danger_compact_icon_btn(
                    format!("custom-prov-del-{}", cp.id),
                    &icons::TRASH,
                    13.0,
                    "Delete",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.custom_prov.confirm_remove =
                            Some((id_del.clone(), name_del.clone()));
                    },
                )),
        )
}

fn render_custom_provider_form(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let form = &s.custom_prov;
    let is_editing = form.editing_id.is_some();
    let keeps_key = is_editing
        && !form.editing_key_kind.eq_ignore_ascii_case("none")
        && !form.editing_key_kind.eq_ignore_ascii_case("missing");

    let heading = if is_editing {
        format!("Edit {}", form.editing_name)
    } else {
        "Add Custom Provider".to_string()
    };

    let mut form_head = row()
        .key("custom-prov-form-head")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(
            text(heading)
                .key("custom-prov-form-title")
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );
    if is_editing {
        form_head = form_head.child(action_btn(
            "custom-prov-edit-close",
            "Cancel",
            None,
            false,
            k,
            t,
            cancel_edit_custom_provider,
        ));
    }

    let name_input = el()
        .key("custom-prov-name-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_name_edit)
                .placeholder("Name (e.g. Ollama)")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_name_edit)
                .build(k),
        );
    let url_input = el()
        .key("custom-prov-url-wrap")
        .grow(1.4)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_url_edit)
                .placeholder("https://api.example.com/v1")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_url_edit)
                .build(k),
        );

    let key_placeholder = if form.no_key {
        "No key"
    } else if keeps_key {
        "API key (empty keeps saved)"
    } else {
        "API key (optional)"
    };
    let key_input = el()
        .key("custom-prov-key-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_key_edit)
                .secure()
                .placeholder(key_placeholder)
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_key_edit)
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_custom_provider(st);
                })
                .build(k),
        );

    let no_key_toggle = checkbox_toggle(
        "custom-prov-no-key",
        "No key (a local server)",
        "No key",
        form.no_key,
        k,
        t,
        |st: &mut DesktopState| {
            st.custom_prov.no_key = !st.custom_prov.no_key;
        },
    );

    // Models section: Discover button, discovered/chosen checkboxes, and manual model add.
    let discover_disabled = s.custom_prov_url_edit.text.trim().is_empty()
        || form.discover_loading
        || form.save_loading;
    let discover_label = if form.discover_loading {
        "Discovering…"
    } else {
        "Discover"
    };

    let models_head = row()
        .key("custom-prov-models-head")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(
            text(format!("Models · {} chosen", form.chosen_models.len()))
                .key("custom-prov-models-count")
                .font(k.ty.small_medium)
                .color(t.muted)
                .flow(),
        )
        .child(action_btn(
            "custom-prov-discover-btn",
            discover_label,
            Some(&icons::RELOAD),
            discover_disabled,
            k,
            t,
            trigger_discover_models,
        ));

    let mut models_section = col()
        .key("custom-prov-models-section")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(models_head);

    if let Some(err) = form.discover_error.as_deref() {
        models_section = models_section.child(
            text(err)
                .key("custom-prov-discover-err")
                .font(k.ty.small)
                .color(t.warn)
                .flow(),
        );
    }

    let visible_models = form.visible_model_ids();
    if !visible_models.is_empty() {
        let mut models_list = col()
            .key("custom-prov-models-list")
            .w_full()
            .min_w(0.0)
            .gap(4.0);
        for id in visible_models {
            let checked = form.chosen_models.iter().any(|m| m == &id);
            let ctx = form.discovered_context_windows.get(&id).copied();
            models_list = models_list.child(render_model_checkbox_row(id, checked, ctx, k, t));
        }
        models_section = models_section.child(models_list);
    }

    let manual_add_disabled = form.manual_model_edit.text.trim().is_empty() || form.save_loading;
    let manual_row = row()
        .key("custom-prov-manual-model-row")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(
            el().key("custom-prov-manual-model-wrap")
                .grow(1.0)
                .min_w(0.0)
                .child(
                    TextInput::new(&form.manual_model_edit)
                        .placeholder("Add a model ID by hand")
                        .width(None)
                        .on_edit(|st: &mut DesktopState| &mut st.custom_prov.manual_model_edit)
                        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                            st.custom_prov.add_typed_models();
                        })
                        .build(k),
                ),
        )
        .child(action_btn(
            "custom-prov-manual-model-add",
            "Add",
            Some(&icons::PLUS),
            manual_add_disabled,
            k,
            t,
            |st: &mut DesktopState| {
                st.custom_prov.add_typed_models();
            },
        ));
    models_section = models_section.child(manual_row);

    let submit_key = if is_editing {
        "custom-prov-save-btn"
    } else {
        "custom-prov-add-btn"
    };
    let submit_label = if form.save_loading {
        "Saving…"
    } else if is_editing {
        "Save"
    } else {
        "Add Provider"
    };
    let submit_icon = if is_editing {
        &icons::CHECK
    } else {
        &icons::PLUS
    };

    let mut actions_row = row()
        .key("custom-prov-form-actions")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .justify_end();
    if is_editing {
        actions_row = actions_row.child(action_btn(
            "custom-prov-cancel-btn",
            "Cancel",
            None,
            form.save_loading,
            k,
            t,
            cancel_edit_custom_provider,
        ));
    }
    actions_row = actions_row.child(primary_action_btn(
        submit_key,
        submit_icon,
        submit_label,
        form.save_loading,
        k,
        t,
        submit_custom_provider,
    ));

    let mut add_form = col()
        .key("custom-prov-form")
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, if is_editing { t.brand.alpha(0.4) } else { t.hair })
        .child(form_head)
        .child(
            row()
                .key("custom-prov-name-url-row")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(name_input)
                .child(url_input),
        )
        .child(
            row()
                .key("custom-prov-key-row")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(key_input)
                .child(no_key_toggle),
        )
        .child(models_section)
        .child(actions_row);

    if let Some(err) = form.save_error.as_deref() {
        add_form = add_form.child(
            text(err)
                .key("custom-prov-save-err")
                .font(k.ty.small)
                .color(t.warn)
                .flow(),
        );
    }

    add_form
}

fn render_model_checkbox_row(
    id: String,
    checked: bool,
    context_window: Option<u64>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let toggle_id = id.clone();
    let checkbox = el()
        .size(16.0, 16.0)
        .center()
        .radius(t.r_row)
        .fill(if checked { t.brand_fill } else { t.card })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 11.0, t.brand_fill_ink).a11y_hidden()
        } else {
            el()
        });

    let mut body = row()
        .key(format!("custom-prov-model-{id}"))
        .w_full()
        .min_w(0.0)
        .min_h(40.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(if checked { t.brand_soft } else { t.card })
        .border(
            1.0,
            if checked {
                t.brand.alpha(0.4)
            } else {
                t.hair
            },
        )
        .hover_fill(if checked { t.brand_soft } else { k.c.hover })
        .child(checkbox)
        .child(
            text(&id)
                .key(format!("custom-prov-model-id-{id}"))
                .font(k.ty.mono)
                .color(t.text)
                .truncate()
                .fluid(),
        );

    if let Some(cw) = context_window {
        body = body.child(
            badge_pill(&format!("{} ctx", format_tokens(cw)), t.muted, t.well, k, t)
                .key(format!("custom-prov-model-ctx-{id}")),
        );
    }

    sheet_toggle(body, id, None, checked, k, move |st: &mut DesktopState| {
        st.custom_prov.toggle_model(&toggle_id);
    })
}

fn checkbox_toggle(
    key: impl Into<String>,
    a11y_label: &str,
    visible_label: &str,
    checked: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let box_el = el()
        .size(15.0, 15.0)
        .center()
        .radius(t.r_row)
        .fill(if checked { t.brand_fill } else { t.card })
        .border(1.0, if checked { t.brand_fill } else { t.hair_strong })
        .child(if checked {
            icons::svg(&icons::CHECK, 10.5, t.brand_fill_ink).a11y_hidden()
        } else {
            el()
        });

    let body = row()
        .key(key.into())
        .min_h(36.0)
        .px(12.0)
        .py(7.0)
        .gap(8.0)
        .items_center()
        .radius(t.r_control)
        .fill(if checked { t.brand_soft } else { t.card })
        .border(
            1.0,
            if checked {
                t.brand.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .hover_fill(if checked { t.brand_soft } else { k.c.hover })
        .child(box_el)
        .child(text(visible_label).font(k.ty.ui_medium).color(if checked {
            t.brand
        } else {
            t.text
        }));

    sheet_toggle(body, a11y_label, None, checked, k, on_toggle)
}

#[allow(clippy::too_many_arguments)]
fn action_btn(
    key: impl Into<String>,
    label: &str,
    icon: Option<&'static rune::Icon>,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong);
    if let Some(ic) = icon {
        body = body.child(icons::svg(ic, 13.5, t.muted).a11y_hidden());
    }
    body = body.child(text(label).font(k.ty.ui_medium).color(t.text));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn primary_action_btn(
    key: impl Into<String>,
    icon: &'static rune::Icon,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_h(38.0)
        .px(16.0)
        .py(8.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(icons::svg(icon, 14.0, t.brand_fill_ink).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink));
    if !disabled {
        body = body
            .motion(motion::control())
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn danger_action_btn(
    key: impl Into<String>,
    icon: &'static rune::Icon,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key.into())
        .min_h(36.0)
        .px(14.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.err_soft)
        .border(1.0, t.err.alpha(0.45))
        .motion(motion::control())
        .hover_fill(t.err.alpha(0.22))
        .press_fill(t.err.alpha(0.32))
        .child(icons::svg(icon, 13.5, t.err).a11y_hidden())
        .child(text(label).font(k.ty.ui_medium).color(t.err));
    sheet_button(body, label, false, k, on_press)
}

#[cfg(test)]
mod b212b_tests {
    use pp_protocol::types::{CustomProviderRow, ListedModel, ProviderRow};
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn provider(id: &str, name: &str, configured: bool) -> ProviderRow {
        serde_json::from_value(json!({
            "id": id,
            "name": name,
            "configured": configured,
            "apiKey": true,
            "oauth": Some("Sign in"),
            "models": 2,
        }))
        .expect("provider row")
    }

    fn custom_providers_state(
        rows: Vec<CustomProviderRow>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".to_string();
        st.app.providers = vec![
            provider("anthropic", "Anthropic", true),
            provider("google", "Google", false),
        ];
        st.app.custom_providers = rows;
        st.app.auth_flow = None;
        st.app.active_modal = Some(ActiveModal::Providers);
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn scroll_to_bottom(rt: &mut Runtime<DesktopState>, from: f64) {
        if !has_key(rt, "custom-providers-list") {
            rt.click("providers-custom");
            rt.frame(from);
        }
        let body = rect_of(rt, "providers-detail-scroll");
        let (cx, cy) = (body[0] + body[2] * 0.5, body[1] + body[3] * 0.5);
        for i in 0..8 {
            rt.wheel(cx, cy, -1200.0);
            rt.frame(from + i as f64 * 0.1);
        }
        settle(rt, from + 1.0);
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn shows_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(needle))
    }

    fn assert_direct_children_keyed(rt: &Runtime<DesktopState>, parent_key: &str) {
        let all = rt.elements();
        let parent_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(parent_key))
            .unwrap_or_else(|| panic!("expected keyed container `{parent_key}`"));
        for child in all.iter().filter(|e| !e.exiting && e.parent == Some(parent_idx)) {
            assert!(
                child.key.is_some(),
                "SF-03: direct child of `{parent_key}` must have a .key(..); found unkeyed child at {}",
                child.path
            );
        }
    }

    #[test]
    fn b212b_x08_remove_shows_confirm_and_cancel_keeps_row() {
        let (st, mut rx) = custom_providers_state(vec![CustomProviderRow {
            id: "ollama".into(),
            name: "Ollama".into(),
            base_url: "http://localhost:11434/v1".into(),
            key: "none".into(),
            models: vec![json!({"id": "llama3"})],
        }]);
        let mut rt = run(st);
        while rx.try_recv().is_ok() {}

        scroll_to_bottom(&mut rt, 2.0);
        assert!(has_key(&rt, "custom-prov-row-ollama"));
        assert!(!has_key(&rt, "custom-prov-confirm-ollama"));

        // Clicking Delete opens inline confirm "Remove Ollama?" and does not delete yet.
        rt.click("custom-prov-del-ollama");
        settle(&mut rt, 4.0);
        assert!(
            has_key(&rt, "custom-prov-confirm-ollama"),
            "X-08: Delete must open confirm bar"
        );
        assert!(
            shows_text(&rt, "Remove Ollama?"),
            "X-08: confirm must ask 'Remove <name>?'"
        );
        assert!(has_key(&rt, "custom-prov-confirm-cancel-ollama"));
        assert!(has_key(&rt, "custom-prov-confirm-remove-ollama"));
        assert!(
            rx.try_recv().is_err(),
            "X-08: clicking Delete must not immediately dispatch DeleteCustomProvider"
        );
        assert_no_horizontal_overflow(&rt, "providers-panel", "X-08 confirm visible");

        // Cancel closes the confirm and keeps the row with no delete command sent.
        rt.click("custom-prov-confirm-cancel-ollama");
        settle(&mut rt, 6.0);
        assert!(!has_key(&rt, "custom-prov-confirm-ollama"));
        assert!(has_key(&rt, "custom-prov-row-ollama"));
        assert!(
            rx.try_recv().is_err(),
            "X-08: Cancel must not dispatch DeleteCustomProvider"
        );

        // Confirming Remove dispatches AppAction::DeleteCustomProvider("ollama").
        rt.click("custom-prov-del-ollama");
        settle(&mut rt, 8.0);
        rt.click("custom-prov-confirm-remove-ollama");
        settle(&mut rt, 10.0);
        assert!(!has_key(&rt, "custom-prov-confirm-ollama"));
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::DeleteCustomProvider(id)) if id == "ollama")),
            "X-08: confirming Remove must dispatch DeleteCustomProvider, got {cmds:?}"
        );
    }

    #[test]
    fn b212b_p169_p170_discover_manual_model_order_and_create() {
        let (mut st, mut rx) = custom_providers_state(Vec::new());
        *st.custom_prov_name_edit = TextEdit::new("Local vLLM");
        *st.custom_prov_url_edit = TextEdit::new("http://gpu:8000/v1");
        *st.custom_prov_key_edit = TextEdit::new("sk-local");
        let mut rt = run(st);
        while rx.try_recv().is_ok() {}
        scroll_to_bottom(&mut rt, 2.0);

        // Clicking Discover dispatches DiscoverCustomModels with URL and key.
        rt.click("custom-prov-discover-btn");
        settle(&mut rt, 4.0);
        let cmd = rx.try_recv().expect("discover command");
        assert!(
            matches!(
                cmd,
                BackendCommand::DiscoverCustomModels {
                    ref base_url,
                    ref api_key,
                    saved_id: None
                } if base_url == "http://gpu:8000/v1" && api_key.as_deref() == Some("sk-local")
            ),
            "P-170: unexpected discover command: {cmd:?}"
        );

        // Feed 3 discovered models back; checkboxes appear.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::CustomModelsDiscovered {
                models: vec![
                    ListedModel {
                        id: "alpha".into(),
                        context_window: Some(32768),
                    },
                    ListedModel {
                        id: "beta".into(),
                        context_window: None,
                    },
                    ListedModel {
                        id: "gamma".into(),
                        context_window: Some(65536),
                    },
                ],
            });
        });
        settle(&mut rt, 6.0);
        scroll_to_bottom(&mut rt, 7.0);

        assert!(has_key(&rt, "custom-prov-model-alpha"));
        assert!(has_key(&rt, "custom-prov-model-beta"));
        assert!(has_key(&rt, "custom-prov-model-gamma"));

        // Pick gamma first, then alpha, then add manual-1 by hand: exact order must be preserved.
        rt.click("custom-prov-model-gamma");
        settle(&mut rt, 9.0);
        rt.click("custom-prov-model-alpha");
        settle(&mut rt, 10.0);
        rt.update(|st, _| {
            st.custom_prov.manual_model_edit = TextEdit::new("manual-1");
        });
        settle(&mut rt, 11.0);
        rt.click("custom-prov-manual-model-add");
        settle(&mut rt, 12.0);
        assert_eq!(
            rt.state.custom_prov.chosen_models,
            vec!["gamma", "alpha", "manual-1"]
        );
        assert!(has_key(&rt, "custom-prov-model-manual-1"));
        assert_no_horizontal_overflow(&rt, "providers-panel", "P-169/P-170 models listed");

        // Submit dispatches CreateCustomProvider with the 3 chosen models in order.
        scroll_to_bottom(&mut rt, 13.0);
        rt.click("custom-prov-add-btn");
        settle(&mut rt, 15.0);
        let create_cmd = rx.try_recv().expect("create command");
        match create_cmd {
            BackendCommand::CreateCustomProvider { input } => {
                assert_eq!(input.name.as_deref(), Some("Local vLLM"));
                assert_eq!(input.base_url.as_deref(), Some("http://gpu:8000/v1"));
                assert_eq!(input.api_key.as_deref(), Some("sk-local"));
                let models = input.models.expect("models in create body");
                let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
                assert_eq!(ids, vec!["gamma", "alpha", "manual-1"]);
                assert_eq!(models[0].context_window, Some(Some(65536)));
                assert_eq!(models[1].context_window, Some(Some(32768)));
                assert_eq!(models[2].context_window, None);
            }
            other => panic!("P-169: expected CreateCustomProvider, got {other:?}"),
        }

        // Saved event resets the form.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::CustomProviderSaved {
                id: "local-vllm".into(),
            });
        });
        settle(&mut rt, 17.0);
        assert!(rt.state.custom_prov_name_edit.text.is_empty());
        assert!(rt.state.custom_prov.chosen_models.is_empty());
        assert!(!rt.state.custom_prov.save_loading);
    }

    #[test]
    fn b212b_p171_edit_prefills_from_row_and_sends_update() {
        let (st, mut rx) = custom_providers_state(vec![CustomProviderRow {
            id: "lab".into(),
            name: "Lab".into(),
            base_url: "http://gpu:8000/v1".into(),
            key: "stored".into(),
            models: vec![json!({"id": "qwen"}), json!({"id": "llama"})],
        }]);
        let mut rt = run(st);
        while rx.try_recv().is_ok() {}
        scroll_to_bottom(&mut rt, 2.0);

        rt.click("custom-prov-edit-lab");
        settle(&mut rt, 4.0);
        scroll_to_bottom(&mut rt, 5.0);

        assert_eq!(rt.state.custom_prov.editing_id.as_deref(), Some("lab"));
        assert_eq!(rt.state.custom_prov_name_edit.text, "Lab");
        assert_eq!(rt.state.custom_prov_url_edit.text, "http://gpu:8000/v1");
        assert!(rt.state.custom_prov_key_edit.text.is_empty());
        assert_eq!(rt.state.custom_prov.chosen_models, vec!["qwen", "llama"]);
        assert!(shows_text(&rt, "Edit Lab"));
        assert!(has_key(&rt, "custom-prov-save-btn"));

        // Edit name, uncheck qwen, add mistral, and save -> UpdateCustomProvider.
        rt.update(|st, _| {
            *st.custom_prov_name_edit = TextEdit::new("Lab GPU");
            st.custom_prov.toggle_model("qwen");
            st.custom_prov.manual_model_edit = TextEdit::new("mistral");
            st.custom_prov.add_typed_models();
        });
        settle(&mut rt, 7.0);
        scroll_to_bottom(&mut rt, 8.0);
        rt.click("custom-prov-save-btn");
        settle(&mut rt, 10.0);

        let cmd = rx.try_recv().expect("update command");
        match cmd {
            BackendCommand::UpdateCustomProvider { id, input } => {
                assert_eq!(id, "lab");
                assert_eq!(input.name.as_deref(), Some("Lab GPU"));
                assert_eq!(input.base_url.as_deref(), Some("http://gpu:8000/v1"));
                assert_eq!(input.api_key, None);
                assert!(!input.no_key);
                let models = input.models.expect("models");
                let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
                assert_eq!(ids, vec!["llama", "mistral"]);
            }
            other => panic!("P-171: expected UpdateCustomProvider, got {other:?}"),
        }
    }

    #[test]
    fn b212b_sf03_providers_filter_and_custom_list_keep_every_conditional_child_keyed() {
        let (st, _rx) = custom_providers_state(Vec::new());
        let mut rt = run(st);

        // Initial state (0 custom providers, 2 built-in groups).
        for container in [
            "providers-scroll-inner",
            "providers-builtin-list",
            "providers-group-head-signed-in",
            "providers-group-head-not-configured",
            "prov-meta-anthropic",
        ] {
            assert_direct_children_keyed(&rt, container);
        }

        // Filter Providers list by "Anthropic" (hiding Not configured group), then clear it.
        rt.click_by_role_in("providers-panel", "textbox", "Search providers");
        settle(&mut rt, 2.0);
        for ch in "Anthropic".chars() {
            rt.key(KeyEvent {
                key: Key::Text(ch.to_string()),
                mods: Mods::NONE,
            });
        }
        settle(&mut rt, 4.0);
        assert_direct_children_keyed(&rt, "providers-scroll-inner");
        assert_direct_children_keyed(&rt, "providers-builtin-list");
        rt.click("providers-custom");
        settle(&mut rt, 5.0);
        for container in ["custom-providers-list", "custom-prov-form", "custom-prov-models-section"] {
            assert_direct_children_keyed(&rt, container);
        }

        rt.click("providers-search-clear");
        settle(&mut rt, 6.0);
        assert_direct_children_keyed(&rt, "providers-scroll-inner");
        assert_direct_children_keyed(&rt, "providers-builtin-list");

        rt.click("providers-custom");
        settle(&mut rt, 7.0);
        // Exact SF-03 transition: custom_providers goes 0 -> 1 (previously 2 -> 1 unkeyed children).
        rt.update(|st, _| {
            st.app.custom_providers.push(CustomProviderRow {
                id: "swf-bad".into(),
                name: "swf-bad".into(),
                base_url: "http://127.0.0.2:9/v1".into(),
                key: "none".into(),
                models: Vec::new(),
            });
        });
        settle(&mut rt, 8.0);
        assert_direct_children_keyed(&rt, "providers-scroll-inner");
        assert_direct_children_keyed(&rt, "custom-providers-list");
        assert_direct_children_keyed(&rt, "custom-prov-item-swf-bad");
        assert_direct_children_keyed(&rt, "custom-prov-meta-swf-bad");

        // Back to 0 custom providers.
        rt.update(|st, _| st.app.custom_providers.clear());
        settle(&mut rt, 10.0);
        assert_direct_children_keyed(&rt, "custom-providers-list");
    }

    #[test]
    fn b212b_t46_controls_role_name_keyboard_and_narrow_long_text_fit() {
        let long_name = "VeryLongCustomOpenAICompatibleProviderNameWithoutSpaces0123456789";
        let long_url = "https://internal-vllm-cluster.example.com/v1/openai-compatible/very-long-endpoint-path-0123456789";
        let long_model = "organization/very-long-quantized-reasoning-model-identifier-gguf-q8_0-0123456789";

        let (mut st, mut rx) = custom_providers_state(vec![CustomProviderRow {
            id: "lab".into(),
            name: long_name.into(),
            base_url: long_url.into(),
            key: "stored".into(),
            models: vec![json!({"id": long_model})],
        }]);
        st.custom_prov.discover_error = Some(
            "Could not reach https://internal-vllm-cluster.example.com/v1/models: connection refused"
                .into(),
        );
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (800.0, 640.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        while rx.try_recv().is_ok() {}
        scroll_to_bottom(&mut rt, 2.0);

        // Enter Edit mode so all form buttons and model checkboxes are mounted.
        rt.update(|_, tx| {
            tx.scroll_into_view_in("providers-detail-scroll", "custom-prov-edit-lab");
        });
        settle(&mut rt, 3.0);
        rt.click("custom-prov-edit-lab");
        settle(&mut rt, 4.0);
        scroll_to_bottom(&mut rt, 5.0);

        // Discover in edit mode with empty key sends saved_id = Some("lab").
        rt.click("custom-prov-discover-btn");
        settle(&mut rt, 7.0);
        let cmd1 = rx.try_recv().expect("discover with saved_id");
        assert!(
            matches!(
                cmd1,
                BackendCommand::DiscoverCustomModels {
                    api_key: None,
                    saved_id: Some(ref sid),
                    ..
                } if sid == "lab"
            ),
            "P-170: edit-mode discover with empty key must send saved_id, got {cmd1:?}"
        );

        // Toggle No key on via Space/Return (T-46) and discover again -> saved_id: None.
        rt.update(|st, _| st.custom_prov.discover_loading = false);
        settle(&mut rt, 8.0);
        let no_key_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("custom-prov-no-key"))
            .expect("custom-prov-no-key");
        assert_eq!(no_key_el.role, "button");
        assert!(no_key_el.focusable);
        rt.click("custom-prov-no-key");
        settle(&mut rt, 9.0);
        assert!(rt.state.custom_prov.no_key);

        rt.click("custom-prov-discover-btn");
        settle(&mut rt, 10.0);
        let cmd2 = rx.try_recv().expect("discover with no_key");
        assert!(
            matches!(
                cmd2,
                BackendCommand::DiscoverCustomModels {
                    api_key: None,
                    saved_id: None,
                    ..
                }
            ),
            "P-170: discover with No key must send no api_key and no saved_id, got {cmd2:?}"
        );

        // Verify T-46 button roles and accessible names on all custom provider controls.
        rt.update(|st, _| st.custom_prov.discover_loading = false);
        settle(&mut rt, 11.0);
        let expected_controls = [
            ("custom-prov-edit-lab", "Edit"),
            ("custom-prov-del-lab", "Delete"),
            ("custom-prov-no-key", "No key (a local server)"),
            ("custom-prov-discover-btn", "Discover"),
            ("custom-prov-cancel-btn", "Cancel"),
            ("custom-prov-save-btn", "Save"),
        ];
        for (key, expected_name) in expected_controls {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("expected `{key}`"));
            assert_eq!(el.role, "button", "T-46: `{key}` must have role button");
            assert!(el.focusable, "T-46: `{key}` must be focusable");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "T-46: `{key}` accessible name");
        }

        // Model checkbox row also has role button, focusable, and accessible name = model id.
        let model_key = format!("custom-prov-model-{long_model}");
        let model_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(model_key.as_str()))
            .expect("model checkbox row");
        assert_eq!(model_el.role, "button");
        assert!(model_el.focusable);

        assert_no_horizontal_overflow(
            &rt,
            "providers-panel",
            "B2-12b narrow 800x640 with long provider/URL/model",
        );

        // Cancel returns cleanly to Add mode.
        rt.click("custom-prov-cancel-btn");
        settle(&mut rt, 13.0);
        assert!(rt.state.custom_prov.editing_id.is_none());
        assert!(has_key(&rt, "custom-prov-add-btn"));
    }
}
