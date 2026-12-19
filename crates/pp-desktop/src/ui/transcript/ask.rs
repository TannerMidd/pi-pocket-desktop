use std::collections::{HashMap, HashSet};

use pp_protocol::types::{
    ApprovalRequest, AskField, AskForm,
};
use rune::{Color, Cursor, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};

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

fn submit_ask_if_ready(st: &mut DesktopState, aid: &str, form: &AskForm) {
    if !crate::ui::boards::can_steer(st) {
        return;
    }
    let collected = collect_ask_values(st, aid, form);
    let ready = !form.fields.is_empty()
        && form
            .fields
            .iter()
            .all(|f| collected.get(&f.name).is_some_and(|v| !v.trim().is_empty()));
    if ready {
        respond_approval_with_values(st, aid.to_string(), true, Some(collected));
    }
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
            card = card.child(render_ask_field(
                s,
                aid,
                f_idx,
                field,
                pane_key,
                k,
                t,
                f_idx == 0,
            ));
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

    if !crate::ui::boards::can_steer(s) {
        return card;
    }

    let decline_id = approval.id.clone();
    let decline_visual = row()
        .key(format!("{pane_key}-ask-{aid}-decline"))
        .min_w(24.0)
        .min_h(24.0)
        .center()
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .child(text("Decline").font(k.ty.ui_medium).color(t.err));
    let decline_btn = sheet_button(
        decline_visual,
        "Decline",
        false,
        k,
        move |st: &mut DesktopState| {
            respond_approval_with_values(st, decline_id.clone(), false, None);
        },
    );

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

        let submit_visual = row()
            .key(format!("{pane_key}-ask-{aid}-submit"))
            .min_w(24.0)
            .min_h(24.0)
            .center()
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

        let submit_btn = if ready {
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
            sheet_button(
                submit_visual.hover_fill(brand_hover).press_fill(brand_press),
                submit_label,
                false,
                k,
                move |st: &mut DesktopState| {
                    respond_approval_with_values(
                        st,
                        submit_id.clone(),
                        true,
                        Some(submit_values.clone()),
                    );
                },
            )
        } else {
            headless::Button::new(submit_visual.cursor(Cursor::Default).hit())
                .label(submit_label)
                .disabled(true)
                .build()
        };

        actions = actions.child(submit_btn);
    }

    card.child(actions)
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn render_ask_field(
    s: &DesktopState,
    approval_id: &str,
    field_idx: usize,
    field: &AskField,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
    focus_first: bool,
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
                        icons::svg(&icons::CHECK, 11.0, t.brand_fill_ink).a11y_hidden()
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

            let desc_opt = choice
                .description
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty());

            if let Some(desc) = desc_opt {
                text_stack = text_stack.child(
                    text(desc)
                        .font(k.ty.small)
                        .color(t.muted)
                        .wrap()
                        .wrap_anywhere()
                        .a11y_hidden(),
                );
            }

            let choice_visual = row()
                .key(format!("{pane_key}-ask-{approval_id}-f-{field_idx}-c-{c_idx}"))
                .w_full()
                .min_w(0.0)
                .min_h(24.0)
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
                .child(indicator_el)
                .child(text_stack);

            let choice_card = sheet_toggle(
                choice_visual,
                choice.label.as_str(),
                desc_opt,
                is_selected,
                k,
                move |st: &mut DesktopState| {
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
                    st.save_prefs();
                },
            );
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

            let form_submit = s
                .app
                .rooms
                .values()
                .flat_map(|r| r.approvals.iter())
                .find(|a| a.id == approval_id)
                .and_then(|a| a.parsed_form());
            let aid_submit = approval_id.to_string();
            let aid_chg_submit = aid_chg.clone();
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
                        if let Some(m) = st.ask_other_drafts.get_mut(&aid_chg_submit) {
                            m.remove(&fname_chg);
                        }
                    } else {
                        st.ask_other_drafts
                            .entry(aid_chg_submit.clone())
                            .or_default()
                            .insert(fname_chg.clone(), val);
                        if let Some(m) = st.ask_drafts.get_mut(&aid_chg_submit) {
                            m.remove(&fname_chg);
                        }
                    }
                    st.save_prefs();
                })
                .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                    if let Some(form) = form_submit.clone() {
                        submit_ask_if_ready(st, &aid_submit, &form);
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

        let form_submit = s
            .app
            .rooms
            .values()
            .flat_map(|r| r.approvals.iter())
            .find(|a| a.id == approval_id)
            .and_then(|a| a.parsed_form());
        let aid_submit = approval_id.to_string();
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
                st.save_prefs();
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                if let Some(form) = form_submit.clone() {
                    submit_ask_if_ready(st, &aid_submit, &form);
                }
            })
            .build(k);

        field_col = field_col.child(plain_input);
    }

    if focus_first {
        let key = format!("{pane_key}-ask-{approval_id}-f-{field_idx}");
        field_col = field_col.on_mount(move |_st: &mut DesktopState, tx: &mut Tx| {
            tx.focus(key.clone(), false);
        });
    }

    field_col
}

