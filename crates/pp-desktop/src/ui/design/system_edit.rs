//! The design system editor (P-226): value fields, the guidelines editor, the Modes panel, and
//! the save bar. Only people who can steer see it; a viewer keeps the read-only view.

use pp_protocol::types::{ConversationId, DesignResolvedToken, DesignSystemData};
use rune::{Color, El, TextEdit, Tx, col, row, text};
use rune_kit::{Kit, TextArea, TextInput};

use crate::app_state::{
    DesignSaveStatus, DesktopState, design_mode_name_error, design_token_raw_text,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

#[derive(Clone, Copy)]
enum Look {
    Primary,
    Plain,
    Danger,
}

/// A 26 pt keyboard button: `label` is the visible text, `name` the accessible name, which
/// starts with `label`.
#[allow(clippy::too_many_arguments)]
fn edit_btn(
    key: impl Into<String>,
    label: &str,
    name: impl Into<String>,
    look: Look,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (fill, border, hover, fg) = match look {
        Look::Primary => (
            t.brand_fill,
            t.brand_fill,
            t.brand_fill_hover,
            t.brand_fill_ink,
        ),
        Look::Plain => (t.card, t.hair_strong, t.card_raised, t.text),
        Look::Danger => (t.err_soft, t.err.alpha(0.45), t.err.alpha(0.22), t.err),
    };
    let mut body = row()
        .key(key.into())
        .h(26.0)
        .px(9.0)
        .items_center()
        .fluid()
        .radius(t.r_control)
        .fill(fill)
        .border(1.0, border)
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(fg)
                .truncate()
                .fluid(),
        );
    if !disabled {
        body = body.hover_fill(hover);
    }
    sheet_button(body, name, disabled, k, on_press)
}

/// The text a value field shows: the typed text, else the saved value.
fn shown_value(
    s: &DesktopState,
    conv_id: ConversationId,
    tok: &DesignResolvedToken,
    mode: &str,
) -> String {
    let key = (mode.to_string(), tok.name.clone());
    if let Some(typed) = s
        .design_system_draft(conv_id)
        .and_then(|d| d.values.get(&key))
    {
        return typed.clone();
    }
    tok.modes
        .get(mode)
        .map(design_token_raw_text)
        .unwrap_or_default()
}

/// The hex color a color token shows in `mode`, from the typed text when it is a hex color.
pub(super) fn edited_hex(
    s: &DesktopState,
    conv_id: ConversationId,
    tok: &DesignResolvedToken,
    mode: &str,
) -> Option<String> {
    s.design_system_draft(conv_id)
        .and_then(|d| d.values.get(&(mode.to_string(), tok.name.clone())))
        .map(|v| v.trim().to_string())
        .filter(|v| super::parse_hex_color(v).is_some())
}

/// A text field for the value of `tok` in `mode`.
pub(super) fn value_field(
    s: &DesktopState,
    conv_id: ConversationId,
    tok: &DesignResolvedToken,
    mode: &str,
    k: &Kit,
) -> El {
    let key = (conv_id, mode.to_string(), tok.name.clone());
    let shown = shown_value(s, conv_id, tok, mode);
    let temp;
    let edit = match s.design.system_value_edits.get(&key) {
        Some(edit) => edit,
        None => {
            temp = TextEdit::new(&shown);
            &temp
        }
    };
    let key_edit = key.clone();
    let key_change = key.clone();
    let (mode_c, token_c) = (mode.to_string(), tok.name.clone());
    col()
        .key(format!("design-sys-value-{mode}-{}", tok.name))
        .w_full()
        .min_w(0.0)
        .child(
            TextInput::new(edit)
                .label(format!("Value of {} in {mode}", tok.name))
                .placeholder("Value")
                .width(None)
                .on_edit(move |st: &mut DesktopState| {
                    st.design
                        .system_value_edits
                        .entry(key_edit.clone())
                        .or_insert_with(|| TextEdit::new(&shown))
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let typed = st
                        .design
                        .system_value_edits
                        .get(&key_change)
                        .map(|e| e.text.clone());
                    if let Some(typed) = typed {
                        st.design_system_set_value(conv_id, &mode_c, &token_c, typed);
                    }
                })
                .build(k),
        )
}

