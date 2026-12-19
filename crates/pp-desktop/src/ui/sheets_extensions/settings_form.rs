use pp_protocol::types::{
    ExtensionModuleRow, ExtensionSettingField, ExtensionSettingsSchema,
};
use pp_state::AppAction;
use rune::{Cursor, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::{Map, Number, Value};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{wrapped_text, badge_pill, badge_pill_icon, primary_icon_button, secondary_button, secondary_icon_button, danger_icon_button};

// ---------------------------------------------------------------------------
// Dynamic Extension Settings Schema Editor
// ---------------------------------------------------------------------------

pub(super) fn render_extension_settings_card(
    s: &DesktopState,
    m: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slug = m.slug().to_string();
    let Some(schema) = s.app.extension_settings.get(&slug) else {
        let slug_load = slug.clone();
        return col()
            .key(format!("ext-settings-unloaded-{slug}"))
            .w_full()
            .min_w(0.0)
            .padding(13.0)
            .gap(8.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(7.0)
                            .items_center()
                            .child(
                                el().size(22.0, 22.0)
                                    .center()
                                    .radius(6.0)
                                    .fill(t.brand_soft)
                                    .child(icons::svg(&icons::SLIDERS, 14.0, t.brand)),
                            )
                            .child(text("Settings").font(k.ty.ui_medium).color(t.text)),
                    )
                    .child(secondary_icon_button(
                        format!("ext-load-settings-{slug}"),
                        &icons::RELOAD,
                        13.0,
                        "Load settings",
                        k,
                        t,
                        move |st| {
                            st.dispatch(AppAction::LoadExtensionSettings(slug_load.clone()));
                        },
                    )),
            )
            .child(wrapped_text(
                "This extension exposes configurable settings. Load its schema to inspect or edit values.",
                k.ty.small,
                t.muted,
            ));
    };

    let drafts_for_slug = s.ext_setting_drafts.get(&slug);
    let dirty_count = drafts_for_slug.map_or(0, |map| map.len());
    let has_changes = dirty_count > 0;

    let mut card = col()
        .key(format!("ext-settings-card-{slug}"))
        .w_full()
        .min_w(0.0)
        .padding(13.0)
        .gap(12.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .gap(7.0)
                        .items_center()
                        .child(
                            el().size(22.0, 22.0)
                                .center()
                                .radius(6.0)
                                .fill(t.brand_soft)
                                .child(icons::svg(&icons::SLIDERS, 14.0, t.brand)),
                        )
                        .child(text("Extension Settings").font(k.ty.ui_medium).color(t.text)),
                )
                .child(if has_changes {
                    badge_pill(
                        &format!("{dirty_count} unsaved"),
                        t.warn,
                        t.warn_soft,
                        k,
                        t,
                    )
                } else {
                    badge_pill(
                        &format!("{} fields", schema.fields.len()),
                        t.muted,
                        t.well,
                        k,
                        t,
                    )
                }),
        );

    if schema.fields.is_empty() {
        card = card.child(wrapped_text(
            "No configurable fields declared.",
            k.ty.small,
            t.muted,
        ));
    } else {
        for field in &schema.fields {
            card = card.child(render_setting_field(s, &slug, schema, field, k, t));
        }
    }

    // Save / Discard footer
    let slug_save = slug.clone();
    let save_btn = if has_changes {
        primary_icon_button(
            format!("ext-set-save-{slug}"),
            &icons::CHECK,
            13.0,
            "Save settings",
            k,
            t,
            move |st| {
                save_extension_settings_draft(st, &slug_save);
            },
        )
    } else {
        row()
            .key(format!("ext-set-save-disabled-{slug}"))
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::CHECK, 13.0, t.faint))
            .child(
                text("Save settings")
                    .font(k.ty.small_medium)
                    .color(t.faint),
            )
    };

    let mut footer = row()
        .w_full()
        .pt(6.0)
        .gap(8.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(save_btn);

    if has_changes {
        let slug_discard = slug.clone();
        footer = footer.child(secondary_button(
            format!("ext-set-discard-{slug}"),
            "Discard changes",
            k,
            t,
            move |st| {
                st.sync_extension_setting_edits(&slug_discard);
            },
        ));
    }

    card.child(footer)
}