#[cfg(test)]
mod a11y4_tests {
    use pp_state::{ConnectionStatus, InspectorTab};
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, size: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
        for step in 1..=6 {
            rt.frame(f64::from(step) * 0.25);
        }
        rt
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn drain_commands(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn ask_scene_state(user_id: &str) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("ask");
        st.app.demo_mode = false;
        st.app.inspector = InspectorTab::None;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = user_id.into();
        st.app.user.role = "owner".into();
        (st, rx)
    }

    #[inline(never)]
    fn check_ask_decline_is_tab_stop_and_return_declines() {
        let (st, mut rx) = ask_scene_state("u-me");
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        let decline_key = "primary-ask-ask-902-decline";
        let info = find_el(&rt, decline_key);
        assert_eq!(info.role, "button", "AY-04: Decline must have role button");
        assert!(info.focusable, "AY-04: Decline must be a Tab stop");
        assert!(!info.disabled, "AY-04: Decline must be enabled");
        let name = info
            .accessible_name
            .as_deref()
            .or(info.label.as_deref())
            .unwrap_or("");
        assert!(
            name.starts_with("Decline"),
            "AY-04: Decline accessible name `{name}` must start with `Decline`"
        );
        assert!(
            info.target[2] >= 24.0 && info.target[3] >= 24.0,
            "AY-04: Decline hit target {:?} must be >= 24x24 pt",
            info.target
        );

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..160 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(decline_key) {
                reached = true;
                break;
            }
        }
        assert!(reached, "AY-04: Tab must reach `{decline_key}`");
        assert!(
            has_kit_focus_ring(&mut rt, clock, focus_ring_color),
            "AY-04: focused Decline must paint kit focus ring"
        );