/// "Use default": gives a value of a mode that is not the default back to the default's.
pub(super) fn reset_button(
    conv_id: ConversationId,
    sys: &DesignSystemData,
    tok: &DesignResolvedToken,
    mode: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if sys.modes.first().map(String::as_str) == Some(mode) || !sys.modes.iter().any(|m| m == mode) {
        return None;
    }
    let (mode_c, token_c) = (mode.to_string(), tok.name.clone());
    Some(edit_btn(
        format!("design-sys-reset-{mode}-{}", tok.name),
        "Use default",
        format!("Use default for {}", tok.name),
        Look::Plain,
        false,
        k,
        t,
        move |st: &mut DesktopState| {
            st.design
                .system_value_edits
                .remove(&(conv_id, mode_c.clone(), token_c.clone()));
            st.design_system_reset_value(conv_id, &mode_c, &token_c);
        },
    ))
}

/// The guidelines editor: a multi-line field named "Guidelines, in Markdown".
pub(super) fn guidelines_editor(
    s: &DesktopState,
    conv_id: ConversationId,
    sys: &DesignSystemData,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let shown = s
        .design_system_draft(conv_id)
        .and_then(|d| d.guidelines.clone())
        .unwrap_or_else(|| sys.guidelines.clone());
    let temp;
    let edit = match s.design.system_guidelines_edits.get(&conv_id) {
        Some(edit) => edit,
        None => {
            temp = TextEdit::new(&shown);
            &temp
        }
    };
    col()
        .key("design-sys-guidelines")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(
            text("Guidelines, in Markdown")
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(
            TextArea::new(edit)
                .label("Guidelines, in Markdown")
                .placeholder("How to use the system: voice, layout, do and do not…")
                .width(None)
                .rows(8)
                .max_height(320.0)
                .return_inserts_newline(true)
                .on_edit(move |st: &mut DesktopState| {
                    st.design
                        .system_guidelines_edits
                        .entry(conv_id)
                        .or_insert_with(|| TextEdit::new(&shown))
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let typed = st
                        .design
                        .system_guidelines_edits
                        .get(&conv_id)
                        .map(|e| e.text.clone());
                    if let Some(typed) = typed {
                        st.design_system_set_guidelines(conv_id, typed);
                    }
                })
                .build(k),
        )
}

/// The "Modes…" button of the summary card.
pub(super) fn modes_button(sys: &DesignSystemData, open: bool, k: &Kit, t: &PocketTokens) -> El {
    let label = format!("Modes… ({})", sys.modes.len());
    edit_btn(
        "design-sys-modes",
        &label,
        if open {
            format!("{label}, close the modes")
        } else {
            label.clone()
        },
        Look::Plain,
        false,
        k,
        t,
        |st: &mut DesktopState| {
            st.design.system_modes_open = !st.design.system_modes_open;
            st.design.system_mode_remove_asking = None;
        },
    )
}

/// The "Publish documentation" button of the summary card (P-227).
pub(super) fn publish_docs_button(
    s: &DesktopState,
    conv_id: ConversationId,
    has_errors: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let busy = s.design.system_docs_busy;
    let label = if busy {
        "Publishing…"
    } else {
        "Publish documentation"
    };
    let help = if has_errors {
        "Fix the errors first"
    } else {
        "Make the system's documentation page a design"
    };
    edit_btn(
        "design-sys-publish-docs",
        label,
        label,
        Look::Plain,
        busy || has_errors,
        k,
        t,
        move |st: &mut DesktopState| {
            st.publish_design_system_docs(conv_id);
        },
    )
    .help(help)
}

/// The "Export for code" button of the summary card (P-227).
pub(super) fn export_code_button(
    s: &DesktopState,
    conv_id: ConversationId,
    has_errors: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let busy = s.design.system_export_busy;
    let label = if busy {
        "Making the files…"
    } else {
        "Export for code"
    };
    let help = if has_errors {
        "Fix the errors first"
    } else {
        "Save the generated files as a zip"
    };
    edit_btn(
        "design-sys-export-code",
        label,
        label,
        Look::Plain,
        busy || has_errors,
        k,
        t,
        move |st: &mut DesktopState| {
            st.export_design_system_code(conv_id);
        },
    )
    .help(help)
}

/// The Modes panel: each mode with its file, Remove (not the default), and Add with the web's
/// errors.
pub(super) fn modes_panel(
    s: &DesktopState,
    conv_id: ConversationId,
    sys: &DesignSystemData,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let busy = s.design_system_draft(conv_id).is_some_and(|d| d.mode_busy);
    let mut panel = col()
        .key("design-sys-modes-panel")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text("Modes").font(k.ty.small_medium).color(t.text));

    for (index, mode) in sys.modes.iter().enumerate() {
        let file = if index == 0 {
            "the default: tokens.json".to_string()
        } else {
            format!("tokens.{mode}.json")
        };
        let mut line = row()
            .key(format!("design-sys-mode-row-{mode}"))
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .child(
                col()
                    .grow(1.0)
                    .fluid()
                    .child(
                        text(mode)
                            .font(k.ty.small_medium)
                            .color(t.text)
                            .truncate()
                            .fluid(),
                    )
                    .child(
                        text(file)
                            .font(k.ty.small)
                            .color(t.muted)
                            .truncate()
                            .fluid(),
                    ),
            );
        if index > 0 {
            let asking = s.design.system_mode_remove_asking.as_deref() == Some(mode.as_str());
            let m = mode.clone();
            line = if asking {
                let m2 = mode.clone();
                line.child(edit_btn(
                    format!("design-sys-mode-delete-{mode}"),
                    "Delete its file",
                    format!("Delete its file: tokens.{mode}.json"),
                    Look::Danger,
                    busy,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if let Err(why) = st.remove_design_system_mode(conv_id, &m) {
                            st.app.push_notice("error", why);
                        }
                        st.design.system_mode_remove_asking = None;
                    },
                ))
                .child(edit_btn(
                    format!("design-sys-mode-keep-{mode}"),
                    "Keep",
                    format!("Keep {mode}"),
                    Look::Plain,
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if st.design.system_mode_remove_asking.as_deref() == Some(m2.as_str()) {
                            st.design.system_mode_remove_asking = None;
                        }
                    },
                ))
            } else {
                line.child(edit_btn(
                    format!("design-sys-mode-remove-{mode}"),
                    "Remove",
                    format!("Remove {mode}"),
                    Look::Plain,
                    busy,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.design.system_mode_remove_asking = Some(m.clone());
                    },
                ))
            };
        }
        panel = panel.child(line);
    }

    let name = s.design.system_mode_name_edit.text.clone();
    let why = design_mode_name_error(&sys.modes, &name);
    let can_add = !busy && !name.trim().is_empty() && why.is_none();
    let input = TextInput::new(&s.design.system_mode_name_edit)
        .label("Name of the new mode")
        .placeholder("Add a mode: dark, high-contrast…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.design.system_mode_name_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            let typed = st.design.system_mode_name_edit.text.clone();
            let ok = st.design_system_of(conv_id).is_some_and(|sys| {
                !typed.trim().is_empty() && design_mode_name_error(&sys.modes, &typed).is_none()
            });
            if ok && !st.design_system_draft(conv_id).is_some_and(|d| d.mode_busy) {
                add_mode(st, conv_id);
            }
        })
        .build(k);
    panel = panel.child(
        row()
            .key("design-sys-mode-add")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(col().grow(1.0).fluid().child(input))
            .child(edit_btn(
                "design-sys-mode-add-btn",
                "Add",
                "Add the mode",
                Look::Primary,
                !can_add,
                k,
                t,
                move |st: &mut DesktopState| add_mode(st, conv_id),
            )),
    );
    if let Some(why) = why {
        panel = panel.child(
            text(why)
                .key("design-sys-mode-error")
                .font(k.ty.small)
                .color(t.err)
                .w_full()
                .flow(),
        );
    }
    panel.child(
        text("New modes inherit default values until overridden.")
            .font(k.ty.small)
            .color(t.muted)
            .w_full()
            .flow(),
    )
}