fn render_setting_field(
    s: &DesktopState,
    slug: &str,
    schema: &ExtensionSettingsSchema,
    field: &ExtensionSettingField,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let draft_val = s
        .ext_setting_drafts
        .get(slug)
        .and_then(|map| map.get(&field.name));
    let is_set = schema.set.iter().any(|name| name == &field.name);
    let is_cleared = draft_val.is_some_and(Value::is_null);

    let mut label_row = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            text(&field.label)
                .font(k.ty.small_medium)
                .color(t.text)
                .flow(),
        )
        .child(
            text(&field.name)
                .font(k.ty.mono)
                .color(t.faint)
                .truncate(),
        )
        .child(el().grow(1.0));

    if field.secret == Some(true) {
        label_row = label_row.child(badge_pill_icon(
            &icons::KEY,
            11.5,
            "Secret",
            t.warn,
            t.warn_soft,
            k,
            t,
        ));
    }
    if is_cleared {
        label_row = label_row.child(badge_pill("Will clear", t.err, t.err_soft, k, t));
    } else if is_set {
        label_row = label_row.child(badge_pill_icon(
            &icons::CHECK,
            12.0,
            "Set",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }

    let mut field_col = col()
        .key(format!("ext-field-{slug}-{}", field.name))
        .w_full()
        .gap(5.0)
        .child(label_row);

    if let Some(desc) = field.description.as_deref().filter(|d| !d.trim().is_empty()) {
        field_col = field_col.child(wrapped_text(desc, k.ty.small, t.muted));
    }

    let slug_owned = slug.to_string();
    let name_owned = field.name.clone();

    match field.field_type.as_str() {
        "boolean" => {
            let effective_bool = if is_cleared {
                field
                    .default
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            } else {
                draft_val
                    .or_else(|| schema.values.get(&field.name))
                    .or(field.default.as_ref())
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };

            let next_val = !effective_bool;
            let s_cl = slug_owned.clone();
            let n_cl = name_owned.clone();

            let track = row()
                .w(34.0)
                .h(18.0)
                .px(2.0)
                .items_center()
                .justify_start()
                .radius(t.r_pill)
                .fill(if effective_bool { t.brand_fill } else { t.card })
                .border(1.0, if effective_bool { t.brand_fill } else { t.hair_strong })
                .child(if effective_bool { el().grow(1.0) } else { el() })
                .child(
                    el().size(12.0, 12.0)
                        .radius(t.r_pill)
                        .fill(if effective_bool { t.brand_fill_ink } else { t.muted }),
                );

            let toggle_pill = row()
                .key(format!("ext-set-bool-{slug}-{}", field.name))
                .px(9.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .fill(if effective_bool { t.brand_soft } else { t.well })
                .border(
                    1.0,
                    if effective_bool {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .hover_fill(if effective_bool {
                    t.brand_soft
                } else {
                    k.c.hover
                })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    st.ext_setting_drafts
                        .entry(s_cl.clone())
                        .or_default()
                        .insert(n_cl.clone(), Value::Bool(next_val));
                })
                .child(track)
                .child(
                    text(if effective_bool { "On" } else { "Off" })
                        .font(k.ty.small_medium)
                        .color(if effective_bool { t.brand } else { t.muted }),
                );

            let mut ctrl_row = row().w_full().gap(8.0).items_center().child(toggle_pill);
            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                ctrl_row = ctrl_row.child(reset_btn);
            }
            field_col = field_col.child(ctrl_row);
        }
        "choice" => {
            let effective_choice = if is_cleared {
                field
                    .default
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or("")
            } else {
                draft_val
                    .or_else(|| schema.values.get(&field.name))
                    .or(field.default.as_ref())
                    .and_then(Value::as_str)
                    .unwrap_or("")
            };

            let mut pills = row().w_full().gap(6.0).items_center().flex_wrap();
            for choice in field.choices.as_deref().unwrap_or(&[]) {
                let active = effective_choice == choice.value;
                let s_cl = slug_owned.clone();
                let n_cl = name_owned.clone();
                let val_cl = choice.value.clone();
                let pill_label = if choice.label.trim().is_empty() {
                    choice.value.as_str()
                } else {
                    choice.label.as_str()
                };

                pills = pills.child(
                    row()
                        .key(format!("ext-set-choice-{slug}-{}-{}", field.name, choice.value))
                        .px(10.0)
                        .py(5.0)
                        .radius(t.r_pill)
                        .fill(if active { t.brand_soft } else { t.well })
                        .border(
                            1.0,
                            if active {
                                t.brand.alpha(0.5)
                            } else {
                                t.hair
                            },
                        )
                        .hover_fill(if active { t.brand_soft } else { k.c.hover })
                        .fluid()
                        .cursor(Cursor::Pointer)
                        .hit()
                        .on_press(move |st: &mut DesktopState| {
                            st.ext_setting_drafts
                                .entry(s_cl.clone())
                                .or_default()
                                .insert(n_cl.clone(), Value::String(val_cl.clone()));
                        })
                        .child(
                            text(pill_label)
                                .font(k.ty.small_medium)
                                .color(if active { t.brand } else { t.text })
                                .truncate(),
                        ),
                );
            }
            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                pills = pills.child(reset_btn);
            }
            field_col = field_col.child(pills);
        }
        _ => {
            // "text", "number", or any other scalar field
            let is_secret = field.secret.unwrap_or(false);
            let is_number = field.field_type == "number";
            let edit_key = format!("{slug}:{}", field.name);
            let empty_edit = TextEdit::default();
            let edit_ref = s.ext_setting_edits.get(&edit_key).unwrap_or(&empty_edit);

            let placeholder = if is_cleared {
                "Cleared (will reset on save)".to_string()
            } else if is_secret && is_set {
                "Set: type to replace".to_string()
            } else if let Some(ph) = field.placeholder.as_deref().filter(|p| !p.is_empty()) {
                ph.to_string()
            } else if is_number {
                match (field.min, field.max) {
                    (Some(lo), Some(hi)) => format!("Number ({lo}..{hi})"),
                    (Some(lo), None) => format!("Number (>= {lo})"),
                    (None, Some(hi)) => format!("Number (<= {hi})"),
                    (None, None) => "Enter a number…".to_string(),
                }
            } else {
                "Enter value…".to_string()
            };

            let edit_key_edit = edit_key.clone();
            let edit_key_change = edit_key.clone();
            let s_cl = slug_owned.clone();
            let n_cl = name_owned.clone();

            let mut ti = TextInput::new(edit_ref).placeholder(placeholder).width(None);
            if is_secret {
                ti = ti.secure();
            }

            let input_el = ti
                .on_edit(move |st: &mut DesktopState| {
                    st.ext_setting_edits
                        .entry(edit_key_edit.clone())
                        .or_default()
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let raw = st
                        .ext_setting_edits
                        .get(&edit_key_change)
                        .map(|e| e.text.clone())
                        .unwrap_or_default();
                    let drafts = st.ext_setting_drafts.entry(s_cl.clone()).or_default();
                    if is_secret && raw.is_empty() {
                        // Leaving an empty secret input should not clobber an existing secret
                        // unless the user explicitly clicks Reset / Clear.
                        drafts.remove(&n_cl);
                    } else {
                        drafts.insert(n_cl.clone(), Value::String(raw));
                    }
                    let empty = drafts.is_empty();
                    if empty {
                        st.ext_setting_drafts.remove(&s_cl);
                    }
                })
                .build(k);

            let mut input_row = row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    col()
                        .key(format!("ext-set-input-{slug}-{}", field.name))
                        .grow(1.0)
                        .min_w(0.0)
                        .child(input_el),
                );

            if let Some(reset_btn) =
                render_field_reset_btn(slug, &field.name, is_set, is_cleared, k, t)
            {
                input_row = input_row.child(reset_btn);
            }

            field_col = field_col.child(input_row);
        }
    }

    field_col
}

