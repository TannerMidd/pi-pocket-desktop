use std::collections::{HashMap, HashSet};

use pp_protocol::types::{
    ApprovalRequest, AskField, AskForm,
};
use rune::{Color, Cursor, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;

use super::approvals::respond_approval_with_values;

fn collect_ask_values(s: &DesktopState, approval_id: &str, form: &AskForm) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let drafts = s.ask_drafts.get(approval_id);
    let others = s.ask_other_drafts.get(approval_id);

    for field in &form.fields {
        let has_choices = field.choices.as_ref().is_some_and(|c| !c.is_empty());
        let val = if has_choices {
            let other_val = others
                .and_then(|m| m.get(&field.name))
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            other_val.unwrap_or_else(|| {
                drafts
                    .and_then(|m| m.get(&field.name))
                    .cloned()
                    .unwrap_or_default()
            })
        } else {
            drafts
                .and_then(|m| m.get(&field.name))
                .cloned()
                .unwrap_or_default()
        };
        out.insert(field.name.clone(), val);
    }
    out
}

pub(super) fn render_ask_card(
    s: &DesktopState,
    approval: &ApprovalRequest,
    form: &AskForm,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let aid = approval.id.as_str();
    let owner_id = s
        .app
        .users
        .iter()
        .find(|u| u.role == "owner")
        .map(|u| u.id.as_str());
    let target_uid = approval.requested_by.as_deref().or(owner_id);
    let mine = s.app.user.id.is_empty()
        || target_uid.is_none()
        || target_uid == Some(s.app.user.id.as_str());

    let who = approval
        .requested_by
        .as_deref()
        .and_then(|uid| s.app.users.iter().find(|u| u.id == uid).map(|u| u.name.as_str()))
        .unwrap_or("the person Pi works for");

    let collected = collect_ask_values(s, aid, form);
    let ready = !form.fields.is_empty()
        && form
            .fields
            .iter()
            .all(|f| collected.get(&f.name).is_some_and(|v| !v.trim().is_empty()));
    let has_plain_field = form
        .fields
        .iter()
        .any(|f| f.choices.as_ref().is_none_or(Vec::is_empty));

    let title_str = if form.title.trim().is_empty() {
        "Question from Pi"
    } else {
        form.title.as_str()
    };

    let mut header_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(text(title_str).font(k.ty.body_medium).color(t.text).wrap());

    if let Some(ref intro) = form.text
        && !intro.trim().is_empty()
    {
        header_col = header_col.child(
            text(intro.as_str())
                .font(k.ty.ui)
                .color(t.muted)
                .wrap()
                .wrap_anywhere(),
        );
    }

    let header = row()
        .key(format!("{pane_key}-ask-{aid}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_start()
        .gap(10.0)
        .child(
            row()
                .size(26.0, 26.0)
                .center()
                .radius(t.r_control)
                .fill(t.brand_soft)
                .child(icons::svg(&icons::HELP, 14.5, t.brand)),
        )
        .child(header_col);

    let mut card = col()
        .key(format!("{pane_key}-ask-{aid}"))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_window)
        .fill(t.card)
        .border(1.5, t.brand.alpha(0.65))
        .child(header);

    if mine {
        for (f_idx, field) in form.fields.iter().enumerate() {
            card = card.child(render_ask_field(s, aid, f_idx, field, pane_key, k, t));
        }

        if has_plain_field {
            card = card.child(
                col().w_full().min_w(0.0).child(
                    text("What you type goes to the page or tool that asked. Pi does not see it.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .wrap(),
                ),
            );
        }
    } else {
        card = card.child(
            col().w_full().min_w(0.0).child(
                text(format!("Waiting for {who} to answer."))
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );
    }

    let decline_id = approval.id.clone();
    let decline_btn = el()
        .key(format!("{pane_key}-ask-{aid}-decline"))
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut DesktopState| {
            respond_approval_with_values(st, decline_id.clone(), false, None);
        })
        .child(text("Decline").font(k.ty.ui_medium).color(t.err));

    let mut actions = row()
        .key(format!("{pane_key}-ask-{aid}-actions"))
        .w_full()
        .justify_end()
        .items_center()
        .gap(8.0)
        .child(decline_btn);

    if mine {
        let submit_label = if form.submit.trim().is_empty() {
            "Submit"
        } else {
            form.submit.as_str()
        };
        let submit_id = approval.id.clone();
        let submit_values = collected;

        let mut submit_btn = el()
            .key(format!("{pane_key}-ask-{aid}-submit"))
            .px(16.0)
            .py(6.0)
            .radius(t.r_control)
            .fill(if ready {
                t.brand_fill
            } else {
                t.card_raised.alpha(0.55)
            })
            .border(1.0, if ready { t.brand_fill } else { t.hair })
            .child(text(submit_label).font(k.ty.ui_medium).color(if ready {
                t.brand_fill_ink
            } else {
                t.faint
            }));

        if ready {
            let brand_hover = if t.is_light {
                mix(t.brand_fill, t.text, 0.12)
            } else {
                mix(t.brand_fill, t.text, 0.10)
            };
            let brand_press = if t.is_light {
                mix(t.brand_fill, t.text, 0.22)
            } else {
                mix(t.brand_fill, t.desk, 0.14)
            };
            submit_btn = submit_btn
                .hover_fill(brand_hover)
                .press_fill(brand_press)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    respond_approval_with_values(
                        st,
                        submit_id.clone(),
                        true,
                        Some(submit_values.clone()),
                    );
                });
        }

        actions = actions.child(submit_btn);
    }

    card.child(actions)
}