/// Adds the mode named in the field, and closes the panel when the request goes out.
fn add_mode(st: &mut DesktopState, conv_id: ConversationId) {
    let typed = st.design.system_mode_name_edit.text.clone();
    match st.add_design_system_mode(conv_id, &typed) {
        Ok(()) => {
            st.design.system_mode_name_edit = TextEdit::default();
            st.design.system_modes_open = false;
        }
        Err(why) => st.app.push_notice("error", why),
    }
}

/// The note for a viewer: the system is read-only.
pub(super) fn read_only_note(k: &Kit, t: &PocketTokens) -> El {
    row()
        .key("design-sys-readonly")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(icons::svg(&icons::EYE, 13.0, t.muted).a11y_hidden())
        .child(
            text("Read-only. Only people who can steer can edit.")
                .font(k.ty.small)
                .color(t.muted)
                .w_full()
                .flow(),
        )
}

fn alert_row(fg: Color, bg: Color, t: &PocketTokens) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .padding(8.0)
        .gap(4.0)
        .radius(t.r_row)
        .fill(bg)
        .border(1.0, fg.alpha(0.35))
}

/// The save bar: what is unsaved or saved, Discard (with a count), Save, Saving…, Try again, and
/// the conflict notice with Load the new version. `None` when there is nothing to show.
pub(super) fn save_bar(
    s: &DesktopState,
    conv_id: ConversationId,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if !s.design_system_can_edit() {
        return None;
    }
    s.design_system_of(conv_id)?;
    let count = s.design_system_unsaved_count(conv_id);
    let status = s
        .design_system_draft(conv_id)
        .map(|d| d.status.clone())
        .unwrap_or_default();
    let can_history = |redo| {
        s.design_system_draft(conv_id)
            .is_some_and(|draft| draft.history_available(redo))
    };
    let shows = count > 0
        || can_history(false)
        || can_history(true)
        || matches!(
            status,
            DesignSaveStatus::Saved { .. }
                | DesignSaveStatus::Conflict { .. }
                | DesignSaveStatus::Refused { .. }
        );
    if !shows {
        return None;
    }

    let mut bar = col()
        .key("design-sys-savebar")
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    match &status {
        DesignSaveStatus::Refused { error, problems } => {
            let mut alert = alert_row(t.err, t.err_soft, t)
                .key("design-sys-save-error")
                .child(
                    text(error)
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .w_full()
                        .flow(),
                );
            for p in problems.iter().take(3) {
                alert = alert.child(
                    text(&p.message)
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .flow(),
                );
            }
            bar = bar.child(alert);
        }
        DesignSaveStatus::Conflict { .. } => {
            bar = bar.child(
                alert_row(t.warn, t.warn_soft, t)
                    .key("design-sys-save-conflict")
                    .child(
                        text(
                            "The design system changed on disk after you opened it. Your edits are kept.",
                        )
                        .font(k.ty.small)
                        .color(t.text)
                        .w_full()
                        .flow(),
                    )
                    .child(
                        row().w_full().min_w(0.0).child(edit_btn(
                            "design-sys-load-again",
                            "Load the new version",
                            "Load the new version, keep your edits",
                            Look::Plain,
                            false,
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                st.reload_design_system_keeping_edits(conv_id);
                            },
                        )),
                    ),
            );
        }
        _ => {}
    }

    let summary = match &status {
        DesignSaveStatus::Saved { note } if count == 0 => {
            text(note).font(k.ty.small_medium).color(t.ok)
        }
        _ => text(format!(
            "{count} unsaved change{}",
            if count == 1 { "" } else { "s" }
        ))
        .font(k.ty.small_medium)
        .color(t.text),
    };
    let mut line = row()
        .key("design-sys-save-row")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(col().grow(1.0).fluid().child(summary.truncate().fluid()));

    if can_history(false) || can_history(true) {
        for (redo, label) in [(false, "Undo"), (true, "Redo")] {
            line = line.child(edit_btn(
                format!("design-sys-{}", label.to_lowercase()),
                label,
                format!("{label} design edit"),
                Look::Plain,
                !can_history(redo),
                k,
                t,
                move |st| st.design_system_history(conv_id, redo),
            ));
        }
    }
    if count > 0 {
        let saving = status == DesignSaveStatus::Saving;
        let asking = count > 1 && s.design.system_discard_asked == Some(count);
        let discard_label = if asking {
            format!("Discard {count}?")
        } else {
            "Discard".to_string()
        };
        line = line.child(edit_btn(
            "design-sys-discard",
            &discard_label,
            if asking {
                format!("{discard_label} Press again to drop the edits")
            } else {
                format!(
                    "Discard {count} unsaved change{}",
                    if count == 1 { "" } else { "s" }
                )
            },
            if asking { Look::Danger } else { Look::Plain },
            saving,
            k,
            t,
            move |st: &mut DesktopState| {
                let count = st.design_system_unsaved_count(conv_id);
                if count > 1 && st.design.system_discard_asked != Some(count) {
                    st.design.system_discard_asked = Some(count);
                } else {
                    st.design.system_discard_asked = None;
                    st.discard_design_system_edits(conv_id);
                }
            },
        ));
        let save_label = match &status {
            DesignSaveStatus::Saving => "Saving…",
            DesignSaveStatus::Refused { .. } => "Try again",
            _ => "Save",
        };
        let conflict = matches!(status, DesignSaveStatus::Conflict { .. });
        line = line.child(edit_btn(
            "design-sys-save",
            save_label,
            save_label,
            Look::Primary,
            saving || conflict,
            k,
            t,
            move |st: &mut DesktopState| {
                st.design.system_discard_asked = None;
                st.save_design_system(conv_id);
            },
        ));
    }
    Some(bar.child(line))
}

