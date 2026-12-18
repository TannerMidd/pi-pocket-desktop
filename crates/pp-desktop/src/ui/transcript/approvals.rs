use std::collections::HashMap;

use pp_protocol::types::ApprovalRequest;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::ask::render_ask_card;

// ---------------------------------------------------------------------------
// AskCard Interactive Multi-Question Forms & Lancet Guard Approval Cards
// ---------------------------------------------------------------------------

pub(super) fn render_approval_card(
    s: &DesktopState,
    approval: &ApprovalRequest,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if let Some(form) = approval.parsed_form() {
        return render_ask_card(s, approval, &form, pane_key, k, t);
    }

    let aid = approval.id.as_str();
    let tool_label = if approval.tool.trim().is_empty() {
        "tool"
    } else {
        approval.tool.as_str()
    };

    let code_subject = approval
        .command
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or(approval.subject.as_str());

    let own_call = s.app.server_meta.approval_rule.as_deref() == Some("others")
        && s.app.user.role != "owner"
        && !s.app.user.id.is_empty()
        && approval.requested_by.as_deref() == Some(s.app.user.id.as_str());

    let mut header = row()
        .key(format!("{pane_key}-appr-{aid}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(icons::svg(&icons::SHIELD, 15.0, t.warn))
        .child(
            text(format!("Approval required · {tool_label}"))
                .font(k.ty.ui_medium)
                .color(t.warn)
                .truncate(),
        )
        .child(el().grow(1.0));

    if let Some(by) = approval
        .requested_by
        .as_deref()
        .filter(|b| !b.trim().is_empty())
    {
        header = header.child(
            el().key(format!("{pane_key}-appr-{aid}-by"))
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .fluid()
                .child(text(by).font(k.ty.small).color(t.muted).truncate()),
        );
    }

    let mut card = col()
        .key(format!("{pane_key}-appr-{aid}"))
        .w_full()
        .min_w(0.0)
        .padding(14.0)
        .gap(10.0)
        .radius(t.r_window)
        .fill(t.warn_soft)
        .border(1.5, t.warn)
        .child(header);

    if !approval.reason.trim().is_empty() {
        card = card.child(
            text(approval.reason.as_str())
                .font(k.ty.ui)
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .selectable(true)
                .selection_color(k.selection()),
        );
    }

    if !code_subject.trim().is_empty() {
        let prefix = if tool_label.eq_ignore_ascii_case("bash")
            || tool_label.eq_ignore_ascii_case("shell")
            || approval.command.is_some()
        {
            "$ "
        } else {
            ""
        };
        card = card.child(
            col().key(format!("{pane_key}-appr-{aid}-code"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair_strong)
                .child(
                    text(format!("{prefix}{code_subject}"))
                        .font(k.ty.mono)
                        .color(t.text)
                        .wrap_anywhere()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    if own_call {
        card = card.child(
            text("Approval rule requires another member to approve your own tool call.")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        );
    }

    let deny_id = approval.id.clone();
    let allow_id = approval.id.clone();

    let deny_btn = el()
        .key(format!("{pane_key}-appr-{aid}-deny"))
        .px(13.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(t.card_raised)
        .hover_fill(t.err_soft)
        .press_fill(k.c.pressed)
        .border(1.0, t.hair_strong)
        .cursor(Cursor::Pointer)
        .on_press(move |state: &mut DesktopState| {
            respond_approval_with_values(state, deny_id.clone(), false, None);
        })
        .child(text("Deny").font(k.ty.ui_medium).color(t.err));

    let mut allow_btn = el()
        .key(format!("{pane_key}-appr-{aid}-allow"))
        .px(15.0)
        .py(6.0)
        .radius(t.r_control)
        .fill(if own_call {
            t.card_raised.alpha(0.55)
        } else {
            t.brand_fill
        })
        .child(text("Allow").font(k.ty.ui_medium).color(if own_call {
            t.faint
        } else {
            t.brand_fill_ink
        }));

    if !own_call {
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
        allow_btn = allow_btn
            .hover_fill(brand_hover)
            .press_fill(brand_press)
            .cursor(Cursor::Pointer)
            .on_press(move |state: &mut DesktopState| {
                respond_approval_with_values(state, allow_id.clone(), true, None);
            });
    }

    card.child(
        row()
            .key(format!("{pane_key}-appr-{aid}-actions"))
            .w_full()
            .justify_end()
            .items_center()
            .gap(8.0)
            .child(deny_btn)
            .child(allow_btn),
    )
}

pub(super) fn respond_approval_with_values(
    state: &mut DesktopState,
    id: String,
    allow: bool,
    values: Option<HashMap<String, String>>,
) {
    state.ask_drafts.remove(&id);
    state.ask_other_drafts.remove(&id);
    let prefix_other = format!("ask-other:{id}:");
    let prefix_plain = format!("ask-plain:{id}:");
    state
        .surface_text_edits
        .retain(|k, _| !k.starts_with(&prefix_other) && !k.starts_with(&prefix_plain));

    for room in state.app.rooms.values_mut() {
        room.approvals.retain(|a| a.id != id);
    }
    for sess in &mut state.app.sessions {
        if sess.approval.as_ref().is_some_and(|a| a.id == id) {
            sess.approval = None;
            sess.waiting = false;
        }
    }

    let notice = if values.is_some() {
        if allow { "Answer submitted" } else { "Question declined" }
    } else if allow {
        "Approval allowed"
    } else {
        "Approval denied"
    };
    state.app.push_notice("info", notice);
    state.send_command(BackendCommand::RespondApprovalWithValues { id, allow, values });
}