#[allow(clippy::too_many_arguments)]
fn render_ask_field(
    s: &DesktopState,
    approval_id: &str,
    field_idx: usize,
    field: &AskField,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut field_col = col()
        .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0);

    // Optional header badge + question label
    let mut label_row = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .flex_wrap();

    if let Some(ref hdr) = field.header
        && !hdr.trim().is_empty()
    {
        label_row = label_row.child(
            el().px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .fluid()
                .child(text(hdr.as_str()).font(k.ty.small_medium).color(t.brand).truncate()),
        );
    }

    if !field.label.trim().is_empty() {
        label_row = label_row.child(
            col().grow(1.0).min_w(0.0).child(
                text(field.label.as_str())
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .wrap()
                    .wrap_anywhere(),
            ),
        );
    }

    if field.multiple {
        label_row = label_row.child(
            text("Choose one or more")
                .font(k.ty.small)
                .color(t.faint),
        );
    }

    field_col = field_col.child(label_row);

    if let Some(ref choices) = field.choices
        && !choices.is_empty()
    {
        let current_draft = s
            .ask_drafts
            .get(approval_id)
            .and_then(|m| m.get(&field.name))
            .map(String::as_str)
            .unwrap_or("");
        let selected_labels: HashSet<&str> = current_draft
            .lines()
            .filter(|l| !l.is_empty())
            .collect();
        let all_choice_labels: Vec<String> = choices.iter().map(|c| c.label.clone()).collect();

        let mut choices_col = col()
            .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}-ch"))
            .w_full()
            .min_w(0.0)
            .gap(6.0);

        for (c_idx, choice) in choices.iter().enumerate() {
            let is_selected = selected_labels.contains(choice.label.as_str());
            let aid_owned = approval_id.to_string();
            let fname_owned = field.name.clone();
            let label_owned = choice.label.clone();
            let ordered_labels = all_choice_labels.clone();
            let multiple = field.multiple;
            let other_edit_key = format!("ask-other:{approval_id}:{}", field.name);

            let indicator_el = if multiple {
                row()
                    .mt(2.0)
                    .size(16.0, 16.0)
                    .center()
                    .radius(4.0)
                    .fill(if is_selected { t.brand_fill } else { t.card })
                    .border(
                        1.2,
                        if is_selected { t.brand_fill } else { t.hair_strong },
                    )
                    .child(if is_selected {
                        icons::svg(&icons::CHECK, 11.0, t.brand_fill_ink)
                    } else {
                        el()
                    })
            } else {
                row()
                    .mt(2.0)
                    .size(16.0, 16.0)
                    .center()
                    .radius(8.0)
                    .fill(Color::TRANSPARENT)
                    .border(
                        1.5,
                        if is_selected { t.brand } else { t.hair_strong },
                    )
                    .child(if is_selected {
                        el().size(8.0, 8.0).radius(4.0).fill(t.brand)
                    } else {
                        el()
                    })
            };

            let mut text_stack = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(choice.label.as_str())
                        .font(k.ty.ui_medium)
                        .color(if is_selected { t.brand } else { t.text })
                        .wrap()
                        .wrap_anywhere(),
                );

            if let Some(ref desc) = choice.description
                && !desc.trim().is_empty()
            {
                text_stack = text_stack.child(
                    text(desc.as_str())
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere(),
                );
            }

            let choice_card = row()
                .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}-c-{c_idx}"))
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(9.0)
                .px(11.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(if is_selected { t.brand_soft } else { t.well })
                .hover_fill(if is_selected {
                    t.brand.alpha(0.18)
                } else {
                    k.c.hover
                })
                .border(
                    1.0,
                    if is_selected {
                        t.brand.alpha(0.65)
                    } else {
                        t.hair
                    },
                )
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut DesktopState| {
                    let entry = st.ask_drafts.entry(aid_owned.clone()).or_default();
                    let next_val = if multiple {
                        let cur = entry.get(&fname_owned).cloned().unwrap_or_default();
                        let mut cur_set: HashSet<String> = cur
                            .lines()
                            .filter(|l| !l.is_empty())
                            .map(ToOwned::to_owned)
                            .collect();
                        if !cur_set.remove(&label_owned) {
                            cur_set.insert(label_owned.clone());
                        }
                        ordered_labels
                            .iter()
                            .filter(|lbl| cur_set.contains(*lbl))
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        label_owned.clone()
                    };
                    if next_val.is_empty() {
                        entry.remove(&fname_owned);
                    } else {
                        entry.insert(fname_owned.clone(), next_val);
                    }
                    if let Some(om) = st.ask_other_drafts.get_mut(&aid_owned) {
                        om.remove(&fname_owned);
                    }
                    st.surface_text_edits.remove(&other_edit_key);
                })
                .child(indicator_el)
                .child(text_stack);

            choices_col = choices_col.child(choice_card);
        }

        field_col = field_col.child(choices_col);

        if field.other {
            let edit_key = format!("ask-other:{approval_id}:{}", field.name);
            let current_other = s
                .ask_other_drafts
                .get(approval_id)
                .and_then(|m| m.get(&field.name))
                .cloned()
                .unwrap_or_default();
            let fallback_edit = TextEdit::new(&current_other);
            let edit_ref = s
                .surface_text_edits
                .get(&edit_key)
                .unwrap_or(&fallback_edit);

            let ek_edit = edit_key.clone();
            let init_edit = current_other.clone();
            let ek_chg = edit_key.clone();
            let aid_chg = approval_id.to_string();
            let fname_chg = field.name.clone();
            let placeholder = field
                .placeholder
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or("Or type your own answer…");

            let other_input = TextInput::new(edit_ref)
                .placeholder(placeholder)
                .width(None)
                .on_edit(move |st: &mut DesktopState| {
                    st.surface_text_edits
                        .entry(ek_edit.clone())
                        .or_insert_with(|| TextEdit::new(&init_edit))
                })
                .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                    let val = st
                        .surface_text_edits
                        .get(&ek_chg)
                        .map(|e| e.text.clone())
                        .unwrap_or_default();
                    if val.trim().is_empty() {
                        if let Some(m) = st.ask_other_drafts.get_mut(&aid_chg) {
                            m.remove(&fname_chg);
                        }
                    } else {
                        st.ask_other_drafts
                            .entry(aid_chg.clone())
                            .or_default()
                            .insert(fname_chg.clone(), val);
                        if let Some(m) = st.ask_drafts.get_mut(&aid_chg) {
                            m.remove(&fname_chg);
                        }
                    }
                })
                .build(k);

            field_col = field_col.child(other_input);
        }
    } else {
        // Plain text / secret field
        let edit_key = format!("ask-plain:{approval_id}:{}", field.name);
        let current_val = s
            .ask_drafts
            .get(approval_id)
            .and_then(|m| m.get(&field.name))
            .cloned()
            .unwrap_or_default();
        let fallback_edit = TextEdit::new(&current_val);
        let edit_ref = s
            .surface_text_edits
            .get(&edit_key)
            .unwrap_or(&fallback_edit);

        let ek_edit = edit_key.clone();
        let init_edit = current_val.clone();
        let ek_chg = edit_key.clone();
        let aid_chg = approval_id.to_string();
        let fname_chg = field.name.clone();
        let placeholder = field
            .placeholder
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or("Type your answer…");

        let mut ti = TextInput::new(edit_ref);
        if field.secret {
            ti = ti.secure();
        }
        let plain_input = ti
            .placeholder(placeholder)
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                st.surface_text_edits
                    .entry(ek_edit.clone())
                    .or_insert_with(|| TextEdit::new(&init_edit))
            })
            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                let val = st
                    .surface_text_edits
                    .get(&ek_chg)
                    .map(|e| e.text.clone())
                    .unwrap_or_default();
                if val.is_empty() {
                    if let Some(m) = st.ask_drafts.get_mut(&aid_chg) {
                        m.remove(&fname_chg);
                    }
                } else {
                    st.ask_drafts
                        .entry(aid_chg.clone())
                        .or_default()
                        .insert(fname_chg.clone(), val);
                }
            })
            .build(k);

        field_col = field_col.child(plain_input);
    }

    field_col
}