        let _ = drain_commands(&mut rx);
        key_press(&mut rt, Key::Enter, &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: false,
                    values: None,
                } if id == "ask-902"
            )),
            "AY-04: Return on Decline must dispatch allow=false: {cmds:?}"
        );
    }

    #[inline(never)]
    fn check_ask_choices_and_submit_order_and_disabled() {
        // u-jordan matches requested_by of ask-902 so mine == true (choices + submit shown).
        let (st, mut rx) = ask_scene_state("u-jordan");
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);

        let choice_key = "primary-ask-ask-902-f-0-c-0";
        let decline_key = "primary-ask-ask-902-decline";
        let submit_key = "primary-ask-ask-902-submit";

        let choice = find_el(&rt, choice_key);
        assert_eq!(choice.role, "button", "AY-04: ask choice must have role button");
        assert!(choice.focusable, "AY-04: ask choice must be a Tab stop");
        let cname = choice
            .accessible_name
            .as_deref()
            .or(choice.label.as_deref())
            .unwrap_or("");
        assert!(
            cname.starts_with("Staging canary"),
            "AY-04: choice accessible name `{cname}` must start with visible label"
        );

        // Before all fields are filled, Submit must follow the T-121 disabled button pattern.
        let submit_disabled = find_el(&rt, submit_key);
        assert_eq!(
            submit_disabled.role, "button",
            "T-121: disabled Submit must have role button"
        );
        assert!(
            submit_disabled.disabled,
            "T-121: unready Submit must have disabled=true"
        );
        assert!(
            !submit_disabled.focusable,
            "T-121: disabled Submit must not be a Tab stop"
        );

        // Fill all 3 fields so Submit becomes ready.
        {
            let drafts = rt
                .state
                .ask_drafts
                .entry("ask-902".into())
                .or_default();
            drafts.insert("target_env".into(), "Staging canary".into());
            drafts.insert("checks".into(), "Zero-warning clippy".into());
            drafts.insert("release_note".into(), "A11Y keyboard buttons".into());
        }
        rt.invalidate();
        let mut clock = 2.0;
        for _ in 0..3 {
            clock += 0.25;
            rt.frame(clock);
        }

        let submit = find_el(&rt, submit_key);
        assert_eq!(submit.role, "button");
        assert!(submit.focusable, "AY-04: ready Submit must be a Tab stop");
        assert!(!submit.disabled, "AY-04: ready Submit must be enabled");
        let sname = submit
            .accessible_name
            .as_deref()
            .or(submit.label.as_deref())
            .unwrap_or("");
        assert!(
            sname.starts_with("Continue release"),
            "AY-04: Submit accessible name `{sname}` must start with visible text"
        );

        let issues: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("primary-ask-ask-902-"))
            })
            .map(|i| format!("{:?} ({:?}): {}", i.rule, i.key, i.detail))
            .collect();
        assert!(
            issues.is_empty(),
            "AY-04: Ask card buttons must have zero a11y_audit issues: {issues:?}"
        );
        assert_no_horizontal_overflow(&rt, "primary-ask-ask-902", "AY-04 ask card at 1280x800");

        // Tab order: Decline before Submit, and Space activates Submit.
        let mut order = Vec::new();
        for _ in 0..200 {
            key_press(&mut rt, Key::Tab, &mut clock);
            if let Some(k) = rt.presented_focus_key()
                && (k == decline_key || k == submit_key)
            {
                order.push(k.to_string());
                if k == submit_key {
                    break;
                }
            }
        }
        assert_eq!(
            order,
            vec![decline_key.to_string(), submit_key.to_string()],
            "AY-04: Tab order in Ask card actions must be Decline then Submit (web order)"
        );

        let _ = drain_commands(&mut rx);
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: true,
                    values: Some(_),
                } if id == "ask-902"
            )),
            "AY-04: Space on Submit must dispatch allow=true with values: {cmds:?}"
        );
    }

    #[test]
    fn a11y4_ask_decline_and_form_buttons_are_tab_stops() {
        check_ask_decline_is_tab_stop_and_return_declines();
        check_ask_choices_and_submit_order_and_disabled();
    }

    #[test]
    fn p111_drafts_persist_without_secrets() {
        use pp_protocol::types::{AskField, AskForm};

        let (mut st, _rx) = ask_scene_state("u-jordan");
        if let Some(room) = st.app.rooms.get_mut(&101)
            && let Some(approval) = room.approvals.iter_mut().find(|a| a.id == "ask-902")
        {
            let mut form = approval.parsed_form().expect("ask form");
            form.fields.push(AskField {
                name: "token".into(),
                label: "Token".into(),
                secret: true,
                ..AskField::default()
            });
            approval.form = serde_json::to_value(&form).ok();
        }
        st.ask_drafts.insert(
            "ask-902".into(),
            [
                ("target_env".to_string(), "Staging canary".to_string()),
                ("token".to_string(), "secret-value".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        st.ask_other_drafts.insert(
            "ask-902".into(),
            [("checks".to_string(), "custom check".to_string())]
                .into_iter()
                .collect(),
        );

        let prefs = st.to_local_prefs();
        let saved = prefs.ask_drafts.get("ask-902").expect("saved drafts");
        assert_eq!(saved.get("target_env").map(String::as_str), Some("Staging canary"));
        assert!(
            !saved.contains_key("token"),
            "a secret field must never be saved"
        );
        assert_eq!(
            prefs
                .ask_other_drafts
                .get("ask-902")
                .and_then(|m| m.get("checks"))
                .map(String::as_str),
            Some("custom check")
        );

        let mut restarted = DesktopState::new_with_demo(None, None, false);
        restarted.hydrate_from_prefs(prefs);
        assert_eq!(
            restarted
                .ask_drafts
                .get("ask-902")
                .and_then(|m| m.get("target_env"))
                .map(String::as_str),
            Some("Staging canary"),
            "drafts come back after a restart"
        );
        assert_eq!(
            restarted
                .ask_other_drafts
                .get("ask-902")
                .and_then(|m| m.get("checks"))
                .map(String::as_str),
            Some("custom check")
        );
        let _ = AskForm::default();
    }

    #[test]
    fn p111_first_field_focus_and_enter_submits() {
        let (st, mut rx) = ask_scene_state("u-jordan");
        // First field has choices: its first option takes the focus.
        let rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);
        assert_eq!(
            rt.presented_focus_key(),
            Some("primary-ask-ask-902-f-0-c-0"),
            "the first field gets focus"
        );

        // A form with one plain field: focus lands in it and Enter submits the form.
        let (mut st, mut rx) = ask_scene_state("u-jordan");
        if let Some(room) = st.app.rooms.get_mut(&101)
            && let Some(approval) = room.approvals.iter_mut().find(|a| a.id == "ask-902")
        {
            let form = pp_protocol::types::AskForm {
                title: "Quick question".into(),
                submit: "Send".into(),
                fields: vec![pp_protocol::types::AskField {
                    name: "answer".into(),
                    label: "Your answer".into(),
                    ..pp_protocol::types::AskField::default()
                }],
                ..pp_protocol::types::AskForm::default()
            };
            approval.form = serde_json::to_value(&form).ok();
        }
        st.ask_drafts.clear();
        let mut rt = run(st, VIEW);
        let _ = drain_commands(&mut rx);
        let mut clock = 2.0;
        for ch in "yes".chars() {
            key_press(&mut rt, Key::Text(ch.to_string()), &mut clock);
        }
        key_press(&mut rt, Key::Enter, &mut clock);
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::RespondApprovalWithValues {
                    id,
                    allow: true,
                    values: Some(values),
                } if id == "ask-902" && values.get("answer").map(String::as_str) == Some("yes")
            )),
            "Enter in the field submits the ask form: {cmds:?}"
        );
    }

    #[test]
    fn p110_viewer_cannot_see_ask_buttons() {
        let (mut st, _rx) = ask_scene_state("u-jordan");
        st.app.user.role = "viewer".into();
        let rt = run(st, VIEW);
        let keys: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.key.clone())
            .collect();
        for key in ["primary-ask-ask-902-decline", "primary-ask-ask-902-submit"] {
            assert!(
                !keys.iter().any(|k| k == key),
                "a viewer must not see the ask button `{key}`"
            );
        }
    }
}