fn render_field_reset_btn(
    slug: &str,
    field_name: &str,
    is_set: bool,
    is_cleared: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if !is_set && !is_cleared {
        return None;
    }

    let slug_cl = slug.to_string();
    let name_cl = field_name.to_string();
    let edit_key = format!("{slug}:{field_name}");

    if is_cleared {
        Some(secondary_icon_button(
            format!("ext-set-undo-{slug}-{field_name}"),
            &icons::RELOAD,
            12.5,
            "Undo",
            k,
            t,
            move |st| {
                if let Some(drafts) = st.ext_setting_drafts.get_mut(&slug_cl) {
                    drafts.remove(&name_cl);
                    if drafts.is_empty() {
                        st.ext_setting_drafts.remove(&slug_cl);
                    }
                }
            },
        ))
    } else {
        Some(danger_icon_button(
            format!("ext-set-clear-{slug}-{field_name}"),
            &icons::TRASH,
            13.0,
            "Clear",
            k,
            t,
            move |st| {
                st.ext_setting_drafts
                    .entry(slug_cl.clone())
                    .or_default()
                    .insert(name_cl.clone(), Value::Null);
                if let Some(edit) = st.ext_setting_edits.get_mut(&edit_key) {
                    edit.clear();
                }
            },
        ))
    }
}

fn save_extension_settings_draft(st: &mut DesktopState, slug: &str) {
    let Some(drafts) = st.ext_setting_drafts.get(slug).cloned() else {
        return;
    };
    if drafts.is_empty() {
        return;
    }

    let schema = st.app.extension_settings.get(slug).cloned();
    let mut patch = Map::with_capacity(drafts.len());

    for (key, val) in drafts {
        let field_meta = schema
            .as_ref()
            .and_then(|sc| sc.fields.iter().find(|f| f.name == key));
        let is_number = field_meta.is_some_and(|f| f.field_type == "number");

        let converted = if is_number {
            match val {
                Value::Null => Value::Null,
                Value::Number(n) => Value::Number(n),
                Value::String(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        Value::Null
                    } else if let Ok(i) = trimmed.parse::<i64>() {
                        Value::Number(Number::from(i))
                    } else if let Ok(f) = trimmed.parse::<f64>()
                        && f.is_finite()
                        && let Some(num) = Number::from_f64(f)
                    {
                        Value::Number(num)
                    } else {
                        let label = field_meta.map_or(key.as_str(), |f| f.label.as_str());
                        st.app
                            .push_notice("error", format!("Invalid number for \"{label}\""));
                        return;
                    }
                }
                other => other,
            }
        } else {
            val
        };

        patch.insert(key, converted);
    }

    st.dispatch(AppAction::SaveExtensionSettings {
        slug: slug.to_string(),
        patch: Value::Object(patch),
    });
}