#[cfg(test)]
mod t139_tests {
    //! P-226: the editor UI of the System tab: it fits a 420 pt pane, its controls are named
    //! keyboard buttons, a conflict turns Save off, and a viewer sees the read-only view.

    use std::collections::HashMap;

    use pp_protocol::types::{
        DesignResolvedToken, DesignSystemData, DesignSystemProblem, DesignSystemResponse,
        DesignTokenModeValue,
    };
    use pp_state::InspectorTab;
    use rune::{Cx, El, Env, Runtime, TextEdit, col};
    use serde_json::json;

    use super::super::render_design_studio;
    use crate::app_state::{DesignSaveStatus, DesignTab, DesktopState};
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;

    const PANE: &str = "t139-pane";
    const LONG: &str = "a-very-long-unbroken-token-name-segment-0123456789abcdef-0123456789abcdef";

    fn render_in_pane(s: &DesktopState, _cx: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        col()
            .key(PANE)
            .w(s.inspector_pane.width())
            .h_full()
            .min_h(0.0)
            .child(render_design_studio(s, &k))
    }

    fn mode_value(v: serde_json::Value) -> DesignTokenModeValue {
        DesignTokenModeValue {
            css: v.as_str().unwrap_or("16px").to_string(),
            hex: v
                .as_str()
                .filter(|s| s.starts_with('#'))
                .map(str::to_string),
            value: v,
            ..Default::default()
        }
    }

