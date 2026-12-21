use pp_protocol::types::{
    ExtensionModuleRow, ExtensionSettingField, ExtensionSettingsSchema,
};
use pp_state::AppAction;
use rune::{Cursor, El, Orientation, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};
use serde_json::{Map, Number, Value};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};

use super::widgets::{
    badge_pill, badge_pill_icon, primary_icon_button, secondary_button, secondary_icon_button,
    wrapped_text,
};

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
            .padding(18.0)
            .gap(12.0)
            .radius(t.r_card)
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
                                    .radius(t.r_control)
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
        .padding(18.0)
        .gap(14.0)
        .radius(t.r_card)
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
                                .radius(t.r_control)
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
        let disabled_body = row()
            .key(format!("ext-set-save-disabled-{slug}"))
            .min_h(24.0)
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::CHECK, 13.0, t.faint).a11y_hidden())
            .child(
                text("Save settings")
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );
        headless::Button::new(disabled_body)
            .label("Save settings")
            .disabled(true)
            .build()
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
            let switch_label = if field.label.trim().is_empty() {
                field.name.as_str()
            } else {
                field.label.as_str()
            };

            let track = row()
                .w(34.0)
                .h(18.0)
                .px(2.0)
                .items_center()
                .justify_start()
                .radius(t.r_round)
                .fill(if effective_bool { t.brand_fill } else { t.card })
                .border(1.0, if effective_bool { t.brand_fill } else { t.hair_strong })
                .a11y_hidden()
                .child(if effective_bool { el().grow(1.0) } else { el() })
                .child(
                    el().size(12.0, 12.0)
                        .radius(t.r_round)
                        .fill(if effective_bool { t.brand_fill_ink } else { t.muted }),
                );

            let toggle_visual = row()
                .key(format!("ext-set-bool-{slug}-{}", field.name))
                .min_w(24.0)
                .min_h(24.0)
                .px(9.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_control)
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
                .child(track)
                .child(
                    text(if effective_bool { "On" } else { "Off" })
                        .font(k.ty.small_medium)
                        .color(if effective_bool { t.brand } else { t.muted })
                        .a11y_hidden(),
                );

            let mut toggle_sw = headless::Switch::new(effective_bool, kit_focus_ring(toggle_visual, k))
                .label(switch_label)
                .press_on_return(true)
                .on_toggle(move |st: &mut DesktopState| {
                    st.ext_setting_drafts
                        .entry(s_cl.clone())
                        .or_default()
                        .insert(n_cl.clone(), Value::Bool(next_val));
                });
            if let Some(desc) = field.description.as_deref().filter(|d| !d.trim().is_empty()) {
                toggle_sw = toggle_sw.description(desc);
            }
            let toggle_pill = toggle_sw.build();

            let mut ctrl_row = row().w_full().gap(8.0).items_center().child(toggle_pill);
            if let Some(reset_btn) = render_field_reset_btn(slug, field, is_set, is_cleared, k, t) {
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

            let group_key = format!("ext-set-choice-group-{slug}-{}", field.name);
            let group_label = if field.label.trim().is_empty() {
                field.name.as_str()
            } else {
                field.label.as_str()
            };
            let mut group = headless::RadioGroup::new(group_key.clone())
                .label(group_label)
                .orientation(Orientation::Horizontal)
                .axis(headless::RovingAxis::Horizontal)
                .container(
                    row()
                        .key(group_key)
                        .min_w(0.0)
                        .max_w_full()
                        .shrink()
                        .gap(6.0)
                        .items_center()
                        .flex_wrap(),
                );

            for choice in field.choices.as_deref().unwrap_or(&[]) {
                let active = effective_choice == choice.value;
                let pill_label = if choice.label.trim().is_empty() {
                    choice.value.as_str()
                } else {
                    choice.label.as_str()
                };

                let visual = row()
                    .key(format!("ext-set-choice-{slug}-{}-{}", field.name, choice.value))
                    .min_w(24.0)
                    .min_h(24.0)
                    .px(10.0)
                    .py(5.0)
                    .items_center()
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
                    .child(
                        text(pill_label)
                            .font(k.ty.small_medium)
                            .color(if active { t.brand } else { t.text })
                            .truncate(),
                    );
                group = group.item(
                    headless::RadioItem::new(choice.value.clone(), pill_label)
                        .checked(active)
                        .visual(kit_focus_ring(visual.cursor(Cursor::Pointer).hit(), k)),
                );
            }

            let s_cl = slug_owned.clone();
            let n_cl = name_owned.clone();
            let group_el = group
                .on_select(move |st: &mut DesktopState, _idx, value| {
                    st.ext_setting_drafts
                        .entry(s_cl.clone())
                        .or_default()
                        .insert(n_cl.clone(), Value::String(value.to_string()));
                })
                .build();

            let mut ctrl_row = row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .child(group_el);
            if let Some(reset_btn) = render_field_reset_btn(slug, field, is_set, is_cleared, k, t) {
                ctrl_row = ctrl_row.child(reset_btn);
            }
            field_col = field_col.child(ctrl_row);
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

            if let Some(reset_btn) = render_field_reset_btn(slug, field, is_set, is_cleared, k, t) {
                input_row = input_row.child(reset_btn);
            }

            field_col = field_col.child(input_row);
        }
    }

    field_col
}

fn render_field_reset_btn(
    slug: &str,
    field: &ExtensionSettingField,
    is_set: bool,
    is_cleared: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    // An explicit override can equal today's default and still block a future default.
    if !is_set && !is_cleared {
        return None;
    }

    let name = field.name.clone();
    let label = if field.label.trim().is_empty() {
        &name
    } else {
        &field.label
    };
    let (action, help, content) = if is_cleared {
        (
            "undo",
            format!("Undo clearing {label}"),
            text("Undo").font(k.ty.small_medium).color(t.muted),
        )
    } else {
        (
            "clear",
            format!("Clear {label} override on save"),
            icons::svg(&icons::ROTATE_CCW, 14.0, t.muted).a11y_hidden(),
        )
    };
    let body = el()
        .key(format!("ext-set-{action}-{slug}-{name}"))
        .min_w(38.0)
        .h(38.0)
        .center()
        .radius(t.r_control)
        .help(help.clone())
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(content);
    let edit_key = format!("{slug}:{name}");
    let secret = field.secret.unwrap_or(false);
    let slug = slug.to_string();
    Some(sheet_button(body, help, false, k, move |st| {
        if is_cleared {
            st.restore_extension_setting_edit(&slug, &name, secret);
            if let Some(drafts) = st.ext_setting_drafts.get_mut(&slug) {
                drafts.remove(&name);
                if drafts.is_empty() {
                    st.ext_setting_drafts.remove(&slug);
                }
            }
        } else {
            st.ext_setting_drafts
                .entry(slug.clone())
                .or_default()
                .insert(name.clone(), Value::Null);
            if let Some(edit) = st.ext_setting_edits.get_mut(&edit_key) {
                edit.clear();
            }
        }
    }))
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{
        ExtensionModuleRow, ExtensionSettingChoice, ExtensionSettingField,
        ExtensionSettingsSchema, ExtensionWebInfo, ExtensionsResponse, GuardStatus,
    };
    use pp_state::{ActiveModal, AppAction, ConnectionStatus};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn settings_form_state() -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.app.active_modal = Some(ActiveModal::Extensions);
        st.ext_tab = 0;
        st.app.selected_extension_file = Some("demo-ext.ts".into());

        st.app.extensions = Some(ExtensionsResponse {
            modules: vec![ExtensionModuleRow {
                file: "demo-ext.ts".into(),
                title: "Demo Extension".into(),
                source: "drop-in".into(),
                path: None,
                summary: "Demo extension with boolean and choice settings.".into(),
                enabled: true,
                required: false,
                pip: None,
                extensions: Vec::new(),
                web: Some(ExtensionWebInfo {
                    settings: true,
                    ..ExtensionWebInfo::default()
                }),
                error: None,
            }],
            guard: GuardStatus::default(),
            drop_ins: None,
        });

        let mut values = HashMap::new();
        values.insert("auto_retry".into(), json!(false));
        values.insert("log_level".into(), json!("info"));

        st.app.extension_settings.insert(
            "demo-ext".into(),
            ExtensionSettingsSchema {
                fields: vec![
                    ExtensionSettingField {
                        name: "auto_retry".into(),
                        label: "Auto-retry".into(),
                        description: Some("Retry failed jobs automatically.".into()),
                        field_type: "boolean".into(),
                        default: Some(json!(false)),
                        placeholder: None,
                        secret: None,
                        min: None,
                        max: None,
                        choices: None,
                    },
                    ExtensionSettingField {
                        name: "log_level".into(),
                        label: "Log level".into(),
                        description: Some("How verbose the module logs should be.".into()),
                        field_type: "choice".into(),
                        default: Some(json!("info")),
                        placeholder: None,
                        secret: None,
                        min: None,
                        max: None,
                        choices: Some(vec![
                            ExtensionSettingChoice {
                                value: "quiet".into(),
                                label: "Quiet".into(),
                            },
                            ExtensionSettingChoice {
                                value: "info".into(),
                                label: "Info".into(),
                            },
                            ExtensionSettingChoice {
                                value: "verbose".into(),
                                label: "Verbose".into(),
                            },
                        ]),
                    },
                ],
                values,
                set: Vec::new(),
            },
        );

        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn find_live(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-340: expected live element `{key}`"))
    }

    fn find_a11y<'a>(
        v: &'a rune::rune_json::Value,
        key: &str,
    ) -> Option<&'a rune::rune_json::Value> {
        if v["key"] == key {
            return Some(v);
        }
        v["children"]
            .as_array()?
            .iter()
            .find_map(|c| find_a11y(c, key))
    }

    fn has_state(node: &rune::rune_json::Value, state: &str) -> bool {
        node["states"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|s| s == state))
    }

    fn assert_visible_unclipped_ring(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: f64,
        ring_color: Color,
    ) {
        let elements = rt.elements();
        let target_idx = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(target_key))
            .unwrap_or_else(|| panic!("X-340: missing live element `{target_key}` for ring check"));

        let snap = rt.frame_snapshot(clock);
        let vp = snap.snapshot.viewport;

        enum StackEntry {
            Transform([f32; 6]),
            Clip([f32; 4]),
            Opacity(f32),
        }

        let mul_affine = |a: [f32; 6], b: [f32; 6]| -> [f32; 6] {
            [
                a[0] * b[0] + a[1] * b[2],
                a[0] * b[1] + a[1] * b[3],
                a[2] * b[0] + a[3] * b[2],
                a[2] * b[1] + a[3] * b[3],
                a[0] * b[4] + a[1] * b[5] + a[4],
                a[2] * b[4] + a[3] * b[5] + a[5],
            ]
        };
        let xform_rect = |m: [f32; 6], r: [f32; 4]| -> [f32; 4] {
            let x0 = m[0] * r[0] + m[1] * r[1] + m[4];
            let y0 = m[2] * r[0] + m[3] * r[1] + m[5];
            let x1 = m[0] * (r[0] + r[2]) + m[1] * (r[1] + r[3]) + m[4];
            let y1 = m[2] * (r[0] + r[2]) + m[3] * (r[1] + r[3]) + m[5];
            [x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()]
        };
        let intersect = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] {
            let x0 = a[0].max(b[0]);
            let y0 = a[1].max(b[1]);
            let x1 = (a[0] + a[2]).min(b[0] + b[2]);
            let y1 = (a[1] + a[3]).min(b[1] + b[3]);
            [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
        };

        let mut stack: Vec<StackEntry> = Vec::new();
        let mut xf = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
        let mut clip = [0.0f32, 0.0, vp[0], vp[1]];
        let mut opacity = 1.0f32;
        let mut matched: Option<([f32; 4], [f32; 4], f32)> = None;

        for cmd in &snap.snapshot.commands {
            match cmd {
                PaintCommand::PushTransform(m) => {
                    stack.push(StackEntry::Transform(xf));
                    xf = mul_affine(xf, *m);
                }
                PaintCommand::PushClip(rb) => {
                    stack.push(StackEntry::Clip(clip));
                    clip = intersect(clip, xform_rect(xf, rb.rect));
                }
                PaintCommand::PushOpacityGroup(a) => {
                    stack.push(StackEntry::Opacity(opacity));
                    opacity *= *a;
                }
                PaintCommand::Pop => {
                    if let Some(prev) = stack.pop() {
                        match prev {
                            StackEntry::Transform(m) => xf = m,
                            StackEntry::Clip(c) => clip = c,
                            StackEntry::Opacity(a) => opacity = a,
                        }
                    }
                }
                PaintCommand::Outline {
                    element_index,
                    shape,
                    width,
                    offset,
                    color,
                    ..
                } if *element_index == Some(target_idx)
                    && (*width - 2.0).abs() < 0.05
                    && color_close(*color, ring_color) =>
                {
                    let expand = (*offset + *width).max(0.0);
                    let local_ring = [
                        shape.rect[0] - expand,
                        shape.rect[1] - expand,
                        shape.rect[2] + 2.0 * expand,
                        shape.rect[3] + 2.0 * expand,
                    ];
                    matched = Some((xform_rect(xf, local_ring), clip, opacity));
                }
                _ => {}
            }
        }

        let (ring_rect, active_clip, eff_opacity) = matched.unwrap_or_else(|| {
            panic!("X-340: focused `{target_key}` must emit a kit PaintCommand::Outline")
        });
        assert!(eff_opacity > 0.5, "X-340: focus ring must be opaque");
        let tol = 0.5;
        let (rx0, ry0, rx1, ry1) = (
            ring_rect[0],
            ring_rect[1],
            ring_rect[0] + ring_rect[2],
            ring_rect[1] + ring_rect[3],
        );
        let (cx0, cy0, cx1, cy1) = (
            active_clip[0],
            active_clip[1],
            active_clip[0] + active_clip[2],
            active_clip[1] + active_clip[3],
        );
        eprintln!(
            "X-340 ring `{target_key}`: ring=[{rx0:.1}, {ry0:.1}, {rx1:.1}, {ry1:.1}] \
             clip=[{cx0:.1}, {cy0:.1}, {cx1:.1}, {cy1:.1}]"
        );
        assert!(
            rx0 >= cx0 - tol && ry0 >= cy0 - tol && rx1 <= cx1 + tol && ry1 <= cy1 + tol,
            "X-340: focus ring on `{target_key}` clipped: ring={ring_rect:?}, clip={active_clip:?}"
        );
    }

    fn tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: Color,
    ) {
        let mut trace = Vec::new();
        for _ in 0..80 {
            press(rt, Key::Tab, clock);
            if let Some(k) = rt.presented_focus_key() {
                trace.push(k.to_string());
                if k == target_key {
                    *clock += 0.25;
                    assert_visible_unclipped_ring(rt, target_key, *clock, ring_color);
                    return;
                }
            }
        }
        panic!("X-340: Tab must reach `{target_key}`; visited = {trace:?}");
    }

    #[inline(never)]
    fn check_x340_settings_bool_and_choice() {
        let (st, mut rx) = settings_form_state();
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        while rx.try_recv().is_ok() {}

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "X-340 settings form 1280x800");

        // Disabled save button must be a disabled button, not a plain row.
        let save_disabled = find_live(&rt, "ext-set-save-disabled-demo-ext");
        assert_eq!(
            save_disabled.role, "button",
            "X-340: `ext-set-save-disabled-demo-ext` must have role button, got {:?}",
            save_disabled.role
        );
        assert!(
            save_disabled.disabled,
            "X-340: `ext-set-save-disabled-demo-ext` must be disabled"
        );
        assert!(
            !save_disabled.focusable,
            "X-340: disabled save button must not be focusable"
        );
        let save_disabled_name = save_disabled
            .accessible_name
            .or(save_disabled.label)
            .unwrap_or_default();
        assert!(
            save_disabled_name.starts_with("Save settings"),
            "X-340: disabled save button name must start with \"Save settings\", got {save_disabled_name:?}"
        );

        // Boolean setting must be a keyboard-accessible switch/checkbox with checked state.
        let bool_el = find_live(&rt, "ext-set-bool-demo-ext-auto_retry");
        assert!(
            matches!(bool_el.role, "switch" | "checkbox"),
            "X-340: boolean control must have role switch or checkbox, got {:?}",
            bool_el.role
        );
        assert!(bool_el.focusable, "X-340: boolean control must be focusable");
        assert!(
            bool_el.target[2] >= 24.0 && bool_el.target[3] >= 24.0,
            "X-340: boolean control hit target must be >= 24x24 pt, got {:?}",
            bool_el.target
        );

        // Choice setting must be a radio group with radio items.
        let choice_group = find_live(&rt, "ext-set-choice-group-demo-ext-log_level");
        assert_eq!(
            choice_group.role, "radiogroup",
            "X-340: choice container must have role radiogroup"
        );
        for (val, label) in [
            ("quiet", "Quiet"),
            ("info", "Info"),
            ("verbose", "Verbose"),
        ] {
            let key = format!("ext-set-choice-demo-ext-log_level-{val}");
            let el = find_live(&rt, &key);
            assert_eq!(
                el.role, "radio",
                "X-340: `{key}` must have role radio, got {:?}",
                el.role
            );
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "X-340: `{key}` hit target must be >= 24x24 pt, got {:?}",
                el.target
            );
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            assert!(
                name.starts_with(label),
                "X-340: `{key}` name {name:?} must start with {label:?}"
            );
        }

        // Initial a11y states: auto_retry unchecked, log_level=info checked, save disabled.
        let tree_init = rt.accessibility_json();
        let bool_node = find_a11y(&tree_init, "ext-set-bool-demo-ext-auto_retry")
            .expect("X-340: a11y node for boolean control");
        assert!(!has_state(bool_node, "checked"));
        let info_node = find_a11y(&tree_init, "ext-set-choice-demo-ext-log_level-info")
            .expect("X-340: a11y node for info choice");
        assert!(has_state(info_node, "checked"));
        let save_dis_node = find_a11y(&tree_init, "ext-set-save-disabled-demo-ext")
            .expect("X-340: a11y node for disabled save button");
        assert!(has_state(save_dis_node, "disabled"));

        // Zero a11y_audit issues on all settings form controls.
        let bad: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("ext-set-")))
            .collect();
        assert!(
            bad.is_empty(),
            "X-340: ext-set-* controls must have zero a11y_audit issues, got {bad:#?}"
        );

        // Tab reaches boolean control; Space toggles it on.
        tab_to(&mut rt, "ext-set-bool-demo-ext-auto_retry", &mut clock, ring_color);
        press(&mut rt, Key::Text(" ".into()), &mut clock);
        let tree_after_bool = rt.accessibility_json();
        let bool_node_on = find_a11y(&tree_after_bool, "ext-set-bool-demo-ext-auto_retry")
            .expect("X-340: a11y node for boolean control after Space");
        assert!(
            has_state(bool_node_on, "checked"),
            "X-340: Space must toggle boolean setting to checked"
        );
        assert_eq!(
            rt.state
                .ext_setting_drafts
                .get("demo-ext")
                .and_then(|m| m.get("auto_retry")),
            Some(&json!(true)),
            "X-340: Space on boolean setting must record draft value true"
        );

        // Tab reaches the checked radio item (`info`); Right moves to `verbose`, Left moves back to `info` then `quiet`.
        tab_to(
            &mut rt,
            "ext-set-choice-demo-ext-log_level-info",
            &mut clock,
            ring_color,
        );
        press(&mut rt, Key::Right, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-set-choice-demo-ext-log_level-verbose"),
            "X-340: Right arrow must move choice focus to verbose"
        );
        clock += 0.25;
        assert_visible_unclipped_ring(
            &mut rt,
            "ext-set-choice-demo-ext-log_level-verbose",
            clock,
            ring_color,
        );
        assert_eq!(
            rt.state
                .ext_setting_drafts
                .get("demo-ext")
                .and_then(|m| m.get("log_level")),
            Some(&json!("verbose"))
        );

        press(&mut rt, Key::Left, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-set-choice-demo-ext-log_level-info")
        );
        press(&mut rt, Key::Left, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some("ext-set-choice-demo-ext-log_level-quiet"),
            "X-340: Left arrow must move choice focus to quiet"
        );
        assert_eq!(
            rt.state
                .ext_setting_drafts
                .get("demo-ext")
                .and_then(|m| m.get("log_level")),
            Some(&json!("quiet"))
        );

        // Tab leaves the radio group and reaches the enabled Save settings button.
        tab_to(&mut rt, "ext-set-save-demo-ext", &mut clock, ring_color);
        press(&mut rt, Key::Enter, &mut clock);

        let mut saved_patch: Option<serde_json::Value> = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::App(AppAction::SaveExtensionSettings { slug, patch }) = cmd
                && slug == "demo-ext"
            {
                saved_patch = Some(patch);
            }
        }
        assert_eq!(
            saved_patch,
            Some(json!({
                "auto_retry": true,
                "log_level": "quiet",
            })),
            "X-340: Save settings must dispatch SaveExtensionSettings with both keyboard-edited values"
        );
    }

    #[test]
    fn saved_overrides_have_a_quiet_keyboard_reset_and_undo() {
        let (mut st, mut rx) = settings_form_state();
        let schema = st.app.extension_settings.get_mut("demo-ext").unwrap();
        schema.set.push("auto_retry".into());
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        let reset = "ext-set-clear-demo-ext-auto_retry";
        let undo = "ext-set-undo-demo-ext-auto_retry";
        let button = find_live(&rt, reset);
        assert_eq!(button.role, "button");
        assert_eq!(
            button.accessible_name.as_deref(),
            Some("Clear Auto-retry override on save")
        );
        assert!(button.focusable && button.border_color.is_none());
        assert_eq!(&button.target[2..], &[38.0, 38.0]);
        assert_eq!(button.fill.a, 0.0);
        assert!(!rt.elements().iter().any(|e| {
            !e.exiting
                && (e.key.as_deref() == Some("ext-set-clear-demo-ext-log_level")
                    || e.text.as_deref() == Some("Clear"))
        }));
        tab_to(&mut rt, reset, &mut clock, ring_color);
        press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.ext_setting_drafts["demo-ext"]["auto_retry"],
            json!(null)
        );
        assert_eq!(
            find_live(&rt, undo).accessible_name.as_deref(),
            Some("Undo clearing Auto-retry")
        );
        tab_to(&mut rt, undo, &mut clock, ring_color);
        press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(!rt.state.ext_setting_drafts.contains_key("demo-ext"));
        rt.click(reset);
        settle(&mut rt, &mut clock);
        rt.click("ext-set-save-demo-ext");
        settle(&mut rt, &mut clock);
        assert!(
            std::iter::from_fn(|| rx.try_recv().ok()).any(|cmd| matches!(
                cmd,
                BackendCommand::App(AppAction::SaveExtensionSettings { slug, patch })
                    if slug == "demo-ext" && patch == json!({ "auto_retry": null })
            ))
        );
    }

    #[test]
    fn undo_scalar_reset_restores_only_the_saved_field() {
        for (kind, value, expected) in [("text", json!("saved"), "saved"), ("number", json!(17), "17")] {
            let (mut st, _rx) = settings_form_state();
            let schema = st.app.extension_settings.get_mut("demo-ext").unwrap();
            schema.fields[0].name = "limit".into();
            schema.fields[0].field_type = kind.into();
            schema.fields[0].default = None;
            schema.set.push("limit".into());
            schema.values.insert("limit".into(), value);
            st.sync_extension_setting_edits("demo-ext");
            st.ext_setting_drafts.insert(
                "demo-ext".into(),
                HashMap::from([("log_level".into(), json!("quiet"))]),
            );
            let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
            let mut clock = 0.0;
            settle(&mut rt, &mut clock);
            let key = "demo-ext:limit";
            assert_eq!(rt.state.ext_setting_edits[key].text, expected);
            rt.click("ext-set-clear-demo-ext-limit");
            settle(&mut rt, &mut clock);
            assert!(rt.state.ext_setting_edits[key].text.is_empty());
            assert_eq!(rt.state.ext_setting_drafts["demo-ext"]["limit"], json!(null));
            rt.click("ext-set-undo-demo-ext-limit");
            settle(&mut rt, &mut clock);
            assert_eq!(rt.state.ext_setting_edits[key].text, expected);
            assert_eq!(
                rt.state.ext_setting_drafts["demo-ext"],
                HashMap::from([("log_level".into(), json!("quiet"))])
            );
        }
    }

    #[test]
    fn a11y28_x340_settings_bool_and_choice_by_keyboard() {
        check_x340_settings_bool_and_choice();
    }
}