    fn tok(
        name: &str,
        ty: &str,
        light: serde_json::Value,
        dark: serde_json::Value,
    ) -> DesignResolvedToken {
        let mut modes = HashMap::new();
        modes.insert("light".to_string(), mode_value(light));
        modes.insert("dark".to_string(), mode_value(dark));
        DesignResolvedToken {
            name: name.into(),
            token_type: ty.into(),
            modes,
            ..Default::default()
        }
    }

    /// The System tab of the demo session with a 2-mode system, as `role`.
    fn editor_state(role: &str) -> (DesktopState, u64) {
        let mut s = DesktopState::new_with_demo(None, None, true);
        s.apply_scene("chat");
        let conv_id = s.app.active_session.unwrap_or(101);
        s.app.user.role = role.into();
        s.app.inspector = InspectorTab::Design;
        s.inspector_pane.set_width(420.0);
        s.design.tab = DesignTab::System;
        s.design.system_by_room.insert(
            conv_id,
            DesignSystemResponse {
                system: Some(DesignSystemData {
                    name: "Pocket UI".into(),
                    modes: vec!["light".into(), "dark".into()],
                    tokens: vec![
                        tok("color.brand", "color", json!("#e85d3c"), json!("#f07a5c")),
                        tok(
                            &format!("color.{LONG}"),
                            "color",
                            json!("#111111"),
                            json!("#eeeeee"),
                        ),
                        tok(
                            "space.md",
                            "dimension",
                            json!({ "value": 16, "unit": "px" }),
                            json!({ "value": 16, "unit": "px" }),
                        ),
                        tok(
                            &format!("space.{LONG}"),
                            "dimension",
                            json!({ "value": 4, "unit": "px" }),
                            json!({ "value": 4, "unit": "px" }),
                        ),
                    ],
                    guidelines: format!("Keep it calm: {LONG}"),
                    revision: "rev1".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        (s, conv_id)
    }

    fn run(st: DesktopState, width: f32) -> Runtime<DesktopState> {
        let mut st = st;
        st.inspector_pane.set_width(width);
        let mut rt = Runtime::new(
            st,
            render_in_pane,
            (width.max(600.0), 1400.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn live<'a>(all: &'a [rune::ElementInfo], key: &str) -> Option<&'a rune::ElementInfo> {
        all.iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn name_of(e: &rune::ElementInfo) -> String {
        e.accessible_name
            .clone()
            .or(e.label.clone())
            .unwrap_or_default()
    }

    /// Every visible element inside the pane stays inside it.
    fn assert_inside_pane(rt: &Runtime<DesktopState>, label: &str) {
        assert_no_horizontal_overflow(rt, PANE, label);
        let pane = rect_of(rt, PANE);
        let all = rt.elements();
        let pane_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(PANE))
            .expect("pane");
        let mut bad = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            if idx == pane_idx
                || e.exiting
                || e.rect[2] <= 0.0
                || e.rect[3] <= 0.0
                || e.virtual_extent
            {
                continue;
            }
            let mut cur = e.parent;
            let (mut inside, mut in_scroll_x) = (false, false);
            while let Some(pi) = cur {
                in_scroll_x |= all[pi].scroll_axes[0];
                if pi == pane_idx {
                    inside = true;
                    break;
                }
                cur = all[pi].parent;
            }
            if inside
                && !in_scroll_x
                && (e.rect[0] < pane[0] - 1.0 || e.rect[0] + e.rect[2] > pane[0] + pane[2] + 1.0)
            {
                bad.push(format!("{:?} {:?} {}", e.key, e.rect, e.path));
            }
        }
        assert!(
            bad.is_empty(),
            "{label}: {} rect(s) leave the pane:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }

    #[inline(never)]
    fn fits_with(width: f32, dark: bool) {
        let (mut s, conv_id) = editor_state("owner");
        if dark {
            s.design.system_selected_mode = Some("dark".into());
        }
        s.design.system_modes_open = true;
        s.design.system_mode_name_edit = TextEdit::new("Dark");
        s.design_system_set_value(conv_id, "light", "color.brand", "#123456".into());
        s.design_system_set_guidelines(conv_id, "Be calm.".into());
        let draft = s.design.system_drafts.get_mut(&conv_id).expect("draft");
        draft.status = DesignSaveStatus::Refused {
            error: format!("The save failed: {LONG}"),
            problems: vec![DesignSystemProblem {
                level: "error".into(),
                message: format!("Token {LONG} is not a color"),
                ..Default::default()
            }],
        };
        let rt = run(s, width);
        let label = format!("System editor at {width} pt (dark {dark})");
        assert_inside_pane(&rt, &label);
        let all = rt.elements();
        for key in [
            "design-sys-modes",
            "design-sys-modes-panel",
            "design-sys-mode-error",
            "design-sys-mode-add-btn",
            "design-sys-guidelines",
            "design-sys-savebar",
            "design-sys-save-error",
            "design-sys-discard",
            "design-sys-save",
            "design-sys-value-light-color.brand",
            "design-sys-value-light-space.md",
        ] {
            if dark && key.starts_with("design-sys-value-light") {
                continue;
            }
            assert!(live(&all, key).is_some(), "{label}: {key} is missing");
        }
        if dark {
            assert!(
                live(&all, "design-sys-reset-dark-color.brand").is_some(),
                "{label}: Use default"
            );
        }
        assert_eq!(
            live(&all, "design-sys-mode-error")
                .and_then(|e| e.text.clone())
                .as_deref(),
            Some("There is a mode by that name.")
        );
        assert_eq!(name_of(live(&all, "design-sys-save").unwrap()), "Try again");
    }

    #[test]
    fn t139_system_editor_fits_420pt_pane() {
        fits_with(420.0, false);
        fits_with(420.0, true);
        fits_with(320.0, false);
    }

    #[test]
    fn t139_save_bar_buttons_are_named_keyboard_buttons() {
        let (mut s, conv_id) = editor_state("owner");
        s.design_system_set_value(conv_id, "light", "color.brand", "#123456".into());
        s.design_system_set_value(conv_id, "light", "space.md", "20px".into());
        let mut rt = run(s, 420.0);
        let all = rt.elements();
        for (key, name) in [
            ("design-sys-save", "Save"),
            ("design-sys-discard", "Discard 2 unsaved changes"),
            ("design-sys-modes", "Modes… (2)"),
        ] {
            let e = live(&all, key).unwrap_or_else(|| panic!("{key} is missing"));
            assert_eq!(e.role, "button", "{key} role");
            assert_eq!(name_of(e), name, "{key} name");
            assert!(e.focusable, "{key} is a Tab stop");
            assert!(
                e.rect[3] >= 24.0,
                "{key} is 24 pt tall at least: {:?}",
                e.rect
            );
        }
        let mode_tab = live(&all, "design-sys-mode-dark").expect("mode tab");
        assert_eq!(mode_tab.role, "tab");

        // Discard asks first when there is more than 1 change.
        rt.click("design-sys-discard");
        rt.frame(3.0);
        assert_eq!(rt.state.design_system_unsaved_count(conv_id), 2);
        let all = rt.elements();
        assert_eq!(
            live(&all, "design-sys-discard").map(name_of).as_deref(),
            Some("Discard 2? Press again to drop the edits")
        );
        rt.click("design-sys-discard");
        rt.frame(3.5);
        assert_eq!(rt.state.design_system_unsaved_count(conv_id), 0);
    }

    #[test]
    fn undo_and_redo_span_modes_guidelines_and_resets_but_not_discards_or_sessions() {
        let (mut s, id) = editor_state("owner");
        let key = ("dark".to_string(), "color.brand".to_string());
        s.design_system_set_value(id, "dark", "color.brand", "#ab".into());
        s.design_system_set_value(id, "dark", "color.brand", "#abcdef".into());
        s.design_system_set_guidelines(id, "Use this color".into());
        s.design_system_reset_value(id, "dark", "color.brand");
        let mut rt = run(s, 420.0);
        assert_inside_pane(&rt, "history controls");
        rt.click("design-sys-undo");
        rt.frame(2.0);
        assert_eq!(rt.state.design.system_drafts[&id].values[&key], "#abcdef");
        rt.click("design-sys-undo");
        rt.frame(2.25);
        assert!(rt.state.design.system_drafts[&id].guidelines.is_none());
        rt.click("design-sys-undo");
        rt.frame(2.5);
        assert_eq!(rt.state.design_system_unsaved_count(id), 0);
        rt.click("design-sys-redo");
        rt.frame(2.75);
        assert_eq!(rt.state.design.system_drafts[&id].values[&key], "#abcdef");
        rt.state
            .design_system_set_value(id, "light", "color.brand", "#ffffff".into());
        assert!(!rt.state.design.system_drafts[&id].history_available(true));
        rt.state.app.user.role = "viewer".into();
        rt.state.design_system_history(id, false);
        assert_eq!(rt.state.design_system_unsaved_count(id), 2);
        rt.state.app.user.role = "owner".into();
        rt.state.app.active_session = Some(id + 1);
        rt.state.design_system_history(id, false);
        assert_eq!(rt.state.design_system_unsaved_count(id), 2);
        rt.state.app.active_session = Some(id);
        rt.state.discard_design_system_edits(id);
        assert!(!rt.state.design.system_drafts[&id].history_available(false));
    }

    #[test]
    fn t139_typing_a_value_makes_an_edit() {
        let (s, conv_id) = editor_state("owner");
        let mut rt = run(s, 420.0);
        rt.click("design-sys-value-light-space.md");
        rt.frame(2.5);
        rt.key(rune::KeyEvent {
            key: rune::Key::Text("8".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(3.0);
        let typed = rt.state.design_system_draft(conv_id).and_then(|d| {
            d.values
                .get(&("light".to_string(), "space.md".to_string()))
                .cloned()
        });
        assert!(
            typed
                .as_deref()
                .is_some_and(|t| t.contains('8') && t.contains("16")),
            "typing in the field makes a draft value: {typed:?}"
        );
        assert_eq!(rt.state.design_system_unsaved_count(conv_id), 1);
        let all = rt.elements();
        assert!(
            live(&all, "design-sys-save").is_some(),
            "the save bar shows"
        );
    }

    #[test]
    fn t139_conflict_turns_save_off_and_load_again_keeps_edits() {
        let (mut s, conv_id) = editor_state("owner");
        s.design_system_set_value(conv_id, "light", "color.brand", "#123456".into());
        s.design
            .system_drafts
            .get_mut(&conv_id)
            .expect("draft")
            .status = DesignSaveStatus::Conflict {
            message: "changed".into(),
        };
        let mut rt = run(s, 420.0);
        let all = rt.elements();
        let save = live(&all, "design-sys-save").expect("Save shows during a conflict");
        assert!(
            save.disabled && !save.focusable,
            "Save is off during a conflict"
        );
        let again = live(&all, "design-sys-load-again").expect("Load the new version");
        assert_eq!(name_of(again), "Load the new version, keep your edits");
        assert!(again.focusable);
        rt.click("design-sys-save");
        rt.frame(2.5);
        assert!(matches!(
            rt.state
                .design_system_draft(conv_id)
                .map(|d| d.status.clone()),
            Some(DesignSaveStatus::Conflict { .. })
        ));
        rt.click("design-sys-load-again");
        rt.frame(3.0);
        let draft = rt.state.design_system_draft(conv_id).expect("draft");
        assert_eq!(draft.status, DesignSaveStatus::Idle);
        assert!(draft.reload_keeps_edits);
        assert_eq!(
            rt.state.design_system_unsaved_count(conv_id),
            1,
            "the edits stay"
        );
    }

    #[test]
    fn t139_viewer_sees_read_only_system() {
        let (s, _) = editor_state("viewer");
        let rt = run(s, 420.0);
        let all = rt.elements();
        assert!(
            live(&all, "design-sys-readonly").is_some(),
            "the read-only note shows"
        );
        for key in [
            "design-sys-modes",
            "design-sys-savebar",
            "design-sys-save",
            "design-sys-value-light-color.brand",
        ] {
            assert!(live(&all, key).is_none(), "a viewer has no {key}");
        }
        assert!(
            !all.iter().any(|e| !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("design-sys-value-"))),
            "a viewer has no value field"
        );
    }
}
